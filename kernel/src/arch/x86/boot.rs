//! 32-bit `x86` (`i686`) Multiboot1 + Multiboot2 entry point.

use core::arch::global_asm;

global_asm!(
    r#"
.section .multiboot, "a"
.p2align 2
.Lmb1_hdr:
    .long 0x1BADB002              /* Multiboot1 magic */
    .long 0x00000003              /* flags: page-align modules + mem info */
    .long -(0x1BADB002 + 0x00000003)

.p2align 3
.Lmb2_hdr:
    .long 0xE85250D6              /* Multiboot2 magic */
    .long 0                       /* architecture: i386 32-bit protected mode */
    .long .Lmb2_end - .Lmb2_hdr   /* header_length */
    .long -(0xE85250D6 + 0 + (.Lmb2_end - .Lmb2_hdr))
    /* Framebuffer tag: graphics mode if possible, any size */
    .short 5
    .short 1                      /* optional */
    .long 20
    .long 0
    .long 0
    .long 32
    .long 0                       /* padding */
    /* End tag */
    .short 0
    .short 0
    .long 8
.Lmb2_end:

.section .bss.boot, "aw", @nobits
.p2align 12
.global boot_tables
boot_tables:                      /* page directory */
    .space 4096

.section .boot, "ax"
.global _start32
_start32:
    cli
    cld

    /* Preserve bootloader magic (eax -> esi) and info pointer (ebx -> edx). */
    mov esi, eax
    mov edx, ebx

    /* Zero .bss. */
    mov edi, offset bss_start_phys
    mov ecx, offset bss_end_phys
    sub ecx, edi
    shr ecx, 2
    xor eax, eax
    rep stosd

    /* Identity-map all 4 GiB with 4 MiB pages, except for the first 16 MiB of kernel addresses.
       Firmware tables may lie anywhere, so as little as possible is hidden. */
    mov edi, offset boot_tables_phys
    mov eax, 0x83                 /* Present | Writable | PageSize */
    mov ecx, 1024
.Lfill_pd:
    stosd
    add eax, 0x400000
    loop .Lfill_pd
    mov edi, offset boot_tables_phys + 768 * 4
    mov eax, 0x83
    mov ecx, 4
.Lfill_kernel:
    stosd
    add eax, 0x400000
    loop .Lfill_kernel

    mov eax, cr4
    or eax, 0x10                  /* PSE */
    mov cr4, eax
    mov eax, offset boot_tables_phys
    mov cr3, eax
    mov eax, cr0
    or eax, 0x80010004            /* PG | WP | EM: no FPU, its state is not saved yet */
    mov cr0, eax

    /* Continue at kernel addresses: kernel_main(magic, info_ptr). */
    mov esp, offset __stack_top
    sub esp, 8
    push edx
    push esi
    mov eax, offset {kernel_main}
    call eax
.section .text
"#,
    kernel_main = sym crate::kernel_main,
);
