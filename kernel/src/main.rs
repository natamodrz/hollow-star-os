#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]

//! Delta Kernel — dual-arch (`x86` 32-bit `i686` + `x86_64` 64-bit) microkernel entry point.

mod arch;
mod board;
mod irq;
mod mem;
mod sched;
mod selftest;
mod smp;
mod sync;

use core::fmt::Write;
use core::panic::PanicInfo;

use hal_core::{
    Board, BootInfo, BootProtocol, InterruptController, MemoryKind, SerialConsole, Timer, VirtAddr,
};

use crate::mem::{HIGHER_HALF_OFFSET, KernelLayout, pmm};

const PROBE_MAGIC: u64 = 0x4445_4C54_415F_4D32; // "DELTA_M2"

#[unsafe(no_mangle)]
static M2_HIGHER_HALF_PROBE: u64 = PROBE_MAGIC;

/// Kernel entry point called from `arch::x86::boot` or `arch::x86_64::boot`.
///
/// # Safety
///
/// Must be entered only once on the bootstrap CPU after `.bss` zeroing, valid
/// kernel stack setup, and (for `x86_64`) long-mode identity paging activation.
#[unsafe(no_mangle)]
pub extern "C" fn kernel_main(boot_magic: usize, boot_info_addr: usize) -> ! {
    // SAFETY: `boot_magic` and `boot_info_addr` come directly from the Multiboot1/2 bootloader.
    let boot_info = unsafe { BootInfo::from_multiboot(boot_magic as u32, boot_info_addr) }
        .unwrap_or_else(|_| BootInfo::empty(BootProtocol::Unknown));

    let mut active_board = board::init(boot_info);
    let info = active_board.info();
    let layout = KernelLayout::from_linker();
    let arch_tables = arch::init_tables();

    let total_ram_mib = boot_info.total_usable_ram_bytes() / (1024 * 1024);
    let usable_regions = boot_info
        .regions()
        .iter()
        .filter(|r| r.kind == MemoryKind::UsableRam)
        .count();
    let protocol_str = boot_info.protocol.as_str();
    let loader_str = boot_info.loader_name_str();

    {
        let mut out = active_board.console().writer();
        let _ = writeln!(
            out,
            "============================================================"
        );
        let _ = writeln!(
            out,
            "  Hollow Star OS (Standard) / Delta Kernel (v{})",
            env!("CARGO_PKG_VERSION")
        );
        let _ = writeln!(out, "  Arch:    {}", info.arch.as_str());
        let _ = writeln!(out, "  Board:   {}", info.name);
        if info.cpu_brand_str().is_empty() {
            let _ = writeln!(out, "  CPU:     {}", info.cpu_vendor_str());
        } else {
            let _ = writeln!(
                out,
                "  CPU:     {} ({})",
                info.cpu_vendor_str(),
                info.cpu_brand_str()
            );
        }
        let _ = writeln!(out, "  Console: {}", info.console_mode);
        let _ = writeln!(
            out,
            "============================================================"
        );
        let _ = writeln!(
            out,
            "[boot]   Protocol: {} | Loader: {} | Magic={:#x}",
            protocol_str,
            if loader_str.is_empty() {
                "builtin/unknown"
            } else {
                loader_str
            },
            boot_magic
        );
        let _ = writeln!(
            out,
            "[mem]    Kernel={:#x}..{:#x} | Text={:#x}..{:#x} | Rodata={:#x}..{:#x}",
            layout.kernel_start,
            layout.kernel_end,
            layout.text_start,
            layout.text_end,
            layout.rodata_start,
            layout.rodata_end
        );
        let _ = writeln!(
            out,
            "[mem]    RW={:#x} | BSS={:#x}..{:#x} | Stack={:#x}..{:#x} | Usable RAM={} MiB ({} regions)",
            layout.rw_start,
            layout.bss_start,
            layout.bss_end,
            layout.stack_bottom,
            layout.stack_top,
            total_ram_mib,
            usable_regions
        );
        if let Some(rsdp) = info.rsdp_phys {
            let _ = writeln!(out, "[acpi]   RSDP found at PA {:#x}", rsdp);
        } else {
            let _ = writeln!(out, "[acpi]   RSDP not found (legacy PC mode)");
        }
        let _ = writeln!(
            out,
            "[arch]   {} (GDT={} entries, IDT={} gates)",
            arch_tables.mode_str, arch_tables.gdt_entries, arch_tables.idt_entries
        );
    }

    // M2 Step 1: Initialize 4 KiB PMM & verify alloc/free round-trip.
    pmm::init(active_board.memory_regions(), &layout);
    let probe_frame = pmm::alloc_frame().expect("PMM must yield a free frame");
    pmm::free_frame(probe_frame).expect("PMM free_frame must succeed");
    let pmm_stats = pmm::stats();
    {
        let mut out = active_board.console().writer();
        let _ = writeln!(
            out,
            "[pmm]    4 KiB frame allocator: total={} frames ({} MiB), free={}, probe={:#x}",
            pmm_stats.total_ram_frames,
            (pmm_stats.total_ram_frames * hal_core::PAGE_SIZE) / (1024 * 1024),
            pmm_stats.free_frames,
            probe_frame.as_usize()
        );
    }

    // M2 Step 2: Install W^X kernel page tables + higher-half physmap & verify translation.
    let mmu_cfg = arch::init_mmu(active_board.memory_regions(), &layout)
        .expect("MMU page table setup must succeed");

    let probe_phys = (&raw const M2_HIGHER_HALF_PROBE) as usize;
    let probe_hh_va = HIGHER_HALF_OFFSET.wrapping_add(probe_phys);
    let translated = arch::translate_virt(mmu_cfg.root_phys, VirtAddr(probe_hh_va))
        .expect("Higher-half probe VA must translate");
    assert_eq!(translated.as_usize(), probe_phys);
    // SAFETY: `probe_hh_va` maps `M2_HIGHER_HALF_PROBE` in `.rodata` via `HIGHER_HALF_OFFSET`.
    let probe_val = unsafe { core::ptr::read_volatile(probe_hh_va as *const u64) };
    assert_eq!(probe_val, PROBE_MAGIC);

    {
        let mut out = active_board.console().writer();
        let _ = writeln!(
            out,
            "[mmu]    Paging active (CR3={:#x}, 4K={}, 2M={}, NX={}, hh_va={:#x} -> PA {:#x} OK)",
            mmu_cfg.root_phys.as_u64(),
            mmu_cfg.pages_mapped_4k,
            mmu_cfg.blocks_mapped_2m,
            mmu_cfg.nx_enabled,
            probe_hh_va,
            translated.as_u64()
        );
    }

    // M2 Step 3: Remap 8259 PIC (vectors 32..=47), arm 100 Hz PIT timer, unmask IRQ0 & test ticks.
    active_board.irq_controller().init();
    active_board.timer().arm_periodic_hz(100);
    active_board.irq_controller().enable_irq(0);
    arch::enable_irqs();

    let mut spins = 0u32;
    while irq::timer_ticks() < 3 && spins < 1_000_000 {
        arch::wait_for_interrupt();
        spins += 1;
    }
    let ticks = irq::timer_ticks();
    assert!(ticks >= 3, "100 Hz PIT timer IRQ0 failed to fire");
    let timer_hz = active_board.timer().frequency_hz();

    {
        let mut out = active_board.console().writer();
        let _ = writeln!(
            out,
            "[irq]    PIC remapped (0x20..0x2F); PIT Timer={} Hz, ticks={}",
            timer_hz, ticks
        );
        let _ = writeln!(
            out,
            "[abi]    delta-abi ready (IpcMessage={}B, Desktop={})",
            core::mem::size_of::<delta_abi::IpcMessage>(),
            delta_abi::SVC_DESKTOP
        );
    }

    // M3: threads on the boot CPU, then the remaining CPUs.
    sched::init_boot_cpu();
    let cpus = active_board.cpus();
    smp::start(&cpus);
    {
        let mut out = active_board.console().writer();
        let _ = writeln!(
            out,
            "[smp]    {} of {} CPUs online",
            smp::online(),
            cpus.hw_ids().len()
        );
    }
    selftest::run();
    {
        let mut out = active_board.console().writer();
        let _ = writeln!(
            out,
            "[sched]  Preemption, wakeups & priority inheritance OK ({} switches)",
            sched::switches()
        );
        let _ = writeln!(
            out,
            "[status] Milestone M3 OK ({}/{} CPUs)",
            smp::online(),
            cpus.hw_ids().len()
        );
    }

    sched::exit()
}

#[panic_handler]
fn panic(info: &PanicInfo<'_>) -> ! {
    let _ = arch::save_flags_disable_irqs();
    let mut console = board::emergency_console();
    let mut out = console.writer();
    let _ = writeln!(out, "\nKERNEL PANIC: {info}");
    loop {
        core::hint::spin_loop();
    }
}
