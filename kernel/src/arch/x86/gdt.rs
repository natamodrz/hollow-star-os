//! 32-bit `x86` Global Descriptor Table (GDT) with one TSS per CPU.

use core::arch::{asm, global_asm};

use hal_core::MAX_CPUS;

/// GDT index of CPU 0's TSS; each CPU uses one entry.
const FIRST_TSS: usize = 5;
pub const GDT_ENTRIES: usize = FIRST_TSS + MAX_CPUS;

#[repr(C, packed)]
struct GdtPtr32 {
    limit: u16,
    base: u32,
}

#[derive(Clone, Copy)]
#[repr(C, align(16))]
struct Tss32 {
    words: [u32; 26],
}

#[repr(C, align(16))]
struct GdtTable32 {
    entries: [u64; GDT_ENTRIES],
}

static mut TSS32: [Tss32; MAX_CPUS] = [Tss32 { words: [0; 26] }; MAX_CPUS];

static mut GDT32: GdtTable32 = GdtTable32 {
    entries: {
        let mut gdt = [0; GDT_ENTRIES];
        gdt[1] = 0x00CF_9A00_0000_FFFF; // 0x08: Kernel Code (Ring 0, RX, 4 GiB)
        gdt[2] = 0x00CF_9200_0000_FFFF; // 0x10: Kernel Data (Ring 0, RW, 4 GiB)
        gdt[3] = 0x00CF_FA00_0000_FFFF; // 0x18: User Code (Ring 3, RX, 4 GiB)
        gdt[4] = 0x00CF_F200_0000_FFFF; // 0x20: User Data (Ring 3, RW, 4 GiB)
        gdt // 0x28..: one TSS per CPU, filled by `init`
    },
};

unsafe extern "C" {
    fn gdt32_load(ptr: *const GdtPtr32, tss_selector: u32);
}

global_asm!(
    r#"
.global gdt32_load
gdt32_load:
    mov eax, [esp + 4]
    lgdt [eax]
    mov ax, 0x10
    mov ds, ax
    mov es, ax
    mov fs, ax
    mov gs, ax
    mov ss, ax
    push 0x08
    mov eax, offset .Lgdt32_reload_cs
    push eax
    retf
.Lgdt32_reload_cs:
    mov eax, [esp + 8]
    ltr ax
    ret
"#
);

/// Loads the GDT and the TSS of CPU `cpu` on the calling CPU.
pub fn init(cpu: usize) {
    assert!(cpu < MAX_CPUS);
    // SAFETY: only the address is taken; `cpu` is in bounds.
    let tss = unsafe { (&raw mut TSS32).cast::<Tss32>().add(cpu) };
    let tss_base = tss as u32;
    let tss_limit = (core::mem::size_of::<Tss32>() - 1) as u32;

    // SAFETY: CPUs start one at a time and each writes only its own TSS and GDT entry.
    unsafe {
        (*tss).words[2] = 0x10; // ss0 = Kernel Data
        (*tss).words[25] = (core::mem::size_of::<Tss32>() as u32) << 16; // iomap_base

        let desc = u64::from(tss_limit & 0xFFFF)
            | (u64::from(tss_base & 0x00FF_FFFF) << 16)
            | (0x89u64 << 40) // Present, DPL=0, 32-bit available TSS
            | (u64::from((tss_limit >> 16) & 0x0F) << 48)
            | (u64::from((tss_base >> 24) & 0xFF) << 56);
        let gdt = &raw mut GDT32;
        (*gdt).entries[FIRST_TSS + cpu] = desc;

        let ptr = GdtPtr32 {
            limit: (core::mem::size_of::<GdtTable32>() - 1) as u16,
            base: (&raw const GDT32) as u32,
        };
        gdt32_load(&raw const ptr, ((FIRST_TSS + cpu) * 8) as u32);
    }
}

/// Number of the calling CPU, derived from its task register. `0` before [`init`].
#[inline]
pub fn cpu_index() -> usize {
    let selector: u16;
    // SAFETY: reading the task register has no side effects.
    unsafe { asm!("str {0:x}", out(reg) selector, options(nomem, nostack, preserves_flags)) };
    usize::from(selector).saturating_sub(FIRST_TSS * 8) / 8
}
