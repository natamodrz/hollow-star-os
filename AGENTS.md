# Hollow Star OS (Standard Edition) — Project Context (Delta Microkernel in Rust)

## Vision & Design Principles
**Hollow Star OS** (Standard Edition) brings the **Delta Microkernel** architecture, **BeOS-inspired SMP multitasking**, **DeltaFS / `.hsapp` ecosystem**, and **ARM64 binary translation compatibility** to **netbooks and older PC hardware** across both **`x86` (32-bit IA-32 / `i686`)** and **`x86_64` (64-bit AMD64)**.

- **Kernel Name:** **Delta Kernel** (strict microkernel architecture, `#![no_std]` Rust).
- **Primary Architecture Targets:**
  1. **`x86` (32-bit `i686` via `targets/i686-unknown-none.json`):** Classic netbooks and legacy laptops (Intel Atom N270/N280/N450 32-bit, Celeron M, Pentium M, VIA C7, Eee PC / Aspire One / NC10, `256 MiB – 2 GiB` RAM, BIOS/Multiboot + IA-32 UEFI).
  2. **`x86_64` (64-bit `x86_64-unknown-none`):** normal amd64 desktops and laptops, 64-bit netbooks and dual-core PCs (Atom N450/N550/D525, Core 2 Duo, early Core i3/i5, `512 MiB – 8+ GiB` RAM, BIOS/Multiboot2 + UEFI).
- **Portability Rule:** Never hardcode PC/board-specific I/O ports, PIC/APIC, or MMIO addresses inside `kernel/`. Always go through `hal-core` traits and `hal/board-pc` (or future board/ACPI abstractions).

## Core Architecture & Distinguishing Pillars
1. **Delta Kernel (`kernel/`, Ring 0):** Minimal trusted computing base:
   - Physical & Virtual Memory Manager (4 KiB paging, per-process `CR3` address spaces, `W^X`, `NX`/`XD`).
   - Capability-based Port IPC + zero-copy `Shm` + IRQ forwarding (`delta-abi` binary-compatible with `hollow-star-os-deck`).
   - **BeOS-Inspired SMP Multitasking Scheduler:** Preemptive SMP across all cores/HT threads, priority tiers `1..=120` including Real-Time audio/media (`100..=120`) and Priority Inheritance on IPC.
2. **Modular Userspace Servers (`drivers/`, `fs/`, Ring 3):**
   - Drivers (`drv-serial`, `drv-fb` VESA/GOP, `drv-ps2` i8042 keyboard/touchpad, `drv-ata`/`drv-ahci`, `drv-audio` AC'97/HDA at RT priority `110`, `drv-usb`) and VFS (`DeltaFS` WAL + `FAT32` + `ext2` + `/dev` + `/proc`) run isolated in Ring 3.
3. **Multitasking Desktop & UX (`userland/`, `apps/`, Ring 3):**
   - `libdelta-ui` with original GPL-3-safe **Calibri-styled proportional sans font** + **`8x14` Monospace** console font, lightened deep-slate desktop palette (`#131926` / `#1B2336`), **Golden Yellow (`#F4B41A`) + Amber (`#FFD166`)** primary accents, concave-arc sharp-tip Hollow Star emblem (`draw_arc_star`) + clean subtle convex rounded (or sharp 90°) windows without inward corner bites, frosted **blur** panels, fixed-point **easing animations**, bilingual **English (default) + Polish**, mandatory `1st Setup` wizard, `Help` program (`F1` belongs to programs), automatic hiding of Wi-Fi/BT UI when hardware/driver is absent, multi-window `svc.desktop` compositor with dock/taskbar + `Alt+Tab` (`KeyCode::AltTab = 17`) switching, dual `svc.uart` + `svc.kbd` shell input, OS X / Mach-inspired `/system/Library/Extensions/*.dkex/` + `/system/lib/*.dylib` (`VmAllocate=50`, `VmProtect=51`), and background RT audio playback.
4. **ARM64 `.hsapp` Binary Translation (`compat-arm64/`, Ring 3):**
   - Inspects ELF `e_machine` on launch: executes native `EM_386`/`EM_X86_64` at full speed, and runs unmodified `EM_AARCH64` `.hsapp` binaries built for `hollow-star-os-deck` inside an isolated Ring-3 AArch64 interpreter/translator mapping `svc #0` + `Shm`/IPC directly onto native `delta-abi`.

## Engineering & Coding Rules for Agents
- **Language & Targets:** Rust `stable` (`rust-src` + `llvm-tools` + `rustfmt` + `clippy` in `rust-toolchain.toml`). Use `./delta.sh` to build/check/test both `x86` (`i686`) and `x86_64`.
- **Safety:** Minimize `unsafe` blocks; every `unsafe` block MUST carry a `// SAFETY:` comment explaining the invariant.
- **Verification:** Every milestone MUST pass `./delta.sh ci` (`fmt`, `clippy -D warnings`, host unit tests, and non-blocking headless smoke tests in **both `qemu-system-i386` and `qemu-system-x86_64`**) before physical netbook testing.
- **Never run `./delta.sh run` interactively** from an automated agent turn — always use `./delta.sh smoke` or `./delta.sh ci`.
- **Version:** `MAJOR.MILESTONE.PATCH`. The second number is the last completed milestone (M6 → `0.6.0`), and a new one sets `PATCH` to 0. Whenever a bug is fixed or a feature is added, increase `PATCH` by 1 (`0.6.1` → `0.6.2`) in `Cargo.toml` and `tools/deltafs/Cargo.toml`, in the same commit.
- **Licenses:** the system is GPL-3.0-or-later, except the C library linked into programs (`userland/delta-abi`, `userland/libdelta`, `userland/libdelta-posix`, `userland/libc-delta`), which is LGPL-2.1-or-later (`LICENSES/`). Code added to those four crates must be your own or LGPL-2.1-compatible (MIT, BSD, Apache-2.0 notices kept); never GPL-only code there.
- **Packaging & Releases:** Never create a `releases/` directory in Git. Keep test images under `target/` only. Publish official releases only via GitHub Releases (`gh release create`) when explicitly requested by the user. GitHub has no private key, so a release must then be signed with `tools/sign-release.sh <version> --publish`, also only on the user's word; until then Update refuses it. Never print, copy or commit `~/.hollow-star/signing.key`. Keep `first-prompt.txt` ignored in `.gitignore`.

## Guides & Helper Scripts for Agents
Read the matching guide in `docs/guides/` before the task (each has a short "For AI agents" checklist):
- New program, window or `.hspkg` package → `docs/guides/apps.md` (start with `tools/new-app.sh <Name> [--c]`).
- C program from Linux/Unix with `libdelta-posix` → `docs/guides/porting-linux.md`.
- New hardware or driver → `docs/guides/drivers.md` (licenses: never copy GPL-2.0-only code).
- Before every commit run `tools/agent-check.sh` (`--full` also runs `./delta.sh ci`).
- The disk of the development Mac is small: build and test on the server with `tools/remote.sh ./delta.sh build`, `tools/remote.sh tools/agent-check.sh --full` and so on (address in `git config delta.remote`, never in a file). Only `cargo fmt` runs locally.

## Cross-Agent Ecosystem Memory & Constant Sync Rule (Mandatory)
At the start of **EVERY** task (before writing code or changing ABI/UI/documentation):
1. Automatically read global ecosystem memory in `/Users/nataniel/project/memory/`: `INDEX.md`, `CONVENTIONS.md`, `FEATURES_AND_UX.md` (and `PROJECT_PLUS.md` when touching ABI/DeltaFS/`.hsapp`/UI).
2. Automatically read `/Users/nataniel/project/memory/PROJECT_STANDARD.md` and this `AGENTS.md`.
3. Check `/Users/nataniel/project/bugs/hollow-star-os/` (move verified & fixed reports into `/Users/nataniel/project/bugs/hollow-star-os/resolved/`) and `/Users/nataniel/project/demo photos/hollow-star-os/`.
4. Read `/Users/nataniel/project/hollow-star-os-deck/userland/delta-abi/src/lib.rs` and `fs/src/deltafs.rs` read-only whenever touching ABI/IPC/DeltaFS; never modify sibling repositories.
5. After finishing work, directly update `/Users/nataniel/project/memory/PROJECT_STANDARD.md` (and `FEATURES_AND_UX.md` if shared UX/ABI changed) — **do NOT generate manual `[SYNC MEMORY]` prompts for other agents** at the end of responses, as every agent checks shared memory automatically at task start.

## Important: Always keep `folder_structure.txt`, `docs/architecture.md`, and `docs/MILESTONES.md` synchronized with directory and milestone changes.
