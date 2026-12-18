#!/usr/bin/env bash
# Builds the C++ standard library for tools/delta-cxx:
#   tools/delta-cxx-sysroot.sh x86_64|x86 [path-to-llvm-project]
# Result in target/delta-sysroot/<arch>/: include/c++/v1 (headers) and lib/libc++.a, which holds
# libc++ (with exceptions, RTTI, threads and std::filesystem), libc++abi (exceptions, RTTI,
# demangling) and libunwind (DWARF unwinding over the .eh_frame that user-eh.ld keeps).
# Needs libcxx, libcxxabi and libunwind of llvm-project 18.1.3 (Apache-2.0 WITH LLVM-exception).
# Programs choose with -fexceptions/-frtti; tools/delta-cxx defaults to -fno-exceptions -fno-rtti.
set -euo pipefail
cd "$(dirname "$0")/.."

arch="${1:-x86_64}"
llvm="${2:-${DELTA_LLVM_CXX:-$HOME/hollow-star-lab/llvm-libcxx}}"
if [ ! -d "$llvm/libcxx/include" ]; then
  echo "delta-cxx-sysroot: missing LLVM libcxx at $llvm" >&2
  echo "Clone with: git clone --depth 1 --filter=blob:none --sparse --branch llvmorg-18.1.3 https://github.com/llvm/llvm-project.git $llvm" >&2
  echo "then: git -C $llvm sparse-checkout set libcxx libcxxabi libunwind" >&2
  exit 1
fi
if [ ! -d "$llvm/libunwind/src" ]; then
  echo "delta-cxx-sysroot: missing libunwind; run: git -C $llvm sparse-checkout add libunwind" >&2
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
mkdir -p "$cxx_inc" "$root/obj-cxx/abi" "$root/obj-cxx/unwind" "$root/obj-cxx/fs"
cp -R "$llvm/libcxx/include/"* "$cxx_inc/"
cp "$llvm/libcxxabi/include/"*.h "$cxx_inc/" 2>/dev/null || true

# Exceptions and RTTI are not fixed here: libc++ follows -fexceptions / -frtti of each file.
cat > "$cxx_inc/__config_site" <<'EOF'
#ifndef _LIBCPP___CONFIG_SITE
#define _LIBCPP___CONFIG_SITE

#define _LIBCPP_ABI_VERSION 1
#define _LIBCPP_ABI_NAMESPACE __1
#define _LIBCPP_HARDENING_MODE_DEFAULT 2
#define _LIBCPP_DISABLE_AVAILABILITY
#define _LIBCPP_HAS_THREAD_API_PTHREAD
#define _LIBCPP_PROVIDES_DEFAULT_RUNE_TABLE
#define _LIBCPP_PSTL_CPU_BACKEND_SERIAL
#define _LIBCPP_HAS_NO_TIME_ZONE_DATABASE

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

# libc++: containers, strings, streams, threads, exceptions, std::filesystem, new/delete.
sources=(
  algorithm.cpp any.cpp atomic.cpp bind.cpp call_once.cpp charconv.cpp chrono.cpp
  condition_variable.cpp condition_variable_destructor.cpp error_category.cpp exception.cpp
  fstream.cpp functional.cpp future.cpp hash.cpp ios.cpp ios.instantiations.cpp iostream.cpp locale.cpp
  memory.cpp mutex.cpp mutex_destructor.cpp new.cpp new_handler.cpp new_helpers.cpp optional.cpp
  ostream.cpp random.cpp regex.cpp shared_mutex.cpp stdexcept.cpp string.cpp strstream.cpp
  system_error.cpp thread.cpp typeinfo.cpp valarray.cpp variant.cpp vector.cpp verbose_abort.cpp
  filesystem/directory_entry.cpp filesystem/directory_iterator.cpp filesystem/filesystem_clock.cpp
  filesystem/filesystem_error.cpp filesystem/operations.cpp filesystem/path.cpp
)
# libc++abi without the parts libdelta-posix already has (cxxabi.c: guards, pure virtual,
# __cxa_atexit) and without its new/delete (libc++ has them).
abi_sources=(
  abort_message.cpp cxa_aux_runtime.cpp cxa_default_handlers.cpp cxa_demangle.cpp
  cxa_exception.cpp cxa_exception_storage.cpp cxa_handlers.cpp cxa_personality.cpp
  cxa_thread_atexit.cpp cxa_vector.cpp fallback_malloc.cpp private_typeinfo.cpp
  stdlib_exception.cpp stdlib_stdexcept.cpp stdlib_typeinfo.cpp
)
unwind_sources=(libunwind.cpp UnwindLevel1.c UnwindLevel1-gcc-ext.c UnwindRegistersRestore.S
  UnwindRegistersSave.S)

common=("${clang_target[@]}" -O2 -ffreestanding -nostdlibinc -fPIE -femulated-tls
  -fno-stack-protector -ffunction-sections -fdata-sections -D__hollow_star__ -D__delta__)
cxx_flags=(
  "${common[@]}" -std=c++20 -nostdinc++ -fexceptions -frtti -funwind-tables
  -D_LIBCPP_BUILDING_LIBRARY -D_LIBCPP_DISABLE_VISIBILITY_ANNOTATIONS -DLIBCXX_BUILDING_LIBCXXABI
  -D_LIBCPP_REMOVE_TRANSITIVE_INCLUDES
  -isystem "$cxx_inc" -isystem "$root/include"
  -I "$llvm/libcxx/src" -I "$llvm/libcxx/src/include" -I "$llvm/libcxxabi/include"
)
abi_flags=("${cxx_flags[@]}" -D_LIBCXXABI_BUILDING_LIBRARY -DLIBCXXABI_USE_LLVM_UNWINDER
  -D_LIBCXXABI_DISABLE_VISIBILITY_ANNOTATIONS -I "$llvm/libunwind/include")
unwind_flags=("${common[@]}" -funwind-tables -fno-exceptions -fno-rtti
  -D_LIBUNWIND_IS_BAREMETAL -D_LIBUNWIND_HAS_NO_THREADS -D_LIBUNWIND_DISABLE_VISIBILITY_ANNOTATIONS
  -DNDEBUG -isystem "$root/include" -I "$llvm/libunwind/include")

log="$root/obj-cxx/build.log"
: > "$log"
compile() { # <flags...> -- <source> <object>
  local flags=() source object
  while [ "$1" != -- ]; do flags+=("$1"); shift; done
  source="$2" object="$3"
  case "$source" in
    *.c) "${DELTA_HOST_CC:-clang}" "${flags[@]}" -std=c11 -c "$source" -o "$object" 2>>"$log" ;;
    *.S) "${DELTA_HOST_CC:-clang}" "${flags[@]}" -c "$source" -o "$object" 2>>"$log" ;;
    *) "${DELTA_HOST_CXX:-clang++}" "${flags[@]}" -c "$source" -o "$object" 2>>"$log" ;;
  esac || { echo "delta-cxx-sysroot: failed: $source" >&2; tail -30 "$log" >&2; exit 1; }
}

# remove_all of libc++ walks folders with openat/fdopendir on descriptors of folders, which this
# system does not have; it uses the directory iterator instead, as on Windows.
sed 's/^#if defined(_LIBCPP_WIN32API) || defined(__MVS__)$/#if defined(_LIBCPP_WIN32API) || defined(__MVS__) || defined(__hollow_star__)/' \
  "$llvm/libcxx/src/filesystem/operations.cpp" > "$root/obj-cxx/fs/operations.cpp"
grep -q '__hollow_star__' "$root/obj-cxx/fs/operations.cpp" || { echo "delta-cxx-sysroot: operations.cpp changed" >&2; exit 1; }

objects=()
for src in "${sources[@]}"; do
  obj="$root/obj-cxx/$(echo "${src%.cpp}" | tr / _).o"
  path="$llvm/libcxx/src/$src"
  [ "$src" = filesystem/operations.cpp ] && path="$root/obj-cxx/fs/operations.cpp"
  compile "${cxx_flags[@]}" -I "$llvm/libcxx/src/filesystem" -- "$path" "$obj"
  objects+=("$obj")
done
for src in "${abi_sources[@]}"; do
  obj="$root/obj-cxx/abi/${src%.cpp}.o"
  compile "${abi_flags[@]}" -- "$llvm/libcxxabi/src/$src" "$obj"
  objects+=("$obj")
done
for src in "${unwind_sources[@]}"; do
  obj="$root/obj-cxx/unwind/${src%.*}.o"
  case "$src" in
    *.cpp) compile "${unwind_flags[@]}" -std=c++17 -nostdinc++ -isystem "$cxx_inc" -- "$llvm/libunwind/src/$src" "$obj" ;;
    *) compile "${unwind_flags[@]}" -- "$llvm/libunwind/src/$src" "$obj" ;;
  esac
  objects+=("$obj")
done

rm -f "$root/lib/libc++.a"
"$tools_bin/llvm-ar" rcs "$root/lib/libc++.a" "${objects[@]}"
cp userland/user-eh.ld "$root/lib/user-eh.ld"
echo "Built $root/lib/libc++.a (${#objects[@]} objects: libc++, libc++abi, libunwind)"
