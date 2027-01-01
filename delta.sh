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
# Only for a system that hangs: a test ends as soon as all is there, after about 30 seconds on a free
# computer with 4 cores.
SMOKE_TIMEOUT="${SMOKE_TIMEOUT:-120}"
SMOKE_CPUS="${SMOKE_CPUS:-4}"                # CPUs emulated by the smoke test
SMOKE_CPU_MODEL="${SMOKE_CPU_MODEL:-}"      # QEMU -cpu value (e.g. n270), empty = default
SMOKE_MEM="${SMOKE_MEM:-}"                  # RAM size, empty = per-arch default
EXPECT_MARKER="${EXPECT_MARKER:-Milestone M5 OK ($SMOKE_CPUS CPUs)}"
HOST_TEST_PKGS="${HOST_TEST_PKGS:-hal-core board-pc sched-core ipc-core swap-core elf-core delta-abi netstack slots libdelta-ui libneutron libaml libmedia libvector libgma libgl libvulkan libtouch libhid libunpack vfs-core netdrive libcrypto guardian-core compat-arm64}"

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

# Programs for tests on real computers, which are no part of the system.
TESTS="${TESTS:-}"
[ "$TESTS" = "0" ] && TESTS=""

# Cargo flags for building freestanding code for one architecture.
target_flags() {
  local arch="$1"
  cargo_vendor_args
  if [ "$arch" = "x86" ]; then
    printf '%s\n' --target "$TARGET_X86" -Z json-target-spec
  else
    printf '%s\n' --target "$TARGET_X64"
  fi
  printf '%s\n' -Z build-std=core,alloc -Z build-std-features=compiler-builtins-mem
}

# Where the Ring-3 programs of one architecture are built.
program_dir() {
  local triple="$TARGET_X64"
  [ "$1" = "x86" ] && triple="i686-unknown-none"
  echo "$PWD/target/$triple/release"
}

build_one() {
  local arch="$1" flags=() profile=() packages
  while IFS= read -r line; do
    flags+=("$line")
  done < <(target_flags "$arch")
  [ "$PROFILE" = "release" ] && profile=(--release)

  mkdir -p target
  export RUSTC_BOOTSTRAP=1 PROGRAM_DIR
  PROGRAM_DIR="$(program_dir "$arch")"

  # Programs that contain other programs come after them.
  for packages in "arm64-runner drv-serial drv-ata drv-fb drv-ps2 drv-rtc drv-power drv-audio drv-usb drv-net drv-sd vfsd netfs swapd pipes guardian linux lin-compat $(disk_apps | cut -d' ' -f1 | grep -vx shell | tr '\n' ' ')selftest system files help notes settings setup login install disks tasks network fonts update packages linux-tool sounds calculator player mines paint" \
    "shell" "terminal init" "desktop"; do
    info "Building Ring-3 programs for $arch: $packages"
    # shellcheck disable=SC2086
    cargo build --release "${flags[@]}" $(printf -- '--package %s ' $packages)
  done
  if [ -n "$TESTS" ]; then
    info "Building test programs for $arch: tests"
    cargo build --release "${flags[@]}" --package tests
  fi
  info "Building C ports for $arch with tools/delta-cc..."
  tools/delta-sysroot.sh "$arch" > /dev/null
  DELTA_ARCH="$arch" tools/delta-cc -O2 -o "$PROGRAM_DIR/cc-hello" ports/cc-hello/hello.c
  info "Building kernel for $arch (profile=$PROFILE)..."
  cargo build --package kernel "${flags[@]}" ${profile[@]+"${profile[@]}"}

  if [ "$arch" = "x86" ]; then
    cp "target/i686-unknown-none/$PROFILE/kernel" "target/kernel-x86.elf"
    ok "Built target/kernel-x86.elf ($(wc -c < target/kernel-x86.elf | tr -d ' ') B)"
  else
    cp "target/$TARGET_X64/$PROFILE/kernel" "target/kernel-x86_64.elf"
    local objcopy
    objcopy="$(find_objcopy)"
    if [ -z "$objcopy" ]; then
      err "llvm-objcopy not found. Install: rustup component add llvm-tools"
      exit 1
    fi
    "$objcopy" -O elf32-i386 "target/kernel-x86_64.elf" "target/kernel-x86_64.mb.elf"
    # The libraries of lin-compat, for `linux_files`.
    tools/linux-libs.sh target/linux-libs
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

  for a in $(selected_arches); do
    local flags=()
    while IFS= read -r line; do
      flags+=("$line")
    done < <(target_flags "$a")
    info "Running clippy (-D warnings) for $a..."
    RUSTC_BOOTSTRAP=1 PROGRAM_DIR="$(program_dir "$a")" \
      cargo clippy --workspace "${flags[@]}" -- -D warnings
  done
  info "Checking the DeltaFS driver for the development computer..."
  deltafs_tool fmt -- --check
  deltafs_tool clippy --quiet --offline --target "$(rustc -vV | awk '/^host:/ {print $2}')" -- -D warnings
  ok "Format & Clippy checks passed"
}

# Runs cargo for the driver that opens DeltaFS disks on macOS and Linux.
deltafs_tool() {
  local command="$1"
  shift
  cargo "$command" --manifest-path tools/deltafs/Cargo.toml "$@"
}

cmd_unit() {
  local host_target
  host_target="$(rustc -vV | awk '/^host:/ {print $2}')"
  info "Running host unit tests ($host_target)..."
  for pkg in $HOST_TEST_PKGS; do
    info "Testing crate: $pkg"
    cargo test --offline --package "$pkg" --lib --target "$host_target"
  done
  deltafs_tool test --quiet --offline --target "$host_target"
  ok "All host unit tests passed"
}

# Sound themes from a private folder, made from its subfolders if necessary. They are not ours, so
# they must never get into Git or a release: only `run` uses the folder by itself.
sound_files() {
  local folder theme
  [ -n "${SOUNDS:-}" ] && [ -d "$SOUNDS" ] || return 0
  mkdir -p target/sounds
  for folder in "$SOUNDS"/*/; do
    [ -d "$folder" ] || continue
    theme="target/sounds/$(basename "$folder").stheme"
    tools/stheme.py pack "$folder" "$theme" >&2 || rm -f "$theme"
    [ -f "$theme" ] && echo "$theme=/system/sounds/$(basename "$theme")"
  done
  for theme in "$SOUNDS"/*.stheme; do
    [ -f "$theme" ] && echo "$theme=/system/sounds/$(basename "$theme")"
  done
  return 0
}

# ARM64 programs of the Deck edition, for testing M7. Built from the folder next to this one into
# `target/deck`, without changing that folder.
deck_files() {
  local deck="${DECK_DIR:-../hollow-star-os-deck}" built="target/deck/aarch64-unknown-none/release"
  local name file
  [ -n "${DECK:-}" ] && [ -d "$deck" ] || return 0
  info "Building ARM64 programs of the Deck edition..." >&2
  (cd "$deck" && CARGO_TARGET_DIR="$OLDPWD/target/deck" cargo build --quiet --locked --release \
    -p hello-app -p terminal-app -p setup-app -p launcher-app -p hollow-star-app) >&2 || return 0
  for name in hello terminal setup launcher hollow-star; do
    file="$(tr '[:lower:]' '[:upper:]' <<< "${name:0:1}")${name:1}"
    [ -f "$built/$name" ] && echo "$built/$name=/system/apps/Deck/$file.hsapp/exec"
  done
  return 0
}

# `<package> <path>` of the programs in apps/disk-apps.txt, without comments.
disk_apps() {
  grep -v '^#' apps/disk-apps.txt | grep -v '^[[:space:]]*$'
}

# `<file>=<path>` of the root certificates that HTTPS trusts, taken from this computer
# (`$CA_BUNDLE`, or the bundle of the system), so that none are kept in the repository.
root_files() {
  local bundle="${CA_BUNDLE:-}" candidate
  if [ -z "$bundle" ]; then
    for candidate in /etc/ssl/certs/ca-certificates.crt /etc/ssl/cert.pem /etc/pki/tls/certs/ca-bundle.crt; do
      [ -f "$candidate" ] && { bundle="$candidate"; break; }
    done
  fi
  [ -n "$bundle" ] && [ -f "$bundle" ] || { info "No root certificates: HTTPS will not trust any server" >&2; return 0; }
  if [ ! -f target/roots.der ] || [ "$bundle" -nt target/roots.der ]; then
    mkdir -p target
    python3 tools/roots.py "$bundle" target/roots.der >&2
  fi
  echo "target/roots.der=/system/config/roots.der"
}

# `<file>=<path>` of lin-compat, which runs programs made for Linux. No Linux system is part of it.
linux_files() {
  local built name
  built="$(program_dir x86_64)"
  for name in linux lin-compat linux-tool; do
    echo "$built/$name=/system/bin/$name"
  done
  for name in bin/sudo debian-full systems; do
    echo "lin-compat/files/$name=/system/share/linux/$name"
  done
  for name in libEGL.so.1 libGLESv2.so.2 libOpenCL.so.1; do
    echo "target/linux-libs/$name=/system/share/linux/$name"
  done
  echo "target/linux-libs/libGLX.so.0=/system/share/linux/glx/libGLX.so.0"
}

# `<file>=<path>` of all files below /system for architecture `$1`, which are on every disk and which
# an update replaces.
system_files() {
  local arch="$1" package path
  while read -r package path; do
    echo "$(program_dir "$arch")/$package=$path"
  done < <(disk_apps)
  echo "$(program_dir "$arch")/cc-hello=/system/apps/CcHello.hsapp/exec"
  # Names of the network commands, which Bash runs like those of BusyBox.
  echo "drivers/drv-host/Info=/system/Library/Extensions/Host.dkex/Info"
  echo "apps/utilities/nettools/nettools.applets=/system/bin/nettools.applets"
  echo "apps/utilities/systools/systools.applets=/system/bin/systools.applets"
  # Default values of settings, which Settings shows and goes back to.
  echo "userland/libdelta-ui/defaults.cfg=/system/config/defaults.cfg"
  [ "$arch" = "x86_64" ] && linux_files
  root_files
  port_files "$arch"
}

# Creates a disk image with the programs of one architecture. Passes other arguments to `mkdisk`.
make_disk() {
  local arch="$1" image="$2" host_target sounds=()
  shift 2
  while IFS= read -r line; do sounds+=("$line"); done < <(sound_files)
  [ -n "$TESTS" ] && sounds+=("$(program_dir "$arch")/tests=/user/desktop/Tests.hsapp/exec")
  # Built here, where a failure stops the script.
  port_files "$arch" > /dev/null
  while IFS= read -r line; do sounds+=("$line"); done < <(system_files "$arch")
  while IFS= read -r line; do sounds+=("$line"); done < <(deck_files)
  # shellcheck disable=SC2206
  [ -n "${EXTRA_FILES:-}" ] && sounds+=($EXTRA_FILES)
  host_target="$(rustc -vV | awk '/^host:/ {print $2}')"
  cargo run --quiet --offline --package vfs-core --example mkdisk --target "$host_target" -- \
    "$@" "$image" ${sounds[@]+"${sounds[@]}"}
}

# The installer and what it puts on the disk, for a live disk of `$1` with the kernel `$2`.
installer_files() {
  local grub="target/grub" name
  echo "$(program_dir "$1")/install=/user/desktop/Install.hsapp/exec"
  echo "$2=/system/install/kernel.elf tools/grub.cfg=/system/install/grub.cfg"
  for name in boot.img core.img BOOTX64.EFI BOOTIA32.EFI; do
    [ -f "$grub/$name" ] && echo "$grub/$name=/system/install/$name"
  done
}

# Ports on every disk: Bash is the shell of the Terminal, BusyBox gives the usual commands. Both go
# to /system/bin, as does htop. SDL 2 is a library for programs; its test program is /system/apps/SdlTest.hsapp.
# X11 is Xwayland, which the Wayland server starts, with xeyes to try it.
# CxxTest checks the C++ runtime of tools/delta-cxx (exceptions, RTTI, threads, std::filesystem).
SYSTEM_PORTS="bash busybox htop sdl2 cxx-test x11"

# `<file>=<path>` of the ports in `$SYSTEM_PORTS` and those named in `$PORTS` for architecture
# `$1`, as their recipe lists them in `install.txt`. Missing ones, and those older than their
# recipe or the C library, are built first.
port_files() {
  local name list
  # shellcheck disable=SC2086
  for name in $(printf '%s\n' $SYSTEM_PORTS ${PORTS:-} | awk '!seen[$0]++'); do
    list="target/ports/$name-$1/install.txt"
    [ -f "ports/$name/build.sh" ] || { err "No port named $name in ports/"; exit 1; }
    if [ ! -f "$list" ] || [ -n "$(find "ports/$name" userland/libdelta-posix userland/libdelta \
      userland/delta-abi userland/libc-delta -type f -newer "$list" | head -1)" ]; then
      info "Building the port $name for $1..." >&2
      "ports/$name/build.sh" "$1" >&2 || { err "Building $name for $1 failed"; exit 1; }
    fi
    cat "$list"
  done
}

# Packs the files of `system_files $1` whose path matches `$5` into target/boot/$3-$1.hspkg (version
# `$2`, description `$4`) and prints it as `<file>=<path>` below `$6`.
system_package() {
  local arch="$1" name="$3-$1" files=() line
  while IFS= read -r line; do
    [[ "${line#*=}" =~ $5 ]] && files+=("$line")
  done < <(system_files "$arch")
  printf 'name=hollow-star-%s\nversion=%s\nauthor=Hollow Star OS\narch=%s\ndescription=%s\npermissions=system\n' \
    "$3" "$2" "$arch" "$4" >"target/boot/$name.manifest"
  python3 tools/hspkg.py pack --system "target/boot/$name.hspkg" "target/boot/$name.manifest" "${files[@]}" >&2
  echo "target/boot/$name.hspkg=$6/$name.hspkg"
}

# Creates a USB stick image with both architectures. Needs GRUB files from `tools/make_grub.sh`.
# Puts the kernels and the live disks of both architectures into `target/boot` and prints them as
# `<file>=<path>`, with paths below `$1`.
boot_files() {
  local folder="$1" objcopy arch kernel ver
  objcopy="$(find_objcopy)"
  mkdir -p target/boot
  ver="$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)"
  printf '%s\n' "$ver" >target/boot/version
  cp tools/grub.cfg target/boot/grub.cfg
  for arch in x86 x86_64; do
    kernel="target/kernel-$arch.elf"
    [ "$arch" = "x86_64" ] && kernel="target/kernel-x86_64.mb.elf"
    "$objcopy" --strip-all "$kernel" "target/boot/kernel-$arch.elf"
    EXTRA_FILES="$(installer_files "$arch" "target/boot/kernel-$arch.elf")" \
      make_disk "$arch" "target/boot/live-$arch.img" --live >&2
    gzip -9nf "target/boot/live-$arch.img"
    echo "target/boot/kernel-$arch.elf=$folder/kernel-$arch.elf"
    echo "target/boot/live-$arch.img.gz=$folder/live-$arch.img.gz"
    # For updates: everything below /system. Versions before 0.7.139 know only the first package and
    # refuse it if it has files for other folders.
    system_package "$arch" "$ver" system "System tray daemons and tools" '^/system/(tray|bin|etc)/' "$folder"
    system_package "$arch" "$ver" apps "Programs of the system" '^/system/(apps|config|Library)/' "$folder"
    # Versions before 0.7.157 do not know this one, and refuse packages with more than 64 files.
    system_package "$arch" "$ver" share "Fonts, settings and licenses" '^/system/share/' "$folder"
  done
  # For updates of installed systems: the version and SHA-256 digests of the files.
  (
    cd target/boot
    local sum_files=(version kernel-x86.elf kernel-x86_64.elf grub.cfg)
    sum_files+=(system-x86.hspkg system-x86_64.hspkg apps-x86.hspkg apps-x86_64.hspkg share-x86.hspkg share-x86_64.hspkg)
    shasum -a 256 "${sum_files[@]}" >sums
  )
  # Update installs only what is signed. Without a private key (as on GitHub), tools/sign-release.sh
  # signs the list later.
  if python3 tools/sign.py find > /dev/null; then
    python3 tools/sign.py sums target/boot/sums
  else
    info "No key to sign the update with (tools/sign.py)" >&2
  fi
  echo "target/boot/version=$folder/version"
  echo "target/boot/sums=$folder/sums"
  # Shows the entry for the automatic tests in the boot menu.
  if [ -n "$TESTS" ]; then
    echo "The automatic tests save their results in hollow-tests/ on this stick." >target/boot/tests
    echo "target/boot/tests=$folder/tests"
  fi
}

# Creates a USB stick image with both architectures. Needs GRUB files from `tools/make_grub.sh`.
# Puts the files of an update for installed systems into `target/update`: `version`, `sums`,
# `grub.cfg`, `system-<arch>.hspkg`, `apps-<arch>.hspkg`, `share-<arch>.hspkg` and the kernels of both architectures. Any web server can offer
# the folder, for example `python3 -m http.server -d target/update 8000`; the Update program reads
# its address from `/user/config/update-url` (such as `http://<computer>:8000`).
cmd_update_folder() {
  PROFILE=release ARCH=all cmd_build
  port_files x86 > /dev/null && port_files x86_64 > /dev/null
  boot_files /boot/hollow-star > /dev/null
  rm -rf target/update
  mkdir -p target/update
  cp target/boot/version target/boot/sums target/boot/grub.cfg target/boot/kernel-x86.elf \
    target/boot/kernel-x86_64.elf target/update/
  cp target/boot/{system,apps,share}-{x86,x86_64}.hspkg target/update/
  (cd target/update && grep -v '^signature=' sums | shasum -a 256 -c >/dev/null) || { err "The sums do not match"; exit 1; }
  ok "Update $(cat target/update/version) in target/update"
}

cmd_usb() {
  local grub="target/grub" image="target/hollow-star-os-usb.img" host_target arch files=()
  if [ ! -f "$grub/core.img" ]; then
    info "Building the boot loader..."
    tools/make_grub.sh "$grub"
  fi
  PROFILE=release ARCH=all cmd_build
  port_files x86 > /dev/null && port_files x86_64 > /dev/null
  host_target="$(rustc -vV | awk '/^host:/ {print $2}')"
  # In a file, because a failure inside `< <(...)` would not stop the script.
  boot_files /boot/hollow-star >target/files.txt
  while IFS= read -r line; do files+=("$line"); done <target/files.txt
  for arch in BOOTX64 BOOTIA32; do
    [ -f "$grub/$arch.EFI" ] && files+=("$grub/$arch.EFI=/boot/EFI/BOOT/$arch.EFI")
  done
  # Music for the Player, which also looks into music/ on sticks. The partition grows to fit.
  if [ -n "${MUSIC:-}" ]; then
    [ -d "$MUSIC" ] || { err "MUSIC=$MUSIC is not a folder"; exit 1; }
    while IFS= read -r -d '' file; do
      case "$file" in
        *=*) err "Skipped (= in the name): $file" ;;
        *) files+=("$file=/boot/music/$(music_name "$file")") ;;
      esac
    done < <(find "$MUSIC" -type f \( -iname '*.m4a' -o -iname '*.wav' -o -iname '*.mp3' \) -print0 | sort -z)
  fi
  cargo run --quiet --offline --package vfs-core --example mkdisk --target "$host_target" -- \
    --usb "$grub" "$image" tools/grub.cfg=/boot/hollow-star/grub.cfg "${files[@]}"
  rm -rf target/boot
  ok "Built $image. Write it to a USB stick with: python3 tools/flash_usb.py"
}

# Creates a CD or DVD image with both architectures, for PCs with a BIOS or UEFI.
cmd_iso() {
  local grub="target/grub" image="target/hollow-star-os.iso" files=()
  if [ ! -f "$grub/eltorito.img" ]; then
    info "Building the boot loader..."
    tools/make_grub.sh "$grub"
  fi
  PROFILE=release ARCH=all cmd_build
  port_files x86 > /dev/null && port_files x86_64 > /dev/null
  boot_files /hollow-star >target/files.txt
  while IFS= read -r line; do files+=("$line"); done <target/files.txt
  tools/make_iso.py "$image" "$grub" tools/grub.cfg=/hollow-star/grub.cfg "${files[@]}"
  rm -rf target/boot
  ok "Built $image. Burn it to a CD or DVD, or start it in QEMU with -cdrom."
}

# Boots with a disk on the controller "ide" or "ahci", types commands in the shell and waits until
# the log contains a line.
# Whether the log has lines that start with each of the `;`-separated texts.
all_lines() {
  local text
  local IFS=';'
  for text in $2; do
    grep -q "^$text" "$1" || return 1
  done
}

smoke_one() {
  local arch="$1" controller="$2" expected="$3"
  shift 3
  local commands=("$@")
  local qemu_bin kernel_img mem_mb log_file sound usb
  if [ "$arch" = "x86" ]; then
    qemu_bin="qemu-system-i386"
    kernel_img="target/kernel-x86.elf"
    mem_mb="256M"
  else
    qemu_bin="qemu-system-x86_64"
    kernel_img="target/kernel-x86_64.mb.elf"
    mem_mb="512M"
  fi
  log_file="target/qemu-smoke-$arch-$controller.log"

  if ! command -v "$qemu_bin" >/dev/null 2>&1; then
    err "$qemu_bin not found. Install QEMU (e.g. brew install qemu)."
    exit 1
  fi

  local disk=(-drive "file=target/smoke-$arch.img,format=raw,if=none,id=disk" -audiodev none,id=sound)
  disk+=(-drive "file=target/smoke-stick.img,format=raw,if=none,id=stick")
  disk+=(-drive "file=target/smoke.iso,format=raw,if=none,id=cd,media=cdrom,readonly=on")
  if [ "$controller" = "ahci" ]; then
    disk+=(-device ich9-ahci,id=ahci -device ide-hd,drive=disk,bus=ahci.0)
    disk+=(-device ide-cd,drive=cd,bus=ahci.1)
    disk+=(-device intel-hda -device hda-output,audiodev=sound)
    disk+=(-device pci-ohci,id=usb -device usb-mouse,bus=usb.0)
    disk+=(-device qemu-xhci,id=fast -device usb-kbd,bus=fast.0)
    disk+=(-device usb-storage,drive=stick,bus=fast.0)
    usb="Keyboard"
    sound="HD Audio"
  elif [ "$controller" = "nvme" ]; then
    disk+=(-device nvme,serial=hollowstar,drive=disk)
    disk+=(-device intel-hda -device hda-output,audiodev=sound)
    disk+=(-device qemu-xhci,id=fast -device usb-mouse,bus=fast.0 -device usb-kbd,bus=fast.0)
    disk+=(-device usb-storage,drive=stick,bus=fast.0)
    usb="Keyboard"
    sound="HD Audio"
  else
    disk+=(-device ide-hd,drive=disk,bus=ide.0 -device ide-cd,drive=cd,bus=ide.1)
    disk+=(-device AC97,audiodev=sound -device edu)
    disk+=(-device piix3-usb-uhci,id=usb -device usb-mouse,bus=usb.0)
    disk+=(-device usb-ehci,id=fast -device usb-kbd,bus=fast.0)
    disk+=(-device usb-storage,drive=stick,bus=fast.0)
    sound="AC'97"
    usb="Keyboard"
  fi

  info "Running QEMU smoke test ($qemu_bin, $controller disk, timeout=${SMOKE_TIMEOUT}s, marker='$EXPECT_MARKER')..."
  local keyboard="${log_file%.log}.input"
  rm -f "$log_file" "$keyboard"
  touch "$log_file"
  mkfifo "$keyboard"
  exec 3<>"$keyboard"

  "$qemu_bin" \
    -M pc \
    -m "${SMOKE_MEM:-$mem_mb}" \
    -smp "$SMOKE_CPUS" \
    ${SMOKE_CPU_MODEL:+-cpu "$SMOKE_CPU_MODEL"} \
    -display "$QEMU_DISPLAY" \
    -serial stdio \
    -no-reboot \
    "${disk[@]}" \
    -kernel "$kernel_img" \
    <&3 > "$log_file" 2>&1 &
  local qemu_pid=$!

  local ticks=0
  local max_ticks=$((SMOKE_TIMEOUT * 5))
  local typed=0 prompts
  local found_marker=0
  local found_panic=0

  while [ "$ticks" -lt "$max_ticks" ]; do
    if grep -qiE "KERNEL PANIC|panicked at|Unrecoverable" "$log_file" 2>/dev/null; then
      found_panic=1
      break
    fi
    # Each prompt means that the previous command is done.
    prompts="$(grep -oF "star> " "$log_file" | wc -l)" || prompts=0
    if [ "$prompts" -gt "$typed" ]; then
      if [ "$typed" -lt "${#commands[@]}" ]; then
        printf '%s\r' "${commands[$typed]}" >&3
        typed=$((typed + 1))
      else
        if grep -qF "$EXPECT_MARKER" "$log_file" && all_lines "$log_file" "$expected" &&
          grep -qF "[screen] Desktop" "$log_file" && grep -qF "$sound is ready" "$log_file" &&
          grep -qF "[usb]    Mouse" "$log_file" && grep -qF "[usb]    $usb" "$log_file" &&
          grep -qF "[usb]    Disk" "$log_file"; then
          found_marker=1
          break
        fi
      fi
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
  exec 3>&-
  rm -f "$keyboard"

  echo "---------- SERIAL OUTPUT ($log_file) ----------"
  cat "$log_file"
  echo "------------------------------------------------------"

  if [ "$found_panic" -eq 1 ]; then
    err "PANIC detected during $arch boot!"
    exit 1
  fi
  if [ "$found_marker" -eq 1 ]; then
    ok "Smoke test PASSED for $arch with $controller disk ('$EXPECT_MARKER')"
  else
    err "Smoke test FAILED for $arch with $controller disk (missing '$EXPECT_MARKER', '$expected', the sound, the USB devices or the desktop within ${SMOKE_TIMEOUT}s)"
    exit 1
  fi
}

# Makes target/netboot, which tools/netboot.py offers to computers that start from the network.
cmd_netboot() {
  local out="target/netboot" arch objcopy address
  PROFILE=release ARCH=all cmd_build
  objcopy="$(find_objcopy)"
  rm -rf "$out"
  mkdir -p "$out/hollow-star"
  for arch in x86 x86_64; do
    local kernel="target/kernel-$arch.elf"
    [ "$arch" = "x86_64" ] && kernel="target/kernel-x86_64.mb.elf"
    "$objcopy" --strip-all "$kernel" "$out/hollow-star/kernel-$arch.elf"
    EXTRA_FILES="$(installer_files "$arch" "$out/hollow-star/kernel-$arch.elf")" \
      make_disk "$arch" "$out/hollow-star/live-$arch.img" --live
    gzip -9nf "$out/hollow-star/live-$arch.img"
  done
  cp tools/grub.cfg "$out/hollow-star/grub.cfg"
  address="${NETBOOT_ADDRESS:-$(python3 -c 'import sys; sys.path.insert(0, "tools"); import netboot; print(netboot.own_address())')}"
  tools/make_netboot.sh "$out" "$address"
  ok "Built $out for $address. Offer it with: sudo tools/netboot.py $out"
}

# Folder for tools/ipxe-server.py: kernels and live disks of both architectures, unpacked, because
# iPXE loads them over HTTP and old versions cannot unpack.
cmd_ipxe() {
  local out="target/ipxe" arch objcopy kernel name
  PROFILE=release ARCH=all cmd_build
  objcopy="$(find_objcopy)"
  mkdir -p "$out/hollow-star"
  rm -f "$out"/hollow-star/kernel-* "$out"/hollow-star/live-*
  for arch in x86 x86_64; do
    kernel="target/kernel-$arch.elf"
    name="kernel-$arch.elf"
    if [ "$arch" = "x86_64" ]; then
      kernel="target/kernel-x86_64.mb.elf"
      name="kernel-x86_64.mb.elf"
    fi
    "$objcopy" --strip-all "$kernel" "$out/hollow-star/$name"
    make_disk "$arch" "$out/hollow-star/live-$arch.img" --live
  done
  ok "Built $out. Download iPXE once: tools/ipxe-server.py $out --fetch"
  ok "Then: sudo tools/ipxe-server.py $out"
}

# A web server on this computer for the smoke test: QEMU's user network shows it at 10.0.2.2.
start_web() {
  rm -rf target/smoke-www
  mkdir -p target/smoke-www
  printf 'Fetched over TCP from the smoke server\n' > target/smoke-www/hello.txt
  # Longer than a file that programs may keep in memory (`fs::MAX_FILE`).
  head -c 20000000 /dev/zero > target/smoke-www/large.bin
  WEB_PORT="$(python3 -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])')"
  python3 -m http.server "$WEB_PORT" --bind 127.0.0.1 --directory target/smoke-www >/dev/null 2>&1 &
  WEB_PID=$!
  trap 'kill "$WEB_PID" 2>/dev/null || true' EXIT
}

# linux_test <program> <source> [objects]: builds a program for Linux, without a C library.
linux_test() {
  local cc="${DELTA_HOST_CC:-clang}" lld
  lld="$(rustc --print sysroot)/lib/rustlib/$(rustc -vV | awk '/^host:/ {print $2}')/bin/rust-lld"
  "$cc" --target=x86_64-unknown-linux-gnu -O2 -ffreestanding -fno-stack-protector \
    -fno-asynchronous-unwind-tables -c "$2" -o "$1.o"
  "$lld" -flavor gnu -static -o "$1" "$1.o" "${@:3}"
}

# linux_archive <archive>: a system for lin-compat that has only the two test programs.
linux_archive() {
  local folder="target/smoke-linux"
  rm -rf "$folder"
  mkdir -p "$folder"/{etc,usr/bin}
  printf 'NAME="Smoke Linux"\nPRETTY_NAME="Smoke Linux"\n' >"$folder/etc/os-release"
  cp target/linux-hello "$folder/usr/bin/hello"
  cp target/linux-graphics "$folder/usr/bin/graphics"
  ln -s usr/bin "$folder/bin"
  tar -C "$folder" -czf "$1" .
  rm -rf "$folder"
}

# Guardian and signatures: a driver without one, a driver and a package signed with a key that is made
# for this test only, and developer mode with that key.
guardian_files() {
  local folder="target/smoke-guardian" name
  rm -rf "$folder"
  mkdir -p "$folder"
  local -x DELTA_SIGN_KEY="$PWD/$folder/test.key"
  python3 tools/sign.py keygen "smoke test" > "$folder/public"
  for name in Unsigned Signed; do
    mkdir "$folder/$name.dkex"
    printf 'name=%s\nmatch=1234:11e8\n' "$name" > "$folder/$name.dkex/Info"
    cp "$(program_dir "$1")/cc-hello" "$folder/$name.dkex/exec"
    echo "$folder/$name.dkex/Info=/system/Library/Extensions/$name.dkex/Info"
    echo "$folder/$name.dkex/exec=/system/Library/Extensions/$name.dkex/exec"
  done
  python3 tools/sign.py driver "$folder/Signed.dkex"
  echo "$folder/Signed.dkex/Signature=/system/Library/Extensions/Signed.dkex/Signature"
  printf 'developer=on\nkey=%s Smoke\n' "$(cat "$folder/public")" > "$folder/keys"
  echo "$folder/keys=/system/guardian/keys"
  printf 'name=smoke\nversion=1\narch=any\n' > "$folder/manifest"
  echo "From a signed package" > "$folder/note.txt"
  python3 tools/hspkg.py pack "$folder/smoke.hspkg" "$folder/manifest" "$folder/note.txt=/system/etc/smoke.txt" >&2
  echo "$folder/smoke.hspkg=/user/smoke.hspkg"
}

cmd_smoke() {
  cmd_build
  tools/arm64_test.py target/arm64-test.elf
  start_web
  # A CD in the drive of both controllers (ISO 9660 with a Rock Ridge name).
  printf 'Read from the CD\n' > target/smoke-disc.txt
  cargo run --quiet --offline --package vfs-core --example mkiso \
    --target "$(rustc -vV | awk '/^host:/ {print $2}')" -- \
    target/smoke.iso "target/smoke-disc.txt=Disc note.txt"
  for a in $(selected_arches); do
    local extra="target/arm64-test.elf=/system/apps/Arm64.hsapp/exec"
    local extra_expect=""
    local extra_cmd=()
    local hello32="$(program_dir x86)/hello-c"
    if [ "$a" = "x86_64" ] && [ -f "$hello32" ]; then
      extra="$extra $hello32=/system/apps/Hello32.hsapp/exec"
      extra_expect=";Hex 0xbeef.*4 bytes in a pointer"
      extra_cmd=("run /system/apps/Hello32.hsapp")
    fi
    # A program for Linux (TBA-15).
    if [ "$a" = "x86_64" ]; then
      linux_test target/linux-hello lin-compat/tests/hello.c
      linux_test target/linux-graphics lin-compat/tests/graphics.c \
        target/linux-libs/objects/{opencl,gles2,egl_calls}.o
      # Off at first. Then a small system comes from the web server.
      linux_archive target/smoke-www/system.tar.gz
      extra_expect="$extra_expect;linux: programs made for Linux are turned off;.*Smoke Linux is installed;LINUX OK;LINUX GRAPHICS OK"
      extra_cmd+=("run /system/bin/linux /bin/hello x"
        "run /system/bin/lin-compat install http://10.0.2.2:$WEB_PORT/system.tar.gz /user/linux-systems/smoke"
        "run /system/bin/linux /bin/hello x" "run /system/bin/linux /bin/graphics")
    fi
    guardian_files "$a" > target/smoke-guardian.txt
    extra="$extra $(tr '\n' ' ' < target/smoke-guardian.txt)"
    EXTRA_FILES="$extra" make_disk "$a" "target/smoke-$a.img"
    make_disk "$a" target/smoke-stick.img --live
    # An ARM64 program of the Deck edition runs in arm64-runner (M7).
    # On x86_64, a 32-bit x86 program (`Hello32.hsapp`) runs natively in IA-32 compatibility mode.
    # A program in C writes a file and reads it back (TBA-7).
    # TCP/IP (TBA-21): ping QEMU's gateway, download from the web server above, BSD sockets in C.
    smoke_one "$a" ide "Exit code 0;ARM64 OK;Read back: second line;POSIX OK;GUARDIAN OK;\[init]   Unsigned.dkex: refused, it has no signature;\[init]   Signed.dkex: signed by Smoke;\[init]   Driver Signed started;Developer mode: on;From a signed package;\[init]   Isolation, IPC, shared memory and cleanup OK;Reply from 10.0.2.2;wget: 39 bytes;wget: 20000000 bytes;Fetched over TCP from the smoke server;NET OK;Read from the CD;GNU bash, version 5;SDL OK;GLES2 OK;OPENCL OK;C++ OK;\[star]   Process;cr0 0x;00:00.0  8086:1237;0x00000000fee00;There is nothing at this place;Size:.*chosen by you;Swap is off;This system: .*;Updates are for installed systems$extra_expect" \
      "regs" "pci" "mem 0xF0000 32" "msr 0x1b" "mem 0xFFFFFFFFFFF0" \
      "write /user/smoke.txt saved on IDE" "run /system/apps/Hello.hsapp" "run /system/apps/Arm64.hsapp" \
      "${extra_cmd[@]}" \
      "run /system/apps/HelloC.hsapp" "run /system/apps/PosixTest.hsapp one two" \
      "sudo echo GUARDIAN OK" "run /system/bin/guard" "run /system/bin/hspkg install /user/smoke.hspkg" \
      "cat /system/etc/smoke.txt" "ping 10.0.2.2 2" "wget http://10.0.2.2:$WEB_PORT/hello.txt /user/wget.txt" "cat /user/wget.txt" \
      "wget http://10.0.2.2:$WEB_PORT/large.bin /user/large.bin" "rm /user/large.bin" "run /system/apps/NetTest.hsapp" \
      "cat /cd/Disc note.txt" "run /system/bin/bash --version" "swap 32" "swap off" "update" \
      "run /system/apps/SdlTest.hsapp --selftest" "run /system/apps/Shaders.hsapp --selftest" \
      "run /system/apps/Compute.hsapp --selftest" \
      "run /system/apps/CxxTest.hsapp"
    # The same disk on the other controllers still has the file.
    smoke_one "$a" ahci "saved on IDE;built by delta-cc;Read from the CD" "hello" "cat /user/smoke.txt" \
      "run /system/apps/CcHello.hsapp" "cat /cd/Disc note.txt"
    smoke_one "$a" nvme "\\[disk]   Disk [0-9]: NVMe,;saved on IDE;saved on NVMe" \
      "cat /user/smoke.txt" "write /user/nvme.txt saved on NVMe" "cat /user/nvme.txt"
    rm -f "target/smoke-$a.img" target/smoke-stick.img
  done
  rm -rf target/smoke.iso target/smoke-disc.txt target/smoke-guardian target/smoke-guardian.txt
}

cmd_run() {
  if [ "$ARCH" = "all" ]; then
    ARCH="x86_64"
  fi
  build_one "$ARCH"
  # The disk keeps its files. Delete the image to start again.
  local disk="target/disk-$ARCH.img"
  export SOUNDS="${SOUNDS-$HOME/system-sounds}"
  if [ ! -f "$disk" ]; then
    make_disk "$ARCH" "$disk"
  elif [ -n "$TESTS" ]; then
    make_disk "$ARCH" "$disk" --add
  elif [ -d "$SOUNDS" ] && { [ ! -f "$disk.sounds" ] ||
    [ -n "$(find "$SOUNDS" tools/stheme.py -newer "$disk.sounds" | head -1)" ]; }; then
    make_disk "$ARCH" "$disk" --add
  fi
  touch "$disk.sounds"
  ARCH="$ARCH" QEMU_DISPLAY="$QEMU_DISPLAY" ./run-qemu.sh
}

# Paths have at most 64 bytes. Titles do not get lost, because they are inside the file.
music_name() {
  python3 -c 'import os, sys
name, ending = os.path.splitext(os.path.basename(sys.argv[1]))
print(name.encode()[:52 - len(ending)].decode(errors="ignore").strip() + ending)' "$1"
}

# Puts files on the desktop of the disk that `run` uses. Music gets into its own folder.
cmd_put() {
  local disk="target/disk-$ARCH.img" host_target file files=()
  [ "$ARCH" = "all" ] && disk="target/disk-x86_64.img"
  if [ ! -f "$disk" ] || [ "$#" -eq 0 ]; then
    err "Usage: ./delta.sh put <file>... (after the first ./delta.sh run, with QEMU closed)"
    exit 1
  fi
  for file in "$@"; do
    case "$file" in
      *.m4a|*.mp3) files+=("$file=/user/music/$(music_name "$file")") ;;
      *) files+=("$file=/user/desktop/$(basename "$file")") ;;
    esac
  done
  host_target="$(rustc -vV | awk '/^host:/ {print $2}')"
  cargo run --quiet --offline --package vfs-core --example mkdisk --target "$host_target" -- \
    --add "$disk" "${files[@]}"
  ok "Copied to $disk"
}

cmd_mount() {
  if [ "$#" -ne 2 ]; then
    err "Usage: ./delta.sh mount <disk or disk image> <empty folder> (with QEMU closed)"
    exit 1
  fi
  deltafs_tool run --quiet --offline --release --target "$(rustc -vV | awk '/^host:/ {print $2}')" -- "$@"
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
  # The test of shared memory alone takes 40 to 80 seconds there, so it gets more time.
  SMOKE_CPUS=1 SMOKE_TIMEOUT=$((SMOKE_TIMEOUT * 2)) EXPECT_MARKER="" "$0" smoke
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
  usb)   cmd_usb ;;
  update-folder) cmd_update_folder ;;
  iso)   cmd_iso ;;
  netboot) cmd_netboot ;;
  ipxe)  cmd_ipxe ;;
  put)   cmd_put "${@:2}" ;;
  mount) cmd_mount "${@:2}" ;;
  pack)  python3 tools/hspkg.py "${@:2}" ;;
  ci)    cmd_ci ;;
  clean) cmd_clean ;;
  *)
    echo "Usage: ./delta.sh {build|check|unit|smoke|run|put|mount|pack|usb|update-folder|iso|netboot|ipxe|gdb|ci|clean}"
    echo ""
    echo "Optional environment variables:"
    echo "  ARCH=all|x86|x86_64     Target architecture (default: all)"
    echo "  PROFILE=debug|release   Cargo build profile (default: debug)"
    echo "  QEMU_DISPLAY=none|...   QEMU display mode (default: none)"
    echo "  EXPECT_MARKER='...'     Expected serial smoke marker"
    echo "  SMOKE_TIMEOUT=120       Smoke timeout in seconds"
    echo "  SMOKE_CPUS=4            CPUs in the smoke test"
    echo "  SMOKE_CPU_MODEL=n270    QEMU CPU model in the smoke test"
    echo "  TESTS=1                 Puts test programs on the desktop (with run, usb and netboot)"
    echo "  MUSIC=<folder>          Copies its .mp3, .m4a and .wav files (what the Player plays) into music/ on the USB stick (usb)"
    echo "  PORTS=\"<names>\"         Puts more ports (ports/<name>) on the disks; Bash and BusyBox are always in /system/bin"
    echo "  DECK=1                  Puts ARM64 programs of ../hollow-star-os-deck on test disks"
    echo "  NETBOOT_ADDRESS=...     Address of the computer that runs tools/netboot.py"
    echo "  SMOKE_MEM=2048M         RAM in the smoke test"
    exit 1
    ;;
esac
