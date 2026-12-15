//! 64-bit `x86_64` Global Descriptor Table (GDT) with one TSS64 per CPU.

use core::arch::{asm, global_asm};

use hal_core::MAX_CPUS;

use crate::arch::tss;

/// Ring-3 32-bit compatibility-mode code segment selector (`GDT[5] | RPL 3`).
pub const USER_CODE32: u64 = 0x2B;

/// GDT index of CPU 0's TSS; each CPU uses two entries.
const FIRST_TSS: usize = 6;
pub const GDT_ENTRIES: usize = FIRST_TSS + 2 * MAX_CPUS;

#[repr(C, packed)]
struct GdtPtr64 {
    limit: u16,
    base: u64,
}

#[repr(C, align(16))]
struct GdtTable64 {
    entries: [u64; GDT_ENTRIES],
}

static mut GDT64: GdtTable64 = GdtTable64 {
    entries: {
        let mut gdt = [0; GDT_ENTRIES];
        gdt[1] = 0x00AF_9A00_0000_FFFF; // 0x08: Kernel Code 64
        gdt[2] = 0x00CF_9200_0000_FFFF; // 0x10: Kernel Data
        gdt[3] = 0x00CF_F200_0000_FFFF; // 0x18: User Data (Ring 3, 32-bit & 64-bit)
        gdt[4] = 0x00AF_FA00_0000_FFFF; // 0x20: User Code 64 (Ring 3, L=1)
        gdt[5] = 0x00CF_FA00_0000_FFFF; // 0x28: User Code 32 (Ring 3, D/B=1, compat mode)
        gdt // 0x30..: one 16-byte TSS descriptor per CPU, filled by `init`
    },
};

unsafe extern "C" {
    fn gdt64_load(ptr: *const GdtPtr64, tss_selector: u64);
}

global_asm!(
    r#"
.section .text
.global gdt64_load
gdt64_load:
    lgdt [rdi]
    mov ax, 0x10
    mov ds, ax
    mov es, ax
    mov fs, ax
    mov gs, ax
    mov ss, ax
    push 0x08
    lea rax, [rip + .Lgdt64_reload_cs]
    push rax
    retfq
.Lgdt64_reload_cs:
    ltr si
    ret
"#
);

/// Loads the GDT and the TSS of CPU `cpu` on the calling CPU.
pub fn init(cpu: usize) {
    let tss_base = tss::init(cpu) as u64;
    let tss_limit = tss::LIMIT as u64;
    let slot = FIRST_TSS + 2 * cpu;

    // SAFETY: CPUs start one at a time and each writes only its own GDT entries.
    unsafe {
        let low = (tss_limit & 0xFFFF)
            | ((tss_base & 0x00FF_FFFF) << 16)
            | (0x89u64 << 40) // Present, DPL=0, 64-bit available TSS
            | (((tss_limit >> 16) & 0x0F) << 48)
            | (((tss_base >> 24) & 0xFF) << 56);
        let high = tss_base >> 32;

        let gdt = &raw mut GDT64;
        (*gdt).entries[slot] = low;
        (*gdt).entries[slot + 1] = high;

        let ptr = GdtPtr64 {
            limit: (core::mem::size_of::<GdtTable64>() - 1) as u16,
            base: (&raw const GDT64) as u64,
        };
        gdt64_load(&raw const ptr, (slot * 8) as u64);
    }
}

/// Number of the calling CPU, derived from its task register. `0` before [`init`].
#[inline]
pub fn cpu_index() -> usize {
    let selector: u16;
    // SAFETY: reading the task register has no side effects.
    unsafe { asm!("str {0:x}", out(reg) selector, options(nomem, nostack, preserves_flags)) };
    usize::from(selector).saturating_sub(FIRST_TSS * 8) / 16
}
