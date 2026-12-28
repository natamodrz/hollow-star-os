/* Shaders of OpenGL ES 2.0: the language, and the code that it becomes (LGPL-2.1-or-later).
 *
 * The code works on single numbers, which are all `float`: whole numbers and truth values (0 and 1)
 * too, as OpenGL ES 2.0 allows. Functions are written out where they are called. The same code is run
 * by the processor (shade.c) and, in a virtual machine, checked and translated by the computer around
 * it (`host_3d::PROGRAM` in userland/delta-abi/src/lib.rs), so its numbers must not change. */
#ifndef DELTA_GLSL_H
#define DELTA_GLSL_H

#include <stddef.h>
#include <stdint.h>

enum {
    OP_NOP, OP_MOV, OP_ADD, OP_SUB, OP_MUL, OP_DIV, OP_MAD /* a * b + c */, OP_MIN, OP_MAX, OP_ABS,
    OP_FLOOR, OP_CEIL, OP_TRUNC, OP_FRACT, OP_SQRT, OP_RSQRT, OP_SIN, OP_COS, OP_TAN, OP_ASIN,
    OP_ACOS, OP_ATAN, OP_ATAN2, OP_POW, OP_EXP, OP_LOG, OP_EXP2, OP_LOG2, OP_LT, OP_LE, OP_EQ, OP_NE,
    OP_AND, OP_OR, OP_NOT, OP_SEL /* a ? b : c */, OP_SIGN, OP_DFDX, OP_DFDY,
    /* dst = a[clamp(int(b) + (c >> 16), 0, (c & 0xFFFF) - 1)], and the same place of dst = b with a as
     * the index. */
    OP_LOADX = 40, OP_STOREX,
    /* dst..dst + 3 = texture number b at the temporaries a..a + 2; c: difference of the level, level. */
    OP_TEX = 42, OP_TEXB, OP_TEXL,
    OP_IF = 50, OP_ELSE, OP_ENDIF, OP_LOOP, OP_ENDLOOP, OP_BREAK, OP_CONTINUE, OP_KILL,
    OP_COUNT
};

/* Where a number is: the kind in the upper 4 bits. `dst` is always a temporary, without them. */
#define IN_TEMP     0x00000000u
#define IN_CONST    0x10000000u
#define IN_UNIFORM  0x20000000u
#define IN_INPUT    0x30000000u
#define KIND_OF(x)  ((x) & 0xF0000000u)
#define INDEX_OF(x) ((x) & 0x0FFFFFFFu)

/* Fixed places. A vertex shader leaves its results in temporaries, a fragment shader its color. */
enum { OUT_POSITION = 0, OUT_POINT_SIZE = 4, OUT_VARYINGS = 5 };
enum { OUT_COLOR = 0, OUT_DEPTH = 4 };
enum { FRAG_COORD = 0, FRAG_FRONT = 4, FRAG_POINT = 5, FRAG_VARYINGS = 7 };

#define MOST_TEMPS    4096
#define MOST_UNIFORMS 4096   /* numbers */
#define MOST_VARYINGS 64     /* numbers */
#define MOST_ATTRIBS  16
#define MOST_SAMPLERS 16
#define MOST_CODE     65536

typedef struct { uint32_t op, dst, a, b, c; } Ins;

/* A uniform, attribute or varying that is not a struct, as OpenGL shows it. */
typedef struct {
    char name[128];
    uint32_t type;      /* GL_FLOAT_VEC3 and so on */
    int count;          /* of the array, or 1 */
    int is_array;
    int at;             /* first number */
    int size;           /* numbers of one element */
    int used;
} GlslVar;

typedef struct {
    int fine, is_fragment;
    char *log;
    Ins *code;
    int count;
    float *consts;
    int const_count, temps;
    int kills, derives;
    int makes_depth;            /* a fragment shader that also leaves the depth, from 0 to 1 */
    GlslVar *uniforms, *attributes, *varyings;
    int uniform_count, attribute_count, varying_count;
    int uniform_numbers, input_numbers, varying_numbers;
    /* The uniform with the unit, and whether it is a cube. */
    struct { int uniform, cube; } samplers[MOST_SAMPLERS];
    int sampler_count;
} Glsl;

Glsl *glsl_compile(const char *source, int is_fragment);
void glsl_free(Glsl *shader);

#endif
