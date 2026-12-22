/* OpenCL C 1.2: the language, and the code that it becomes (LGPL-2.1-or-later).
 *
 * The code works on numbers of 32 bits, which are whole numbers or `float` as the operation says. A number
 * of 64 bits is two of them, the lower half first. `char` and `short` are kept as 32 bits with the right
 * sign. Functions are written out where they are called. The same code is run by the processor (run.c)
 * and, in a virtual machine, checked and translated by the computer around it (`host_3d::KERNEL` in
 * userland/delta-abi/src/lib.rs), so its numbers must not change.
 *
 * An address is a number of bytes in one of three memories: all buffers of the program (`global` and
 * `constant`), one for each group (`local`), and one for each item (`private`). */
#ifndef DELTA_CLC_H
#define DELTA_CLC_H

#include <stddef.h>
#include <stdint.h>

/* dst = a op b (op c). */
enum {
    CL_NOP, CL_MOV,
    CL_FADD, CL_FSUB, CL_FMUL, CL_FDIV, CL_FMAD /* a * b + c */, CL_FMIN, CL_FMAX, CL_FLOOR, CL_CEIL,
    CL_TRUNC, CL_RINT, CL_SQRT, CL_RSQRT, CL_SIN, CL_COS, CL_TAN, CL_ASIN, CL_ACOS, CL_ATAN, CL_ATAN2,
    CL_POW /* of a number that is not negative */, CL_EXP, CL_LOG, CL_EXP2, CL_LOG2, CL_FMOD,
    CL_FLT, CL_FLE, CL_FEQ, CL_FNE,         /* 0 or 1 */
    CL_ADD, CL_SUB, CL_MUL, CL_MULHI_S, CL_MULHI_U, CL_DIV_S, CL_DIV_U, CL_REM_S, CL_REM_U,
    CL_AND, CL_OR, CL_XOR, CL_SHL, CL_SHR_S, CL_SHR_U,      /* only the lower 5 bits of b count */
    CL_LT_S, CL_LE_S, CL_LT_U, CL_LE_U, CL_EQ, CL_NE, CL_MIN_S, CL_MAX_S, CL_MIN_U, CL_MAX_U,
    CL_SEL,                                 /* a ? b : c */
    CL_CLZ, CL_POPCOUNT,
    CL_SX8, CL_ZX8, CL_SX16, CL_ZX16,       /* the lower bits, with or without a sign */
    CL_F2S, CL_F2U, CL_S2F, CL_U2F,         /* too large numbers become the largest, NaN 0 */
    CL_H2F, CL_F2H,                         /* `half` */
    /* 64 bits: dst, a and b are pairs, except for the 32 bits of a shift, a truth or a `float`. */
    CL_LADD, CL_LSUB, CL_LMUL, CL_LDIV_S, CL_LDIV_U, CL_LREM_S, CL_LREM_U, CL_LSHL, CL_LSHR_S, CL_LSHR_U,
    CL_LLT_S, CL_LLT_U, CL_LMULHI_S, CL_LMULHI_U, CL_S2F64, CL_U2F64, CL_F2S64, CL_F2U64,
    /* dst = memory[a + b], and memory[a + dst] = b. The number of bytes there is not a place. */
    CL_LOAD = 96, CL_STORE,
    /* dst = what was at a, which becomes that `op` b. CL_CAS: if it is b, it becomes b + 1. */
    CL_ATOMIC,
    CL_IF = 112, CL_ELSE, CL_ENDIF, CL_LOOP, CL_ENDLOOP, CL_BREAK, CL_CONTINUE, CL_BARRIER,
    CL_OPS
};

/* `c` of CL_LOAD, CL_STORE and CL_ATOMIC: which memory, and how it is there. */
enum { IN_GLOBAL = 0, IN_LOCAL = 1, IN_PRIVATE = 2, WHERE = 3 };
enum { AS_WORD = 0 << 4, AS_S8 = 1 << 4, AS_U8 = 2 << 4, AS_S16 = 3 << 4, AS_U16 = 4 << 4, AS_WHAT = 7 << 4 };
enum { AT_ADD = 0, AT_XCHG, AT_CAS, AT_MIN_S, AT_MAX_S, AT_MIN_U, AT_MAX_U, AT_AND, AT_OR, AT_XOR, AT_COUNT };
#define AT_SHIFT 8

/* Where a number is: the kind in the upper 4 bits. `dst` is always a temporary, without them. */
#define OF_TEMP     0x00000000u
#define OF_CONST    0x10000000u
#define OF_UNIFORM  0x20000000u     /* the same for all items */
#define OF_INPUT    0x30000000u     /* for each item */
#define KIND_OF(x)  ((x) & 0xF0000000u)
#define INDEX_OF(x) ((x) & 0x0FFFFFFFu)

enum { U_GLOBAL = 0, U_LOCAL = 3, U_GROUPS = 6, U_OFFSET = 9, U_DIMENSIONS = 12, U_CONSTANTS = 13, U_ARGS = 14 };
enum { I_GLOBAL = 0, I_LOCAL = 3, I_GROUP = 6, INPUTS = 9 };

#define MOST_TEMPS   32768
#define MOST_CODE    100000
#define MOST_ARGS    128
#define MOST_UNIFORMS 1000
#define MOST_PRIVATE 65536          /* bytes */
#define MOST_LOCAL   32768

typedef struct { uint32_t op, dst, a, b, c; } ClIns;

enum { ARG_VALUE, ARG_GLOBAL, ARG_CONSTANT, ARG_LOCAL };
typedef struct {
    const char *name, *type;
    int kind;
    int size;           /* bytes of a value */
    int at;             /* its first word among the uniforms */
    int access;         /* bits: const, restrict, volatile */
    /* A value as the host gives it: each word of the uniforms is so many bytes from here. */
    int words;
    const uint16_t *from;
    const uint8_t *how;         /* AS_... >> 4 */
} ClArg;

typedef struct {
    const char *name;
    ClIns *code;
    int count, temps, uniforms;
    int private_size, local_size;       /* bytes */
    int waits;                          /* there is a barrier */
    int needs_local;                    /* it uses local memory */
    int fixed[3], hint[3];              /* reqd_work_group_size, work_group_size_hint */
    ClArg *args;
    int arg_count;
    const char *attributes;
} ClKernel;

typedef struct {
    int fine, fast_math;
    char *log;
    uint32_t *consts;
    int const_count;
    uint8_t *data;              /* `constant` variables of the program */
    int data_size;
    ClKernel *kernels;
    int kernel_count;
    void *blocks;
} Clc;

Clc *clc_compile(const char *source, const char *options);
void clc_free(Clc *program);

#endif
