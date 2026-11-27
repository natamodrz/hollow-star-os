//! 64-bit `x86_64` Multiboot1 + Multiboot2 entry with 32-to-64 Long Mode trampoline.

use core::arch::global_asm;

global_asm!(
    r#"
.section .multiboot, "a"
.p2align 2
.Lmb1_hdr64:
    .long 0x1BADB002              /* Multiboot1 magic */
    .long 0x00000003              /* flags: page-align modules + mem info */
    .long -(0x1BADB002 + 0x00000003)

.p2align 3
.Lmb2_hdr64:
    .long 0xE85250D6              /* Multiboot2 magic */
    .long 0                       /* architecture: i386 protected mode entry */
    .long .Lmb2_end64 - .Lmb2_hdr64
    .long -(0xE85250D6 + 0 + (.Lmb2_end64 - .Lmb2_hdr64))
    /* End tag */
    .short 0
    .short 0
    .long 8
.Lmb2_end64:

.section .bss.boot, "aw", @nobits
.p2align 12
boot_pml4:
    .space 4096
boot_pdpt:
    .space 4096
boot_pd0:
    .space 4096 * 4

.section .rodata
.p2align 3
boot_gdt64:
    .quad 0x0000000000000000      /* 0x00: Null */
    .quad 0x00AF9A000000FFFF      /* 0x08: 64-bit Kernel Code */
    .quad 0x00CF92000000FFFF      /* 0x10: 64-bit Kernel Data */
boot_gdt64_ptr:
    .word (3 * 8) - 1
    .quad boot_gdt64

.section .boot, "ax"
.code32
.global _start32
_start32:
    cli
    cld

    /* Preserve bootloader magic (eax -> esi) and info pointer (ebx -> ebp). */
    mov esi, eax
    mov ebp, ebx

    /* Verify CPUID + Long Mode support before transitioning. */
    pushfd
    pop eax
    mov ecx, eax
    xor eax, (1 << 21)
    push eax
    popfd
    pushfd
    pop eax
    xor eax, ecx
    test eax, (1 << 21)
    jz .Lno_long_mode

    mov eax, 0x80000000
    cpuid
    cmp eax, 0x80000001
    jb .Lno_long_mode
    mov eax, 0x80000001
    cpuid
    bt edx, 29
    jnc .Lno_long_mode

    /* Zero .bss (__bss_start .. __bss_end), including .bss.boot page tables. */
    mov edi, offset __bss_start
    mov ecx, offset __bss_end
    sub ecx, edi
    shr ecx, 2
    xor eax, eax
    rep stosd

    /* Map 0 .. 4 GiB identity using 2 MiB huge pages in boot_pml4 -> boot_pdpt -> boot_pd0..3. */
    mov eax, offset boot_pdpt
    or eax, 0x03
    mov dword ptr [boot_pml4], eax

    mov eax, offset boot_pd0
    or eax, 0x03
    mov dword ptr [boot_pdpt + 0], eax
    add eax, 4096
    mov dword ptr [boot_pdpt + 8], eax
    add eax, 4096
    mov dword ptr [boot_pdpt + 16], eax
    add eax, 4096
    mov dword ptr [boot_pdpt + 24], eax

    mov ebx, offset boot_pd0
    mov eax, 0x00000083           /* Present | Writable | PageSize (2 MiB) */
    mov ecx, 2048
.Lfill_pd:
    mov dword ptr [ebx], eax
    mov dword ptr [ebx + 4], 0
    add eax, 0x00200000
    add ebx, 8
    dec ecx
    jnz .Lfill_pd

    /* Enable PAE (CR4.PAE = 1 << 5). */
    mov eax, cr4
    or eax, (1 << 5)
    mov cr4, eax

    /* Load PML4 into CR3. */
    mov eax, offset boot_pml4
    mov cr3, eax

    /* Enable IA32_EFER.LME (bit 8). */
    mov ecx, 0xC0000080
    rdmsr
    or eax, (1 << 8)
    wrmsr

    /* Enable Paging + Write Protect (CR0.PG | CR0.WP | CR0.PE). */
    mov eax, cr0
    or eax, 0x80010001
    mov cr0, eax

    /* Load 64-bit GDT and far-jump to 64-bit code segment. */
    lgdt [boot_gdt64_ptr]
    push 0x08
    mov eax, offset _start64
    push eax
    retf

.Lno_long_mode:
    mov dx, 0x3F8
    mov al, '!'
    out dx, al
.Lhalt32_64:
    hlt
    jmp .Lhalt32_64

.code64
_start64:
    mov ax, 0x10
    mov ds, ax
    mov es, ax
    mov fs, ax
    mov gs, ax
    mov ss, ax

    mov rsp, offset __stack_top
    and rsp, -16

    /* SysV AMD64 ABI: rdi = boot_magic (from esi), rsi = boot_info_addr (from ebp). */
    mov edi, esi
    mov esi, ebp
    call {kernel_main}

.Lhalt64:
    hlt
    jmp .Lhalt64
"#,
    kernel_main = sym crate::kernel_main,
);
