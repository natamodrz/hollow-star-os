#!/usr/bin/env bash
# Builds BusyBox 1.37.0 for Hollow Star OS with tools/delta-cc.
#
#   ports/busybox/build.sh [x86_64|x86] [--pack]
#
# The sources are downloaded once to target/ports/downloads (checked with SHA-256) and built in
# target/ports/busybox-<arch>/. The program is target/ports/busybox-<arch>/busybox; it goes to
# /system/bin/busybox (on every disk), where the shell `busybox sh` finds its other commands.
# With --pack it is also packed as target/ports/BusyBox-<arch>.hspkg.
#
# BusyBox is GPL-2.0-only. It may link the C library because that is LGPL-2.1-or-later; its
# sources are never committed here, only this recipe and applets.txt.
set -euo pipefail
cd "$(dirname "$0")/../.."
ARCH="${1:-x86_64}"
PACK="${2:-}"
VERSION=1.37.0
SHA256=3311dff32e746499f4df0d5df04d7eb396382d7e108bb9250e7b519b837043a4
URL="https://busybox.net/downloads/busybox-$VERSION.tar.bz2"
INSTALL=/system/bin/busybox

archive="target/ports/downloads/busybox-$VERSION.tar.bz2"
mkdir -p target/ports/downloads
if [ ! -f "$archive" ]; then
  echo "Downloading $URL"
  tools/fetch.sh "$archive.part" "$URL" "$SHA256"
  mv "$archive.part" "$archive"
fi
[ "$(shasum -a 256 "$archive" | cut -d' ' -f1)" = "$SHA256" ] || { echo "Wrong SHA-256: $archive" >&2; exit 1; }

work="target/ports/busybox-$ARCH"
rm -rf "$work"
mkdir -p "$work"
tar -xjf "$archive" -C "$work" --strip-components=1
for patch in ports/busybox/*.patch; do
  [ -e "$patch" ] && patch -d "$work" -p1 < "$patch"
done

# The C library and headers as they are now.
tools/delta-sysroot.sh "$ARCH" > /dev/null
llvm="$(rustc --print sysroot)/lib/rustlib/$(rustc -vV | awk '/^host:/ {print $2}')/bin"
make_busybox() {
  DELTA_ARCH="$ARCH" make -C "$work" CC="$PWD/tools/delta-cc" HOSTCC="${HOSTCC:-clang}" \
    AR="$llvm/llvm-ar" SKIP_STRIP=y "$@"
}
make_busybox allnoconfig > /dev/null
grep -v '^#' ports/busybox/applets.txt | grep . | while read -r option; do
  sed -i.bak "s/^# CONFIG_$option is not set/CONFIG_$option=y/" "$work/.config"
done
sed -i.bak "s|^CONFIG_BUSYBOX_EXEC_PATH=.*|CONFIG_BUSYBOX_EXEC_PATH=\"$INSTALL\"|" "$work/.config"
# Without an answer `less` shows one line only.
sed -i.bak 's/^CONFIG_FEATURE_LESS_MAXLINES=.*/CONFIG_FEATURE_LESS_MAXLINES=9999999/' "$work/.config"
# `cat`, `cp` and others move as much at once as a pipe holds.
sed -i.bak 's/^CONFIG_FEATURE_COPYBUF_KB=.*/CONFIG_FEATURE_COPYBUF_KB=64/' "$work/.config"
# Clang keeps the old value of `ptr_to_globals` when that is const.
sed -i.bak 's|^CONFIG_EXTRA_CFLAGS=.*|CONFIG_EXTRA_CFLAGS="-DBB_GLOBAL_CONST="|' "$work/.config"
# `yes` ends with SIGPIPE once oldconfig has its answers.
(set +o pipefail; yes "" | make_busybox oldconfig > /dev/null)
make_busybox -j"$(sysctl -n hw.ncpu 2>/dev/null || nproc)" busybox > "$work/build.log" 2>&1 ||
  { tail -30 "$work/build.log" >&2; exit 1; }
echo "Built $work/busybox ($(wc -c < "$work/busybox" | tr -d ' ') bytes)"
# The names of the commands, one per line, for Bash (ports/bash/bash.bashrc).
make_busybox busybox.links > /dev/null
sed 's|.*/||' "$work/busybox.links" | sort -u > "$work/busybox.applets"
# What goes where, for --pack and `PORTS=busybox ./delta.sh usb`.
printf '%s\n' "$work/busybox=$INSTALL" "$work/busybox.applets=$INSTALL.applets" > "$work/install.txt"

if [ "$PACK" = "--pack" ]; then
  manifest="$work/manifest.txt"
  printf 'name=busybox-%s\nversion=%s\narch=%s\nauthor=BusyBox authors (GPL-2.0-only)\n' \
    "$ARCH" "$VERSION" "$ARCH" > "$manifest"
  printf 'description=Unix commands and the ash shell: busybox sh, busybox ls, ...\n' >> "$manifest"
  # shellcheck disable=SC2046
  python3 tools/hspkg.py pack "target/ports/BusyBox-$ARCH.hspkg" "$manifest" $(cat "$work/install.txt")
fi
