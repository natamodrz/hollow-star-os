/* Kernel image: loaded at 1 MiB, runs at KERNEL_BASE + 1 MiB (KERNEL_BASE comes from build.rs).
   Only the boot code runs at its physical address. */
ENTRY(_start32)

PHDRS
{
    boot PT_LOAD FLAGS(5); /* R + X */
    text PT_LOAD FLAGS(5);
    rodata PT_LOAD FLAGS(4); /* R */
    data PT_LOAD FLAGS(6); /* R + W */
}

SECTIONS
{
    . = 0x00100000;
    __kernel_start = . + KERNEL_BASE;
    __text_start = . + KERNEL_BASE;

    .boot : ALIGN(4096) {
        KEEP(*(.multiboot))
        *(.boot .boot.*)
    } :boot

    . = ALIGN(4096) + KERNEL_BASE;
    .text : AT(ADDR(.text) - KERNEL_BASE) {
        *(.text .text.*)
    } :text
    . = ALIGN(4096);
    __text_end = .;

    .rodata : AT(ADDR(.rodata) - KERNEL_BASE) {
        __rodata_start = .;
        *(.rodata .rodata.*)
        *(.data.rel.ro .data.rel.ro.*)
    } :rodata
    . = ALIGN(4096);
    __rodata_end = .;

    .data : AT(ADDR(.data) - KERNEL_BASE) {
        __rw_start = .;
        *(.data .data.*)
        *(.got .got.* .got.plt)
    } :data

    .bss (NOLOAD) : ALIGN(4096) {
        __bss_start = .;
        *(.bss.boot)
        *(.bss .bss.* COMMON)
        . = ALIGN(16);
        __bss_end = .;
    } :data

    .stack (NOLOAD) : ALIGN(4096) {
        __stack_bottom = .;
        . += 65536;
        __stack_top = .;
    } :data

    . = ALIGN(4096);
    __kernel_end = .;

    /* Physical addresses for the boot code. */
    bss_start_phys = __bss_start - KERNEL_BASE;
    bss_end_phys = __bss_end - KERNEL_BASE;
    boot_tables_phys = boot_tables - KERNEL_BASE;

    /DISCARD/ : {
        *(.comment)
        *(.eh_frame .eh_frame.*)
        *(.note.GNU-stack)
    }
}
