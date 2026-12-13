#!/usr/bin/env bash
set -euo pipefail

BIN_PATH="${1:?usage: build-appimage.sh <binary-path> <version> <out-dir>}"
VERSION="${2:?missing version}"
OUT_DIR="${3:?missing out-dir}"

APPDIR="$(mktemp -d)/NexaMeterStudio.AppDir"
mkdir -p "$APPDIR/usr/bin" "$APPDIR/usr/share/icons/hicolor/256x256/apps" "$OUT_DIR"

cp "$BIN_PATH" "$APPDIR/usr/bin/nexa-meter-studio"
chmod +x "$APPDIR/usr/bin/nexa-meter-studio"
cp packaging/linux/nexa-meter-studio.desktop "$APPDIR/nexa-meter-studio.desktop"
cp packaging/assets/nexa-meter-studio.png "$APPDIR/nexa-meter-studio.png"
cp packaging/assets/nexa-meter-studio.png "$APPDIR/usr/share/icons/hicolor/256x256/apps/nexa-meter-studio.png"

cat > "$APPDIR/AppRun" << 'EOF'
#!/usr/bin/env bash
HERE="$(dirname "$(readlink -f "${0}")")"
exec "$HERE/usr/bin/nexa-meter-studio" "$@"
EOF
chmod +x "$APPDIR/AppRun"

if command -v appimagetool >/dev/null 2>&1; then
  ARCH=x86_64 appimagetool "$APPDIR" "$OUT_DIR/NexaMeterStudio-${VERSION}-x86_64.AppImage"
  echo "Built AppImage: $OUT_DIR/NexaMeterStudio-${VERSION}-x86_64.AppImage"
else
  tar -czf "$OUT_DIR/NexaMeterStudio-${VERSION}-x86_64-AppDir.tar.gz" -C "$(dirname "$APPDIR")" "$(basename "$APPDIR")"
  echo "appimagetool not found; packaged portable AppDir archive: $OUT_DIR/NexaMeterStudio-${VERSION}-x86_64-AppDir.tar.gz"
fi
