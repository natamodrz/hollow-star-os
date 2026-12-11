# Hollow Star OS (Standard Edition) — Architecture Specification

## 1. Vision & Core Principles

**Hollow Star OS** (Standard Edition) brings the **Delta Microkernel**, **BeOS-inspired preemptive multitasking**, **DeltaFS WAL**, and **`.hsapp` application ecosystem** from `hollow-star-os-deck` to **netbooks and older PCs** across two first-class CPU architectures:

1. **`x86` (32-bit IA-32 / `i686`):** Intel Atom N270/N280/N450 (32-bit mode), Celeron M, Pentium M, VIA C7, Eee PC / Aspire One class (`256 MiB – 2 GiB` RAM, Legacy BIOS Multiboot1/Multiboot2 and IA-32 UEFI).
2. **`x86_64` (64-bit AMD64):** Atom N450/N550/D525, Core 2 Duo, early Core i3/i5 (`512 MiB – 8+ GiB` RAM, Legacy BIOS Multiboot2 and x86_64 UEFI).

### Key Architectural Pillars
- **Minimal Trusted Computing Base (`kernel/`, Ring 0):**
  - Only physical/virtual memory (`PMM`/`VMM` `CR3`), thread scheduling, capability-based Port IPC, `Shm`, and IRQ routing run in Ring 0.
  - Strictly hardware-agnostic kernel logic: PC/chipset port I/O, 16550 UART, VGA text, PIC/APIC, PIT/HPET, ACPI, PCI, VESA/GOP, ATA/AHCI, PS/2, and AC'97/HDA details live behind `hal-core` traits (`hal/board-pc`) or in Ring-3 drivers (`drivers/*`).
- **True Preemptive Multitasking:**
  - BeOS-inspired SMP scheduler (`1..=120`, Real-Time audio/media tier `100..=120`, IPC Priority Inheritance), isolated per-process `CR3` address spaces, and a multi-window `svc.desktop` compositor supporting background playback while foreground apps run.
- **ARM64 `.hsapp` Binary Compatibility (`compat-arm64/`):**
  - Transparent ELF `e_machine` dispatch: native `EM_386`/`EM_X86_64` binaries execute directly in Ring 3, while unmodified `EM_AARCH64` `.hsapp/exec` binaries compiled for `hollow-star-os-deck` execute inside a Ring-3 AArch64 interpreter/translator mapping `svc #0` + `Shm` + `IpcMessage` directly onto native `delta-abi`.

---

## 2. Layered System Diagram

```text
+-----------------------------------------------------------------------------+
|  apps/          System & User Bundles (<AppName>.hsapp/)                    |
|                 Setup, Launcher, Terminal, Notes, Files, Media RT, Games    |
+-----------------------------------------------------------------------------+
|  compat-arm64/  Transparent EM_AARCH64 (.hsapp) Binary Translation Runtime  |
|                 (A64 decoder/interpreter + svc #0 -> delta-abi + Shm map)   |
+-----------------------------------------------------------------------------+
|  userland/      libdelta, libdelta-ui (smooth fonts + icons), init, shell    |
+-----------------------------------------------------------------------------+
|  drivers/ & fs/ Ring-3 Isolated Driver & VFS Servers                        |
|                 drv-serial, drv-fb, drv-ps2, drv-ata, drv-audio, vfsd       |
+=============================================================================+
|  Syscall Boundary (Ring 3 <-> Ring 0: INT 0x80)                             |
+=============================================================================+
|  kernel/        Delta Kernel (Ring 0)                                       |
|                 - arch/x86 (32-bit GDT, IDT, Paging/PAE, LAPIC)             |
|                 - arch/x86_64 (64-bit Long Mode, GDT, IDT, PML4, SMP)       |
|                 - BeOS-style SMP Scheduler (1..=120, RT + PI)               |
|                 - Port IPC, Capabilities, Shm, IRQ Forwarding               |
+-----------------------------------------------------------------------------+
|  hal/           hal-core (traits + Multiboot1/2 BootInfo parser)            |
|                 board-pc (COM1/2 16550, VGA text, CPUID, ACPI RSDP, PCI)    |
+-----------------------------------------------------------------------------+
|  Hardware       x86 / x86_64 Netbooks & Legacy PCs + QEMU i386 / x86_64     |
+-----------------------------------------------------------------------------+
```

---

## 3. Dual-Arch Boot & M1 Hardware Abstraction

### Secondary CPUs (Active from M3)
- The trampoline at physical `0x8000` enters protected mode and jumps to `ap_entry32`, which copies the boot CPU's control registers. Each CPU has its own TSS, and `cpu_index()` reads the CPU number from the task register.
- Device registers are mapped uncached through `map_device_page`: a window at `0xF000_0000` on `x86`, the physmap on `x86_64`.

### Address Space (Active from M4)

| Range | Contents |
| :--- | :--- |
| `0x1000..0x2000_0000` | Program (linked at `0x40_0000`) |
| `0x2000_0000..0x5000_0000` | Shared memory |
| `0x5000_0000..0x7000_0000` | `VmAllocate` |
| up to `0x7FFF_F000` | Stack, 128 KiB |
| `0xC000_0000` on `x86`, `0xFFFF_FFFF_8000_0000` on `x86_64` | Kernel, loaded at physical 1 MiB |

Everything a program can use lies below 2 GiB, so an address returned by a system call is never negative, which would mean an error. `kernel/build.rs` gives the kernel's address to the shared linker script `hal/board-pc/linker.ld`.

### Boot Entry Contract (`_start32` at physical `0x0010_0000`)
- Both `x86` (`i686`) and `x86_64` kernels embed **both Multiboot1 (`0x1BADB002`) and Multiboot2 (`0xE85250D6`)** headers inside `.multiboot` at the start of the `0x0010_0000` (1 MiB) load image:
  - **`x86` (`i686`):** Bootloader enters `_start32` in 32-bit Protected Mode -> clears `.bss` -> sets 16-byte aligned kernel stack -> passes `(boot_magic, boot_info_addr)` to `kernel_main`.
  - **`x86_64`:** Bootloader enters `_start32` in 32-bit Protected Mode (`EAX=magic`, `EBX=info`) -> verifies `CPUID` Long Mode (`LM`) support -> clears `.bss` -> constructs 4-level page tables (`PML4 -> PDPT -> 4x PD` covering `0..4 GiB` with 2 MiB huge pages, mapped both at their physical addresses and at the kernel's) -> activates `CR4.PAE`, `IA32_EFER.LME`, `CR0.PG|WP` -> loads 64-bit GDT and far-jumps to `_start64` -> invokes `kernel_main(boot_magic, boot_info_addr)`.
- **QEMU Compatibility:**
  - `qemu-system-i386 -kernel target/kernel-x86.elf` boots the 32-bit ELF directly via Multiboot1.
  - `qemu-system-x86_64 -kernel target/kernel-x86_64.mb.elf` boots the `llvm-objcopy -O elf32-i386` Multiboot1 projection of the 64-bit kernel (while GRUB2 Multiboot2 boots the native `ELF64` directly, and upcoming UEFI loaders boot `BOOTIA32.EFI` / `BOOTX64.EFI`).
- **GDT & IDT (Active from M1–M2):**
  - Both architectures initialize flat kernel/user descriptors (`0x08` KCODE, `0x10` KDATA, `0x18`/`0x20` Ring-3 segments + TSS slot) and a full 256-vector IDT capturing CPU exceptions (`#DE..#XM`) and dispatching remapped 8259 PIC IRQs (`32..=47`, `IRQ0` `100 Hz` PIT timer) with register/fault diagnostics over `COM1` (`0x3F8`) and VGA text (`0xB8000`).
- **PMM & W^X Paging (Active from M2):**
  - 4 KiB bitmap PMM (`kernel/src/mem/pmm.rs`) up to 4 GiB on `x86` and 64 GiB on `x86_64`, protecting `0..1 MiB`, kernel sections, and non-usable E820 regions.
  - `x86`: 2-level 4 KiB paging (`CR3`) with `CR0.WP` (`W^X` RO `.text`/`.rodata`) + higher-half physmap at `0xC000_0000`.
  - `x86_64`: 4-level `PML4` with `IA32_EFER.NXE` (`W^X` + `NX` on 4 KiB kernel pages) + 2 MiB higher-half physmap at `0xFFFF_8000_0000_0000`.

---

## 4. Canonical `delta-abi` & Cross-Edition Compatibility

`userland/delta-abi` mirrors `/Users/nataniel/project/hollow-star-os-deck/userland/delta-abi/src/lib.rs` verbatim for all user-visible syscall IDs (`0..=46` plus Mach-like `VmAllocate=50` and `VmProtect=51` with `vm_prot` W^X enforcement), error codes (`errno`), capability rights (`SEND`, `RECEIVE`, `MANAGE`), `128`-byte `IpcMessage`, service names (`svc.uart`, `svc.sd`/`svc.blk`, `svc.vfs`, `svc.fb`, `svc.audio`, `svc.kbd`, `svc.desktop`), and packet layouts (`DesktopPacket`, `VfsPacket`, `AudioPacket`, `FbPacket`, `KbdPacket`, `SysCaps`, `VfsPartitionStat`, `SdIoPacket`), as well as the OS X / Mach-inspired `/system/Library/Extensions/*.dkex/` driver bundle and `/system/lib/*.dylib` shared library hierarchy.

### Sync State & Layout Guard
- Synced with `hollow-star-os-deck` `f5efc10`. `hid.rs`, `power.rs` and `sd.rs` are verbatim copies; `gpu.rs` mirrors only the `svc.gpu` packets, not the VideoCore IV encoders.
- `layout.rs` checks the size and field offsets of every wire packet at compile time on each target. `i686` aligns `u64` to 4 bytes, so `SysCaps`, `AudioPacket` and `VfsPacket` use `repr(C, align(8))` to keep their AArch64 size.

### System Calls (Active from M4)

Programs use `INT 0x80`. A negative result is an error code.

| | Number and result | Arguments |
| :--- | :--- | :--- |
| `x86` | `eax` | `ebx`, `ecx`, `edx`, `edi` |
| `x86_64` | `rax` | `rdi`, `rsi`, `rdx`, `r10` |

- The kernel checks every address a program passes against that program's page tables.
- Calls for hardware no driver has been granted return `EPERM`.
- When a server exits, callers waiting for its answer get `EIO`. A service name is free again only after its owner exits.
- Standard-only additions to the ABI, with unchanged layouts: `SYSCALL_VECTOR`, `UART_READ_WAIT` (a read that waits for a key) and `UartMmioInfo.irq_num`.
- Sound, also Standard-only: `GetAudioMmioInfo` takes the number of a controller and returns `ControllerInfo`. `AUDIO_STEREO` is a flag of `MSG_AUDIO_PLAY_PCM_SHM`, whose `freq_hz` is the sample rate (0 means 48000). `svc.sounds` accepts `MSG_SOUND_PLAY` and `MSG_SOUND_SETTINGS`.
- `drv-audio` fills a ring of 32 KiB that the device plays forever, 64 ms ahead, with real-time priority and without interrupts.
- HD Audio codecs of Realtek get their speaker amplifier turned on through registers of the vendor (`start_amplifiers` in `hda.rs`). The System program shows the codec and the number of outputs.
- `AUDIO_QUEUE` is another flag of `MSG_AUDIO_PLAY_PCM_SHM`: the sound starts when the previous one of the same program ends. `apps/player` streams files with it.
- `userland/libvector` fills outlines with smooth edges, with whole numbers and without a heap, and draws `icons.txt` in any size and angle. Only `apps/tests` uses it so far.
- `drv-ps2` lets Synaptics touchpads report where fingers are, and `userland/libtouch` turns that into movements, clicks and steps of a wheel. Other touchpads work as mice. If the data makes no sense, the touchpad becomes a mouse again.
- `userland/libgl` draws 3D pictures with the functions of OpenGL ES 1.0 for whole numbers: light, textures, depth and smooth edges. The processor does the work. `apps/tests` and `userland/libvulkan` use it.
- `userland/libvulkan` (0.7.34, TBA-23) is a software subset of Vulkan 1.0 over `libgl`: instance, the processor as the only physical device (`PhysicalDeviceType::Cpu`), device, one queue, graphics pipelines with fixed steps instead of shaders (topology, back face culling, depth test, light, texture), push constants with the projection and model-view matrices, command buffers of up to 64 commands (render pass, bind, draw, draw indexed) and `Queue::submit` into a `Framebuffer`. No heap, no floating point. `apps/vk-cube` (`/system/apps/VkCube.hsapp`) turns a cube with it in a window (about 22 pictures per second in QEMU). A C interface (`vkCreateInstance`...) in `/system/lib/libvulkan.dylib` and hardware Vulkan for Intel HD through `svc.gpu` come later.
- `apps/tests` tests sound, graphics, load (CPUs, memory, disk), input and 3D. `TESTS=1 ./delta.sh usb` (or `run`) builds it and puts it on the desktop as `Tests.hsapp`; releases are built without it. Its sound page reads the state of the HD Audio codec through `MSG_AUDIO_CODEC`.
- Memory for sound controllers is not cached, because some of them do not ask the caches of the CPUs for new data.
- `drv-power` (`svc.power`) reads the battery with the ACPI code of the BIOS. `userland/libaml` runs that code without a heap and only reaches the embedded controller, the request ports of the BIOS and memory that does not belong to the system (`MapFirmware`). The driver ends if there is no battery. It sends changes to the desktop, which shows them beside the clock. `cargo run -p libaml --example aml` checks tables of other computers, and `--example battery` writes a table with a pretend battery for QEMU (`-acpitable`).
- Netbooks with Intel GMA 950 or 3150 have screens of sizes that their BIOS does not offer. `hal/board-pc/src/gma.rs` switches the panel to its own size before the kernel starts drivers. The boot menu entries for 800x600 and 1024x768 pass `screen=bios`, which prevents this.
- On the same netbooks, `drv-fb` writes new pictures to memory that is not shown, and the blitter of the graphics adapter copies them to the screen while the panel reads other rows (`drivers/drv-fb/src/gma.rs`, commands in `userland/libgma`). The driver tests the memory, a copy and the waiting first. If something fails, also later, the CPU draws as on all other computers. System → Diagnostics shows the result, and `blitter=off` in the boot menu prevents it. QEMU has no such adapter; host tests use a pretend one.
- The computer is switched off through ACPI (`hal/board-pc/src/acpi.rs`): the ports come from the FADT, the values from `_S5_` in the DSDT. If that fails, the screen tells that the computer can be switched off by hand.
- `userland/libmedia` reads MP4 files, decodes AAC-LC and makes small versions of JPEG covers, all with whole numbers and without a heap. `MEDIA=song.m4a cargo test -p libmedia -- --ignored` decodes a file on the host, so it can be compared with another decoder. Playlists are `/user/music/*.m3u`, one path in each line.
- A sound theme (`.stheme`, at most 8 MiB) is `HSTHEME1`, the number of sounds (`u32`), one entry of 24 bytes per sound (name in 16 bytes, start and length as `u32`), then the WAV files (16 bits). `libdelta_ui::sound::Sound` lists the names; a theme may leave sounds out. Themes are in `/system/sounds` and `/user/sounds`, and `sounds=` in the settings selects one.
- Sound files are never part of the repository or of releases. `./delta.sh run` copies private ones from `~/system-sounds` to the local disk image (`SOUNDS=<folder>` changes the folder).
- `drv-usb` gets its controllers from `GetUsbMmioInfo` (also `ControllerInfo`), looks for reports every 10 ms and sends them to `svc.kbd` (`MSG_KBD_USB_KEY`, `MSG_KBD_USB_POINTER`), which accepts them from one process only. An EHCI controller gives slower devices to the controllers beside it. Without them, it serves all ports itself, and the hubs behind it translate.

### Disks & Files (Active from M5)

`program -> svc.vfs (vfsd) -> svc.blk (drv-ata) -> disk`. Data travels in `Shm`, requests in `VfsPacket` and `SdIoPacket`.

- `vfsd` mounts each primary MBR partition it knows: `0x0B`/`0x0C` FAT32 as `/boot`, `0xDF` DeltaFS as `/system` or `/user` depending on its role, `0x83` ext2 as `/ext2`. Further ones become `/disk1`, `/disk2` and so on. `/dev` and `/proc` are virtual.
- USB disks belong to `drv-usb`, which answers the same requests as `svc.blk` on `svc.usb`. `vfsd` asks it for new and missing disks at most every 500 ms, when a program needs a file, and mounts their partitions as `/usb1` and so on. The driver never waits for the file server. `MSG_VFS_EJECT` (Standard only) lets go of a disk until it is plugged in again.
- Both servers register their names before they look at the disks, so early requests wait instead of failing.
- DeltaFS writes new data to free blocks first and then changes all metadata through its journal, so a power failure leaves either the old or the new file.
- `tools/deltafs` opens DeltaFS disks on macOS and Linux with the code of `vfs-core`. It is a normal program: macOS reaches it with its own NFS client through a socket only its user can open, Linux through FUSE. Changed files stay in memory until they are closed, because DeltaFS replaces whole files.
- The kernel gives `drv-ata` the controllers' I/O ports or registers (`GetSdMmioInfo`), DMA memory (`AllocDmaPage`) and interrupts. PCI interrupts of devices without a driver are turned off.
- Standard-only additions to the ABI, with unchanged layouts: `MSG_SD_FLUSH`, the disk number in `SdIoPacket.status` of requests, `SdMmioInfo.kind`, `WAIT_NO_HANG`, and a timeout in milliseconds as third argument of `PortRecv`.

### Screen, Input & Desktop (Active from M6)

`program -> svc.desktop -> svc.fb (drv-fb) -> screen`, and `drv-ps2 (svc.kbd) -> svc.desktop -> program`. Programs draw into shared memory and tell the desktop which part has changed.

- The boot loader sets the screen mode. Without one, the kernel uses QEMU's Bochs display at 1024x600. The kernel maps the pixels write-combining, and only `drv-fb` can reach them.
- A service can be private: `Terminal` offers its own `svc.uart`, which only the shell it has started finds instead of the serial port.
- A boot module becomes a RAM disk, which `drv-ata` serves as the first disk. The USB stick uses it for `/system` and `/user`.
- Start from the network: `./delta.sh netboot` (on Linux, which has `grub-mkimage`) makes `target/netboot`, and `sudo tools/netboot.py target/netboot` offers it. The script answers only computers that start from the network (proxyDHCP), so the router still gives the addresses. Their BIOS or UEFI loads GRUB from it with TFTP, and GRUB loads the same menu, kernel and RAM disk as from the USB stick. The address of the server is built into the GRUB images.
- Standard-only additions to the ABI, with unchanged layouts: `ScreenInfo` (answer of `GetFbMmioInfo`), `DISK_RAM`, `SERVICE_FOR_CHILDREN`, `DESKTOP_POLL_WAIT`, `DESKTOP_POLL_HOVER`, `DESKTOP_BACKGROUND`, the `LAUNCH_*` values (with `LAUNCH_COPY`), `MSG_VFS_RENAME`, `MSG_VFS_CREATE` + `MSG_VFS_WRITE_AT`, `MSG_DESKTOP_DRAG`, `MSG_DESKTOP_START_STEP` (`init` tells the desktop how far the start is), `KeyCode::Drop`, `KeyCode::Function` (F3–F12, `ch` = number) and `KeyCode::Volume` (`VOLUME_MUTE/DOWN/UP`; the desktop saves `vol=` in 10% steps, tells `svc.audio` and `svc.sounds`, and keeps the volume before mute) since 0.7.52, `svc.clock`, and `WAIT_NO_HANG` for programs started by others.

### USB Stick

The image has GRUB for BIOS before its only partition (FAT32) and for UEFI in `EFI/BOOT`. GRUB picks the kernel that fits the CPU.

### Installing on a Disk (TBA-1.5)
- The live disk (USB stick, `./delta.sh iso`, netboot) carries `Install.hsapp` on the desktop and, in `/system/install`, GRUB (`boot.img`, `core.img`, `BOOT*.EFI`), `grub.cfg` and the kernel of its architecture.
- `apps/install` writes to fixed disks of `svc.blk` itself (not the RAM disk). `vfs_core::install` places the system in the largest free space, in place of an earlier Hollow Star OS (`Choice::Reinstall`: its DeltaFS partitions and the FAT32 `/boot` right before them, plus the free space next to them; other systems stay) or on the whole disk (MBR): 1 MiB for GRUB's `core.img`, FAT32 `/boot` 64 MiB, DeltaFS `/system` 64 MiB, DeltaFS `/user` with all the rest (up to the MBR limit of 2 TiB). The disk signature and the partitions of other systems stay; the table is written last.
- `install::Files` writes to the new partitions by their place, never to a FAT32 partition of another system. `install::describe` adds `installed` (GRUB loads no live disk), `arch.cfg` (the kernel that fits the copied programs), `other.cfg` (chainloader entries) and `old-mbr.bin`.
- Then `/system` and `/user` of the live system are copied, without the installer.

### 32-bit `x86` Syscall Note
- All user-visible IPC packet structs use fixed-width `u64`/`u32`/`u16`/`u8`/`i32` fields with identical byte offsets on 32-bit `i686`, 64-bit `x86_64`, and 64-bit `aarch64`.
- On 32-bit `x86`, 64-bit `shm_id` values are constrained to `1..=u32::MAX` (or paired in `(lo, hi)` registers) so Ring-3 native binaries and `compat-arm64` processes share `Shm` buffers seamlessly across both 32-bit and 64-bit kernels.

---

### Icons, Files & Trash

- `apps/files` draws the picture behind all windows, including the wallpaper, so a slow disk never stops the pointer. The desktop restarts it if it ends. The same program shows folders in windows.
- Settings are `key=value` lines in `/user/config/os.cfg`. After `MSG_DESKTOP_REFRESH_CFG` the desktop sends `KeyCode::Settings` to all programs, which then change their language at once. Without `setup_done=1` only `apps/setup` can be used.
- Pages of Settings and Help are text files. Programs add their own as `/user/config/pages/<program>.settings` or `.help` (`libdelta_ui::pages::add`); those of the system are in `/system/pages`. The format is described in `libdelta-ui/src/pages.rs`. A page with a known name adds its entries to that page. Since 0.7.53 (wishlist 6) a page of Settings that is taller than the window scrolls: wheel, Page Up/Down, the bar of `libdelta_ui::scroll` on the right, and Up/Down keep the active row visible; rows outside the page area are clipped and take no clicks. Since 0.7.56 the list of pages (`libdelta_ui::sidebar::Sidebar`, used by Settings and Help) scrolls too: `scrolled`, `view()` for a `ScrollBar`, `scroll()` for the wheel (Help) and `follow()` after the keys keep the selected page visible; before, a list taller than the window (Help with its Terminal page) could not be seen or clicked below the window.
- Diagnostic info in System comes from the kernel (`GetHardwareText`, format in `kernel/src/hardware.rs`), the sound driver, and the USB driver (`svc.usb`, with `MSG_KBD_DIAG` of Deck).
- Menus in the top bar: a program sends them with `MSG_DESKTOP_SET_MENU` of Deck (`Window::set_menus`), and gets the key of the chosen entry. The desktop adds Window and Help.
- Resizing: the desktop sends `KeyCode::Resize` to programs that connected with `DESKTOP_RESIZABLE`. The program connects again with a picture of the new size, and the desktop shows the old one until the new one is presented. The program may choose a larger picture than asked, which is how `Window::growable` keeps its smallest size.
- Dock: it hides while a visible window has the place of `full_room`, and the lowest line of the screen calls it back. Icons between the prepared sizes are made smaller from the largest one.
- Pointer: programs say with `DESKTOP_POLL_TEXT` and `DESKTOP_POLL_HAND` what is under the pointer (`Window::event_over`). Movements alone do not draw their window again.
- The active window is the one used last, which is not always the top one: windows with `DESKTOP_ON_TOP` stay above the others. Programs with a `DESKTOP_BORDERLESS` window let the user move it with `MSG_DESKTOP_MOVE`.
- The clipboard uses the messages of Deck and holds up to 16 KiB of text. A copied file is its path.
- Messages, questions before deleting, and information about files are small windows of the file program (`apps/files/src/dialog.rs`). The desktop uses them to warn once of an almost empty battery and, since 0.7.54, of memory below 5% or 32 MiB (`warn_of_memory`, checked with `sys_caps` every `CLEANUP_MS`). Any program opens them with `MSG_DESKTOP_LAUNCH` (`client::show_error`, `client::show_message`, `LAUNCH_INFO`). The desktop uses them when a program crashes or the battery is almost empty.
- Files on the desktop are in `/user/desktop`. The Trash is `/user/trash`; moving a file there only changes its directory entry (`MSG_VFS_RENAME`, DeltaFS only).
- The desktop hands a path to the programs it starts in the reply to `MSG_DESKTOP_CONNECT`.
- A program that lets the user drag a file hands its path to the desktop (`MSG_DESKTOP_DRAG`). The window where it is dropped gets the path. Files moves it, or copies it from another partition; Notes opens it; Terminal types its path.
- `apps/paint` opens and saves PNG files (`libmedia::png`). It keeps the last eight versions of a picture. A shape covers each point once, however often the pointer goes over it, so that its edges stay smooth. Changes are saved at the end, and opened files stay as they were unless the user saves them.
- The wallpaper can move (`libdelta_ui::wallpaper::Movement`): up to 16 small areas change every 80 ms, never below the dock, because its blurred background would have to be made again. The desktop answers `DESKTOP_HIDDEN` if a window covers an area. If it covers all of them, they move once a second.
- Icons are vector shapes in `libdelta-ui/src/icons.txt`. The build script draws them in every size that is needed, with smooth edges.

## 5. Desktop UI Design System (`userland/libdelta-ui`)

- **Palette:** Lightened deep-slate base (`BG #131926`, `PANEL #1B2336`, `PANEL_ALT #222C42`, `BORDER #384766`) accented with **Golden Yellow (`#F4B41A`)** and **Warm Amber (`#FFD166`)** (with `#5CE1E6` reserved strictly for secondary metadata/paths).
- **Logo vs Container Geometry:** The 5-pointed Hollow Star emblem (`draw_arc_star`) uses smooth concave Bezier arcs meeting at sharp outer points, while desktop windows, dock pills, and cards use subtle convex rounding (`6–8px`) or crisp `90°` sharp corners without inward corner bites.
- **Window Title Bars:** light grey gradient, square corners and a pink close button, like KolibriOS, with the system's smooth font.
- **Blur & Easing Animations:** Pure-integer 2-pass separable box blur (`box_blur_region` / `blur_tinted_panel`) and fixed-point `Q16.16` curves (`ease_out_cubic`, `ease_in_out_quad`) deliver frosted glass panels and smooth transitions at low CPU overhead on netbooks.
- **Dual-Input Shell Contract (`bug-no1` alignment):** one shell runs on the serial port, and each Terminal window runs another one with keyboard input from `svc.desktop`.

---

## 6. ARM64 `.hsapp` Translation Architecture (`compat-arm64/`)

1. **Bundle Layout (`<AppName>.hsapp/`):** `exec` is an `ELF` program, native (`EM_386` / `EM_X86_64`) or `EM_AARCH64` from `hollow-star-os-deck`.
2. **Start:** `SpawnElf` gives the kernel the program. A native one is loaded as usual. For `EM_AARCH64` (`0xB7`) the kernel loads `arm64-runner` (embedded like the drivers) and maps the guest program read-only at `ARM64_PROGRAM` (`0x7000_0000`): its length in the first page, its bytes from the next page.
3. **Runner (`compat-arm64/runner`, Ring 3):** copies the `PT_LOAD` parts into pages from `VmAllocate`, allocates a 256 KiB stack and runs `cpu::Cpu` from the entry point. Guest addresses inside the program are moved to those pages; all other addresses (stack, `Shm`, `VmAllocate`) are the same in guest and runner, so shared memory needs no copying.
4. **Syscall Bridge (`bridge.rs`):** `svc #0` stops the interpreter with `x8` = `SyscallId` and `x0..x3` as arguments. Pointers are checked against guest memory and translated, the native call runs through `INT 0x80`, and the result goes to `x0` sign-extended to 64 bits. Values the kernel writes as `usize` (`ShmCreate`, `ShmMap`) are widened for 32-bit `x86`. `IpcMessage`, `DesktopPacket` and `SysCaps` have the same layout in both editions, so messages pass unchanged.
5. **Tests:** `compat-arm64/tests/native.rs` compares the interpreter with the processor of an ARM64 Mac, `tests/hello.rs` runs Deck `hello` on a pretend kernel, and the smoke test runs the program from `tools/arm64_test.py`.

## Process list and ending programs (0.7.11)
- `ProcessList = 98` fills `ProcessInfo` records (pid, parent, timer ticks used, name, whether it is part of the system). Standard edition only.
- `ProcessKill = 99` marks the threads of a program as ended. A thread ends at its next system call, and blocking calls (`IpcReceive`, `IpcCall`, `Wait`) return `EINTR` so it gets there. The exit code is `KILLED_EXIT_CODE` (137); calls the program had not answered are dropped, so no caller waits forever.
- Programs started by the kernel and children of `init` are part of the system and cannot be ended (`EPERM`).
- Start → Utilities holds `Disks` (`apps/utilities/disks`) and `Tasks` (`apps/utilities/tasks`).

## TrueType fonts (0.7.12)
- `libdelta-ui::ttf` reads `.ttf` files without memory allocation: `cmap` formats 4 and 12, simple and composite `glyf` outlines, `hmtx` advances. No hinting or kerning.
- `Rasterizer` turns outlines into exact anti-aliased coverage (signed area summed along rows), with curves split by how much they bend and a sub-pixel start, so text is smooth and not pixelated. Characters up to 160 pixels.
- `Canvas::ttf_text` and `Canvas::ttf_width` draw and measure text. The built-in fonts stay pre-drawn by `build.rs`.
- `Fonts` (Start → Utilities, `LAUNCH_FONT = 11`) lists `.ttf` files in `/system/Fonts` and `/user/Fonts`, and Files opens `.ttf` files with it. The system ships no TrueType font of its own yet.

## Automatic tests on a USB stick (0.7.13)
- A stick made with `TESTS=1 ./delta.sh usb` has `/hollow-star/tests`, so the boot menu shows "Automatic tests (results are saved on this stick)". It passes `autotest` to the kernel.
- The kernel puts the boot options in the first line of its hardware text (`boot autotest`), written before the desktop starts. The desktop then skips the first-start wizard and starts `/user/desktop/Tests.hsapp` instead.
- `apps/tests/src/auto.rs` checks the computer, the programs, memory (8 MiB written and compared), the processor, the clock against the timer, the disks and `/user`, graphics speed, sound (codec, one second of 440 Hz) and writing to the stick, with nobody at the computer.
- The results go to `hollow-tests/<date>_<time>/` on the first writable stick (or `/user` without one): `report.txt`, `kernel.txt` (the last 16 KiB the kernel printed, `KernelLog = 100`) and `messages.txt` (the last 48 KiB of drivers and programs, kept by `drv-serial`, `MSG_UART_LOG = 4`). Netbooks without a serial port need these.

## Updates from a USB stick (0.7.14)
- `./delta.sh usb` puts `version` and `sums` (SHA-256 of both kernels and `grub.cfg`) next to the kernels in `/hollow-star/` of the stick.
- The kernel holds the drivers and programs, so an update of an installed system replaces `/boot/hollow-star/kernel-<arch>.elf` and `grub.cfg`. `Update` (Start → Utilities) checks every digest (`vfs_core::sha256`), writes the new kernel as `kernel-<arch>.new.elf`, reads it back, keeps the old one as `kernel-<arch>.old.elf` and only then renames. Any failure before the last rename leaves the old system as it was.
- The boot menu shows "Previous version of Hollow Star OS" while `kernel-<arch>.old.elf` exists. `/user` and `/system` stay untouched.
- Updates over the network will use the same checks once there is a network driver (TBA).

## Wired network (0.7.15)
- `hal/board-pc/src/pci.rs` finds Intel PRO/1000 (`8086:10xx`, `15xx`), Realtek RTL8139 (`10ec:8139`, ports) and RTL8101E/8168 (`10ec:8136/8168/8169`). The kernel starts `drv-net` with them, which reaches its card with the same call as USB controllers (`NET_E1000 = 8`, `NET_RTL8139 = 9`, `NET_RTL8169 = 10`) and may allocate DMA pages.
- `drv-net` polls the card (no interrupts): every 1 ms while something happens, else every 20 ms.

## TCP/IP stack and sockets (0.7.44)
- The stack is the library `userland/netstack` (no heap, no threads, host tests with two stacks on a pretend cable that loses frames). `drv-net` keeps one `Stack` (about 1.2 MiB, a `static`), feeds it frames and the time, and sends what it gives back. Nothing runs in the kernel.
- `netstack`: ARP (16 neighbours, 4 packets wait for an answer), IPv4 (no fragments, loopback `127.0.0.0/8` and our own address inside the stack), ICMP echo (answers, and ping sockets whose local port is the echo identifier), UDP (checksums), DHCP client (discover/offer/request/ack, renews at half the lease), TCP (RFC 793 states, MSS option, retransmission with doubling timeout up to 16 s and 8 tries, go-back-N, three duplicate ACKs, the peer's window with a one-byte probe, FIN/RST, `TIME_WAIT` 2 s, listen queues up to 8). 32 sockets, 16 KiB to receive and 16 KiB to send each. No window scaling, SACK or congestion control yet.
- `svc.net` messages (Standard-only, `delta-abi`): `MSG_NET_SOCKET..MSG_NET_SHARE = 0x5A2..0x5AD` with `NetRequest`/`NetReply` (96 bytes each). Data up to 64 bytes travels in the message, more in shared memory the caller allows for the server (64 KiB per request). Requests that cannot finish (accept, recv, connect, send without room, poll) wait in the server (32 places) until ready or `timeout_ms`; `NET_NONBLOCK` answers `EAGAIN`/`EINPROGRESS` at once. A socket belongs to the programs that opened it and their children after `fork` (`MSG_NET_SHARE` counts the extra closes); every 2 s the server closes sockets of programs that ended.
- `libdelta::net`: `Socket` (tcp/udp/icmp, closes on drop), `resolve` (numbers, `localhost`, DNS over UDP to the server from DHCP; messages in `delta_abi::dns`), `ping`, `http_get`, `download`, `poll`, and raw calls for the C library. `MSG_NET_FETCH` is gone: `svc.net` answers `ENOSYS`, and `Update` downloads with `net::download`.
- C programs (0.7.45): `userland/libdelta-posix/src/socket.rs` gives BSD sockets over `libdelta::net`. A socket is a descriptor (`Fd::Socket`, `s<id>[n]` in `DELTA_FDS`); `fork`, `exec` and `posix_spawn` send `MSG_NET_SHARE`/`MSG_NET_CLOSE` like pipes. `poll` and `select` (now in Rust, not `unix.c`) wait in `svc.net` for up to 8 sockets at a time; with more, or with other descriptors (always ready), they only look. Since 0.7.49 the terminal is asked too: `terminal::input_ready` sends `MSG_UART_READ` without `UART_READ_WAIT` and keeps the bytes (or the end of input, or Ctrl+C) for the next `read`; with only the terminal and no time limit they wait in a normal read. `fcntl(F_SETFL, O_NONBLOCK)` on the terminal makes `read` answer `EAGAIN`. Output to the terminal is collected up to a line; `fflush`, `poll`, `select` and `read` show it first (readline draws typed keys without a newline and waits in `select`, so Bash and ash showed nothing until Enter — bug 7). `getaddrinfo` and `gethostbyname` use `net::resolve`. `libdelta::fork` forgets the cached port of `svc.net` in the copy, because port handles belong to a process. `apps/net-test` (C) checks TCP between two processes on `127.0.0.1`, UDP, `select`, a refused connection and ping in the smoke test.
- The text shell has `net`, `host`, `ping` and `wget`. The smoke test pings QEMU's gateway `10.0.2.2` and downloads a file from a web server that `delta.sh` starts on the host (seen as `10.0.2.2:<port>`).
- `Update` uses it when no stick has a system: it downloads `version`, `sums`, `grub.cfg` and the kernel from the folder in `/user/config/update-url` (or `/boot/hollow-star/update-url`) to `/user/update`, then installs as from a stick.

## Copying large files (0.7.19)
- `Files` no longer copies inside its own window. `copy::start` writes the job (target folder, then one path per line) to `/user/.copy-<ms>` and asks the desktop for `LAUNCH_COPY`, which starts another `Files` with a small "Copying" window: file name, bar, amount, files, speed, time left and Cancel (`Esc`). Moving on the same partition stays a rename.
- Files up to 1 MiB are read and written whole. Larger ones are created at their full size (`MSG_VFS_CREATE`, `FileSystem::create`) and filled in 1 MiB parts (`MSG_VFS_WRITE_AT`, `FileSystem::write_at`, offsets a multiple of 64 KiB), so the 8 MiB limit of `fs::read` no longer applies. A cancelled or failed file is removed.
- DeltaFS: a new directory part holds twice the parts before it (six parts: 7776 names instead of 1024), and new file systems get one inode per 16 KiB up to 262144 (was 32768). Older volumes keep their inode count until they are formatted again.
- AHCI (0.7.18): a SATA disk that the BIOS left with BSY or DRQ set gets a COMRESET, then CLO, and one more IDENTIFY after a reset (eM250, ICH7-M).

## Performance page of Tasks (0.7.20)
- `apps/utilities/tasks` has two pages, Processes and Performance (`Left`/`Right` or the tabs). Performance shows the last 60 seconds of the processors (all process ticks), memory (`SysCaps`) and GPU, which here is the share of the programs that draw the screen (`display driver`, `desktop`), because no graphics chip draws by itself yet.
- "Detach graph" (`Enter`) starts another Tasks through `MSG_DESKTOP_LAUNCH` with the text `Tasks:graph:cpu` (`memory`, `gpu`): the desktop now splits `Name:argument` for programs started without a `LAUNCH_*` kind. That Tasks opens one small window above the others with its own graph.
- `init` has pid 1 (0.7.21): the kernel keeps that number for it (`proc::spawn_init`) and still starts it last, after the drivers and the desktop, which get pids from 2 on.
- Moving wallpapers (0.7.22): `Files` measures how long one step of the dots takes (drawing and showing) and waits at least five times as long before the next, from 80 ms up to 400 ms, so on slow netbooks the animation takes at most about a fifth of the time and windows stay smooth.
- Desktop icons (0.7.23): Computer, Trash and disks can be dragged on the desktop like files. `Files` moves them itself (they are no files) and keeps their places in `/user/config/desktop-icons` under names with a `/` (`/computer`, `/trash`, `/disk/<name>`), which no file name has; free placement or the grid, and Arrange puts them back.
- Pointer motion (0.7.24): Settings → Mouse has speed (25–300 %) and acceleration for mice and touchpads apart (`mouse_speed`, `mouse_accel`, `pad_speed`, `pad_accel`). `svc.kbd` marks touchpad movement with `POINTER_FLAG_TOUCHPAD = 1 << 3` (Standard only) and the desktop scales each movement with `libdelta_ui::motion::Motion`, keeping parts of a pixel. Touchpads already speed up in `libtouch`, so their extra acceleration is off by default.
- Glass panels (0.7.25): `Canvas::glass` draws nothing when the changed area lies beside the panel. `Rect::intersect` then has no width but keeps its rows, and the desktop crashed (index past the picture) when the Start menu was open while other parts of the screen changed, for example with moving wallpapers.
- Formatting (0.7.26): Disks → Format... erases a partition with FAT32 or DeltaFS (`MSG_VFS_FORMAT = 0x384`, Standard only; `vfsd` runs `Vfs::format`). `/system`, `/user` and `/boot` are refused; the MBR type byte is updated; on GPT disks only the whole disk can be formatted. New DeltaFS partitions get `ROLE_DATA = 3`, so they never take the names `system` or `user`. ext2 is read-only, so it is not offered.
- Programs in C (0.7.27, TBA-7 stage 1): `userland/libdelta-posix` is a small C library. Its Rust part defines `delta_main` (calls the C `main`), the file descriptors (0 keyboard, 1–2 terminal with line buffering, others whole files written on close), `malloc` (free list over `vm_allocate`), `exit` and `errno`; `src/c` holds strings, numbers, `qsort` and `printf`/`FILE`. `build_support::compile_c` builds C with clang (`-ffreestanding -nostdlibinc -fPIE -mgeneral-regs-only`, so no floating point, as in Rust programs) and links the objects in; `DELTA_CC` names another compiler. `apps/hello-c` is `/system/apps/HelloC.hsapp` and runs in the smoke test on both architectures. No `fork`, pipes, arguments or signals yet.
- POSIX layer (0.7.28, TBA-7 stage 2): `SyscallId::SpawnElfWith = 7` (Standard only) takes a `SpawnRequest`; the kernel maps a read-only page at `START_INFO = 0x7FFF_F000` in every program (`ARGS`, length, arguments, zero, variables, zero). `userland/pipes` (`svc.pipe`, `MSG_PIPE_CREATE..SHARE = 0x7A0..0x7A4`) keeps 32 pipes of 4 KiB and answers readers of empty and writers of full pipes later. `libdelta-posix` passes descriptors to new programs in `DELTA_FDS` (`0=t;1=p3w;5=o577:/user/x;`) and the folder in `PWD`; it has `posix_spawn`, `waitpid`, `pipe2`, `dup2`, `FD_CLOEXEC`, `chdir`, `stat`, `opendir`, time, signals within one program and `termios` settings. The shell passes words after `run <program>` as arguments. `apps/posix-test` checks it all in the smoke test.
- Packages (0.7.29, TBA-18 stage 2): `fs/src/package.rs` reads `.hspkg` files (`HSPKG\0\x01\0`, a `u32` manifest length, `key=value` lines with `file=<size> <sha256> <path>`, then the files) and checks the name, processor, places and every digest before anything is written. Files may only go below `/user/apps/`, `/user/sounds/` and `/user/Fonts/`. `apps/utilities/packages` installs a package that Files opens with `LAUNCH_PACKAGE = 13` (Standard only), keeps its manifest in `/user/packages/<name>.list` and removes exactly those files. `tools/hspkg.py` (`./delta.sh pack`) makes packages. `posix_spawnp` also looks in `/user/apps`.
- Guides (0.7.30, TBA-14): `docs/guides/` explains programs, C ports and drivers, each with a part for people and a checklist for AI agents. `apps/disk-apps.txt` lists the programs that `delta.sh` builds and puts on every disk (`<package> <path>`); `tools/new-app.sh` copies `apps/hello-window` or `apps/hello-c` and adds a line there; `tools/agent-check.sh` checks formatting, `// SAFETY:` comments, the version, forbidden files and runs the host tests.
- fork and exec (0.7.31, Standard only): `SyscallId::Fork = 8` is caught by the architecture code before `dispatch`, because it needs the trap frame: `Space::copy_private` copies every private page of the user half (shared memory, device registers and the screen stay with the caller), and the new thread starts in `resume_user` with a copy of the frame and `0` as the result. `SyscallId::Exec = 9` takes a `SpawnRequest`, builds the new space, ends the caller's ports, services and shared memory, switches the thread to the new space (`sched::switch_space`), frees the old one and enters the program, keeping the process id and the children. `libdelta-posix` has `fork`, `vfork` (= `fork`), `execve` and the `exec*` family; pipe ends are shared with the copy, given to the new program and let go of on exit.
- C toolchain (0.7.32): `userland/libc-delta` builds `libdelta-posix` (with `libdelta` and `core`) as a static library; `tools/delta-sysroot.sh <arch>` adds the C part into `target/delta-sysroot/<arch>/lib/libc.a`, with empty `libm.a` and friends, the headers and `user.ld`. `tools/delta-cc` is a `cc` for Makefiles: it compiles with the system's flags and links statically with `rust-lld`. `ports/cc-hello` is built with it and runs in the smoke test (`CcHello.hsapp`).
- BusyBox (0.7.38, TBA-7 stage 3): `ports/busybox/build.sh <arch> [--pack]` downloads BusyBox 1.37.0 (checked by SHA-256) into `target/ports/`, configures it from `applets.txt` (`ash` with standalone applets, coreutils, `grep`, `sed`, `find` and others; no floating point) and builds a static `busybox` with `tools/delta-cc`; `--pack` makes `target/ports/BusyBox-<arch>.hspkg` that installs `/user/apps/busybox`. For it `libdelta-posix` gained many headers, `setjmp`/`longjmp`, `getopt_long`, `fnmatch`, `glob`, its own `regex` (basic and extended, backtracking), `atexit`, `mkstemp`, `getline`, and a writable copy of the arguments. `delta-cc` links partially with `-r`.
- CD and DVD drives (0.7.47): `drv-ata/src/cd.rs` reads discs through SCSI commands in ATAPI packets (READ CAPACITY, READ(10), REQUEST SENSE after each error, which also clears "unit attention" after a disc change). AHCI finds drives by the signature `0xEB140101` and sends READ by DMA and other commands by PIO (as Linux; QEMU never finishes failed DMA packets and reports their errors only in the status, so an error there counts after 100 ms). IDE finds drives by `0x14/0xEB` after a rejected IDENTIFY and moves data by PIO. A drive is a disk of 512-byte sectors that can only be read; `MSG_SD_INFO` refreshes its size (`0` without a disc) and answers `SD_INFO_DISC = 1` in `count` (Standard only); the installer and Disks skip such drives. `vfs-core/src/iso9660.rs` reads ISO 9660 with Joliet names first (macOS discs have Rock Ridge without names), then Rock Ridge `NM`, then short names in lower case; a disc is mounted whole as `/cd` and its boot partitions are ignored (`Disk::is_disc`); other disks are read as a disc image only when none of their partitions mounts (0.7.48: the L540's hard disk still had the descriptors of an old ISO under its partitions). `vfsd` asks the drives every 2 s (on requests) and mounts or forgets `/cd` (`Vfs::change_disc`). The smoke test puts a disc made by `fs/examples/mkiso.rs` into the drive of both controllers. Missing: audio CDs, eject from the system, UDF (most DVD videos), files of more than one extent.
- RAM above 4 GiB (0.7.46): on `x86_64` the frame bitmap covers 64 GiB, and `mmu::init` widens the physmap (2 MiB pages, one page directory per GiB) to the end of RAM, so `mem::direct_map_bytes()` replaced the fixed 4 GiB. DMA pages (`allocate_dma`) still come from below 4 GiB for 32-bit devices. At boot `pmm::check_highest` writes and reads the highest free page (`[mmu] Highest free memory at ... works`). A ThinkPad L540 with 16 GiB showed only 3490 MiB before.
- CD with a BIOS (0.7.43): `init` waited forever for memory to come back after its boot checks; started from a CD with a BIOS, another program keeps 96 KiB meanwhile. It now waits at most 3 s and reports the difference instead of stopping the boot; the smoke test still requires the `cleanup OK` line. The ISO was checked in QEMU with SeaBIOS and OVMF.
- Signals and job control (0.7.42, TBA-7 stage 3): Standard-only system calls `SignalSetup=103` (handler code, caught, ignored and `SA_RESTART` masks), `SignalSend=104` (pid, or `-group`; to the caller, its descendants and ancestors, never to parts of the system), `SignalReturn=105`, `SetProcessGroup=106`, `GetProcessGroup=107`, `SignalMask=108`, `SignalWait=109` (`sigsuspend`). `sched/signal.rs` keeps pending, blocked, caught and ignored signals per thread as atomics (inherited by `fork`; `exec` forgets handlers; a new program keeps the blocked and ignored ones). `signal.rs` decides: before the kernel returns to Ring 3 (`arch/*/idt.rs` after every system call and interrupt from a program) it ends the process (`exit code SIGNALED | n`), stops it until `SIGCONT` (the parent gets `SIGCHLD` and `WaitPid` with `WAIT_UNTRACED` reports `STOPPED | n` once), ignores the signal, or lets `arch/*/signal.rs` save the registers in a `signal::Frame` on the program's stack (below the red zone on `x86_64`) and start the handler code with the signal blocked; `SignalReturn` restores them, keeping the kernel's segments and privileged flags and checking addresses. Waiting system calls (IPC, `WaitPid`) end with `EINTR` for a signal unless it has `SA_RESTART`; stop signals stop them in place; an interrupted IPC call is abandoned, so a late answer goes nowhere. `WaitPid` with pid 0 waits for any child. Processes have a process group (inherited). The Terminal puts its shell into a new group, sends Ctrl+C/Z/\\ as `SIGINT`/`SIGTSTP`/`SIGQUIT` to the foreground group (`tcsetpgrp`), or to the programs of a shell that sets none (`star>`), and `SIGWINCH` on resize. `libdelta-posix/src/signal.rs` keeps the handlers and has the entry code in assembly for both architectures. Bash is built with job control (`jobs`, `fg`, `bg`, `kill %1`, `&`); `bash.bashrc` runs BusyBox applets from `command_not_found_handle`, so `jobs` shows the typed command. `apps/posix-test` checks blocking, groups, stop and continue, `SIGTERM` to a group, `SIGCHLD` and a handler in another process in the smoke test.
- `SIGALRM` (0.7.50, wishlist 2): `SyscallId::SignalAlarm = 110` (Standard only; first ms, interval ms, `arg2 = 1` only asks; returns the ms left) keeps one timer per thread in `sched::SIGNAL_TIMERS`, which `ring_alarms` checks on every timer tick (10 ms steps) and which a new thread in the slot clears; `exec` keeps it, `fork` does not. `libdelta-posix` has `alarm`, `ualarm`, `setitimer`/`getitimer` (`ITIMER_REAL` only). Waits with a time limit (`PortRecv` with a timeout, so `libdelta::sleep_or_signal`, `sleep`, `usleep`, `nanosleep`) end with `EINTR` for every caught signal, also with `SA_RESTART` (`signal::interrupted_timed`), as POSIX wants; `libdelta::sleep` goes on sleeping and makes its own port after `fork`. `poll` and `select` return `EINTR` once a handler has run (`signal::handled`). `PortReply` answers `EPIPE` when the caller let go of the call (a signal), and the Terminal then keeps the keys for the next reader; a reader of keys also gets what a reader of lines left in the line being edited. `MSG_UART_MODE = 7` (Standard only) tells the Terminal the new `termios` flags at every `tcsetattr`: BusyBox ash turns `ISIG` off while it edits a line and on before it runs a command, and Ctrl+C used to arrive as a byte. `apps/posix-test` checks `alarm`, `setitimer`, `sleep` and `nanosleep` ended by `SIGALRM`, and `SIGALRM` ending a program. Since 0.7.51 the end-of-file mark of a `FILE` stays until `clearerr`, `fseek` or `ungetc` (C11), so one Ctrl+D ends `od` and other programs that read with `fread`.
- USB sticks (0.7.57): the FAT32 partition of `mkdisk --usb` grows with its files (at least 64 MiB); `MUSIC=<folder> ./delta.sh usb` copies the `.m4a` and `.wav` files of a folder (with subfolders) into `music/` on the stick, which the Player reads as `/usbN/music`.
- Bash is the only shell of the Terminal (0.7.55, wishlist 4 and 33): `./delta.sh` puts `SYSTEM_PORTS` (Bash, BusyBox) on every disk it makes, in `/system/bin` with `/system/etc/bash.bashrc` (`SYS_BASHRC`; `PATH=/system/bin:/user/bin`), and builds them again when their recipe or the C library changed (`port_files`). The Terminal starts `/system/bin/bash` (no embedded shell, no `shell=` setting, no Terminal page in Settings) and shows an error if it is missing; a program opened from Files runs as `bash -c '"$0"; exec /system/bin/bash' <path>`. `star>` (`userland/shell`, inside the kernel image) is only the serial console of `init`, for emergencies and the smoke test, which also runs `/system/bin/bash --version`. Packages may install programs for the command line into `/system/bin/` and their settings into `/system/etc/` (`vfs_core::package::PLACES`, `tools/hspkg.py`).
- Shell of the Terminal (0.7.41, TBA-7 stage 3, replaced in 0.7.55): Settings → Terminal → Shell (`shell=` in the settings) picks Hollow Star (`star>`, built in), Bash or BusyBox ash when installed; the Terminal starts it from disk with `HOME`, `PATH`, `TERM=hollow` and a `TERMCAP` for what `apps/terminal/src/screen.rs` draws (cursor movement, erase to line or screen end), and falls back to `star>`. `apps/terminal/src/input.rs` is the line discipline: readers ask with `MSG_UART_READ` flags (`UART_READ_LINE`, `ECHO`, `KEYS`, `NO_SIGNALS`) and get edited lines (Backspace, Ctrl+U, Ctrl+W, Ctrl+D) or raw bytes, with VT100 sequences for arrows, Home, End, Delete and Page keys (new `KeyCode`s 69–74 from `drv-ps2`); answers carry `UART_ANSWER_EDITED`, `END` or `INTERRUPTED` (Ctrl+C). `MSG_UART_SIZE` gives columns and rows, `MSG_UART_FOREGROUND` keeps the foreground process group. `libdelta-posix/src/terminal.rs` maps `termios` onto these flags (`read`, `TIOCGWINSZ`, `tcgetpgrp`); the serial port, which does not edit, still works character by character. Bash is now built with readline and history, and `ports/bash/bash.bashrc` sets `PATH` and turns every BusyBox applet (`busybox.applets`) into a function. Ports list their files in `install.txt`, which `PORTS=` and `--pack` use.
- Bash (0.7.39, TBA-7 stage 3): `ports/bash/build.sh <arch> [--pack]` downloads GNU Bash 5.2.37 (checked by SHA-256), applies `ports/bash/delta.patch` (no floating point in `printf`; two fixes for builds without job control and multibyte input), runs `configure --host=<arch>-pc-elf` with `tools/delta-cc` and answers for the checks that cannot run, and builds a static `bash` for `/user/apps/bash` (`Bash-<arch>.hspkg` with `--pack`). Without readline, history and job control until the terminal has raw mode and signals between programs. `libdelta-posix` gained `sys/select.h` (every descriptor ready, like `poll`), `u_int` and friends, `_POSIX_VERSION`, `mktemp`, `bcopy`/`bzero`/`index`/`rindex`, `MB_CUR_MAX`, and `getcwd(NULL, 0)`.
- Kernel stacks (0.7.37): each kernel thread has 32 KiB (was 16 KiB; `fork` in a debug build needs about 23 KiB on `x86_64`). The physmap has no guard pages, so the lowest word of every stack holds `STACK_GUARD`, and `sched::activate` panics with the thread number if a leaving thread changed it, instead of failing later in damaged memory. System calls with large local values (`ProcessList`, `PciDevices`, `MapFirmware`, the UART one) are separate functions, so `syscall::run` keeps a small frame.
- iPXE server (0.7.33): `./delta.sh ipxe` makes `target/ipxe` (stripped kernels, `kernel-x86_64.mb.elf` for Multiboot1, unpacked live disks). `tools/ipxe-server.py` runs on any computer of the network without installing anything: proxyDHCP and TFTP (shared with `tools/netboot.py`) give plain PXE cards iPXE (`undionly.kpxe`, `ipxe.efi`, `ipxe-i386.efi`, downloaded once with `--fetch`), and iPXE (option 77) gets `http://<server>:8080/boot.ipxe`, a menu that loads the kernel and the live disk as a Multiboot module over HTTP. UEFI computers chain GRUB from `./delta.sh netboot` when its files are in the folder. `--http-only` needs no root. Checked in QEMU with its built-in iPXE on x86 and x86_64.
- Drivers from disk (0.7.35, TBA-24): `hal/board-pc` lists PCI devices without a built-in driver (`DeviceKind::Pci(PciId)`, `Board::other_devices`); `kernel/src/extensions.rs` keeps them with their owners. Standard-only `SyscallId::PciDevices = 101` lists them (`PciDeviceInfo`), `SyscallId::SpawnDriver = 102` (only `init`) starts a driver with one free device, which the board then switches on. `init` matches `/system/Library/Extensions/*.dkex/Info` (`match=vendor:product`, `match=class:cc ss`) and starts `exec`. The driver gets its BAR through `GetUsbMmioInfo` index 0 (kind `PCI_DEVICE = 11`). Packages may write below `/system/Library/Extensions/`; the Packages program asks twice. Example drivers live outside this repository in `~/project/hollow-star-drivers`.
