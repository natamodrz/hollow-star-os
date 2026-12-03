//! Architecture-specific dispatch (`x86` 32-bit IA-32 and `x86_64` 64-bit AMD64).

use hal_core::{MemoryRegion, PhysAddr, VirtAddr};

use crate::mem::KernelLayout;

pub mod ap_boot;

#[cfg(target_arch = "x86")]
pub mod x86;

#[cfg(target_arch = "x86_64")]
pub mod x86_64;

#[cfg(target_arch = "x86")]
use x86 as imp;
#[cfg(target_arch = "x86_64")]
use x86_64 as imp;

pub use imp::ap::control_regs;
pub use imp::context::{prepare_stack, switch_context};
pub use imp::gdt::cpu_index;
pub use imp::init_secondary_tables;
pub use imp::mmu::map_device_page;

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

pub fn translate_virt(root: PhysAddr, va: VirtAddr) -> Option<PhysAddr> {
    #[cfg(target_arch = "x86")]
    {
        x86::mmu::translate(root, va)
    }
    #[cfg(target_arch = "x86_64")]
    {
        x86_64::mmu::translate(root, va)
    }
    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    {
        let _ = (root, va);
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

#[inline]
pub fn wait_for_interrupt() {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    // SAFETY: Halts CPU until next interrupt arrives.
    unsafe {
        core::arch::asm!("hlt", options(nostack));
    }
}
