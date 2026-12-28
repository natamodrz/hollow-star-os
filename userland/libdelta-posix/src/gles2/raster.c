/* Draws for OpenGL ES 2.0 with the processor (LGPL-2.1-or-later).
 *
 * The corners go through the vertex shader, triangles are cut and made ready here, and then all threads
 * go through them, each in its own rows of the picture, so that the order stays right everywhere. */
#include "state.h"
#include <math.h>
#include <pthread.h>
#include <sched.h>
#include <stdatomic.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

#define THREADS 8
#define BAND 16                 /* rows that one thread draws at once */
#define MOST_SHAPES 2048
#define ONE 256                 /* parts of a pixel */
#define NUMBERS (MOST_VARYINGS + 8)

/* A corner on the picture: x, y, depth, 1 / w, and the varyings. */
typedef struct { float x, y, z, inverse; const float *more; } Corner;

typedef struct {
    int left, right, low, high; /* pixels, the last ones too */
    int64_t edge[3];            /* at the middle of the pixel (left, low) */
    int64_t across[3], down[3];
    int is_square, front;
    float z[3], inverse[3];     /* at that pixel, and what each pixel to the right and down adds */
    float spot[4];              /* gl_PointCoord there, and what each pixel adds */
    int more;                   /* varyings in `planes` */
} Shape;

typedef struct {
    const Surface *surface;
    int mips, last;
} Picture;

static struct {
    Program *program;
    const Target *target;
    Picture pictures[MOST_SAMPLERS];
    Shape *shapes;
    float *planes;              /* 3 for each varying */
    int count, varyings;
    int clip[4];
    int plain;                  /* no blending, and all colors are written */
    int tests, writes_depth, writes_color;
    int threads;
    const float *flat;          /* varyings of the first corner */
    /* The threads that help. Each takes the next band that nobody has; one that still sleeps is not
     * waited for. */
    int made, open, busy;
    atomic_int turn, band;
    pthread_mutex_t lock;
    pthread_cond_t begin;
} job = { .lock = PTHREAD_MUTEX_INITIALIZER, .begin = PTHREAD_COND_INITIALIZER };

/* ---- Textures ---- */

static inline int wrapped(int i, int size, GLenum how) {
    if (how == GL_CLAMP_TO_EDGE) return i < 0 ? 0 : i >= size ? size - 1 : i;
    if (how == GL_REPEAT) {
        if ((size & (size - 1)) == 0) return i & (size - 1);
        i %= size;
        return i < 0 ? i + size : i;
    }
    int both = 2 * size;
    i %= both;
    if (i < 0) i += both;
    return i < size ? i : both - 1 - i;
}

static inline float limited(float x) { return x > -1e6f && x < 1e6f ? x : 0; }

static inline uint32_t mixed(uint32_t a, uint32_t b, uint32_t part) {
    uint32_t rest = 256 - part;
    uint32_t red_blue = ((a & 0xFF00FF) * rest + (b & 0xFF00FF) * part + 0x800080) >> 8;
    uint32_t others = ((a >> 8 & 0xFF00FF) * rest + (b >> 8 & 0xFF00FF) * part + 0x800080) >> 8;
    return (red_blue & 0xFF00FF) | (others & 0xFF00FF) << 8;
}

static void look(const Surface *s, int face, int level, float u, float v, int smooth, float out[4]) {
    const Image *m = &s->image[face][level];
    if (m->depth && !m->pixels) {
        int x = wrapped((int)floorf(limited(u * (float)m->width)), m->width, s->wrap_s);
        int y = wrapped((int)floorf(limited(v * (float)m->height)), m->height, s->wrap_t);
        out[0] = out[1] = out[2] = m->depth[y * m->width + x];
        out[3] = 1;
        return;
    }
    if (!m->pixels) { out[0] = out[1] = out[2] = 0; out[3] = 1; return; }
    uint32_t c;
    if (!smooth) {
        int x = wrapped((int)floorf(limited(u * (float)m->width)), m->width, s->wrap_s);
        int y = wrapped((int)floorf(limited(v * (float)m->height)), m->height, s->wrap_t);
        c = m->pixels[y * m->width + x];
    } else {
        float x = limited(u * (float)m->width) - 0.5f, y = limited(v * (float)m->height) - 0.5f;
        float left = floorf(x), low = floorf(y);
        uint32_t across = (uint32_t)((x - left) * 256), up = (uint32_t)((y - low) * 256);
        int x0 = wrapped((int)left, m->width, s->wrap_s), x1 = wrapped((int)left + 1, m->width, s->wrap_s);
        const uint32_t *a = m->pixels + (size_t)wrapped((int)low, m->height, s->wrap_t) * (size_t)m->width;
        const uint32_t *b = m->pixels + (size_t)wrapped((int)low + 1, m->height, s->wrap_t) * (size_t)m->width;
        c = mixed(mixed(a[x0], a[x1], across), mixed(b[x0], b[x1], across), up);
    }
    out[0] = (float)(c >> 16 & 0xFF) * (1 / 255.0f);
    out[1] = (float)(c >> 8 & 0xFF) * (1 / 255.0f);
    out[2] = (float)(c & 0xFF) * (1 / 255.0f);
    out[3] = (float)(c >> 24) * (1 / 255.0f);
}

/* The side of a cube, and the place on it. With `side` from 0 on, that side is meant. */
static int cube_side(const float d[3], int side, float *u, float *v) {
    float x = fabsf(d[0]), y = fabsf(d[1]), z = fabsf(d[2]);
    if (side < 0) {
        side = x >= y && x >= z ? (d[0] < 0) : y >= z ? 2 + (d[1] < 0) : 4 + (d[2] < 0);
    }
    float most = side < 2 ? x : side < 4 ? y : z, s, t;
    switch (side) {
    case 0: s = -d[2]; t = -d[1]; break;
    case 1: s = d[2]; t = -d[1]; break;
    case 2: s = d[0]; t = d[2]; break;
    case 3: s = d[0]; t = -d[2]; break;
    case 4: s = d[0]; t = -d[1]; break;
    default: s = -d[0]; t = -d[1]; break;
    }
    if (most < 1e-20f) most = 1e-20f;
    *u = (s / most + 1) * 0.5f;
    *v = (t / most + 1) * 0.5f;
    return side;
}

static void sample(void *user, int sampler, int kind, const V at[3], const V *level, uint32_t lanes, V out[4]) {
    const Picture *p = &job.pictures[((const int *)user)[sampler]];
    const Surface *s = p->surface;
    if (!s) {
        memset(out, 0, 3 * sizeof(V));
        for (int i = 0; i < LANES; i++) out[3][i] = 1;
        return;
    }
    const Image *full = &s->image[0][0];
    int large = s->mag == GL_LINEAR;
    int small = s->min != GL_NEAREST && s->min != GL_NEAREST_MIPMAP_NEAREST && s->min != GL_NEAREST_MIPMAP_LINEAR;
    int between = p->mips && s->min >= GL_NEAREST_MIPMAP_LINEAR;
    int needs_level = p->mips || large != small;
    for (int quad = 0; quad < LANES; quad += quad & 2 ? 6 : 2) {
        if (!(lanes >> quad & 0x33)) continue;
        float size = 0;
        if (needs_level && kind < 2) {
            float u[3], v[3];
            const int of[3] = { quad, quad + 1, quad + 4 };
            int side = -1;
            for (int i = 0; i < 3; i++) {
                int k = of[i];
                if (!s->is_cube) { u[i] = at[0][k]; v[i] = at[1][k]; continue; }
                float d[3] = { at[0][k], at[1][k], at[2][k] };
                side = cube_side(d, side, &u[i], &v[i]);
            }
            float w = (float)full->width, h = (float)full->height;
            float ax = (u[1] - u[0]) * w, ay = (v[1] - v[0]) * h, bx = (u[2] - u[0]) * w, by = (v[2] - v[0]) * h;
            float a = ax * ax + ay * ay, b = bx * bx + by * by;
            float most = a > b ? a : b;
            size = most > 0 ? 0.5f * log2f(most) : -100;
        }
        const int all[4] = { quad, quad + 1, quad + 4, quad + 5 };
        for (int i = 0; i < 4; i++) {
            int k = all[i], side = 0;
            if (!(lanes >> k & 1)) continue;
            float u = at[0][k], v = at[1][k], color[4];
            if (s->is_cube) {
                float d[3] = { at[0][k], at[1][k], at[2][k] };
                side = cube_side(d, -1, &u, &v);
            }
            float l = kind == 2 ? (*level)[k] : kind == 1 ? size + (*level)[k] : size;
            if (!(l > 0)) {
                look(s, side, 0, u, v, large, color);
            } else if (!p->mips) {
                look(s, side, 0, u, v, small, color);
            } else {
                if (l > (float)p->last) l = (float)p->last;
                int first = between ? (int)l : (int)(l + 0.5f);
                look(s, side, first, u, v, small, color);
                float part = l - (float)first;
                if (between && part > 0 && first < p->last) {
                    float next[4];
                    look(s, side, first + 1, u, v, small, next);
                    for (int c = 0; c < 4; c++) color[c] += (next[c] - color[c]) * part;
                }
            }
            for (int c = 0; c < 4; c++) out[c][k] = color[c];
        }
    }
}

/* ---- Pixels ---- */

static inline V all_of(float x) { return (V){ x, x, x, x, x, x, x, x, x, x, x, x, x, x, x, x }; }
static inline V least(V a, V b) { return (V)(((a < b) & (VI)a) | (~(a < b) & (VI)b)); }
static inline V most(V a, V b) { return (V)(((a > b) & (VI)a) | (~(a > b) & (VI)b)); }

static const V LANE_X = { 0, 1, 2, 3, 0, 1, 2, 3, 0, 1, 2, 3, 0, 1, 2, 3 };
static const V LANE_Y = { 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3 };

static inline int compares(GLenum func, float a, float b) {
    switch (func) {
    case GL_NEVER: return 0;
    case GL_LESS: return a < b;
    case GL_EQUAL: return a == b;
    case GL_LEQUAL: return a <= b;
    case GL_GREATER: return a > b;
    case GL_NOTEQUAL: return a != b;
    case GL_GEQUAL: return a >= b;
    default: return 1;
    }
}

static uint8_t changed(uint8_t old, const Stencil *s, GLenum how) {
    int new = old;
    switch (how) {
    case GL_ZERO: new = 0; break;
    case GL_REPLACE: new = s->ref; break;
    case GL_INCR: new = old < 255 ? old + 1 : 255; break;
    case GL_DECR: new = old > 0 ? old - 1 : 0; break;
    case GL_INCR_WRAP: new = old + 1; break;
    case GL_DECR_WRAP: new = old - 1; break;
    case GL_INVERT: new = ~old; break;
    }
    return (uint8_t)((old & ~s->write) | ((uint32_t)new & s->write));
}

/* Depth and stencil of the lanes in `lanes`. Without `writes`, only a look at the depth. */
static uint32_t test(uint32_t lanes, int left, int low, const V *z, int front, int writes) {
    const Target *t = job.target;
    float *deep = gl.tests_depth && t->deep ? t->deep->depth : NULL;
    uint8_t *marks = gl.tests_stencil && t->marks ? t->marks->stencil : NULL;
    const Stencil *s = &gl.stencil[!front];
    if (!writes) marks = NULL;
    uint32_t out = lanes;
    for (int i = 0; i < LANES; i++) {
        if (!(lanes >> i & 1)) continue;
        size_t at = (size_t)(low + i / 4) * (size_t)t->width + (size_t)(left + i % 4);
        uint8_t old = 0;
        if (marks) {
            old = marks[at];
            if (!compares(s->func, (float)((uint32_t)s->ref & s->read & 0xFF), (float)(old & s->read))) {
                marks[at] = changed(old, s, s->fail);
                out &= ~(1u << i);
                continue;
            }
        }
        if (deep && !compares(gl.depth_func, (*z)[i], deep[at])) {
            if (marks) marks[at] = changed(old, s, s->hidden);
            out &= ~(1u << i);
            continue;
        }
        if (marks) marks[at] = changed(old, s, s->pass);
        if (deep && writes && gl.depth_mask) deep[at] = (*z)[i];
    }
    return out;
}

static V factor(GLenum how, int c, const V from[4], const V to[4]) {
    V one = all_of(1);
    switch (how) {
    case GL_ZERO: return all_of(0);
    case GL_SRC_COLOR: return from[c];
    case GL_ONE_MINUS_SRC_COLOR: return one - from[c];
    case GL_SRC_ALPHA: return from[3];
    case GL_ONE_MINUS_SRC_ALPHA: return one - from[3];
    case GL_DST_ALPHA: return to[3];
    case GL_ONE_MINUS_DST_ALPHA: return one - to[3];
    case GL_DST_COLOR: return to[c];
    case GL_ONE_MINUS_DST_COLOR: return one - to[c];
    case GL_SRC_ALPHA_SATURATE: return c == 3 ? one : least(from[3], one - to[3]);
    case GL_CONSTANT_COLOR: return all_of(gl.blend_color[c]);
    case GL_ONE_MINUS_CONSTANT_COLOR: return all_of(1 - gl.blend_color[c]);
    case GL_CONSTANT_ALPHA: return all_of(gl.blend_color[3]);
    case GL_ONE_MINUS_CONSTANT_ALPHA: return all_of(1 - gl.blend_color[3]);
    default: return one;
    }
}

static void put_pixels(uint32_t lanes, int left, int low, const V color[4]) {
    const Target *t = job.target;
    uint32_t *first = t->picture->pixels + (size_t)low * (size_t)t->width + (size_t)left;
    V from[4], out[4];
    for (int c = 0; c < 4; c++) from[c] = least(most(color[c], all_of(0)), all_of(1));
    VI old = { 0 };
    if (!job.plain) {
        for (int i = 0; i < LANES; i++) {
            if (lanes >> i & 1) old[i] = (int32_t)first[(size_t)(i / 4) * (size_t)t->width + (size_t)(i % 4)];
        }
    }
    if (gl.blends) {
        V to[4];
        for (int c = 0; c < 4; c++) {
            VI part = (VI)((uint32_t __attribute__((vector_size(64))))old >> (c == 3 ? 24u : 16u - 8u * (uint32_t)c)) & 255;
            to[c] = __builtin_convertvector(part, V) * all_of(1 / 255.0f);
        }
        if (!t->color->has_alpha) to[3] = all_of(1);
        for (int c = 0; c < 4; c++) {
            GLenum equation = gl.equation[c == 3];
            if (equation == GL_MIN_EXT) { out[c] = least(from[c], to[c]); continue; }
            if (equation == GL_MAX_EXT) { out[c] = most(from[c], to[c]); continue; }
            V a = from[c] * factor(gl.blend[c == 3 ? 2 : 0], c, from, to);
            V b = to[c] * factor(gl.blend[c == 3 ? 3 : 1], c, from, to);
            V sum = equation == GL_FUNC_ADD ? a + b : equation == GL_FUNC_SUBTRACT ? a - b : b - a;
            out[c] = least(most(sum, all_of(0)), all_of(1));
        }
    } else {
        memcpy(out, from, sizeof out);
    }
    VI whole = { 0 };
    for (int c = 0; c < 4; c++) {
        whole |= __builtin_convertvector(out[c] * all_of(255) + all_of(0.5f), VI) << (c == 3 ? 24 : 16 - 8 * c);
    }
    uint32_t keep = 0, set = t->color->has_alpha ? 0 : 0xFF000000u;
    for (int c = 0; c < 4; c++) if (!gl.color_mask[c]) keep |= 0xFFu << (c == 3 ? 24 : 16 - 8 * c);
    for (int i = 0; i < LANES; i++) {
        if (!(lanes >> i & 1)) continue;
        uint32_t new = ((uint32_t)whole[i] & ~keep) | ((uint32_t)old[i] & keep) | set;
        first[(size_t)(i / 4) * (size_t)t->width + (size_t)(i % 4)] = new;
    }
}

/* One thread and what it needs. */
typedef struct {
    Lanes *lanes;
    int units[MOST_SAMPLERS];
} Worker;

static inline V plane(const float *p, V x, V y) { return all_of(p[0]) + x * all_of(p[1]) + y * all_of(p[2]); }

static void draw_block(Worker *w, const Shape *s, int left, int low, uint32_t covered) {
    const Glsl *code = &job.program->fragment;
    const Target *t = job.target;
    V x = LANE_X + all_of((float)(left - s->left)), y = LANE_Y + all_of((float)(low - s->low));
    V z = least(most(plane(s->z, x, y), all_of(0)), all_of(1));
    if (job.tests) {
        /* What is hidden already needs no shader. If that cannot discard, this is the whole test. */
        int final = !code->kills && !code->makes_depth;
        if (final || (!gl.tests_stencil && !code->makes_depth)) covered = test(covered, left, low, &z, s->front, final);
        if (!covered) return;
    }
    if (!job.writes_color && !code->kills && !code->makes_depth) return;
    uint32_t active = covered;
    if (code->derives) {
        active = 0;
        for (int q = 0; q < LANES; q += q & 2 ? 6 : 2) if (covered >> q & 0x33) active |= 0x33u << q;
    }
    V inverse = plane(s->inverse, x, y), far = all_of(1) / inverse;
    V *in = shade_inputs(w->lanes);
    V row = LANE_Y + all_of((float)low + 0.5f);
    in[0] = LANE_X + all_of((float)left + 0.5f);
    in[1] = t->turned ? all_of((float)t->height) - row : row;
    in[2] = z;
    in[3] = inverse;
    in[FRAG_FRONT] = all_of((float)s->front);
    in[FRAG_POINT] = all_of(s->spot[0]) + x * all_of(s->spot[1]);
    in[FRAG_POINT + 1] = all_of(s->spot[2]) + y * all_of(s->spot[3]);
    const float *p = job.planes + (size_t)s->more * (size_t)job.varyings * 3;
    for (int i = 0; i < job.varyings; i++, p += 3) in[FRAG_VARYINGS + i] = plane(p, x, y) * far;
    uint32_t alive = shade_run(w->lanes, active, t->turned, sample, w->units) & covered;
    if (code->makes_depth) z = least(most(shade_temps(w->lanes)[OUT_DEPTH], all_of(0)), all_of(1));
    if ((code->kills || code->makes_depth) && job.tests && alive) alive = test(alive, left, low, &z, s->front, 1);
    if (alive && job.writes_color) put_pixels(alive, left, low, shade_temps(w->lanes) + OUT_COLOR);
}

/* The part of a shape in one band. */
static void draw_shape(Worker *w, const Shape *s, int band) {
    int from = band * BAND, to = from + BAND - 1;
    if (to < s->low || from > s->high) return;
    if (from < s->low) from = s->low & ~3;
    if (to > s->high) to = s->high;
    for (int y = from; y <= to; y += 4) {
        int begun = 0;
        for (int x = s->left & ~3; x <= s->right; x += 4) {
            uint32_t covered = 0xFFFF;
            if (!s->is_square) {
                int whole = 1, none = 0;
                int64_t e[3];
                for (int i = 0; i < 3; i++) {
                    int64_t a = s->across[i], b = s->down[i];
                    e[i] = s->edge[i] + a * (x - s->left) + b * (y - s->low);
                    int64_t low = e[i] + (a < 0 ? 3 * a : 0) + (b < 0 ? 3 * b : 0);
                    int64_t high = e[i] + (a > 0 ? 3 * a : 0) + (b > 0 ? 3 * b : 0);
                    whole &= low >= 0;
                    none |= high < 0;
                }
                if (none) { if (begun) break; continue; }
                if (!whole) {
                    covered = 0;
                    for (int k = 0; k < LANES; k++) {
                        int64_t a = 0;
                        for (int i = 0; i < 3; i++) {
                            a |= e[i] + s->across[i] * (k & 3) + s->down[i] * (k >> 2);
                        }
                        covered |= (uint32_t)(a >= 0) << k;
                    }
                }
            }
            /* Pixels outside of the picture. */
            if (x < s->left || x + 3 > s->right || y < s->low || y + 3 > s->high) {
                for (int k = 0; k < LANES; k++) {
                    int px = x + (k & 3), py = y + (k >> 2);
                    if (px < s->left || px > s->right || py < s->low || py > s->high) covered &= ~(1u << k);
                }
            }
            if (!covered) continue;
            begun = 1;
            draw_block(w, s, x, y, covered);
        }
    }
}

static Worker workers[THREADS];

static void draw_all(int number) {
    Worker *w = &workers[number];
    int band;
    if (!w->lanes) return;
    while ((band = atomic_fetch_add(&job.band, 1)) * BAND <= job.clip[3]) {
        for (int i = 0; i < job.count; i++) draw_shape(w, &job.shapes[i], band);
    }
}

static int64_t milliseconds(void) {
    struct timespec now;
    clock_gettime(CLOCK_MONOTONIC, &now);
    return (int64_t)now.tv_sec * 1000 + now.tv_nsec / 1000000;
}

static void *wait_for_work(void *number) {
    int turn = 0;
    for (;;) {
        /* The next shapes often come at once, and a thread that sleeps wakes up late. */
        for (int64_t end = milliseconds() + 4; atomic_load(&job.turn) == turn && milliseconds() < end;) sched_yield();
        pthread_mutex_lock(&job.lock);
        while (atomic_load(&job.turn) == turn) pthread_cond_wait(&job.begin, &job.lock);
        turn = atomic_load(&job.turn);
        int helps = job.open;
        job.busy += helps;
        pthread_mutex_unlock(&job.lock);
        if (!helps) continue;
        draw_all((int)(intptr_t)number);
        pthread_mutex_lock(&job.lock);
        job.busy--;
        pthread_mutex_unlock(&job.lock);
    }
    return NULL;
}

/* Draws the shapes that are ready. */
static void flush(void) {
    if (!job.count) return;
    int low = job.shapes[0].low;
    int64_t size = 0;
    for (int i = 0; i < job.count; i++) {
        const Shape *s = &job.shapes[i];
        if (s->low < low) low = s->low;
        size += (int64_t)(s->right - s->left + 1) * (s->high - s->low + 1);
    }
    atomic_store(&job.band, low / BAND);
    if (job.threads == 1 || size < 2048) {
        draw_all(0);
    } else {
        pthread_mutex_lock(&job.lock);
        job.open = 1;
        atomic_fetch_add(&job.turn, 1);
        pthread_cond_broadcast(&job.begin);
        pthread_mutex_unlock(&job.lock);
        draw_all(0);
        pthread_mutex_lock(&job.lock);
        job.open = 0;
        while (job.busy) {
            pthread_mutex_unlock(&job.lock);
            sched_yield();
            pthread_mutex_lock(&job.lock);
        }
        pthread_mutex_unlock(&job.lock);
    }
    job.count = 0;
}

static int make_threads(void) {
    if (job.made) return job.made + 1;
    long count = sysconf(_SC_NPROCESSORS_ONLN);
    if (count > THREADS) count = THREADS;
    for (int i = 1; i < count; i++) {
        pthread_t thread;
        if (pthread_create(&thread, NULL, wait_for_work, (void *)(intptr_t)i)) break;
        pthread_detach(thread);
        job.made = i;
    }
    return job.made + 1;
}

/* ---- Shapes ---- */

static Shape *new_shape(int left, int right, int low, int high) {
    if (left < job.clip[0]) left = job.clip[0];
    if (low < job.clip[1]) low = job.clip[1];
    if (right > job.clip[2]) right = job.clip[2];
    if (high > job.clip[3]) high = job.clip[3];
    if (left > right || low > high) return NULL;
    if (job.count == MOST_SHAPES) flush();
    Shape *s = &job.shapes[job.count];
    *s = (Shape){ .left = left, .right = right, .low = low, .high = high, .more = job.count };
    job.count++;
    return s;
}

/* A triangle on the picture. `front` is 0 or 1; it is not left out here. */
static void put_triangle(const Corner *a, const Corner *b, const Corner *c, int front, int shifts) {
    int64_t x[3], y[3];
    const Corner *v[3] = { a, b, c };
    for (int i = 0; i < 3; i++) {
        /* Shaders can give anything, also no numbers. */
        if (!(fabsf(v[i]->x) < 1 << 20 && fabsf(v[i]->y) < 1 << 20)) return;
        x[i] = lrintf(v[i]->x * ONE);
        y[i] = lrintf(v[i]->y * ONE);
    }
    int64_t area = (x[1] - x[0]) * (y[2] - y[0]) - (y[1] - y[0]) * (x[2] - x[0]);
    if (area == 0) return;
    if (area < 0) {
        const Corner *t = v[1]; v[1] = v[2]; v[2] = t;
        int64_t k = x[1]; x[1] = x[2]; x[2] = k;
        k = y[1]; y[1] = y[2]; y[2] = k;
        area = -area;
    }
    int64_t left = x[0], right = x[0], low = y[0], high = y[0];
    for (int i = 1; i < 3; i++) {
        if (x[i] < left) left = x[i];
        if (x[i] > right) right = x[i];
        if (y[i] < low) low = y[i];
        if (y[i] > high) high = y[i];
    }
    Shape *s = new_shape((int)((left - ONE / 2) >> 8), (int)((right + ONE / 2) >> 8),
                         (int)((low - ONE / 2) >> 8), (int)((high + ONE / 2) >> 8));
    if (!s) return;
    s->front = front;
    int64_t px = (int64_t)s->left * ONE + ONE / 2, py = (int64_t)s->low * ONE + ONE / 2;
    float part[3][3];           /* how much of each corner is in a pixel */
    for (int i = 0; i < 3; i++) {
        int j = (i + 1) % 3, k = (i + 2) % 3;
        int64_t dx = x[k] - x[j], dy = y[k] - y[j];
        int64_t e = dx * (py - y[j]) - dy * (px - x[j]);
        part[i][0] = (float)((double)e / (double)area);
        part[i][1] = (float)((double)(-dy * ONE) / (double)area);
        part[i][2] = (float)((double)(dx * ONE) / (double)area);
        /* A pixel exactly on an edge belongs to one of the two triangles there. */
        s->edge[i] = e - !(dy < 0 || (dy == 0 && dx > 0));
        s->across[i] = -dy * ONE;
        s->down[i] = dx * ONE;
    }
    #define PLANE(to, value) for (int k = 0; k < 3; k++) { \
        (to)[k] = part[0][k] * (value(v[0])) + part[1][k] * (value(v[1])) + part[2][k] * (value(v[2])); }
    #define DEPTH(c) (c)->z
    #define INVERSE(c) (c)->inverse
    PLANE(s->z, DEPTH)
    PLANE(s->inverse, INVERSE)
    if (shifts) {
        float steep = fabsf(s->z[1]) > fabsf(s->z[2]) ? fabsf(s->z[1]) : fabsf(s->z[2]);
        s->z[0] += gl.offset[0] * steep + gl.offset[1] * (1 / 16777216.0f);
    }
    float *to = job.planes + (size_t)s->more * (size_t)job.varyings * 3;
    for (int i = 0; i < job.varyings; i++, to += 3) {
        if (job.program->varyings[i] & IS_FLAT) {
            for (int k = 0; k < 3; k++) to[k] = job.flat[i] * s->inverse[k];
            continue;
        }
        #define MORE(c) (c)->more[i] * (c)->inverse
        PLANE(to, MORE)
        #undef MORE
    }
    #undef PLANE
    #undef DEPTH
    #undef INVERSE
}

static void put_point(const Corner *c, float size) {
    if (!(size >= 1)) size = 1;
    if (size > 511) size = 511;
    if (!(fabsf(c->x) < 1 << 20 && fabsf(c->y) < 1 << 20)) return;
    float left = c->x - size / 2, low = c->y - size / 2;
    int x0 = (int)ceilf(left - 0.5f), y0 = (int)ceilf(low - 0.5f);
    Shape *s = new_shape(x0, (int)ceilf(left + size - 0.5f) - 1, y0, (int)ceilf(low + size - 0.5f) - 1);
    if (!s) return;
    s->is_square = s->front = 1;
    s->z[0] = c->z;
    s->inverse[0] = c->inverse;
    float down = ((float)s->low + 0.5f - low) / size;
    s->spot[0] = ((float)s->left + 0.5f - left) / size;
    s->spot[1] = 1 / size;
    s->spot[2] = job.target->turned ? down : 1 - down;
    s->spot[3] = job.target->turned ? 1 / size : -1 / size;
    float *to = job.planes + (size_t)s->more * (size_t)job.varyings * 3;
    for (int i = 0; i < job.varyings; i++, to += 3) {
        to[0] = c->more[i] * c->inverse;
        to[1] = to[2] = 0;
    }
}

/* ---- From the eye to the picture ---- */

/* A corner as the vertex shader gives it: gl_Position, gl_PointSize, varyings. */
#define PLANES 7
static float inside(const float *v, int side) {
    switch (side) {
    case 0: return v[3] - 1e-6f;
    case 1: return v[3] + v[2];
    case 2: return v[3] - v[2];
    case 3: return 16 * v[3] + v[0];
    case 4: return 16 * v[3] - v[0];
    case 5: return 16 * v[3] + v[1];
    default: return 16 * v[3] - v[1];
    }
}

static Corner on_picture(const float *v) {
    float inverse = 1 / v[3];
    Corner c = { .inverse = inverse, .more = v + 5 };
    c.x = (float)gl.viewport[0] + (v[0] * inverse + 1) * 0.5f * (float)gl.viewport[2];
    c.y = (float)gl.viewport[1] + (v[1] * inverse + 1) * 0.5f * (float)gl.viewport[3];
    if (job.target->turned) c.y = (float)job.target->height - c.y;
    c.z = gl.range[0] + (v[2] * inverse + 1) * 0.5f * (gl.range[1] - gl.range[0]);
    return c;
}

static void triangle(const float *a, const float *b, const float *c, int size) {
    job.flat = a + 5;
    float room[2][3 + PLANES + 1][NUMBERS];
    const float *v[2][3 + PLANES + 1] = { { a, b, c } };
    int count = 3, now = 0;
    for (int side = 0; side < PLANES; side++) {
        int out = 0;
        for (int i = 0; i < count; i++) out |= inside(v[now][i], side) < 0;
        if (!out) continue;
        int n = 0, next = !now;
        for (int i = 0; i < count; i++) {
            const float *p = v[now][i], *q = v[now][(i + 1) % count];
            float dp = inside(p, side), dq = inside(q, side);
            /* Copied, because `room[next]` may hold what another list still shows. */
            if (dp >= 0) { memcpy(room[next][n], p, (size_t)size * 4); v[next][n] = room[next][n]; n++; }
            if ((dp >= 0) != (dq >= 0)) {
                /* From the same end for both triangles at an edge. */
                const float *from = dp >= 0 ? p : q, *to = dp >= 0 ? q : p;
                float df = dp >= 0 ? dp : dq, dt = dp >= 0 ? dq : dp, part = df / (df - dt);
                for (int k = 0; k < size; k++) room[next][n][k] = from[k] + (to[k] - from[k]) * part;
                v[next][n] = room[next][n];
                n++;
            }
        }
        if (n < 3) return;
        count = n;
        now = next;
    }
    Corner on[3 + PLANES + 1];
    float area = 0;
    for (int i = 0; i < count; i++) on[i] = on_picture(v[now][i]);
    for (int i = 1; i + 1 < count; i++) {
        area += (on[i].x - on[0].x) * (on[i + 1].y - on[0].y) - (on[i].y - on[0].y) * (on[i + 1].x - on[0].x);
    }
    if (area == 0) return;
    if (job.target->turned) area = -area;
    int front = (area > 0) == (gl.front == GL_CCW);
    if (gl.culls && (gl.cull == GL_FRONT_AND_BACK || (gl.cull == GL_FRONT) == front)) return;
    for (int i = 1; i + 1 < count; i++) put_triangle(&on[0], &on[i], &on[i + 1], front, gl.shifts);
}

static void line(const float *a, const float *b, int size) {
    job.flat = a + 5;
    float ends[2][NUMBERS];
    float from = 0, to = 1;
    for (int side = 0; side < PLANES; side++) {
        float da = inside(a, side), db = inside(b, side);
        if (da < 0 && db < 0) return;
        if (da < 0 && da / (da - db) > from) from = da / (da - db);
        if (db < 0 && da / (da - db) < to) to = da / (da - db);
    }
    if (from >= to) return;
    for (int k = 0; k < size; k++) {
        ends[0][k] = a[k] + (b[k] - a[k]) * from;
        ends[1][k] = a[k] + (b[k] - a[k]) * to;
    }
    Corner c[2] = { on_picture(ends[0]), on_picture(ends[1]) };
    float width = gl.line_width < 1 ? 1 : gl.line_width > 16 ? 16 : floorf(gl.line_width + 0.5f);
    int flat = fabsf(c[1].x - c[0].x) >= fabsf(c[1].y - c[0].y);
    Corner v[4];
    for (int i = 0; i < 4; i++) {
        v[i] = c[i >> 1];
        /* A little less than the half, so that a line between two pixels takes only one of them. */
        *(flat ? &v[i].y : &v[i].x) += (i & 1 ? 0.5f : -0.5f) * width - 1 / 64.0f;
    }
    put_triangle(&v[0], &v[1], &v[2], 1, 0);
    put_triangle(&v[2], &v[1], &v[3], 1, 0);
}

/* ---- Corners ---- */

static float read_number(const uint8_t *p, int i, GLenum type, int normalized) {
    float x;
    switch (type) {
    case GL_BYTE: x = ((const int8_t *)p)[i]; return normalized ? (2 * x + 1) / 255 : x;
    case GL_UNSIGNED_BYTE: x = p[i]; return normalized ? x / 255 : x;
    case GL_SHORT: { int16_t v; memcpy(&v, p + i * 2, 2); x = v; return normalized ? (2 * x + 1) / 65535 : x; }
    case GL_UNSIGNED_SHORT: { uint16_t v; memcpy(&v, p + i * 2, 2); x = v; return normalized ? x / 65535 : x; }
    case GL_FIXED: { int32_t v; memcpy(&v, p + i * 4, 4); return (float)v / 65536; }
    default: memcpy(&x, p + i * 4, 4); return x;
    }
}

/* Runs the vertex shader for `count` corners. `index` gives their numbers, or they begin with `first`. */
static float *corners(Program *p, Lanes *lanes, int *units, int first, int count, const Drawing *d, int size) {
    static float *room;
    static size_t space;
    size_t need = (size_t)count * (size_t)size;
    if (need > space) {
        free(room);
        room = malloc(need * 4);
        space = room ? need : 0;
        if (!room) return NULL;
    }
    const Arrays *arrays = gl.array ? table_get(&gl.arrays, gl.array) : &gl.first_arrays;
    struct { const uint8_t *data, *end; size_t stride; const Attribute *a; int bytes; } from[MOST_ATTRIBS];
    for (int i = 0; i < MOST_ATTRIBS; i++) {
        const Attribute *a = &arrays->attribute[i];
        from[i].a = a;
        from[i].data = NULL;
        if (!a->on) continue;
        from[i].bytes = a->size * gl_type_bytes(a->type);
        from[i].stride = a->stride ? (size_t)a->stride : (size_t)from[i].bytes;
        if (a->buffer) {
            const Buffer *b = table_get(&gl.buffers, a->buffer);
            if (!b || (size_t)a->pointer > b->size) continue;
            from[i].data = b->data + (size_t)a->pointer;
            from[i].end = b->data + b->size;
        } else {
            from[i].data = a->pointer;
            from[i].end = NULL;
        }
    }
    V *in = shade_inputs(lanes), *temps = shade_temps(lanes);
    for (int at = 0; at < count; at += LANES) {
        int n = count - at < LANES ? count - at : LANES;
        for (int k = 0; k < p->vertex.input_numbers; k++) {
            int slot = p->slots[k] >> 2, part = p->slots[k] & 3;
            const Attribute *a = from[slot].a;
            for (int i = 0; i < n; i++) {
                float x = part == 3;
                if (!a->on) {
                    x = gl.constant[slot][part];
                } else if (from[slot].data && part < a->size) {
                    int id = d ? gl_index(d->indices, at + i, d->type) : first + at + i;
                    const uint8_t *v = from[slot].data + (size_t)id * from[slot].stride;
                    if (!from[slot].end || (v >= from[slot].data && v + from[slot].bytes <= from[slot].end)) {
                        x = read_number(v, part, a->type, a->normalized);
                    }
                }
                in[k][i] = x;
            }
        }
        shade_run(lanes, n == LANES ? 0xFFFF : (1u << n) - 1, 0, sample, units);
        for (int i = 0; i < n; i++) {
            float *to = room + (size_t)(at + i) * (size_t)size;
            for (int k = 0; k < 5; k++) to[k] = temps[k][i];
            for (int k = 0; k < p->varying_count; k++) to[5 + k] = temps[p->varyings[k] & ~IS_FLAT][i];
        }
    }
    return room;
}

static int make_ready(Program *p, const Target *t) {
    if (!job.shapes) job.shapes = malloc(MOST_SHAPES * sizeof(Shape));
    if (!job.planes) job.planes = malloc((size_t)MOST_SHAPES * MOST_VARYINGS * 3 * 4);
    if (!job.shapes || !job.planes) return 0;
    job.program = p;
    job.target = t;
    job.varyings = p->varying_count;
    job.count = 0;
    for (int i = 0; i < p->sampler_count; i++) {
        Surface *s = gl_texture(p, i);
        job.pictures[i] = (Picture){ .surface = s };
        if (!s || s->min == GL_NEAREST || s->min == GL_LINEAR) continue;
        gl_make_mips(s);
        job.pictures[i].mips = 1;
        int side = s->image[0][0].width > s->image[0][0].height ? s->image[0][0].width : s->image[0][0].height;
        while (side >> (job.pictures[i].last + 1)) job.pictures[i].last++;
    }
    int *c = job.clip;
    c[0] = c[1] = 0;
    c[2] = t->width - 1;
    c[3] = t->height - 1;
    if (gl.cuts) {
        int low = t->turned ? t->height - gl.scissor[1] - gl.scissor[3] : gl.scissor[1];
        if (gl.scissor[0] > c[0]) c[0] = gl.scissor[0];
        if (low > c[1]) c[1] = low;
        if (gl.scissor[0] + gl.scissor[2] - 1 < c[2]) c[2] = gl.scissor[0] + gl.scissor[2] - 1;
        if (low + gl.scissor[3] - 1 < c[3]) c[3] = low + gl.scissor[3] - 1;
    }
    job.tests = (gl.tests_depth && t->deep) || (gl.tests_stencil && t->marks);
    job.writes_color = t->picture && (gl.color_mask[0] || gl.color_mask[1] || gl.color_mask[2] || gl.color_mask[3]);
    job.plain = !gl.blends && gl.color_mask[0] && gl.color_mask[1] && gl.color_mask[2] && gl.color_mask[3];
    job.threads = (int64_t)gl.viewport[2] * gl.viewport[3] > 4096 ? make_threads() : 1;
    for (int i = 0; i < job.threads; i++) {
        Worker *w = &workers[i];
        w->lanes = shade_lanes(p->run[1]);
        if (!w->lanes) return i > 0;
        shade_uniforms(w->lanes, p->values);
        for (int k = 0; k < MOST_SAMPLERS; k++) w->units[k] = k;
    }
    return c[0] <= c[2] && c[1] <= c[3];
}

void raster_draw(Program *p, const Target *t, const Drawing *d) {
    int size = 5 + p->varying_count;
    Lanes *lanes = NULL;
    float *all;
    int units[MOST_SAMPLERS], base = d->first, separate = 0;
    if (!make_ready(p, t)) goto end;
    for (int k = 0; k < MOST_SAMPLERS; k++) units[k] = k;
    lanes = shade_lanes(p->run[0]);
    if (!lanes) goto end;
    shade_uniforms(lanes, p->values);
    if (d->indices) {
        int low = INT32_MAX, high = 0;
        for (int i = 0; i < d->count; i++) {
            int k = gl_index(d->indices, i, d->type);
            if (k < low) low = k;
            if (k > high) high = k;
        }
        base = low;
        /* Few corners from a large array. */
        separate = low < 0 || (int64_t)high - low > (int64_t)d->count * 2 + 64;
        all = corners(p, lanes, units, low, separate ? d->count : high - low + 1, separate ? d : NULL, size);
    } else {
        all = corners(p, lanes, units, d->first, d->count, NULL, size);
    }
    if (!all) goto end;
    #define AT(i) (all + (size_t)(separate || !d->indices ? (i) : gl_index(d->indices, i, d->type) - base) * (size_t)size)
    int n = d->count;
    switch (d->mode) {
    case GL_POINTS:
        for (int i = 0; i < n; i++) {
            const float *v = AT(i);
            int out = 0;
            for (int side = 0; side < PLANES; side++) out |= !(inside(v, side) >= 0);
            if (out) continue;
            Corner c = on_picture(v);
            put_point(&c, v[4]);
        }
        break;
    case GL_LINES: for (int i = 0; i + 1 < n; i += 2) line(AT(i), AT(i + 1), size); break;
    case GL_LINE_LOOP: if (n > 1) line(AT(n - 1), AT(0), size); /* fall through */
    case GL_LINE_STRIP: for (int i = 0; i + 1 < n; i++) line(AT(i), AT(i + 1), size); break;
    case GL_TRIANGLES: for (int i = 0; i + 2 < n; i += 3) triangle(AT(i), AT(i + 1), AT(i + 2), size); break;
    case GL_TRIANGLE_STRIP:
        for (int i = 0; i + 2 < n; i++) triangle(AT(i + (i & 1)), AT(i + !(i & 1)), AT(i + 2), size);
        break;
    default: for (int i = 1; i + 1 < n; i++) triangle(AT(0), AT(i), AT(i + 1), size); break;
    }
    #undef AT
    flush();
end:
    shade_lanes_free(lanes);
    for (int i = 0; i < THREADS; i++) { shade_lanes_free(workers[i].lanes); workers[i].lanes = NULL; }
}

void raster_clear(const Target *t, GLbitfield mask) {
    int x0 = 0, y0 = 0, x1 = t->width, y1 = t->height;
    if (gl.cuts) {
        int low = t->turned ? t->height - gl.scissor[1] - gl.scissor[3] : gl.scissor[1];
        if (gl.scissor[0] > x0) x0 = gl.scissor[0];
        if (low > y0) y0 = low;
        if (gl.scissor[0] + gl.scissor[2] < x1) x1 = gl.scissor[0] + gl.scissor[2];
        if (low + gl.scissor[3] < y1) y1 = low + gl.scissor[3];
    }
    uint32_t color = 0, keep = 0;
    for (int c = 0; c < 4; c++) {
        int shift = c == 3 ? 24 : 16 - 8 * c;
        color |= (uint32_t)(gl.clear[c] * 255 + 0.5f) << shift;
        if (!gl.color_mask[c]) keep |= 0xFFu << shift;
    }
    if (t->color && !t->color->has_alpha) { color |= 0xFF000000u; keep &= 0xFFFFFFu; }
    for (int y = y0; y < y1; y++) {
        size_t row = (size_t)y * (size_t)t->width;
        if ((mask & GL_COLOR_BUFFER_BIT) && t->picture) {
            uint32_t *p = t->picture->pixels + row;
            if (!keep) for (int x = x0; x < x1; x++) p[x] = color;
            else for (int x = x0; x < x1; x++) p[x] = (p[x] & keep) | (color & ~keep);
        }
        if ((mask & GL_DEPTH_BUFFER_BIT) && t->deep && gl.depth_mask) {
            for (int x = x0; x < x1; x++) t->deep->depth[row + (size_t)x] = gl.clear_depth;
        }
        if ((mask & GL_STENCIL_BUFFER_BIT) && t->marks) {
            uint32_t w = gl.stencil[0].write & 0xFF;
            uint8_t *p = t->marks->stencil + row;
            for (int x = x0; x < x1; x++) p[x] = (uint8_t)((p[x] & ~w) | ((uint32_t)gl.clear_stencil & w));
        }
    }
}
