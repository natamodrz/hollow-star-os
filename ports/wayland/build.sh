#!/usr/bin/env bash
# Builds what programs from Linux need to use the Wayland server (userland/wayland), with
# tools/delta-cc:
#
#   ports/wayland/build.sh [x86_64|x86]
#
#   libffi 3.4.6         calls functions whose arguments are known only at run time (no closures)
#   wayland 1.23.1       libwayland-client and libwayland-cursor
#   libxkbcommon 0.8.4   keyboard maps (the last version with a ready parser, so no bison is needed)
#   pixman 0.44.2        pixels, for cairo and similar
#
# The sources are downloaded once to target/ports/downloads (checked with SHA-256). The result is in
# target/ports/wayland-<arch>/prefix: lib/*.a, include/, share/wayland/wayland.xml, licenses and
# bin/pkg-config, which answers for these libraries. All of them have licenses like MIT.
# The C files of protocols come from tools/wayland-scanner.py.
set -euo pipefail
cd "$(dirname "$0")/../.."
ARCH="${1:-x86_64}"
case "$ARCH" in
  x86_64) ;;
  x86|i686) ARCH=x86 ;;
  *) echo "usage: ports/wayland/build.sh [x86_64|x86]" >&2; exit 2 ;;
esac

work="$PWD/target/ports/wayland-$ARCH"
prefix="$work/prefix"
port="$PWD/ports/wayland"
log="$work/build.log"
rm -rf "$work"
mkdir -p "$work/obj" "$prefix/lib" "$prefix/include" "$prefix/bin" "$prefix/share/wayland" \
  "$prefix/share/licenses" target/ports/downloads
: > "$log"

# fetch <name> <version> <archive> <sha256> <url>: unpacks to $work/<name>
fetch() {
  local archive="target/ports/downloads/$3"
  if [ ! -f "$archive" ]; then
    echo "Downloading $5"
    tools/fetch.sh "$archive.part" "$5" "$4"
    mv "$archive.part" "$archive"
  fi
  [ "$(shasum -a 256 "$archive" | cut -d' ' -f1)" = "$4" ] || { echo "Wrong SHA-256: $archive" >&2; exit 1; }
  mkdir -p "$work/$1"
  tar -xf "$archive" -C "$work/$1" --strip-components=1
}
fetch libffi 3.4.6 libffi-3.4.6.tar.gz b0dea9df23c863a7a50e825440f3ebffabd65df1497108e5d437747843895a4e \
  https://github.com/libffi/libffi/releases/download/v3.4.6/libffi-3.4.6.tar.gz
fetch wayland 1.23.1 wayland-1.23.1.tar.xz 864fb2a8399e2d0ec39d56e9d9b753c093775beadc6022ce81f441929a81e5ed \
  https://gitlab.freedesktop.org/wayland/wayland/-/releases/1.23.1/downloads/wayland-1.23.1.tar.xz
fetch xkbcommon 0.8.4 libxkbcommon-0.8.4.tar.xz 60ddcff932b7fd352752d51a5c4f04f3d0403230a584df9a2e0d5ed87c486c8b \
  https://xkbcommon.org/download/libxkbcommon-0.8.4.tar.xz
fetch pixman 0.44.2 pixman-0.44.2.tar.gz 6349061ce1a338ab6952b92194d1b0377472244208d47ff25bef86fc71973466 \
  https://xorg.freedesktop.org/archive/individual/lib/pixman-0.44.2.tar.gz

tools/delta-sysroot.sh "$ARCH" > /dev/null
llvm="$(rustc --print sysroot)/lib/rustlib/$(rustc -vV | awk '/^host:/ {print $2}')/bin"
jobs="$(sysctl -n hw.ncpu 2>/dev/null || nproc)"

# library <name> <flags> <files...>: compiles the files into $prefix/lib/lib<name>.a
library() {
  local name="$1" flags="$2"
  shift 2
  mkdir -p "$work/obj/$name"
  # The flags have no spaces inside.
  # shellcheck disable=SC2086
  printf '%s\n' "$@" | DELTA_ARCH="$ARCH" xargs -P "$jobs" -I{} sh -c '
    log="$1"; objects="$2"; file="$3"; shift 3
    tools/delta-cc "$@" -c "$file" -o "$objects/$(echo "${file#*/target/ports/}" | tr / _).o" 2>>"$log" ||
      { echo "FAILED: $file" >> "$log"; exit 255; }
  ' sh "$log" "$work/obj/$name" {} -O2 -std=gnu11 -DNDEBUG -DHAVE_CONFIG_H $flags ||
    { grep -B30 FAILED "$log" | tail -60 >&2; exit 1; }
  "$llvm/llvm-ar" rcs "$prefix/lib/lib$name.a" "$work/obj/$name"/*.o
}

# libffi. Its configure script would write these two headers.
ffi="$work/libffi"
target=X86_64
[ "$ARCH" = x86 ] && target=X86
sed -e "s/@TARGET@/$target/; s/@VERSION@/3.4.6/; s/@HAVE_LONG_DOUBLE@/1/; s/@HAVE_LONG_DOUBLE_VARIANT@/0/" \
  -e 's/@FFI_EXEC_TRAMPOLINE_TABLE@/0/; s/@FFI_VERSION_STRING@/3.4.6/; s/@FFI_VERSION_NUMBER@/30406/' \
  "$ffi/include/ffi.h.in" > "$prefix/include/ffi.h"
cp "$ffi/src/x86/ffitarget.h" "$prefix/include/"
{
  echo '#define EH_FRAME_FLAGS "a"'
  echo '#define HAVE_AS_X86_PCREL 1'
  echo '#define HAVE_ALLOCA 1'
  echo '#define HAVE_LONG_DOUBLE 1'
  echo '#define HAVE_MEMCPY 1'
  echo '#define STDC_HEADERS 1'
  if [ "$ARCH" = x86_64 ]; then
    echo '#define SIZEOF_DOUBLE 8'
    echo '#define SIZEOF_LONG_DOUBLE 16'
    echo '#define SIZEOF_SIZE_T 8'
  else
    echo '#define SIZEOF_DOUBLE 8'
    echo '#define SIZEOF_LONG_DOUBLE 12'
    echo '#define SIZEOF_SIZE_T 4'
  fi
  printf '#ifdef LIBFFI_ASM\n#define FFI_HIDDEN(name) .hidden name\n#else\n'
  printf '#define FFI_HIDDEN __attribute__((visibility("hidden")))\n#endif\n'
} > "$ffi/fficonfig.h"
files=("$ffi/src/prep_cif.c" "$ffi/src/types.c" "$ffi/src/raw_api.c" "$port/closures.c")
if [ "$ARCH" = x86_64 ]; then
  files+=("$ffi/src/x86/ffi64.c" "$ffi/src/x86/unix64.S" "$ffi/src/x86/ffiw64.c" "$ffi/src/x86/win64.S")
else
  files+=("$ffi/src/x86/ffi.c" "$ffi/src/x86/sysv.S")
fi
library ffi "-I$ffi -I$prefix/include -I$ffi/include" "${files[@]}"

# Wayland, with the C files of its own protocol.
way="$work/wayland"
sed -e 's/@WAYLAND_VERSION_MAJOR@/1/; s/@WAYLAND_VERSION_MINOR@/23/; s/@WAYLAND_VERSION_MICRO@/1/' \
  -e 's/@WAYLAND_VERSION@/1.23.1/' "$way/src/wayland-version.h.in" > "$prefix/include/wayland-version.h"
cp "$way"/src/wayland-{client,client-core,util}.h "$way/cursor/wayland-cursor.h" "$prefix/include/"
cp "$way/protocol/wayland.xml" ports/wayland/protocols/*.xml "$prefix/share/wayland/"
tools/wayland-scanner.py client-header "$way/protocol/wayland.xml" "$prefix/include/wayland-client-protocol.h"
tools/wayland-scanner.py public-code "$way/protocol/wayland.xml" "$way/src/wayland-protocol.c"
cat > "$way/config.h" <<EOF
#define PACKAGE "wayland"
#define PACKAGE_VERSION "1.23.1"
#define HAVE_ACCEPT4 1
#define HAVE_MEMFD_CREATE 1
#define HAVE_MREMAP 1
#define HAVE_STRNDUP 1
EOF
library wayland-client "-I$way -I$way/src -I$prefix/include" \
  "$way"/src/{wayland-client,connection,wayland-os,wayland-util,wayland-protocol}.c
library wayland-cursor "-I$way -I$way/src -I$prefix/include -DICONDIR=\"/system/share/icons\"" \
  "$way"/cursor/{wayland-cursor,xcursor,os-compatibility}.c

# libxkbcommon. The server sends the whole keyboard map, so no files with layouts are needed.
xkb="$work/xkbcommon"
mkdir -p "$prefix/include/xkbcommon"
cp "$xkb"/xkbcommon/{xkbcommon,xkbcommon-compat,xkbcommon-compose,xkbcommon-keysyms,xkbcommon-names}.h \
  "$prefix/include/xkbcommon/"
cat > "$xkb/config.h" <<EOF
#define DFLT_XKB_CONFIG_ROOT "/system/share/xkb"
#define DFLT_XKB_CONFIG_EXTRA_PATH "/system/etc/xkb"
#define XLOCALEDIR "/system/share/locale"
#define DEFAULT_XKB_RULES "evdev"
#define DEFAULT_XKB_MODEL "pc105"
#define DEFAULT_XKB_LAYOUT "us"
#define DEFAULT_XKB_VARIANT NULL
#define DEFAULT_XKB_OPTIONS NULL
#define HAVE___BUILTIN_EXPECT 1
#define HAVE_MMAP 1
#define HAVE_UNISTD_H 1
#define HAVE_STRNDUP 1
EOF
# There is no folder with keyboard maps, and programs from Linux ask for a context that looks there. It
# works without one: the map comes from the server.
sed -e '/!xkb_context_include_path_append_default(ctx)) {$/,/^    }$/d' \
  -e 's/^    if (!(flags & XKB_CONTEXT_NO_DEFAULT_INCLUDES) &&$/    if (!(flags \& XKB_CONTEXT_NO_DEFAULT_INCLUDES)) xkb_context_include_path_append_default(ctx);/' \
  "$xkb/src/context.c" > "$xkb/src/context.new"
mv "$xkb/src/context.new" "$xkb/src/context.c"
grep -q '^    if (!(flags & XKB_CONTEXT_NO_DEFAULT_INCLUDES)) xkb_' "$xkb/src/context.c" || { echo "context.c has changed" >&2; exit 1; }
library xkbcommon "-include $xkb/config.h -I$xkb -I$xkb/src -I$xkb/src/xkbcomp" "$xkb"/src/{atom,context,context-priv,keymap,keymap-priv}.c \
  "$xkb"/src/{keysym,keysym-utf,state,text,utf8,utils}.c "$xkb"/src/compose/{paths,state,table}.c \
  "$xkb/src/compose/parser.c" "$xkb"/src/xkbcomp/*.c

# pixman. It looks at run time whether the processor has SSE2.
pix="$work/pixman"
sed -e 's/@PIXMAN_VERSION_MAJOR@/0/; s/@PIXMAN_VERSION_MINOR@/44/; s/@PIXMAN_VERSION_MICRO@/2/' \
  "$pix/pixman/pixman-version.h.in" > "$pix/pixman/pixman-version.h"
cat > "$pix/pixman/pixman-config.h" <<EOF
#define PACKAGE "pixman"
#define PACKAGE_NAME "pixman"
#define PACKAGE_VERSION "0.44.2"
#define SIZEOF_LONG __SIZEOF_LONG__
#define HAVE_BUILTIN_CLZ 1
#define HAVE_POSIX_MEMALIGN 1
#define HAVE_FLOAT128 0
#define TLS __thread
#define USE_SSE2 1
EOF
mkdir -p "$prefix/include/pixman-1"
cp "$pix/pixman/pixman.h" "$pix/pixman/pixman-version.h" "$prefix/include/pixman-1/"
files=()
for file in "$pix"/pixman/pixman*.c; do
  case "$(basename "$file")" in
    # These only look for their processor. The rest for other processors stays away, and so do files
    # that others include.
    pixman-arm.c|pixman-mips.c|pixman-ppc.c|pixman-riscv.c) files+=("$file") ;;
    pixman-arm*|pixman-mips*|pixman-rvv*|pixman-vmx*|pixman-mmx*|pixman-s*se*|pixman-region.c) ;;
    *) files+=("$file") ;;
  esac
done
library pixman-1-sse2 "-I$pix/pixman -msse2 -mstackrealign" "$pix/pixman/pixman-sse2.c"
mv "$prefix/lib/libpixman-1-sse2.a" "$work/obj/"
mkdir -p "$work/obj/pixman-1" && cp "$work/obj/pixman-1-sse2"/*.o "$work/obj/pixman-1/"
library pixman-1 "-I$pix/pixman" "${files[@]}"

cp "$ffi/LICENSE" "$prefix/share/licenses/libffi.txt"
cp "$way/COPYING" "$prefix/share/licenses/wayland.txt"
cp "$xkb/LICENSE" "$prefix/share/licenses/xkbcommon.txt"
cp "$pix/COPYING" "$prefix/share/licenses/pixman.txt"

cat > "$prefix/bin/pkg-config" <<EOF
#!/bin/sh
# pkg-config for the Wayland libraries of Hollow Star OS ($ARCH).
prefix="$prefix"
cflags="" libs="" version=""
for word in "\$@"; do
  case "\$word" in
    wayland-client) version=1.23.1; libs="\$libs -lwayland-client -lffi" ;;
    wayland-cursor) version=1.23.1; libs="\$libs -lwayland-cursor -lwayland-client -lffi" ;;
    xkbcommon) version=0.8.4; libs="\$libs -lxkbcommon" ;;
    libffi) version=3.4.6; libs="\$libs -lffi" ;;
    pixman-1) version=0.44.2; cflags="\$cflags -I\$prefix/include/pixman-1"; libs="\$libs -lpixman-1" ;;
    --*) ;;
    *) echo "No package \$word" >&2; exit 1 ;;
  esac
done
for word in "\$@"; do
  case "\$word" in
    --cflags) printf '%s ' "-I\$prefix/include\$cflags" ;;
    --libs) printf '%s ' "-L\$prefix/lib\$libs" ;;
    --modversion) printf '%s ' "\$version" ;;
  esac
done
echo
EOF
chmod +x "$prefix/bin/pkg-config"
for name in ffi wayland-client wayland-cursor xkbcommon pixman-1; do
  echo "Built $prefix/lib/lib$name.a ($(wc -c < "$prefix/lib/lib$name.a" | tr -d ' ') bytes)"
done

# The test program, with the protocol of windows.
tools/wayland-scanner.py client-header ports/wayland/protocols/xdg-shell.xml "$work/obj/xdg-shell-client-protocol.h"
tools/wayland-scanner.py private-code ports/wayland/protocols/xdg-shell.xml "$work/obj/xdg-shell.c"
# shellcheck disable=SC2046
DELTA_ARCH="$ARCH" tools/delta-cc -O2 -std=gnu11 -Wall -Wextra -I "$work/obj" \
  $("$prefix/bin/pkg-config" --cflags pixman-1) -o "$work/libs" ports/wayland/test/libs.c "$work/obj/xdg-shell.c" \
  $("$prefix/bin/pkg-config" --libs wayland-cursor xkbcommon pixman-1)
echo "Built $work/libs ($(wc -c < "$work/libs" | tr -d ' ') bytes)"
echo "$work/libs=/system/apps/WaylandLibs.hsapp/exec" > "$work/install.txt"
