# Delta Scheduler Design — Hollow Star OS (Standard Edition)

## Overview

The **Delta Scheduler** brings a **BeOS-inspired preemptive SMP thread scheduler** to `x86` (32-bit) and `x86_64` (64-bit) netbooks and legacy PCs.

## Priority Tiers (`1..=120`)

| Tier | Range / Value | Usage |
| :--- | :--- | :--- |
| **Idle** | `1` | Per-CPU idle thread (`hlt` loop saving battery on netbooks) |
| **Low / Background** | `2..=9` (default `5`) | Background indexing, bulk copies, low-priority tasks |
| **Normal / Interactive** | `10` | Shell, Notes, File Explorer, ARM64 translated apps |
| **Display / UI** | `15` | `svc.desktop` compositor, `drv-fb` presentation |
| **Urgent / Input** | `20` | `drv-ps2`, `drv-usb` HID, `drv-ata`/`drv-ahci` IRQ waiters |
| **Real-Time** | `100..=120` (Audio = `110`) | `drv-audio` (`AC'97` / `Intel HDA`) and real-time media threads |

## Preemption, SMP & Priority Inheritance

1. **SMP Discovery (M3):** Parses ACPI `MADT` (`APIC` table) to discover all logical processors (including Atom Hyper-Threading and Core 2 Duo SMP cores) and wakes secondary CPUs via `LAPIC` `INIT-SIPI-SIPI`.
2. **Preemptive Tick (`100–250 Hz`):** `LAPIC Timer` (with `PIT` / `HPET` calibration) triggers preemptive rescheduling so CPU-bound foreground or ARM64-translated processes never starve other windows or audio playback.
3. **IPC Priority Inheritance (PI):** During synchronous `PortCall`, if a higher-priority caller (e.g. `Display` or `Real-Time`) blocks waiting on a lower-priority server (`vfsd`, `drv-ata`), the kernel temporarily boosts the server thread to the caller's effective priority until `PortReply` completes.
