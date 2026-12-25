#!/usr/bin/env bash
# Builds X11 for Hollow Star OS with tools/delta-cc: the libraries (libX11, libxcb, Xt, Xaw ...),
# Xwayland, xkbcomp, and the programs xeyes, xclock and xterm.
#
#   ports/x11/build.sh [x86_64|x86]
#
# The sources of ports/x11/sources.txt are downloaded once to target/ports/downloads (checked with
# SHA-256). The result is in target/ports/x11-<arch>/prefix; programs from Linux find the libraries
# with its lib/pkgconfig. Xwayland itself is compiled from a list of files here, because its Meson
# build is not needed for one fixed set of options.
#
# The libraries are built again only if this recipe or a header of the C library is different;
# programs are always linked again. KEEP=1 goes on after the last package that was built, for work
# on this recipe.
set -euo pipefail
cd "$(dirname "$0")/../.."
ROOT="$PWD"
ARCH="${1:-x86_64}"
case "$ARCH" in
  x86_64) host=x86_64-hollowstar-linux-gnu ;;
  x86|i686) ARCH=x86; host=i686-hollowstar-linux-gnu ;;
  *) echo "usage: ports/x11/build.sh [x86_64|x86]" >&2; exit 2 ;;
esac
export DELTA_ARCH="$ARCH"

port="$ROOT/ports/x11"
work="$ROOT/target/ports/x11-$ARCH"
prefix="$work/prefix"
way="$ROOT/target/ports/wayland-$ARCH/prefix"
log="$work/build.log"
inputs="$(cat "$port"/*.* "$port"/server/*.* "$port"/server/linux/* tools/delta-cc tools/wayland-scanner.py \
  $(find userland/libdelta-posix/include userland/libc-delta -name '*.h' | LC_ALL=C sort) | shasum -a 256)"
if [ ! "${KEEP:-}" ]; then
  if [ "$(cat "$work/inputs" 2> /dev/null)" = "$inputs" ]; then
    rm -f "$work"/done/{xkbcomp,xeyes,xclock,xterm}
  else
    rm -rf "$work"
  fi
fi
mkdir -p "$work/done" "$work/obj" "$prefix/lib/pkgconfig" "$prefix/include" "$prefix/bin" target/ports/downloads
: > "$log"
command -v pkg-config > /dev/null || { echo "ports/x11 needs pkg-config on this computer" >&2; exit 1; }
if [ ! -f "$way/lib/libwayland-client.a" ] || [ ports/wayland/build.sh -nt "$way/lib/libwayland-client.a" ]; then
  ports/wayland/build.sh "$ARCH"
fi
tools/delta-sysroot.sh "$ARCH" > /dev/null
llvm="$(rustc --print sysroot)/lib/rustlib/$(rustc -vV | awk '/^host:/ {print $2}')/bin"
jobs="$(sysctl -n hw.ncpu 2>/dev/null || nproc)"
export PKG_CONFIG_LIBDIR="$prefix/lib/pkgconfig:$prefix/share/pkgconfig" PKG_CONFIG_PATH=""
# There are only static libraries, so programs also need those that a library uses inside.
export PKG_CONFIG="pkg-config --static"

# unpack <name>: the archive of sources.txt that is called <name>-<version>, to $work/<name>
unpack() {
  local sum url archive
  read -r sum url < <(grep "/$1-[0-9.]*\.t[a-z.]*$" "$port/sources.txt")
  archive="target/ports/downloads/$(basename "$url")"
  if [ ! -f "$archive" ]; then
    echo "Downloading $url"
    tools/fetch.sh "$archive.part" "$url" "$sum"
    mv "$archive.part" "$archive"
  fi
  [ "$(shasum -a 256 "$archive" | cut -d' ' -f1)" = "$sum" ] || { echo "Wrong SHA-256: $archive" >&2; exit 1; }
  rm -rf "${work:?}/$1"
  mkdir -p "$work/$1"
  tar -xf "$archive" -C "$work/$1" --strip-components=1
  for patch in "$port/$1"-*.patch; do
    if [ -e "$patch" ]; then patch -s -d "$work/$1" -p1 < "$patch"; fi
  done
}

# built <name>: whether KEEP=1 can leave this package out
built() { [ -f "$work/done/$1" ]; }

# package <name> <configure options...>: the usual configure, make, make install
package() {
  local name="$1"
  shift
  built "$name" && return
  unpack "$name"
  # Answers about the system stay for the next packages, those about packages and flags do not.
  if [ -f "$work/config.cache" ]; then
    grep -vE '(ac_cv_env_|pkg_cv_|ac_cv_prog_|ac_cv_path_)' "$work/config.cache" > "$work/config.new" || true
    mv "$work/config.new" "$work/config.cache"
  fi
  (
    cd "$work/$name"
    ./configure --host="$host" --build="$(sh ./config.guess 2>/dev/null || echo x86_64-pc-linux-gnu)" \
      --prefix=/system --datadir=/system/share --sysconfdir=/system/etc --localstatedir=/run \
      --disable-shared --enable-static --disable-silent-rules \
      CC="$ROOT/tools/delta-cc" AR="$llvm/llvm-ar" RANLIB=true NM="$llvm/llvm-nm" STRIP=true \
      CC_FOR_BUILD="${HOSTCC:-clang}" CFLAGS="-O2 -Wno-everything -DXUSE_MTSAFE_PWDAPI -include limits.h ${FLAGS:-}" \
      CPPFLAGS="-I$prefix/include" LDFLAGS="-L$prefix/lib" --cache-file="$work/config.cache" "$@" > configure.log 2>&1 ||
      { echo "$name: configure failed" >&2; tail -30 configure.log >&2; exit 1; }
    make -k -j"$jobs" MAKEINFO=true ${TARGETS:-} > build.log 2>&1 ||
      { echo "$name: make failed" >&2; grep -E "error:|undefined symbol|\*\*\*" build.log | sort -u | head -40 >&2; exit 1; }
    [ "${TARGETS:-}" ] || make install DESTDIR="$work/install" > install.log 2>&1 ||
      { tail -20 install.log >&2; exit 1; }
  )
  # Installed for /system; the files that name that folder are for programs that are built next.
  if [ -d "$work/install/system" ]; then
    cp -R "$work/install/system/." "$prefix/"
    rm -rf "${work:?}/install"
    find "$prefix" -name '*.la' -delete
    for file in "$prefix"/lib/pkgconfig/*.pc "$prefix"/share/pkgconfig/*.pc; do
      [ -e "$file" ] && sed -i.old -e "s|^prefix=/system\$|prefix=$prefix|" -e "s|=/system/share|=$prefix/share|" "$file"
    done
    rm -f "$prefix"/lib/pkgconfig/*.old "$prefix"/share/pkgconfig/*.old
  fi
  touch "$work/done/$name"
  echo "Built $name"
}

# library <name> <flags> <files...>: compiles the files into $prefix/lib/lib<name>.a
library() {
  local name="$1" flags="$2"
  shift 2
  mkdir -p "$work/obj/$name"
  : > "$log"
  # The flags have no spaces inside.
  # shellcheck disable=SC2086
  printf '%s\n' "$@" | xargs -P "$jobs" -I{} sh -c '
    log="$1"; objects="$2"; file="$3"; shift 3
    tools/delta-cc "$@" -c "$file" -o "$objects/$(echo "${file#*/target/ports/}" | tr / _).o" 2>>"$log" ||
      { echo "FAILED: $file" >> "$log"; exit 1; }
  ' sh "$log" "$work/obj/$name" {} -O2 -std=gnu11 -Wno-everything $flags || true
  if grep -q FAILED "$log"; then grep -E "FAILED|error:" "$log" | sed "s|$work/||g" | sort -u | head -70 >&2; exit 1; fi
  "$llvm/llvm-ar" rcs "$prefix/lib/lib$name.a" "$work/obj/$name"/*.o
}

# described <name> <version> <libraries> [<needed packages>]: its file for pkg-config
described() {
  printf 'prefix=%s\nName: %s\nDescription: %s\nVersion: %s\nRequires: %s\nLibs: -L${prefix}/lib %s\nCflags: -I${prefix}/include\n' \
    "$prefix" "$1" "$1" "$2" "${4:-}" "$3" > "$prefix/lib/pkgconfig/$1.pc"
}

# The protocol.
package xorgproto
package xtrans
if ! built xcb-proto; then
  package xcb-proto PYTHON="$(command -v python3)"
fi

# The libraries that every program needs.
package libXau
package libXdmcp ac_cv_lib_bsd_arc4random_buf=no
package libxcb --disable-devel-docs --without-doxygen
package libX11 --disable-ipv6 --disable-specs --disable-xf86bigfont --without-xmlto --without-fop --enable-malloc0returnsnull \
  --with-keysymdefdir="$prefix/include/X11"
for name in libXext libXrender libXfixes libXi; do
  package "$name" --disable-specs --without-xmlto --without-fop --enable-malloc0returnsnull
done

# What toolkits and the server need besides.
if ! built zlib; then
  unpack zlib
  library z "-I$work/zlib -DHAVE_UNISTD_H" \
    "$work"/zlib/{adler32,compress,crc32,deflate,gzclose,gzlib,gzread,gzwrite,infback,inffast,inflate,inftrees,trees,uncompr,zutil}.c
  cp "$work"/zlib/{zlib,zconf}.h "$prefix/include/"
  described zlib 1.3.1 -lz
  touch "$work/done/zlib"
  echo "Built zlib"
fi
for name in libICE libSM libXt libXmu libXpm libXaw; do
  package "$name" --disable-docs --disable-specs --without-xmlto --without-fop --without-libuuid \
    --disable-ipv6 --enable-malloc0returnsnull --disable-open-zfile --with-appdefaultdir=/system/share/X11/app-defaults
done
if ! built libxkbfile; then
  unpack libxkbfile
  library xkbfile "-I$work/libxkbfile/include -I$work/libxkbfile/include/X11/extensions -I$prefix/include -DHAVE_STRNDUP" "$work"/libxkbfile/src/*.c
  cp "$work"/libxkbfile/include/X11/extensions/*.h "$prefix/include/X11/extensions/"
  described xkbfile 1.2.0 -lxkbfile x11
  touch "$work/done/libxkbfile"
  echo "Built libxkbfile"
fi
if ! built libxcvt; then
  unpack libxcvt
  library xcvt "-I$work/libxcvt/include" "$work/libxcvt/lib/libxcvt.c"
  cp -R "$work/libxcvt/include/libxcvt" "$prefix/include/"
  touch "$work/done/libxcvt"
  echo "Built libxcvt"
fi
package libfontenc --with-encodingsdir=/system/share/fonts/X11/encodings
# Without FreeType: the server has the fonts "fixed" and "cursor" inside, and reads PCF files.
package libXfont2 --disable-freetype --disable-fc --disable-devel-docs --without-xmlto --without-fop
FLAGS="-DHAVE_STRCASECMP" package xkbcomp --with-xkb-config-root=/system/share/X11/xkb

# Xwayland, from the lists in its Meson files.
if ! built xwayland; then
  unpack xwayland
  unpack wayland-protocols
  xw="$work/xwayland"
  protocols="$work/wayland-protocols"
  scanned="$work/obj/protocols"
  mkdir -p "$scanned"
  cp "$port"/server/*.h "$port/server/sha1.c" "$scanned/"
  cp -R "$port/server/linux" "$scanned/"
  for xml in "$port/server/wl-fixes.xml" "$protocols"/stable/{viewporter/viewporter,xdg-shell/xdg-shell}.xml \
    "$protocols"/staging/{drm-lease/drm-lease-v1,xwayland-shell/xwayland-shell-v1,tearing-control/tearing-control-v1}.xml \
    "$protocols"/staging/{fractional-scale/fractional-scale-v1,linux-drm-syncobj/linux-drm-syncobj-v1}.xml \
    "$protocols/staging/xdg-system-bell/xdg-system-bell-v1.xml" \
    "$protocols"/unstable/{pointer-constraints/pointer-constraints,relative-pointer/relative-pointer}-unstable-v1.xml \
    "$protocols"/unstable/{pointer-gestures/pointer-gestures,tablet/tablet,xdg-output/xdg-output}-unstable-v[12].xml \
    "$protocols"/unstable/{xwayland-keyboard-grab/xwayland-keyboard-grab,linux-dmabuf/linux-dmabuf}-unstable-v1.xml \
    "$protocols"/unstable/{keyboard-shortcuts-inhibit/keyboard-shortcuts-inhibit,primary-selection/primary-selection}-unstable-v1.xml; do
    [ -f "$xml" ] || continue
    name="$(basename "$xml" .xml)"
    tools/wayland-scanner.py client-header "$xml" "$scanned/$name-client-protocol.h"
    tools/wayland-scanner.py private-code "$xml" "$scanned/$name-protocol.c"
  done
  include="-include sys/utsname.h -include $scanned/wl-fixes-client-protocol.h -DHAVE_DIX_CONFIG_H -DCLIENTIDS -I$scanned"
  for folder in . Xext Xi composite damageext fb mi miext/damage miext/sync dbe dri3 include present randr render xfixes hw/xwayland; do
    include="$include -I$xw/$folder"
  done
  include="$include -I$prefix/include -I$prefix/include/X11 -I$way/include -I$way/include/pixman-1"
  files=("$scanned"/*.c)
  # Every C file of these folders, without those for what is left out.
  for folder in composite damageext dbe dix fb hw/xwayland mi miext/damage miext/sync os present randr record render xfixes xkb Xext Xi; do
    for file in "$xw/$folder"/*.c; do
      case "$folder/$(basename "$file")" in
        hw/xwayland/xwayland-glamor*|hw/xwayland/xwayland-dmabuf.c|hw/xwayland/xwayland-xtest.c) ;;
        miext/sync/misyncshm.c|os/busfault.c|os/reallocarray.c|os/str*.c|os/xserver_poll.c|os/xdmcp.c) ;;
        Xext/shm.c|Xext/xf86bigfont.c|Xext/security.c|Xext/xselinux*|Xext/xv*) ;;
        *) files+=("$file") ;;
      esac
    done
  done
  library xserver "$include" "${files[@]}"
  touch "$work/done/xwayland"
  echo "Compiled Xwayland"
fi
tools/delta-cc -O2 -o "$prefix/bin/Xwayland" -Wl,--whole-archive "$prefix/lib/libxserver.a" -Wl,--no-whole-archive \
  -L"$prefix/lib" -L"$way/lib" -lXfont2 -lfontenc -lxkbfile -lX11 -lxcb -lXau -lXdmcp -lxcvt -lz \
  -lwayland-client -lffi -lpixman-1 -lm 2> "$work/link.log" || { grep -E "error" "$work/link.log" | sort | uniq | head -50 >&2; exit 1; }

# Smooth fonts, which a program draws itself.
if ! built freetype; then
  unpack freetype
  ft="$work/freetype/src"
  files=("$ft"/base/ft{system,init,debug,base,bbox,bdf,bitmap,cid,fstype,gasp,glyph,gxval,mm,otval,patent,pfr,stroke,synth,type1,winfnt}.c)
  files+=("$ft"/{autofit/autofit,bdf/bdf,cff/cff,cid/type1cid,gzip/ftgzip,lzw/ftlzw,pcf/pcf,pfr/pfr,psaux/psaux,pshinter/pshinter}.c)
  files+=("$ft"/{hvf/hvf,psnames/psmodule,raster/raster,sfnt/sfnt,smooth/smooth,svg/svg,sdf/sdf,truetype/truetype,type1/type1,type42/type42}.c)
  files+=("$ft/winfonts/winfnt.c")
  library freetype "-I$work/freetype/include -DFT2_BUILD_LIBRARY" "${files[@]}"
  mkdir -p "$prefix/include/freetype2"
  cp -R "$work/freetype/include/." "$prefix/include/freetype2/"
  described freetype2 26.5.20 -lfreetype
  sed -i.old 's|/include$|/include/freetype2|' "$prefix/lib/pkgconfig/freetype2.pc"
  rm -f "$prefix/lib/pkgconfig/freetype2.pc.old"
  touch "$work/done/freetype"
  echo "Built freetype"
fi
package expat --without-xmlwf --without-examples --without-tests --without-docbook
mkdir -p "$work/tools"
install -m 755 "$port/gperf.py" "$work/tools/gperf"
# Answers that configure cannot find by itself: locales are always "C", and nothing is a network folder.
FLAGS="-include $port/fontconfig-compat.h" PATH="$work/tools:$PATH" package fontconfig ac_cv_va_copy=C99 \
  ac_cv_func_uselocale=yes ac_cv_func_fstatfs=no --disable-docs --disable-nls --disable-cache-build --disable-iconv \
  --with-default-fonts=/system/share/fonts --with-add-fonts=no --with-cache-dir=/tmp/fontconfig \
  --with-baseconfigdir=/system/share/fontconfig --with-configdir=/system/share/fontconfig/conf.d
package libXft

# Programs.
for name in xeyes xclock; do
  package "$name" --disable-docs --without-xft --without-xkb --with-appdefaultdir=/system/share/X11/app-defaults
done
if ! built xterm; then
  curses="$ROOT/target/ports/ncurses-$ARCH/prefix"
  [ -f "$curses/lib/libncursesw.a" ] || ports/ncurses/build.sh "$ARCH"
  cp "$curses/lib/libncursesw.a" "$prefix/lib/libncurses.a"
fi
FLAGS="-I${curses:-}/include/ncursesw -I${curses:-}/include -DUSE_POSIX_TERMIOS -DUSE_SYSV_PGRP" \
  package xterm --target="$host" --enable-freetype --disable-setuid --disable-setgid --disable-luit --disable-desktop --without-xinerama \
  --with-app-defaults=/system/share/X11/app-defaults --with-own-terminfo=/system/share/terminfo --with-tty-group=root \
  --with-utempter=no --disable-pty-handshake --enable-256-color --disable-imake --with-x \
  LIBS="-lXft -lfontconfig -lfreetype -lexpat -lXrender -lXaw7 -lXmu -lXt -lSM -lICE -lXpm -lXext -lX11 -lxcb -lXau -lXdmcp -lncurses"

# What libX11, Xwayland and the programs read below /system/share/X11.
root="$work/root"
rm -rf "$root"
mkdir -p "$root/bin" "$root/share/X11/xkb/rules" "$root/share/X11/xkb"/{symbols,geometry} "$root/share/X11/locale/en_US.UTF-8"
unpack xkeyboard-config
(cd "$work/xkeyboard-config" && PYTHONPATH="$PWD" python3 -m rules.generator rules --ruleset evdev --version v2 \
  --output "$root/share/X11/xkb/rules/evdev" rules/rules.in)
for folder in keycodes types compat; do
  cp -R "$work/xkeyboard-config/$folder" "$root/share/X11/xkb/"
  rm -rf "$root/share/X11/xkb/$folder"/{README,meson.build,*_vndr}
done
for name in altwin capslock compose ctrl empty eurosign grab group inet keypad kpdl latin level2 level3 level5 nbsp pc shift \
  srvr_ctrl terminate typo rupeesign us at be br ca ch cz de dk es fi fr gb gr hu ie il it jp latam nl no pl pt ro ru se sk tr ua; do
  cp "$work/xkeyboard-config/symbols/$name" "$root/share/X11/xkb/symbols/"
done
# The other files describe the shapes of special keyboards.
cp "$work/xkeyboard-config/geometry/pc" "$root/share/X11/xkb/geometry/"
# Texts are UTF-8 everywhere, so the other encodings are left out.
cp -R "$prefix/share/X11/locale"/{C,locale.alias,locale.dir,compose.dir} "$root/share/X11/locale/"
cp "$prefix/share/X11/locale/en_US.UTF-8/XLC_LOCALE" "$root/share/X11/locale/en_US.UTF-8/"
cp "$prefix/share/X11/XErrorDB" "$root/share/X11/"
mkdir -p "$root/share/licenses/x11"
for name in xwayland libX11 libxcb libXext libXfont2 libfontenc libxkbfile xkbcomp xeyes xkeyboard-config libXft fontconfig expat; do
  cp "$work/$name/COPYING" "$root/share/licenses/x11/$name.txt"
done
for name in Xwayland xkbcomp xeyes; do
  "$llvm/llvm-strip" -o "$root/bin/$name" "$prefix/bin/$name"
done
cp "$work/freetype/docs/FTL.TXT" "$root/share/licenses/x11/freetype.txt"
# Two kinds of the monospace font of the system: smooth for Xft, and with one bit for a pixel for the server.
mkdir -p "$root/share/fonts/truetype" "$root/share/fontconfig"
cp "$port/fonts.conf" "$root/share/fontconfig/"
cargo run --quiet --target "$(rustc -vV | awk '/^host:/ {print $2}')" -p libdelta-ui --example ttf \
  "$root"/share/fonts/truetype/HollowStarMono-{Regular,Bold}.ttf
mkdir -p "$root/share/fonts/X11/misc" "$root/share/X11/app-defaults"
font="$(cargo run --quiet --target "$(rustc -vV | awk '/^host:/ {print $2}')" -p libdelta-ui --example bdf \
  "$root/share/fonts/X11/misc/mono.bdf")"
printf '1\nmono.bdf %s\n' "$font" > "$root/share/fonts/X11/misc/fonts.dir"
printf 'mono %s\n' "$font" > "$root/share/fonts/X11/misc/fonts.alias"
# Names of menus, and our own settings behind them. Packages may not write to this folder.
grep -v 'menuLabel.font' "$work/xterm/XTerm.ad" | sed '/^!/d' | cat - "$port/xterm.ad" > "$root/share/X11/app-defaults/XTerm"
sed '/^!/d' "$work/xclock/app-defaults/XClock" | cat - "$port/xclock.ad" > "$root/share/X11/app-defaults/XClock"
(cd "$root" && find . -type f | LC_ALL=C sort | cut -c3-) | sed "s|.*|$root/&=/system/&|" > "$work/install.txt"

# xterm and xclock are packages of their own.
more="$work/programs"
rm -rf "$more"
mkdir -p "$more"
for name in xterm xclock; do "$llvm/llvm-strip" -o "$more/$name" "$prefix/bin/$name"; done
# hspkg <name> <program> <version> <description> <author>: target/ports/<name>-<arch>.hspkg
hspkg() {
  printf 'name=%s-%s\nversion=%s\narch=%s\nauthor=%s\ndescription=%s\npermissions=files\n' \
    "$2" "$ARCH" "$3" "$ARCH" "$5" "$4" > "$more/$2.manifest"
  python3 tools/hspkg.py pack "$ROOT/target/ports/$1-$ARCH.hspkg" "$more/$2.manifest" \
    "$more/$2=/user/apps/$1.hsapp/exec"
}
hspkg XTerm xterm 415 "Terminal for X11" "Thomas E. Dickey and others"
hspkg XClock xclock 1.2.1 "Clock for X11" "The X.Org Foundation"
echo "$inputs" > "$work/inputs"
