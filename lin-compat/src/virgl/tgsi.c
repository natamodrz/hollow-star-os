/* Translates the shaders of Mesa. Their registers have 4 numbers, ours one. See tgsi.h. */
#include "tgsi.h"
#include <ctype.h>
#include <stdlib.h>
#include <string.h>

enum { FILE_NONE, FILE_TEMP, FILE_IN, FILE_OUT, FILE_CONST, FILE_IMM, FILE_ADDR, FILE_SAMP, FILE_SV };

typedef struct {
    int file, index, moves;     /* with a register that is added */
    int moves_file, moves_index, moves_part;
    uint8_t part[4];
    int negative, absolute, mask;
} Operand;

typedef struct {
    const char *at;
    const Tgsi *about;
    const Extra *extra;
    Glsl *code;
    int room, const_room, bad;
    int constants;
    const uint8_t *units;
    /* First temporaries of the registers, and one that is free. */
    uint32_t temps, outs, addrs, zero, scratch, next;
    int temp_count, addr_count;
    uint32_t imms[1024];
    int imm_count;
    int depth;                  /* of branches and loops */
    int back[2];
} Maker;

int tgsi_columns(int layers) {
    int n = 1;
    while (n * n < layers) n *= 2;
    return n;
}

/* ---- Text ---- */

static void blanks(const char **p) { while (**p == ' ' || **p == '\t') ++*p; }
static int word_is(const char **p, const char *word) {
    blanks(p);
    size_t n = strlen(word);
    if (strncmp(*p, word, n) || isalnum((unsigned char)(*p)[n]) || (*p)[n] == '_') return 0;
    *p += n;
    return 1;
}
static int sign_is(const char **p, char sign) {
    blanks(p);
    if (**p != sign) return 0;
    ++*p;
    return 1;
}
static int number(const char **p) {
    blanks(p);
    char *end;
    long n = strtol(*p, &end, 10);
    if (end == *p) return -1;
    *p = end;
    return (int)n;
}
static const char *next_line(const char *p) {
    while (*p && *p != '\n') p++;
    return *p ? p + 1 : p;
}
static int file_of(const char **p) {
    static const struct { const char *name; int file; } files[] = {
        { "TEMP", FILE_TEMP }, { "IN", FILE_IN }, { "OUT", FILE_OUT }, { "CONST", FILE_CONST },
        { "IMM", FILE_IMM }, { "ADDR", FILE_ADDR }, { "SAMP", FILE_SAMP }, { "SV", FILE_SV },
    };
    for (size_t i = 0; i < sizeof files / sizeof *files; i++) if (word_is(p, files[i].name)) return files[i].file;
    return FILE_NONE;
}
/* `[2]`, `[0..5]`, `[0][0..5]`: the last ones count. Returns 0 if there is none. */
static int places(const char **p, int *from, int *to) {
    int found = 0;
    while (sign_is(p, '[')) {
        *from = *to = number(p);
        blanks(p);
        if (!strncmp(*p, "..", 2)) { *p += 2; *to = number(p); }
        if (*from < 0 || *to < *from || !sign_is(p, ']')) return 0;
        found = 1;
    }
    return found;
}
static int parts(const char **p, uint8_t part[4]) {
    int n = 0;
    if (**p != '.') return 0;
    ++*p;
    for (; n < 4; n++, ++*p) {
        const char *at = **p ? strchr("xyzw", **p) : NULL;
        if (!at) break;
        part[n] = (uint8_t)(at - "xyzw");
        for (int i = 0; i < 4; i++) if ("xyzw"[i] == **p) part[n] = (uint8_t)i;
    }
    return n;
}

static int read_link(const char **p, Link *link) {
    static const char *const names[] = {
        "POSITION", "COLOR", "BCOLOR", "FOG", "PSIZE", "GENERIC", "FACE", "CLIPDIST", "CLIPVERTEX",
        "TEXCOORD", "PCOORD",
    };
    *link = (Link){ .means = MEANS_OTHER };
    for (size_t i = 0; i < sizeof names / sizeof *names; i++) if (word_is(p, names[i])) { link->means = (uint8_t)i; break; }
    if (link->means == MEANS_OTHER) while (isalnum((unsigned char)**p) || **p == '_') ++*p;
    if (sign_is(p, '[')) { link->index = (uint8_t)number(p); if (!sign_is(p, ']')) return 0; }
    if (sign_is(p, ',')) link->flat = (uint8_t)word_is(p, "CONSTANT");
    return 1;
}

int tgsi_look(const char *p, Tgsi *out) {
    memset(out, 0, sizeof *out);
    if (word_is(&p, "FRAG")) out->is_fragment = 1;
    else if (!word_is(&p, "VERT")) return 0;
    for (; *p; p = next_line(p)) {
        const char *at = p;
        if (word_is(&at, "DCL")) {
            int file = file_of(&at), from = 0, to = 0;
            uint8_t part[4];
            if (!file) continue;
            if (!places(&at, &from, &to)) return 0;
            if (file == FILE_CONST && to + 1 > out->constants) out->constants = to + 1;
            if (file == FILE_SAMP) {
                if (to >= MOST_SAMPLERS) return 0;
                for (int i = from; i <= to; i++) out->pictures |= 1u << i;
            }
            if (file != FILE_IN && file != FILE_OUT) continue;
            parts(&at, part);
            if (to >= MOST_LINKS) return 0;
            Link link = { .means = MEANS_OTHER };
            if (sign_is(&at, ',') && !read_link(&at, &link)) return 0;
            for (int i = from; i <= to; i++, link.index++) (file == FILE_IN ? out->in : out->out)[i] = link;
            int *count = file == FILE_IN ? &out->ins : &out->outs;
            if (to + 1 > *count) *count = to + 1;
        } else {
            /* Which textures are cubes is only in the lines that use them. */
            const char *end = next_line(at), *use = strstr(at, "SAMP["), *cube = strstr(at, "CUBE");
            if (use && cube && use < end && cube < end) {
                use += 5;
                int unit = number(&use);
                if (unit >= 0 && unit < MOST_SAMPLERS) out->cubes |= 1u << unit;
            }
        }
    }
    return out->constants <= MOST_UNIFORMS / 4;
}

/* ---- Code ---- */

static void put(Maker *m, uint32_t op, uint32_t dst, uint32_t a, uint32_t b, uint32_t c) {
    Glsl *g = m->code;
    if (g->count >= MOST_CODE - 1) { m->bad = 1; return; }
    if (g->count == m->room) {
        int room = m->room * 2 + 256;
        void *more = realloc(g->code, (size_t)room * sizeof(Ins));
        if (!more) { m->bad = 1; return; }
        g->code = more;
        m->room = room;
    }
    g->code[g->count++] = (Ins){ op, dst, a, b, c };
}

static uint32_t constant_bits(Maker *m, uint32_t bits) {
    Glsl *g = m->code;
    for (int i = 0; i < g->const_count; i++) if (!memcmp(&g->consts[i], &bits, 4)) return IN_CONST | (uint32_t)i;
    if (g->const_count == m->const_room) {
        int room = m->const_room * 2 + 64;
        void *more = realloc(g->consts, (size_t)room * 4);
        if (!more) { m->bad = 1; return IN_CONST; }
        g->consts = more;
        m->const_room = room;
    }
    memcpy(&g->consts[g->const_count], &bits, 4);
    return IN_CONST | (uint32_t)g->const_count++;
}
static uint32_t constant(Maker *m, float x) { uint32_t v; memcpy(&v, &x, 4); return constant_bits(m, v); }

/* Free temporaries until the next line. */
static uint32_t fresh(Maker *m, uint32_t count) {
    uint32_t at = m->next;
    m->next += count;
    if (m->next > (uint32_t)m->code->temps) m->code->temps = (int)m->next;
    return at;
}
static uint32_t made(Maker *m, uint32_t op, uint32_t a, uint32_t b, uint32_t c) {
    uint32_t t = fresh(m, 1);
    put(m, op, t, a, b, c);
    return t;
}

static int read_operand(Maker *m, const char **p, Operand *o) {
    memset(o, 0, sizeof *o);
    o->negative = sign_is(p, '-');
    o->absolute = sign_is(p, '|');
    o->file = file_of(p);
    if (!o->file) return 0;
    while (sign_is(p, '[')) {
        blanks(p);
        o->moves = 0;
        if (isalpha((unsigned char)**p)) {
            uint8_t part[4];
            int to;
            o->moves = 1;
            o->moves_file = file_of(p);
            if (!places(p, &o->moves_index, &to) || parts(p, part) != 1) return 0;
            o->moves_part = part[0];
            blanks(p);
            o->index = 0;
            if (**p == '+' || **p == '-') {
                int less = *(*p)++ == '-';
                o->index = number(p);
                if (less) o->index = -o->index;
            }
        } else {
            o->index = number(p);
        }
        if (!sign_is(p, ']')) return 0;
    }
    if (**p == '(') while (**p && *(*p)++ != ')') { }
    uint8_t part[4];
    int n = parts(p, part);
    for (int i = 0; i < 4; i++) {
        o->part[i] = n == 4 ? part[i] : n ? part[i < n ? i : n - 1] : (uint8_t)i;
        if (i < n) o->mask |= 1 << part[i];
    }
    if (!n) o->mask = 15;
    if (o->absolute && !sign_is(p, '|')) return 0;
    if (!o->moves && o->index < 0) return 0;
    return !m->bad;
}

/* The first number of a file and how many registers it has. */
static uint32_t base_of(Maker *m, int file, int *count) {
    switch (file) {
    case FILE_TEMP: *count = m->temp_count; return IN_TEMP | m->temps;
    case FILE_OUT: *count = m->about->outs; return IN_TEMP | m->outs;
    case FILE_ADDR: *count = m->addr_count; return IN_TEMP | m->addrs;
    case FILE_CONST: *count = m->about->constants; return IN_UNIFORM | (uint32_t)m->constants;
    case FILE_IN: *count = m->about->ins; return IN_INPUT | (m->about->is_fragment ? FRAG_VARYINGS : 0);
    default: *count = 0; m->bad = 1; return 0;
    }
}

/* What is added to the register: numbers, not registers. */
static uint32_t moved_by(Maker *m, const Operand *o, int *more) {
    int count;
    uint32_t base = base_of(m, o->moves_file, &count);
    if (o->moves_index >= count) { m->bad = 1; return 0; }
    uint32_t t = made(m, OP_MUL, base + (uint32_t)(o->moves_index * 4 + o->moves_part), constant(m, 4), 0);
    *more = o->index * 4;
    if (*more < 0) { t = made(m, OP_ADD, t, constant(m, (float)*more), 0); *more = 0; }
    return t;
}

/* A number that the fragment shader gets from outside. */
static uint32_t fragment_input(Maker *m, int index, int part) {
    const Link *link = &m->about->in[index];
    const Extra *e = m->extra;
    int generic = link->means == MEANS_GENERIC || link->means == MEANS_TEXTURE;
    uint32_t one = constant(m, 1);
    if (link->means == MEANS_POSITION) {
        return IN_INPUT | (uint32_t)(FRAG_COORD + part);
    }
    if (link->means == MEANS_FACE) {
        if (part) return part == 3 ? one : constant(m, 0);
        return made(m, OP_SEL, IN_INPUT | FRAG_FRONT, one, constant(m, -1));
    }
    if (link->means == MEANS_POINT || (generic && link->index < 32 && e->points >> link->index & 1)) {
        if (part > 1) return part == 3 ? one : constant(m, 0);
        if (part == 0) return IN_INPUT | FRAG_POINT;
        return e->points_up ? IN_INPUT | (FRAG_POINT + 1) : made(m, OP_SUB, one, IN_INPUT | (FRAG_POINT + 1), 0);
    }
    uint32_t here = IN_INPUT | (uint32_t)(FRAG_VARYINGS + index * 4 + part);
    if (link->means == MEANS_COLOR && e->two_sides && link->index < 2) {
        uint32_t back = IN_INPUT | (uint32_t)(FRAG_VARYINGS + m->back[link->index] * 4 + part);
        return made(m, OP_SEL, IN_INPUT | FRAG_FRONT, here, back);
    }
    return here;
}

/* Where one of the four numbers of an operand is. */
static uint32_t from(Maker *m, const Operand *o, int i) {
    int part = o->part[i], count;
    uint32_t at;
    if (o->file == FILE_IMM) {
        if (o->moves || o->index >= m->imm_count) { m->bad = 1; return 0; }
        at = constant_bits(m, m->imms[o->index * 4 + part]);
    } else {
        uint32_t base = base_of(m, o->file, &count);
        if (m->bad) return 0;
        if (o->moves) {
            int more;
            uint32_t by = moved_by(m, o, &more);
            int all = count * 4 - part;
            if (all <= 0 || all > 0xFFFF || more > 0xFFFF) { m->bad = 1; return 0; }
            at = made(m, OP_LOADX, base + (uint32_t)part, by, (uint32_t)more << 16 | (uint32_t)all);
        } else {
            if (o->index >= count) { m->bad = 1; return 0; }
            at = m->about->is_fragment && o->file == FILE_IN ? fragment_input(m, o->index, part)
                                                             : base + (uint32_t)(o->index * 4 + part);
        }
    }
    if (o->absolute) at = made(m, OP_ABS, at, 0, 0);
    if (o->negative) at = made(m, OP_SUB, constant(m, 0), at, 0);
    return at;
}

static void store(Maker *m, const Operand *to, const uint32_t value[4], int limits) {
    int count;
    uint32_t base = base_of(m, to->file, &count);
    if (m->bad || (base & 0xF0000000u) != IN_TEMP || (!to->moves && to->index >= count)) { m->bad = 1; return; }
    uint32_t ready[4], by = 0;
    int more = 0;
    for (int i = 0; i < 4; i++) {
        if (!(to->mask >> i & 1)) continue;
        ready[i] = value[i];
        if (limits) ready[i] = made(m, OP_MIN, made(m, OP_MAX, ready[i], constant(m, 0), 0), constant(m, 1), 0);
        /* The register may be an operand too, and then it must not change before all are read. */
        else if (KIND_OF(ready[i]) == IN_TEMP && INDEX_OF(ready[i]) < m->scratch) ready[i] = made(m, OP_MOV, ready[i], 0, 0);
    }
    if (to->moves) by = moved_by(m, to, &more);
    for (int i = 0; i < 4; i++) {
        if (!(to->mask >> i & 1)) continue;
        if (to->moves) {
            int all = count * 4 - i;
            put(m, OP_STOREX, INDEX_OF(base) + (uint32_t)i, by, ready[i], (uint32_t)more << 16 | (uint32_t)all);
        } else {
            put(m, OP_MOV, INDEX_OF(base) + (uint32_t)(to->index * 4 + i), ready[i], 0, 0);
        }
    }
}

/* 1 if `a` and `b` compare as `function` says (0 never, 1 less ... 7 always). */
static uint32_t compared(Maker *m, int function, uint32_t a, uint32_t b) {
    switch (function) {
    case 0: return constant(m, 0);
    case 1: return made(m, OP_LT, a, b, 0);
    case 2: return made(m, OP_EQ, a, b, 0);
    case 3: return made(m, OP_LE, a, b, 0);
    case 4: return made(m, OP_LT, b, a, 0);
    case 5: return made(m, OP_NE, a, b, 0);
    case 6: return made(m, OP_LE, b, a, 0);
    default: return constant(m, 1);
    }
}

static uint32_t dot(Maker *m, const Operand *a, const Operand *b, int count) {
    uint32_t sum = made(m, OP_MUL, from(m, a, 0), from(m, b, 0), 0);
    for (int i = 1; i < count; i++) sum = made(m, OP_MAD, from(m, a, i), from(m, b, i), sum);
    return sum;
}

/* A color of sRGB as it is meant. */
static uint32_t linear(Maker *m, uint32_t x) {
    uint32_t low = made(m, OP_MUL, x, constant(m, 1 / 12.92f), 0);
    uint32_t high = made(m, OP_MUL, made(m, OP_ADD, x, constant(m, 0.055f), 0), constant(m, 1 / 1.055f), 0);
    high = made(m, OP_POW, high, constant(m, 2.4f), 0);
    return made(m, OP_SEL, made(m, OP_LE, x, constant(m, 0.04045f), 0), low, high);
}

/* A place from 0 to 1 again, for something outside. `size` is the length that comes again. */
static uint32_t kept(Maker *m, uint32_t x, int goes_on, float size) {
    if (goes_on == 0) return x;
    float all = goes_on == 2 ? 2 * size : size;
    uint32_t again = made(m, OP_MUL, made(m, OP_FRACT, made(m, OP_MUL, x, constant(m, 1 / all), 0), 0, 0), constant(m, all), 0);
    if (goes_on == 1) return again;
    /* The way back. */
    return made(m, OP_SUB, constant(m, size), made(m, OP_ABS, made(m, OP_SUB, again, constant(m, size), 0), 0, 0), 0);
}
static uint32_t between(Maker *m, uint32_t x, float low, float high) {
    return made(m, OP_MIN, made(m, OP_MAX, x, constant(m, low), 0), constant(m, high), 0);
}

/* Looks into a picture with a depth: into the two nearest layers. */
static void look_deep(Maker *m, uint32_t number, const uint32_t at[3], uint32_t out) {
    const uint16_t *size = m->extra->picture[number].size;
    const uint8_t *on = m->extra->picture[number].goes_on;
    int smooth = m->extra->picture[number].is_smooth;
    if (!size[0]) { for (uint32_t i = 0; i < 4; i++) put(m, OP_MOV, out + i, constant(m, 0), 0, 0); return; }
    float w = size[0], h = size[1], d = size[2];
    int columns = tgsi_columns(size[2]), rows = (size[2] + columns - 1) / columns;
    uint32_t x = between(m, made(m, OP_MUL, kept(m, at[0], on[0], 1), constant(m, w), 0), 0.5f, w - 0.5f);
    uint32_t y = between(m, made(m, OP_MUL, kept(m, at[1], on[1], 1), constant(m, h), 0), 0.5f, h - 0.5f);
    uint32_t z = made(m, OP_MUL, at[2], constant(m, d), 0), low = made(m, OP_FLOOR, z, 0, 0), more = 0;
    if (smooth) {
        z = made(m, OP_SUB, z, constant(m, 0.5f), 0);
        low = made(m, OP_FLOOR, z, 0, 0);
        more = made(m, OP_SUB, z, low, 0);
    }
    for (int i = 0; i <= smooth; i++) {
        uint32_t place = fresh(m, 3), seen = i ? fresh(m, 4) : out, half = constant(m, 0.5f);
        uint32_t layer = i ? made(m, OP_ADD, low, constant(m, 1), 0) : low;
        /* From the middle of a layer, so that a mirror gives whole numbers too. */
        layer = made(m, OP_FLOOR, kept(m, made(m, OP_ADD, layer, half, 0), on[2], d), 0, 0);
        layer = between(m, layer, 0, d - 1);
        uint32_t row = made(m, OP_FLOOR, made(m, OP_MUL, layer, constant(m, 1.0f / (float)columns), 0), 0, 0);
        uint32_t column = made(m, OP_SUB, layer, made(m, OP_MUL, row, constant(m, (float)columns), 0), 0);
        put(m, OP_MUL, place, made(m, OP_MAD, column, constant(m, w), x), constant(m, 1 / (w * (float)columns)), 0);
        put(m, OP_MUL, place + 1, made(m, OP_MAD, row, constant(m, h), y), constant(m, 1 / (h * (float)rows)), 0);
        put(m, OP_MOV, place + 2, constant(m, 0), 0, 0);
        put(m, OP_TEXL, seen, place, number, made(m, OP_MOV, constant(m, 0), 0, 0));
        for (uint32_t k = 0; k < 4 && i; k++) put(m, OP_MAD, out + k, more, made(m, OP_SUB, seen + k, out + k, 0), out + k);
    }
}

/* The end of a line that looks into a texture: `, SAMP[0], 2D`. */
static void look_up(Maker *m, const char *name, const char *p, const Operand *to, int limits) {
    Operand at, more[2], unit;
    int slopes = !strcmp(name, "TXD");
    if (!sign_is(&p, ',') || !read_operand(m, &p, &at)) { m->bad = 1; return; }
    for (int i = 0; i < (slopes ? 2 : 0); i++) if (!sign_is(&p, ',') || !read_operand(m, &p, &more[i])) { m->bad = 1; return; }
    if (!sign_is(&p, ',') || !read_operand(m, &p, &unit) || unit.file != FILE_SAMP || unit.moves
        || unit.index >= MOST_SAMPLERS || !(m->about->pictures >> unit.index & 1) || !sign_is(&p, ',')) { m->bad = 1; return; }
    blanks(&p);
    int shadow = !strncmp(p, "SHADOW", 6);
    if (shadow) p += 6;
    int cube = !strncmp(p, "CUBE", 4), rect = !strncmp(p, "RECT", 4), line = !strncmp(p, "1D", 2);
    int deep = !strncmp(p, "3D", 2);
    if (!deep && !cube && !rect && !line && strncmp(p, "2D", 2)) { m->bad = 1; return; }
    if (strstr(p, "ARRAY") && strstr(p, "ARRAY") < next_line(p)) { m->bad = 1; return; }
    uint32_t number = m->units[unit.index], place = fresh(m, 3), out = fresh(m, 4);
    uint32_t w = from(m, &at, 3), scale = IN_UNIFORM | (U_SCALES + number * 2);
    int divides = !strcmp(name, "TXP"), size = cube || deep ? 3 : line ? 1 : 2;
    for (int i = 0; i < 3; i++) {
        uint32_t x = i < size ? from(m, &at, i) : constant(m, line && i == 1 ? 0.5f : 0);
        if (divides && i < size) x = made(m, OP_DIV, x, w, 0);
        if (rect && i < size) x = made(m, OP_MUL, x, scale + (uint32_t)i, 0);
        put(m, OP_MOV, place + (uint32_t)i, x, 0, 0);
    }
    uint32_t op = OP_TEX, level = constant(m, 0);
    if (!strcmp(name, "TXB")) { op = OP_TEXB; level = w; }
    if (!strcmp(name, "TXL")) { op = OP_TEXL; level = w; }
    if (slopes) {
        uint32_t longest = 0;
        for (int k = 0; k < 2; k++) {
            uint32_t sum = constant(m, 0);
            for (int i = 0; i < size; i++) {
                uint32_t x = from(m, &more[k], i);
                if (!rect) x = made(m, OP_DIV, x, scale + (uint32_t)(i > 1 ? 1 : i), 0);
                sum = made(m, OP_MAD, x, x, sum);
            }
            longest = k ? made(m, OP_MAX, longest, sum, 0) : sum;
        }
        op = OP_TEXL;
        level = made(m, OP_MUL, made(m, OP_LOG2, longest, 0, 0), constant(m, 0.5f), 0);
    }
    if (!m->about->is_fragment) op = OP_TEXL;
    if (op != OP_TEX && KIND_OF(level) != IN_TEMP) level = made(m, OP_MOV, level, 0, 0);
    if (deep) look_deep(m, number, (const uint32_t[]){ place, place + 1, place + 2 }, out);
    else put(m, op, out, place, number, op == OP_TEX ? 0 : level);
    uint32_t seen[4] = { out, out + 1, out + 2, out + 3 }, value[4];
    const uint8_t *order = m->extra->picture[number].from;
    if (shadow && m->extra->picture[number].compares) {
        uint32_t depth = from(m, &at, cube ? 3 : 2);
        if (divides) depth = made(m, OP_DIV, depth, w, 0);
        depth = made(m, OP_MIN, made(m, OP_MAX, depth, constant(m, 0), 0), constant(m, 1), 0);
        seen[0] = compared(m, m->extra->picture[number].compares - 1, depth, out);
        seen[1] = seen[2] = seen[3] = seen[0];
    } else if (m->extra->picture[number].is_srgb) {
        for (int i = 0; i < 3; i++) seen[i] = linear(m, seen[i]);
    }
    for (int i = 0; i < 4; i++) value[i] = order[i] < 4 ? seen[order[i]] : constant(m, order[i] == 5 ? 1 : 0);
    store(m, to, value, limits);
}

/* Operations that do the same with each of the four numbers. */
static const struct { char name[8]; uint8_t operands, op, turned; } simple[] = {
    { "MOV", 1, OP_MOV, 0 }, { "ADD", 2, OP_ADD, 0 }, { "MUL", 2, OP_MUL, 0 }, { "MAD", 3, OP_MAD, 0 },
    { "FMA", 3, OP_MAD, 0 }, { "MIN", 2, OP_MIN, 0 }, { "MAX", 2, OP_MAX, 0 }, { "DIV", 2, OP_DIV, 0 },
    { "FRC", 1, OP_FRACT, 0 }, { "FLR", 1, OP_FLOOR, 0 }, { "CEIL", 1, OP_CEIL, 0 }, { "TRUNC", 1, OP_TRUNC, 0 },
    { "ARL", 1, OP_FLOOR, 0 }, { "SSG", 1, OP_SIGN, 0 }, { "SLT", 2, OP_LT, 0 }, { "SGE", 2, OP_LE, 1 },
    { "SEQ", 2, OP_EQ, 0 }, { "SNE", 2, OP_NE, 0 }, { "SLE", 2, OP_LE, 0 }, { "SGT", 2, OP_LT, 1 },
    /* Without whole numbers (GLSL 1.20), Mesa still names these, and means the same numbers. */
    { "UADD", 2, OP_ADD, 0 }, { "UMUL", 2, OP_MUL, 0 }, { "UMAD", 3, OP_MAD, 0 }, { "IMIN", 2, OP_MIN, 0 },
    { "IMAX", 2, OP_MAX, 0 }, { "UARL", 1, OP_FLOOR, 0 }, { "I2F", 1, OP_MOV, 0 }, { "U2F", 1, OP_MOV, 0 },
    { "F2I", 1, OP_TRUNC, 0 }, { "F2U", 1, OP_TRUNC, 0 }, { "ISLT", 2, OP_LT, 0 }, { "ISGE", 2, OP_LE, 1 },
    { "USEQ", 2, OP_EQ, 0 }, { "USNE", 2, OP_NE, 0 }, { "UCMP", 3, OP_SEL, 0 },
    { "DDX", 1, OP_DFDX, 0 }, { "DDY", 1, OP_DFDY, 0 }, { "SQRT", 1, OP_SQRT, 0 },
};
/* Those that make one number from the first part, and put it everywhere. */
static const struct { char name[8]; uint8_t operands, op; } single[] = {
    { "RSQ", 1, OP_RSQRT }, { "EX2", 1, OP_EXP2 }, { "LG2", 1, OP_LOG2 }, { "POW", 2, OP_POW },
    { "COS", 1, OP_COS }, { "SIN", 1, OP_SIN },
};

/* One line. Returns 0 behind the last one. */
static int translate(Maker *m, const char *p) {
    char name[24];
    int n = 0, limits = 0;
    blanks(&p);
    while (isdigit((unsigned char)*p)) p++;
    if (!sign_is(&p, ':')) return 1;
    blanks(&p);
    while (n < 23 && (isalnum((unsigned char)*p) || *p == '_')) name[n++] = *p++;
    name[n] = 0;
    char *end = strstr(name, "_PRECISE");
    if (end) *end = 0;
    end = strstr(name, "_SAT");
    if (end) { *end = 0; limits = 1; }
    end = strstr(name, "_FINE");
    if (end) *end = 0;
    m->next = m->scratch;
    m->code->derives |= !strcmp(name, "DDX") || !strcmp(name, "DDY") || !strcmp(name, "TEX") || !strcmp(name, "TXP") || !strcmp(name, "TXB");

    if (!strcmp(name, "END")) return 0;
    if (!strcmp(name, "RET")) { m->bad |= m->depth > 0; return 0; }
    m->depth += !strcmp(name, "IF") || !strcmp(name, "UIF") || !strcmp(name, "BGNLOOP");
    m->depth -= !strcmp(name, "ENDIF") || !strcmp(name, "ENDLOOP");
    if (!strcmp(name, "NOP")) return 1;
    static const struct { char name[8]; uint8_t op; } flow[] = {
        { "ELSE", OP_ELSE }, { "ENDIF", OP_ENDIF }, { "BGNLOOP", OP_LOOP }, { "ENDLOOP", OP_ENDLOOP },
        { "BRK", OP_BREAK }, { "CONT", OP_CONTINUE }, { "KILL", OP_KILL },
    };
    for (size_t i = 0; i < sizeof flow / sizeof *flow; i++) if (!strcmp(name, flow[i].name)) {
        if (flow[i].op == OP_KILL) m->code->kills = 1;
        put(m, flow[i].op, 0, 0, 0, 0);
        return 1;
    }
    Operand to, a[3];
    if (!strcmp(name, "IF") || !strcmp(name, "UIF")) {
        if (!read_operand(m, &p, &a[0])) m->bad = 1;
        else put(m, OP_IF, 0, from(m, &a[0], 0), 0, 0);
        return 1;
    }
    if (!strcmp(name, "KILL_IF")) {
        if (!read_operand(m, &p, &a[0])) { m->bad = 1; return 1; }
        uint32_t least = from(m, &a[0], 0);
        for (int i = 1; i < 4; i++) if (a[0].part[i] != a[0].part[i - 1]) least = made(m, OP_MIN, least, from(m, &a[0], i), 0);
        put(m, OP_IF, 0, made(m, OP_LT, least, constant(m, 0), 0), 0, 0);
        put(m, OP_KILL, 0, 0, 0, 0);
        put(m, OP_ENDIF, 0, 0, 0, 0);
        m->code->kills = 1;
        return 1;
    }
    if (!read_operand(m, &p, &to)) { m->bad = 1; return 1; }
    if (!strcmp(name, "TEX") || !strcmp(name, "TXP") || !strcmp(name, "TXB") || !strcmp(name, "TXL") || !strcmp(name, "TXD")) {
        look_up(m, name, p, &to, limits);
        return 1;
    }
    int count = 0;
    while (count < 3 && sign_is(&p, ',')) if (!read_operand(m, &p, &a[count++])) { m->bad = 1; return 1; }
    uint32_t value[4] = { 0 }, one = constant(m, 1), none = constant(m, 0);
    #define NEEDS(k) if (count < (k)) { m->bad = 1; return 1; }
    #define EACH(what) do { for (int i = 0; i < 4; i++) if (to.mask >> i & 1) value[i] = (what); goto done; } while (0)
    #define ALL(what) do { uint32_t all_ = (what); for (int i = 0; i < 4; i++) value[i] = all_; goto done; } while (0)
    for (size_t k = 0; k < sizeof simple / sizeof *simple; k++) {
        if (strcmp(name, simple[k].name)) continue;
        NEEDS(simple[k].operands)
        if (simple[k].op == OP_MOV) EACH(from(m, &a[0], i));
        for (int i = 0; i < 4; i++) {
            if (!(to.mask >> i & 1)) continue;
            uint32_t x[3] = { 0 };
            for (int j = 0; j < simple[k].operands; j++) x[j] = from(m, &a[simple[k].turned ? 1 - j : j], i);
            value[i] = made(m, simple[k].op, x[0], x[1], x[2]);
        }
        goto done;
    }
    for (size_t k = 0; k < sizeof single / sizeof *single; k++) {
        if (strcmp(name, single[k].name)) continue;
        NEEDS(single[k].operands)
        uint32_t x = from(m, &a[0], 0), y = single[k].operands > 1 ? from(m, &a[1], 0) : 0;
        if (single[k].op == OP_RSQRT) x = made(m, OP_ABS, x, 0, 0);
        ALL(made(m, single[k].op, x, y, 0));
    }
    NEEDS(1)
    if (!strcmp(name, "RCP")) ALL(made(m, OP_DIV, one, from(m, &a[0], 0), 0));
    if (!strcmp(name, "ARR") || !strcmp(name, "ROUND")) {
        /* The nearest whole number, an even one from the middle. */
        for (int i = 0; i < 4; i++) {
            if (!(to.mask >> i & 1)) continue;
            uint32_t x = from(m, &a[0], i), low = made(m, OP_FLOOR, x, 0, 0), rest = made(m, OP_SUB, x, low, 0);
            uint32_t half = constant(m, 0.5f);
            uint32_t odd = made(m, OP_FRACT, made(m, OP_MUL, low, half, 0), 0, 0);
            uint32_t up = made(m, OP_OR, made(m, OP_LT, half, rest, 0),
                               made(m, OP_AND, made(m, OP_EQ, rest, half, 0), odd, 0), 0);
            value[i] = made(m, OP_ADD, low, up, 0);
        }
        goto done;
    }
    if (!strcmp(name, "LIT")) {
        uint32_t x = from(m, &a[0], 0), y = made(m, OP_MAX, from(m, &a[0], 1), none, 0);
        uint32_t w = made(m, OP_MIN, made(m, OP_MAX, from(m, &a[0], 3), constant(m, -128), 0), constant(m, 128), 0);
        value[0] = value[3] = one;
        value[1] = made(m, OP_MAX, x, none, 0);
        value[2] = made(m, OP_SEL, made(m, OP_LT, none, x, 0), made(m, OP_POW, y, w, 0), none);
        goto done;
    }
    if (!strcmp(name, "EXP")) {
        uint32_t x = from(m, &a[0], 0), low = made(m, OP_FLOOR, x, 0, 0);
        value[0] = made(m, OP_EXP2, low, 0, 0);
        value[1] = made(m, OP_SUB, x, low, 0);
        value[2] = made(m, OP_EXP2, x, 0, 0);
        value[3] = one;
        goto done;
    }
    if (!strcmp(name, "LOG")) {
        uint32_t x = made(m, OP_ABS, from(m, &a[0], 0), 0, 0), all = made(m, OP_LOG2, x, 0, 0);
        value[0] = made(m, OP_FLOOR, all, 0, 0);
        value[1] = made(m, OP_DIV, x, made(m, OP_EXP2, value[0], 0, 0), 0);
        value[2] = all;
        value[3] = one;
        goto done;
    }
    NEEDS(2)
    if (!strcmp(name, "DP2")) ALL(dot(m, &a[0], &a[1], 2));
    if (!strcmp(name, "DP3")) ALL(dot(m, &a[0], &a[1], 3));
    if (!strcmp(name, "DP4")) ALL(dot(m, &a[0], &a[1], 4));
    if (!strcmp(name, "DST")) {
        value[0] = one;
        value[1] = made(m, OP_MUL, from(m, &a[0], 1), from(m, &a[1], 1), 0);
        value[2] = from(m, &a[0], 2);
        value[3] = from(m, &a[1], 3);
        goto done;
    }
    if (!strcmp(name, "SHL")) EACH(made(m, OP_MUL, from(m, &a[0], i), made(m, OP_EXP2, from(m, &a[1], i), 0, 0), 0));
    if (!strcmp(name, "ISHR") || !strcmp(name, "USHR")) {
        EACH(made(m, OP_FLOOR, made(m, OP_DIV, from(m, &a[0], i), made(m, OP_EXP2, from(m, &a[1], i), 0, 0), 0), 0, 0));
    }
    if (!strcmp(name, "IDIV") || !strcmp(name, "UDIV")) EACH(made(m, OP_TRUNC, made(m, OP_DIV, from(m, &a[0], i), from(m, &a[1], i), 0), 0, 0));
    NEEDS(3)
    if (!strcmp(name, "LRP")) {
        EACH(made(m, OP_MAD, from(m, &a[0], i), made(m, OP_SUB, from(m, &a[1], i), from(m, &a[2], i), 0), from(m, &a[2], i)));
    }
    if (!strcmp(name, "CMP")) {
        EACH(made(m, OP_SEL, made(m, OP_LT, from(m, &a[0], i), none, 0), from(m, &a[1], i), from(m, &a[2], i)));
    }
    m->bad = 1;
    return 1;
done:
    store(m, &to, value, limits);
    return 1;
    #undef NEEDS
    #undef EACH
    #undef ALL
}

/* ---- What is around the code ---- */

static int same(const Link *a, const Link *b) { return a->means == b->means && a->index == b->index; }

static void end_corners(Maker *m, const Extra *e, Between *b) {
    const Tgsi *t = m->about;
    int position = -1, size = -1, vertex = -1, distance[2] = { -1, -1 };
    for (int i = 0; i < t->outs; i++) {
        const Link *l = &t->out[i];
        if (l->means == MEANS_POSITION) position = i;
        if (l->means == MEANS_SIZE) size = i;
        if (l->means == MEANS_CLIP_VERTEX) vertex = i;
        if (l->means == MEANS_CLIP_DISTANCE && l->index < 2) distance[l->index] = i;
    }
    if (position < 0) { m->bad = 1; return; }
    #define OUT(i, k) (m->outs + (uint32_t)((i) * 4 + (k)))
    m->next = m->scratch;
    for (int i = 0; i < b->count; i++) {
        b->places[i] = m->zero;
        for (int k = 0; k < t->outs; k++) if (same(&t->out[k], &b->wanted[i])) b->places[i] = OUT(k, 0);
    }
    /* Distances from the planes, which the fragment shader looks at. */
    for (int i = 0; i < 8 && e->planes; i++) {
        uint32_t to = fresh(m, 1);
        if (!(e->planes >> i & 1)) { put(m, OP_MOV, to, constant(m, 1), 0, 0); continue; }
        if (distance[i / 4] >= 0) { put(m, OP_MOV, to, OUT(distance[i / 4], i % 4), 0, 0); continue; }
        uint32_t sum = constant(m, 0), keep = m->next;
        m->next = keep > m->scratch + 8 ? keep : m->scratch + 8;
        for (int k = 0; k < 4; k++) {
            sum = made(m, OP_MAD, OUT(vertex >= 0 ? vertex : position, k), IN_UNIFORM | (uint32_t)(U_PLANES + i * 4 + k), sum);
        }
        put(m, OP_MOV, to, sum, 0, 0);
        m->next = keep;
    }
    if (e->planes) for (int i = 0; i < 2; i++) b->places[b->distances + i] = m->scratch + (uint32_t)i * 4;
    for (uint32_t k = 0; k < 4; k++) {
        if (k == 1) put(m, OP_MUL, OUT_POSITION + 1, OUT(position, 1), IN_UNIFORM | U_FLIP, 0);
        else put(m, OP_MOV, OUT_POSITION + k, OUT(position, k), 0, 0);
    }
    put(m, OP_MOV, OUT_POINT_SIZE, e->sized && size >= 0 ? OUT(size, 0) : IN_UNIFORM | U_SIZE, 0, 0);
    #undef OUT
}

static void end_pixels(Maker *m, const Extra *e) {
    const Tgsi *t = m->about;
    m->next = m->scratch;
    int color = -1;
    for (int i = 0; i < t->outs; i++) if (t->out[i].means == MEANS_COLOR && t->out[i].index == 0) color = i;
    for (int i = 0; i < t->outs; i++) if (t->out[i].means == MEANS_POSITION) {
        put(m, OP_MOV, OUT_DEPTH, m->outs + (uint32_t)i * 4 + 2, 0, 0);
        m->code->makes_depth = 1;
    }
    for (uint32_t k = 0; k < 4; k++) {
        put(m, OP_MOV, OUT_COLOR + k, color < 0 ? constant(m, 0) : m->outs + (uint32_t)color * 4 + k, 0, 0);
    }
    if (e->alpha) {
        uint32_t stays = compared(m, e->alpha - 1, OUT_COLOR + 3, IN_UNIFORM | U_ALPHA);
        put(m, OP_IF, 0, made(m, OP_NOT, stays, 0, 0), 0, 0);
        put(m, OP_KILL, 0, 0, 0, 0);
        put(m, OP_ENDIF, 0, 0, 0, 0);
        m->code->kills = 1;
    }
}

Glsl *tgsi_make(const char *text, const Tgsi *about, const Extra *extra, int constants, const uint8_t *units, Between *b) {
    Maker m = { .about = about, .extra = extra, .constants = constants, .units = units };
    Glsl *g = m.code = calloc(1, sizeof *g);
    if (!g) return NULL;
    g->is_fragment = about->is_fragment;
    /* First how many registers there are, because each has its place. */
    for (const char *p = text; *p; p = next_line(p)) {
        const char *at = p;
        int first = 0, last = 0;
        if (word_is(&at, "DCL")) {
            int file = file_of(&at);
            if ((file != FILE_TEMP && file != FILE_ADDR) || !places(&at, &first, &last)) continue;
            int *count = file == FILE_TEMP ? &m.temp_count : &m.addr_count;
            if (last + 1 > *count) *count = last + 1;
        } else if (word_is(&at, "IMM")) {
            if (!places(&at, &first, &last) || last >= 256) { m.bad = 1; break; }
            blanks(&at);
            int is_float = !strncmp(at, "FLT32", 5);
            while (*at && *at != '{' && *at != '\n') at++;
            if (!sign_is(&at, '{')) { m.bad = 1; break; }
            for (int i = 0; i < 4; i++) {
                blanks(&at);
                char *end;
                uint32_t v;
                if (is_float && strncmp(at, "0x", 2)) { float x = strtof(at, &end); memcpy(&v, &x, 4); }
                else v = (uint32_t)strtoll(at, &end, 0);
                m.imms[last * 4 + i] = v;
                at = end;
                sign_is(&at, ',');
            }
            if (last + 1 > m.imm_count) m.imm_count = last + 1;
        }
    }
    m.outs = 8;
    m.temps = m.outs + (uint32_t)about->outs * 4;
    m.addrs = m.temps + (uint32_t)m.temp_count * 4;
    m.zero = m.addrs + (uint32_t)m.addr_count * 4;
    m.scratch = m.next = m.zero + 4;
    g->temps = (int)m.scratch;
    if (about->is_fragment) {
        b->count = about->ins;
        for (int i = 0; i < about->ins; i++) b->wanted[i] = about->in[i];
        for (int i = 0; i < 2 && extra->two_sides; i++) {
            m.back[i] = -1;
            for (int k = 0; k < about->ins; k++) {
                if (about->in[k].means != MEANS_COLOR || about->in[k].index != i || b->count >= MOST_LINKS - 2) continue;
                m.back[i] = b->count;
                b->wanted[b->count++] = (Link){ MEANS_BACK_COLOR, (uint8_t)i, about->in[k].flat };
            }
        }
        b->distances = b->count;
        for (int i = 0; i < 8 && extra->planes; i++) {
            if (!(extra->planes >> i & 1)) continue;
            m.next = m.scratch;
            put(&m, OP_IF, 0, made(&m, OP_LT, IN_INPUT | (uint32_t)(FRAG_VARYINGS + b->distances * 4 + i), constant(&m, 0), 0), 0, 0);
            put(&m, OP_KILL, 0, 0, 0, 0);
            put(&m, OP_ENDIF, 0, 0, 0, 0);
            g->kills = 1;
        }
        g->varying_numbers = (b->count + (extra->planes ? 2 : 0)) * 4;
        g->input_numbers = FRAG_VARYINGS + g->varying_numbers;
    } else {
        g->input_numbers = about->ins * 4;
    }
    for (const char *p = text; *p && !m.bad; p = next_line(p)) if (!translate(&m, p)) break;
    if (!m.bad) { if (about->is_fragment) end_pixels(&m, extra); else end_corners(&m, extra, b); }
    if (m.bad || g->temps > MOST_TEMPS) { tgsi_free(g); return NULL; }
    g->fine = 1;
    return g;
}

void tgsi_free(Glsl *g) {
    if (!g) return;
    free(g->code);
    free(g->consts);
    free(g);
}
