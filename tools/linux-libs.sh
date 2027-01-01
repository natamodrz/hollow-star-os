#!/usr/bin/env bash
# linux-libs.sh <folder>: builds the graphics libraries for programs made for Linux on x86_64
# (lin-compat/libs), with the names that those programs ask for. Needs no files of Linux: they use
# only a few functions of the C library that every program has. Objects go to <folder>/objects.
set -euo pipefail
cd "$(dirname "$0")/.."
out="${1:?usage: tools/linux-libs.sh <folder>}"
mkdir -p "$out/objects"
lld="$(rustc --print sysroot)/lib/rustlib/$(rustc -vV | awk '/^host:/ {print $2}')/bin/rust-lld"

for source in opencl gles2 egl egl_calls glx; do
  "${DELTA_HOST_CC:-clang}" --target=x86_64-unknown-linux-gnu -std=c11 -O2 -ffreestanding -fPIC \
    -fno-stack-protector -fno-asynchronous-unwind-tables -Wall -Wextra \
    -c "lin-compat/libs/$source.c" -o "$out/objects/$source.o"
done

# The driver of Vulkan, which programs find with lin-compat/files/vulkan.json.
for source in driver calls; do
  "${DELTA_HOST_CC:-clang}" --target=x86_64-unknown-linux-gnu -std=c11 -O2 -ffreestanding -fPIC \
    -fvisibility=hidden -fno-stack-protector -fno-asynchronous-unwind-tables -Wall -Wextra \
    -c "lin-compat/libs/vulkan/$source.c" -o "$out/objects/vulkan_$source.o"
done

library() {   # <name> <objects and options>
  local name="$1"
  shift
  "$lld" -flavor gnu -shared -soname "$name" -z now -z noexecstack --hash-style=gnu \
    -o "$out/$name" "$@"
}
library libOpenCL.so.1 "$out/objects/opencl.o" --version-script=lin-compat/libs/opencl.map
library libGLESv2.so.2 "$out/objects/gles2.o"
library libEGL.so.1 "$out/objects/egl.o" "$out/objects/egl_calls.o"
# libGL.so.1 has functions with the same names, which call these.
library libGLX.so.0 "$out/objects/glx.o" -Bsymbolic
library libvulkan_hollow.so "$out/objects/vulkan_driver.o" "$out/objects/vulkan_calls.o"
