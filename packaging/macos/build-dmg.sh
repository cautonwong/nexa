#!/usr/bin/env bash
set -euo pipefail

BIN_PATH="${1:?usage: build-dmg.sh <binary-path> <version> <out-dir> [app-id] [app-name] [bundle-id]}"
VERSION="${2:?missing version}"
OUT_DIR="${3:?missing out-dir}"
APP_ID="${4:-nexa-meter-studio}"
APP_NAME="${5:-Nexa Meter Studio}"
BUNDLE_ID="${6:-com.nexa.meter-studio}"
SLUG="$(echo "$APP_NAME" | tr -d ' ')"

STAGE="$(mktemp -d)"
APP_BUNDLE="$STAGE/${APP_NAME}.app"
mkdir -p "$APP_BUNDLE/Contents/MacOS" "$APP_BUNDLE/Contents/Resources" "$OUT_DIR"

cp "$BIN_PATH" "$APP_BUNDLE/Contents/MacOS/${APP_ID}"
chmod +x "$APP_BUNDLE/Contents/MacOS/${APP_ID}"
sed \
  -e "s/__APP_EXEC__/${APP_ID}/g" \
  -e "s/__BUNDLE_ID__/${BUNDLE_ID}/g" \
  -e "s/__APP_NAME__/${APP_NAME}/g" \
  -e "s/__VERSION__/${VERSION}/g" \
  packaging/macos/Info.plist.template > "$APP_BUNDLE/Contents/Info.plist"
cp packaging/assets/nexa-meter-studio.png "$APP_BUNDLE/Contents/Resources/${APP_ID}.png"

# Optional Apple Developer signing when APPLE_SIGN_IDENTITY is provided in CI secrets
if [[ -n "${APPLE_SIGN_IDENTITY:-}" ]]; then
  codesign --force --deep --timestamp --options runtime --sign "$APPLE_SIGN_IDENTITY" "$APP_BUNDLE"
fi

DMG_OUT="$OUT_DIR/${SLUG}-${VERSION}-aarch64.dmg"
ln -s /Applications "$STAGE/Applications"
hdiutil create -volname "${APP_NAME}" -srcfolder "$STAGE" -ov -format UDZO "$DMG_OUT"
# Optional Apple Notarization + Stapling when CI secrets are configured
if [[ -n "${APPLE_SIGN_IDENTITY:-}" ]]; then
  codesign --force --timestamp --sign "$APPLE_SIGN_IDENTITY" "$DMG_OUT"
  if [[ -n "${APPLE_NOTARY_KEYCHAIN_PROFILE:-}" ]]; then
    xcrun notarytool submit "$DMG_OUT" --keychain-profile "$APPLE_NOTARY_KEYCHAIN_PROFILE" --wait
    xcrun stapler staple "$DMG_OUT"
  elif [[ -n "${APPLE_ID:-}" && -n "${APPLE_TEAM_ID:-}" && -n "${APPLE_APP_PASSWORD:-}" ]]; then
    xcrun notarytool submit "$DMG_OUT" --apple-id "$APPLE_ID" --team-id "$APPLE_TEAM_ID" --password "$APPLE_APP_PASSWORD" --wait
    xcrun stapler staple "$DMG_OUT"
  fi
fi
echo "Built macOS DMG: $DMG_OUT"
