/* Runs the code of kernels on all processors (LGPL-2.1-or-later). See clc.h and run.h.
 *
 * 16 items go through the code together. One that is not in a branch or has left a loop keeps its
 * numbers until the others are done. At a barrier such a row of items stops, and goes on when all
 * others of its group are there too. */
#include "run.h"
#include <math.h>
#include <pthread.h>
#include <sched.h>
#include <stdatomic.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

#define LANES 16
#define ALL_LANES 0xFFFFu
#define THREADS 16
typedef float V __attribute__((vector_size(64)));
typedef int32_t VI __attribute__((vector_size(64)));
typedef uint32_t VU __attribute__((vector_size(64)));
typedef double VD __attribute__((vector_size(128)));
typedef int64_t VL __attribute__((vector_size(128)));

/* Operations that only this file knows. */
enum { RUN_STORE_WORD = CL_OPS, RUN_LOAD_WORD };

typedef struct {
    uint32_t op, dst, a, b, c;
    uint32_t to;                /* where IF, ELSE and ENDLOOP go on */
} Step;

struct ClRun {
    Step *steps;
    uint32_t *consts;
    int count, temps, const_count, uniforms, depth, waits, needs_local;
    int private_words;
    int first[5];               /* where constants, uniforms, inputs and private memory are, and the end */
};

typedef struct { uint32_t before, other, gone; } Frame;

/* 16 items, and where they are in the code. */
typedef struct {
    VI *all;
    Frame *frames, *frame;
    const Step *at;
    uint32_t on, gone, left;
} Row;

typedef struct {
    void *memory;
    size_t room;
    Row *rows;
    int row_room;
    uint32_t *local;
    size_t local_room;
} Worker;

static struct {
    const ClJob *now;
    int rows;                   /* for one group */
    int64_t parts;
    int parts_together;
    atomic_int fault;
    int made, open, busy;
    atomic_int turn;
    _Atomic uint32_t part;
    pthread_mutex_t lock;
    pthread_cond_t begin;
} pool = { .lock = PTHREAD_MUTEX_INITIALIZER, .begin = PTHREAD_COND_INITIALIZER };
static Worker workers[THREADS];

/* ---- 16 numbers ---- */

#define INLINE static inline __attribute__((always_inline))

INLINE V every(float x) { return (V){ x, x, x, x, x, x, x, x, x, x, x, x, x, x, x, x }; }
INLINE VI all(int32_t x) { return (VI){ x, x, x, x, x, x, x, x, x, x, x, x, x, x, x, x }; }
INLINE VD every_double(double x) { return (VD){ x, x, x, x, x, x, x, x, x, x, x, x, x, x, x, x }; }
INLINE VI pick(VI is, VI a, VI b) { return (is & a) | (~is & b); }
INLINE V pick_real(VI is, V a, V b) { return (V)pick(is, (VI)a, (VI)b); }
INLINE V to_float(VI x) { return __builtin_convertvector(x, V); }
INLINE VI to_int(V x) { return __builtin_convertvector(x, VI); }
INLINE VD to_double(V x) { return __builtin_convertvector(x, VD); }
INLINE V absolute(V x) { return (V)((VI)x & all(INT32_MAX)); }
INLINE V with_sign(V x, V sign) { return (V)((VI)x | ((VI)sign & all(INT32_MIN))); }

/* Numbers from 2^23 on have no parts. */
INLINE V truncated(V x) {
    VI small = absolute(x) < every(8388608.0f);
    return pick_real(small, with_sign(to_float(to_int(pick_real(small, x, every(0)))), x), x);
}
INLINE V lower(V x) {
    V t = truncated(x);
    return pick_real(t > x, t - every(1), t);
}
INLINE V upper(V x) {
    V t = truncated(x);
    return pick_real(t < x, with_sign(absolute(t + every(1)), x), t);
}
INLINE V nearest(V x) {
    V a = absolute(x);
    return pick_real(a < every(8388608.0f), with_sign((a + every(8388608.0f)) - every(8388608.0f), x), x);
}

static V square_root(V x) {
    for (int i = 0; i < LANES; i++) x[i] = __builtin_sqrtf(x[i]);
    return x;
}

/* The sine of x + quarter * pi / 2. */
static V sine(V x, int quarter) {
    VD wide = to_double(pick_real(absolute(x) < every(1e9f), x, every(0)));
    VI q = __builtin_convertvector(nearest(__builtin_convertvector(wide * every_double(0.63661977236758134), V)), VI);
    V r = __builtin_convertvector(wide - __builtin_convertvector(q, VD) * every_double(1.5707963267948966), V);
    q += all(quarter);
    V s = r * r;
    V sin = r + r * s * (every(-1.6666654611e-1f) + s * (every(8.3321608736e-3f) + s * every(-1.9515295891e-4f)));
    V cos = every(1.0f) - s * every(0.5f)
          + s * s * (every(4.166664568298827e-2f) + s * (every(-1.388731625493765e-3f) + s * every(2.443315711809948e-5f)));
    V out = pick_real((q & all(1)) != 0, cos, sin);
    out = (V)((VI)out ^ ((q & all(2)) << 30));
    return pick_real(absolute(x) < every(INFINITY), out, every(NAN));
}

/* 2 to the power of x, where the digits of a `float` would not be enough. */
static V power_of_two(VD x) {
    V rough = __builtin_convertvector(x, V);
    VI low = rough < every(-160.0f), high = rough > every(130.0f), none = rough != rough;
    VI out_of = low | high | none;
    VL wide = __builtin_convertvector(out_of, VL);
    x = (VD)(~wide & (VL)x);
    VI n = to_int(nearest(__builtin_convertvector(x, V)));
    VD f = x - __builtin_convertvector(n, VD);
    VD p = every_double(1.0) + f * (every_double(0.69314718055994531) + f * (every_double(0.24022650695910071)
         + f * (every_double(0.055504108664821580) + f * (every_double(0.0096181291076284772)
         + f * (every_double(0.0013333558146428443) + f * (every_double(1.5403530393381609e-4)
         + f * every_double(1.5252733804059840e-5)))))));
    VD scale = (VD)((__builtin_convertvector(n, VL) + 1023) << 52);
    V out = __builtin_convertvector(p * scale, V);
    out = pick_real(low, every(0), out);
    out = pick_real(high, every(INFINITY), out);
    return pick_real(none, rough, out);
}

/* Of a number that is larger than 0. */
static VD log_two(V x) {
    VI tiny = x < every(1.17549435e-38f);
    VI bits = (VI)pick_real(tiny, x * every(8388608.0f), x);
    VI e = (bits - all(0x3F3504F3)) >> 23;
    VD m = to_double((V)(bits - (e << 23))) - every_double(1.0);
    VD s = m / (every_double(2.0) + m), z = s * s;
    VD p = s * (every_double(2.8853900817779268) + z * (every_double(0.96179669392597560)
         + z * (every_double(0.57707801635558536) + z * (every_double(0.41219858311113240)
         + z * (every_double(0.32059889797532520) + z * every_double(0.27))))));
    return p + __builtin_convertvector(e + (tiny & all(-23)), VD);
}
static V logarithm(V x, double scale) {
    V out = __builtin_convertvector(log_two(pick_real((x > every(0)) & (x < every(INFINITY)), x, every(1))) * every_double(scale), V);
    out = pick_real(x == every(INFINITY), x, out);
    out = pick_real(x == every(0), every(-INFINITY), out);
    return pick_real((x < every(0)) | (x != x), every(NAN), out);
}
/* Of a number that is not negative. */
static V power(V x, V y) {
    VI plain = (x > every(0)) & (x < every(INFINITY));
    V r = power_of_two(to_double(y) * log_two(pick_real(plain, x, every(1))));
    V edge = pick_real((x == every(0)) == (y > every(0)), every(0), every(INFINITY));
    r = pick_real(plain, r, pick_real(x != x, x, edge));
    r = pick_real((x == every(1)) | (y == every(0)), every(1), r);
    return r;
}

static V arc_tangent(V x) {
    V a = absolute(x);
    VI large = a > every(2.414213562f), middle = (a > every(0.4142135624f)) & ~large;
    V z = pick_real(large, every(-1.0f) / pick_real(large, a, every(1)), pick_real(middle, (a - every(1.0f)) / (a + every(1.0f)), a));
    V s = z * z;
    V r = z + z * s * (every(-3.33329491539e-1f) + s * (every(1.99777106478e-1f)
        + s * (every(-1.38776856032e-1f) + s * every(8.05374449538e-2f))));
    r += pick_real(large, every(1.5707963268f), pick_real(middle, every(0.7853981634f), every(0)));
    return with_sign(r, x);
}
static V arc_tangent_two(V y, V x) {
    VI none = x == every(0), endless = (absolute(x) == every(INFINITY)) & (absolute(y) == every(INFINITY));
    V r = arc_tangent(pick_real(endless, with_sign(every(1), y), y)
                      / pick_real(endless, pick_real(x < every(0), every(-1), every(1)), pick_real(none, every(1), x)));
    r += pick_real(((VI)x & all(INT32_MIN)) != 0, with_sign(every(3.14159265359f), y), every(0));
    V up = pick_real(y == every(0), pick_real((VI)x < 0, with_sign(every(3.14159265359f), y), y), with_sign(every(1.5707963268f), y));
    return pick_real(none, up, r);
}
static V arc_sine(V x) { return arc_tangent_two(x, square_root((every(1) - x) * (every(1) + x))); }
static V arc_cosine(V x) { return arc_tangent_two(square_root((every(1) - x) * (every(1) + x)), x); }

static VI to_signed(V x) {
    VI fits = (x >= every(-2147483648.0f)) & (x < every(2147483648.0f));
    VI out = to_int(pick_real(fits, x, every(0)));
    out = pick(x >= every(2147483648.0f), all(INT32_MAX), out);
    return pick(x < every(-2147483648.0f), all(INT32_MIN), out);
}
static VI to_unsigned(V x) {
    VI upper_half = x >= every(2147483648.0f);
    VI out = to_signed(pick_real(upper_half, x - every(2147483648.0f), x)) ^ (upper_half & all(INT32_MIN));
    out = pick(x >= every(4294967296.0f), all(-1), out);
    return pick(x > every(0), out, all(0));
}

static uint32_t half_to_float(uint32_t h) {
    uint32_t sign = (h & 0x8000) << 16, e = h >> 10 & 31, m = h & 1023;
    if (e == 31) return sign | 0x7F800000 | m << 13;
    if (e) return sign | (e + 112) << 23 | m << 13;
    if (!m) return sign;
    e = 113;
    while (!(m & 1024)) { m <<= 1; e--; }
    return sign | e << 23 | (m & 1023) << 13;
}
static uint32_t float_to_half(uint32_t f) {
    uint32_t sign = f >> 16 & 0x8000, x = f & 0x7FFFFFFF;
    if (x > 0x7F800000) return sign | 0x7E00;
    if (x >= 0x47800000) return sign | 0x7C00;
    uint32_t m, shift, out;
    if (x < 0x38800000) {
        if (x < 0x33000000) return sign;
        shift = 126 - (x >> 23);
        m = (x & 0x7FFFFF) | 0x800000;
        out = m >> shift;
    } else {
        shift = 13;
        m = x - 0x38000000;
        out = m >> 13;
    }
    uint32_t rest = m & ((1u << shift) - 1), middle = 1u << (shift - 1);
    if (rest > middle || (rest == middle && (out & 1))) out++;
    return sign | out;
}

/* ---- The code ---- */

ClRun *cl_run_make(const Clc *o, const ClKernel *k) {
    ClRun *s = calloc(1, sizeof *s);
    if (!s) return NULL;
    s->temps = k->temps;
    s->const_count = o->const_count;
    s->uniforms = k->uniforms;
    s->waits = k->waits;
    s->needs_local = k->needs_local;
    s->private_words = (k->private_size + 3) / 4;
    s->steps = calloc((size_t)k->count + 1, sizeof(Step));
    s->consts = malloc((size_t)(o->const_count + 1) * 4);
    int *open = malloc((size_t)(k->count + 1) * sizeof(int)), depth = 0;
    /* Only the constants that this kernel uses. */
    uint32_t *place = calloc((size_t)o->const_count + 1, 4);
    if (!s->steps || !s->consts || !open || !place) { free(open); free(place); cl_run_free(s); return NULL; }
    int used = 0;
    for (int i = 0; i < k->count; i++) {
        const ClIns *p = &k->code[i];
        uint32_t v[3] = { p->a, p->op == CL_LOAD ? OF_TEMP : p->b, p->op >= CL_LOAD ? OF_TEMP : p->c };
        for (int n = 0; n < 3; n++) if (KIND_OF(v[n]) == OF_CONST) {
            /* The second half of a longer number too. */
            place[INDEX_OF(v[n])] = 1;
            if (INDEX_OF(v[n]) + 1 < (uint32_t)o->const_count) place[INDEX_OF(v[n]) + 1] = 1;
        }
    }
    for (int i = 0; i < o->const_count; i++) if (place[i]) { s->consts[used] = o->consts[i]; place[i] = (uint32_t)used++; }
    s->const_count = used;
    s->first[0] = s->temps;
    s->first[1] = s->first[0] + used;
    s->first[2] = s->first[1] + s->uniforms;
    s->first[3] = s->first[2] + INPUTS;
    s->first[4] = s->first[3] + s->private_words;
    #define PLACE(x) (KIND_OF(x) == OF_TEMP ? INDEX_OF(x) : KIND_OF(x) == OF_CONST ? (uint32_t)s->first[0] + place[INDEX_OF(x)] \
                      : (uint32_t)s->first[KIND_OF(x) == OF_UNIFORM ? 1 : 2] + INDEX_OF(x))
    s->count = k->count;
    for (int i = 0; i < k->count; i++) {
        ClIns p = k->code[i];
        Step *t = &s->steps[i];
        *t = (Step){ .op = p.op, .dst = p.dst, .a = PLACE(p.a), .b = p.op == CL_LOAD ? p.b : PLACE(p.b), .c = p.op >= CL_LOAD ? p.c : PLACE(p.c) };
        if (p.op == CL_LOAD || p.op == CL_STORE) {
            uint32_t at = p.op == CL_LOAD ? p.b : p.dst;
            int is_word = (p.c & AS_WHAT) == AS_WORD;
            /* Private memory at a place that is known is like a temporary. */
            if (is_word && (p.c & WHERE) == IN_PRIVATE && KIND_OF(p.a) == OF_CONST) {
                at += o->consts[INDEX_OF(p.a)];
                if (at % 4 == 0 && at / 4 < (uint32_t)s->private_words) {
                    at = at / 4 + (uint32_t)s->first[3];
                    if (p.op == CL_LOAD) { t->op = CL_MOV; t->a = at; }
                    else { t->op = CL_MOV; t->dst = at; t->a = t->b; }
                }
            } else if (is_word && (p.c & WHERE) == IN_GLOBAL) {
                t->op = p.op == CL_LOAD ? RUN_LOAD_WORD : RUN_STORE_WORD;
            }
        } else if (p.op == CL_IF || p.op == CL_LOOP) {
            open[depth++] = i;
            if (depth > s->depth) s->depth = depth;
        } else if (p.op == CL_ELSE) {
            s->steps[open[depth - 1]].to = (uint32_t)i;
            open[depth - 1] = i;
        } else if (p.op == CL_ENDIF) {
            s->steps[open[--depth]].to = (uint32_t)i;
        } else if (p.op == CL_ENDLOOP) {
            t->to = (uint32_t)open[--depth];
        }
    }
    #undef PLACE
    free(open);
    free(place);
    return s;
}

void cl_run_free(ClRun *s) {
    if (!s) return;
    free(s->steps);
    free(s->consts);
    free(s);
}

INLINE VI spread(uint32_t bits) {
    const VI bit = { 1, 2, 4, 8, 16, 32, 64, 128, 256, 512, 1024, 2048, 4096, 8192, 16384, 32768 };
    return (all((int32_t)bits) & bit) != 0;
}
static uint32_t set_bits(VI x) {
    uint32_t out = 0;
    for (int i = 0; i < LANES; i++) out |= (uint32_t)(x[i] != 0) << i;
    return out;
}

INLINE uint32_t read_as(const uint8_t *p, uint32_t as) {
    uint32_t x;
    uint16_t h;
    switch (as) {
    case AS_S8: return (uint32_t)(int32_t)(int8_t)*p;
    case AS_U8: return *p;
    case AS_S16: memcpy(&h, p, 2); return (uint32_t)(int32_t)(int16_t)h;
    case AS_U16: memcpy(&h, p, 2); return h;
    default: memcpy(&x, p, 4); return x;
    }
}
INLINE void write_as(uint8_t *p, uint32_t as, uint32_t x) {
    uint16_t h = (uint16_t)x;
    if (as == AS_WORD) memcpy(p, &x, 4);
    else if (as == AS_S8 || as == AS_U8) *p = (uint8_t)x;
    else memcpy(p, &h, 2);
}
static uint32_t size_as(uint32_t as) { return as == AS_WORD ? 4 : as == AS_S8 || as == AS_U8 ? 1 : 2; }

static uint32_t private_read(const VI *memory, uint32_t at, int lane, uint32_t as) {
    uint8_t part[4];
    if (as == AS_WORD && at % 4 == 0) return (uint32_t)memory[at / 4][lane];
    for (uint32_t i = 0; i < size_as(as); i++) part[i] = ((const uint8_t *)&memory[(at + i) / 4])[lane * 4 + (int)((at + i) % 4)];
    return read_as(part, as);
}
static void private_write(VI *memory, uint32_t at, int lane, uint32_t as, uint32_t x) {
    uint8_t part[4];
    if (as == AS_WORD && at % 4 == 0) { memory[at / 4][lane] = (int32_t)x; return; }
    write_as(part, as, x);
    for (uint32_t i = 0; i < size_as(as); i++) ((uint8_t *)&memory[(at + i) / 4])[lane * 4 + (int)((at + i) % 4)] = part[i];
}

static uint32_t atomic_(uint32_t *p, uint32_t op, uint32_t b, uint32_t new) {
    uint32_t old, x;
    switch (op) {
    case AT_ADD: return __atomic_fetch_add(p, b, __ATOMIC_RELAXED);
    case AT_XCHG: return __atomic_exchange_n(p, b, __ATOMIC_RELAXED);
    case AT_AND: return __atomic_fetch_and(p, b, __ATOMIC_RELAXED);
    case AT_OR: return __atomic_fetch_or(p, b, __ATOMIC_RELAXED);
    case AT_XOR: return __atomic_fetch_xor(p, b, __ATOMIC_RELAXED);
    case AT_CAS: __atomic_compare_exchange_n(p, &b, new, 0, __ATOMIC_RELAXED, __ATOMIC_RELAXED); return b;
    }
    old = __atomic_load_n(p, __ATOMIC_RELAXED);
    do {
        x = op == AT_MIN_S ? ((int32_t)old < (int32_t)b ? old : b) : op == AT_MAX_S ? ((int32_t)old > (int32_t)b ? old : b)
          : op == AT_MIN_U ? (old < b ? old : b) : (old > b ? old : b);
    } while (!__atomic_compare_exchange_n(p, &old, x, 0, __ATOMIC_RELAXED, __ATOMIC_RELAXED));
    return old;
}

static uint64_t high_of(uint64_t a, uint64_t b) {
    uint64_t x = (a & UINT32_MAX) * (b & UINT32_MAX), y = (a >> 32) * (b & UINT32_MAX) + (x >> 32);
    uint64_t z = (a & UINT32_MAX) * (b >> 32) + (y & UINT32_MAX);
    return (a >> 32) * (b >> 32) + (y >> 32) + (z >> 32);
}

static uint64_t long_of(uint32_t op, uint64_t a, uint64_t b) {
    int64_t s = (int64_t)a, t = (int64_t)b;
    switch (op) {
    case CL_LADD: return a + b;
    case CL_LSUB: return a - b;
    case CL_LMUL: return a * b;
    case CL_LDIV_S: return !b ? 0 : t == -1 ? 0 - a : (uint64_t)(s / t);
    case CL_LDIV_U: return b ? a / b : 0;
    case CL_LREM_S: return !b || t == -1 ? 0 : (uint64_t)(s % t);
    case CL_LREM_U: return b ? a % b : 0;
    case CL_LSHL: return a << (b & 63);
    case CL_LSHR_S: return (uint64_t)(s >> (b & 63));
    case CL_LSHR_U: return a >> (b & 63);
    case CL_LMULHI_U: return high_of(a, b);
    default: return high_of(a, b) - (s < 0 ? b : 0) - (t < 0 ? a : 0);
    }
}

static int64_t signed_of(float x) { return x != x ? 0 : x >= 9223372036854775808.0f ? INT64_MAX : x < -9223372036854775808.0f ? INT64_MIN : (int64_t)x; }
static uint64_t unsigned_of(float x) {
    if (!(x > 0)) return 0;
    if (x >= 18446744073709551616.0f) return UINT64_MAX;
    return x >= 9223372036854775808.0f ? (uint64_t)(int64_t)(x - 9223372036854775808.0f) | 1ull << 63 : (uint64_t)(int64_t)x;
}

/* Runs until the end, which gives 0, or a barrier. */
static int run(const ClRun *s, Row *row, const ClJob *job, uint32_t *local) {
    VI *r = row->all, *private_ = r + s->first[3];
    uint8_t *memory = job->memory;
    uint32_t size = job->size, local_size = job->local_size, private_size = (uint32_t)s->private_words * 4;
    Frame *frame = row->frame;
    /* `on` runs now; `gone` has left this turn of the loop, `left` the loop itself. */
    uint32_t on = row->on, gone = row->gone, left = row->left, fault = 0;
    VI mask = spread(on);
    const Step *p = row->at, *end = s->steps + s->count;
    #define A r[p->a]
    #define B r[p->b]
    #define C r[p->c]
    #define FA ((V)A)
    #define FB ((V)B)
    #define FC ((V)C)
    #define UA ((VU)A)
    #define UB ((VU)B)
    #define PUT(x) { VI result_ = (VI)(x); r[p->dst] = on == ALL_LANES ? result_ : pick(mask, result_, r[p->dst]); break; }
    #define EACH(x) { VI out_; for (int i = 0; i < LANES; i++) out_[i] = (int32_t)(x); PUT(out_) }
    #define NOW(x) { on = (x); mask = spread(on); }
    #define TRUTH(x) ((VI)(x) & all(1))
    for (; p < end; p++) {
        switch (p->op) {
        case CL_MOV: PUT(A)
        case CL_FADD: PUT(FA + FB)
        case CL_FSUB: PUT(FA - FB)
        case CL_FMUL: PUT(FA * FB)
        case CL_FDIV: PUT(FA / FB)
        case CL_FMAD: PUT(FA * FB + FC)
        case CL_FMIN: PUT(pick((FB < FA) | (FA != FA), B, A))
        case CL_FMAX: PUT(pick((FA < FB) | (FA != FA), B, A))
        case CL_FLOOR: PUT(lower(FA))
        case CL_CEIL: PUT(upper(FA))
        case CL_TRUNC: PUT(truncated(FA))
        case CL_RINT: PUT(nearest(FA))
        case CL_SQRT: PUT(square_root(FA))
        case CL_RSQRT: PUT(every(1.0f) / square_root(FA))
        case CL_SIN: PUT(sine(FA, 0))
        case CL_COS: PUT(sine(FA, 1))
        case CL_TAN: PUT(sine(FA, 0) / sine(FA, 1))
        case CL_ASIN: PUT(arc_sine(FA))
        case CL_ACOS: PUT(arc_cosine(FA))
        case CL_ATAN: PUT(arc_tangent(FA))
        case CL_ATAN2: PUT(arc_tangent_two(FA, FB))
        case CL_POW: PUT(power(FA, FB))
        case CL_EXP: PUT(power_of_two(to_double(FA) * every_double(1.4426950408889634)))
        case CL_LOG: PUT(logarithm(FA, 0.69314718055994531))
        case CL_EXP2: PUT(power_of_two(to_double(FA)))
        case CL_LOG2: PUT(logarithm(FA, 1))
        case CL_FMOD: { V a = FA, b = FB; for (int i = 0; i < LANES; i++) a[i] = fmodf(a[i], b[i]); PUT(a) }
        case CL_FLT: PUT(TRUTH(FA < FB))
        case CL_FLE: PUT(TRUTH(FA <= FB))
        case CL_FEQ: PUT(TRUTH(FA == FB))
        case CL_FNE: PUT(TRUTH(FA != FB))
        case CL_ADD: PUT(UA + UB)
        case CL_SUB: PUT(UA - UB)
        case CL_MUL: PUT(UA * UB)
        case CL_MULHI_S: { VI a = A, b = B; EACH((int64_t)a[i] * b[i] >> 32) }
        case CL_MULHI_U: { VU a = UA, b = UB; EACH((uint64_t)a[i] * b[i] >> 32) }
        case CL_DIV_S: { VI a = A, b = B; EACH(!b[i] ? 0 : b[i] == -1 ? 0u - (uint32_t)a[i] : (uint32_t)(a[i] / b[i])) }
        case CL_DIV_U: { VU a = UA, b = UB; EACH(b[i] ? a[i] / b[i] : 0) }
        case CL_REM_S: { VI a = A, b = B; EACH(!b[i] || b[i] == -1 ? 0 : a[i] % b[i]) }
        case CL_REM_U: { VU a = UA, b = UB; EACH(b[i] ? a[i] % b[i] : 0) }
        case CL_AND: PUT(A & B)
        case CL_OR: PUT(A | B)
        case CL_XOR: PUT(A ^ B)
        case CL_SHL: PUT(UA << (UB & 31))
        case CL_SHR_S: PUT(A >> (B & 31))
        case CL_SHR_U: PUT(UA >> (UB & 31))
        case CL_LT_S: PUT(TRUTH(A < B))
        case CL_LE_S: PUT(TRUTH(A <= B))
        case CL_LT_U: PUT(TRUTH(UA < UB))
        case CL_LE_U: PUT(TRUTH(UA <= UB))
        case CL_EQ: PUT(TRUTH(A == B))
        case CL_NE: PUT(TRUTH(A != B))
        case CL_MIN_S: PUT(pick(A < B, A, B))
        case CL_MAX_S: PUT(pick(A > B, A, B))
        case CL_MIN_U: PUT(pick(UA < UB, A, B))
        case CL_MAX_U: PUT(pick(UA > UB, A, B))
        case CL_SEL: PUT(pick(A != 0, B, C))
        case CL_CLZ: { VU a = UA; EACH(a[i] ? __builtin_clz(a[i]) : 32) }
        case CL_POPCOUNT: {
            VU x = UA;
            x -= x >> 1 & 0x55555555;
            x = (x & 0x33333333) + (x >> 2 & 0x33333333);
            x = (x + (x >> 4)) & 0x0F0F0F0F;
            PUT((x * 0x01010101) >> 24)
        }
        case CL_SX8: PUT((A << 24) >> 24)
        case CL_ZX8: PUT(A & 0xFF)
        case CL_SX16: PUT((A << 16) >> 16)
        case CL_ZX16: PUT(A & 0xFFFF)
        case CL_F2S: PUT(to_signed(FA))
        case CL_F2U: PUT(to_unsigned(FA))
        case CL_S2F: PUT(to_float(A))
        case CL_U2F: PUT(__builtin_convertvector(UA, V))
        case CL_H2F: { VU a = UA; EACH(half_to_float(a[i])) }
        case CL_F2H: { VU a = UA; EACH(float_to_half(a[i])) }

        /* ---- 64 bits ---- */
        case CL_LADD: case CL_LSUB: {
            VU a = UA, b = UB, x = r[p->a + 1], y = r[p->b + 1], low, high;
            if (p->op == CL_LADD) { low = a + b; high = x + y - (VU)(low < a); }
            else { low = a - b; high = x - y + (VU)(a < b); }
            r[p->dst] = pick(mask, (VI)low, r[p->dst]);
            r[p->dst + 1] = pick(mask, (VI)high, r[p->dst + 1]);
            break;
        }
        case CL_LMUL: case CL_LDIV_S: case CL_LDIV_U: case CL_LREM_S: case CL_LREM_U: case CL_LMULHI_S: case CL_LMULHI_U:
        case CL_LSHL: case CL_LSHR_S: case CL_LSHR_U: {
            int shifts = p->op >= CL_LSHL && p->op <= CL_LSHR_U;
            VU a = UA, b = UB, x = r[p->a + 1], y = shifts ? b : (VU)r[p->b + 1];
            for (int i = 0; i < LANES; i++) {
                uint64_t v = long_of(p->op, a[i] | (uint64_t)x[i] << 32, shifts ? b[i] : b[i] | (uint64_t)y[i] << 32);
                a[i] = (uint32_t)v;
                x[i] = (uint32_t)(v >> 32);
            }
            r[p->dst] = pick(mask, (VI)a, r[p->dst]);
            r[p->dst + 1] = pick(mask, (VI)x, r[p->dst + 1]);
            break;
        }
        case CL_LLT_S: case CL_LLT_U: {
            VI x = r[p->a + 1], y = r[p->b + 1];
            VI less = p->op == CL_LLT_S ? x < y : (VU)x < (VU)y;
            PUT(TRUTH(less | ((x == y) & (UA < UB))))
        }
        case CL_S2F64: case CL_U2F64: {
            VU a = UA, x = r[p->a + 1];
            V out;
            for (int i = 0; i < LANES; i++) {
                uint64_t v = a[i] | (uint64_t)x[i] << 32;
                out[i] = p->op == CL_S2F64 ? (float)(int64_t)v : (float)v;
            }
            PUT(out)
        }
        case CL_F2S64: case CL_F2U64: {
            V a = FA;
            VU low, high;
            for (int i = 0; i < LANES; i++) {
                uint64_t v = p->op == CL_F2S64 ? (uint64_t)signed_of(a[i]) : unsigned_of(a[i]);
                low[i] = (uint32_t)v;
                high[i] = (uint32_t)(v >> 32);
            }
            r[p->dst] = pick(mask, (VI)low, r[p->dst]);
            r[p->dst + 1] = pick(mask, (VI)high, r[p->dst + 1]);
            break;
        }

        /* ---- Memory ---- */
        case RUN_LOAD_WORD: {
            VU at = UA + p->b;
            VI out = all(0);
            uint32_t most = size - 4;
            if (on == ALL_LANES && at[0] <= size - 64 && !set_bits((VI)(at != at[0] + (VU){ 0, 4, 8, 12, 16, 20, 24, 28, 32, 36, 40, 44, 48, 52, 56, 60 }))) {
                memcpy(&out, memory + at[0], 64);
                r[p->dst] = out;
                break;
            }
            for (uint32_t rest = on; rest; rest &= rest - 1) {
                int i = __builtin_ctz(rest);
                uint32_t x = at[i];
                if (x > most) { fault = 1; continue; }
                memcpy(&x, memory + x, 4);
                out[i] = (int32_t)x;
            }
            PUT(out)
        }
        case RUN_STORE_WORD: {
            VU at = UA + p->dst, value = UB;
            uint32_t most = size - 4;
            for (uint32_t rest = on; rest; rest &= rest - 1) {
                int i = __builtin_ctz(rest);
                uint32_t x = at[i], v = value[i];
                if (x > most) { fault = 1; continue; }
                memcpy(memory + x, &v, 4);
            }
            break;
        }
        case CL_LOAD: {
            VU at = UA + p->b;
            VI out = all(0);
            uint32_t where = p->c & WHERE, as = p->c & AS_WHAT, bytes = size_as(as);
            uint32_t room = where == IN_GLOBAL ? size : where == IN_LOCAL ? local_size : private_size;
            const uint8_t *from = where == IN_GLOBAL ? memory : (const uint8_t *)local;
            for (uint32_t rest = on; rest; rest &= rest - 1) {
                int i = __builtin_ctz(rest);
                uint32_t x = at[i];
                if (room < bytes || x > room - bytes) { fault = 1; continue; }
                out[i] = (int32_t)(where == IN_PRIVATE ? private_read(private_, x, i, as) : read_as(from + x, as));
            }
            PUT(out)
        }
        case CL_STORE: {
            VU at = UA + p->dst, value = UB;
            uint32_t where = p->c & WHERE, as = p->c & AS_WHAT, bytes = size_as(as);
            uint32_t room = where == IN_GLOBAL ? size : where == IN_LOCAL ? local_size : private_size;
            uint8_t *to = where == IN_GLOBAL ? memory : (uint8_t *)local;
            for (uint32_t rest = on; rest; rest &= rest - 1) {
                int i = __builtin_ctz(rest);
                uint32_t x = at[i];
                if (room < bytes || x > room - bytes) { fault = 1; continue; }
                if (where == IN_PRIVATE) private_write(private_, x, i, as, value[i]);
                else write_as(to + x, as, value[i]);
            }
            break;
        }
        case CL_ATOMIC: {
            VU at = UA, value = UB, new = p->c >> AT_SHIFT == AT_CAS ? (VU)r[p->b + 1] : value;
            VI out = all(0);
            uint32_t is_local = (p->c & WHERE) == IN_LOCAL, room = is_local ? local_size : size;
            uint8_t *in = is_local ? (uint8_t *)local : memory;
            for (uint32_t rest = on; rest; rest &= rest - 1) {
                int i = __builtin_ctz(rest);
                uint32_t x = at[i];
                if (room < 4 || x > room - 4 || x % 4) { fault = 1; continue; }
                out[i] = (int32_t)atomic_((uint32_t *)(void *)(in + x), p->c >> AT_SHIFT, value[i], new[i]);
            }
            PUT(out)
        }

        /* ---- Ways ---- */
        case CL_IF: {
            uint32_t yes = on & set_bits(A);
            *frame++ = (Frame){ on, on & ~yes, 0 };
            if (yes != on) NOW(yes)
            if (!yes) {
                p = s->steps + p->to;
                if (p->op == CL_ELSE) { NOW(frame[-1].other) }
                else p--;
            }
            break;
        }
        case CL_ELSE:
            NOW(frame[-1].other & ~gone)
            if (!on) p = s->steps + p->to - 1;
            break;
        case CL_ENDIF: {
            uint32_t back = (--frame)->before & ~gone;
            if (back != on) NOW(back)
            break;
        }
        case CL_LOOP:
            *frame++ = (Frame){ on, left, gone };
            left = 0;
            break;
        case CL_BREAK:
            left |= on;
            gone |= on;
            NOW(0)
            break;
        case CL_CONTINUE:
            gone |= on;
            NOW(0)
            break;
        case CL_ENDLOOP: {
            uint32_t again = frame[-1].before & ~left;
            gone = left;
            if (again) {
                if (again != on) NOW(again)
                p = s->steps + p->to;
                break;
            }
            --frame;
            gone = frame->gone;
            left = frame->other;
            NOW(frame->before & ~gone)
            break;
        }
        case CL_BARRIER:
            if (!on) break;
            row->at = p + 1;
            row->frame = frame;
            row->on = on;
            row->gone = gone;
            row->left = left;
            if (fault) atomic_store(&pool.fault, 1);
            return 1;
        default:
            break;
        }
    }
    if (fault) atomic_store(&pool.fault, 1);
    return 0;
}

static int make_rows(Worker *w, const ClJob *job, int count) {
    const ClRun *s = job->code;
    size_t each = (size_t)(s->first[4] + 1) * sizeof(VI) + (size_t)(s->depth + 1) * sizeof(Frame);
    each = (each + 63) & ~(size_t)63;
    size_t need = each * (size_t)count + 64;
    if (need > w->room) {
        free(w->memory);
        w->memory = malloc(need);
        w->room = w->memory ? need : 0;
        if (!w->memory) return 0;
    }
    if (count > w->row_room) {
        free(w->rows);
        w->rows = malloc((size_t)count * sizeof(Row));
        w->row_room = w->rows ? count : 0;
        if (!w->rows) return 0;
    }
    if (job->local_size > w->local_room) {
        free(w->local);
        w->local = malloc(job->local_size + 16);
        w->local_room = w->local ? job->local_size : 0;
        if (!w->local) return 0;
    }
    uint8_t *at = (uint8_t *)(((uintptr_t)w->memory + 63) & ~(uintptr_t)63);
    for (int i = 0; i < count; i++, at += each) {
        Row *row = &w->rows[i];
        row->all = (VI *)(void *)at;
        row->frames = (Frame *)(void *)(at + (size_t)(s->first[4] + 1) * sizeof(VI));
        for (int k = 0; k < s->const_count; k++) row->all[s->first[0] + k] = all((int32_t)s->consts[k]);
        for (int k = 0; k < s->uniforms; k++) row->all[s->first[1] + k] = all((int32_t)job->uniforms[k]);
        /* Private variables begin with 0 and not with what another program left. */
        memset(row->all, 0, (size_t)s->temps * sizeof(VI));
        memset(row->all + s->first[3], 0, (size_t)s->private_words * sizeof(VI));
    }
    return 1;
}

static void begin(const ClRun *s, Row *row, uint32_t on) {
    row->at = s->steps;
    row->frame = row->frames;
    row->on = on;
    row->gone = row->left = 0;
}

static void where_is(const ClJob *job, VI *in, int lane, const uint32_t *group, const uint32_t *local) {
    for (int d = 0; d < 3; d++) {
        in[I_GLOBAL + d][lane] = (int32_t)(job->offset[d] + group[d] * (uint32_t)job->local[d] + local[d]);
        in[I_LOCAL + d][lane] = (int32_t)local[d];
        in[I_GROUP + d][lane] = (int32_t)group[d];
    }
}

/* Where each group stands alone. */
static void run_group(const ClJob *job, Worker *w, uint64_t number) {
    const ClRun *s = job->code;
    uint32_t group[3] = { (uint32_t)(number % (uint32_t)job->groups[0]) };
    number /= (uint32_t)job->groups[0];
    group[1] = (uint32_t)(number % (uint32_t)job->groups[1]);
    group[2] = (uint32_t)(number / (uint32_t)job->groups[1]);
    int items = job->local[0] * job->local[1] * job->local[2], rows = (items + LANES - 1) / LANES;
    if (job->local_size) memset(w->local, 0, job->local_size);
    uint32_t local[3] = { 0, 0, 0 };
    for (int i = 0; i < items; i++) {
        where_is(job, w->rows[i / LANES].all + s->first[2], i % LANES, group, local);
        if (++local[0] == (uint32_t)job->local[0]) {
            local[0] = 0;
            if (++local[1] == (uint32_t)job->local[1]) { local[1] = 0; local[2]++; }
        }
    }
    for (int i = 0; i < rows; i++) begin(s, &w->rows[i], i == rows - 1 && items % LANES ? (1u << items % LANES) - 1 : ALL_LANES);
    int waiting;
    do {
        waiting = 0;
        for (int i = 0; i < rows; i++) {
            Row *row = &w->rows[i];
            if (!row->at) continue;
            if (run(s, row, job, w->local)) waiting = 1;
            else row->at = NULL;
        }
    } while (waiting);
}

/* Items that need nothing from each other: a line of them. */
static void run_line(const ClJob *job, Worker *w, uint64_t number) {
    const ClRun *s = job->code;
    uint32_t size[3], at[3];
    for (int d = 0; d < 3; d++) size[d] = (uint32_t)(job->groups[d] * job->local[d]);
    uint32_t parts = (size[0] + LANES - 1) / LANES;
    at[0] = (uint32_t)(number % parts) * LANES;
    number /= parts;
    at[1] = (uint32_t)(number % size[1]);
    at[2] = (uint32_t)(number / size[1]);
    uint32_t count = size[0] - at[0] < LANES ? size[0] - at[0] : LANES;
    Row *row = &w->rows[0];
    for (uint32_t i = 0; i < count; i++, at[0]++) {
        uint32_t group[3], local[3];
        for (int d = 0; d < 3; d++) { group[d] = at[d] / (uint32_t)job->local[d]; local[d] = at[d] % (uint32_t)job->local[d]; }
        where_is(job, row->all + s->first[2], (int)i, group, local);
    }
    begin(s, row, count == LANES ? ALL_LANES : (1u << count) - 1);
    run(s, row, job, w->local);
}

static int stands_alone(const ClRun *s) { return s->waits || s->needs_local; }

static void work(int number) {
    const ClJob *job = pool.now;
    Worker *w = &workers[number];
    int64_t part;
    int ready = 0;
    while ((part = (int64_t)atomic_fetch_add(&pool.part, 1) * pool.parts_together) < pool.parts) {
        if (!ready && !make_rows(w, job, pool.rows)) { atomic_store(&pool.fault, -1); return; }
        ready = 1;
        for (int64_t i = part; i < part + pool.parts_together && i < pool.parts; i++) {
            if (stands_alone(job->code)) run_group(job, w, (uint64_t)i);
            else run_line(job, w, (uint64_t)i);
        }
    }
}

/* ---- Threads ---- */

static int64_t milliseconds(void) {
    struct timespec now;
    clock_gettime(CLOCK_MONOTONIC, &now);
    return (int64_t)now.tv_sec * 1000 + now.tv_nsec / 1000000;
}

static void *wait_for_work(void *number) {
    int turn = 0;
    for (;;) {
        /* The next kernel often comes at once, and a thread that sleeps wakes up late. */
        for (int64_t end = milliseconds() + 4; atomic_load(&pool.turn) == turn && milliseconds() < end;) sched_yield();
        pthread_mutex_lock(&pool.lock);
        while (atomic_load(&pool.turn) == turn) pthread_cond_wait(&pool.begin, &pool.lock);
        turn = atomic_load(&pool.turn);
        int helps = pool.open;
        pool.busy += helps;
        pthread_mutex_unlock(&pool.lock);
        if (!helps) continue;
        work((int)(intptr_t)number);
        pthread_mutex_lock(&pool.lock);
        pool.busy--;
        pthread_mutex_unlock(&pool.lock);
    }
    return NULL;
}

int cl_run_threads(void) {
    if (pool.made) return pool.made;
    long count = sysconf(_SC_NPROCESSORS_ONLN);
    if (count > THREADS) count = THREADS;
    pool.made = 1;
    for (int i = 1; i < count; i++) {
        pthread_t thread;
        if (pthread_create(&thread, NULL, wait_for_work, (void *)(intptr_t)i)) break;
        pthread_detach(thread);
        pool.made = i + 1;
    }
    return pool.made;
}

int cl_run(const ClJob *job) {
    const ClRun *s = job->code;
    int64_t items = 1, groups = 1, each = 1;
    for (int d = 0; d < 3; d++) {
        items *= (int64_t)job->groups[d] * job->local[d];
        groups *= job->groups[d];
        each *= job->local[d];
    }
    if (!items) return 0;
    if (stands_alone(s)) {
        pool.rows = (int)((each + LANES - 1) / LANES);
        pool.parts = groups;
        pool.parts_together = each >= 64 ? 1 : (int)(64 / each);
    } else {
        pool.rows = 1;
        pool.parts = (int64_t)((job->groups[0] * (int64_t)job->local[0] + LANES - 1) / LANES) * job->groups[1] * job->local[1] * job->groups[2] * job->local[2];
        pool.parts_together = 4;
    }
    while (pool.parts / pool.parts_together > 1 << 30) pool.parts_together *= 2;
    pool.now = job;
    atomic_store(&pool.fault, 0);
    atomic_store(&pool.part, 0);
    if (cl_run_threads() == 1 || items * s->count < 20000) {
        work(0);
    } else {
        pthread_mutex_lock(&pool.lock);
        pool.open = 1;
        atomic_fetch_add(&pool.turn, 1);
        pthread_cond_broadcast(&pool.begin);
        pthread_mutex_unlock(&pool.lock);
        work(0);
        pthread_mutex_lock(&pool.lock);
        pool.open = 0;
        while (pool.busy) {
            pthread_mutex_unlock(&pool.lock);
            sched_yield();
            pthread_mutex_lock(&pool.lock);
        }
        pthread_mutex_unlock(&pool.lock);
    }
    return atomic_load(&pool.fault);
}
