#!/usr/bin/env bash
# Builds ncurses, the library for programs that fill the terminal, with tools/delta-cc:
#
#   ports/ncurses/build.sh [x86_64|x86]
#
# The sources are downloaded once to target/ports/downloads (checked with SHA-256). The result is in
# target/ports/ncurses-<arch>/prefix: lib/libncursesw.a (with libpanelw, libmenuw and libformw),
# include/ and the license, which is like MIT. Programs link with -lncursesw.
# The descriptions of terminals are in the library, so it needs no terminfo files. The computer that
# builds needs a C compiler and `tic` and `infocmp`, which come with its own ncurses.
set -euo pipefail
cd "$(dirname "$0")/../.."
ARCH="${1:-x86_64}"
case "$ARCH" in
  x86_64) host=x86_64-pc-elf ;;
  x86|i686) ARCH=x86; host=i686-pc-elf ;;
  *) echo "usage: ports/ncurses/build.sh [x86_64|x86]" >&2; exit 2 ;;
esac
VERSION=6.6
SHA256=355b4cbbed880b0381a04c46617b7656e362585d52e9cf84a67e2009b749ff11
URL="https://ftp.gnu.org/gnu/ncurses/ncurses-$VERSION.tar.gz"
# Of the Terminal window and havoc, and what others that connect may be.
TERMINALS=xterm-256color,xterm,linux,vt100

archive="target/ports/downloads/ncurses-$VERSION.tar.gz"
mkdir -p target/ports/downloads
if [ ! -f "$archive" ]; then
  echo "Downloading $URL"
  tools/fetch.sh "$archive.part" "$URL" "$SHA256"
  mv "$archive.part" "$archive"
fi
[ "$(shasum -a 256 "$archive" | cut -d' ' -f1)" = "$SHA256" ] || { echo "Wrong SHA-256: $archive" >&2; exit 1; }
tools/delta-sysroot.sh "$ARCH" > /dev/null

work="$PWD/target/ports/ncurses-$ARCH"
rm -rf "$work"
mkdir -p "$work"
tar -xzf "$archive" -C "$work" --strip-components=1
llvm="$(rustc --print sysroot)/lib/rustlib/$(rustc -vV | awk '/^host:/ {print $2}')/bin"
export DELTA_ARCH="$ARCH"
(
  cd "$work"
  # Answers that configure cannot find out by running programs.
  cf_cv_working_poll=yes cf_cv_func_nanosleep=yes cf_cv_func_mkstemp=yes \
  ./configure --host="$host" --build="$(sh ./config.guess)" --prefix="$work/prefix" \
    CC="$OLDPWD/tools/delta-cc" AR="$llvm/llvm-ar" RANLIB=true CFLAGS=-O2 \
    --with-build-cc="${HOSTCC:-clang}" --enable-widec --with-fallbacks="$TERMINALS" \
    --with-default-terminfo-dir=/system/etc/terminfo --without-shared --without-debug \
    --without-cxx --without-cxx-binding --without-ada --without-manpages --without-progs \
    --without-tests --without-dlsym --disable-db-install --disable-stripping \
    --disable-home-terminfo > configure.log 2>&1 || { tail -30 configure.log >&2; exit 1; }
  { make -j"$(sysctl -n hw.ncpu 2>/dev/null || nproc)" && make install; } > build.log 2>&1 ||
    { grep -E "error:|undefined symbol|\*\*\*" build.log | head -30 >&2; exit 1; }
)
mkdir -p "$work/prefix/share/licenses"
cp "$work/COPYING" "$work/prefix/share/licenses/ncurses"
echo "Built $work/prefix/lib/libncursesw.a"
