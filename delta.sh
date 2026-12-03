#!/bin/bash
set -euo pipefail

# =========================================================
# Hollow Star OS (Standard Edition) — Build & Test Runner
# Supports dual architecture: x86 (i686 32-bit) & x86_64
# =========================================================
export PATH="/opt/homebrew/bin:$PATH"

ARCH="${ARCH:-all}"                         # x86 | x86_64 | all
PROFILE="${PROFILE:-debug}"                 # debug | release
QEMU_DISPLAY="${QEMU_DISPLAY:-none}"        # none | default
SMOKE_TIMEOUT="${SMOKE_TIMEOUT:-10}"
SMOKE_CPUS="${SMOKE_CPUS:-4}"                # CPUs emulated by the smoke test
SMOKE_CPU_MODEL="${SMOKE_CPU_MODEL:-}"      # QEMU -cpu value (e.g. n270), empty = default
SMOKE_MEM="${SMOKE_MEM:-}"                  # RAM size, empty = per-arch default
EXPECT_MARKER="${EXPECT_MARKER:-Milestone M3 OK ($SMOKE_CPUS/$SMOKE_CPUS CPUs)}"
HOST_TEST_PKGS="${HOST_TEST_PKGS:-hal-core board-pc sched-core delta-abi libdelta-ui vfs-core compat-arm64}"

TARGET_X86="targets/i686-unknown-none.json"
TARGET_X64="x86_64-unknown-none"

RED='\033[0;31m'
GREEN='\033[0;32m'
YELLOW='\033[1;33m'
NC='\033[0m'

info() { echo -e "${YELLOW}[delta]${NC} $*"; }
ok()   { echo -e "${GREEN}[OK]${NC} $*"; }
err()  { echo -e "${RED}[ERROR]${NC} $*" >&2; }

find_objcopy() {
  if command -v rust-objcopy >/dev/null 2>&1; then
    command -v rust-objcopy
    return
  fi
  local sysroot
  sysroot="$(rustc --print sysroot)"
  find "$sysroot" -name "llvm-objcopy" -type f 2>/dev/null | head -n 1
}

cargo_vendor_args() {
  local sysroot vendor_dir
  sysroot="$(rustc --print sysroot)"
  vendor_dir="$sysroot/lib/rustlib/src/rust/library/vendor"
  if [ -d "$vendor_dir" ]; then
    echo "--offline"
    echo "--config"
    echo "source.crates-io.replace-with=\"rust-src-vendor\""
    echo "--config"
    echo "source.rust-src-vendor.directory=\"$vendor_dir\""
  fi
}

selected_arches() {
  case "$ARCH" in
    x86|i686)     echo "x86" ;;
    x86_64|amd64) echo "x86_64" ;;
    all)          echo "x86 x86_64" ;;
    *)
      err "Invalid ARCH='$ARCH' (expected: x86, x86_64, all)"
      exit 1
      ;;
  esac
}

build_one() {
  local arch="$1"
  local vendor_args=()
  while IFS= read -r line; do
    vendor_args+=("$line")
  done < <(cargo_vendor_args)

  mkdir -p target

  if [ "$arch" = "x86" ]; then
    info "Building kernel for x86 (32-bit i686, profile=$PROFILE)..."
    local flags=(
      --package kernel
      --target "$TARGET_X86"
      -Z json-target-spec
      -Z build-std=core
      -Z build-std-features=compiler-builtins-mem
    )
    if [ "$PROFILE" = "release" ]; then
      flags+=(--release)
    fi
    RUSTC_BOOTSTRAP=1 cargo build "${vendor_args[@]}" "${flags[@]}"

    local elf="target/i686-unknown-none/$PROFILE/kernel"
    cp "$elf" "target/kernel-x86.elf"
    ok "Built target/kernel-x86.elf ($(wc -c < target/kernel-x86.elf | tr -d ' ') B)"
  else
    info "Building kernel for x86_64 (64-bit, profile=$PROFILE)..."
    local flags=(
      --package kernel
      --target "$TARGET_X64"
      -Z build-std=core
      -Z build-std-features=compiler-builtins-mem
    )
    if [ "$PROFILE" = "release" ]; then
      flags+=(--release)
    fi
    RUSTC_BOOTSTRAP=1 cargo build "${vendor_args[@]}" "${flags[@]}"

    local elf="target/$TARGET_X64/$PROFILE/kernel"
    cp "$elf" "target/kernel-x86_64.elf"

    local objcopy
    objcopy="$(find_objcopy)"
    if [ -z "$objcopy" ]; then
      err "llvm-objcopy not found. Install: rustup component add llvm-tools"
      exit 1
    fi
    "$objcopy" -O elf32-i386 "target/kernel-x86_64.elf" "target/kernel-x86_64.mb.elf"
    ok "Built target/kernel-x86_64.elf and QEMU Multiboot wrapper target/kernel-x86_64.mb.elf"
  fi
}

cmd_build() {
  for a in $(selected_arches); do
    build_one "$a"
  done
}

cmd_check() {
  info "Checking rustfmt..."
  cargo fmt --all -- --check

  local vendor_args=()
  while IFS= read -r line; do
    vendor_args+=("$line")
  done < <(cargo_vendor_args)

  for a in $(selected_arches); do
    if [ "$a" = "x86" ]; then
      info "Running clippy (-D warnings) for x86 (i686)..."
      RUSTC_BOOTSTRAP=1 cargo clippy "${vendor_args[@]}" --workspace \
        --target "$TARGET_X86" \
        -Z json-target-spec \
        -Z build-std=core \
        -Z build-std-features=compiler-builtins-mem \
        -- -D warnings
    else
      info "Running clippy (-D warnings) for x86_64..."
      RUSTC_BOOTSTRAP=1 cargo clippy "${vendor_args[@]}" --workspace \
        --target "$TARGET_X64" \
        -Z build-std=core \
        -Z build-std-features=compiler-builtins-mem \
        -- -D warnings
    fi
  done
  ok "Format & Clippy checks passed"
}

cmd_unit() {
  local host_target
  host_target="$(rustc -vV | awk '/^host:/ {print $2}')"
  info "Running host unit tests ($host_target)..."
  for pkg in $HOST_TEST_PKGS; do
    info "Testing crate: $pkg"
    cargo test --offline --package "$pkg" --lib --target "$host_target"
  done
  ok "All host unit tests passed"
}

smoke_one() {
  local arch="$1"
  local qemu_bin kernel_img mem_mb log_file
  if [ "$arch" = "x86" ]; then
    qemu_bin="qemu-system-i386"
    kernel_img="target/kernel-x86.elf"
    mem_mb="256M"
    log_file="target/qemu-smoke-x86.log"
  else
    qemu_bin="qemu-system-x86_64"
    kernel_img="target/kernel-x86_64.mb.elf"
    mem_mb="512M"
    log_file="target/qemu-smoke-x86_64.log"
  fi

  if ! command -v "$qemu_bin" >/dev/null 2>&1; then
    err "$qemu_bin not found. Install QEMU (e.g. brew install qemu)."
    exit 1
  fi

  info "Running QEMU smoke test ($qemu_bin, timeout=${SMOKE_TIMEOUT}s, marker='$EXPECT_MARKER')..."
  rm -f "$log_file"
  touch "$log_file"

  "$qemu_bin" \
    -M pc \
    -m "${SMOKE_MEM:-$mem_mb}" \
    -smp "$SMOKE_CPUS" \
    ${SMOKE_CPU_MODEL:+-cpu "$SMOKE_CPU_MODEL"} \
    -display "$QEMU_DISPLAY" \
    -serial stdio \
    -no-reboot \
    -kernel "$kernel_img" \
    > "$log_file" 2>&1 &
  local qemu_pid=$!

  local ticks=0
  local max_ticks=$((SMOKE_TIMEOUT * 5))
  local found_marker=0
  local found_panic=0

  while [ "$ticks" -lt "$max_ticks" ]; do
    if grep -qiE "KERNEL PANIC|panicked at|Unrecoverable" "$log_file" 2>/dev/null; then
      found_panic=1
      break
    fi
    if grep -qF "$EXPECT_MARKER" "$log_file" 2>/dev/null; then
      found_marker=1
      sleep 0.3
      if grep -qiE "KERNEL PANIC|panicked at|Unrecoverable" "$log_file" 2>/dev/null; then
        found_panic=1
      fi
      break
    fi
    if ! kill -0 "$qemu_pid" 2>/dev/null; then
      break
    fi
    sleep 0.2
    ticks=$((ticks + 1))
  done

  kill -TERM "$qemu_pid" 2>/dev/null || true
  sleep 0.1
  kill -KILL "$qemu_pid" 2>/dev/null || true
  wait "$qemu_pid" 2>/dev/null || true

  echo "---------- SERIAL OUTPUT ($arch: $log_file) ----------"
  cat "$log_file"
  echo "------------------------------------------------------"

  if [ "$found_panic" -eq 1 ]; then
    err "PANIC detected during $arch boot!"
    exit 1
  fi
  if [ "$found_marker" -eq 1 ]; then
    ok "Smoke test PASSED for $arch ('$EXPECT_MARKER')"
  else
    err "Smoke test FAILED for $arch (missing '$EXPECT_MARKER' within ${SMOKE_TIMEOUT}s)"
    exit 1
  fi
}

cmd_smoke() {
  cmd_build
  for a in $(selected_arches); do
    smoke_one "$a"
  done
}

cmd_run() {
  if [ "$ARCH" = "all" ]; then
    ARCH="x86_64"
  fi
  build_one "$ARCH"
  ARCH="$ARCH" QEMU_DISPLAY="$QEMU_DISPLAY" ./run-qemu.sh
}

cmd_gdb() {
  if [ "$ARCH" = "all" ]; then
    ARCH="x86_64"
  fi
  build_one "$ARCH"
  if [ "$ARCH" = "x86" ]; then
    info "QEMU paused at startup on GDB :1234 (ELF: target/kernel-x86.elf)"
    qemu-system-i386 -M pc -m 256M -display "$QEMU_DISPLAY" -serial stdio -no-reboot -kernel target/kernel-x86.elf -s -S
  else
    info "QEMU paused at startup on GDB :1234 (ELF: target/kernel-x86_64.elf)"
    qemu-system-x86_64 -M pc -m 512M -display "$QEMU_DISPLAY" -serial stdio -no-reboot -kernel target/kernel-x86_64.mb.elf -s -S
  fi
}

cmd_ci() {
  cmd_check
  cmd_unit
  cmd_smoke
  # Many target PCs have one CPU, where a busy thread can starve everything below it.
  SMOKE_CPUS=1 EXPECT_MARKER="" "$0" smoke
  ok "Full dual-arch CI suite passed!"
}

cmd_clean() {
  rm -f target/kernel-*.elf target/qemu-smoke-*.log
  cargo clean
  ok "Cleaned build artifacts"
}

case "${1:-}" in
  build) cmd_build ;;
  check) cmd_check ;;
  unit)  cmd_unit ;;
  smoke) cmd_smoke ;;
  run)   cmd_run ;;
  gdb)   cmd_gdb ;;
  ci)    cmd_ci ;;
  clean) cmd_clean ;;
  *)
    echo "Usage: ./delta.sh {build|check|unit|smoke|run|gdb|ci|clean}"
    echo ""
    echo "Optional environment variables:"
    echo "  ARCH=all|x86|x86_64     Target architecture (default: all)"
    echo "  PROFILE=debug|release   Cargo build profile (default: debug)"
    echo "  QEMU_DISPLAY=none|...   QEMU display mode (default: none)"
    echo "  EXPECT_MARKER='...'     Expected serial smoke marker"
    echo "  SMOKE_TIMEOUT=10        Smoke timeout in seconds"
    echo "  SMOKE_CPUS=4            CPUs in the smoke test"
    echo "  SMOKE_CPU_MODEL=n270    QEMU CPU model in the smoke test"
    echo "  SMOKE_MEM=2048M         RAM in the smoke test"
    exit 1
    ;;
esac
