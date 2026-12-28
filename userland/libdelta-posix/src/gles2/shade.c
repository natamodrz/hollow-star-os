/* Runs the code of shaders on the processor (LGPL-2.1-or-later). See shade.h.
 *
 * All 16 lanes go through the code together. A lane that is not in a branch or has left a loop keeps
 * its numbers until the others are done. */
#include "shade.h"
#include <math.h>
#include <stdlib.h>
#include <string.h>

typedef struct {
    uint32_t op, dst, a, b, c;  /* numbers of the lanes' memory */
    uint32_t to;                /* where IF, ELSE and ENDLOOP go on */
} Step;

struct Shader {
    Step *steps;
    int count, temps, consts, uniforms, inputs, depth;
    float *values;
};

typedef struct { uint32_t before, other, gone; } Frame;

struct Lanes {
    const Shader *shader;
    V *all;
    void *memory;
    Frame *frames;
};

#define INLINE static inline __attribute__((always_inline))
#define ALL_LANES 0xFFFFu

INLINE V every(float x) {
    return (V){ x, x, x, x, x, x, x, x, x, x, x, x, x, x, x, x };
}
INLINE VI every_int(int32_t x) {
    return (VI){ x, x, x, x, x, x, x, x, x, x, x, x, x, x, x, x };
}
INLINE V pick(VI is, V a, V b) { return (V)((is & (VI)a) | (~is & (VI)b)); }
INLINE V truth(VI is) { return (V)(is & (VI)every(1.0f)); }
INLINE V to_float(VI x) { return __builtin_convertvector(x, V); }
INLINE VI to_int(V x) { return __builtin_convertvector(x, VI); }
INLINE V absolute(V x) { return (V)((VI)x & every_int(0x7FFFFFFF)); }

/* Numbers from 2^23 on have no parts. */
INLINE V truncated(V x) {
    VI small = absolute(x) < every(8388608.0f);
    return pick(small, to_float(to_int(pick(small, x, every(0)))), x);
}
INLINE V lower(V x) {
    V t = truncated(x);
    return t - truth(t > x);
}
INLINE V upper(V x) {
    V t = truncated(x);
    return t + truth(t < x);
}

static V square_root(V x) {
    for (int i = 0; i < LANES; i++) x[i] = __builtin_sqrtf(x[i]);
    return x;
}

/* The sine of x + quarter * pi / 2. */
static V sine(V x, int quarter) {
    V turns = x * every(0.636619772f);
    V whole = lower(turns + every(0.5f));
    V r = ((x - whole * every(1.5703125f)) - whole * every(4.837512969970703e-4f))
        - whole * every(7.549789948768648e-8f);
    VI q = to_int(whole) + every_int(quarter);
    V s = r * r;
    V sin = r + r * s * (every(-1.6666654611e-1f) + s * (every(8.3321608736e-3f) + s * every(-1.9515295891e-4f)));
    V cos = every(1.0f) - s * every(0.5f)
          + s * s * (every(4.166664568298827e-2f) + s * (every(-1.388731625493765e-3f) + s * every(2.443315711809948e-5f)));
    V out = pick((q & every_int(1)) != 0, cos, sin);
    return (V)((VI)out ^ ((q & every_int(2)) << 30));
}

static V power_of_two(V x) {
    x = pick(x < every(-150.0f), every(-150.0f), x);
    x = pick(x > every(128.0f), every(128.0f), x);
    V whole = lower(x + every(0.5f));
    V f = x - whole;
    V p = every(1.0f) + f * (every(0.693147182f) + f * (every(0.240226462f) + f * (every(5.55033247e-2f)
        + f * (every(9.61843353e-3f) + f * (every(1.33935342e-3f) + f * every(1.53533307e-4f))))));
    /* In two steps, because the largest and smallest do not fit into one. */
    VI n = to_int(whole), half = n >> 1;
    V first = (V)((half + every_int(127)) << 23), second = (V)((n - half + every_int(127)) << 23);
    return p * first * second;
}

static V log_two(V x) {
    VI tiny = x < every(1.17549435e-38f);
    V y = pick(tiny, x * every(8388608.0f), x);
    /* Without the sign: numbers below 0 have no result anyway. */
    VI bits = (VI)y & every_int(INT32_MAX);
    VI e = ((bits - every_int(0x3F3504F3)) >> 23);
    V m = (V)(bits - (e << 23)) - every(1.0f);
    V s = m / (every(2.0f) + m), z = s * s;
    V p = s * (every(2.88539008f) + z * (every(0.961796694f) + z * (every(0.577078017f) + z * every(0.434258728f))));
    V out = to_float(e) + p - truth(tiny) * every(23.0f);
    out = pick(x > every(3.40282347e38f), x, out);
    out = pick(x == every(0.0f), every(-INFINITY), out);
    return pick(x < every(0.0f), every(NAN), out);
}

static V arc_tangent(V x) {
    V a = absolute(x);
    VI large = a > every(2.414213562f), middle = (a > every(0.4142135624f)) & ~large;
    V z = pick(large, every(-1.0f) / pick(large, a, every(1)), pick(middle, (a - every(1.0f)) / (a + every(1.0f)), a));
    V s = z * z;
    V r = z + z * s * (every(-3.33329491539e-1f) + s * (every(1.99777106478e-1f)
        + s * (every(-1.38776856032e-1f) + s * every(8.05374449538e-2f))));
    r += pick(large, every(1.5707963268f), pick(middle, every(0.7853981634f), every(0)));
    return (V)((VI)r | ((VI)x & every_int(INT32_MIN)));
}

static V arc_tangent_two(V y, V x) {
    VI none = x == every(0);
    V r = arc_tangent(y / pick(none, every(1), x));
    V left = (V)((VI)every(3.14159265359f) | ((VI)y & every_int(INT32_MIN)));
    r += pick(x < every(0), left, every(0));
    V up = (V)((VI)every(1.5707963268f) | ((VI)y & every_int(INT32_MIN)));
    return pick(none, pick(y == every(0), every(0), up), r);
}

static V arc_sine(V x) { return arc_tangent_two(x, square_root((every(1) - x) * (every(1) + x))); }
static V arc_cosine(V x) { return arc_tangent_two(square_root((every(1) - x) * (every(1) + x)), x); }

static V power(V x, V y) {
    V r = power_of_two(y * log_two(x));
    return pick(x == every(0), truth(y == every(0)), r);
}

INLINE VI spread(uint32_t bits) {
    const VI bit = { 1, 2, 4, 8, 16, 32, 64, 128, 256, 512, 1024, 2048, 4096, 8192, 16384, 32768 };
    return (every_int((int32_t)bits) & bit) != 0;
}

static uint32_t set_bits(V x) {
    uint32_t out = 0;
    for (int i = 0; i < LANES; i++) out |= (uint32_t)(x[i] != 0) << i;
    return out;
}

Shader *shade_make(const Glsl *code) {
    Shader *s = calloc(1, sizeof *s);
    if (!s) return NULL;
    s->temps = code->temps;
    s->consts = code->const_count;
    s->uniforms = code->uniform_numbers;
    s->inputs = code->input_numbers;
    s->steps = calloc((size_t)code->count + 1, sizeof(Step));
    s->values = malloc((size_t)(code->const_count + 1) * 4);
    int *open = malloc((size_t)(code->count + 1) * sizeof(int)), depth = 0;
    if (!s->steps || !s->values || !open) { free(open); shade_free(s); return NULL; }
    if (code->const_count) memcpy(s->values, code->consts, (size_t)code->const_count * 4);
    s->count = code->count;
    uint32_t base[4] = { 0, (uint32_t)s->temps, (uint32_t)(s->temps + s->consts),
                         (uint32_t)(s->temps + s->consts + s->uniforms) };
    #define PLACE(x) (base[(x) >> 28 & 3] + INDEX_OF(x))
    for (int i = 0; i < code->count; i++) {
        Ins p = code->code[i];
        Step *t = &s->steps[i];
        *t = (Step){ .op = p.op, .dst = p.dst, .a = PLACE(p.a), .b = PLACE(p.b), .c = PLACE(p.c) };
        if (p.op == OP_LOADX || p.op == OP_STOREX) t->c = p.c;
        if (p.op >= OP_TEX && p.op <= OP_TEXL) t->b = p.b;
        if (p.op == OP_IF || p.op == OP_LOOP) {
            open[depth++] = i;
            if (depth > s->depth) s->depth = depth;
        } else if (p.op == OP_ELSE) {
            s->steps[open[depth - 1]].to = (uint32_t)i;
            open[depth - 1] = i;
        } else if (p.op == OP_ENDIF) {
            s->steps[open[--depth]].to = (uint32_t)i;
        } else if (p.op == OP_ENDLOOP) {
            t->to = (uint32_t)open[--depth];
        }
    }
    #undef PLACE
    free(open);
    return s;
}

void shade_free(Shader *s) {
    if (!s) return;
    free(s->steps);
    free(s->values);
    free(s);
}

Lanes *shade_lanes(const Shader *s) {
    Lanes *l = calloc(1, sizeof *l);
    if (!l) return NULL;
    size_t count = (size_t)(s->temps + s->consts + s->uniforms + s->inputs) + 4;
    l->shader = s;
    l->memory = calloc(count * sizeof(V) + 64, 1);
    l->frames = malloc((size_t)(s->depth + 1) * sizeof(Frame));
    if (!l->memory || !l->frames) { shade_lanes_free(l); return NULL; }
    l->all = (V *)(((uintptr_t)l->memory + 63) & ~(uintptr_t)63);
    for (int i = 0; i < s->consts; i++) l->all[s->temps + i] = every(s->values[i]);
    return l;
}

void shade_lanes_free(Lanes *l) {
    if (!l) return;
    free(l->memory);
    free(l->frames);
    free(l);
}

void shade_uniforms(Lanes *l, const float *values) {
    const Shader *s = l->shader;
    V *to = l->all + s->temps + s->consts;
    for (int i = 0; i < s->uniforms; i++) to[i] = every(values[i]);
}

V *shade_inputs(Lanes *l) {
    const Shader *s = l->shader;
    return l->all + s->temps + s->consts + s->uniforms;
}
V *shade_temps(Lanes *l) { return l->all; }

uint32_t shade_run(Lanes *l, uint32_t active, int down, Sampler *sampler, void *user) {
    const Shader *s = l->shader;
    V *r = l->all;
    Frame *frame = l->frames;
    /* `on` runs now; `gone` has left this turn of the loop, `dead` was discarded. */
    uint32_t on = active, gone = 0, dead = 0, loop_gone = 0;
    VI mask = spread(on);
    const Step *p = s->steps, *end = p + s->count;
    #define A r[p->a]
    #define B r[p->b]
    #define C r[p->c]
    #define PUT(x) { V result_ = (x); r[p->dst] = on == ALL_LANES ? result_ : pick(mask, result_, r[p->dst]); break; }
    #define NOW(x) { on = (x); mask = spread(on); }
    for (; p < end; p++) {
        switch (p->op) {
        case OP_MOV: PUT(A)
        case OP_ADD: PUT(A + B)
        case OP_SUB: PUT(A - B)
        case OP_MUL: PUT(A * B)
        case OP_DIV: PUT(A / B)
        case OP_MAD: PUT(A * B + C)
        case OP_MIN: PUT(pick(B < A, B, A))
        case OP_MAX: PUT(pick(A < B, B, A))
        case OP_ABS: PUT(absolute(A))
        case OP_FLOOR: PUT(lower(A))
        case OP_CEIL: PUT(upper(A))
        case OP_TRUNC: PUT(truncated(A))
        case OP_FRACT: PUT(A - lower(A))
        case OP_SQRT: PUT(square_root(A))
        case OP_RSQRT: PUT(every(1.0f) / square_root(A))
        case OP_SIN: PUT(sine(A, 0))
        case OP_COS: PUT(sine(A, 1))
        case OP_TAN: PUT(sine(A, 0) / sine(A, 1))
        case OP_ASIN: PUT(arc_sine(A))
        case OP_ACOS: PUT(arc_cosine(A))
        case OP_ATAN: PUT(arc_tangent(A))
        case OP_ATAN2: PUT(arc_tangent_two(A, B))
        case OP_POW: PUT(power(A, B))
        case OP_EXP: PUT(power_of_two(A * every(1.44269504f)))
        case OP_LOG: PUT(log_two(A) * every(0.693147181f))
        case OP_EXP2: PUT(power_of_two(A))
        case OP_LOG2: PUT(log_two(A))
        case OP_LT: PUT(truth(A < B))
        case OP_LE: PUT(truth(A <= B))
        case OP_EQ: PUT(truth(A == B))
        case OP_NE: PUT(truth(A != B))
        case OP_AND: PUT(truth((A != every(0)) & (B != every(0))))
        case OP_OR: PUT(truth((A != every(0)) | (B != every(0))))
        case OP_NOT: PUT(truth(A == every(0)))
        case OP_SEL: PUT(pick(A != every(0), B, C))
        case OP_SIGN: PUT(truth(A > every(0)) - truth(A < every(0)))
        case OP_DFDX: {
            V a = A;
            PUT(__builtin_shufflevector(a, a, 1, 1, 3, 3, 5, 5, 7, 7, 9, 9, 11, 11, 13, 13, 15, 15)
                - __builtin_shufflevector(a, a, 0, 0, 2, 2, 4, 4, 6, 6, 8, 8, 10, 10, 12, 12, 14, 14))
        }
        case OP_DFDY: {
            V a = A;
            V d = __builtin_shufflevector(a, a, 4, 5, 6, 7, 4, 5, 6, 7, 12, 13, 14, 15, 12, 13, 14, 15)
                - __builtin_shufflevector(a, a, 0, 1, 2, 3, 0, 1, 2, 3, 8, 9, 10, 11, 8, 9, 10, 11);
            PUT(down ? -d : d)
        }
        case OP_LOADX: {
            int most = (int)(p->c & 0xFFFF) - 1, more = (int)(p->c >> 16);
            const V *from = &A;
            V index = B, out;
            for (int i = 0; i < LANES; i++) {
                float x = index[i];
                int k = (x > -1e6f && x < 1e6f ? (int)x : 0) + more;
                out[i] = from[k < 0 ? 0 : k > most ? most : k][i];
            }
            PUT(out)
        }
        case OP_STOREX: {
            int most = (int)(p->c & 0xFFFF) - 1, more = (int)(p->c >> 16);
            V *to = &r[p->dst], index = A, value = B;
            for (int i = 0; i < LANES; i++) {
                if (!(on >> i & 1)) continue;
                float x = index[i];
                int k = (x > -1e6f && x < 1e6f ? (int)x : 0) + more;
                to[k < 0 ? 0 : k > most ? most : k][i] = value[i];
            }
            break;
        }
        case OP_TEX: case OP_TEXB: case OP_TEXL: {
            V out[4];
            sampler(user, (int)p->b, (int)(p->op - OP_TEX), &A, &C, on, out);
            for (int i = 0; i < 4; i++) r[p->dst + (uint32_t)i] = pick(mask, out[i], r[p->dst + (uint32_t)i]);
            break;
        }
        case OP_IF: {
            uint32_t yes = on & set_bits(A);
            *frame++ = (Frame){ on, on & ~yes, 0 };
            if (yes != on) NOW(yes)
            if (!yes) {
                p = s->steps + p->to;
                if (p->op == OP_ELSE) { NOW(frame[-1].other) }
                else p--;
            }
            break;
        }
        case OP_ELSE:
            NOW(frame[-1].other & ~gone)
            if (!on) p = s->steps + p->to - 1;
            break;
        case OP_ENDIF: {
            uint32_t back = (--frame)->before & ~gone;
            if (back != on) NOW(back)
            break;
        }
        case OP_LOOP:
            *frame++ = (Frame){ on, loop_gone, gone };
            loop_gone = 0;      /* those that left with `break` */
            break;
        case OP_BREAK:
            loop_gone |= on;
            gone |= on;
            NOW(0)
            break;
        case OP_CONTINUE:
            gone |= on;
            NOW(0)
            break;
        case OP_ENDLOOP: {
            uint32_t again = frame[-1].before & ~loop_gone & ~dead;
            gone = loop_gone | dead;
            if (again) {
                if (again != on) NOW(again)
                p = s->steps + p->to;
                break;
            }
            --frame;
            gone = frame->gone | dead;
            loop_gone = frame->other;
            NOW(frame->before & ~gone)
            break;
        }
        case OP_KILL:
            dead |= on;
            gone |= on;
            NOW(0)
            if ((active & ~dead) == 0) return 0;
            break;
        default:
            break;
        }
        /* What nothing runs is left out up to the end of the branch or loop. */
    }
    return active & ~dead;
}
