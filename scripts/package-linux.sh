#!/usr/bin/env bash
set -euo pipefail

APP_BIN="${1:-workbench-demo}"
APP_NAME="${2:-NexaApp}"
VERSION="${3:-0.1.0}"
FEATURES="${4:-gpui-host}"
OUT_DIR="dist/linux"
STAGE="$OUT_DIR/${APP_BIN}-${VERSION}"

cargo build --release -p "$APP_BIN" --features "$FEATURES"

rm -rf "$STAGE"
mkdir -p "$STAGE/bin" "$STAGE/share/applications"
cp "target/release/$APP_BIN" "$STAGE/bin/$APP_BIN"
chmod +x "$STAGE/bin/$APP_BIN"

cat > "$STAGE/share/applications/${APP_BIN}.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=${APP_NAME}
Exec=${APP_BIN}
Terminal=false
Categories=Development;Utility;
EOF

ARCHIVE="$OUT_DIR/${APP_BIN}-${VERSION}-linux-$(uname -m).tar.gz"
tar -czf "$ARCHIVE" -C "$OUT_DIR" "${APP_BIN}-${VERSION}"
sha256sum "$ARCHIVE" > "${ARCHIVE}.sha256"
echo "Packaged Linux archive: $ARCHIVE"
