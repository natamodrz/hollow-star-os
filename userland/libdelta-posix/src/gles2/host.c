/* Lets the computer around a virtual machine draw for OpenGL ES 2.0 (LGPL-2.1-or-later). The commands
 * are in `host_3d` of userland/delta-abi/src/lib.rs. */
#include "state.h"
#include <stdlib.h>
#include <string.h>

enum {
    HOST_TARGET = 1, HOST_BUFFER = 6, HOST_BUFFER_DATA, HOST_DELETE_BUFFER,
    HOST_PROGRAM = 12, HOST_DELETE_PROGRAM, HOST_SURFACE, HOST_SURFACE_TEXELS, HOST_SURFACE_MIPS,
    HOST_DELETE_SURFACE, HOST_ATTACH, HOST_CLEAR_MORE, HOST_DRAW_PROGRAM,
    HOST_SURFACE_COPY = 30,
    HOST_SHADERS = 2, HOST_FLAT = 8,    /* of its features */
    HOST_HALF = 2 << 20, HOST_NAMES = 8192,
    /* Places in a drawing. */
    FACTORS = 11, VIEW = 22, CUT = 28, STENCILS = 32, OFFSET = 46, UNIFORMS = 48, ATTRIBUTES = 52,
    CONSTANTS = 132, PICTURES = 196, VALUES = 260
};
#define NOTHING 0xFFFFFFFFu
#define INLINE_ 0xFFFFFFFEu
/* Buffers for large arrays that are in the memory of the program. */
#define LARGE (HOST_NAMES - 32)

extern int delta_host3d_open(uint32_t pixels);
extern void delta_host3d_close(void);
extern uint32_t delta_host3d_features(void);
extern uint32_t *delta_host3d_command(uint32_t kind, uint32_t words);
extern int delta_host3d_submit(void);
extern const uint32_t *delta_host3d_picture(uint32_t pixels);
extern const uint32_t *delta_host3d_read(uint32_t x, uint32_t y, uint32_t w, uint32_t h);
extern void delta_host3d_before_present(void (*finish)(void));

/* Numbers of surfaces, buffers and programs that are taken. */
static uint8_t taken[3][HOST_NAMES];
static uint32_t aim[4];         /* where it draws: color, side, level, depth */

static uint32_t new_name(int kind) {
    for (uint32_t i = 1; i < LARGE; i++) if (!taken[kind][i]) { taken[kind][i] = 1; return i; }
    return 0;
}

static uint32_t bits(float x) { uint32_t v; memcpy(&v, &x, 4); return v; }

/* It does not answer any more, so the processor goes on. What was only there is lost. */
static int lost(void) {
    if (gl.host == 1) delta_host3d_close();
    gl.host = -1;
    return 0;
}

static int send(uint32_t kind, const uint32_t *words, uint32_t count) {
    uint32_t *to = delta_host3d_command(kind, count);
    if (!to) return lost();
    memcpy(to, words, count * 4);
    return 1;
}
#define SEND(kind, ...) send(kind, (const uint32_t[]){ __VA_ARGS__ }, sizeof((const uint32_t[]){ __VA_ARGS__ }) / 4)

static void forget_all(void) {
    memset(taken, 0, sizeof taken);
    memset(aim, 0, sizeof aim);
    for (GLuint i = 1; i < gl.buffers.room; i++) { Buffer *b = table_get(&gl.buffers, i); if (b) b->host = 0; }
    for (GLuint i = 1; i < gl.programs.room; i++) { Program *p = table_get(&gl.programs, i); if (p) p->host = 0; }
    for (int k = 0; k < 2; k++) {
        const Table *t = k ? &gl.renderbuffers : &gl.textures;
        for (GLuint i = 1; i < t->room; i++) {
            Surface *s = table_get(t, i);
            for (int f = 0; s && s->host && f < 6; f++) for (int l = 0; l < LEVELS; l++) if (s->image[f][l].there) host_fetch(s, f, l);
        }
        for (GLuint i = 1; i < t->room; i++) { Surface *s = table_get(t, i); if (s) s->host = 0; }
        gl.none[k].host = 0;
    }
}

void host_begin(void) {
    const Image *w = &gl.window.image[0][0];
    if (gl.host < 0 || !w->pixels) return;
    if (gl.host == 0) {
        const char *software = getenv("LIBGL_ALWAYS_SOFTWARE");
        if (software && strcmp(software, "1") == 0) { gl.host = -1; return; }
    }
    int count = w->width * w->height;
    if (gl.host == 0 || count > gl.host_pixels) {
        if (gl.host == 1) { forget_all(); if (gl.host == 1) delta_host3d_close(); else return; }
        /* Some more, because windows grow step by step. */
        int room = count + count / 4;
        gl.host = -1;
        if (!delta_host3d_open((uint32_t)room)) return;
        if (!(delta_host3d_features() & HOST_SHADERS)) { delta_host3d_close(); return; }
        gl.host = 1;
        gl.host_pixels = room;
        gl.host_width = gl.host_height = 0;
        memset(taken, 0, sizeof taken);
        memset(aim, 0, sizeof aim);
        delta_host3d_before_present(delta_gl2_finish);
    }
    if (gl.host_width != w->width || gl.host_height != w->height) {
        if (!SEND(HOST_TARGET, (uint32_t)w->width, (uint32_t)w->height)) return;
        gl.host_width = w->width;
        gl.host_height = w->height;
        memset(aim, 0, sizeof aim);
    }
}

void host_end(void) {
    if (gl.host == 1) { delta_host3d_before_present(NULL); delta_host3d_close(); }
    gl.host = 0;
}

void host_flush(void) { if (gl.host == 1 && !delta_host3d_submit()) lost(); }

void delta_gl2_finish(void) {
    Image *w = &gl.window.image[0][0];
    if (gl.host != 1 || !gl.host_drawn || !w->pixels) return;
    gl.host_drawn = 0;
    uint32_t count = (uint32_t)w->width * (uint32_t)w->height;
    const uint32_t *picture = delta_host3d_picture(count);
    memset(aim, 0, sizeof aim);
    if (picture) memcpy(w->pixels, picture, (size_t)count * 4);
    else lost();
}

/* ---- Buffers and surfaces ---- */

static int send_bytes(uint32_t name, const uint8_t *data, size_t from, size_t to) {
    while (from < to) {
        size_t part = to - from < HOST_HALF / 4 ? to - from : HOST_HALF / 4;
        uint32_t *words = delta_host3d_command(HOST_BUFFER_DATA, 3 + (uint32_t)((part + 3) / 4));
        if (!words) return lost();
        words[0] = name;
        words[1] = (uint32_t)from;
        words[2] = (uint32_t)part;
        memcpy(words + 3, data + from, part);
        from += part;
    }
    return 1;
}

static int send_buffer(Buffer *b) {
    if (!b->host) {
        b->host = new_name(1);
        if (!b->host || b->size > 256u << 20) return lost();
        if (!SEND(HOST_BUFFER, b->host, (uint32_t)b->size)) return 0;
        b->from = 0;
        b->to = b->size;
    }
    int fine = send_bytes(b->host, b->data, b->from, b->to);
    b->from = b->to = 0;
    return fine;
}

static int size_of(int side, int level) { return side >> level ? side >> level : 1; }

/* Makes the surface there, and sends what has changed. */
static int send_surface(Surface *s) {
    int w = s->image[0][0].width, h = s->image[0][0].height, renderbuffer = s->min == 0;
    for (int f = 0; f < 6; f++) for (int l = 0; l < LEVELS && !w; l++) {
        if (s->image[f][l].width) { w = s->image[f][l].width << l; h = s->image[f][l].height << l; }
    }
    if (!w || w > MOST_SIDE || h > MOST_SIDE) return lost();
    if (!s->host) {
        uint32_t kind = !s->has_color ? 2 : s->is_cube ? 1 : 0;
        s->host = new_name(0);
        if (!s->host) return lost();
        if (!SEND(HOST_SURFACE, s->host, kind, (uint32_t)w, (uint32_t)h, renderbuffer || kind == 2 ? 1 : 0)) return 0;
        for (int f = 0; f < 6; f++) for (int l = 0; l < LEVELS; l++) {
            Image *m = &s->image[f][l];
            m->there = 0;
            /* What is in a new renderbuffer does not matter, except that it has no holes. */
            if (!m->pixels || (renderbuffer && s->has_alpha)) continue;
            m->from = 0;
            m->to = m->height;
        }
    }
    for (int f = 0; f < (s->is_cube ? 6 : 1); f++) for (int l = 0; l < LEVELS; l++) {
        Image *m = &s->image[f][l];
        if (m->from >= m->to) continue;
        const void *from = m->pixels ? (const void *)m->pixels : m->depth;
        int y = m->from, end = m->to, most = HOST_HALF / 8 / m->width;
        m->from = m->to = 0;
        /* A picture of another size is not used. */
        if (!from || m->width != size_of(w, l) || m->height != size_of(h, l)) continue;
        while (y < end) {
            int rows = end - y < most ? end - y : most;
            size_t count = (size_t)rows * (size_t)m->width;
            uint32_t *words = delta_host3d_command(HOST_SURFACE_TEXELS, 5 + (uint32_t)count);
            if (!words) return lost();
            words[0] = s->host;
            words[1] = (uint32_t)f;
            words[2] = (uint32_t)l;
            words[3] = (uint32_t)y;
            words[4] = (uint32_t)rows;
            memcpy(words + 5, (const uint32_t *)from + (size_t)y * (size_t)m->width, count * 4);
            y += rows;
        }
    }
    return 1;
}

int host_mips(Surface *s) {
    if (gl.host != 1 || !send_surface(s) || !SEND(HOST_SURFACE_MIPS, s->host)) return 0;
    for (int f = 0; f < (s->is_cube ? 6 : 1); f++) for (int l = 1; l < LEVELS; l++) {
        Image *m = &s->image[f][l];
        if (m->width) m->there = 1;
    }
    s->old_mips = 0;
    return 1;
}

static int is_whole(const Surface *s, int level) {
    const Image *m = &s->image[0][0];
    int w = m->width, h = m->height;
    return w && s->image[0][level].width == size_of(w, level) && s->image[0][level].height == size_of(h, level);
}

int host_copy(Surface *from, int from_side, int from_level, const float edges[4], Surface *to, int to_side,
              int to_level, const int area[4], int smooth) {
    if (gl.host != 1 || !(delta_host3d_features() & HOST_FLAT)) return 0;
    if (from == to && from_side == to_side && from_level == to_level) return 0;
    if (!is_whole(from, from_level) || !is_whole(to, to_level)) return 0;
    if (!send_surface(from) || !send_surface(to)) return 0;
    uint32_t words[15] = {
        from->host, (uint32_t)from_side, (uint32_t)from_level, to->host, (uint32_t)to_side, (uint32_t)to_level,
        (uint32_t)area[0], (uint32_t)area[1], (uint32_t)area[2], (uint32_t)area[3],
        bits(edges[0]), bits(edges[1]), bits(edges[2]), bits(edges[3]),
        (smooth ? 1u : 0) | (from->has_alpha && !to->has_alpha ? 2u : 0)
    };
    if (!send(HOST_SURFACE_COPY, words, 15)) return 0;
    Image *m = &to->image[to_side][to_level];
    if (m->pixels) m->there = 1;
    return 1;
}

static int take_aim(uint32_t color, uint32_t face, uint32_t level, uint32_t depth) {
    const uint32_t new[4] = { color, face, level, depth };
    if (memcmp(aim, new, sizeof aim) == 0) return 1;
    memcpy(aim, new, sizeof aim);
    return send(HOST_ATTACH, new, 4);
}

void host_fetch(Surface *s, int face, int level) {
    Image *m = &s->image[face][level];
    m->there = 0;
    if (gl.host != 1 || !s->host || !m->pixels) return;
    if (!take_aim(s->host, (uint32_t)face, (uint32_t)level, NOTHING)) return;
    int most = gl.host_pixels / m->width;
    if (most > HOST_HALF / 4 / m->width) most = HOST_HALF / 4 / m->width;
    if (most < 1) { lost(); return; }
    for (int y = 0; y < m->height; y += most) {
        int rows = m->height - y < most ? m->height - y : most;
        const uint32_t *from = delta_host3d_read(0, (uint32_t)y, (uint32_t)m->width, (uint32_t)rows);
        if (!from) { lost(); return; }
        memcpy(m->pixels + (size_t)y * (size_t)m->width, from, (size_t)rows * (size_t)m->width * 4);
    }
}

static void forget(int kind, uint32_t *name, uint32_t command) {
    if (*name && gl.host == 1) {
        if (kind == 0 && (aim[0] == *name || aim[3] == *name)) take_aim(0, 0, 0, 0);
        SEND(command, *name);
        taken[kind][*name] = 0;
    }
    *name = 0;
}
void host_forget_surface(Surface *s) { forget(0, &s->host, HOST_DELETE_SURFACE); }
void host_forget_buffer(Buffer *b) { forget(1, &b->host, HOST_DELETE_BUFFER); }
void host_forget_program(Program *p) { forget(2, &p->host, HOST_DELETE_PROGRAM); }

/* ---- Drawing ---- */

/* Makes the target ready. It is newer there after this. */
static int take_target(const Target *t) {
    if (t->turned) return take_aim(0, 0, 0, 0);
    Surface *depth = t->depth ? t->depth : t->stencil;
    if (t->color && !send_surface(t->color)) return 0;
    if (depth && !send_surface(depth)) return 0;
    return take_aim(t->color ? t->color->host : NOTHING, (uint32_t)t->color_face, (uint32_t)t->color_level,
                    depth ? depth->host : NOTHING);
}

static void has_drawn(const Target *t) {
    if (t->turned) gl.host_drawn = 1;
    else if (t->picture) t->picture->there = 1;
}

static uint32_t mask_of(const Target *t) {
    uint32_t mask = 0;
    for (int i = 0; i < 4; i++) if (gl.color_mask[i]) mask |= 1u << i;
    return t->color && !t->color->has_alpha ? mask & 7 : mask;
}

static void put_cut(uint32_t *to, const Target *t) {
    to[0] = to[1] = 0;
    to[2] = (uint32_t)t->width;
    to[3] = (uint32_t)t->height;
    if (!gl.cuts) return;
    to[0] = (uint32_t)gl.scissor[0];
    to[1] = (uint32_t)(t->turned ? t->height - gl.scissor[1] - gl.scissor[3] : gl.scissor[1]);
    to[2] = (uint32_t)gl.scissor[2];
    to[3] = (uint32_t)gl.scissor[3];
}

int host_clear(const Target *t, GLbitfield mask) {
    if (gl.host != 1) return 0;
    if (!take_target(t)) return 0;
    uint32_t words[13], colors = mask_of(t);
    int alpha = t->color && t->color->has_alpha;
    words[0] = (mask & GL_COLOR_BUFFER_BIT && t->picture && colors ? 1u : 0)
             | (mask & GL_DEPTH_BUFFER_BIT && t->deep && gl.depth_mask ? 2u : 0)
             | (mask & GL_STENCIL_BUFFER_BIT && t->marks ? 4u : 0);
    if (!words[0]) return 1;
    for (int i = 0; i < 4; i++) words[1 + i] = bits(i == 3 && !alpha ? 1 : gl.clear[i]);
    words[5] = bits(gl.clear_depth);
    words[6] = (uint32_t)gl.clear_stencil & 0xFF;
    put_cut(words + 7, t);
    words[11] = alpha ? colors : colors | 8;
    words[12] = gl.stencil[0].write & 0xFF;
    if (!send(HOST_CLEAR_MORE, words, 13)) return 0;
    if (words[0] & 1) has_drawn(t);
    return 1;
}

static int send_program(Program *p) {
    if (p->host) return 1;
    const Glsl *v = &p->vertex, *f = &p->fragment;
    uint32_t count = 12 + (uint32_t)(v->input_numbers + p->varying_count + v->const_count + v->count * 5
                                     + f->const_count + f->count * 5), cubes = 0;
    p->host = new_name(2);
    uint32_t *w = p->host ? delta_host3d_command(HOST_PROGRAM, count) : NULL;
    if (!w) return lost();
    for (int i = 0; i < p->sampler_count; i++) if (p->samplers[i].cube) cubes |= 1u << i;
    int more = (delta_host3d_features() & HOST_FLAT) != 0;
    const uint32_t head[12] = {
        p->host, (uint32_t)p->numbers, (uint32_t)p->sampler_count, cubes, (uint32_t)p->varying_count,
        (uint32_t)v->temps, (uint32_t)v->input_numbers, (uint32_t)v->const_count, (uint32_t)v->count,
        (uint32_t)f->temps | (more && f->makes_depth ? 1u << 31 : 0), (uint32_t)f->const_count, (uint32_t)f->count,
    };
    memcpy(w, head, sizeof head);
    w += 12;
    for (int i = 0; i < v->input_numbers; i++) *w++ = p->slots[i];
    for (int i = 0; i < p->varying_count; i++) {
        *w++ = (p->varyings[i] & ~IS_FLAT) | (more && p->varyings[i] & IS_FLAT ? 1u << 31 : 0);
    }
    for (int i = 0; i < 2; i++) {
        const Glsl *g = i ? f : v;
        if (g->const_count) memcpy(w, g->consts, (size_t)g->const_count * 4);
        w += g->const_count;
        if (g->count) memcpy(w, g->code, (size_t)g->count * sizeof(Ins));
        w += g->count * 5;
    }
    return 1;
}

/* Memory of the program that goes with a drawing. */
typedef struct { const uint8_t *data; size_t size; uint32_t from, at; } Part;

int host_draw(Program *p, const Target *t, const Drawing *d) {
    static uint16_t *wide;
    static int wide_room;
    if (gl.host != 1) return 0;
    Surface *pictures[MOST_SAMPLERS];
    for (int i = 0; i < p->sampler_count; i++) {
        pictures[i] = gl_texture(p, i);
        if (pictures[i] && !send_surface(pictures[i])) return 0;
    }
    if (!send_program(p) || !take_target(t)) return 0;

    const Arrays *arrays = gl.array ? table_get(&gl.arrays, gl.array) : &gl.first_arrays;
    Part parts[MOST_ATTRIBS + 1];
    int count = 0, index_part = -1;
    uint32_t index_size = !d->indices ? 0 : d->type == GL_UNSIGNED_INT ? 4 : 2, index_from = NOTHING, index_at = 0;
    if (d->indices) {
        Buffer *b = table_get(&gl.buffers, arrays->indices);
        if (b && d->type != GL_UNSIGNED_BYTE) {
            size_t at = (size_t)((const uint8_t *)d->indices - b->data);
            if (at % index_size == 0) {
                if (!send_buffer(b)) return 0;
                index_from = b->host;
                index_at = (uint32_t)at;
            }
        }
        if (index_from == NOTHING) {
            const void *data = d->indices;
            if (d->type == GL_UNSIGNED_BYTE) {
                if (d->count > wide_room) {
                    free(wide);
                    wide = malloc((size_t)d->count * 2);
                    wide_room = wide ? d->count : 0;
                    if (!wide) { gl_fault(GL_OUT_OF_MEMORY); return 1; }
                }
                for (int i = 0; i < d->count; i++) wide[i] = ((const uint8_t *)d->indices)[i];
                data = wide;
            }
            index_part = count;
            parts[count++] = (Part){ data, (size_t)d->count * index_size, INLINE_, 0 };
        }
    }

    uint32_t places[MOST_ATTRIBS][5];
    int part_of[MOST_ATTRIBS], used = 0, lowest = -1, highest = -1;
    for (int k = 0; k < p->vertex.input_numbers; k++) used |= 1 << (p->slots[k] >> 2);
    for (int i = 0; i < MOST_ATTRIBS; i++) {
        const Attribute *a = &arrays->attribute[i];
        uint32_t *place = places[i];
        memset(place, 0, sizeof places[i]);
        place[0] = NOTHING;
        part_of[i] = -1;
        if (!(used >> i & 1) || !a->on) continue;
        size_t size = (size_t)a->size * (size_t)gl_type_bytes(a->type), stride = a->stride ? (size_t)a->stride : size;
        place[2] = (uint32_t)stride;
        place[3] = a->type;
        place[4] = (uint32_t)a->size | (uint32_t)a->normalized << 8;
        if (a->buffer) {
            Buffer *b = table_get(&gl.buffers, a->buffer);
            if (!b || !send_buffer(b)) { if (gl.host != 1) return 0; continue; }
            place[0] = b->host;
            place[1] = (uint32_t)(uintptr_t)a->pointer;
            continue;
        }
        if (!a->pointer) continue;
        if (lowest < 0) {
            lowest = d->first;
            highest = d->first + d->count - 1;
            if (d->indices) {
                lowest = INT32_MAX;
                highest = 0;
                for (int k = 0; k < d->count; k++) {
                    int index = gl_index(d->indices, k, d->type);
                    if (index < lowest) lowest = index;
                    if (index > highest) highest = index;
                }
            }
            if (lowest < 0) return 1;
        }
        const uint8_t *first = (const uint8_t *)a->pointer + (size_t)lowest * stride;
        size += (size_t)(highest - lowest) * stride;
        /* Arrays that lie in each other go only once. */
        int found = -1;
        for (int k = index_part + 1; k < count; k++) {
            if (first >= parts[k].data && first < parts[k].data + stride
                && first + size <= parts[k].data + parts[k].size + stride) {
                size_t need = (size_t)(first - parts[k].data) + size;
                if (need > parts[k].size) parts[k].size = need;
                found = k;
            }
        }
        if (found < 0) { found = count; parts[count++] = (Part){ first, size, INLINE_, 0 }; }
        part_of[i] = found;
        place[1] = (uint32_t)(size_t)(first - parts[found].data) - (uint32_t)((size_t)lowest * stride);
    }

    uint32_t words = VALUES + (uint32_t)p->numbers;
    for (int i = 0; i < count; i++) {
        if (parts[i].size > HOST_HALF / 32) {
            parts[i].from = LARGE + (uint32_t)i;
            if (!SEND(HOST_BUFFER, parts[i].from, (uint32_t)parts[i].size)
                || !send_bytes(parts[i].from, parts[i].data, 0, parts[i].size)) return 0;
        } else {
            parts[i].at = words * 4;
            words += (uint32_t)((parts[i].size + 3) / 4);
        }
    }
    uint32_t *w = delta_host3d_command(HOST_DRAW_PROGRAM, words);
    if (!w) return lost();
    memset(w, 0, VALUES * 4);
    if (index_part >= 0) { index_from = parts[index_part].from; index_at = parts[index_part].at; }
    const uint32_t head[11] = {
        d->mode, (uint32_t)d->count, index_size, index_from, index_at, d->indices ? 0 : (uint32_t)d->first, p->host,
        (gl.tests_depth && t->deep ? 1u : 0) | (gl.tests_depth && t->deep && gl.depth_mask ? 2u : 0)
            | (gl.culls ? 4u : 0) | (gl.blends ? 8u : 0) | (gl.cuts ? 16u : 0)
            | (gl.tests_stencil && t->marks ? 32u : 0) | (gl.shifts && d->mode >= GL_TRIANGLES ? 64u : 0),
        gl.depth_func, gl.cull, gl.front,
    };
    memcpy(w, head, sizeof head);
    for (int i = 0; i < 4; i++) { w[FACTORS + i] = gl.blend[i]; w[FACTORS + 6 + i] = bits(gl.blend_color[i]); }
    w[FACTORS + 4] = gl.equation[0];
    w[FACTORS + 5] = gl.equation[1];
    w[21] = mask_of(t);
    w[VIEW] = (uint32_t)gl.viewport[0];
    w[VIEW + 1] = (uint32_t)(t->turned ? t->height - gl.viewport[1] - gl.viewport[3] : gl.viewport[1]);
    w[VIEW + 2] = (uint32_t)gl.viewport[2];
    w[VIEW + 3] = (uint32_t)gl.viewport[3];
    w[VIEW + 4] = bits(gl.range[0]);
    w[VIEW + 5] = bits(gl.range[1]);
    put_cut(w + CUT, t);
    for (int i = 0; i < 2; i++) {
        const Stencil *s = &gl.stencil[i];
        const uint32_t one[7] = { s->func, (uint32_t)s->ref, s->read & 0xFF, s->write & 0xFF, s->fail, s->hidden, s->pass };
        memcpy(w + STENCILS + i * 7, one, sizeof one);
    }
    w[OFFSET] = bits(gl.offset[0]);
    w[OFFSET + 1] = bits(gl.offset[1]);
    w[UNIFORMS] = (uint32_t)p->numbers;
    for (int i = 0; i < MOST_ATTRIBS; i++) {
        if (part_of[i] >= 0) {
            places[i][0] = parts[part_of[i]].from;
            places[i][1] += parts[part_of[i]].at;
        }
        memcpy(w + ATTRIBUTES + i * 5, places[i], sizeof places[i]);
        const float none[4] = { 0, 0, 0, 1 };
        memcpy(w + CONSTANTS + i * 4, arrays->attribute[i].on ? none : gl.constant[i], 16);
    }
    for (int i = 0; i < p->sampler_count; i++) {
        const Surface *s = pictures[i];
        uint32_t *to = w + PICTURES + i * 4;
        if (!s) continue;
        to[0] = s->host;
        to[1] = s->wrap_s;
        to[2] = s->wrap_t;
        if (!s->has_color) continue;
        to[3] = (s->mag == GL_LINEAR ? 1u : 0) | (s->min >= GL_NEAREST_MIPMAP_NEAREST ? 2u : 0)
              | (s->min == GL_LINEAR || s->min == GL_LINEAR_MIPMAP_NEAREST || s->min == GL_LINEAR_MIPMAP_LINEAR ? 4u : 0)
              | (s->min >= GL_NEAREST_MIPMAP_LINEAR ? 8u : 0);
    }
    if (p->numbers) memcpy(w + VALUES, p->values, (size_t)p->numbers * 4);
    for (int i = 0; i < count; i++) {
        if (parts[i].from == INLINE_) memcpy((uint8_t *)w + parts[i].at, parts[i].data, parts[i].size);
    }
    has_drawn(t);
    return 1;
}
