/* Functions of a library for Linux that `linux` does, in the same process. No C library is used. */
#ifndef STUB_H
#define STUB_H

#include "calls.h"

/* Puts the registers on the stack as `struct call_values` and asks for the call in eax. */
__asm__(".hidden hs_call\n"
        ".weak hs_call\n"
        ".type hs_call, @function\n"
        "hs_call:\n"
        "    push %rbp\n"
        "    mov %rsp, %rbp\n"
        "    and $-16, %rsp\n"
        "    sub $128, %rsp\n"
        "    mov %rdi, 0(%rsp)\n"
        "    mov %rsi, 8(%rsp)\n"
        "    mov %rdx, 16(%rsp)\n"
        "    mov %rcx, 24(%rsp)\n"
        "    mov %r8, 32(%rsp)\n"
        "    mov %r9, 40(%rsp)\n"
        "    lea 16(%rbp), %rcx\n"
        "    mov %rcx, 48(%rsp)\n"
        "    movsd %xmm0, 64(%rsp)\n"
        "    movsd %xmm1, 72(%rsp)\n"
        "    movsd %xmm2, 80(%rsp)\n"
        "    movsd %xmm3, 88(%rsp)\n"
        "    movsd %xmm4, 96(%rsp)\n"
        "    movsd %xmm5, 104(%rsp)\n"
        "    movsd %xmm6, 112(%rsp)\n"
        "    movsd %xmm7, 120(%rsp)\n"
        "    mov %eax, %edi\n"
        "    mov %rsp, %rsi\n"
        "    mov $0x48530000, %eax\n"
        "    syscall\n"
        "    leave\n"
        "    ret\n");
_Static_assert(GRAPHICS_CALL == 0x48530000 && sizeof(struct call_values) == 128, "as above");

#define STUB(name)                                                                                 \
    __attribute__((naked)) void name(void) {                                                       \
        __asm__("mov %0, %%eax\n jmp hs_call" : : "i"(CALL_##name));                              \
    }

#endif
