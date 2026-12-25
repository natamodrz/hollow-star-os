#!/usr/bin/env bash
# Builds htop, the interactive list of programs, with tools/delta-cc and ports/ncurses:
#
#   ports/htop/build.sh [x86_64|x86] [--pack]
#
# The sources are downloaded once to target/ports/downloads (checked with SHA-256). htop reads
# /proc, which Hollow Star OS lays out as Linux does, so its files for Linux are used; ports/htop/
# include stands for two headers of Linux. --pack makes target/ports/Htop-<arch>.hspkg.
set -euo pipefail
cd "$(dirname "$0")/../.."
ARCH="${1:-x86_64}"
PACK="${2:-}"
case "$ARCH" in
  x86_64) host=x86_64-hollowstar-linux-gnu ;;
  x86|i686) ARCH=x86; host=i686-hollowstar-linux-gnu ;;
  *) echo "usage: ports/htop/build.sh [x86_64|x86] [--pack]" >&2; exit 2 ;;
esac
VERSION=3.5.3
SHA256=a8b164386494cb85bb255a415a3f5f80afe7a0c4491da5d113b3a0f951087e65
URL="https://github.com/htop-dev/htop/releases/download/$VERSION/htop-$VERSION.tar.xz"
INSTALL=/system/bin/htop

archive="target/ports/downloads/htop-$VERSION.tar.xz"
mkdir -p target/ports/downloads
if [ ! -f "$archive" ]; then
  echo "Downloading $URL"
  tools/fetch.sh "$archive.part" "$URL" "$SHA256"
  mv "$archive.part" "$archive"
fi
[ "$(shasum -a 256 "$archive" | cut -d' ' -f1)" = "$SHA256" ] || { echo "Wrong SHA-256: $archive" >&2; exit 1; }

curses="$PWD/target/ports/ncurses-$ARCH/prefix"
if [ ! -f "$curses/lib/libncursesw.a" ] ||
  [ -n "$(find ports/ncurses userland/libdelta-posix/include -type f -newer "$curses/lib/libncursesw.a" | head -1)" ]; then
  ports/ncurses/build.sh "$ARCH"
fi
tools/delta-sysroot.sh "$ARCH" > /dev/null

work="$PWD/target/ports/htop-$ARCH"
rm -rf "$work"
mkdir -p "$work"
tar -xJf "$archive" -C "$work" --strip-components=1
for patch in ports/htop/*.patch; do
  [ -e "$patch" ] && patch -s -d "$work" -p1 < "$patch"
done
llvm="$(rustc --print sysroot)/lib/rustlib/$(rustc -vV | awk '/^host:/ {print $2}')/bin"
export DELTA_ARCH="$ARCH"
(
  cd "$work"
  # Descriptors do not remember folders here, so htop builds whole paths instead of openat().
  ac_cv_func_openat=no ac_cv_func_fstatat=no ac_cv_func_readlinkat=no ac_cv_func_faccessat=no \
  ac_cv_func_dladdr=no ac_cv_func_memfd_create=no ac_cv_func_sched_getscheduler=no \
  CURSES_CFLAGS="-I$curses/include -I$curses/include/ncursesw" CURSES_LIBS="-L$curses/lib -lncursesw" \
  ./configure --host="$host" --build="$(sh build-aux/config.guess)" \
    CC="$OLDPWD/tools/delta-cc" AR="$llvm/llvm-ar" RANLIB=true \
    CFLAGS="-O2 -isystem $OLDPWD/ports/htop/include" \
    --enable-unicode --disable-affinity --disable-backtrace --disable-capabilities --disable-delayacct \
    --disable-sensors --disable-hwloc --disable-demangling --sysconfdir=/system/etc \
    > configure.log 2>&1 || { tail -30 configure.log >&2; exit 1; }
  make -j"$(sysctl -n hw.ncpu 2>/dev/null || nproc)" htop > build.log 2>&1 ||
    { grep -E "error:|undefined symbol|\*\*\*" build.log | head -40 >&2; exit 1; }
)
echo "Built $work/htop ($(wc -c < "$work/htop" | tr -d ' ') bytes)"
echo "$work/htop=$INSTALL" > "$work/install.txt"

if [ "$PACK" = "--pack" ]; then
  manifest="$work/manifest.txt"
  printf 'name=htop-%s\nversion=%s\narch=%s\nauthor=htop dev team (GPL-2.0-or-later)\n' "$ARCH" "$VERSION" "$ARCH" > "$manifest"
  printf 'description=Interactive list of running programs\n' >> "$manifest"
  python3 tools/hspkg.py pack "target/ports/Htop-$ARCH.hspkg" "$manifest" "$(cat "$work/install.txt")"
fi
