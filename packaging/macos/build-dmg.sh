#!/usr/bin/env bash
set -euo pipefail

BIN_PATH="${1:?usage: build-dmg.sh <binary-path> <version> <out-dir>}"
VERSION="${2:?missing version}"
OUT_DIR="${3:?missing out-dir}"

STAGE="$(mktemp -d)"
APP_BUNDLE="$STAGE/Nexa Meter Studio.app"
mkdir -p "$APP_BUNDLE/Contents/MacOS" "$APP_BUNDLE/Contents/Resources" "$OUT_DIR"

cp "$BIN_PATH" "$APP_BUNDLE/Contents/MacOS/nexa-meter-studio"
chmod +x "$APP_BUNDLE/Contents/MacOS/nexa-meter-studio"
sed "s/__VERSION__/${VERSION}/g" packaging/macos/Info.plist.template > "$APP_BUNDLE/Contents/Info.plist"
cp packaging/assets/nexa-meter-studio.png "$APP_BUNDLE/Contents/Resources/nexa-meter-studio.png"

# Optional Apple Developer signing when APPLE_SIGN_IDENTITY is provided in CI secrets
if [[ -n "${APPLE_SIGN_IDENTITY:-}" ]]; then
  codesign --force --deep --options runtime --sign "$APPLE_SIGN_IDENTITY" "$APP_BUNDLE"
fi

DMG_OUT="$OUT_DIR/NexaMeterStudio-${VERSION}-aarch64.dmg"
ln -s /Applications "$STAGE/Applications"
hdiutil create -volname "Nexa Meter Studio" -srcfolder "$STAGE" -ov -format UDZO "$DMG_OUT"
echo "Built macOS DMG: $DMG_OUT"
