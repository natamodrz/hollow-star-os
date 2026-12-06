//! 64-bit `x86_64` boot, GDT, IDT, and 4-level `PML4` paging support.

pub mod ap;
pub mod boot;
pub mod context;
pub mod gdt;
pub mod idt;
pub mod mmu;
pub mod signal;

use core::arch::asm;

use crate::arch::ArchTableInfo;

pub fn init_tables() -> ArchTableInfo {
    gdt::init(0);
    idt::init();
    ArchTableInfo {
        gdt_entries: gdt::GDT_ENTRIES,
        idt_entries: 256,
        mode_str: "64-bit Long Mode (GDT + TSS64 + 256-gate IDT)",
    }
}

/// Descriptor tables of secondary CPU `cpu`.
pub fn init_secondary_tables(cpu: usize) {
    gdt::init(cpu);
    idt::load();
}

#[inline]
pub fn save_flags_disable_irqs() -> usize {
    let flags: u64;
    // Not `nomem`: accesses guarded by a lock must not move across `cli`.
    // SAFETY: Reading RFLAGS and disabling maskable interrupts (`cli`) on Ring 0.
    unsafe {
        asm!(
            "pushfq",
            "pop {0}",
            "cli",
            out(reg) flags,
            options(preserves_flags)
        );
    }
    flags as usize
}

#[inline]
pub fn restore_flags(saved: usize) {
    if (saved & (1 << 9)) != 0 {
        // SAFETY: Restoring IF=1 when interrupts were enabled before lock acquisition.
        unsafe {
            asm!("sti", options(nostack));
        }
    }
}
