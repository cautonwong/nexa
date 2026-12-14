#!/usr/bin/env bash
# Automated 3-stage Profile-Guided Optimization (PGO) + fat LTO release builder for `nexa-mail`.
# Uses `nexa-mail --script scripts/pgo-workload.txt` + `--launch-marks` + `--tree` + `--virtual-window`
# to collect real headless execution profiles with zero manual GUI clicking.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PGO_DIR="${PGO_DIR:-/tmp/nexa-pgo-data}"
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT_DIR/target}"

rm -rf "$PGO_DIR"
mkdir -p "$PGO_DIR"

echo "==> [1/3] Building PGO-instrumented binary (profile: release-dist)..."
RUSTFLAGS="-Cprofile-generate=$PGO_DIR" \
  cargo build --profile release-dist -p nexa-mail

BIN="$TARGET_DIR/release-dist/nexa-mail"
if [[ ! -x "$BIN" ]]; then
  echo "ERROR: expected binary at $BIN" >&2
  exit 1
fi

echo "==> [2/3] Collecting headless PGO profile via scripts/pgo-workload.txt..."
for _ in 1 2 3 4 5; do
  "$BIN" --db "$PGO_DIR/train.db" --script "$ROOT_DIR/scripts/pgo-workload.txt" >/dev/null
  "$BIN" --db "$PGO_DIR/train.db" --launch-marks >/dev/null
  "$BIN" --db "$PGO_DIR/train.db" --virtual-window >/dev/null
  "$BIN" --db "$PGO_DIR/train.db" --snap "$PGO_DIR/snap.svg" >/dev/null
done

LLVM_PROFDATA="$(command -v llvm-profdata || rustc --print target-libdir | sed 's|lib/rustlib/.*/lib|lib/rustlib/'"$(rustc -vV | awk '/host:/ {print $2}')"'/bin/llvm-profdata|')"
if [[ ! -x "$LLVM_PROFDATA" ]]; then
  echo "ERROR: llvm-profdata not found. Install via: rustup component add llvm-tools-preview" >&2
  exit 1
fi

"$LLVM_PROFDATA" merge -o "$PGO_DIR/merged.profdata" "$PGO_DIR"/*.profraw

echo "==> [3/3] Building PGO-optimized + fat LTO binary (profile: release-dist)..."
RUSTFLAGS="-Cprofile-use=$PGO_DIR/merged.profdata -Cllvm-args=-pgo-warn-missing-function" \
  cargo build --profile release-dist -p nexa-mail

echo "==> Done! PGO-optimized binary ready at: $BIN"
