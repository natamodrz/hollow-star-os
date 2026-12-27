# Hollow Star OS (Standard Edition)

> [!WARNING]
> **Vibe-Coded Project Notice:** This project is **vibe-coded** — built and iterated rapidly with AI coding assistance (`Google Antigravity` and `Claude Code`). While every kernel milestone is tested automatically under `qemu-system-i386` and `qemu-system-x86_64`, treat this OS and microkernel as experimental hobby software: review hardware requirements and back up important data before booting or installing on real netbooks or PCs.

A modular, preemptive multitasking operating system written in **Rust** (`#![no_std]` **Delta Microkernel** + isolated Ring-3 userspace servers) designed for **netbooks, older PCs and normal amd64 computers** (`x86` 32-bit `i686` and `x86_64` 64-bit), featuring a BeOS-inspired SMP scheduler, **DeltaFS** journaling storage, a modern frosted **Desktop Calibri UI** (lightened slate, **Golden Yellow & Amber** accents, concave-arc Hollow Star emblem + clean rounded/sharp desktop windows, blur & animations), and a transparent **ARM64 `.hsapp` binary translation layer** compatible with applications built for `hollow-star-os-deck`.

---

## Documentation & Demo Gallery

- **Full Beginner Documentation (English & Polish, with screenshots & code samples):** [natamodrz/hollow-star-os-docs](https://github.com/natamodrz/hollow-star-os-docs) ([Polish / Polski](https://github.com/natamodrz/hollow-star-os-docs/blob/main/pl/README.md))
- **Dedicated AI Agent Documentation (`agentic/`):** [natamodrz/hollow-star-os-docs/tree/main/agentic](https://github.com/natamodrz/hollow-star-os-docs/tree/main/agentic)
- **In-repo developer guides & architecture:** [docs/guides/README.md](docs/guides/README.md), [docs/architecture.md](docs/architecture.md)

---

## Architecture & Features

- **Delta Microkernel (`kernel/`, Ring 0):**
  - Strictly hardware-agnostic microkernel core — PC chipset port I/O, ACPI/PCI, and MMIO details are isolated in `hal/board-pc` behind `hal-core` traits and Ring-3 driver servers.
  - Dual-architecture support for **`x86` (32-bit `i686`)** and **`x86_64` (64-bit AMD64)** with Multiboot1/Multiboot2 boot support for BIOS and UEFI, GDT/IDT fault diagnostics, `CR3` per-process virtual address spaces, and `W^X` protection.
  - **BeOS-Inspired SMP Multitasking (`M3`):** Preemptive SMP scheduler with priority tiers `1..=120`, a dedicated **Real-Time tier (`100..=120`)** for glitch-free background audio, and IPC Priority Inheritance.
- **ARM64 `.hsapp` Compatibility Layer (`compat-arm64/`, `M7`):**
  - Shares the canonical **`delta-abi`** (`userland/delta-abi`) syscall numbers, `128`-byte `IpcMessage`, `Shm`, `svc.desktop` / `svc.vfs` / `svc.audio` packet formats, **DeltaFS** WAL filesystem, and `<AppName>.hsapp/` bundle layout with `hollow-star-os-deck`.
  - Dispatches native `EM_386`/`EM_X86_64` executables directly in Ring 3 and runs unmodified `EM_AARCH64` `.hsapp` apps inside an isolated Ring-3 ARM64 translator bridging `svc #0` and `Shm` onto native syscalls.
- **Modular Netbook Desktop & UX (`userland/libdelta-ui`, `M6`):**
  - **Desktop Visual System:** Lightened deep-slate theme (`#131926` / `#1B2336`) accented with **Golden Yellow (`#F4B41A`)** and **Amber (`#FFD166`)**, concave-arc sharp-tip Hollow Star branding alongside clean convex-rounded / sharp `90°` window silhouettes (no inward corner bites), integer **frosted glass blur**, and smooth fixed-point **animations**.
  - **Bilingual UI:** **English (`EN`)** default + **Polish (`PL`)** localization everywhere.
  - **Typography:** Original GPL-3-safe **Calibri**-styled proportional humanist sans font + smooth **monospace** terminal font.
  - **Core Flows:** Mandatory **`1st Setup`** wizard, **`Help`** program, multi-window desktop compositor (`svc.desktop` with taskbar/dock + animated frosted `Alt+Tab` window switcher), graphical `Terminal.hsapp` running **GNU Bash** with 126 BusyBox commands (`dd`, `vi`, `tar`, `awk`, ...), `htop`, `ps`, `top` and `df` from `/system/bin`, colors and full-screen programs (the built-in `star>` shell stays on the serial port only), `Markdown Notes`, `File Explorer`, `Sys Info`, background RT `Media Player`, `Calculator`, `Games`, and `Settings` (automatically hiding Wi-Fi/BT controls when no wireless chipset/driver is present).

### How the system is built

Only the kernel runs with full rights. Drivers, file systems, the network and the desktop are ordinary processes, each in its own address space, and talk to each other through ports of the kernel.

```mermaid
flowchart TB
    subgraph Apps["Programs (Ring 3)"]
        native["Rust<br/>libdelta, libdelta-ui"]
        c["C and C++<br/>libdelta-posix, SDL2<br/>OpenGL ES, OpenCL"]
        arm["ARM64<br/>compat-arm64"]
    end
    subgraph Servers["Servers (Ring 3)"]
        desktop["Desktop<br/>svc.desktop"]
        vfs["Files<br/>svc.vfs<br/>DeltaFS, FAT32, ext2, ISO 9660"]
        net["Network<br/>svc.net"]
        pipes["Pipes<br/>svc.pipe"]
        wayland["Wayland server<br/>and Xwayland for X11"]
    end
    subgraph Drivers["Drivers (Ring 3)"]
        fb["Screen"]
        input["PS/2, USB"]
        disk["ATA, AHCI, SD"]
        audio["Sound"]
    end
    subgraph Ring0["Ring 0"]
        kernel["Delta Kernel<br/>memory, scheduler, ports, shared memory, interrupts"]
        hal["hal/board-pc<br/>ACPI, PCI, APIC, timers"]
    end
    hw["PC with x86 or x86_64"]

    native & c & arm --> desktop & vfs
    native & c --> net
    c --> pipes & wayland
    wayland --> desktop
    desktop --> fb & input & audio
    vfs --> disk
    Drivers -- "system calls and ports" --> kernel
    kernel --> hal --> hw
```

The arrows between processes are messages, and each of them goes through the kernel. The server of the network also has the drivers of the network cards.

A program draws into memory that it shares with the desktop, so the picture of a window is not copied through the kernel:

```mermaid
sequenceDiagram
    participant P as Program
    participant K as Delta Kernel
    participant D as Desktop
    participant S as Screen driver
    P->>K: create shared memory, allow the desktop to use it
    P->>K: message to svc.desktop: open a window
    K->>D: message with the number of the memory
    P->>P: draw into the shared memory
    P->>D: this part has changed
    D->>D: put all windows together
    D->>S: show the changed part
    D-->>P: keys and pointer
```

From switching on to the desktop:

```mermaid
flowchart TB
    grub["GRUB (BIOS or UEFI)"] --> kernel["Delta Kernel"]
    kernel --> drivers["Drivers and network"]
    kernel --> desktop["Desktop"]
    kernel --> init["init"]
    init --> files["Pipes, file systems, network drives"]
    files --> login["Login"]
    desktop --> login
    login --> apps["Programs"]
```

---

## Hardware Targets

| Architecture | Target / CPU Class | Boot / Firmware | Status |
| :--- | :--- | :--- | :--- |
| **`x86` (32-bit `i686`)** | Intel Atom N270/N280/N450 (32-bit), Celeron M, Pentium M, VIA C7 (`256 MiB+` RAM) | Legacy BIOS and IA-32 UEFI | **Works** (QEMU and an eMachines eM250 netbook) |
| **`x86_64` (64-bit)** | Intel Atom N450/N550/D525, Core 2 Duo, early Core i3/i5 (`512 MiB+` RAM) | Legacy BIOS and x86_64 UEFI | **Works** (QEMU and a ThinkPad L540) |

---

## Downloads

Every version is on **[GitHub Releases](../../releases)**. Those from the branch `testing` are marked as pre-releases.

| File | For |
| :--- | :--- |
| `hollow-star-os-X.Y.Z.iso` | CD or DVD, or `-cdrom` in QEMU |
| `hollow-star-os-X.Y.Z-usb.img` | USB stick |
| `SHA256SUMS` | Checks the files: `sha256sum -c SHA256SUMS --ignore-missing` |
| `version`, `sums`, `grub.cfg`, `kernel-*.elf`, `*.hspkg` | The Update program of an installed system; nothing to download by hand |

Both images start on x86 and x86_64, with a BIOS or UEFI.

---

## Updates

An installed system updates itself from GitHub: **Start → Utilities → Update → Check online**. It takes the newest release, downloads the kernel and all programs of the system over HTTPS, checks their signature (Ed25519) and SHA-256 digests and installs them. Your files in `/user` stay, and the old kernel stays in the boot menu as *Previous version*.

- *Also test versions* is on at first, because all versions so far are test versions. Turn it off to get only finished ones.
- The system also looks for updates by itself, every hour, every 2 or 4 hours, or never (*Settings → General*). When there is one, administrators get a notification with *Install* and *Remind me later*. All notifications stay under the bell in the top bar (Super+N).
- Without a network: plug in a USB stick with a newer Hollow Star OS, and Update offers that one.
- From a server of your own: `./delta.sh update-folder` makes the files, and `/user/config/update-url` has the address of the folder (`http://<computer>:8000`).
- Systems before 0.7.139 cannot do this yet. Update them once with a USB stick.

A system that runs from a USB stick or disc is not updated; write the new image instead.

---

## Accounts and files

Each account has its own folder, `/user/<name>`, with its desktop, documents, music and settings. `/user` shows these folders next to the shared ones (`apps`, `Fonts`, `sounds`, ...). Plain accounts cannot open the folders of others; administrators can. Programs may write `/user/desktop`, which means the desktop of the account that runs them.

### Kernel console `star>`

Type `star` in the Terminal, or use the serial port (115200 baud). It asks for the name and password of the **head administrator**: the account that was made first. That account needs a password (*Settings → Accounts*). `help` lists the commands. Besides files, disks, programs and the network there are commands close to the hardware:

| Command | What it does |
| --- | --- |
| `mem`, `poke` | Read and write physical memory and registers of devices |
| `in`, `out` | Read and write ports |
| `pci` | List PCI devices, read and write their settings |
| `msr`, `regs`, `cpuid` | Registers of the processor |
| `sector` | Show a sector of a disk |
| `ps`, `kill`, `log`, `hw` | Processes (also drivers), kernel messages, found hardware |
| `crash` | Stop the system with the crash screen |

`update` installs the newest system without the desktop, also over the serial port; `update check` only looks for one, and `update --restart` starts it at once. The Terminal has the same command, for administrators.

**Writing with these commands can stop the computer or damage data.** `exit` closes the console. Other administrators cannot change or remove the head administrator. Before the first account is made, the console on the serial port opens without a password.

---

## Hollow Star VM (macOS)

The app runs the x86_64 system in a window on a Mac, with QEMU for the emulation. It shares the clipboard, files and the battery, and draws with the graphics processor of the Mac: the desktop, OpenGL ES 1.1 and 2.0, and OpenCL. Update works in it as on an installed system. After the update choose *Restart*, and the app starts the new version; *Machine → Start Version Before the Update* goes back.

*Machine → Erase and Reinstall System…* gives the machine a new system, from GitHub or without the network. 1st Setup then takes the language and the time zone of the Mac and explains how both work together.

---

## Graphics and computing for programs

| Library | On a PC | In Hollow Star VM |
| :--- | :--- | :--- |
| OpenGL ES 1.1 (`-lGLESv1_CM`), 2.0 with shaders (`-lGLESv2`) | processor | Metal |
| OpenCL 1.2 (`-lOpenCL`) | all processor cores | Metal compute |
| SDL 2 (`ports/sdl2`) | yes | yes |

Try `/system/apps/Shaders.hsapp` and `/system/apps/Compute.hsapp`. How to build programs for the system: [docs/guides](docs/guides/README.md).

---

## Versioning Policy

This repository uses `MAJOR.MILESTONE.PATCH`:
- **`MAJOR`**: Major architectural rewrite or breaking kernel/ABI milestone.
- **`MILESTONE`**: The last completed milestone (M7 is `0.7.x`).
- **`PATCH`**: Bugfixes and new features.

---

## Build & Run (macOS / Linux + QEMU)

### Prerequisites
- Rust `stable` toolchain with components `rustfmt`, `clippy`, `llvm-tools`, and `rust-src` (pinned in [rust-toolchain.toml](rust-toolchain.toml)).
- QEMU x86 emulators: `qemu-system-i386` and `qemu-system-x86_64` (e.g., `brew install qemu` on macOS).

### Commands
```bash
# Full dual-arch CI pipeline (fmt, clippy, host unit tests, QEMU i386 + x86_64 smoke tests)
./delta.sh ci

# Build kernels for both architectures (target/kernel-x86.elf & target/kernel-x86_64.elf)
./delta.sh build

# Build or smoke-test a single architecture
ARCH=x86 ./delta.sh smoke
ARCH=x86_64 ./delta.sh smoke

# Formatting and Clippy checks (-D warnings) for both i686 and x86_64
./delta.sh check

# Run host unit tests (scheduler, IPC, ELF loader, file systems, ABI and others)
./delta.sh unit

# Interactive QEMU session with the kernel console star> on the serial port (the Terminal window runs Bash); type 'help' (Ctrl+A then X to exit in terminal mode, or QEMU_DISPLAY=default for VGA window)
# Files are kept in target/disk-<arch>.img; delete it to start with an empty disk
ARCH=x86 ./delta.sh run
ARCH=x86_64 ./delta.sh run

# Desktop in a QEMU window
./run-gui.sh
```

### Try it from a USB stick
```bash
python3 tools/flash_usb.py
```
The script lists the disks, asks which one to erase and writes the system to it. Then start the PC from the stick. Nothing on the PC's own disk is changed unless you write files there, and files on the live system are lost at restart.

The first build needs `grub-mkimage` and the GRUB modules. Debian and Ubuntu: `apt install grub-common`.

### Try it from a CD or DVD
```bash
./delta.sh iso
```
This makes `target/hollow-star-os.iso` for PCs with a BIOS or UEFI (32-bit and 64-bit). Burn it to a CD or DVD, or start it in QEMU with `-cdrom target/hollow-star-os.iso`. The system runs from memory, so the disc can be taken out.

### Install it on a hard disk or SSD
Start the system from the USB stick, the disc or the network and double-click **Install** on the desktop. It puts Hollow Star OS into the free space of the disk, next to other systems, or on the whole disk. Partitions of other systems stay, and the start menu offers them. Try it on a copy of a disk image first; it has not been tested on a real computer yet.

### Open its disks on macOS and Linux
```bash
mkdir disk
./delta.sh mount target/disk-x86_64.img disk
```
The folder then shows the DeltaFS partitions, which you can read and write. A real disk works too, for example `/dev/disk4` or `/dev/sdb`, but usually needs `sudo`. Nothing has to be installed on macOS; Linux needs `fusermount3` (package `fuse3`). Close the folder (`umount disk`, on Linux `fusermount3 -u disk`) before you unplug the disk or start the system from it. A real USB stick worked on Linux; real disks on macOS have not been tested yet.

`deltafs --format <partition>` (the program is in `tools/deltafs`) makes an empty partition usable, for example for music on the rest of the USB stick. The Player finds songs in its `music` folder.

---

## Documentation

- [Architecture Specification](docs/architecture.md)
- [Delta Scheduler Design (BeOS-Inspired)](docs/scheduler.md)
- [Milestone Roadmap (M1–M7 & v1.0.0)](docs/MILESTONES.md)
- [Planned features (TBA, in Polish)](docs/features_tba.md)
- [Repository Layout](folder_structure.txt)

---

## License

Licensed under the **GNU General Public License v3.0** — see [LICENSE](LICENSE) for the full text.

**Exception — the C library.** The crates that end up inside programs linked with
`libc.a` (`userland/delta-abi`, `userland/libdelta`, `userland/libdelta-posix` with its C headers and
sources, and `userland/libc-delta`) are licensed under the **GNU Lesser General Public License
v2.1 or later** — see [LICENSES/LGPL-2.1-or-later.txt](LICENSES/LGPL-2.1-or-later.txt). Like glibc,
this lets programs under other licenses (GPL-2.0-only BusyBox, GPL-3 Bash, BSD and MIT tools) be
built with `tools/delta-cc` and shipped as packages. Everything else, the kernel included, stays
GPL-3.0-or-later.

**Sounds.** The standard sounds are those of the freedesktop.org sound theme, under CC-BY-SA 3.0,
CC-BY 3.0 and the GPL — see [apps/sounds/freedesktop/CREDITS](apps/sounds/freedesktop/CREDITS).
