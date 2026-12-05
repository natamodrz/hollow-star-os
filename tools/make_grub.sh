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

MODULES=(part_msdos part_gpt fat iso9660 chain search search_fs_file configfile normal test echo cpuid gzio multiboot2 reboot all_video progress)

# $1: platform of the modules, $2: format of the image, $3: package, $4: file.
make_image() {
  local platform="$1" format="$2" package="$3" file="$4" folder
  shift 4
  folder="$(modules "$platform" "$package")"
  if [ -z "$folder" ]; then
    echo "No GRUB modules for $platform, so $file is missing" >&2
    return
  fi
  "$MKIMAGE" -O "$format" -d "$folder" -p /hollow-star -c "$TOOLS/grub-early.cfg" -o "$OUT/$file" "${MODULES[@]}" "$@"
  if [ "$format" = "i386-pc" ]; then
    cp "$folder/boot.img" "$OUT/boot.img"
  fi
  echo "Built $OUT/$file"
}

make_image i386-pc i386-pc grub-pc-bin core.img biosdisk
# For CDs and DVDs started by a BIOS.
make_image i386-pc i386-pc-eltorito grub-pc-bin eltorito.img biosdisk
make_image x86_64-efi x86_64-efi grub-efi-amd64-bin BOOTX64.EFI
make_image i386-efi i386-efi grub-efi-ia32-bin BOOTIA32.EFI
