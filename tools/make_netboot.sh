#!/usr/bin/env bash
# Makes the GRUB images that computers load from the network: core.0 (BIOS), bootx64.efi and
# bootia32.efi (UEFI). They read their menu and the system with TFTP from `address`.
# Usage: tools/make_netboot.sh <folder> <address of the server>
set -euo pipefail

TOOLS="$(cd "$(dirname "$0")" && pwd)"
OUT="$1"
ADDRESS="$2"
MKIMAGE="$(command -v grub-mkimage || command -v grub2-mkimage || true)"
if [ -z "$MKIMAGE" ]; then
  echo "grub-mkimage not found. Run this on Linux (Debian/Ubuntu: apt install grub-common)." >&2
  exit 1
fi
TEMP="$(mktemp -d)"
trap 'rm -rf "$TEMP"' EXIT
mkdir -p "$OUT"

# GRUB modules of a platform, unpacked from their package if they are not installed.
modules() {
  local platform="$1" package="$2"
  if [ -f "/usr/lib/grub/$platform/moddep.lst" ]; then
    echo "/usr/lib/grub/$platform"
    return
  fi
  (cd "$TEMP" && apt-get download "$package" >/dev/null 2>&1 && dpkg -x "$package"_*.deb .) >&2 || true
  echo "$TEMP/usr/lib/grub/$platform"
}

MODULES=(tftp configfile normal test echo cpuid gzio multiboot2 reboot all_video progress)
PREFIX="(tftp,$ADDRESS)/hollow-star"

build() {
  local format="$1" platform="$2" package="$3" file="$4" folder
  shift 4
  folder="$(modules "$platform" "$package")"
  if [ ! -f "$folder/moddep.lst" ]; then
    echo "No GRUB modules for $platform, so $file is missing" >&2
    return
  fi
  "$MKIMAGE" -O "$format" -d "$folder" -p "$PREFIX" -o "$OUT/$file" "${MODULES[@]}" "$@"
  echo "Built $OUT/$file"
}

build i386-pc-pxe i386-pc grub-pc-bin core.0 pxe
build x86_64-efi x86_64-efi grub-efi-amd64-bin bootx64.efi efinet
build i386-efi i386-efi grub-efi-ia32-bin bootia32.efi efinet
