/* The numbers of OpenCL (LGPL-2.1-or-later). */
#ifndef __CL_PLATFORM_H
#define __CL_PLATFORM_H

#include <stddef.h>
#include <stdint.h>

#define CL_API_ENTRY
#define CL_API_CALL
#define CL_CALLBACK

typedef int8_t cl_char;
typedef uint8_t cl_uchar;
typedef int16_t cl_short __attribute__((aligned(2)));
typedef uint16_t cl_ushort __attribute__((aligned(2)));
typedef int32_t cl_int __attribute__((aligned(4)));
typedef uint32_t cl_uint __attribute__((aligned(4)));
typedef int64_t cl_long __attribute__((aligned(8)));
typedef uint64_t cl_ulong __attribute__((aligned(8)));
typedef uint16_t cl_half __attribute__((aligned(2)));
typedef float cl_float __attribute__((aligned(4)));
typedef double cl_double __attribute__((aligned(8)));

#define CL_DELTA_VECTORS(T, size) \
    typedef union { T s[2] __attribute__((aligned(2 * size))); __extension__ struct { T x, y; }; \
                    __extension__ struct { T s0, s1; }; __extension__ struct { T lo, hi; }; } T##2; \
    typedef union { T s[4] __attribute__((aligned(4 * size))); __extension__ struct { T x, y, z, w; }; \
                    __extension__ struct { T s0, s1, s2, s3; }; __extension__ struct { T##2 lo, hi; }; } T##4; \
    typedef T##4 T##3; \
    typedef union { T s[8] __attribute__((aligned(8 * size))); __extension__ struct { T x, y, z, w; }; \
                    __extension__ struct { T s0, s1, s2, s3, s4, s5, s6, s7; }; __extension__ struct { T##4 lo, hi; }; } T##8; \
    typedef union { T s[16] __attribute__((aligned(16 * size))); __extension__ struct { T x, y, z, w; }; \
                    __extension__ struct { T s0, s1, s2, s3, s4, s5, s6, s7, s8, s9, sA, sB, sC, sD, sE, sF; }; \
                    __extension__ struct { T##8 lo, hi; }; } T##16;
CL_DELTA_VECTORS(cl_char, 1)
CL_DELTA_VECTORS(cl_uchar, 1)
CL_DELTA_VECTORS(cl_short, 2)
CL_DELTA_VECTORS(cl_ushort, 2)
CL_DELTA_VECTORS(cl_int, 4)
CL_DELTA_VECTORS(cl_uint, 4)
CL_DELTA_VECTORS(cl_long, 8)
CL_DELTA_VECTORS(cl_ulong, 8)
CL_DELTA_VECTORS(cl_float, 4)
CL_DELTA_VECTORS(cl_double, 8)

#define CL_CHAR_BIT 8
#define CL_SCHAR_MAX 127
#define CL_SCHAR_MIN (-127 - 1)
#define CL_CHAR_MAX CL_SCHAR_MAX
#define CL_CHAR_MIN CL_SCHAR_MIN
#define CL_UCHAR_MAX 255
#define CL_SHRT_MAX 32767
#define CL_SHRT_MIN (-32767 - 1)
#define CL_USHRT_MAX 65535
#define CL_INT_MAX 2147483647
#define CL_INT_MIN (-2147483647 - 1)
#define CL_UINT_MAX 0xffffffffU
#define CL_LONG_MAX ((cl_long)0x7FFFFFFFFFFFFFFFLL)
#define CL_LONG_MIN ((cl_long)-0x7FFFFFFFFFFFFFFFLL - 1LL)
#define CL_ULONG_MAX ((cl_ulong)0xFFFFFFFFFFFFFFFFULL)
#define CL_FLT_DIG 6
#define CL_FLT_MANT_DIG 24
#define CL_FLT_RADIX 2
#define CL_FLT_MAX 340282346638528859811704183484516925440.0f
#define CL_FLT_MIN 1.175494350822287507969e-38f
#define CL_FLT_EPSILON 1.1920928955078125e-7f
#define CL_M_PI 3.14159265358979323846
#define CL_M_PI_F 3.14159265358979323846f
#define CL_M_E 2.7182818284590452354
#define CL_M_E_F 2.7182818284590452354f

#endif
