//! 64-bit `x86_64` Global Descriptor Table (GDT) and TSS64 initialization.

use core::arch::global_asm;

#[repr(C, packed)]
struct GdtPtr64 {
    limit: u16,
    base: u64,
}

#[repr(C, align(16))]
struct Tss64 {
    words: [u32; 26],
}

#[repr(C, align(16))]
struct GdtTable64 {
    entries: [u64; 7], // 0..4 standard + 5..6 16-byte TSS64 descriptor
}

static mut TSS64: Tss64 = Tss64 { words: [0; 26] };

static mut GDT64: GdtTable64 = GdtTable64 {
    entries: [
        0x0000_0000_0000_0000, // 0x00: Null
        0x00AF_9A00_0000_FFFF, // 0x08: Kernel Code 64
        0x00CF_9200_0000_FFFF, // 0x10: Kernel Data
        0x00CF_F200_0000_FFFF, // 0x18: User Data (Ring 3, before User Code for SYSRET)
        0x00AF_FA00_0000_FFFF, // 0x20: User Code 64 (Ring 3)
        0x0000_0000_0000_0000, // 0x28: TSS64 low
        0x0000_0000_0000_0000, // 0x30: TSS64 high
    ],
};

unsafe extern "C" {
    fn gdt64_load(ptr: *const GdtPtr64);
}

global_asm!(
    r#"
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
    mov ax, 0x28
    ltr ax
    ret
"#
);

pub fn init() {
    let tss_base = (&raw const TSS64) as u64;
    let tss_limit = (core::mem::size_of::<Tss64>() - 1) as u64;

    // SAFETY: Single-core early boot initialization before SMP or interrupts are enabled.
    unsafe {
        let tss = &raw mut TSS64;
        (*tss).words[25] = (core::mem::size_of::<Tss64>() as u32) << 16; // iomap_base

        let low = (tss_limit & 0xFFFF)
            | ((tss_base & 0x00FF_FFFF) << 16)
            | (0x89u64 << 40) // Present, DPL=0, 64-bit available TSS
            | (((tss_limit >> 16) & 0x0F) << 48)
            | (((tss_base >> 24) & 0xFF) << 56);
        let high = tss_base >> 32;

        let gdt = &raw mut GDT64;
        (*gdt).entries[5] = low;
        (*gdt).entries[6] = high;

        let ptr = GdtPtr64 {
            limit: (core::mem::size_of::<GdtTable64>() - 1) as u16,
            base: (&raw const GDT64) as u64,
        };
        gdt64_load(&raw const ptr);
    }
}
