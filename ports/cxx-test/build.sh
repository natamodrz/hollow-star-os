#!/usr/bin/env bash
# Builds CxxTest, the test of the C++ runtime of tools/delta-cxx (exceptions, RTTI, thread_local,
# threads, std::filesystem), as /system/apps/CxxTest.hsapp; the smoke test expects "C++ OK".
#
#   ports/cxx-test/build.sh [x86_64|x86]
#
# Builds the C++ library first (tools/delta-cxx-sysroot.sh) when it is missing or older than its
# recipe. That needs libcxx, libcxxabi and libunwind of llvm-project 18.1.3 in
# $DELTA_LLVM_CXX (default ~/hollow-star-lab/llvm-libcxx).
set -euo pipefail
cd "$(dirname "$0")/../.."
ARCH="${1:-x86_64}"
[ "$ARCH" = i686 ] && ARCH=x86
work="target/ports/cxx-test-$ARCH"
lib="target/delta-sysroot/$ARCH/lib/libc++.a"
mkdir -p "$work"
if [ ! -f "$lib" ] || [ tools/delta-cxx-sysroot.sh -nt "$lib" ] || [ userland/user-eh.ld -nt "$lib" ] ||
  [ ! -f "target/delta-sysroot/$ARCH/include/c++/v1/__config_site" ]; then
  tools/delta-cxx-sysroot.sh "$ARCH"
fi
DELTA_ARCH="$ARCH" tools/delta-cxx -O2 -std=c++17 -fexceptions -frtti -o "$work/cxxtest" \
  ports/cxx-test/cxxtest.cpp
echo "Built $work/cxxtest ($(wc -c < "$work/cxxtest" | tr -d ' ') bytes)"
printf '%s\n' "$work/cxxtest=/system/apps/CxxTest.hsapp/exec" > "$work/install.txt"
