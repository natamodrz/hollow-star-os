#!/usr/bin/env bash
# Builds the game Neverball 1.6.0 for Hollow Star OS with tools/delta-cc.
#
#   ports/neverball/build.sh [x86_64|x86] [--pack]
#
# The sources of the game and of its libraries (zlib, libpng, libjpeg, libogg, libvorbis, SDL_ttf
# with FreeType) are downloaded once to target/ports/downloads (checked with SHA-256). The levels
# (.sol) are made from the maps with the program `mapc` of the game, which runs on this computer, so
# a C compiler for it is needed too (HOST_CC, default cc). The result is in
# target/ports/neverball-<arch>/:
#   app/          what belongs in Neverball.hsapp: the program `exec`, `data.pack` and licenses
#   install.txt   the same as `<file>=<path>` lines
# With --pack, all of it is also packed as target/ports/Neverball-<arch>.hspkg.
#
# Neverball is under the GPL, version 2 or later. Nothing of it is committed here, only this recipe
# and fs_hollowstar.c, which reads the files of the game from data.pack (made by pack.py).
set -euo pipefail
cd "$(dirname "$0")/../.."
ARCH="${1:-x86_64}"
PACK="${2:-}"
case "$ARCH" in
  x86_64) ;;
  x86|i686) ARCH=x86 ;;
  *) echo "usage: ports/neverball/build.sh [x86_64|x86] [--pack]" >&2; exit 2 ;;
esac
VERSION=1.6.0
INSTALL=/user/apps/Neverball.hsapp
HOST_CC="${HOST_CC:-cc}"
root="$PWD"
work="target/ports/neverball-$ARCH"
# Compiled levels are the same for both architectures and take a while.
host="target/ports/neverball-host"
downloads=target/ports/downloads
jobs="$(sysctl -n hw.ncpu 2>/dev/null || nproc)"

rm -rf "$work"
mkdir -p "$downloads" "$work/lib" "$work/include" "$work/obj" "$host/obj" "$host/sol"

# Name of the folder, SHA-256, address.
fetch() {
  local archive="$downloads/${3##*/}"
  if [ ! -f "$archive" ]; then
    echo "Downloading $3"
    tools/fetch.sh "$archive.part" "$3" "$2"
    mv "$archive.part" "$archive"
  fi
  [ "$(shasum -a 256 "$archive" | cut -d' ' -f1)" = "$2" ] || { echo "Wrong SHA-256: $archive" >&2; exit 1; }
  mkdir -p "$work/$1"
  tar -xzf "$archive" -C "$work/$1" --strip-components=1
}
fetch game 73fe63cca4f96e2d355480d03bc0b2904e83a0abdf65fe8c52db5cc3cca88fa0 \
  "https://neverball.org/neverball-$VERSION.tar.gz"
fetch ttf d48cbd1ce475b9e178206bf3b72d56b66d84d44f64ac05803328396234d67723 \
  https://github.com/libsdl-org/SDL_ttf/releases/download/release-2.22.0/SDL2_ttf-2.22.0.tar.gz
fetch png e804e465d4b109b5ad285a8fb71f0dd3f74f0068f91ce3cdfde618180c174925 \
  https://download.sourceforge.net/libpng/libpng-1.6.43.tar.gz
fetch jpeg 04705c110cb2469caa79fb71fba3d7bf834914706e9641a4589485c1f832565b \
  https://www.ijg.org/files/jpegsrc.v9f.tar.gz
fetch zlib 9a93b2b7dfdac77ceba5a558a580e74667dd6fede4585b91eefb60f03b72df23 \
  https://github.com/madler/zlib/releases/download/v1.3.1/zlib-1.3.1.tar.gz
fetch ogg 0eb4b4b9420a0f51db142ba3f9c64b333f826532dc0f48c6410ae51f4799b664 \
  https://downloads.xiph.org/releases/ogg/libogg-1.3.5.tar.gz
fetch vorbis 0e982409a9c3fc82ee06e08205b1355e5c6aa4c36bca58146ef399621b0ce5ab \
  https://downloads.xiph.org/releases/vorbis/libvorbis-1.3.7.tar.gz

# What the configure scripts would write.
cp "$work/png/scripts/pnglibconf.h.prebuilt" "$work/png/pnglibconf.h"
cp "$work/jpeg/jconfig.txt" "$work/jpeg/jconfig.h"
cat > "$work/ogg/include/ogg/config_types.h" <<'END'
#include <stdint.h>
typedef int16_t ogg_int16_t;
typedef uint16_t ogg_uint16_t;
typedef int32_t ogg_int32_t;
typedef uint32_t ogg_uint32_t;
typedef int64_t ogg_int64_t;
typedef uint64_t ogg_uint64_t;
END
# The desktop takes the title of a window when it opens.
sed -i.old 's/SDL_CreateWindow("",/SDL_CreateWindow(TITLE,/' "$work/game/share/video.c"
(cd "$work/game" && sh scripts/version.sh release "$VERSION" share/version.in.h share/version.h .version > /dev/null)

"ports/sdl2/build.sh" "$ARCH"
sdl="$root/target/ports/sdl2-$ARCH/prefix"
llvm="$(rustc --print sysroot)/lib/rustlib/$(rustc -vV | awk '/^host:/ {print $2}')/bin"

# compile <compiler> <folder for objects> <files> -- <options>: each file, several at once.
compile() {
  local cc="$1" out="$2" log files=()
  shift 2
  while [ "$1" != -- ]; do files+=("$1"); shift; done
  shift
  mkdir -p "$out"
  log="$out/build.log"
  : > "$log"
  printf '%s\n' "${files[@]}" | DELTA_ARCH="$ARCH" xargs -P "$jobs" -I{} sh -c '
    file="$3"; cc="$1"; out="$2"; shift 3
    $cc "$@" -c "$file" -o "$out/$(echo "$file" | sed "s|/|_|g; s|\.c$|.o|")" 2>>"$0" ||
      { echo "FAILED: $file" >> "$0"; exit 255; }
  ' "$log" "$cc" "$out" {} "$@" || { grep -B30 FAILED "$log" | tail -60 >&2; exit 1; }
}
# library <name> <files> -- <options>
library() {
  local name="$1"
  shift
  compile tools/delta-cc "$work/obj/$name" "$@"
  "$llvm/llvm-ar" rcs "$work/lib/lib$name.a" "$work/obj/$name"/*.o
}
plain=(-O2 -std=gnu11 -DNDEBUG -w)

zlib=("$work"/zlib/{adler32,compress,crc32,deflate,gzclose,gzlib,gzread,gzwrite,infback,inffast,inflate,inftrees,trees,uncompr,zutil}.c)
png=("$work"/png/{png,pngerror,pngget,pngmem,pngpread,pngread,pngrio,pngrtran,pngrutil,pngset,pngtrans,pngwio,pngwrite,pngwtran,pngwutil}.c)
jpeg=()
for file in "$work"/jpeg/j{aricom,comapi,utils,error,memmgr,memnobs}.c "$work"/jpeg/jc*.c "$work"/jpeg/jd*.c \
  "$work"/jpeg/j{fdct,idct}*.c "$work"/jpeg/jquant*.c; do
  jpeg+=("$file")
done
picture_flags=(-I "$work/zlib" -I "$work/png" -I "$work/jpeg" -DHAVE_UNISTD_H -DPNG_ARM_NEON_OPT=0 -DPNG_INTEL_SSE_OPT=0)
library z "${zlib[@]}" -- "${plain[@]}" "${picture_flags[@]}"
library png "${png[@]}" -- "${plain[@]}" "${picture_flags[@]}"
library jpeg "${jpeg[@]}" -- "${plain[@]}" "${picture_flags[@]}"
library ogg "$work"/ogg/src/{bitwise,framing}.c -- "${plain[@]}" -I "$work/ogg/include"
library vorbis "$work"/vorbis/lib/{analysis,bitrate,block,codebook,envelope,floor0,floor1,info,lookup,lpc,lsp,mapping0,mdct,psy,registry,res0,sharedbook,smallft,synthesis,vorbisfile,window}.c \
  -- "${plain[@]}" -I "$work/ogg/include" -I "$work/vorbis/include" -I "$work/vorbis/lib"
ft="$work/ttf/external/freetype"
library ttf "$work/ttf/SDL_ttf.c" \
  "$ft"/src/{autofit/autofit,base/ftbase,base/ftbbox,base/ftbitmap,base/ftdebug,base/ftfstype,base/ftgasp,base/ftglyph,base/ftgxval,base/ftinit,base/ftmm,base/ftotval,base/ftpatent,base/ftpfr,base/ftstroke,base/ftsynth,base/ftsystem,base/fttype1,base/ftwinfnt,bdf/bdf,cache/ftcache,cff/cff,cid/type1cid,gzip/ftgzip,lzw/ftlzw,pcf/pcf,pfr/pfr,psaux/psaux,pshinter/pshinter,psnames/psmodule,raster/raster,sdf/sdf,sfnt/sfnt,smooth/smooth,svg/svg,truetype/truetype,type1/type1,type42/type42,winfonts/winfnt}.c \
  -- "${plain[@]}" -DFT2_BUILD_LIBRARY -I "$ft/include" -I "$sdl/include/SDL2"

# The game itself.
game_flags=(-std=gnu99 -fcommon -O2 -DNDEBUG -w -I "$work/game/share" '-DCONFIG_USER=".neverball"'
  "-DCONFIG_DATA=\"$INSTALL/data\"" '-DCONFIG_LOCALE="./locale"' -DENABLE_NLS=0 "${picture_flags[@]}")
names() { # the objects of a list in the Makefile, as files
  sed -n "/^$1 := /,/[^\\\\]\$/p" "$work/game/Makefile" | grep -o '[a-z]*/[a-z0-9_]*\.o' |
    sed "s|^|$work/game/|; s|\.o\$|.c|"
}
game=("$work"/game/share/{solid_sim_sol,tilt_null,hmd_null}.c ports/neverball/fs_hollowstar.c)
while read -r file; do game+=("$file"); done < <(names BALL_OBJS)
# The game looks for the header of desktop OpenGL, and takes OpenGL ES if it finds that there. It
# forgets to name one function for it.
mkdir -p "$work/include/GL"
printf '#include <GLES/gl.h>\n#include <GLES/glext.h>\n' > "$work/include/GL/gl.h"
compile tools/delta-cc "$work/obj/game" "${game[@]}" -- "${game_flags[@]}" -I "$work/include" \
  -DglPointParameterf_=glPointParameterf -I "$sdl/include/SDL2" -I "$work/ttf" \
  -I "$work/ogg/include" -I "$work/vorbis/include"
app="$work/app"
mkdir -p "$app/licenses" "$work/data"
DELTA_ARCH="$ARCH" tools/delta-cc -o "$work/neverball" "$work"/obj/game/*.o -L "$work/lib" \
  -L "$sdl/lib" -lttf -lvorbis -logg -ljpeg -lpng -lz -lSDL2 -lGLESv1_CM -lm
"$llvm/llvm-strip" -o "$app/exec" "$work/neverball" 2>/dev/null || cp "$work/neverball" "$app/exec"
echo "Built $app/exec ($(wc -c < "$app/exec" | tr -d ' ') bytes)"

# Levels. Those of Neverputt, the other game in the archive, stay out.
data="$work/game/data"
for putt in "$data"/holes-*.txt; do
  name="${putt##*/holes-}"
  rm -rf "$data/map-${name%.txt}" "$data/shot-${name%.txt}" "$putt"
done
rm -f "$data/courses.txt"
if [ ! -f "$host/done" ]; then
  mapc=("$work/game/share/fs_stdio.c")
  while read -r file; do mapc+=("$file"); done < <(names MAPC_OBJS)
  compile "$HOST_CC" "$host/obj" "${zlib[@]}" "${png[@]}" "${jpeg[@]}" "${mapc[@]}" -- "${game_flags[@]}" -I "$sdl/include/SDL2"
  "$HOST_CC" -o "$host/mapc" "$host"/obj/*.o -lm
  (cd "$work/game" && find data -name '*.map' ! -name '*.autosave.map' -print0 |
    xargs -0 -P "$jobs" -I{} "$root/$host/mapc" {} data > "$root/$host/maps.log" 2>&1)
  (cd "$work/game" && find data -name '*.sol' | tar -cf "$root/$host/levels.tar" -T -)
  touch "$host/done"
fi
tar -xf "$host/levels.tar" -C "$work/game"

# The font with Chinese characters is large, and this version of the game speaks only English.
(cd "$data" && find . -type f ! -name '*.map' ! -name 'wqy-microhei*' | tar -cf - -T -) | tar -xf - -C "$work/data"
python3 ports/neverball/pack.py "$work/data" "$app/data.pack"
cp "$work/game/LICENSE.md" "$app/licenses/Neverball.md"
cp "$work"/game/doc/legal/* "$app/licenses/"
cp "$work/game/doc/authors.txt" "$work/game/doc/manual.txt" "$app/licenses/"
cp "$work/ttf/LICENSE.txt" "$app/licenses/SDL_ttf.txt"
cp "$ft/docs/FTL.TXT" "$app/licenses/FreeType.txt"
cp "$work/png/LICENSE" "$app/licenses/libpng.txt"
cp "$work/jpeg/README" "$app/licenses/libjpeg.txt"
cp "$work/zlib/LICENSE" "$app/licenses/zlib.txt"
cp "$work/ogg/COPYING" "$app/licenses/libogg.txt"
cp "$work/vorbis/COPYING" "$app/licenses/libvorbis.txt"
cp "$sdl/share/licenses/SDL2/LICENSE.txt" "$app/licenses/SDL2.txt"
(cd "$app" && find . -type f | sed 's|^\./||' | sort) | sed "s|.*|$app/&=$INSTALL/&|" > "$work/install.txt"
echo "Built $app ($(du -sk "$app" | cut -f1) KiB, $(wc -l < "$work/install.txt" | tr -d ' ') files)"

if [ "$PACK" = "--pack" ]; then
  manifest="$work/manifest.txt"
  printf 'name=neverball-%s\nversion=%s\narch=%s\nauthor=Neverball authors (GPL-2.0-or-later)\n' \
    "$ARCH" "$VERSION" "$ARCH" > "$manifest"
  printf 'description=Tilt the floor to roll a ball through 3D levels\n' >> "$manifest"
  files=()
  while read -r line; do files+=("$line"); done < "$work/install.txt"
  python3 tools/hspkg.py pack "target/ports/Neverball-$ARCH.hspkg" "$manifest" "${files[@]}"
fi
