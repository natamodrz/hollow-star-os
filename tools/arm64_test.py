#!/usr/bin/env python3
"""Writes a small ARM64 program for the smoke test of M7: it prints a line through `svc.uart`
and ends with code 0, like programs of the Deck edition do.

    tools/arm64_test.py target/arm64-test.elf

The code was made from this assembly (`clang -target aarch64-none-elf`):

    _start: adr x0, name              // service_lookup("svc.uart")
            mov x1, #8
            mov x2, #0
            mov x3, #0
            mov x8, #21
            svc #0
            tbnz x0, #63, fail
            mov x19, x0
            sub sp, sp, #256          // request and reply
            mov x9, #1                // MSG_UART_WRITE
            str x9, [sp]
            stp xzr, xzr, [sp, #8]
            mov w10, #(text_end - text)
            stp w10, wzr, [sp, #24]
            adr x11, text
            add x12, sp, #32
            mov x13, #(text_end - text)
    1:      ldrb w14, [x11], #1
            strb w14, [x12], #1
            subs x13, x13, #1
            b.ne 1b
            movi v0.16b, #0x2a        // and one SIMD instruction
            umov w15, v0.b[7]
            cmp w15, #0x2a
            b.ne fail
            mov x0, x19               // port_call
            mov x1, sp
            add x2, sp, #128
            mov x3, #0
            mov x8, #13
            svc #0
            mov x0, #0
            b exit
    fail:   mov x0, #2
    exit:   mov x8, #0                // exit
            svc #0
            b exit
    name:   .ascii "svc.uart"
    text:   .ascii "ARM64 OK: Deck instructions run here\\n"
    text_end:
"""

import struct
import sys

CODE = bytes.fromhex(
    "a0040010010180d2020080d2030080d2a80280d2010000d46003f8b7f30300aaff0304d1290080d2e90300f9"
    "ffff00a9aa048052ea7f03292b030010ec830091ad0480d26e1540388e150038ad0500f1a1ffff5440e5014f"
    "0f3c0f0effa9007121010054e00313aae1030091e2030291030080d2a80180d2010000d4000080d202000014"
    "400080d2080080d2010000d4feffff177376632e7561727441524d3634204f4b3a204465636b20696e737472"
    "756374696f6e732072756e20686572650a"
)
BASE = 0x400000
CODE_AT = 0x80
EM_AARCH64 = 183


def program():
    size = CODE_AT + len(CODE)
    header = b"\x7fELF" + bytes([2, 1, 1]) + bytes(9)
    header += struct.pack("<HHIQQQIHHHHHH", 2, EM_AARCH64, 1, BASE + CODE_AT, 64, 0, 0, 64, 56, 1,
                          0, 0, 0)
    segment = struct.pack("<IIQQQQQQ", 1, 5, 0, BASE, BASE, size, size, 0x1000)
    data = header + segment
    return data + bytes(CODE_AT - len(data)) + CODE


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__.splitlines()[3])
    with open(sys.argv[1], "wb") as out:
        out.write(program())
