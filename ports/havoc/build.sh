#!/usr/bin/env bash
# Builds havoc, a small terminal for Wayland, with tools/delta-cc: the first ordinary program from
# Linux in a window of Hollow Star OS.
#
#   ports/havoc/build.sh [x86_64|x86] [--pack]
#
# The sources are downloaded once to target/ports/downloads (checked with SHA-256). The program is
# target/ports/havoc-<arch>/havoc and goes to /system/apps/Havoc.hsapp; with --pack it is also packed as
# target/ports/Havoc-<arch>.hspkg. It needs the libraries of ports/wayland, which are built if they are
# not there. havoc is in the public domain, or has the MIT license.
set -euo pipefail
cd "$(dirname "$0")/../.."
ARCH="${1:-x86_64}"
PACK="${2:-}"
case "$ARCH" in
  x86_64) ;;
  x86|i686) ARCH=x86 ;;
  *) echo "usage: ports/havoc/build.sh [x86_64|x86] [--pack]" >&2; exit 2 ;;
esac
VERSION=0.7.0-git
COMMIT=ae9d676b8a16a89e392a0c2e19402686bf91f263
SHA256=c75d2b9ba4020f2cfa6660b3b5c2e9460b5566cb522c07b8aab229db54f53be6
URL="https://github.com/ii8/havoc/archive/$COMMIT.tar.gz"
INSTALL=/system/apps/Havoc.hsapp/exec

archive="target/ports/downloads/havoc-${COMMIT:0:7}.tar.gz"
mkdir -p target/ports/downloads
if [ ! -f "$archive" ]; then
  echo "Downloading $URL"
  tools/fetch.sh "$archive.part" "$URL" "$SHA256"
  mv "$archive.part" "$archive"
fi
[ "$(shasum -a 256 "$archive" | cut -d' ' -f1)" = "$SHA256" ] || { echo "Wrong SHA-256: $archive" >&2; exit 1; }

wayland="$PWD/target/ports/wayland-$ARCH/prefix"
[ -f "$wayland/lib/libwayland-client.a" ] || ports/wayland/build.sh "$ARCH"
tools/delta-sysroot.sh "$ARCH" > /dev/null

work="target/ports/havoc-$ARCH"
rm -rf "$work"
mkdir -p "$work"
tar -xzf "$archive" -C "$work" --strip-components=1
patch -s -d "$work" -p1 < ports/havoc/havoc.patch

protocols=()
for name in xdg-shell xdg-decoration-unstable-v1 primary-selection-unstable-v1 viewporter fractional-scale-v1; do
  tools/wayland-scanner.py client-header "ports/wayland/protocols/$name.xml" "$work/$name.h"
  tools/wayland-scanner.py private-code "ports/wayland/protocols/$name.xml" "$work/$name.c"
  protocols+=("$work/$name.c")
done
# shellcheck disable=SC2046
DELTA_ARCH="$ARCH" tools/delta-cc -O2 -std=gnu11 -DVERSION="\"$VERSION\"" -D_XOPEN_SOURCE=700 -I "$work" \
  $("$wayland/bin/pkg-config" --cflags wayland-client wayland-cursor xkbcommon) -o "$work/havoc" \
  "$work/main.c" "$work/glyph.c" "$work"/tsm/*.c "${protocols[@]}" \
  $("$wayland/bin/pkg-config" --libs wayland-cursor xkbcommon) -lm
echo "Built $work/havoc ($(wc -c < "$work/havoc" | tr -d ' ') bytes)"
echo "$work/havoc=$INSTALL" > "$work/install.txt"

if [ "$PACK" = "--pack" ]; then
  manifest="$work/manifest.txt"
  printf 'name=havoc-%s\nversion=0.7.0\narch=%s\nauthor=Murray Calavera (public domain or MIT)\n' "$ARCH" "$ARCH" > "$manifest"
  printf 'description=Terminal for Wayland\n' >> "$manifest"
  python3 tools/hspkg.py pack "target/ports/Havoc-$ARCH.hspkg" "$manifest" "$work/havoc=/user/apps/Havoc.hsapp/exec"
fi
