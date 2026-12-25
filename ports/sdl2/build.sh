#!/usr/bin/env bash
# Builds SDL 2.32.10 for Hollow Star OS with tools/delta-cc, and the test program SdlTest.
#
#   ports/sdl2/build.sh [x86_64|x86] [--pack|--wayland]
#
# With --wayland the result is in target/ports/sdl2-wayland-<arch>/ and uses the Wayland server, as SDL
# does on Linux: for programs that need Wayland themselves, and to test the server. It has no 3D there.
# SDL_VIDEODRIVER=hollowstar chooses the driver of this system again.
#
# The sources are downloaded once to target/ports/downloads (checked with SHA-256), patched with
# sdl2.patch and given the drivers in ports/sdl2/src (video and input through the desktop, sound
# through the audio server, threads, paths) and SDL_config.h. The result is in
# target/ports/sdl2-<arch>/:
#   prefix/lib/libSDL2.a, prefix/include/SDL2/*.h   the library and its headers
#   prefix/bin/sdl2-config                          flags for Makefiles: `sdl2-config --cflags --libs`
#   sdltest                                         /system/apps/SdlTest.hsapp/exec
# With --pack, SdlTest is also packed as target/ports/SdlTest-<arch>.hspkg.
#
# SDL is under the zlib license (LICENSE.txt in the sources, copied to prefix/share/licenses).
# Its sources are never committed here, only this recipe, the patch and the drivers.
set -euo pipefail
cd "$(dirname "$0")/../.."
ARCH="${1:-x86_64}"
PACK="${2:-}"
case "$ARCH" in
  x86_64) ;;
  x86|i686) ARCH=x86 ;;
  *) echo "usage: ports/sdl2/build.sh [x86_64|x86] [--pack|--wayland]" >&2; exit 2 ;;
esac
VERSION=2.32.10
SHA256=5f5993c530f084535c65a6879e9b26ad441169b3e25d789d83287040a9ca5165
URL="https://github.com/libsdl-org/SDL/releases/download/release-$VERSION/SDL2-$VERSION.tar.gz"
INSTALL=/system/apps/SdlTest.hsapp/exec

archive="target/ports/downloads/SDL2-$VERSION.tar.gz"
mkdir -p target/ports/downloads
if [ ! -f "$archive" ]; then
  echo "Downloading $URL"
  tools/fetch.sh "$archive.part" "$URL" "$SHA256"
  mv "$archive.part" "$archive"
fi
[ "$(shasum -a 256 "$archive" | cut -d' ' -f1)" = "$SHA256" ] || { echo "Wrong SHA-256: $archive" >&2; exit 1; }

work="target/ports/sdl2-$ARCH"
[ "$PACK" = "--wayland" ] && work="target/ports/sdl2-wayland-$ARCH"
src="$work/src"
prefix="$PWD/$work/prefix"
rm -rf "$work"
mkdir -p "$src" "$work/obj" "$prefix/lib" "$prefix/include/SDL2" "$prefix/bin" "$prefix/share/licenses/SDL2"
tar -xzf "$archive" -C "$src" --strip-components=1
patch -s -d "$src" -p1 < ports/sdl2/sdl2.patch
cp -R ports/sdl2/src/. "$src/src/"
cp ports/sdl2/SDL_config.h "$src/include/SDL_config.h"

# The C library and headers as they are now.
tools/delta-sysroot.sh "$ARCH" > /dev/null
llvm="$(rustc --print sysroot)/lib/rustlib/$(rustc -vV | awk '/^host:/ {print $2}')/bin"

# What SDL is made of here: the core, the renderers, and the drivers of this system.
sources=()
for pattern in 'src/*.c' 'src/atomic/*.c' 'src/audio/*.c' 'src/cpuinfo/*.c' 'src/dynapi/*.c' \
  'src/events/*.c' 'src/file/*.c' 'src/haptic/*.c' 'src/hidapi/SDL_hidapi.c' 'src/joystick/*.c' \
  'src/libm/*.c' 'src/locale/*.c' 'src/misc/*.c' 'src/power/*.c' 'src/render/*.c' \
  'src/render/software/*.c' 'src/render/opengles/*.c' 'src/render/opengles2/*.c' 'src/sensor/*.c' 'src/stdlib/*.c' 'src/thread/*.c' 'src/timer/*.c' \
  'src/video/*.c' 'src/video/yuv2rgb/*.c' \
  'src/audio/dummy/*.c' 'src/video/dummy/*.c' 'src/joystick/dummy/*.c' 'src/haptic/dummy/*.c' \
  'src/sensor/dummy/*.c' 'src/loadso/dummy/*.c' 'src/locale/dummy/*.c' 'src/misc/dummy/*.c' \
  'src/timer/unix/*.c' 'src/thread/pthread/SDL_sysmutex.c' 'src/thread/pthread/SDL_syscond.c' \
  'src/thread/pthread/SDL_systls.c' 'src/thread/generic/SDL_syssem.c' \
  'src/audio/hollowstar/*.c' 'src/video/hollowstar/*.c' 'src/filesystem/hollowstar/*.c' \
  'src/thread/hollowstar/*.c'; do
  for file in $src/$pattern; do
    [ -f "$file" ] && sources+=("$file")
  done
done

wayland_libs=()
wayland_flags=()
if [ "$PACK" = "--wayland" ]; then
  wayland="$PWD/target/ports/wayland-$ARCH/prefix"
  [ -f "$wayland/lib/libwayland-client.a" ] || ports/wayland/build.sh "$ARCH"
  # The C files of all protocols that SDL knows.
  mkdir -p "$src/src/video/wayland/protocols"
  for xml in "$src"/wayland-protocols/*.xml; do
    name="$(basename "$xml" .xml)"
    [ "$name" = wayland ] && continue
    tools/wayland-scanner.py client-header "$xml" "$src/src/video/wayland/protocols/$name-client-protocol.h"
    tools/wayland-scanner.py private-code "$xml" "$src/src/video/wayland/protocols/$name-protocol.c"
  done
  sources+=("$src"/src/video/wayland/*.c "$src"/src/video/wayland/protocols/*.c "$src"/src/core/unix/SDL_poll.c)
  wayland_flags=(-DSDL_VIDEO_DRIVER_WAYLAND=1 -DHAVE_MEMFD_CREATE=1 -DHAVE_POLL=1 -I "$wayland/include"
    -I "$src/src/video/wayland/protocols"
    -I "$src/src/video/wayland/without-egl")
  wayland_libs=(-L "$wayland/lib" -lwayland-cursor -lwayland-client -lffi -lxkbcommon)
fi

flags=(-O2 -std=gnu11 -I "$src/include" -DNDEBUG -Wno-unused-parameter -Wno-deprecated-declarations
  ${wayland_flags[@]+"${wayland_flags[@]}"})
jobs="$(sysctl -n hw.ncpu 2>/dev/null || nproc)"
log="$work/build.log"
: > "$log"
printf '%s\n' "${sources[@]}" | DELTA_ARCH="$ARCH" xargs -P "$jobs" -I{} sh -c '
  object="$1/obj/$(echo "$2" | sed "s|.*/src/src/||; s|/|_|g; s|\.c$|.o|")"
  shift 2
  file="$1"; shift
  tools/delta-cc "$@" -c "$file" -o "$object" 2>>"$0" || { echo "FAILED: $file" >> "$0"; exit 255; }
' "$log" "$work" {} {} "${flags[@]}" || { grep -B30 FAILED "$log" | tail -60 >&2; exit 1; }
rm -f "$prefix/lib/libSDL2.a"
"$llvm/llvm-ar" rcs "$prefix/lib/libSDL2.a" "$work"/obj/*.o
"$llvm/llvm-ar" rcs "$prefix/lib/libSDL2main.a"
cp "$src"/include/*.h "$prefix/include/SDL2/"
cp "$src/LICENSE.txt" "$prefix/share/licenses/SDL2/LICENSE.txt"
cat > "$prefix/bin/sdl2-config" <<EOF
#!/bin/sh
# sdl2-config for Hollow Star OS ($ARCH): use with CC=tools/delta-cc (DELTA_ARCH=$ARCH).
prefix="$prefix"
for option in "\$@"; do
  case "\$option" in
    --prefix) echo "\$prefix" ;;
    --version) echo "$VERSION" ;;
    --cflags) echo "-I\$prefix/include/SDL2 -D_REENTRANT" ;;
    --libs|--static-libs) echo "-L\$prefix/lib -lSDL2 -lGLESv1_CM ${wayland_libs[*]-}" ;;
    --gles2-libs) echo "-L\$prefix/lib -lSDL2 -lGLESv2 -lGLESv1_CM" ;;
  esac
done
EOF
chmod +x "$prefix/bin/sdl2-config"
echo "Built $prefix/lib/libSDL2.a ($(wc -c < "$prefix/lib/libSDL2.a" | tr -d ' ') bytes, ${#sources[@]} files)"

if [ "$PACK" = "--wayland" ]; then
  DELTA_ARCH="$ARCH" tools/delta-cc -O2 -std=gnu11 -I "$prefix/include/SDL2" -o "$work/sdltest" \
    ports/sdl2/test/sdltest.c -L "$prefix/lib" -lSDL2 -lGLESv1_CM "${wayland_libs[@]}"
  echo "$work/sdltest=/system/apps/SdlWayland.hsapp/exec" > "$work/install.txt"
  echo "Built $work/sdltest ($(wc -c < "$work/sdltest" | tr -d ' ') bytes)"
  exit 0
fi

# The test program: a window with drawing, keys, the mouse, a timer, a thread and a sound.
DELTA_ARCH="$ARCH" tools/delta-cc -O2 -std=gnu11 -I "$prefix/include/SDL2" -o "$work/sdltest" \
  ports/sdl2/test/sdltest.c -L "$prefix/lib" -lSDL2 -lGLESv1_CM
echo "Built $work/sdltest ($(wc -c < "$work/sdltest" | tr -d ' ') bytes)"
# The same for shaders (OpenGL ES 2.0): water, shadows, blur and more.
DELTA_ARCH="$ARCH" tools/delta-cc -O2 -std=gnu11 -I "$prefix/include/SDL2" -o "$work/shaders" \
  ports/sdl2/test/shaders.c -L "$prefix/lib" -lSDL2 -lGLESv2 -lGLESv1_CM
echo "Built $work/shaders ($(wc -c < "$work/shaders" | tr -d ' ') bytes)"
# And for OpenCL: ray tracing, path tracing, particles and a reaction.
DELTA_ARCH="$ARCH" tools/delta-cc -O2 -std=gnu11 -I "$prefix/include/SDL2" -o "$work/compute" \
  ports/sdl2/test/compute.c -L "$prefix/lib" -lSDL2 -lGLESv1_CM -lOpenCL
echo "Built $work/compute ($(wc -c < "$work/compute" | tr -d ' ') bytes)"
printf '%s\n' "$work/sdltest=$INSTALL" "$work/shaders=/system/apps/Shaders.hsapp/exec" \
  "$work/compute=/system/apps/Compute.hsapp/exec" > "$work/install.txt"

if [ "$PACK" = "--pack" ]; then
  manifest="$work/manifest.txt"
  printf 'name=sdltest-%s\nversion=%s\narch=%s\nauthor=Hollow Star OS (SDL: zlib license)\n' \
    "$ARCH" "$VERSION" "$ARCH" > "$manifest"
  printf 'description=Tests SDL 2: window, drawing, keys, mouse, timer, thread and sound\n' >> "$manifest"
  python3 tools/hspkg.py pack "target/ports/SdlTest-$ARCH.hspkg" "$manifest" "$(cat "$work/install.txt")"
fi
