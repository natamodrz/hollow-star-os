#!/usr/bin/env bash
# Builds what tools/delta-cc links against, for one architecture:
#   tools/delta-sysroot.sh x86_64|x86
# Result: target/delta-sysroot/<arch>/lib/libc.a (libdelta-posix: Rust and C part, libdelta, core),
# empty libm.a, libpthread.a, librt.a, libcrypt.a, libutil.a for build scripts that ask for them,
# and include/ (the headers of libdelta-posix).
set -euo pipefail
cd "$(dirname "$0")/.."

arch="${1:-x86_64}"
case "$arch" in
  x86_64) target=x86_64-unknown-none; clang_target=(--target=x86_64-unknown-none-elf -mno-red-zone) ;;
  x86|i686) arch=x86; target=i686-unknown-none; clang_target=(--target=i686-unknown-none-elf -march=i686) ;;
  *) echo "usage: tools/delta-sysroot.sh x86_64|x86" >&2; exit 2 ;;
esac
spec=(--target "$target")
[ "$arch" = x86 ] && spec=(--target targets/i686-unknown-none.json -Z json-target-spec)

root="target/delta-sysroot/$arch"
tools="$(rustc --print sysroot)/lib/rustlib/$(rustc -vV | awk '/^host:/ {print $2}')/bin"
mkdir -p "$root/lib" "$root/obj"
# The C headers are copied again; the C++ headers of tools/delta-cxx-sysroot.sh stay.
mkdir -p "$root/include"
find "$root/include" -mindepth 1 -maxdepth 1 ! -name c++ -exec rm -rf {} +
cp -R userland/libdelta-posix/include/. "$root/include/"

RUSTC_BOOTSTRAP=1 cargo build --quiet --release "${spec[@]}" -Z build-std=core \
  -Z build-std-features=compiler-builtins-mem -p libc-delta
objects=()
for source in userland/libdelta-posix/src/c/*.c; do
  object="$root/obj/$(basename "${source%.c}").o"
  "${DELTA_HOST_CC:-clang}" "${clang_target[@]}" -std=c11 -O2 -ffreestanding -nostdlibinc -fPIE \
    -fno-stack-protector -fno-asynchronous-unwind-tables -ffunction-sections -femulated-tls \
    -I "$root/include" -c "$source" -o "$object"
  objects+=("$object")
done
rm -f "$root/lib/libc.a"
"$tools/llvm-ar" qcsL "$root/lib/libc.a" "target/$target/release/libc_delta.a" "${objects[@]}"
# Build OpenGL ES 1.1 software library (libGLESv1_CM.a / libGL.a).
gles_opt=(-O3 -fno-math-errno)
[ "$arch" = x86 ] && gles_opt+=(-msse2 -mfpmath=sse)
"${DELTA_HOST_CC:-clang}" "${clang_target[@]}" -std=c11 "${gles_opt[@]}" -ffreestanding -nostdlibinc -fPIE \
  -fno-stack-protector -fno-asynchronous-unwind-tables -ffunction-sections -Wall -Wextra \
  -I "$root/include" -c userland/libdelta-posix/src/gles1.c -o "$root/obj/gles1.o"
rm -f "$root/lib/libGLESv1_CM.a" "$root/lib/libGL.a"
# A program can link both versions of OpenGL. The functions with the same names are then those of 2.0.
"$tools/llvm-objcopy" --wildcard --weaken-symbol='gl[A-Z]*' "$root/obj/gles1.o"
"$tools/llvm-ar" rcs "$root/lib/libGLESv1_CM.a" "$root/obj/gles1.o"
cp "$root/lib/libGLESv1_CM.a" "$root/lib/libGL.a"
# OpenGL ES 2.0 (libGLESv2.a). SDL looks for delta_gl2_get_proc only when it runs, so the linker must
# be told to take the library even if nothing else names it.
gles2_opt=(-O3 -fno-math-errno)
[ "$arch" = x86 ] && gles2_opt+=(-msse2 -mfpmath=sse -mstackrealign)
gles2=()
rm -f "$root"/obj/gles2-*.o      # so that a failed one is missed below
for part in glsl shade raster host gles2; do
  "${DELTA_HOST_CC:-clang}" "${clang_target[@]}" -std=c11 "${gles2_opt[@]}" -ffreestanding -nostdlibinc -fPIE \
    -fno-stack-protector -fno-asynchronous-unwind-tables -ffunction-sections -Wall -Wextra -Wno-psabi \
    -I "$root/include" -c "userland/libdelta-posix/src/gles2/$part.c" -o "$root/obj/gles2-$part.o" &
  gles2+=("$root/obj/gles2-$part.o")
done
wait
rm -f "$root/lib/libGLESv2.a" "$root/lib/libgles2_delta.a"
"$tools/llvm-ar" rcs "$root/lib/libgles2_delta.a" "${gles2[@]}"
echo "EXTERN(delta_gl2_get_proc) INPUT(-lgles2_delta)" > "$root/lib/libGLESv2.a"
# OpenCL 1.2 (libOpenCL.a).
cl=()
rm -f "$root"/obj/cl-*.o
for part in clc run host cl; do
  "${DELTA_HOST_CC:-clang}" "${clang_target[@]}" -std=gnu11 "${gles2_opt[@]}" -ffreestanding -nostdlibinc -fPIE \
    -fno-stack-protector -fno-asynchronous-unwind-tables -ffunction-sections -Wall -Wextra -Wno-psabi \
    -I "$root/include" -c "userland/libdelta-posix/src/cl/$part.c" -o "$root/obj/cl-$part.o" &
  cl+=("$root/obj/cl-$part.o")
done
wait
rm -f "$root/lib/libOpenCL.a"
"$tools/llvm-ar" rcs "$root/lib/libOpenCL.a" "${cl[@]}"
for empty in m pthread rt crypt util dl; do
  rm -f "$root/lib/lib$empty.a"
  "$tools/llvm-ar" rcs "$root/lib/lib$empty.a"
done
cp userland/user.ld "$root/lib/user.ld"
cp userland/user-eh.ld "$root/lib/user-eh.ld"
echo "$root"
