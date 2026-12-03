#!/bin/bash
set -euo pipefail

export PATH="/opt/homebrew/bin:$PATH"

ARCH="${ARCH:-x86_64}"
QEMU_DISPLAY="${QEMU_DISPLAY:-none}"

case "$ARCH" in i686) ARCH=x86 ;; amd64) ARCH=x86_64 ;; esac

# `./delta.sh run` creates this disk.
DISK=()
if [ -f "target/disk-$ARCH.img" ]; then
  DISK=(-drive "file=target/disk-$ARCH.img,format=raw,if=ide")
fi

case "$ARCH" in
  x86)
    KERNEL_IMG="${1:-target/kernel-x86.elf}"
    if [ ! -f "$KERNEL_IMG" ]; then
      ARCH=x86 ./delta.sh build
    fi
    echo "[qemu] Starting qemu-system-i386 ($KERNEL_IMG). Quit: Ctrl+A then X"
    exec qemu-system-i386 -M pc -m 256M -smp "${CPUS:-1}" -display "$QEMU_DISPLAY" -serial mon:stdio -no-reboot -rtc base=localtime ${DISK[@]+"${DISK[@]}"} -device intel-hda -device hda-output -kernel "$KERNEL_IMG"
    ;;
  x86_64)
    KERNEL_IMG="${1:-target/kernel-x86_64.mb.elf}"
    if [ ! -f "$KERNEL_IMG" ]; then
      ARCH=x86_64 ./delta.sh build
    fi
    echo "[qemu] Starting qemu-system-x86_64 ($KERNEL_IMG). Quit: Ctrl+A then X"
    exec qemu-system-x86_64 -M pc -m 512M -smp "${CPUS:-1}" -display "$QEMU_DISPLAY" -serial mon:stdio -no-reboot -rtc base=localtime ${DISK[@]+"${DISK[@]}"} -device intel-hda -device hda-output -kernel "$KERNEL_IMG"
    ;;
  *)
    echo "Unsupported ARCH='$ARCH' (use x86 or x86_64)" >&2
    exit 1
    ;;
esac
