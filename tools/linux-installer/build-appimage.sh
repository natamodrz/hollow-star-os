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
# Generate a 128x128 PNG icon so appimagetool creates a valid .DirIcon without warnings.
python3 - "$APPDIR/hollow-star.png" <<'PY'
import struct, sys, zlib
w = h = 128
rows = []
for y in range(h):
    row = bytearray([0])
    for x in range(w):
        dx, dy = abs(x - 63.5) / 48.0, abs(y - 63.5) / 48.0
        # Concave 4-point Hollow Star on #131926 background
        v = (dx ** 0.55) + (dy ** 0.55)
        if 0.85 <= v <= 1.05:
            row.extend((0xF4, 0xB4, 0x1A, 0xFF))
        elif dx * dx + dy * dy < 0.025:
            row.extend((0xFF, 0xD1, 0x66, 0xFF))
        else:
            row.extend((0x13, 0x19, 0x26, 0xFF))
    rows.append(bytes(row))
def chunk(tag, data):
    return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)
ihdr = struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0)
png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(b"".join(rows), 9)) + chunk(b"IEND", b"")
open(sys.argv[1], "wb").write(png)
PY
cp "$APPDIR/hollow-star.png" "$APPDIR/.DirIcon"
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
