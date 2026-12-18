/* Ring-3 programs in C++ with exceptions (tools/delta-cxx): like user.ld, but the unwinding
 * tables (.eh_frame, and the index .eh_frame_hdr made by --eh-frame-hdr) stay, between the
 * symbols libunwind looks for. Pages are never both writable and executable. */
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

    .eh_frame_hdr : {
        __eh_frame_hdr_start = .;
        KEEP(*(.eh_frame_hdr))
        __eh_frame_hdr_end = .;
    } :rodata

    .eh_frame : {
        __eh_frame_start = .;
        KEEP(*(.eh_frame .eh_frame.*))
        __eh_frame_end = .;
    } :rodata

    .gcc_except_table : {
        *(.gcc_except_table .gcc_except_table.*)
    } :rodata

    .init_array : ALIGN(8) {
        PROVIDE_HIDDEN(__init_array_start = .);
        KEEP(*(SORT_BY_INIT_PRIORITY(.init_array.*) SORT_BY_INIT_PRIORITY(.ctors.*)))
        KEEP(*(.init_array .ctors))
        PROVIDE_HIDDEN(__init_array_end = .);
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
        *(.note.GNU-stack)
    }
}
