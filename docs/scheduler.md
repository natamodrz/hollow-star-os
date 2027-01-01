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

1. **CPU discovery:** the ACPI `MADT` lists all logical processors, including Hyper-Threading siblings. The boot CPU wakes the others with `INIT-SIPI-SIPI`; a CPU that does not answer is skipped.
2. **Preemptive tick (100 Hz):** the PIT drives the boot CPU, the Local APIC timer drives the others. Threads of equal priority take turns every 4 ticks (2 ticks from `Display` up). Real-Time threads have no time limit.
   A thread that sleeps before its ticks are used up keeps the rest. When it wakes, it goes before the threads of the same priority that only wait for their turn, but it does not interrupt the one that runs. New ticks come only with a turn: a thread that has used its own up waits behind the others, and a change of priority brings none. So a request to a server and its answer do not wait for a busy thread, and two threads that wake each other all the time cannot keep a third one out.
3. **Wakeups:** a thread that becomes ready goes to an idle CPU, or to the CPU doing the least important work, which is interrupted at once. Without a Local APIC the next tick does it (up to 10 ms).
4. **Priority inheritance:** a client raises its server to its own priority (`boost_priority`) until the server calls `restore_priority`. `PortCall` and `PortReply` do this.

Priorities are strict: on a single CPU a thread that never blocks starves everything below it. Code that waits must block instead of spinning. If it must spin, it calls `Yield` (`libdelta::yield_now`, `sched_yield`) in every round, at least when there is one CPU: otherwise it uses its 40 ms up before the thread that it waits for can go on.
