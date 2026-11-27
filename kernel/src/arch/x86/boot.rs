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
    /* End tag */
    .short 0
    .short 0
    .long 8
.Lmb2_end:

.section .boot, "ax"
.global _start32
_start32:
    cli
    cld

    /* Preserve bootloader magic (eax -> esi) and info pointer (ebx -> edi). */
    mov esi, eax
    mov edx, ebx

    /* Zero .bss (__bss_start .. __bss_end, 16-byte aligned in linker script). */
    mov edi, offset __bss_start
    mov ecx, offset __bss_end
    sub ecx, edi
    shr ecx, 2
    xor eax, eax
    rep stosd

    mov edi, edx

    /* Set 16-byte aligned kernel stack and invoke kernel_main(magic, info_ptr). */
    mov esp, offset __stack_top
    and esp, -16
    sub esp, 8
    push edi
    push esi
    call {kernel_main}

.Lhalt32:
    hlt
    jmp .Lhalt32
"#,
    kernel_main = sym crate::kernel_main,
);
