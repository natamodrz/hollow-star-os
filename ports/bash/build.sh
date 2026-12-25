#!/usr/bin/env bash
# Builds GNU Bash 5.2.37 for Hollow Star OS with tools/delta-cc.
#
#   ports/bash/build.sh [x86_64|x86] [--pack]
#
# The sources are downloaded once to target/ports/downloads (checked with SHA-256) and built in
# target/ports/bash-<arch>/. The program is target/ports/bash-<arch>/bash and goes to
# /system/bin/bash, with /system/etc/bash.bashrc, which every interactive Bash reads first (PATH,
# prompt, BusyBox commands). Every disk of the system has it: Bash is the shell of the Terminal.
# With --pack it is also packed as target/ports/Bash-<arch>.hspkg.
#
# Readline uses the bundled termcap with the `TERMCAP` variable that the Terminal sets. Left out
# for now: job control, network redirections and floating point in `printf` (the patch).
#
# Bash is GPL-3.0-or-later, like the system. Its sources are never committed here, only this
# recipe and the patches.
set -euo pipefail
cd "$(dirname "$0")/../.."
ARCH="${1:-x86_64}"
PACK="${2:-}"
VERSION=5.2.37
SHA256=9599b22ecd1d5787ad7d3b7bf0c59f312b3396d1e281175dd1f8a4014da621ff
URL="https://ftp.gnu.org/gnu/bash/bash-$VERSION.tar.gz"
INSTALL=/system/bin/bash

archive="target/ports/downloads/bash-$VERSION.tar.gz"
mkdir -p target/ports/downloads
if [ ! -f "$archive" ]; then
  echo "Downloading $URL"
  tools/fetch.sh "$archive.part" "$URL" "$SHA256"
  mv "$archive.part" "$archive"
fi
[ "$(shasum -a 256 "$archive" | cut -d' ' -f1)" = "$SHA256" ] || { echo "Wrong SHA-256: $archive" >&2; exit 1; }

work="target/ports/bash-$ARCH"
rm -rf "$work"
mkdir -p "$work"
tar -xzf "$archive" -C "$work" --strip-components=1
for patch in ports/bash/*.patch; do
  [ -e "$patch" ] && patch -s -d "$work" -p1 < "$patch"
done

# The C library and headers as they are now.
tools/delta-sysroot.sh "$ARCH" > /dev/null
llvm="$(rustc --print sysroot)/lib/rustlib/$(rustc -vV | awk '/^host:/ {print $2}')/bin"
host=x86_64-pc-elf
[ "$ARCH" = x86 ] && host=i686-pc-elf
export DELTA_ARCH="$ARCH"
(
  cd "$work"
  # Answers that configure cannot find out by running programs.
  ac_cv_func_strtod=yes ac_cv_func_working_mktime=yes bash_cv_job_control_missing=present bash_cv_sys_named_pipes=missing \
  bash_cv_getcwd_malloc=yes bash_cv_func_sigsetjmp=present bash_cv_printf_a_format=no \
  bash_cv_wcwidth_broken=no bash_cv_func_strcoll_broken=no bash_cv_must_reinstall_sighandlers=no \
  bash_cv_func_ctype_nonascii=no bash_cv_dup2_broken=no bash_cv_opendir_not_robust=no \
  bash_cv_ulimit_maxfds=yes bash_cv_getenv_redef=yes bash_cv_unusable_rtsigs=no \
  bash_cv_termcap_lib=gnutermcap \
  ./configure --host="$host" --build="$(sh support/config.guess)" \
    CFLAGS="-O2 -fcommon" CC="$OLDPWD/tools/delta-cc" AR="$llvm/llvm-ar" RANLIB=true CC_FOR_BUILD="${HOSTCC:-clang}" \
    --without-bash-malloc --disable-nls \
    --disable-net-redirections --without-curses --enable-static-link > configure.log 2>&1 ||
    { tail -30 configure.log >&2; exit 1; }
  make -j"$(sysctl -n hw.ncpu 2>/dev/null || nproc)" bash > build.log 2>&1 ||
    { grep -E "error:|undefined symbol|\*\*\*" build.log | head -30 >&2; exit 1; }
)
echo "Built $work/bash ($(wc -c < "$work/bash" | tr -d ' ') bytes)"
cp ports/bash/bash.bashrc "$work/bash.bashrc"
# What goes where, for --pack and `PORTS=bash ./delta.sh usb`.
printf '%s\n' "$work/bash=$INSTALL" "$work/bash.bashrc=/system/etc/bash.bashrc" > "$work/install.txt"

if [ "$PACK" = "--pack" ]; then
  manifest="$work/manifest.txt"
  printf 'name=bash-%s\nversion=%s\narch=%s\nauthor=Free Software Foundation (GPL-3.0-or-later)\n' \
    "$ARCH" "$VERSION" "$ARCH" > "$manifest"
  printf 'description=GNU Bash, the Bourne Again SHell: bash script.sh, bash -c ...\n' >> "$manifest"
  # shellcheck disable=SC2046
  python3 tools/hspkg.py pack "target/ports/Bash-$ARCH.hspkg" "$manifest" $(cat "$work/install.txt")
fi
