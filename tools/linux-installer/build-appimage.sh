#!/usr/bin/env bash
# Builds target/HollowStarOS-Installer-x86_64.AppImage on Linux.
# Downloads appimagetool automatically into target/tools/ if not on PATH.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
SRC="$ROOT/tools/linux-installer"
APPDIR="$ROOT/target/AppDir"
OUT="$ROOT/target/HollowStarOS-Installer-x86_64.AppImage"

rm -rf "$APPDIR"
mkdir -p "$APPDIR/usr/share/hollow-star-installer"

cp "$SRC/AppRun" "$APPDIR/AppRun"
chmod +x "$APPDIR/AppRun"
cp "$SRC/hollow-star-installer.desktop" "$APPDIR/hollow-star-installer.desktop"
cp "$SRC/hollow-star.svg" "$APPDIR/hollow-star.svg"
cp "$SRC/hollow-star.svg" "$APPDIR/.DirIcon"
cp "$SRC/installer.py" "$APPDIR/usr/share/hollow-star-installer/installer.py"
cp "$ROOT/tools/sign.py" "$APPDIR/usr/share/hollow-star-installer/sign.py"
chmod +x "$APPDIR/usr/share/hollow-star-installer/installer.py"

TOOL="$(command -v appimagetool || true)"
if [ -z "$TOOL" ]; then
  mkdir -p "$ROOT/target/tools"
  TOOL="$ROOT/target/tools/appimagetool-x86_64.AppImage"
  if [ ! -x "$TOOL" ]; then
    echo "Downloading appimagetool-x86_64.AppImage..."
    curl -fsSL \
      "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage" \
      -o "$TOOL"
    chmod +x "$TOOL"
  fi
fi

ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 "$TOOL" "$APPDIR" "$OUT"
chmod +x "$OUT"
echo "Built $OUT"
