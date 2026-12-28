//! Architecture-specific dispatch (`x86` 32-bit IA-32 and `x86_64` 64-bit AMD64).

use hal_core::{MemoryRegion, PhysAddr};

use crate::mem::KernelLayout;

pub mod ap_boot;
pub mod fpu;
pub mod msr;
pub mod paging;
pub mod tss;

#[cfg(target_arch = "x86")]
pub mod x86;

#[cfg(target_arch = "x86_64")]
pub mod x86_64;

#[cfg(target_arch = "x86")]
use x86 as imp;
#[cfg(target_arch = "x86_64")]
use x86_64 as imp;

pub use imp::ap::control_regs;
pub use imp::context::{
    UserState, enter_user, enter_user_arg, enter_user32, prepare_stack, resume_user, switch_context,
};
pub use imp::gdt::cpu_index;
pub use imp::init_secondary_tables;
pub use imp::mmu::{CLOCK_ADDRESS, map_device_page, map_screen, show_uptime};

#[derive(Debug, Clone, Copy)]
pub struct ArchTableInfo {
    pub gdt_entries: usize,
    pub idt_entries: usize,
    pub mode_str: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub struct MmuConfig {
    pub root_phys: PhysAddr,
    pub pages_mapped_4k: usize,
    pub blocks_mapped_2m: usize,
    pub nx_enabled: bool,
}

pub fn init_tables() -> ArchTableInfo {
    #[cfg(target_arch = "x86")]
    {
        x86::init_tables()
    }
    #[cfg(target_arch = "x86_64")]
    {
        x86_64::init_tables()
    }
    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    {
        ArchTableInfo {
            gdt_entries: 0,
            idt_entries: 0,
            mode_str: "host",
        }
    }
}

pub fn init_mmu(regions: &[MemoryRegion], layout: &KernelLayout) -> Option<MmuConfig> {
    #[cfg(target_arch = "x86")]
    {
        x86::mmu::init(regions, layout)
    }
    #[cfg(target_arch = "x86_64")]
    {
        x86_64::mmu::init(regions, layout)
    }
    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    {
        let _ = (regions, layout);
        None
    }
}

#[inline]
pub fn save_flags_disable_irqs() -> usize {
    #[cfg(target_arch = "x86")]
    {
        x86::save_flags_disable_irqs()
    }
    #[cfg(target_arch = "x86_64")]
    {
        x86_64::save_flags_disable_irqs()
    }
    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    {
        0
    }
}

/// Sets the bases of `fs` and `gs` on the calling CPU, which programs for Linux use on `x86_64`. The
/// values are user addresses.
pub fn set_thread_pointers(bases: [usize; 2]) {
    #[cfg(target_arch = "x86_64")]
    {
        const FS_AND_GS_BASE: [u32; 2] = [0xC000_0100, 0xC000_0101];
        for (register, base) in FS_AND_GS_BASE.into_iter().zip(bases) {
            // SAFETY: the kernel uses neither, and the program can only reach its own memory.
            let _ = unsafe { msr::write(register, base as u64) };
        }
    }
    #[cfg(not(target_arch = "x86_64"))]
    let _ = bases;
}

/// Makes the calling CPU forget what it knows of the page tables of programs.
pub fn flush_tlb() {
    // SAFETY: the same tables are loaded again.
    unsafe {
        core::arch::asm!("mov {root}, cr3", "mov cr3, {root}", root = out(reg) _,
            options(nostack, preserves_flags));
    }
}

/// Whether interrupts were on when [`save_flags_disable_irqs`] returned `saved`.
pub fn irqs_were_on(saved: usize) -> bool {
    const INTERRUPTS: usize = 1 << 9;
    saved & INTERRUPTS != 0
}

#[inline]
pub fn restore_flags(saved: usize) {
    #[cfg(target_arch = "x86")]
    {
        x86::restore_flags(saved);
    }
    #[cfg(target_arch = "x86_64")]
    {
        x86_64::restore_flags(saved);
    }
    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    {
        let _ = saved;
    }
}

#[inline]
pub fn enable_irqs() {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    // SAFETY: Caller enables maskable hardware interrupts after IDT & PIC setup.
    unsafe {
        core::arch::asm!("sti", options(nostack));
    }
}

/// Writes everything in the caches of this CPU to memory, and empties them.
pub fn flush_caches() {
    // SAFETY: the contents of memory stay the same.
    unsafe { core::arch::asm!("wbinvd", options(nostack, preserves_flags)) };
}

/// The time stamp counter, for short waits. Every supported processor has it.
#[inline]
pub fn cycles() -> u64 {
    #[cfg(target_arch = "x86")]
    use core::arch::x86::_rdtsc;
    #[cfg(target_arch = "x86_64")]
    use core::arch::x86_64::_rdtsc;
    // SAFETY: reading the counter has no effect on memory, and the kernel never forbids it.
    unsafe { _rdtsc() }
}

#[inline]
pub fn wait_for_interrupt() {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    // SAFETY: Halts CPU until next interrupt arrives.
    unsafe {
        core::arch::asm!("hlt", options(nostack));
    }
}
