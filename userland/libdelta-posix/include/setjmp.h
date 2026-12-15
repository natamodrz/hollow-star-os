/* Non-local jumps of the C library of Hollow Star OS (libdelta-posix). Saves the registers that
 * a call keeps: rbx, rbp, r12-r15, rsp and the return address on x86_64; ebx, esi, edi, ebp,
 * esp and the return address on x86. */
#ifndef _SETJMP_H
#define _SETJMP_H
#ifdef __cplusplus
extern "C" {
#endif
typedef unsigned long jmp_buf[8];
typedef unsigned long sigjmp_buf[9];
int setjmp(jmp_buf env) __attribute__((returns_twice));
void longjmp(jmp_buf env, int value) __attribute__((noreturn));
int _setjmp(jmp_buf env) __attribute__((returns_twice));
void _longjmp(jmp_buf env, int value) __attribute__((noreturn));
#define sigsetjmp(env, save) setjmp(env)
#define siglongjmp(env, value) longjmp(env, value)
#ifdef __cplusplus
}
#endif
#endif
