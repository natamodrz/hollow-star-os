#!/bin/bash
set -euo pipefail

# Builds the GRUB files for the USB stick. Needs `grub-mkimage` (Debian/Ubuntu: grub-common, macOS:
# i686-elf-grub). On Debian and Ubuntu, missing GRUB modules are downloaded to a temporary folder.
#
# Usage: tools/make_grub.sh [output folder, default target/grub]

TOOLS="$(cd "$(dirname "$0")" && pwd)"
OUT="${1:-$TOOLS/../target/grub}"
MKIMAGE="$(command -v grub-mkimage || command -v grub2-mkimage || command -v i686-elf-grub-mkimage || true)"
if [ -z "$MKIMAGE" ]; then
  echo "grub-mkimage not found (Debian/Ubuntu: apt install grub-common, macOS: brew install i686-elf-grub)" >&2
  exit 1
fi
PREFIX="$(cd "$(dirname "$(realpath "$MKIMAGE")")/.." && pwd)"

TEMP="$(mktemp -d)"
trap 'rm -rf "$TEMP"' EXIT
mkdir -p "$OUT"

# Prints the folder with the modules for a platform, if there is one.
modules() {
  local platform="$1" package="$2" folder
  for folder in "$PREFIX"/lib/grub "$PREFIX"/lib/*/grub /usr/lib/grub; do
    [ -f "$folder/$platform/moddep.lst" ] && echo "$folder/$platform" && return
  done
  if command -v apt-get >/dev/null && command -v dpkg >/dev/null; then
    (cd "$TEMP" && apt-get download "$package" && dpkg -x "$package"_*.deb .) >&2
    echo "$TEMP/usr/lib/grub/$platform"
  fi
}

MODULES=(part_msdos fat search search_fs_file configfile normal test echo cpuid gzio multiboot2 reboot all_video progress)

make_image() {
  local platform="$1" package="$2" file="$3" folder
  shift 3
  folder="$(modules "$platform" "$package")"
  if [ -z "$folder" ]; then
    echo "No GRUB modules for $platform, so $file is missing" >&2
    return
  fi
  "$MKIMAGE" -O "$platform" -d "$folder" -p /hollow-star -c "$TOOLS/grub-early.cfg" -o "$OUT/$file" "${MODULES[@]}" "$@"
  if [ "$platform" = "i386-pc" ]; then
    cp "$folder/boot.img" "$OUT/boot.img"
  fi
  echo "Built $OUT/$file"
}

make_image i386-pc grub-pc-bin core.img biosdisk
make_image x86_64-efi grub-efi-amd64-bin BOOTX64.EFI
make_image i386-efi grub-efi-ia32-bin BOOTIA32.EFI
