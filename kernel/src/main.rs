#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]

//! Delta Kernel — dual-arch (`x86` 32-bit `i686` + `x86_64` 64-bit) microkernel entry point.

mod arch;
mod board;
mod console;
mod crash;
mod extensions;
mod fault;
mod foreign;
mod hardware;
mod ipc;
mod irq;
mod log;
mod mem;
mod power;
mod proc;
mod sched;
mod selftest;
mod shm;
mod signal;
mod smp;
mod swap;
mod sync;
mod syscall;

use core::fmt::Write;
use core::panic::PanicInfo;
use core::sync::atomic::{AtomicBool, Ordering};

use hal_core::{
    Board, BootInfo, BootProtocol, DeviceList, InterruptController, MemoryKind, SerialConsole,
    Timer,
};

use crate::mem::{HIGHER_HALF_OFFSET, KernelLayout, pmm};
use crate::sched::Priority;

static DRV_SERIAL: &[u8] = include_bytes!(env!("PROGRAM_DRV_SERIAL"));
static DRV_AUDIO: &[u8] = include_bytes!(env!("PROGRAM_DRV_AUDIO"));
static DRV_USB: &[u8] = include_bytes!(env!("PROGRAM_DRV_USB"));
static DRV_NET: &[u8] = include_bytes!(env!("PROGRAM_DRV_NET"));
static DRV_SD: &[u8] = include_bytes!(env!("PROGRAM_DRV_SD"));
static DRV_ATA: &[u8] = include_bytes!(env!("PROGRAM_DRV_ATA"));
static DRV_FB: &[u8] = include_bytes!(env!("PROGRAM_DRV_FB"));
static DRV_PS2: &[u8] = include_bytes!(env!("PROGRAM_DRV_PS2"));
static DRV_POWER: &[u8] = include_bytes!(env!("PROGRAM_DRV_POWER"));
static DRV_RTC: &[u8] = include_bytes!(env!("PROGRAM_DRV_RTC"));
static DESKTOP: &[u8] = include_bytes!(env!("PROGRAM_DESKTOP"));
static INIT: &[u8] = include_bytes!(env!("PROGRAM_INIT"));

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
    // The board has read all firmware tables by now.
    let arch_tables = arch::init_tables();
    let fpu_sse = arch::fpu::init_bsp();

    let total_ram_mib = boot_info.total_usable_ram_bytes() / (1024 * 1024);
    let usable_regions = boot_info
        .regions()
        .iter()
        .filter(|r| r.kind == MemoryKind::UsableRam)
        .count();
    let protocol_str = boot_info.protocol.as_str();
    let loader_str = boot_info.loader_name_str();

    {
        let mut tee = log::Tee(active_board.console());
        let mut out = tee.writer();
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
            "[arch]   {} (GDT={} entries, IDT={} gates, FPU={})",
            arch_tables.mode_str,
            arch_tables.gdt_entries,
            arch_tables.idt_entries,
            if fpu_sse { "x87+SSE" } else { "x87" }
        );
    }

    // M2 Step 1: Initialize 4 KiB PMM & verify alloc/free round-trip.
    pmm::init(active_board.memory_regions(), &layout, boot_info.ramdisk);
    let probe_frame = pmm::alloc_zeroed_frame().expect("PMM must yield a free frame");
    pmm::free_frame(probe_frame).expect("PMM free_frame must succeed");
    let pmm_stats = pmm::stats();
    {
        let mut tee = log::Tee(active_board.console());
        let mut out = tee.writer();
        let _ = writeln!(
            out,
            "[pmm]    4 KiB frame allocator: total={} frames ({} MiB), free={}, probe={:#x}",
            pmm_stats.total_ram_frames,
            (pmm_stats.total_ram_frames * hal_core::PAGE_SIZE) / (1024 * 1024),
            pmm_stats.free_frames,
            probe_frame.as_usize()
        );
    }

    // M2 Step 2: Install W^X kernel page tables + higher-half physmap .
    let mmu_cfg = arch::init_mmu(active_board.memory_regions(), &layout)
        .expect("MMU page table setup must succeed");
    arch::paging::init_memory_types();

    board::set_phys_window(HIGHER_HALF_OFFSET);
    if boot_info.framebuffer.is_some() {
        crash::use_screen(active_board.screen(), active_board.blitter());
    }

    {
        let mut tee = log::Tee(active_board.console());
        let mut out = tee.writer();
        let _ = writeln!(
            out,
            "[mmu]    Paging active (CR3={:#x}, 4K={}, 2M={}, NX={})",
            mmu_cfg.root_phys.as_u64(),
            mmu_cfg.pages_mapped_4k,
            mmu_cfg.blocks_mapped_2m,
            mmu_cfg.nx_enabled
        );
        match pmm::check_highest().map(|frame| frame.as_u64()) {
            Some(top) => {
                let _ = writeln!(out, "[mmu]    Highest free memory at {top:#x} works");
            }
            None => {
                let _ = writeln!(
                    out,
                    "[mmu]    Highest free memory did not keep what was written"
                );
            }
        }
    }

    // M2 Step 3: Remap 8259 PIC (vectors 32..=47), arm 100 Hz PIT timer, unmask IRQ0 & test ticks.
    active_board.irq_controller().init();
    active_board.timer().arm_periodic_hz(irq::TIMER_HZ);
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
        let mut tee = log::Tee(active_board.console());
        let mut out = tee.writer();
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

    // Some computers may need the BIOS for the button.
    if !boot_info.cmdline_str().contains("button=bios") {
        board::take_power_button();
    }

    // M3: threads on the boot CPU, then the remaining CPUs.
    sched::init_boot_cpu();
    let cpus = active_board.cpus();
    smp::start(&cpus);
    {
        let mut tee = log::Tee(active_board.console());
        let mut out = tee.writer();
        let _ = writeln!(
            out,
            "[smp]    {} of {} CPUs online",
            smp::online(),
            cpus.hw_ids().len()
        );
    }
    selftest::run();
    {
        let mut tee = log::Tee(active_board.console());
        let mut out = tee.writer();
        let _ = writeln!(
            out,
            "[sched]  Preemption, wakeups & priority inheritance OK ({} switches)",
            sched::switches()
        );
    }

    // M4: everything from here on runs in Ring 3. `init` prints the milestone status.
    let mut serial = DeviceList::NONE;
    serial.add(active_board.serial_device());
    start("serial driver", DRV_SERIAL, Priority::URGENT, serial);
    // The screen comes first, because it shows how far the start is.
    let screen = active_board.screen();
    crash::use_screen(screen, active_board.blitter());
    // Before the desktop, which reads it. What does not fit is missing, which does no harm.
    let options = boot_info.cmdline_str();
    let _ = hardware::describe(&active_board, screen.map(|device| device.kind), options);
    if let Some(device) = screen {
        let mut screen = DeviceList::NONE;
        screen.add(device);
        if let Some(blitter) = active_board.blitter() {
            screen.add(blitter);
        }
        start("display driver", DRV_FB, Priority::DISPLAY, screen);
        start("desktop", DESKTOP, Priority::DISPLAY, DeviceList::NONE);
    }
    let disks = active_board.disk_controllers();
    start("disk driver", DRV_ATA, Priority::URGENT, disks);
    let sound = active_board.sound_controllers();
    if sound != DeviceList::NONE {
        start("sound driver", DRV_AUDIO, Priority::AUDIO, sound);
    }
    let mut clock = DeviceList::NONE;
    clock.add(active_board.clock());
    start("clock driver", DRV_RTC, Priority::URGENT, clock);
    let mut has_usb = false;
    if screen.is_some() {
        let input = active_board.input_devices();
        start("input driver", DRV_PS2, Priority::URGENT, input);
        let usb = active_board.usb_controllers();
        if usb != DeviceList::NONE {
            has_usb = true;
            start("USB driver", DRV_USB, Priority::URGENT, usb);
        }
    }
    let readers = active_board.card_readers();
    if readers != DeviceList::NONE {
        start("card driver", DRV_SD, Priority::URGENT, readers);
    }
    let network = active_board.network_controllers();
    if network != DeviceList::NONE || has_usb {
        start("network driver", DRV_NET, Priority::NORMAL, network);
    }
    let firmware = active_board.firmware();
    if firmware != DeviceList::NONE && screen.is_some() {
        start("battery driver", DRV_POWER, Priority::NORMAL, firmware);
    }
    // For drivers from the disk, which `init` starts.
    extensions::init(active_board.other_devices());
    // Last, because it starts the file server and the shell, which need the drivers.
    if let Err(code) = proc::spawn_init(INIT, Priority::NORMAL) {
        panic!("init did not start: error {code}");
    }
    sched::exit()
}

fn start(name: &str, program: &[u8], priority: Priority, devices: DeviceList) {
    if let Err(code) = proc::spawn(name.as_bytes(), program, 0, priority, devices) {
        panic!("{name} did not start: error {code}");
    }
}

static CRASHED: AtomicBool = AtomicBool::new(false);

#[panic_handler]
fn panic(info: &PanicInfo<'_>) -> ! {
    let _ = arch::save_flags_disable_irqs();
    // The other CPUs also come here, when the first one stops them.
    if !CRASHED.swap(true, Ordering::AcqRel) {
        smp::stop_others();
        let mut console = board::emergency_console();
        let _ = writeln!(console.writer(), "\nKERNEL PANIC: {info}");
        crash::show(info);
    }
    loop {
        core::hint::spin_loop();
    }
}
