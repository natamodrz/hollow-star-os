//! 64-bit `x86_64` boot, GDT, IDT, and 4-level `PML4` paging support.

pub mod boot;
pub mod gdt;
pub mod idt;
pub mod mmu;

use core::arch::asm;

use crate::arch::ArchTableInfo;

pub fn init_tables() -> ArchTableInfo {
    gdt::init();
    idt::init();
    ArchTableInfo {
        gdt_entries: 7,
        idt_entries: 256,
        mode_str: "64-bit Long Mode (GDT + TSS64 + 256-gate IDT)",
    }
}

#[inline]
pub fn save_flags_disable_irqs() -> usize {
    let flags: u64;
    // SAFETY: Reading RFLAGS and disabling maskable interrupts (`cli`) on Ring 0.
    unsafe {
        asm!(
            "pushfq",
            "pop {0}",
            "cli",
            out(reg) flags,
            options(nomem, preserves_flags)
        );
    }
    flags as usize
}

#[inline]
pub fn restore_flags(saved: usize) {
    if (saved & (1 << 9)) != 0 {
        // SAFETY: Restoring IF=1 when interrupts were enabled before lock acquisition.
        unsafe {
            asm!("sti", options(nomem, nostack));
        }
    }
}
