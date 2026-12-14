#!/usr/bin/env bash
# Fast daily-iteration launcher for Nexa apps (Unix/macOS).
# Uses the `dev-fast` Cargo profile and auto-selects mold/lld if installed.
set -euo pipefail

PKG="${1:-nexa-mail}"
if [[ $# -gt 0 ]]; then
  shift
fi

# Auto-enable faster linker when available on Linux.
if [[ "$(uname -s)" == "Linux" ]]; then
  if command -v mold >/dev/null 2>&1; then
    export RUSTFLAGS="${RUSTFLAGS:-} -C link-arg=-fuse-ld=mold"
  elif command -v lld >/dev/null 2>&1; then
    export RUSTFLAGS="${RUSTFLAGS:-} -C link-arg=-fuse-ld=lld"
  fi
fi

exec cargo run --profile dev-fast -p "$PKG" -- "$@"
