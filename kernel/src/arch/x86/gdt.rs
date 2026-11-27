//! 32-bit `x86` Global Descriptor Table (GDT) and TSS initialization.

use core::arch::global_asm;

#[repr(C, packed)]
struct GdtPtr32 {
    limit: u16,
    base: u32,
}

#[repr(C, align(16))]
struct Tss32 {
    words: [u32; 26],
}

#[repr(C, align(16))]
struct GdtTable32 {
    entries: [u64; 6],
}

static mut TSS32: Tss32 = Tss32 { words: [0; 26] };

static mut GDT32: GdtTable32 = GdtTable32 {
    entries: [
        0x0000_0000_0000_0000, // 0x00: Null
        0x00CF_9A00_0000_FFFF, // 0x08: Kernel Code (Ring 0, RX, 4 GiB)
        0x00CF_9200_0000_FFFF, // 0x10: Kernel Data (Ring 0, RW, 4 GiB)
        0x00CF_FA00_0000_FFFF, // 0x18: User Code (Ring 3, RX, 4 GiB)
        0x00CF_F200_0000_FFFF, // 0x20: User Data (Ring 3, RW, 4 GiB)
        0x0000_0000_0000_0000, // 0x28: TSS32 (populated at init)
    ],
};

unsafe extern "C" {
    fn gdt32_load(ptr: *const GdtPtr32);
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
    mov ax, 0x28
    ltr ax
    ret
"#
);

pub fn init() {
    let tss_base = (&raw const TSS32) as u32;
    let tss_limit = (core::mem::size_of::<Tss32>() - 1) as u32;

    // SAFETY: Single-core early boot initialization before SMP or interrupts are enabled.
    unsafe {
        let tss = &raw mut TSS32;
        (*tss).words[2] = 0x10; // ss0 = Kernel Data
        (*tss).words[25] = (core::mem::size_of::<Tss32>() as u32) << 16; // iomap_base

        let desc = u64::from(tss_limit & 0xFFFF)
            | (u64::from(tss_base & 0x00FF_FFFF) << 16)
            | (0x89u64 << 40) // Present, DPL=0, 32-bit available TSS
            | (u64::from((tss_limit >> 16) & 0x0F) << 48)
            | (u64::from((tss_base >> 24) & 0xFF) << 56);
        let gdt = &raw mut GDT32;
        (*gdt).entries[5] = desc;

        let ptr = GdtPtr32 {
            limit: (core::mem::size_of::<GdtTable32>() - 1) as u16,
            base: (&raw const GDT32) as u32,
        };
        gdt32_load(&raw const ptr);
    }
}
