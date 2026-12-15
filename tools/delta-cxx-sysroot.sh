#!/usr/bin/env bash
# Builds C++ standard library (libc++.a + include/c++/v1) for tools/delta-cxx:
#   tools/delta-cxx-sysroot.sh x86_64|x86 [path-to-llvm-project]
set -euo pipefail
cd "$(dirname "$0")/.."

arch="${1:-x86_64}"
llvm="${2:-${DELTA_LLVM_CXX:-$HOME/hollow-star-lab/llvm-libcxx}}"
if [ ! -d "$llvm/libcxx/include" ]; then
  echo "delta-cxx-sysroot: missing LLVM libcxx at $llvm" >&2
  echo "Clone with: git clone --depth 1 --filter=blob:none --sparse --branch llvmorg-18.1.3 https://github.com/llvm/llvm-project.git $llvm" >&2
  exit 1
fi

tools/delta-sysroot.sh "$arch" >/dev/null
root="target/delta-sysroot/$arch"
case "$arch" in
  x86_64) clang_target=(--target=x86_64-unknown-none-elf -mno-red-zone) ;;
  x86|i686) arch=x86; root="target/delta-sysroot/x86"; clang_target=(--target=i686-unknown-none-elf -march=i686) ;;
  *) echo "usage: tools/delta-cxx-sysroot.sh x86_64|x86 [llvm-dir]" >&2; exit 2 ;;
esac

tools_bin="$(rustc --print sysroot)/lib/rustlib/$(rustc -vV | awk '/^host:/ {print $2}')/bin"
cxx_inc="$root/include/c++/v1"
rm -rf "$cxx_inc" "$root/obj-cxx"
mkdir -p "$cxx_inc" "$root/obj-cxx"
cp -R "$llvm/libcxx/include/"* "$cxx_inc/"
cp "$llvm/libcxxabi/include/"*.h "$cxx_inc/" 2>/dev/null || true

cat > "$cxx_inc/__config_site" <<'EOF'
#ifndef _LIBCPP___CONFIG_SITE
#define _LIBCPP___CONFIG_SITE

#define _LIBCPP_ABI_VERSION 1
#define _LIBCPP_ABI_NAMESPACE __1
#define _LIBCPP_HARDENING_MODE_DEFAULT 2
#define _LIBCPP_DISABLE_AVAILABILITY
#define _LIBCPP_HAS_NO_EXCEPTIONS
#define _LIBCPP_HAS_NO_RTTI
#define _LIBCPP_HAS_THREAD_API_PTHREAD
#define _LIBCPP_HAS_NO_FILESYSTEM
#define _LIBCPP_HAS_NO_GLOBAL_FILESYSTEM_NAMESPACE
#define _LIBCPP_PROVIDES_DEFAULT_RUNE_TABLE
#define _LIBCPP_PSTL_CPU_BACKEND_SERIAL

#endif
EOF

cat > "$cxx_inc/__assertion_handler" <<'EOF'
#ifndef _LIBCPP___ASSERTION_HANDLER
#define _LIBCPP___ASSERTION_HANDLER
#include <__config>
#include <__verbose_abort>
#define _LIBCPP_ASSERTION_HANDLER(message) _LIBCPP_VERBOSE_ABORT("%s", message)
#endif
EOF

# Core libc++ sources needed for C++11/17 (containers, strings, streams, threads, new/delete).
sources=(
  algorithm.cpp
  any.cpp
  atomic.cpp
  bind.cpp
  charconv.cpp
  chrono.cpp
  condition_variable.cpp
  condition_variable_destructor.cpp
  error_category.cpp
  functional.cpp
  hash.cpp
  ios.cpp
  ios.instantiations.cpp
  iostream.cpp
  locale.cpp
  memory.cpp
  mutex.cpp
  mutex_destructor.cpp
  new.cpp
  new_handler.cpp
  new_helpers.cpp
  optional.cpp
  random.cpp
  shared_mutex.cpp
  stdexcept.cpp
  string.cpp
  strstream.cpp
  system_error.cpp
  thread.cpp
  valarray.cpp
  variant.cpp
  vector.cpp
  verbose_abort.cpp
)

cxx_flags=(
  "${clang_target[@]}" -std=c++20 -O2 -ffreestanding -nostdlibinc -nostdinc++ -fPIE
  -fno-exceptions -fno-rtti -fno-stack-protector -fno-asynchronous-unwind-tables
  -ffunction-sections -fdata-sections
  -D__hollow_star__ -D__delta__ -D_LIBCPP_BUILDING_LIBRARY -D_LIBCPP_DISABLE_VISIBILITY_ANNOTATIONS
  -isystem "$cxx_inc" -isystem "$root/include"
  -I "$llvm/libcxx/src" -I "$llvm/libcxx/src/include"
)

objects=()
for src in "${sources[@]}"; do
  path="$llvm/libcxx/src/$src"
  [ -f "$path" ] || continue
  obj="$root/obj-cxx/${src%.cpp}.o"
  "${DELTA_HOST_CXX:-clang++}" "${cxx_flags[@]}" -c "$path" -o "$obj"
  objects+=("$obj")
done

rm -f "$root/lib/libc++.a"
"$tools_bin/llvm-ar" rcs "$root/lib/libc++.a" "${objects[@]}"
echo "Built $root/lib/libc++.a (${#objects[@]} objects)"
