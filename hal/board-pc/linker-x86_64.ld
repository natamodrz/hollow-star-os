ENTRY(_start32)

PHDRS
{
    text PT_LOAD FLAGS(5); /* R + X */
    rodata PT_LOAD FLAGS(4); /* R */
    data PT_LOAD FLAGS(6); /* R + W */
}

SECTIONS
{
    . = 0x00100000;
    __kernel_start = .;
    __text_start = .;

    .boot : ALIGN(4096) {
        KEEP(*(.multiboot))
        *(.boot .boot.*)
    } :text

    .text : ALIGN(4096) {
        *(.text .text.*)
    } :text
    __text_end = .;

    .rodata : ALIGN(4096) {
        __rodata_start = .;
        *(.rodata .rodata.*)
        *(.data.rel.ro .data.rel.ro.*)
        __rodata_end = .;
    } :rodata

    .data : ALIGN(4096) {
        __rw_start = .;
        *(.data .data.*)
        *(.got .got.* .got.plt)
    } :data

    .bss : ALIGN(4096) {
        __bss_start = .;
        *(.bss.boot .bss.boot.*)
        *(.bss .bss.* COMMON)
        . = ALIGN(16);
        __bss_end = .;
    } :data

    .stack (NOLOAD) : ALIGN(4096) {
        __stack_bottom = .;
        . += 65536;
        . = ALIGN(16);
        __stack_top = .;
    } :data

    . = ALIGN(4096);
    __kernel_end = .;

    /DISCARD/ : {
        *(.comment)
        *(.eh_frame .eh_frame.*)
        *(.note.GNU-stack)
    }
}
