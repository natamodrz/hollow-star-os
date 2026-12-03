/* Ring-3 programs. Pages are never both writable and executable. */
ENTRY(_start)

PHDRS
{
    text PT_LOAD FLAGS(5); /* R + X */
    rodata PT_LOAD FLAGS(4); /* R */
    data PT_LOAD FLAGS(6); /* R + W */
}

SECTIONS
{
    . = 0x00400000;

    .text : ALIGN(4096) {
        *(.text .text.*)
    } :text

    .rodata : ALIGN(4096) {
        *(.rodata .rodata.*)
        *(.data.rel.ro .data.rel.ro.*)
    } :rodata

    .data : ALIGN(4096) {
        *(.data .data.*)
        *(.got .got.* .got.plt)
    } :data

    .bss : {
        *(.bss .bss.* COMMON)
    } :data

    /DISCARD/ : {
        *(.comment)
        *(.eh_frame .eh_frame.*)
        *(.note.GNU-stack)
    }
}
