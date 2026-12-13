#!/usr/bin/env bash
set -euo pipefail

BIN_PATH="${1:?usage: build-appimage.sh <binary-path> <version> <out-dir> [app-id] [app-name] [comment]}"
VERSION="${2:?missing version}"
OUT_DIR="${3:?missing out-dir}"
APP_ID="${4:-nexa-meter-studio}"
APP_NAME="${5:-Nexa Meter Studio}"
COMMENT="${6:-Native GPUI Engineering Desktop Workbench}"
SLUG="$(echo "$APP_NAME" | tr -d ' ')"

APPDIR="$(mktemp -d)/${SLUG}.AppDir"
mkdir -p "$APPDIR/usr/bin" "$APPDIR/usr/share/icons/hicolor/256x256/apps" "$OUT_DIR"

cp "$BIN_PATH" "$APPDIR/usr/bin/${APP_ID}"
chmod +x "$APPDIR/usr/bin/${APP_ID}"

cat > "$APPDIR/${APP_ID}.desktop" << EOF
[Desktop Entry]
Type=Application
Name=${APP_NAME}
Comment=${COMMENT}
Exec=${APP_ID}
Icon=${APP_ID}
Categories=Development;Engineering;Utility;
Terminal=false
StartupWMClass=${APP_ID}
EOF

cp packaging/assets/nexa-meter-studio.png "$APPDIR/${APP_ID}.png"
cp packaging/assets/nexa-meter-studio.png "$APPDIR/usr/share/icons/hicolor/256x256/apps/${APP_ID}.png"

cat > "$APPDIR/AppRun" << EOF
#!/usr/bin/env bash
HERE="\$(dirname "\$(readlink -f "\${0}")")"
exec "\$HERE/usr/bin/${APP_ID}" "\$@"
EOF
chmod +x "$APPDIR/AppRun"

if command -v appimagetool >/dev/null 2>&1; then
  ARCH=x86_64 appimagetool "$APPDIR" "$OUT_DIR/${SLUG}-${VERSION}-x86_64.AppImage"
  echo "Built AppImage: $OUT_DIR/${SLUG}-${VERSION}-x86_64.AppImage"
else
  tar -czf "$OUT_DIR/${SLUG}-${VERSION}-x86_64-AppDir.tar.gz" -C "$(dirname "$APPDIR")" "$(basename "$APPDIR")"
  echo "appimagetool not found; packaged portable AppDir archive: $OUT_DIR/${SLUG}-${VERSION}-x86_64-AppDir.tar.gz"
fi
