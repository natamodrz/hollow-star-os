/* A server for the virgl commands of Mesa. See virgl.h. */
#include "virgl.h"
#include "protocol.h"
#include "tgsi.h"

#include "state.h"
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define MOST_DEEP 256

/* ---- Things with a number ---- */

struct thing {
    struct thing *next;
    uint32_t name, kind;
};
struct table { struct thing *all[512]; };

static struct thing *find(const struct table *t, uint32_t name) {
    struct thing *x = name ? t->all[name % 512] : NULL;
    while (x && x->name != name) x = x->next;
    return x;
}
static void add(struct table *t, struct thing *x) {
    x->next = t->all[x->name % 512];
    t->all[x->name % 512] = x;
}
static struct thing *take_out(struct table *t, uint32_t name) {
    struct thing **at = &t->all[name % 512];
    while (*at && (*at)->name != name) at = &(*at)->next;
    struct thing *x = *at;
    if (x) *at = x->next;
    return x;
}

/* A buffer (`target` 0) or a texture. */
struct resource {
    struct thing thing;
    uint32_t target, format, width, height, depth, layers, levels;
    GLuint buffer, texture;
    int is_cube;
};

/* A state. Its words are kept as they came: the first one is the head of the command. */
struct object {
    struct thing thing;
    uint32_t count;
    char *text;                 /* of a shader */
    uint32_t size, there;
    Tgsi about;
    uint32_t words[];
};

struct program {
    struct program *next;
    uint32_t shaders[2];
    Extra extra;
    GLuint name;                /* 0 if it cannot be made */
    int constants[2], pictures, is_flat;
    uint8_t stage[MOST_SAMPLERS], unit[MOST_SAMPLERS];  /* where each texture comes from */
};

struct vertex_buffer { uint32_t stride, offset, name; };

struct context {
    struct thing thing;
    struct table objects;
    struct program *programs;
    uint32_t blend, rasterizer, depth, vertices, shaders[2];
    uint32_t color, deep;       /* surfaces */
    float view[6];
    uint32_t scissor[2], stencil_ref;
    float blend_color[4], planes[8][4];
    struct vertex_buffer buffers[MOST_ATTRIBS];
    uint32_t index_name, index_size, index_offset;
    uint32_t views[2][MOST_SAMPLERS], samplers[2][MOST_SAMPLERS];
    float *constants[2];
    uint32_t constant_count[2];
    struct vertex_buffer uniform[2];    /* a buffer instead: length in `stride` */
};

struct virgl {
    struct table resources, contexts;
    struct context *now;
    uint8_t *in, *out;
    size_t in_count, in_room, out_at, out_count, out_room;
    int dead;
};

#define RESOURCE(link, name) ((struct resource *)find(&(link)->resources, name))
#define OBJECT(link, name) ((struct object *)find(&(link)->now->objects, name))
#define BITS(x, at, count) ((x) >> (at) & ((1u << (count)) - 1))

static float real(uint32_t bits) { float x; memcpy(&x, &bits, 4); return x; }
static float limited(float x) { return x > 0 ? x < 1 ? x : 1 : 0; }

/* ---- Pixels ---- */

/* How pixels lie in the memory of Mesa. Here they are 0xAARRGGBB, or a depth and a stencil. */
struct format {
    uint8_t name, bytes, kind;
    uint8_t from[4];            /* what a shader sees of it: parts, 4 zero, 5 one */
    uint8_t srgb;
};
enum { K_BGRA, K_RGBA, K_5551, K_4444, K_565, K_R, K_A, K_RA, K_RG, K_Z16, K_Z24S8, K_Z32 };
static const struct format formats[] = {
    { F_B8G8R8A8, 4, K_BGRA, { 0, 1, 2, 3 }, 0 }, { F_B8G8R8X8, 4, K_BGRA, { 0, 1, 2, 5 }, 0 },
    { F_R8G8B8A8, 4, K_RGBA, { 0, 1, 2, 3 }, 0 }, { F_R8G8B8X8, 4, K_RGBA, { 0, 1, 2, 5 }, 0 },
    { F_B8G8R8A8_SRGB, 4, K_BGRA, { 0, 1, 2, 3 }, 1 }, { F_B8G8R8X8_SRGB, 4, K_BGRA, { 0, 1, 2, 5 }, 1 },
    { F_R8G8B8A8_SRGB, 4, K_RGBA, { 0, 1, 2, 3 }, 1 }, { F_R8G8B8X8_SRGB, 4, K_RGBA, { 0, 1, 2, 5 }, 1 },
    { F_B5G5R5A1, 2, K_5551, { 0, 1, 2, 3 }, 0 }, { F_B4G4R4A4, 2, K_4444, { 0, 1, 2, 3 }, 0 },
    { F_B5G6R5, 2, K_565, { 0, 1, 2, 5 }, 0 }, { F_L8, 1, K_R, { 0, 0, 0, 5 }, 0 },
    { F_A8, 1, K_A, { 4, 4, 4, 3 }, 0 }, { F_I8, 1, K_R, { 0, 0, 0, 0 }, 0 }, { F_L8A8, 2, K_RA, { 0, 0, 0, 3 }, 0 },
    { F_L8_SRGB, 1, K_R, { 0, 0, 0, 5 }, 1 }, { F_L8A8_SRGB, 2, K_RA, { 0, 0, 0, 3 }, 1 },
    { F_R8, 1, K_R, { 0, 4, 4, 5 }, 0 }, { F_R8G8, 2, K_RG, { 0, 1, 4, 5 }, 0 },
    { F_Z16, 2, K_Z16, { 0, 0, 0, 5 }, 0 }, { F_Z24S8, 4, K_Z24S8, { 0, 0, 0, 5 }, 0 },
    { F_Z24X8, 4, K_Z24S8, { 0, 0, 0, 5 }, 0 }, { F_Z32F, 4, K_Z32, { 0, 0, 0, 5 }, 0 },
};
static const struct format *format_of(uint32_t name) {
    for (size_t i = 0; i < sizeof formats / sizeof *formats; i++) if (formats[i].name == (name & 0xFFFFFF)) return &formats[i];
    return NULL;
}
static int is_deep(const struct format *f) { return f->kind >= K_Z16; }

static uint32_t rgba(uint32_t r, uint32_t g, uint32_t b, uint32_t a) { return a << 24 | r << 16 | g << 8 | b; }

static void read_pixels(const struct format *f, const uint8_t *p, Image *m, size_t at, uint32_t count) {
    for (uint32_t i = 0; i < count; i++, p += f->bytes, at++) {
        uint32_t v = 0;
        memcpy(&v, p, f->bytes);
        switch (f->kind) {
        case K_BGRA: break;
        case K_RGBA: v = (v & 0xFF00FF00u) | (v >> 16 & 0xFF) | (v & 0xFF) << 16; break;
        case K_5551: v = rgba((v >> 10 & 31) * 255 / 31, (v >> 5 & 31) * 255 / 31, (v & 31) * 255 / 31, (v >> 15) * 255); break;
        case K_4444: v = rgba((v >> 8 & 15) * 17, (v >> 4 & 15) * 17, (v & 15) * 17, (v >> 12) * 17); break;
        case K_565: v = rgba((v >> 11) * 255 / 31, (v >> 5 & 63) * 255 / 63, (v & 31) * 255 / 31, 255); break;
        case K_R: v = rgba(v, 0, 0, 255); break;
        case K_A: v = rgba(0, 0, 0, v); break;
        case K_RA: v = rgba(v & 0xFF, 0, 0, v >> 8); break;
        case K_RG: v = rgba(v & 0xFF, v >> 8, 0, 255); break;
        case K_Z16: m->depth[at] = (float)v / 65535; continue;
        case K_Z24S8:
            m->depth[at] = (float)(v & 0xFFFFFF) / 16777215.0f;
            if (m->stencil) m->stencil[at] = (uint8_t)(v >> 24);
            continue;
        default: m->depth[at] = limited(real(v)); continue;
        }
        m->pixels[at] = f->from[3] == 5 ? v | 0xFF000000u : v;
    }
}
static void write_pixels(const struct format *f, const Image *m, size_t at, uint32_t count, uint8_t *p) {
    for (uint32_t i = 0; i < count; i++, p += f->bytes, at++) {
        uint32_t v;
        if (is_deep(f)) {
            float z = m->depth[at];
            if (f->kind == K_Z16) v = (uint32_t)lrintf(z * 65535);
            else if (f->kind == K_Z32) memcpy(&v, &z, 4);
            else v = (uint32_t)lrint((double)z * 16777215) | (m->stencil ? (uint32_t)m->stencil[at] << 24 : 0);
        } else {
            v = m->pixels[at];
            uint32_t r = v >> 16 & 0xFF, g = v >> 8 & 0xFF, b = v & 0xFF, a = v >> 24;
            #define TO(x, most) (((x) * (most) + 127) / 255)
            switch (f->kind) {
            case K_BGRA: break;
            case K_RGBA: v = (v & 0xFF00FF00u) | r | b << 16; break;
            case K_5551: v = TO(a, 1) << 15 | TO(r, 31) << 10 | TO(g, 31) << 5 | TO(b, 31); break;
            case K_4444: v = TO(a, 15) << 12 | TO(r, 15) << 8 | TO(g, 15) << 4 | TO(b, 15); break;
            case K_565: v = TO(r, 31) << 11 | TO(g, 63) << 5 | TO(b, 31); break;
            case K_R: v = r; break;
            case K_A: v = a; break;
            case K_RA: v = r | a << 8; break;
            default: v = r | g << 8; break;
            }
            #undef TO
        }
        memcpy(p, &v, f->bytes);
    }
}

/* ---- Resources ---- */

static Surface *surface_of(const struct resource *r) { return r && r->texture ? table_get(&gl.textures, r->texture) : NULL; }
static Buffer *buffer_of(const struct resource *r) { return r && r->buffer ? table_get(&gl.buffers, r->buffer) : NULL; }

/* A picture with everything that was drawn into it. */
static Image *image_here(Surface *s, uint32_t face, uint32_t level) {
    if (!s || face >= 6 || level >= LEVELS || !s->image[face][level].width) return NULL;
    if (s->old_mips) gl_make_mips(s);
    if (s->image[face][level].there) host_fetch(s, (int)face, (int)level);
    return &s->image[face][level];
}
static void has_changed(Image *m, int from, int to) {
    m->there = 0;
    if (!m->pixels && !m->depth) return;
    if (m->from >= m->to) { m->from = from; m->to = to; }
    if (from < m->from) m->from = from;
    if (to > m->to) m->to = to;
}

static void drop_resource(struct resource *r) {
    if (r->texture) glDeleteTextures(1, &r->texture);
    if (r->buffer) glDeleteBuffers(1, &r->buffer);
    free(r);
}

static void new_resource(struct virgl *l, const uint32_t *w) {
    struct resource *r = calloc(1, sizeof *r);
    if (!r) { l->dead = 1; return; }
    r->thing.name = w[NEW_NAME];
    r->target = w[NEW_TARGET];
    r->format = w[NEW_FORMAT];
    r->width = w[NEW_WIDTH];
    r->height = w[NEW_HEIGHT] ? w[NEW_HEIGHT] : 1;
    r->depth = w[NEW_DEPTH] ? w[NEW_DEPTH] : 1;
    r->layers = w[NEW_ARRAY] ? w[NEW_ARRAY] : 1;
    r->levels = w[NEW_LEVEL] + 1;
    r->is_cube = r->target == 4;
    struct thing *old = take_out(&l->resources, r->thing.name);
    if (old) drop_resource((struct resource *)old);
    add(&l->resources, &r->thing);
    if (r->target == 0) {
        if (r->width > 1u << 30) return;
        glGenBuffers(1, &r->buffer);
        glBindBuffer(GL_ARRAY_BUFFER, r->buffer);
        glBufferData(GL_ARRAY_BUFFER, r->width, NULL, GL_DYNAMIC_DRAW);
        return;
    }
    const struct format *f = format_of(r->format);
    uint32_t wide = r->width, high = r->height, levels = r->levels;
    if (r->target == 3) {
        /* All layers in one flat picture. Smaller ones are not kept. */
        if (r->depth > MOST_DEEP || r->width > MOST_DEEP || r->height > MOST_DEEP) return;
        uint32_t columns = (uint32_t)tgsi_columns((int)r->depth);
        high *= (r->depth + columns - 1) / columns;
        wide *= columns;
        levels = 1;
    }
    if (!f || wide > MOST_SIDE || high > MOST_SIDE || (r->depth > 1 && r->target != 3) || levels > LEVELS) return;
    GLenum format = f->kind == K_Z24S8 ? GL_DEPTH_STENCIL_OES : is_deep(f) ? GL_DEPTH_COMPONENT : f->from[3] == 5 ? GL_RGB : GL_RGBA;
    GLenum type = f->kind == K_Z24S8 ? GL_UNSIGNED_INT_24_8_OES : is_deep(f) ? GL_UNSIGNED_INT : GL_UNSIGNED_BYTE;
    GLenum target = r->is_cube ? GL_TEXTURE_CUBE_MAP : GL_TEXTURE_2D;
    glActiveTexture(GL_TEXTURE0);
    glGenTextures(1, &r->texture);
    glBindTexture(target, r->texture);
    for (uint32_t k = 0; k < (r->is_cube ? 6u : 1u); k++) for (uint32_t i = 0; i < (is_deep(f) ? 1 : levels); i++) {
        uint32_t width = wide >> i ? wide >> i : 1, height = high >> i ? high >> i : 1;
        glTexImage2D(r->is_cube ? GL_TEXTURE_CUBE_MAP_POSITIVE_X + k : target, (GLint)i, (GLint)format,
                     (GLsizei)width, (GLsizei)height, 0, format, type, NULL);
    }
}

/* A part of a resource, and the bytes that go there or come from there. */
struct part { uint32_t level, stride, layer, x, y, z, w, h, d; };

/* Returns how many bytes such a part has, or 0 if it does not lie in the resource. */
static size_t check(const struct resource *r, struct part *p) {
    if (!r) return 0;
    if (r->target == 0) return p->x <= r->width && p->w <= r->width - p->x ? p->w : 0;
    const struct format *f = format_of(r->format);
    const Surface *s = surface_of(r);
    if (!f || !s || p->level >= LEVELS || !p->w || !p->h || !p->d || p->z + (uint64_t)p->d > (r->is_cube ? 6 : r->depth)) return 0;
    if (r->target == 3) {
        if (p->level || (uint64_t)p->x + p->w > r->width || (uint64_t)p->y + p->h > r->height) return 0;
    } else {
        const Image *m = &s->image[p->z][p->level];
        if ((uint64_t)p->x + p->w > (uint32_t)m->width || (uint64_t)p->y + p->h > (uint32_t)m->height) return 0;
    }
    if (!p->stride) p->stride = p->w * f->bytes;
    if (!p->layer) p->layer = p->stride * p->h;
    if (p->stride < p->w * f->bytes || p->stride > 1u << 20 || p->layer > 1u << 30) return 0;
    return (size_t)p->layer * (p->d - 1) + (size_t)p->stride * (p->h - 1) + p->w * f->bytes;
}
/* A layer of a picture with a depth is a part of the flat one: which side, and what is added. */
static uint32_t layer_at(const struct resource *r, uint32_t z, uint32_t *x, uint32_t *y) {
    *x = *y = 0;
    if (r->target != 3) return z;
    uint32_t columns = (uint32_t)tgsi_columns((int)r->depth);
    *x = z % columns * r->width;
    *y = z / columns * r->height;
    return 0;
}
static void move_in(const struct resource *r, struct part p, const uint8_t *from, size_t size) {
    size_t need = check(r, &p);
    if (!need || need > size) return;
    if (r->target == 0) {
        glBindBuffer(GL_ARRAY_BUFFER, r->buffer);
        glBufferSubData(GL_ARRAY_BUFFER, p.x, p.w, from);
        return;
    }
    const struct format *f = format_of(r->format);
    Surface *s = surface_of(r);
    for (uint32_t z = 0; z < p.d; z++) {
        /* What is replaced as a whole need not come back first. */
        uint32_t x0, y0, side = layer_at(r, p.z + z, &x0, &y0);
        Image *m = &s->image[side][p.level];
        if (p.w == (uint32_t)m->width && p.h == (uint32_t)m->height && !s->old_mips) m->there = 0;
        m = image_here(s, side, p.level);
        if (!m) return;
        for (uint32_t y = 0; y < p.h; y++) {
            read_pixels(f, from + (size_t)z * p.layer + (size_t)y * p.stride, m, (size_t)(y0 + p.y + y) * (size_t)m->width + x0 + p.x, p.w);
        }
        has_changed(m, (int)(y0 + p.y), (int)(y0 + p.y + p.h));
    }
}
static void move_out(const struct resource *r, struct part p, uint8_t *to, size_t size) {
    size_t need = check(r, &p);
    if (!need || need > size) return;
    if (r->target == 0) {
        const Buffer *b = buffer_of(r);
        if (b && p.x + (size_t)p.w <= b->size) memcpy(to, b->data + p.x, p.w);
        return;
    }
    const struct format *f = format_of(r->format);
    for (uint32_t z = 0; z < p.d; z++) {
        uint32_t x0, y0, side = layer_at(r, p.z + z, &x0, &y0);
        const Image *m = image_here(surface_of(r), side, p.level);
        if (!m) return;
        for (uint32_t y = 0; y < p.h; y++) {
            write_pixels(f, m, (size_t)(y0 + p.y + y) * (size_t)m->width + x0 + p.x, p.w, to + (size_t)z * p.layer + (size_t)y * p.stride);
        }
    }
}

/* ---- Programs ---- */

static struct program *program_for(struct virgl *l, const Extra *extra) {
    struct context *c = l->now;
    for (struct program *p = c->programs; p; p = p->next) {
        if (p->shaders[0] == c->shaders[0] && p->shaders[1] == c->shaders[1] && !memcmp(&p->extra, extra, sizeof *extra)) return p;
    }
    struct object *s[2] = { OBJECT(l, c->shaders[0]), OBJECT(l, c->shaders[1]) };
    if (!s[0] || !s[1] || !s[0]->about.outs || s[0]->about.is_fragment || !s[1]->about.is_fragment) return NULL;
    struct program *p = calloc(1, sizeof *p);
    if (!p) return NULL;
    p->shaders[0] = c->shaders[0];
    p->shaders[1] = c->shaders[1];
    p->extra = *extra;
    p->next = c->programs;
    c->programs = p;

    uint8_t units[2][MOST_SAMPLERS] = { { 0 } };
    uint32_t cubes = 0;
    for (int i = 1; i >= 0; i--) for (int k = 0; k < MOST_SAMPLERS; k++) {
        if (!(s[i]->about.pictures >> k & 1)) continue;
        if (p->pictures == MOST_SAMPLERS) return p;
        if (s[i]->about.cubes >> k & 1) cubes |= 1u << p->pictures;
        p->stage[p->pictures] = (uint8_t)i;
        p->unit[p->pictures] = (uint8_t)k;
        units[i][k] = (uint8_t)p->pictures++;
    }
    p->constants[0] = U_CONSTANTS;
    p->constants[1] = U_CONSTANTS + s[0]->about.constants * 4;
    int numbers = p->constants[1] + s[1]->about.constants * 4;
    if (numbers > MOST_UNIFORMS) return p;
    Between between = { 0 };
    Glsl *f = tgsi_make(s[1]->text, &s[1]->about, extra, p->constants[1], units[1], &between);
    Glsl *v = f && f->varying_numbers <= MOST_VARYINGS ? tgsi_make(s[0]->text, &s[0]->about, extra, p->constants[0], units[0], &between) : NULL;
    if (!v) {
        tgsi_free(f);
        if (getenv("LINUX_SHOW_SHADERS")) fprintf(stderr, "%s\n%s\n", s[0]->text, s[1]->text);
        fprintf(stderr, "linux: a shader of this program is not supported\n");
        return p;
    }

    GLuint name = glCreateProgram();
    Program *out = table_get(&gl.programs, name);
    if (!out) { tgsi_free(f); tgsi_free(v); return p; }
    v->uniform_numbers = f->uniform_numbers = numbers;
    out->vertex = *v;
    out->fragment = *f;
    free(v);
    free(f);
    out->numbers = numbers;
    out->sampler_count = p->pictures;
    for (int i = 0; i < p->pictures; i++) {
        out->samplers[i].uniform = U_UNITS + i;
        out->samplers[i].cube = cubes >> i & 1;
    }
    for (int i = 0; i < out->vertex.input_numbers && i < MOST_ATTRIBS * 4; i++) out->slots[i] = (uint8_t)i;
    out->varying_count = out->fragment.varying_numbers;
    for (int i = 0; i < out->varying_count; i++) out->varyings[i] = (uint16_t)(between.places[i / 4] + (uint32_t)i % 4);
    /* The planes come last, and are never flat. */
    for (int i = 0; i < between.count * 4; i++) {
        const Link *k = &between.wanted[i / 4];
        int is_color = k->means == MEANS_COLOR || k->means == MEANS_BACK_COLOR;
        if (k->flat || (is_color && extra->flat)) { out->varyings[i] |= IS_FLAT; p->is_flat = 1; }
    }
    out->values = calloc((size_t)numbers + 1, 4);
    out->run[0] = shade_make(&out->vertex);
    out->run[1] = shade_make(&out->fragment);
    if (!out->values || !out->run[0] || !out->run[1]) return p;
    for (int i = 0; i < MOST_SAMPLERS; i++) out->values[U_UNITS + i] = (float)i;
    out->linked = 1;
    p->name = name;
    return p;
}

static void drop_programs(struct context *c, uint32_t shader) {
    for (struct program **at = &c->programs; *at;) {
        struct program *p = *at;
        if (shader && p->shaders[0] != shader && p->shaders[1] != shader) { at = &p->next; continue; }
        *at = p->next;
        if (p->name) {
            Program *out = table_get(&gl.programs, p->name);
            /* `glDeleteProgram` leaves the constants, which usually lie behind the code. */
            if (out) { free(out->vertex.consts); free(out->fragment.consts); }
            glDeleteProgram(p->name);
        }
        free(p);
    }
}

/* ---- Drawing ---- */

/* Where drawings go now. Returns 0 if nowhere. */
static int target_of(struct virgl *l, Target *t) {
    memset(t, 0, sizeof *t);
    const struct object *o[2] = { OBJECT(l, l->now->color), OBJECT(l, l->now->deep) };
    for (int i = 0; i < 2; i++) {
        if (!o[i]) continue;
        Surface *s = surface_of(RESOURCE(l, o[i]->words[2]));
        uint32_t level = o[i]->words[4], layer = o[i]->words[5] & 0xFFFF;
        if (!s || level >= LEVELS || layer >= 6 || !s->image[layer][level].width) continue;
        Image *m = &s->image[layer][level];
        if (i == 0 && s->has_color) { t->color = s; t->picture = m; t->color_face = (int)layer; t->color_level = (int)level; }
        else if (i == 1 && s->has_depth) { t->depth = s; t->deep = m; if (s->has_stencil) { t->stencil = s; t->marks = m; } }
        else continue;
        if (!t->width || m->width < t->width) t->width = m->width;
        if (!t->height || m->height < t->height) t->height = m->height;
    }
    /* A depth of another size cannot be used together with the picture. */
    if (t->picture && t->deep && (t->deep->width != t->picture->width || t->deep->height != t->picture->height)) {
        t->depth = t->stencil = NULL;
        t->deep = t->marks = NULL;
        t->width = t->picture->width;
        t->height = t->picture->height;
    }
    if (t->color && t->color->old_mips) gl_make_mips(t->color);
    return t->width > 0;
}

/* The processor needs all pictures here, and has changed the target afterwards. */
static void draw_here(const Target *t) { if (t->picture) has_changed(t->picture, 0, t->height); }

static void clear(struct virgl *l, const uint32_t *w) {
    Target t;
    if (!target_of(l, &t)) return;
    uint32_t what = w[1];
    double depth;
    memcpy(&depth, w + 6, 8);
    for (int i = 0; i < 4; i++) { gl.clear[i] = limited(real(w[2 + i])); gl.color_mask[i] = 1; }
    gl.clear_depth = limited((float)depth);
    gl.clear_stencil = (int)w[8];
    gl.depth_mask = 1;
    gl.cuts = 0;
    gl.stencil[0].write = gl.stencil[1].write = 0xFF;
    GLbitfield mask = (what & 1 ? GL_DEPTH_BUFFER_BIT : 0u) | (what & 2 ? GL_STENCIL_BUFFER_BIT : 0u) | (what & 4 ? GL_COLOR_BUFFER_BIT : 0u);
    if (host_clear(&t, mask)) return;
    raster_clear(&t, mask);
    if (mask & GL_COLOR_BUFFER_BIT) draw_here(&t);
}

static GLenum factor(uint32_t x) {
    static const GLenum all[] = {
        GL_ZERO, GL_ONE, GL_SRC_COLOR, GL_SRC_ALPHA, GL_DST_ALPHA, GL_DST_COLOR, GL_SRC_ALPHA_SATURATE,
        GL_CONSTANT_COLOR, GL_CONSTANT_ALPHA,
    };
    static const GLenum other[] = {
        GL_ONE, GL_ZERO, GL_ONE_MINUS_SRC_COLOR, GL_ONE_MINUS_SRC_ALPHA, GL_ONE_MINUS_DST_ALPHA,
        GL_ONE_MINUS_DST_COLOR, GL_ONE, GL_ONE_MINUS_CONSTANT_COLOR, GL_ONE_MINUS_CONSTANT_ALPHA,
    };
    uint32_t i = x & 15;
    return i > 8 ? GL_ONE : (x & 16 ? other : all)[i];
}

static void set_states(struct virgl *l, const Target *t) {
    const struct context *c = l->now;
    const struct object *b = OBJECT(l, c->blend), *d = OBJECT(l, c->depth), *r = OBJECT(l, c->rasterizer);
    static const GLenum equations[8] = { GL_FUNC_ADD, GL_FUNC_SUBTRACT, GL_FUNC_REVERSE_SUBTRACT, GL_MIN_EXT, GL_MAX_EXT, GL_FUNC_ADD, GL_FUNC_ADD, GL_FUNC_ADD };
    static const GLenum changes[8] = { GL_KEEP, GL_ZERO, GL_REPLACE, GL_INCR, GL_DECR, GL_INCR_WRAP, GL_DECR_WRAP, GL_INVERT };
    uint32_t x = b ? b->words[4] : 15u << 27;
    gl.blends = x & 1;
    gl.equation[0] = equations[BITS(x, 1, 3)];
    gl.blend[0] = factor(BITS(x, 4, 5));
    gl.blend[1] = factor(BITS(x, 9, 5));
    gl.equation[1] = equations[BITS(x, 14, 3)];
    gl.blend[2] = factor(BITS(x, 17, 5));
    gl.blend[3] = factor(BITS(x, 22, 5));
    for (int i = 0; i < 4; i++) { gl.color_mask[i] = x >> (27 + i) & 1; gl.blend_color[i] = limited(c->blend_color[i]); }

    x = d ? d->words[2] : 0;
    gl.tests_depth = x & 1;
    gl.depth_mask = x >> 1 & 1;
    gl.depth_func = GL_NEVER + BITS(x, 2, 3);
    gl.tests_stencil = d && d->words[3] & 1;
    for (int i = 0; i < 2 && d; i++) {
        uint32_t s = d->words[i && d->words[4] & 1 ? 4 : 3], ref = c->stencil_ref >> (i && d->words[4] & 1 ? 8 : 0) & 0xFF;
        gl.stencil[i] = (Stencil){ GL_NEVER + BITS(s, 1, 3), (int)ref, BITS(s, 13, 8), BITS(s, 21, 8),
                                   changes[BITS(s, 4, 3)], changes[BITS(s, 10, 3)], changes[BITS(s, 7, 3)] };
    }

    x = r ? r->words[2] : 0;
    gl.culls = BITS(x, 8, 2) != 0;
    gl.cull = BITS(x, 8, 2) == 1 ? GL_FRONT : BITS(x, 8, 2) == 2 ? GL_BACK : GL_FRONT_AND_BACK;
    /* Mesa counts rows from above. */
    gl.front = x >> 15 & 1 ? GL_CW : GL_CCW;
    gl.shifts = x >> 20 & 1;
    gl.line_width = r ? real(r->words[6]) : 1;
    gl.offset[0] = r ? real(r->words[8]) : 0;
    gl.offset[1] = r ? real(r->words[7]) : 0;
    gl.cuts = x >> 14 & 1;
    if (gl.cuts) {
        int left = (int)(c->scissor[0] & 0xFFFF), low = (int)(c->scissor[0] >> 16);
        int right = (int)(c->scissor[1] & 0xFFFF), high = (int)(c->scissor[1] >> 16);
        if (right > t->width) right = t->width;
        if (high > t->height) high = t->height;
        gl.scissor[0] = left;
        gl.scissor[1] = low;
        gl.scissor[2] = right > left ? right - left : 0;
        gl.scissor[3] = high > low ? high - low : 0;
    }
    const float *v = c->view;
    float w = fabsf(v[0]), h = fabsf(v[1]);
    gl.viewport[0] = (int)lrintf(v[3] - w);
    gl.viewport[1] = (int)lrintf(v[4] - h);
    gl.viewport[2] = (int)lrintf(2 * w);
    gl.viewport[3] = (int)lrintf(2 * h);
    gl.range[0] = limited(v[5] - v[2]);
    gl.range[1] = limited(v[5] + v[2]);
}

/* What one attribute of a corner is. Returns 0 for a format that is not known. */
static int corner_format(uint32_t f, Attribute *a) {
    static const struct { uint8_t first; uint16_t type; uint8_t is_part; } all[] = {
        { F_R32F, GL_FLOAT, 0 }, { F_R16_UNORM, GL_UNSIGNED_SHORT, 1 }, { F_R16_USCALED, GL_UNSIGNED_SHORT, 0 },
        { F_R16_SNORM, GL_SHORT, 1 }, { F_R16_SSCALED, GL_SHORT, 0 }, { F_R8_UNORM, GL_UNSIGNED_BYTE, 1 },
        { F_R8_USCALED, GL_UNSIGNED_BYTE, 0 }, { F_R8_SNORM, GL_BYTE, 1 }, { F_R8_SSCALED, GL_BYTE, 0 },
    };
    for (size_t i = 0; i < sizeof all / sizeof *all; i++) {
        if (f < all[i].first || f >= all[i].first + 4u) continue;
        a->type = all[i].type;
        a->normalized = all[i].is_part;
        a->size = (int)(f - all[i].first) + 1;
        return 1;
    }
    return 0;
}

static float part_of(const uint8_t *p, int i, const Attribute *a) {
    switch (a->type) {
    case GL_BYTE: { float x = ((const int8_t *)p)[i]; return a->normalized ? (2 * x + 1) / 255 : x; }
    case GL_UNSIGNED_BYTE: return a->normalized ? (float)p[i] / 255 : p[i];
    case GL_SHORT: { int16_t v; memcpy(&v, p + i * 2, 2); return a->normalized ? (2 * (float)v + 1) / 65535 : v; }
    case GL_UNSIGNED_SHORT: { uint16_t v; memcpy(&v, p + i * 2, 2); return a->normalized ? (float)v / 65535 : v; }
    default: { float x; memcpy(&x, p + i * 4, 4); return x; }
    }
}

static void set_corners(struct virgl *l, int bias) {
    const struct context *c = l->now;
    const struct object *e = OBJECT(l, c->vertices);
    uint32_t count = e ? (e->count - 1) / 4 : 0;
    gl.array = 0;
    for (uint32_t i = 0; i < MOST_ATTRIBS; i++) {
        Attribute *a = &gl.first_arrays.attribute[i];
        a->on = 0;
        for (int k = 0; k < 4; k++) gl.constant[i][k] = k == 3;
        if (i >= count) continue;
        const uint32_t *w = e->words + 2 + i * 4;       /* offset, divisor, buffer, format */
        const struct vertex_buffer *v = w[2] < MOST_ATTRIBS ? &c->buffers[w[2]] : NULL;
        const struct resource *r = v ? RESOURCE(l, v->name) : NULL;
        const Buffer *b = buffer_of(r);
        if (!b || !corner_format(w[3], a)) continue;
        int64_t at = (int64_t)w[0] + v->offset + (int64_t)bias * v->stride;
        size_t size = (size_t)a->size * (size_t)gl_type_bytes(a->type);
        if (at < 0 || (uint64_t)at + size > b->size) continue;
        if (v->stride == 0) {
            for (int k = 0; k < a->size; k++) gl.constant[i][k] = part_of(b->data + at, k, a);
            continue;
        }
        a->on = 1;
        a->stride = (GLsizei)v->stride;
        a->pointer = (const void *)(uintptr_t)at;
        a->buffer = r->buffer;
    }
}

static void set_constants(struct virgl *l, int stage, float *to, int count) {
    const struct context *c = l->now;
    const float *from = c->constants[stage];
    uint32_t there = c->constant_count[stage];
    const Buffer *b = c->uniform[stage].name ? buffer_of(RESOURCE(l, c->uniform[stage].name)) : NULL;
    if (b) {
        size_t at = c->uniform[stage].offset, length = c->uniform[stage].stride;
        from = at <= b->size ? (const float *)(b->data + at) : NULL;
        there = from ? (uint32_t)((length < b->size - at ? length : b->size - at) / 4) : 0;
    }
    uint32_t some = there < (uint32_t)count ? there : (uint32_t)count;
    if (some) memcpy(to, from, some * 4);
    memset(to + some, 0, ((uint32_t)count - some) * 4);
}

/* The order of corners for shapes that must have their last one first, or for the edges of triangles. */
static uint32_t *new_order(uint32_t mode, uint32_t count, const Drawing *d, int last_first, int edges, uint32_t *made) {
    static uint32_t *room;
    static size_t space;
    int lines = mode < GL_TRIANGLES;
    if (count < (lines ? 2 : 3)) return NULL;
    size_t triangles = mode == GL_LINES ? count / 2 : mode == GL_LINE_LOOP ? count : lines ? count - 1 : mode == GL_TRIANGLES ? count / 3 : count - 2;
    size_t need = triangles * (lines ? 2 : edges ? 6 : 3);
    if (need > space) {
        free(room);
        room = malloc(need * 4);
        space = room ? need : 0;
        if (!room) return NULL;
    }
    uint32_t *to = room;
    for (uint32_t i = 0; i < triangles; i++) {
        uint32_t v[3] = { 0 };
        if (mode == GL_LINES) { v[0] = i * 2; v[1] = i * 2 + 1; }
        else if (lines) { v[0] = i; v[1] = (i + 1) % count; }
        else if (mode == GL_TRIANGLES) { v[0] = i * 3; v[1] = i * 3 + 1; v[2] = i * 3 + 2; }
        else if (mode == GL_TRIANGLE_STRIP) { v[0] = i + (i & 1); v[1] = i + !(i & 1); v[2] = i + 2; }
        else { v[0] = 0; v[1] = i + 1; v[2] = i + 2; }
        for (int k = 0; k < (lines ? 2 : 3); k++) v[k] = d->indices ? (uint32_t)gl_index(d->indices, (int)v[k], d->type) : v[k] + (uint32_t)d->first;
        if (lines) {
            *to++ = v[last_first];
            *to++ = v[!last_first];
        } else if (edges) {
            for (int k = 0; k < 3; k++) { *to++ = v[k]; *to++ = v[(k + 1) % 3]; }
        } else {
            for (int k = 0; k < 3; k++) *to++ = v[last_first ? (k + 2) % 3 : k];
        }
    }
    *made = (uint32_t)need;
    return room;
}

static void draw(struct virgl *l, const uint32_t *w) {
    struct context *c = l->now;
    Target t;
    uint32_t start = w[1], count = w[2], mode = w[3], indexed = w[4];
    int bias = (int)w[6];
    /* The Mac takes no more either. */
    if (count > 1u << 22 || start > 1u << 30) return;
    if (mode > GL_TRIANGLE_FAN || !count || !target_of(l, &t)) return;
    const struct object *r = OBJECT(l, c->rasterizer), *d = OBJECT(l, c->depth);
    const struct object *f = OBJECT(l, c->shaders[1]), *v = OBJECT(l, c->shaders[0]);
    if (!f || !v || (r && r->words[2] >> 3 & 1)) return;
    uint32_t raster = r ? r->words[2] : 0;

    /* Everything outside of the shaders that their code depends on. */
    Extra extra;
    memset(&extra, 0, sizeof extra);
    const struct object *view[MOST_SAMPLERS] = { 0 }, *sampler[MOST_SAMPLERS] = { 0 };
    int pictures = 0;
    for (int i = 1; i >= 0; i--) for (int k = 0; k < MOST_SAMPLERS; k++) {
        const Tgsi *about = i ? &f->about : &v->about;
        if (!(about->pictures >> k & 1) || pictures == MOST_SAMPLERS) continue;
        const struct object *a = view[pictures] = OBJECT(l, c->views[i][k]), *s = sampler[pictures] = OBJECT(l, c->samplers[i][k]);
        const struct format *form = a ? format_of(a->words[3]) : NULL;
        for (int n = 0; n < 4; n++) {
            uint32_t from = a ? BITS(a->words[6], n * 3, 3) : 4;
            extra.picture[pictures].from[n] = (uint8_t)(from < 4 && form ? form->from[from] : from > 5 ? 4 : from);
        }
        if (form && form->srgb) extra.picture[pictures].is_srgb = 1;
        if (s && s->words[2] >> 15 & 1) extra.picture[pictures].compares = (uint8_t)(1 + BITS(s->words[2], 16, 3));
        const struct resource *from = a ? RESOURCE(l, a->words[2]) : NULL;
        if (from && from->target == 3 && from->texture) {
            extra.picture[pictures].size[0] = (uint16_t)from->width;
            extra.picture[pictures].size[1] = (uint16_t)from->height;
            extra.picture[pictures].size[2] = (uint16_t)from->depth;
            for (int n = 0; n < 3; n++) {
                uint32_t wrap = s ? BITS(s->words[2], n * 3, 3) : 2;
                extra.picture[pictures].goes_on[n] = wrap == 0 ? 1 : wrap == 4 ? 2 : 0;
            }
            extra.picture[pictures].is_smooth = s && s->words[2] >> 13 & 1;
        }
        pictures++;
    }
    if (d && d->words[2] >> 8 & 1 && BITS(d->words[2], 9, 3) != 7) extra.alpha = (uint8_t)(1 + BITS(d->words[2], 9, 3));
    if (mode == GL_POINTS && r) { extra.points = r->words[4]; extra.points_up = raster >> 6 & 1; }
    extra.two_sides = raster >> 5 & 1;
    extra.flat = raster & 1;
    extra.sized = raster >> 24 & 1;
    extra.planes = r ? (uint8_t)(r->words[5] >> 24) : 0;

    struct program *p = program_for(l, &extra);
    Program *out = p && p->name ? table_get(&gl.programs, p->name) : NULL;
    if (!out) return;
    set_states(l, &t);
    if (!gl.viewport[2] || !gl.viewport[3] || (gl.cuts && (!gl.scissor[2] || !gl.scissor[3]))) return;
    if (gl.culls && gl.cull == GL_FRONT_AND_BACK && mode >= GL_TRIANGLES) return;

    float *values = out->values;
    values[U_FLIP] = c->view[1] < 0 ? -1 : 1;
    values[U_SIZE] = r ? real(r->words[3]) : 1;
    values[U_ALPHA] = d ? real(d->words[5]) : 0;
    values[U_HEIGHT] = (float)t.height;
    memcpy(values + U_PLANES, c->planes, sizeof c->planes);
    set_constants(l, 0, values + p->constants[0], p->constants[1] - p->constants[0]);
    set_constants(l, 1, values + p->constants[1], out->numbers - p->constants[1]);
    for (int i = 0; i < p->pictures; i++) {
        struct resource *from = view[i] ? RESOURCE(l, view[i]->words[2]) : NULL;
        Surface *s = surface_of(from);
        gl.bound[i][0] = gl.bound[i][1] = 0;
        if (!s) continue;
        gl.bound[i][s->is_cube] = from->texture;
        values[U_SCALES + i * 2] = 1 / (float)from->width;
        values[U_SCALES + i * 2 + 1] = 1 / (float)from->height;
        uint32_t how = sampler[i] ? sampler[i]->words[2] : 0, smaller = BITS(how, 11, 2);
        static const GLenum wraps[8] = {
            GL_REPEAT, GL_CLAMP_TO_EDGE, GL_CLAMP_TO_EDGE, GL_CLAMP_TO_EDGE,
            GL_MIRRORED_REPEAT, GL_CLAMP_TO_EDGE, GL_CLAMP_TO_EDGE, GL_CLAMP_TO_EDGE,
        };
        s->wrap_s = wraps[BITS(how, 0, 3)];
        s->wrap_t = wraps[BITS(how, 3, 3)];
        s->mag = how >> 13 & 1 ? GL_LINEAR : GL_NEAREST;
        s->min = how >> 9 & 1 ? GL_LINEAR : GL_NEAREST;
        uint32_t side = from->width > from->height ? from->width : from->height;
        /* Smaller pictures are only used if all are there. */
        if (smaller < 2 && from->levels > 1 && !(side >> from->levels)) {
            s->min = (s->min == GL_LINEAR ? GL_LINEAR_MIPMAP_NEAREST : GL_NEAREST_MIPMAP_NEAREST) + (smaller == 1 ? 2 : 0);
        }
    }

    set_corners(l, indexed ? bias : 0);
    Drawing drawing = { .mode = mode, .first = (int)start, .count = (int)count };
    if (indexed) {
        const struct resource *from = RESOURCE(l, c->index_name);
        const Buffer *b = buffer_of(from);
        /* `start` is in the offset already. */
        size_t size = c->index_size, at = c->index_offset;
        if (!b || (size != 1 && size != 2 && size != 4) || at > b->size || (size_t)count * size > b->size - at) return;
        drawing.first = 0;
        drawing.type = size == 1 ? GL_UNSIGNED_BYTE : size == 2 ? GL_UNSIGNED_SHORT : GL_UNSIGNED_INT;
        drawing.indices = b->data + at;
        gl.first_arrays.indices = from->buffer;
    }
    int edges = BITS(raster, 10, 2) == 1;
    edges = edges && mode >= GL_TRIANGLES;
    if (edges || (p->is_flat && mode != GL_POINTS)) {
        uint32_t made = 0;
        const uint32_t *order = new_order(mode, count, &drawing, p->is_flat && !(raster >> 4 & 1), edges, &made);
        if (!order) return;
        drawing = (Drawing){ .mode = edges || mode < GL_TRIANGLES ? GL_LINES : GL_TRIANGLES, .type = GL_UNSIGNED_INT, .count = (int)made, .indices = order };
        gl.first_arrays.indices = 0;
    }
    if (host_draw(out, &t, &drawing)) return;
    for (int i = 0; i < p->pictures; i++) {
        Surface *s = gl_texture(out, i);
        for (int k = 0; s && k < 6; k++) for (int n = 0; n < LEVELS; n++) if (s->image[k][n].there) host_fetch(s, k, n);
    }
    raster_draw(out, &t, &drawing);
    if (gl.color_mask[0] || gl.color_mask[1] || gl.color_mask[2] || gl.color_mask[3]) draw_here(&t);
}

/* ---- Copies ---- */

/* One picture into another, also larger, smaller or turned. */
struct box { int x, y, z, w, h, d; };

/* The same with the graphics of the Mac. */
static int copy_there(Surface *s, uint32_t from_level, struct box from, Surface *t, uint32_t to_level, struct box to,
                      int smooth, const int *cut, uint32_t mask) {
    int side = from.z, other = to.z;
    if (gl.host != 1 || side < 0 || side > 5 || other < 0 || other > 5 || from_level >= LEVELS || to_level >= LEVELS) return 0;
    const Image *in = &s->image[side][from_level], *out = &t->image[other][to_level];
    if (!in->width || !out->width) return 0;
    if (s->old_mips) gl_make_mips(s);
    if (t->old_mips) gl_make_mips(t);
    int plain = from.w == to.w && from.h == to.h;
    /* Depth and stencil go together there. */
    if (!s->has_color && (!plain || (mask & 0x10) == 0 || (s->has_stencil && (mask & 0x20) == 0))) return 0;
    int area[4] = { to.w < 0 ? to.x + to.w : to.x, to.h < 0 ? to.y + to.h : to.y, 0, 0 };
    area[2] = area[0] + abs(to.w);
    area[3] = area[1] + abs(to.h);
    const int most[4] = { 0, 0, out->width, out->height };
    for (int i = 0; i < 2; i++) {
        int low = cut && cut[i] > most[i] ? cut[i] : most[i], high = cut && cut[i + 2] < most[i + 2] ? cut[i + 2] : most[i + 2];
        if (area[i] < low) area[i] = low;
        if (area[i + 2] > high) area[i + 2] = high;
    }
    if (area[0] >= area[2] || area[1] >= area[3]) return 1;
    float across = (float)from.w / (float)to.w, up = (float)from.h / (float)to.h;
    const float edges[4] = {
        (float)from.x + (float)(area[0] - to.x) * across, (float)from.y + (float)(area[1] - to.y) * up,
        (float)from.x + (float)(area[2] - to.x) * across, (float)from.y + (float)(area[3] - to.y) * up
    };
    area[2] -= area[0];
    area[3] -= area[1];
    return host_copy(s, side, (int)from_level, edges, t, other, (int)to_level, area, smooth && !plain);
}

static void copy(struct virgl *l, uint32_t to_name, uint32_t to_level, struct box to, uint32_t from_name, uint32_t from_level,
                 struct box from, int smooth, const int *cut, uint32_t mask) {
    const struct resource *a = RESOURCE(l, from_name), *b = RESOURCE(l, to_name);
    if (!a || !b) return;
    if (a->target == 0 || b->target == 0) {
        const Buffer *in = buffer_of(a);
        if (!in || !b->buffer || from.x < 0 || to.x < 0 || from.w <= 0 || (size_t)from.x + (size_t)from.w > in->size
            || (uint64_t)to.x + (uint64_t)from.w > b->width) return;
        uint8_t *middle = malloc((size_t)from.w);
        if (!middle) return;
        memcpy(middle, in->data + from.x, (size_t)from.w);
        glBindBuffer(GL_ARRAY_BUFFER, b->buffer);
        glBufferSubData(GL_ARRAY_BUFFER, to.x, from.w, middle);
        free(middle);
        return;
    }
    Surface *s = surface_of(a), *t = surface_of(b);
    if (!s || !t || !to.w || !to.h || !from.w || !from.h || s->has_color != t->has_color) return;
    const struct format *fa = format_of(a->format), *fb = format_of(b->format);
    if (!fa || !fb) return;
    /* The same numbers mean the same. What has no alpha has 1 there, and keeps it. */
    int same = memcmp(fa->from, fb->from, 3) == 0 && (fa->kind == fb->kind || (fa->kind <= K_RGBA && fb->kind <= K_RGBA));
    int opaque = fb->from[3] == 5;
    const struct box first = from, second = to;
    for (int z = 0; z < second.d; z++) {
        uint32_t x, y;
        if (first.z + z < 0 || second.z + z < 0) return;
        from = first;
        to = second;
        from.z = (int)layer_at(a, (uint32_t)(first.z + z), &x, &y);
        from.x += (int)x;
        from.y += (int)y;
        to.z = (int)layer_at(b, (uint32_t)(second.z + z), &x, &y);
        to.x += (int)x;
        to.y += (int)y;
        if (same && copy_there(s, from_level, from, t, to_level, to, smooth, cut, mask)) continue;
        const Image *in = image_here(s, (uint32_t)from.z, from_level);
        Image *out = image_here(t, (uint32_t)to.z, to_level);
        if (!in || !out) return;
        int left = to.w < 0 ? to.x + to.w : to.x, right = to.w < 0 ? to.x : to.x + to.w;
        int low = to.h < 0 ? to.y + to.h : to.y, high = to.h < 0 ? to.y : to.y + to.h;
        if (cut) {
            if (left < cut[0]) left = cut[0];
            if (low < cut[1]) low = cut[1];
            if (right > cut[2]) right = cut[2];
            if (high > cut[3]) high = cut[3];
        }
        if (left < 0) left = 0;
        if (low < 0) low = 0;
        if (right > out->width) right = out->width;
        if (high > out->height) high = out->height;
        if (left >= right || low >= high) continue;
        float across = (float)from.w / (float)to.w, up = (float)from.h / (float)to.h;
        int plain = from.w == to.w && from.h == to.h;
        /* In case both are the same picture. */
        uint32_t *row = malloc((size_t)(right - left) * 4 + 4), *all = NULL;
        if (!row) return;
        const uint32_t *pixels = in->pixels;
        if (in == out && pixels) {
            size_t bytes = (size_t)in->width * (size_t)in->height * 4;
            all = malloc(bytes);
            if (all) { memcpy(all, pixels, bytes); pixels = all; }
        }
        #define IN(v, most) ((v) < 0 ? 0 : (v) >= (most) ? (most) - 1 : (v))
        for (int y = low; y < high; y++) {
            float fy = (float)from.y + ((float)(y - to.y) + 0.5f) * up;
            int sy = plain ? from.y + y - to.y : (int)floorf(fy);
            sy = IN(sy, in->height);
            size_t at = (size_t)y * (size_t)out->width;
            for (int x = left; x < right; x++) {
                float fx = (float)from.x + ((float)(x - to.x) + 0.5f) * across;
                int sx = plain ? from.x + x - to.x : (int)floorf(fx);
                sx = IN(sx, in->width);
                size_t k = (size_t)sy * (size_t)in->width + (size_t)sx;
                if (!pixels) {
                    if (mask & 0x10 && out->depth && in->depth) out->depth[at + (size_t)x] = in->depth[k];
                    if (mask & 0x20 && out->stencil && in->stencil) out->stencil[at + (size_t)x] = in->stencil[k];
                    continue;
                }
                uint32_t v = pixels[k];
                if (smooth && !plain) {
                    float gx = fx - 0.5f, gy = fy - 0.5f, px = gx - floorf(gx), py = gy - floorf(gy);
                    int x0 = (int)floorf(gx), y0 = (int)floorf(gy), x1 = IN(x0 + 1, in->width), y1 = IN(y0 + 1, in->height);
                    x0 = IN(x0, in->width);
                    y0 = IN(y0, in->height);
                    const uint32_t four[4] = { pixels[y0 * in->width + x0], pixels[y0 * in->width + x1], pixels[y1 * in->width + x0], pixels[y1 * in->width + x1] };
                    v = 0;
                    for (int n = 0; n < 32; n += 8) {
                        float one = (float)(four[0] >> n & 0xFF) * (1 - px) + (float)(four[1] >> n & 0xFF) * px;
                        float two = (float)(four[2] >> n & 0xFF) * (1 - px) + (float)(four[3] >> n & 0xFF) * px;
                        v |= (uint32_t)(one * (1 - py) + two * py + 0.5f) << n;
                    }
                }
                /* The parts that the formats give a meaning. */
                uint32_t parts[6] = { v >> 16 & 0xFF, v >> 8 & 0xFF, v & 0xFF, v >> 24, 0, 255 };
                if (same) v |= opaque ? 0xFF000000u : 0;
                else {
                    v = rgba(parts[fa->from[0]], parts[fa->from[1]], parts[fa->from[2]], parts[fa->from[3]]);
                    if (fb->from[3] == 5) v |= 0xFF000000u;
                }
                row[x - left] = v;
            }
            if (pixels) memcpy(out->pixels + at + (size_t)left, row, (size_t)(right - left) * 4);
        }
        #undef IN
        free(row);
        free(all);
        has_changed(out, low, high);
    }
}

/* ---- Commands ---- */

static void drop_object(struct context *c, struct object *o) {
    if (o->thing.kind == IS_SHADER) drop_programs(c, o->thing.name);
    free(o->text);
    free(o);
}

/* A shader comes in several commands if it is long. */
static void new_shader(struct virgl *l, const uint32_t *w, uint32_t count) {
    if (count < 5) return;
    struct context *c = l->now;
    uint32_t kind = w[2], place = w[3] & 0x7FFFFFFF, streams = w[5], begin = streams ? 10 + streams * 2 : 6;
    struct object *o = OBJECT(l, w[1]);
    if (kind > 1 || streams > 64 || begin > count + 1) return;
    uint32_t bytes = (count + 1 - begin) * 4;
    if (!(w[3] >> 31)) {
        if (place > 1u << 22 || o) return;
        o = calloc(1, sizeof *o);
        if (!o || !(o->text = calloc(1, (size_t)place + 5))) { free(o); return; }
        o->thing.name = w[1];
        o->thing.kind = IS_SHADER;
        o->size = place;
        add(&c->objects, &o->thing);
        place = 0;
    }
    if (!o || !o->text || o->thing.kind != IS_SHADER || place != o->there || o->there >= o->size) return;
    uint32_t some = o->size - o->there < bytes ? o->size - o->there : bytes;
    memcpy(o->text + place, w + begin, some);
    o->there += some;
    if (o->there >= o->size && !tgsi_look(o->text, &o->about)) memset(&o->about, 0, sizeof o->about);
}

static void create(struct virgl *l, const uint32_t *w, uint32_t kind, uint32_t count) {
    /* Words that each kind has at least, behind the first one. */
    static const uint8_t least[] = { [IS_BLEND] = 3, [IS_RASTERIZER] = 9, [IS_DEPTH] = 5, [IS_VERTICES] = 1, [IS_VIEW] = 6,
                                     [IS_SAMPLER] = 9, [IS_SURFACE] = 5, [IS_QUERY] = 4 };
    if (kind == IS_SHADER) { new_shader(l, w, count); return; }
    if (kind >= sizeof least || !least[kind] || count < least[kind]) return;
    struct thing *old = take_out(&l->now->objects, w[1]);
    if (old) drop_object(l->now, (struct object *)old);
    struct object *o = calloc(1, sizeof *o + (count + 1) * 4);
    if (!o) { l->dead = 1; return; }
    o->thing.name = w[1];
    o->thing.kind = kind;
    o->count = count;
    memcpy(o->words, w, (count + 1) * 4);
    add(&l->now->objects, &o->thing);
}

static void drop_context(struct context *c) {
    if (!c) return;
    drop_programs(c, 0);
    for (int i = 0; i < 512; i++) for (struct thing *x = c->objects.all[i], *next; x; x = next) {
        next = x->next;
        drop_object(c, (struct object *)x);
    }
    free(c->constants[0]);
    free(c->constants[1]);
    free(c);
}
static struct context *new_context(struct virgl *l, uint32_t name) {
    struct context *c = calloc(1, sizeof *c);
    if (!c) return NULL;
    c->thing.name = name;
    add(&l->contexts, &c->thing);
    return c;
}

/* Words that each command needs behind the first one. */
static const uint8_t least_words[] = {
    [DO_CREATE] = 1, [DO_BIND] = 1, [DO_DESTROY] = 1, [DO_VIEWPORT] = 1, [DO_FRAMEBUFFER] = 2, [DO_CLEAR] = 8, [DO_DRAW] = 12,
    [DO_WRITE] = 11, [DO_VIEWS] = 2, [DO_INDEX_BUFFER] = 1, [DO_CONSTANTS] = 2, [DO_STENCIL_REF] = 1, [DO_BLEND_COLOR] = 4,
    [DO_SCISSOR] = 1, [DO_BLIT] = 21, [DO_COPY] = 13, [DO_SAMPLERS] = 2, [DO_BEGIN_QUERY] = 1, [DO_END_QUERY] = 1,
    [DO_QUERY_RESULT] = 1, [DO_CLIP] = 32, [DO_UNIFORM_BUFFER] = 5, [DO_SET_CONTEXT] = 1, [DO_NEW_CONTEXT] = 1,
    [DO_DROP_CONTEXT] = 1, [DO_BIND_SHADER] = 2,
};

static void command(struct virgl *l, const uint32_t *w, uint32_t count) {
    struct context *c = l->now;
    uint32_t what = w[0] & 0xFF, kind = w[0] >> 8 & 0xFF;
    if (what >= sizeof least_words || count < least_words[what]) return;
    switch (what) {
    case DO_CREATE: create(l, w, kind, count); break;
    case DO_BIND:
        if (kind == IS_BLEND) c->blend = w[1];
        else if (kind == IS_RASTERIZER) c->rasterizer = w[1];
        else if (kind == IS_DEPTH) c->depth = w[1];
        else if (kind == IS_VERTICES) c->vertices = w[1];
        break;
    case DO_DESTROY: {
        struct thing *old = take_out(&c->objects, w[1]);
        if (old) drop_object(c, (struct object *)old);
        break;
    }
    case DO_BIND_SHADER: if (w[2] < 2) c->shaders[w[2]] = w[1]; break;
    case DO_VIEWPORT: if (w[1] == 0 && count >= 7) memcpy(c->view, w + 2, 24); break;
    case DO_FRAMEBUFFER:
        c->color = w[1] && count >= 3 ? w[3] : 0;
        c->deep = w[2];
        break;
    case DO_VERTEX_BUFFERS:
        memset(c->buffers, 0, sizeof c->buffers);
        for (uint32_t i = 0; i < count / 3 && i < MOST_ATTRIBS; i++) c->buffers[i] = (struct vertex_buffer){ w[1 + i * 3], w[2 + i * 3], w[3 + i * 3] };
        break;
    case DO_CLEAR: clear(l, w); break;
    case DO_DRAW: draw(l, w); break;
    case DO_WRITE: {
        struct part p = { w[2], w[4], w[5], w[6], w[7], w[8], w[9], w[10], w[11] };
        move_in(RESOURCE(l, w[1]), p, (const uint8_t *)(w + 12), (count - 11) * 4);
        break;
    }
    case DO_VIEWS: case DO_SAMPLERS:
        for (uint32_t i = 0; i + 2 < count && w[1] < 2; i++) {
            if (w[2] + (uint64_t)i < MOST_SAMPLERS) (what == DO_VIEWS ? c->views : c->samplers)[w[1]][w[2] + i] = w[3 + i];
        }
        break;
    case DO_INDEX_BUFFER:
        c->index_name = w[1];
        if (count >= 3) { c->index_size = w[2]; c->index_offset = w[3]; }
        break;
    case DO_CONSTANTS: {
        if (w[1] > 1 || w[2]) break;
        void *more = realloc(c->constants[w[1]], (count - 1) * 4);
        if (!more) break;
        c->constants[w[1]] = more;
        c->constant_count[w[1]] = count - 2;
        c->uniform[w[1]].name = 0;
        memcpy(more, w + 3, (count - 2) * 4);
        break;
    }
    case DO_UNIFORM_BUFFER: if (w[1] < 2 && !w[2]) c->uniform[w[1]] = (struct vertex_buffer){ w[4], w[3], w[5] }; break;
    case DO_STENCIL_REF: c->stencil_ref = w[1]; break;
    case DO_BLEND_COLOR: memcpy(c->blend_color, w + 1, 16); break;
    case DO_SCISSOR: if (w[1] == 0 && count >= 3) { c->scissor[0] = w[2]; c->scissor[1] = w[3]; } break;
    case DO_CLIP: memcpy(c->planes, w + 1, sizeof c->planes); break;
    case DO_BLIT: {
        const int *n = (const int *)w;
        int cut[4] = { (int)(w[2] & 0xFFFF), (int)(w[2] >> 16), (int)(w[3] & 0xFFFF), (int)(w[3] >> 16) };
        copy(l, w[4], w[5], (struct box){ n[7], n[8], n[9], n[10], n[11], n[12] },
             w[13], w[14], (struct box){ n[16], n[17], n[18], n[19], n[20], n[21] },
             BITS(w[1], 8, 2), w[1] >> 10 & 1 ? cut : NULL, w[1] & 0xFF);
        break;
    }
    case DO_COPY: {
        const int *n = (const int *)w;
        struct box from = { n[8], n[9], n[10], n[11], n[12], n[13] };
        copy(l, w[1], w[2], (struct box){ n[3], n[4], n[5], from.w, from.h, from.d }, w[6], w[7], from, 0, NULL, 0xFF);
        break;
    }
    case DO_END_QUERY: case DO_QUERY_RESULT: {
        /* Nothing counts what is seen, so everything is. */
        const struct object *q = OBJECT(l, w[1]);
        struct { uint32_t state, size; uint64_t result; } answer = { 1, 8, 1000000 };
        const struct resource *r = q ? RESOURCE(l, q->words[4]) : NULL;
        if (r) move_in(r, (struct part){ .x = q->words[3], .w = sizeof answer }, (const uint8_t *)&answer, sizeof answer);
        break;
    }
    case DO_NEW_CONTEXT: if (!find(&l->contexts, w[1])) new_context(l, w[1]); break;
    case DO_SET_CONTEXT: { struct thing *x = find(&l->contexts, w[1]); if (x) l->now = (struct context *)x; break; }
    case DO_DROP_CONTEXT: {
        struct context *old = w[1] ? (struct context *)take_out(&l->contexts, w[1]) : NULL;
        if (old && old == l->now) l->now = (struct context *)l->contexts.all[0];
        drop_context(old);
        break;
    }
    default: break;
    }
}

static void commands(struct virgl *l, const uint32_t *w, size_t count) {
    while (count) {
        uint32_t length = w[0] >> 16;
        if (length >= count) return;
        if (l->now) command(l, w, length);
        w += length + 1;
        count -= length + 1;
    }
}

/* ---- What it can do ---- */

static void allow(struct mask *m, uint32_t format) { m->bits[format / 32] |= 1u << (format % 32); }

static void fill_caps(struct caps2 *c) {
    memset(c, 0, sizeof *c);
    c->one.version = 1;
    for (size_t i = 0; i < sizeof formats / sizeof *formats; i++) {
        const struct format *f = &formats[i];
        allow(&c->one.sampler, f->name);
        if (is_deep(f)) allow(&c->one.depth, f->name);
        else if (!f->srgb) allow(&c->one.render, f->name);
        allow(&c->read, f->name);
    }
    static const uint8_t corners[] = { F_R32F, F_R16_UNORM, F_R16_USCALED, F_R16_SNORM, F_R16_SSCALED, F_R8_UNORM, F_R8_USCALED, F_R8_SNORM, F_R8_SSCALED };
    for (size_t i = 0; i < sizeof corners; i++) for (uint32_t k = 0; k < 4; k++) allow(&c->one.vertex, corners[i] + k);
    c->one.can = CAN_BLEND_SEPARATELY | CAN_COUNT | CAN_SEAMLESS;
    c->one.glsl = 120;
    c->one.targets = 1;
    c->one.shapes = 0x7F;       /* points to fans */
    c->one.viewports = 1;
    c->points[0] = c->points[2] = c->lines[0] = c->lines[2] = 1;
    c->points[1] = c->points[3] = 511;
    c->lines[1] = c->lines[3] = gl.host == 1 ? 1 : 16;
    c->lod_bias = 15;
    c->outputs = MOST_VARYINGS / 4;
    c->attributes = MOST_ATTRIBS;
    c->alignment[1] = 256;
    c->stride = 2048;
    c->side_2d = c->side_cube = MOST_SIDE;
    c->side_3d = MOST_DEEP;
    c->anisotropy = 1;
    c->samplers = MOST_SAMPLERS;
    c->version = 1;
    for (int i = 0; i < 6; i++) c->constants[i] = 448 * 16;
    snprintf(c->name, sizeof c->name, "Hollow Star OS%s", gl.host == 1 ? " (Metal)" : " (processor)");
}

/* ---- The link ---- */

static uint8_t *answer(struct virgl *l, size_t count) {
    if (l->out_at == l->out_count) l->out_at = l->out_count = 0;
    if (l->out_count + count > l->out_room) {
        size_t room = (l->out_count + count) * 3 / 2 + 256;
        uint8_t *more = realloc(l->out, room);
        if (!more) { l->dead = 1; return NULL; }
        l->out = more;
        l->out_room = room;
    }
    uint8_t *at = l->out + l->out_count;
    l->out_count += count;
    return at;
}
static void answer_words(struct virgl *l, const uint32_t *w, size_t count) {
    uint8_t *to = answer(l, count * 4);
    if (to) memcpy(to, w, count * 4);
}

/* How many bytes a message has, as far as `have` bytes tell. */
static size_t length_of(const uint32_t *w, size_t have) {
    if (have < 8) return 8;
    switch (w[1]) {
    case SAY_HELLO: return 8 + (size_t)w[0];            /* bytes: the name of the program */
    case SAY_PUT: return have < 8 + MOVE_WORDS * 4 ? 8 + MOVE_WORDS * 4 : 8 + MOVE_WORDS * 4 + (size_t)w[2 + MOVE_SIZE];
    default: return 8 + (size_t)w[0] * 4;
    }
}

static void message(struct virgl *l, const uint32_t *w, size_t size) {
    static const uint8_t least[] = { [SAY_NEW] = NEW_WORDS, [SAY_DROP] = 1, [SAY_GET] = MOVE_WORDS, [SAY_WAIT] = 2 };
    uint32_t count = w[0], what = w[1];
    w += 2;
    if (what < sizeof least && count < least[what]) { l->dead = 1; return; }
    switch (what) {
    case SAY_HELLO: break;
    case SAY_CAPS: case SAY_CAPS2: {
        static struct caps2 caps;
        fill_caps(&caps);
        uint32_t length = what == SAY_CAPS ? sizeof caps.one : sizeof caps;
        answer_words(l, (const uint32_t[]){ length + 1, what == SAY_CAPS ? 1 : 2 }, 2);
        uint8_t *to = answer(l, length);
        if (to) memcpy(to, &caps, length);
        break;
    }
    case SAY_NEW: new_resource(l, w); break;
    case SAY_DROP: {
        struct thing *old = take_out(&l->resources, w[0]);
        if (old) drop_resource((struct resource *)old);
        break;
    }
    case SAY_GET: case SAY_PUT: {
        struct part p = { w[MOVE_LEVEL], w[MOVE_STRIDE], w[MOVE_LAYER], w[MOVE_X], w[MOVE_Y], w[MOVE_Z], w[MOVE_W], w[MOVE_H], w[MOVE_D] };
        size_t bytes = w[MOVE_SIZE];
        const struct resource *r = RESOURCE(l, w[MOVE_NAME]);
        if (what == SAY_PUT) { move_in(r, p, (const uint8_t *)(w + MOVE_WORDS), bytes); break; }
        if (bytes > 1u << 30) { l->dead = 1; return; }
        uint8_t *to = answer(l, bytes);
        if (!to) return;
        memset(to, 0, bytes);
        move_out(r, p, to, bytes);
        break;
    }
    case SAY_COMMANDS: commands(l, w, size / 4 - 2); break;
    case SAY_WAIT: answer_words(l, (const uint32_t[]){ 1, SAY_WAIT, 0 }, 3); break;
    default: break;             /* newer messages, which Mesa only tries */
    }
}

int virgl_take(struct virgl *l, const void *from, size_t count) {
    if (l->dead) return 0;
    if (l->in_count + count > l->in_room) {
        size_t room = (l->in_count + count) * 3 / 2 + 4096;
        uint8_t *more = realloc(l->in, room);
        if (!more) return 0;
        l->in = more;
        l->in_room = room;
    }
    memcpy(l->in + l->in_count, from, count);
    l->in_count += count;
    size_t at = 0;
    while (!l->dead && l->in_count - at >= 8) {
        /* Data of a picture may leave the next message between two words. */
        if (at % 4) { memmove(l->in, l->in + at, l->in_count - at); l->in_count -= at; at = 0; }
        const uint32_t *w = (const uint32_t *)(void *)(l->in + at);
        size_t have = l->in_count - at, length = length_of(w, have);
        if (length > 1u << 30) l->dead = 1;
        if (have < length || l->dead) break;
        message(l, w, length);
        at += length;
    }
    memmove(l->in, l->in + at, l->in_count - at);
    l->in_count -= at;
    return !l->dead;
}

size_t virgl_give(struct virgl *l, void *to, size_t most) {
    size_t some = l->out_count - l->out_at < most ? l->out_count - l->out_at : most;
    if (some) memcpy(to, l->out + l->out_at, some);
    l->out_at += some;
    return some;
}

struct virgl *virgl_open(void) {
    static uint32_t *window;
    struct virgl *l = calloc(1, sizeof *l);
    if (!l) return NULL;
    /* Nothing draws into this window. Its size says how much can come back from the Mac at once. */
    if (!window) window = calloc(1024 * 512, 4);
    if (window) delta_gl2_set_framebuffer(window, 1024, 512);
    l->now = new_context(l, 0);
    if (!l->now) { free(l); return NULL; }
    return l;
}

void virgl_close(struct virgl *l) {
    if (!l) return;
    for (int i = 0; i < 512; i++) {
        for (struct thing *x = l->contexts.all[i], *next; x; x = next) { next = x->next; drop_context((struct context *)x); }
        for (struct thing *x = l->resources.all[i], *next; x; x = next) { next = x->next; drop_resource((struct resource *)x); }
    }
    free(l->in);
    free(l->out);
    free(l);
}
