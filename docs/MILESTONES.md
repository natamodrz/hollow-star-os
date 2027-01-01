# Milestone Roadmap — Hollow Star OS (Standard Edition)

Features planned on top of these milestones: [features_tba.md](features_tba.md).

> Core rule for every milestone: `kernel/` stays strictly decoupled from PC chipset ports/MMIO (`hal-core` + `hal/board-pc` / Ring-3 drivers), and `./delta.sh ci` MUST pass (`rustfmt`, `clippy -D warnings`, host unit tests, and headless QEMU smoke tests on **both `qemu-system-i386` and `qemu-system-x86_64`**).

---

## Status Overview

| Milestone | Name | Status | Key Deliverables |
| :--- | :--- | :--- | :--- |
| **M1** | Boot & Serial (`x86` + `x86_64`) | **Completed** | Workspace, `LICENSE`/`CONVENTIONS`, Multiboot1/2 entry, 32->64 trampoline, GDT/IDT, `COM1` + VGA text, QEMU i386 + x86_64 CI |
| **M2** | Memory, Exceptions & Timer | **Completed** | E820 PMM (`4 KiB`), `CR3` `W^X`/`NX` paging + higher-half physmap (`0xC000_0000` / `0xFFFF_8000_0000_0000`), 8259 PIC (`0x20..0x2F`), PIT `100 Hz` timer IRQ |
| **M3** | SMP & BeOS Scheduler | **Completed** (QEMU; not yet tested on a physical netbook) | ACPI `MADT`, Local APIC, `INIT-SIPI-SIPI` start of up to 8 CPUs, kernel threads and context switch, BeOS `1..=120` scheduler with RT tier and priority inheritance |
| **M4** | Ring 3 Isolation, Capabilities & IPC | **Completed** (QEMU; not yet tested on a physical netbook) | Isolated Ring-3 processes, `delta-abi` system calls through `INT 0x80`, `Port*` + `Shm*`, `VmAllocate`/`VmProtect` (base for `.dkex`/`.dylib`), `drv-serial`, `init`, interactive shell that starts ELF programs |
| **M5** | Storage (`ATA/AHCI`) & VFS (`DeltaFS`) | **Completed** (QEMU; not yet tested on a physical netbook) | Ring-3 `drv-ata` for IDE and AHCI disks (`svc.blk`), `vfsd` (`DeltaFS` + `FAT32` with long names + read-only `ext2` and ISO 9660 `/cd`), programs started from disk, background jobs in the shell |
| **M6** | Netbook GUI, Multitasking & Audio | **Completed** (QEMU and a netbook, eMachines eM250) | `libdelta-ui` (Calibri + `8x14` Mono, `#131926` slate + `#F4B41A`/`#FFD166` Yellow-Gold, convex-rounded windows + Bezier logo, blur & animations), `drv-fb` (`1024x600`), `drv-ps2` + `drv-usb`, `drv-audio` (`AC'97`/`HDA` RT `110`), multitasking desktop `svc.desktop` (`Alt+Tab` + dock), `1st Setup` (`EN`/`PL`), `Help` program, desktop programs |
| **M7** | ARM64 `.hsapp` Translation (`compat-arm64`) | **Completed** (QEMU; not yet tested on a physical netbook) | `EM_AARCH64` programs start in `arm64-runner`: AArch64 interpreter (integer, loads/stores, the Advanced SIMD the compiler emits) and `svc #0` bridge. Real Deck `Hello` and `Terminal` open windows on the desktop |
| **v1.0.0** | Netbook Installer, UEFI & Releases | Planned | Live/installable BIOS+UEFI `.iso`/`.img` for `x86` and `x86_64`, Ethernet (`e1000`/`rtl8139`) with a TCP/IP stack and sockets (0.7.44+, TBA-21), GitHub Releases via `gh` |

---

## Milestone Details

### M1 — Boot & Serial (`x86` + `x86_64`) *(Completed)*
- **Scope:**
  - Repository alignment (`LICENSE` GPL-3.0, `.gitignore` with `first-prompt.txt`, `AGENTS.md`, `folder_structure.txt`, `docs/`, English `README.md` with top vibe-coded `> [!WARNING]`).
  - Dual-arch Cargo workspace (`kernel/`, `hal/hal-core/`, `hal/board-pc/`, `userland/delta-abi/`, `userland/libdelta/`, `drivers/drv-serial/`, `fs/`, `compat-arm64/`, `apps/hello/`).
  - Dual Multiboot1 (`0x1BADB002`) + Multiboot2 (`0xE85250D6`) entry on both `targets/i686-unknown-none.json` (`x86` 32-bit) and `x86_64-unknown-none` (`x86_64` 64-bit via 32-to-64 long-mode trampoline).
  - `hal-core` Multiboot1/Multiboot2 `BootInfo` parser with host unit tests; `board-pc` 16550 `COM1` serial console, `0xB8000` VGA text fallback, `CPUID` vendor/brand probing, and ACPI RSDP scanner.
  - Real `x86` and `x86_64` GDT + 256-gate IDT exception tables installed before printing `Milestone M1 OK`.
- **Acceptance:** `./delta.sh ci` passes `fmt`, `clippy -D warnings`, host unit tests (`hal-core`, `delta-abi`, `vfs-core`, `compat-arm64`), and QEMU smoke tests in both `qemu-system-i386` and `qemu-system-x86_64`.

---

### M2 — Memory, Exceptions & Timer (`x86` + `x86_64`) *(Completed)*
- **Scope:**
  - `IrqSpinLock<T>` (`kernel/src/sync/mod.rs`) preserving `EFLAGS`/`RFLAGS` interrupt state across critical sections, plus `kernel/src/board.rs` & `kernel/src/irq/mod.rs` keeping PIC/PIT details behind `hal-core` traits.
  - 4 KiB bitmap PMM (`kernel/src/mem/pmm.rs`) tracking up to 4 GiB RAM on `x86` and 64 GiB on `x86_64` (0.7.46), reserving `0..1 MiB`, kernel image spans, and non-usable E820 regions.
  - Dual-arch kernel paging with strict `W^X` (`kernel/src/arch/x86/mmu.rs` 2-level 4 KiB paging with `CR0.WP` + `0xC000_0000` higher-half physmap; `kernel/src/arch/x86_64/mmu.rs` 4-level `PML4` with `IA32_EFER.NXE` + 4 KiB split kernel pages + `0xFFFF_8000_0000_0000` physmap).
  - Dual 8259A PIC (`hal/board-pc/src/pic8259.rs`, vectors `32..=47`) and 8254 PIT (`hal/board-pc/src/pit8254.rs`, `100 Hz` periodic IRQ0) wired through IDT vectors `32..=47`.
- **Acceptance:** `./delta.sh ci` passes `fmt`, `clippy -D warnings`, 11 host unit tests, and debug/release QEMU smoke tests on `qemu-system-i386`, `qemu-system-x86_64`, and Atom `n270` (`Milestone M2 OK`).

---

### M3 — SMP & BeOS Scheduler (`x86` + `x86_64`) *(Completed)*
- **Scope:**
  - `kernel/sched-core`: scheduling policy without `unsafe`, locks or hardware, covered by host tests. `kernel/src/sched` performs the context switches it decides on.
  - Kernel threads with 32 KiB stacks (16 KiB until 0.7.37; a guard word at the bottom stops the system at the next switch if a thread went past it), priorities `1..=120`, time slices, Real-Time tier, CPU affinity, blocking without lost wakeups, and priority inheritance (`boost_priority`), which M4 uses for IPC.
  - CPU list from ACPI `MADT` (`hal/board-pc/src/acpi.rs`), Local APIC driver (`lapic.rs`), one TSS per CPU, and an AP start-up path shared by both architectures (`kernel/src/arch/ap_boot.rs`).
  - PCs without a Local APIC run on one CPU, driven by the PIT.
- **Acceptance:** `./delta.sh ci` boots 4 CPUs and 1 CPU on both architectures. The boot self-test (`kernel/src/selftest.rs`) checks preemption, wakeups between CPUs and priority inheritance (`Milestone M3 OK`).

---

### M4 — Ring 3 Isolation, Capabilities & IPC (`x86` + `x86_64`) *(Completed)*
- **Scope:**
  - The kernel moved to the top of the address space. Every process has its own page tables below 2 GiB.
  - `kernel/ipc-core` (ports, capabilities, calls, services, IRQ lines) and `kernel/elf-core` (ELF32/ELF64 loader checks) contain no `unsafe` code and have host tests.
  - Shared memory is visible only to its owner and to processes the owner allowed. `VmAllocate` and `VmProtect` never give memory that is both writable and executable.
  - `drv-serial` runs in Ring 3 with access to its own I/O ports only, and receives its interrupt as a message.
  - A process that breaks the rules is stopped with exit code `128 + exception`; everything else keeps running.
- **Acceptance:** `./delta.sh ci` boots both architectures with 4 CPUs and 1 CPU. `init` starts `userland/selftest`, which tries forbidden accesses and checks IPC, shared memory and cleanup (`Milestone M4 OK`). The test then types `hello` in the shell and waits for the program's answer.
- **Limits:**
  - Programs cannot use the FPU or SSE, because the kernel does not save their registers yet.
  - 32-bit `x86` has no `NX` protection: data pages can be executed there. The same applies to `x86_64` PCs whose CPU or BIOS does not offer it.
  - Programs get memory from the first 768 MiB on `x86` and all RAM up to 64 GiB on `x86_64` (DMA pages below 4 GiB).
  - `PowerControl` restarts the computer, or switches it off through ACPI (switching off is only tested in QEMU).
  - The shell needs a serial port until the keyboard and screen drivers of M6.
  - `SYSENTER` and `SYSCALL` are not used; `INT 0x80` works on every supported CPU.

---

### M5 — Storage & VFS (`x86` + `x86_64`) *(Completed)*
- **Scope:**
  - `hal/board-pc/src/pci.rs` finds IDE and AHCI controllers. `drv-ata` drives both in Ring 3 and can reach only their registers.
  - `fs/` (`vfs-core`) contains the file systems without `unsafe` code and with host tests, including power failures at every write and damaged disks. `fs/vfsd` serves them as `svc.vfs`.
  - `./delta.sh mount <disk> <folder>` opens DeltaFS disks on macOS and Linux (tested with disk images and, on Linux, a USB stick). `deltafs --format <partition>` prepares an empty partition.
  - DeltaFS is compatible with Deck in both directions, including volumes that Deck has grown. A failed write leaves the old file intact.
  - Shell commands `ls`, `cat`, `write`, `mkdir`, `rm`, `df`, `run`, `jobs`, and `&` for background programs.
  - `fs/examples/mkdisk.rs` creates disk images. `./delta.sh run` keeps one per architecture in `target/`.
- **Acceptance:** `./delta.sh ci` boots both architectures with 4 CPUs and 1 CPU (`Milestone M5 OK`). It writes a file on an IDE disk, starts a program from that disk, then boots the same disk on an AHCI controller and reads the file.
- **Limits:**
  - IDE disks use PIO, which keeps the CPU busy during transfers. Since 0.7.151 one instruction moves up to 16 sectors, so programs of 1 MB start in about 0.12 s in a virtual machine (KVM) instead of about 5 s. DMA is not used yet.
  - Only primary MBR partitions are found, no GPT or logical ones.
  - Paths are limited to 64 bytes and files to 16 MiB per request. `ext2` is read-only.
  - Any program can use `svc.blk` and `svc.vfs` until the sandbox (TBA-5) exists.
  - A driver that uses DMA could reach all memory, because there is no IOMMU support.
  - `/user` does not grow by itself (TBA-1.5).

---

### M6 — Netbook GUI, Multitasking & Audio (`x86` + `x86_64`) *(Completed)*
- **Done:**
  - `drv-fb` shows frames on the screen the boot loader has set up, in any size and with 15 to 32 bits per pixel. `drv-ps2` reads the keyboard, mouse and touchpad.
  - `userland/desktop`: several windows at once with KolibriOS-like title bars, and the look of Deck: top bar, dock, Start, large clock and starry wallpaper. `Alt+Tab`, `Alt+F4`. Programs: Terminal, Notes, Files, System, Settings, Help, Calculator, Player (music with covers, playlists and a mini player), Mines and Paint (PNG pictures). The wallpaper can move. `F1` belongs to programs, and `F2` (★ menu) can be turned off in Settings.
  - Icons and files on the desktop, with renaming, dragging, a right-click menu and a Trash (`apps/files`). Files can be dragged between windows. `drv-rtc` reads date and time.
  - `1st Setup` (`apps/setup`), English and Polish desktop and programs, and Polish letters with the right Alt key. The settings are in `/user/config/os.cfg`, as in Deck.
  - Blurred glass behind the dock and Start. Windows fade and slide when they open, close or minimize.
  - All windows can be resized and can fill the screen. Windows can stay above the others or have no border (menu Window); the mini player does both. Clipboard for text and files. Settings (`apps/settings`) for language and color, with the color schemes of Deck.
  - Sound: `drv-audio` (`svc.audio`) mixes the sounds of all programs on AC'97 and HD Audio devices. `apps/sounds` plays the sounds of the desktop: built-in sounds of freedesktop.org, or a sound theme. Volume and sounds are in Settings.
  - Sound themes (`.stheme`): `tools/stheme.py` packs 18 named sounds into one file and takes it apart again. A double-click on a theme installs it for later use.
  - `drv-usb`: USB keyboards, mice and hubs on UHCI, OHCI, EHCI and xHCI (USB 3) controllers, also plugged in while the system runs. EHCI controllers leave slower devices to the controllers beside them, if there are any. Tablets and the absolute pointer of virtual machines work too (0.7.124).
  - In the app Hollow Star VM on a Mac (0.7.124): common clipboard, battery of the Mac, dropped files and a shared folder (`drv-host`). The screen takes the size of the window, and the Mac draws the pointer (0.7.125). The graphics processor of the Mac shows the desktop and draws its blur and the windows that appear (0.7.127). It also draws in 3D for programs with OpenGL ES 1.1, `libgl` or `libvulkan` (0.7.128), with shaders for OpenGL ES 2.0 (0.7.137), and runs kernels of OpenCL (0.7.138, on a PC the processors do). Programs made for Linux draw with it too, with OpenGL 3.3 (0.7.232) and Vulkan 1.3 (0.7.235).
  - Updates from GitHub, also in Hollow Star VM (0.7.139). `/user` shows a folder for each account (0.7.140). `star>` is the kernel console of the head administrator, with commands close to the hardware (0.7.144). Panel with notifications, and a check for updates every 1, 2 or 4 hours (0.7.145). Sockets of `AF_UNIX` with passing of descriptors for programs in C, the first step to Wayland (0.7.146). Memory that programs share, `epoll`, `eventfd` and `timerfd`, the second one (0.7.147). A Wayland server that shows windows of programs as windows of the desktop, the third one (0.7.148). Menu of Ctrl+Alt+Del (0.7.149). `libwayland`, `libxkbcommon`, `pixman` and `libffi`, and SDL 2 with its Wayland driver (0.7.150). Pseudoterminals, and the terminal `havoc` as the first ordinary program from Linux (0.7.152). 70 more commands such as `dd`, `vi`, `tar` and `top`, and colors and programs that fill the window in the Terminal (0.7.153). `/proc` as on Linux, with ncurses and htop, and the mouse in the Terminal (0.7.154). X11 programs in windows of their own through Xwayland, such as `xeyes` and `xterm` (0.7.155). Menus, one clipboard, pointers and sizes for programs of Wayland and X11, and packages of xterm, xclock and havoc (0.7.156). Smooth fonts for X11 programs with FreeType, fontconfig and Xft (0.7.157). Swap file and memory that comes with its first use, I/O in htop, and the first programs made for Linux on `x86_64`, such as its Bash (0.7.158). Debian 13 as a package, with `apt`, `dpkg` and threads (0.7.159). Update finds missing files of the system and adds them (0.7.160). X11 programs keep up with the pointer, also in emulators, and the layer for Linux programs is called lin-compat (0.7.161). Programs made for Linux can use OpenCL 1.2 and OpenGL ES 2.0, also in windows of X11 (0.7.164). Programs from Debian have their own folder in Start, a penguin on their icons and a program that chooses, copies and updates their system; the Terminal has tabs and shows pictures (sixels) (0.7.165). Installing packages is about ten times faster, `apt install` needs nothing special, and Debian's programs can use OpenGL 4.5 and Vulkan, drawn by the processor (0.7.166). Many small files are written about nine times faster, updates of the Linux package keep what `apt` installed, and `linux -f` makes the small Debian a full one (0.7.167). Programs made for Linux are now a part of the system that an administrator turns on: `lin-compat` or the program Linux downloads a system or takes an archive of one, puts it where the user wants, and has options for what the programs get (0.7.168). 1st Setup takes the language and the time zone of the Mac in Hollow Star VM, which can now erase the machine and install the system itself (0.7.170). `wget` and `ftp` download files that are larger than the memory (0.7.171). So can `cp`, `dd`, `tar` and all other programs in C, and dates work after 2038 (0.7.172). Pipes move much at once and `printf` has a buffer, so commands with `|` are many times faster (0.7.173). `run` in the Terminal (0.7.174). A dock that moves when programs open, close or cover it, and a Start menu of 7 by 4 (0.7.175). The Terminal asks before it closes a program that still runs (0.7.176). `apt` and `dpkg` without errors (0.7.177), and faster servers with several processors (0.7.178). `linux -f`, the full Debian, installs to its end (0.7.179). Linux programs wait with `epoll` and have `eventfd` and `timerfd` (0.7.181), and 32 more small system calls (0.7.182), `inotify` and shared memory of System V (0.7.183), and its semaphores and message queues (0.7.184). `inotify` for opened and read files and on network drives (0.7.185). `swap`, `swapon` and `swapoff` change the swap file without a restart (0.7.186). Only the system reads `/user/accounts` and the sectors of disks, and passwords have Argon2id hashes (0.7.187). Linux programs are told that there is no `seccomp` (0.7.188) and there are no namespaces (0.7.189). Firefox runs in a window with `lin-compat`: `fork` copies pages only when they are written, programs can make code while they run, and the Wayland server knows surfaces inside surfaces (0.7.190). The command `update` on `star>` and in the Terminal updates the system without the desktop, also over the serial port (0.7.191). Touchpads of Elantech and ALPS scroll and tap, not tried on hardware yet (0.7.192). Brightness of a laptop's screen with its keys and in the top bar, through ACPI (0.7.193). Multimedia keys of USB keyboards, which also control the Player in the background (0.7.194). ALPS clickpads with protocol 7, only simulated (0.7.195). Windows and menus of X11 programs close without a second of waiting (0.7.196). Programs have their own icons in the dock and in Start: PNG files of bundles and of Linux programs, those that X11 programs bring along, and letters for the rest (0.7.197). Folders with more than 7776 files, which Arch Linux needs (0.7.198). Linux programs can read a folder twice, so `pacman` finds the installed packages (0.7.199). Archives and packages unpack faster: small writes go to the disk together, while a second thread sends the next ones (0.7.200). Linux programs can start others with a small stack, without which Firefox waited forever (0.7.201). They read the time without a system call, and system calls no longer wait for the scheduler (0.7.202). `svc.pipe` looks only at what has changed, so pages load in Firefox in an emulated computer too (0.7.203). Shared memory that one thread gives back no longer stays visible to the others, which crashed programs and the system (0.7.204). 512 open files for a program (0.7.205). Programs for Linux are called `linux-<name>` in the lists of processes, and the top bar and the dock name the program of a window, not its page (0.7.206). Programs for Linux have sound through ALSA, and a slow disk no longer stops all threads of such a program (0.7.207). In Hollow Star VM the graphics processor of the Mac draws for them, first up to OpenGL 2.1 (0.7.231), then OpenGL 3.3 and WebGL in Firefox, without a setting (0.7.232). On computers with one CPU, a busy program no longer slows the requests of others to the system down to 40 ms each (0.7.233). systemd and dbus install in Debian, which `firefox-esr` brings along (0.7.234).
  - USB sticks and other USB disks (FAT32, DeltaFS, ext2) appear on the desktop and in Files while the system runs, and can be ejected. Two fit at the same time.
  - Windows with errors, warnings and information, also about files and folders.
  - `libdelta-ui`: original smooth fonts (proportional and monospace) with Polish letters, smooth icons and drawing functions.
  - Settings and Help have pages in a sidebar. Programs can add pages and entries with text files. Animations can be turned off, and the blur has a slider, for slow computers.
  - System has a page with diagnostic info: processor, ACPI, graphics, sound, USB, disks and network. Scroll bars in System, Notes, Files and Terminal, sliders in Settings, and a page that plays every sound.
  - The dock can be up to twice as large, and hides while a window fills the screen (this can be switched off). Right click pins programs to it, or unpins them.
  - `userland/libgl` is an OpenGL ES 1.0 for programs, drawn by the processor. The 3D page of Tests shows it and measures its speed.
  - Synaptics touchpads scroll with two fingers or at the right edge, and a tap with two fingers is a right click.
  - Guardian, stage 1 (TBA-9, 0.7.169): `sudo <command>` for administrators. The password is asked in a window of Guardian above everything, and in the console on `star>`; one approval is for one command. The login screen counts wrong passwords together with it.
  - Guardian, stage 2 (TBA-9, 0.7.169): drivers, packages and updates have Ed25519 signatures. Unsigned drivers and updates are refused, and an unsigned package needs a second click or the password. With developer mode (`guard`, Settings → Guardian) own keys count too. A firewall allows, asks or blocks the network for each application.
  - Computers can start the system from the network: `./delta.sh netboot` and `sudo tools/netboot.py target/netboot` on a computer in the same network (BIOS and UEFI, checked in QEMU).
  - Files and the desktop: a rectangle selects several icons (also `Ctrl+A`), which can be dragged, copied and put into the Trash together.
  - The charge of the battery is beside the clock (read through ACPI), with a flash while it charges.
  - The pointer has the four colors of Deck and three sizes. It becomes a text bar over text, a hand over buttons, and arrows while a window moves.
  - Files has a list of places: pinned folders, disks with their names, and the network, which has no driver yet.
  - Programs have their own menus in the top bar (File, Edit, View), with Window and Help added by the desktop.
  - Start screen with the current step. Before it, the boot menu shows how much has been read from the USB stick.
  - USB stick image (`./delta.sh usb`, `tools/flash_usb.py`) for BIOS and UEFI, 32-bit and 64-bit. It runs from memory, so files are lost at restart.
- **Checked:** `./delta.sh ci`, and the USB image in QEMU with 32-bit and 64-bit BIOS and UEFI. First test on a netbook (eMachines eM250 KAV60, Atom N270): the desktop runs. The second test showed that it is no longer slow while Start is open, but still has no sound. The third test showed that the sound works. The fourth test showed that the battery and the real screen size (1024x600) work.
- **Limits:**
  - EHCI without slower controllers (Intel Core of about 2010 to 2012) and xHCI have only run in QEMU, which cannot test slower devices behind the hubs of EHCI. The flash of the battery has not been seen on a netbook yet.
  - The Player opens WAV files with 16 bits and AAC-LC (`.m4a`, 32 to 48 kHz). MP3 and protected files do not play.
  - USB disks have only been tested in QEMU. Those with exFAT or NTFS, and those behind USB 3 hubs at full speed, do not open. Controllers with USB 1.1 only are slow.
  - Only files on `/user` can go to the Trash.
  - The text shell speaks only English.
  - A USB stick forgets the settings at restart, so `1st Setup` comes back each time.
  - Text mode shows only the start messages, because the shell then needs a serial port.

---

### M7 — ARM64 `.hsapp` Translation (`x86` + `x86_64`) *(Completed in QEMU)*
- **Scope:**
  - The kernel starts every `EM_AARCH64` program in `arm64-runner` (`compat-arm64/runner`) and maps the program read-only at `ARM64_PROGRAM` (`0x7000_0000`). Callers of `SpawnElf` (shell, Terminal, desktop, Deck programs) change nothing.
  - `compat-arm64/src/cpu.rs`: AArch64 interpreter for the integer instructions, loads and stores, exclusives, `MRS`/`MSR` of `TPIDR_EL0`/`FPCR`/`NZCV`/counter, and the part of Advanced SIMD that Rust emits (`MOVI`, `DUP`, `INS`, `UMOV`, `CMEQ`, `ADDP`, `EXT`, `ZIP`/`UZP`/`TRN`, shifts, across-lane, `LD1`/`ST1`, `FMOV`). Floating-point arithmetic is not used by Deck programs.
  - `compat-arm64/src/image.rs` places the program in pages of the runner (it also lies at `0x40_0000`); stack, `Shm` and `VmAllocate` pages keep their addresses.
  - `compat-arm64/src/bridge.rs`: `svc #0` with `x8` = `SyscallId` and `x0..x3` → native `INT 0x80`. Addresses in arguments are checked and translated; what the kernel writes as `usize` (`ShmCreate`, `ShmMap`) and `SysCaps` is widened to 64 bits for `x86`. Raspberry Pi hardware calls return `ENOSYS`.
  - `DECK=1` puts the Deck programs (built from `../hollow-star-os-deck` into `target/deck`) on test disks under `/system/apps/Deck/`.
- **Acceptance:** host tests run every data-processing instruction of six Deck programs (11 640 different instructions, 8 random register sets each) against the processor of an ARM64 Mac and run Deck `hello` on a pretend kernel; the smoke test runs the program of `tools/arm64_test.py` (`ARM64 OK`) on both architectures; Deck `Hello` and `Terminal` open windows on the desktop in QEMU.
- **Known limits:**
  - About 8 million guest instructions per second in QEMU, so Deck programs with frosted blur (`frost_box`) react to keys after seconds. Faster translation is TBA-22.
  - Windows of Deck programs are titled "Program".
