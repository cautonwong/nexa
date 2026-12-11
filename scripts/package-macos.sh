#!/usr/bin/env bash
set -euo pipefail

APP_BIN="${1:-workbench-demo}"
APP_NAME="${2:-NexaApp}"
VERSION="${3:-0.1.0}"
FEATURES="${4:-gpui-host}"
OUT_DIR="dist/macos"

cargo build --release -p "$APP_BIN" --features "$FEATURES"

BUNDLE="$OUT_DIR/${APP_NAME}.app"
rm -rf "$BUNDLE"
mkdir -p "$BUNDLE/Contents/MacOS" "$BUNDLE/Contents/Resources"
cp "target/release/$APP_BIN" "$BUNDLE/Contents/MacOS/$APP_NAME"
chmod +x "$BUNDLE/Contents/MacOS/$APP_NAME"

cat > "$BUNDLE/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleExecutable</key><string>${APP_NAME}</string>
  <key>CFBundleIdentifier</key><string>com.nexa.${APP_BIN}</string>
  <key>CFBundleName</key><string>${APP_NAME}</string>
  <key>CFBundleVersion</key><string>${VERSION}</string>
  <key>CFBundleShortVersionString</key><string>${VERSION}</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
EOF

ARCHIVE="$OUT_DIR/${APP_BIN}-${VERSION}-macos-$(uname -m).tar.gz"
tar -czf "$ARCHIVE" -C "$OUT_DIR" "${APP_NAME}.app"
shasum -a 256 "$ARCHIVE" > "${ARCHIVE}.sha256"
echo "Packaged macOS bundle: $ARCHIVE"
