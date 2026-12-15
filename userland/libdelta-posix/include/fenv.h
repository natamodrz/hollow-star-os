/* Minimal fenv.h for Hollow Star OS (LGPL-2.1-or-later). */
#ifndef _DELTA_FENV_H
#define _DELTA_FENV_H

#ifdef __cplusplus
extern "C" {
#endif

#define FE_TONEAREST  0
#define FE_DOWNWARD   0x400
#define FE_UPWARD     0x800
#define FE_TOWARDZERO 0xC00

#define FE_INVALID    0x01
#define FE_DIVBYZERO  0x04
#define FE_OVERFLOW   0x08
#define FE_UNDERFLOW  0x10
#define FE_INEXACT    0x20
#define FE_ALL_EXCEPT 0x3D

typedef unsigned int fexcept_t;
typedef struct { unsigned int __cw; unsigned int __mxcsr; } fenv_t;

static inline int fegetround(void) { return FE_TONEAREST; }
static inline int fesetround(int mode) { return mode == FE_TONEAREST ? 0 : -1; }
static inline int feclearexcept(int excepts) { (void)excepts; return 0; }
static inline int fetestexcept(int excepts) { (void)excepts; return 0; }

#ifdef __cplusplus
}
#endif

#endif
