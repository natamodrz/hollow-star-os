/* The compiler for the OpenGL ES shading language 1.00 (LGPL-2.1-or-later). See glsl.h.
 *
 * It reads the words of a shader once and writes code at the same time. A function is read again for
 * each call, with its own memory. */
#include "glsl.h"
#include <ctype.h>
#include <math.h>
#include <setjmp.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

enum { W_END, W_NAME, W_INT, W_FLOAT, W_SIGN };
typedef struct {
    int kind, line;
    int sign;           /* the characters of a sign, the last one in the lowest byte */
    int starts;         /* the first word of a line */
    int near;           /* no space before it */
    const char *text;
    float value;
} Word;
typedef struct { Word *all; int count, room; } Words;

typedef struct Macro {
    struct Macro *next;
    const char *name;
    int params;         /* -1 without parentheses */
    const char **param;
    Words body;
    int active, gone;
} Macro;

enum { B_VOID, B_FLOAT, B_INT, B_BOOL, B_SAMPLER, B_CUBE, B_STRUCT };
typedef struct Struct Struct;
typedef struct {
    uint8_t base, rows, cols;   /* a vector has 1 column, a matrix `cols` columns with `rows` numbers */
    int array;                  /* 0: none */
    const Struct *st;
} Type;
struct Struct {
    const char *name;
    int count, size;
    struct { const char *name; Type type; int at; } field[32];
};

/* A value, or a place for one. Its numbers follow each other, except for a choice like `.zx`. */
typedef struct {
    Type type;
    uint32_t base;
    uint8_t chosen, choice[4];
    uint8_t place;              /* something can be put there */
    uint8_t moves;              /* `base` counts from `range`, and `index` is added when it runs */
    uint32_t index, range, length;
} Val;

typedef struct { const char *name; Val val; } Name;
typedef struct Func {
    struct Func *next;
    const char *name;
    Type type;
    int params;
    struct { const char *name; Type type; int in, out; } param[24];
    int body;                   /* its first word, or 0 */
    int active;
} Func;

/* The function that is being written out. */
typedef struct {
    const Func *func;
    Val result;
    int wrapped;                /* its code is in a loop, which a return leaves */
    uint32_t left;              /* 1 when it returned inside of another loop */
    int loops;
} Call;

typedef struct {
    int step;                   /* first word of what `continue` must do, or 0 */
    int until;                  /* for do: the word after `while (` */
    int returns;
} Loop;

typedef struct Block { struct Block *next; } Block;

typedef struct {
    Glsl *out;
    jmp_buf stop;
    Block *blocks;
    char *free_part;
    size_t free_size;
    Macro *macros;
    Words words;
    int at;
    int code_room, const_room;
    int top;                    /* temporaries in use */
    Name *names;
    int name_count, name_room;
    Struct *structs[64];
    int struct_count;
    Func *funcs;
    Call *call;
    Loop *loop;
    int depth;
    int line;
} Compiler;

static _Noreturn void fail(Compiler *c, const char *format, ...) {
    char text[400];
    int n = snprintf(text, sizeof text, "ERROR: 0:%d: ", c->line);
    va_list list;
    va_start(list, format);
    vsnprintf(text + n, sizeof text - (size_t)n - 2, format, list);
    va_end(list);
    strcat(text, "\n");
    c->out->log = strdup(text);
    longjmp(c->stop, 1);
}

/* Memory until the end of compiling. */
static void *take(Compiler *c, size_t size) {
    size = (size + 15) & ~(size_t)15;
    if (size > c->free_size) {
        size_t room = size > 60000 ? size : 60000;
        Block *b = calloc(1, room + 16);
        if (!b) fail(c, "out of memory");
        b->next = c->blocks;
        c->blocks = b;
        c->free_part = (char *)b + 16;
        c->free_size = room;
    }
    void *out = c->free_part;
    c->free_part += size;
    c->free_size -= size;
    return out;
}

static void *grown(Compiler *c, void *old, size_t used, size_t room) {
    void *new = realloc(old, room);
    if (!new) fail(c, "out of memory");
    memset((char *)new + used, 0, room - used);
    return new;
}

/* ---- Words and the preprocessor ---- */

static void put(Compiler *c, Words *to, Word w) {
    if (to->count == to->room) {
        int room = to->room ? to->room * 2 : 32;
        if (room > 1 << 21) fail(c, "the shader is too long");
        Word *all = take(c, (size_t)room * sizeof(Word));
        if (to->count) memcpy(all, to->all, (size_t)to->count * sizeof(Word));
        to->all = all;
        to->room = room;
    }
    to->all[to->count++] = w;
}

static int two(char a, char b) { return a << 8 | b; }

static Words split(Compiler *c, const char *s) {
    Words out = { 0 };
    int line = 1, starts = 1;
    const char *end_of_last = NULL;
    for (;;) {
        if (*s == '\n') { line++; starts = 1; s++; continue; }
        if (*s == '\\' && (s[1] == '\n' || (s[1] == '\r' && s[2] == '\n'))) {
            s += s[1] == '\n' ? 2 : 3;
            line++;
            continue;
        }
        if (isspace((unsigned char)*s)) { s++; continue; }
        if (s[0] == '/' && s[1] == '/') { while (*s && *s != '\n') s++; continue; }
        if (s[0] == '/' && s[1] == '*') {
            for (s += 2; *s && !(s[0] == '*' && s[1] == '/'); s++) line += *s == '\n';
            if (*s) s += 2;
            continue;
        }
        Word w = { .line = line, .starts = starts, .text = "", .near = s == end_of_last };
        c->line = line;
        starts = 0;
        if (!*s) { w.kind = W_END; w.starts = 1; w.text = "the end"; put(c, &out, w); return out; }
        const char *from = s;
        if (isalpha((unsigned char)*s) || *s == '_') {
            while (isalnum((unsigned char)*s) || *s == '_') s++;
            w.kind = W_NAME;
        } else if (isdigit((unsigned char)*s) || (*s == '.' && isdigit((unsigned char)s[1]))) {
            char *end, *whole;
            w.kind = W_FLOAT;
            unsigned long n = strtoul(s, &whole, 0);
            w.value = strtof(s, &end);
            if (whole >= end || (s[0] == '0' && (s[1] | 32) == 'x')) {
                w.kind = W_INT;
                w.value = (float)n;
                end = whole;
                if ((*end | 32) == 'u') end++;
            }
            s = end;
            if ((*s | 32) == 'f') { s++; w.kind = W_FLOAT; }
        } else {
            static const char *const pairs = "++--+=-=*=/=<=>===!=&&||^^<<>>##";
            w.kind = W_SIGN;
            w.sign = *s++;
            for (const char *p = pairs; *p; p += 2) {
                if (p[0] == from[0] && p[1] == from[1]) { w.sign = two(p[0], p[1]); s++; break; }
            }
            if (!strchr("+-*/%<>=!&|^~?:;,.(){}[]#", from[0]) && w.sign < 256) {
                fail(c, "a shader cannot have the character '%c'", from[0]);
            }
        }
        char *text = take(c, (size_t)(s - from) + 1);
        memcpy(text, from, (size_t)(s - from));
        w.text = text;
        end_of_last = s;
        put(c, &out, w);
    }
}

static Macro *macro(Compiler *c, const char *name) {
    for (Macro *m = c->macros; m; m = m->next) {
        if (!m->gone && strcmp(m->name, name) == 0) return m;
    }
    return NULL;
}

static int is_sign(const Word *w, int sign) { return w->kind == W_SIGN && w->sign == sign; }

static void expand(Compiler *c, const Word *in, int count, Words *out, int depth) {
    if (depth > 60) fail(c, "macros inside of macros without an end");
    for (int i = 0; i < count; i++) {
        Macro *m = in[i].kind == W_NAME ? macro(c, in[i].text) : NULL;
        if (!m || m->active) {
            Word w = in[i];
            if (w.kind == W_NAME && strcmp(w.text, "__LINE__") == 0) {
                w.kind = W_INT;
                w.value = (float)w.line;
            }
            put(c, out, w);
            continue;
        }
        Words args[16] = { 0 }, body = { 0 };
        int line = in[i].line;
        c->line = line;
        if (m->params >= 0) {
            if (i + 1 >= count || !is_sign(&in[i + 1], '(')) { put(c, out, in[i]); continue; }
            int n = 0, inside = 1;
            for (i += 2; ; i++) {
                if (i >= count || in[i].kind == W_END) fail(c, "the macro %s has no ')'", m->name);
                if (is_sign(&in[i], '(')) inside++;
                if (is_sign(&in[i], ')') && --inside == 0) break;
                if (is_sign(&in[i], ',') && inside == 1) {
                    if (++n >= 16) fail(c, "too many arguments for %s", m->name);
                    continue;
                }
                put(c, &args[n], in[i]);
            }
            if (n + 1 != m->params && !(m->params == 0 && n == 0 && args[0].count == 0)) {
                fail(c, "wrong number of arguments for the macro %s", m->name);
            }
        }
        for (int k = 0; k < m->body.count; k++) {
            Word w = m->body.all[k];
            int found = -1;
            for (int p = 0; w.kind == W_NAME && p < m->params; p++) {
                if (strcmp(m->param[p], w.text) == 0) found = p;
            }
            int joins = k + 1 < m->body.count && is_sign(&m->body.all[k + 1], two('#', '#'));
            if (is_sign(&w, two('#', '#'))) {
                /* Joins the words before and behind it. */
                Word next = ++k < m->body.count ? m->body.all[k] : (Word){ .text = "" };
                for (int p = 0; p < m->params; p++) {
                    if (next.kind == W_NAME && strcmp(m->param[p], next.text) == 0 && args[p].count) {
                        next = args[p].all[0];
                    }
                }
                if (!body.count) continue;
                Word *last = &body.all[body.count - 1];
                char *text = take(c, strlen(last->text) + strlen(next.text) + 1);
                strcpy(text, last->text);
                strcat(text, next.text);
                last->text = text;
                continue;
            }
            w.line = line;
            if (found < 0) put(c, &body, w);
            else if (joins) for (int j = 0; j < args[found].count; j++) put(c, &body, args[found].all[j]);
            else expand(c, args[found].all, args[found].count, &body, depth + 1);
        }
        for (int k = 0; k < body.count; k++) body.all[k].line = line;
        m->active = 1;
        expand(c, body.all, body.count, out, depth + 1);
        m->active = 0;
    }
}

static void define(Compiler *c, const char *name, Words body) {
    Macro *m = macro(c, name);
    if (m) m->gone = 1;
    m = take(c, sizeof *m);
    *m = (Macro){ .next = c->macros, .name = name, .params = -1, .body = body };
    c->macros = m;
}

static void define_number(Compiler *c, const char *name, int value) {
    Words body = { 0 };
    char *text = take(c, 16);
    snprintf(text, 16, "%d", value);
    put(c, &body, (Word){ .kind = W_INT, .value = (float)value, .text = text });
    define(c, name, body);
}

/* The number of a condition of #if. */
static long condition(Compiler *c, const Word *w, int *at, int least) {
    long a;
    if (is_sign(&w[*at], '!')) { ++*at; a = !condition(c, w, at, 20); }
    else if (is_sign(&w[*at], '-')) { ++*at; a = -condition(c, w, at, 20); }
    else if (is_sign(&w[*at], '+')) { ++*at; a = condition(c, w, at, 20); }
    else if (is_sign(&w[*at], '~')) { ++*at; a = ~condition(c, w, at, 20); }
    else if (is_sign(&w[*at], '(')) {
        ++*at;
        a = condition(c, w, at, 0);
        if (!is_sign(&w[*at], ')')) fail(c, "')' is missing after #if");
        ++*at;
    } else if (w[*at].kind == W_INT) a = (long)w[(*at)++].value;
    else if (w[*at].kind == W_NAME) { ++*at; a = 0; }
    else fail(c, "a condition after #if is missing");
    static const struct { int sign, level; } signs[] = {
        { '|' << 8 | '|', 1 }, { '&' << 8 | '&', 2 }, { '|', 3 }, { '^', 4 }, { '&', 5 },
        { '=' << 8 | '=', 6 }, { '!' << 8 | '=', 6 }, { '<', 7 }, { '>', 7 }, { '<' << 8 | '=', 7 },
        { '>' << 8 | '=', 7 }, { '<' << 8 | '<', 8 }, { '>' << 8 | '>', 8 }, { '+', 9 }, { '-', 9 },
        { '*', 10 }, { '/', 10 }, { '%', 10 },
    };
    for (;;) {
        int level = 0, sign = w[*at].kind == W_SIGN ? w[*at].sign : 0;
        for (size_t i = 0; i < sizeof signs / sizeof signs[0]; i++) {
            if (signs[i].sign == sign) level = signs[i].level;
        }
        if (!level || level <= least) return a;
        ++*at;
        long b = condition(c, w, at, level);
        switch (sign) {
        case '|' << 8 | '|': a = a || b; break;
        case '&' << 8 | '&': a = a && b; break;
        case '|': a |= b; break;
        case '^': a ^= b; break;
        case '&': a &= b; break;
        case '=' << 8 | '=': a = a == b; break;
        case '!' << 8 | '=': a = a != b; break;
        case '<': a = a < b; break;
        case '>': a = a > b; break;
        case '<' << 8 | '=': a = a <= b; break;
        case '>' << 8 | '=': a = a >= b; break;
        case '<' << 8 | '<': a = b < 0 || b > 31 ? 0 : a << b; break;
        case '>' << 8 | '>': a = b < 0 || b > 31 ? 0 : a >> b; break;
        case '+': a += b; break;
        case '-': a -= b; break;
        case '*': a *= b; break;
        default:
            if (!b) fail(c, "division by zero after #if");
            a = sign == '/' ? a / b : a % b;
        }
    }
}

static int holds(Compiler *c, const Word *w, int count) {
    Words known = { 0 }, all = { 0 };
    for (int i = 0; i < count; i++) {
        if (w[i].kind == W_NAME && strcmp(w[i].text, "defined") == 0) {
            int round = i + 1 < count && is_sign(&w[i + 1], '(');
            i += round ? 2 : 1;
            if (i >= count) fail(c, "a name after 'defined' is missing");
            put(c, &known, (Word){ .kind = W_INT, .value = macro(c, w[i].text) != NULL, .text = "" });
            i += round;
        } else {
            put(c, &known, w[i]);
        }
    }
    expand(c, known.all, known.count, &all, 0);
    put(c, &all, (Word){ .kind = W_END, .text = "" });
    int at = 0;
    long value = condition(c, all.all, &at, 0);
    if (all.all[at].kind != W_END) fail(c, "the condition after #if is wrong");
    return value != 0;
}

static void preprocess(Compiler *c, const char *source) {
    Words raw = split(c, source);
    /* Of each #if: 0 its lines count, 1 not yet, 2 not any more. */
    int state[64], depth = 0;
    int from = 0;
    while (raw.all[from].kind != W_END) {
        const Word *w = &raw.all[from];
        int to = from + 1, off = 0;
        for (int i = 0; i < depth; i++) off |= state[i];
        if (!is_sign(w, '#')) {
            /* All lines up to the next one for the preprocessor. */
            while (raw.all[to].kind != W_END && !(raw.all[to].starts && is_sign(&raw.all[to], '#'))) to++;
            if (!off) expand(c, w, to - from, &c->words, 0);
            from = to;
            continue;
        }
        while (!raw.all[to].starts) to++;
        int count = to - from - 1;
        from = to;
        c->line = w->line;
        w++;
        if (!count) continue;
        const char *what = w->kind == W_NAME ? w->text : "";
        if (!strcmp(what, "if") || !strcmp(what, "ifdef") || !strcmp(what, "ifndef")) {
            if (depth == 64) fail(c, "too many #if");
            int yes = 0;
            if (!off) {
                if (what[2]) {
                    if (count < 2) fail(c, "a name after #%s is missing", what);
                    yes = (macro(c, w[1].text) != NULL) == !strcmp(what, "ifdef");
                } else {
                    yes = holds(c, w + 1, count - 1);
                }
            }
            state[depth++] = off ? 2 : !yes;
        } else if (!strcmp(what, "elif") || !strcmp(what, "else")) {
            if (!depth) fail(c, "#%s without #if", what);
            int outer = 0;
            for (int i = 0; i < depth - 1; i++) outer |= state[i];
            int *s = &state[depth - 1];
            if (*s == 0) *s = 2;
            else if (*s == 1 && !outer && (what[2] == 's' || holds(c, w + 1, count - 1))) *s = 0;
        } else if (!strcmp(what, "endif")) {
            if (!depth--) fail(c, "#endif without #if");
        } else if (off) {
            continue;
        } else if (!strcmp(what, "define")) {
            if (count < 2 || w[1].kind != W_NAME) fail(c, "a name after #define is missing");
            int i = 2, params = -1;
            const char *param[16];
            if (count > 2 && is_sign(&w[2], '(') && w[2].near) {
                params = 0;
                for (i = 3; i < count && !is_sign(&w[i], ')'); i++) {
                    if (is_sign(&w[i], ',')) continue;
                    if (w[i].kind != W_NAME || params == 16) fail(c, "the macro %s is wrong", w[1].text);
                    param[params++] = w[i].text;
                }
                if (i++ >= count) fail(c, "the macro %s has no ')'", w[1].text);
            }
            Words body = { 0 };
            for (; i < count; i++) put(c, &body, w[i]);
            define(c, w[1].text, body);
            c->macros->params = params;
            if (params > 0) {
                c->macros->param = take(c, sizeof param);
                memcpy(c->macros->param, param, sizeof param);
            }
        } else if (!strcmp(what, "undef")) {
            Macro *m = count > 1 ? macro(c, w[1].text) : NULL;
            if (m) m->gone = 1;
        } else if (!strcmp(what, "error")) {
            char text[200] = "";
            for (int i = 1; i < count; i++) {
                if (strlen(text) + strlen(w[i].text) + 2 > sizeof text) break;
                strcat(strcat(text, " "), w[i].text);
            }
            fail(c, "#error%s", text);
        } else if (!strcmp(what, "version")) {
            if (count < 2 || w[1].value > 120 || (count > 2 && !strcmp(w[2].text, "es"))) {
                fail(c, "only version 100 of the shading language is known");
            }
        } else if (strcmp(what, "extension") && strcmp(what, "pragma") && strcmp(what, "line")) {
            fail(c, "unknown: #%s", what);
        }
    }
    c->line = raw.all[from].line;
    if (depth) fail(c, "#endif is missing");
    put(c, &c->words, raw.all[from]);
}

/* ---- Code ---- */

static int emit_at(Compiler *c, int at, Ins ins) {
    Glsl *o = c->out;
    if (o->count >= MOST_CODE) fail(c, "the shader is too long");
    if (o->count == c->code_room) {
        int room = c->code_room ? c->code_room * 2 : 256;
        o->code = grown(c, o->code, (size_t)o->count * sizeof(Ins), (size_t)room * sizeof(Ins));
        c->code_room = room;
    }
    memmove(o->code + at + 1, o->code + at, (size_t)(o->count - at) * sizeof(Ins));
    o->code[at] = ins;
    return o->count++;
}

static void emit(Compiler *c, uint32_t op, uint32_t dst, uint32_t a, uint32_t b, uint32_t d) {
    emit_at(c, c->out->count, (Ins){ op, dst, a, b, d });
}

static uint32_t temps(Compiler *c, int count) {
    uint32_t first = (uint32_t)c->top;
    c->top += count;
    if (c->top > MOST_TEMPS) fail(c, "the shader needs too much memory");
    if (c->top > c->out->temps) c->out->temps = c->top;
    return first;
}

/* Constants that follow each other. */
static uint32_t constants(Compiler *c, const float *values, int count) {
    Glsl *o = c->out;
    for (int i = 0; i + count <= o->const_count; i++) {
        if (memcmp(o->consts + i, values, (size_t)count * 4) == 0) return IN_CONST | (uint32_t)i;
    }
    if (o->const_count + count > c->const_room) {
        int room = (o->const_count + count) * 2 + 64;
        if (room > 1 << 18) fail(c, "too many constants");
        o->consts = grown(c, o->consts, (size_t)o->const_count * 4, (size_t)room * 4);
        c->const_room = room;
    }
    memcpy(o->consts + o->const_count, values, (size_t)count * 4);
    o->const_count += count;
    return IN_CONST | (uint32_t)(o->const_count - count);
}

static uint32_t number(Compiler *c, float value) { return constants(c, &value, 1); }

static int known(Compiler *c, uint32_t from, float *value) {
    if (KIND_OF(from) != IN_CONST) return 0;
    *value = c->out->consts[INDEX_OF(from)];
    return 1;
}

static int fold(uint32_t op, float a, float b, float d, float *out) {
    switch (op) {
    case OP_MOV: *out = a; break;
    case OP_ADD: *out = a + b; break;
    case OP_SUB: *out = a - b; break;
    case OP_MUL: *out = a * b; break;
    case OP_DIV: if (b == 0) return 0; *out = a / b; break;
    case OP_MAD: *out = a * b + d; break;
    case OP_MIN: *out = b < a ? b : a; break;
    case OP_MAX: *out = a < b ? b : a; break;
    case OP_ABS: *out = fabsf(a); break;
    case OP_FLOOR: *out = floorf(a); break;
    case OP_CEIL: *out = ceilf(a); break;
    case OP_TRUNC: *out = truncf(a); break;
    case OP_FRACT: *out = a - floorf(a); break;
    case OP_SQRT: if (a < 0) return 0; *out = sqrtf(a); break;
    case OP_RSQRT: if (a <= 0) return 0; *out = 1 / sqrtf(a); break;
    case OP_SIN: *out = sinf(a); break;
    case OP_COS: *out = cosf(a); break;
    case OP_TAN: *out = tanf(a); break;
    case OP_POW: if (a <= 0) return 0; *out = powf(a, b); break;
    case OP_EXP: *out = expf(a); break;
    case OP_EXP2: *out = powf(2, a); break;
    case OP_LOG: if (a <= 0) return 0; *out = logf(a); break;
    case OP_LT: *out = a < b; break;
    case OP_LE: *out = a <= b; break;
    case OP_EQ: *out = a == b; break;
    case OP_NE: *out = a != b; break;
    case OP_AND: *out = a != 0 && b != 0; break;
    case OP_OR: *out = a != 0 || b != 0; break;
    case OP_NOT: *out = a == 0; break;
    case OP_SEL: *out = a != 0 ? b : d; break;
    case OP_SIGN: *out = (float)((a > 0) - (a < 0)); break;
    default: return 0;
    }
    return 1;
}

static int numbers_used(uint32_t op) {
    if (op == OP_MAD || op == OP_SEL) return 3;
    switch (op) {
    case OP_ADD: case OP_SUB: case OP_MUL: case OP_DIV: case OP_MIN: case OP_MAX: case OP_ATAN2:
    case OP_POW: case OP_LT: case OP_LE: case OP_EQ: case OP_NE: case OP_AND: case OP_OR:
        return 2;
    default:
        return 1;
    }
}

/* One number that does not need code because it is known or is one of the others. */
static int simple(Compiler *c, uint32_t op, const uint32_t v[3], uint32_t *out) {
    float k[3] = { 0, 0, 0 };
    int is[3] = { 0, 0, 0 }, n = numbers_used(op), all = 1;
    for (int i = 0; i < n; i++) all &= is[i] = known(c, v[i], &k[i]);
    float value;
    if (all && fold(op, k[0], k[1], k[2], &value)) { *out = number(c, value); return 1; }
    switch (op) {
    case OP_MOV: *out = v[0]; return 1;
    case OP_ADD:
        if (is[0] && k[0] == 0) { *out = v[1]; return 1; }
        if (is[1] && k[1] == 0) { *out = v[0]; return 1; }
        break;
    case OP_SUB: if (is[1] && k[1] == 0) { *out = v[0]; return 1; } break;
    case OP_MUL:
        if (is[0] && k[0] == 1) { *out = v[1]; return 1; }
        if (is[1] && k[1] == 1) { *out = v[0]; return 1; }
        break;
    case OP_DIV: if (is[1] && k[1] == 1) { *out = v[0]; return 1; } break;
    case OP_SEL: if (is[0]) { *out = k[0] != 0 ? v[1] : v[2]; return 1; } break;
    }
    return 0;
}

static uint32_t one(Compiler *c, uint32_t op, uint32_t a, uint32_t b, uint32_t d) {
    uint32_t v[3] = { a, b, d }, out;
    if (simple(c, op, v, &out)) return out;
    out = temps(c, 1);
    emit(c, op, out, a, b, d);
    return out;
}

/* ---- Types and values ---- */

static Type type(int base, int rows, int cols) {
    return (Type){ .base = (uint8_t)base, .rows = (uint8_t)rows, .cols = (uint8_t)cols };
}
static const Type FLOAT = { .base = B_FLOAT, .rows = 1, .cols = 1 };
static const Type BOOL = { .base = B_BOOL, .rows = 1, .cols = 1 };
static const Type INT = { .base = B_INT, .rows = 1, .cols = 1 };

static int size_of(Type t) {
    int one = t.base == B_STRUCT ? t.st->size : t.base == B_VOID ? 0 : t.rows * t.cols;
    return t.array ? one * t.array : one;
}
static Type element(Type t) { t.array = 0; return t; }
static int same(Type a, Type b) {
    return a.base == b.base && a.array == b.array
        && (a.base == B_STRUCT ? a.st == b.st : a.rows == b.rows && a.cols == b.cols);
}
static int is_plain(Type t) { return !t.array && t.base >= B_FLOAT && t.base <= B_BOOL; }
static int is_single(Type t) { return is_plain(t) && t.rows == 1 && t.cols == 1; }
static int is_sampler(Type t) { return t.base == B_SAMPLER || t.base == B_CUBE; }
static int has_sampler(Type t) {
    if (t.base != B_STRUCT) return is_sampler(t);
    for (int i = 0; i < t.st->count; i++) if (has_sampler(t.st->field[i].type)) return 1;
    return 0;
}

static const char *name_of(Compiler *c, Type t) {
    char *out = take(c, 80);
    const char *const bases[] = { "void", "float", "int", "bool", "sampler2D", "samplerCube" };
    const char *const vectors[] = { "", "vec", "ivec", "bvec" };
    if (t.base == B_STRUCT) snprintf(out, 60, "%s", t.st->name);
    else if (is_sampler(t) || t.base == B_VOID || (t.rows == 1 && t.cols == 1)) strcpy(out, bases[t.base]);
    else if (t.cols > 1) snprintf(out, 60, "mat%d", t.cols);
    else snprintf(out, 60, "%s%d", vectors[t.base], t.rows);
    if (t.array) snprintf(out + strlen(out), 16, "[%d]", t.array);
    return out;
}

static Val value(Type t, uint32_t base) { return (Val){ .type = t, .base = base }; }
static Val fresh(Compiler *c, Type t) { return value(t, temps(c, size_of(t))); }

/* Number `i` of a value, which may need code. */
static uint32_t part(Compiler *c, const Val *v, int i) {
    uint32_t at = v->base + (v->chosen ? v->choice[i] : (uint32_t)i);
    if (!v->moves) return at;
    uint32_t to = temps(c, 1);
    emit(c, OP_LOADX, to, v->range, v->index, at << 16 | v->length);
    return to;
}

/* The same value where each number has a place that does not change. */
static Val fixed(Compiler *c, Val v) {
    if (!v.moves) return v;
    Val out = fresh(c, v.type);
    for (int i = 0; i < size_of(v.type); i++) {
        uint32_t at = v.base + (v.chosen ? v.choice[i] : (uint32_t)i);
        emit(c, OP_LOADX, out.base + (uint32_t)i, v.range, v.index, at << 16 | v.length);
    }
    return out;
}

/* A value made of `n` numbers from anywhere. */
static Val gathered(Compiler *c, Type t, const uint32_t *from, int n) {
    int row = 1, all = 1;
    float values[16], x;
    for (int i = 0; i < n; i++) {
        row &= from[i] == from[0] + (uint32_t)i;
        if (known(c, from[i], &x)) values[i & 15] = x; else all = 0;
    }
    if (row) return value(t, from[0]);
    if (all && n <= 16) return value(t, constants(c, values, n));
    if (n <= 4 && KIND_OF(from[0]) != IN_CONST) {
        /* A choice of numbers that are near each other. */
        uint32_t least = from[0];
        for (int i = 1; i < n; i++) if (from[i] < least) least = from[i];
        int near = 1;
        for (int i = 0; i < n; i++) near &= from[i] - least < 200;
        if (near) {
            Val v = value(t, least);
            v.chosen = (uint8_t)n;
            for (int i = 0; i < n; i++) v.choice[i] = (uint8_t)(from[i] - least);
            return v;
        }
    }
    Val v = fresh(c, t);
    for (int i = 0; i < n; i++) emit(c, OP_MOV, v.base + (uint32_t)i, from[i], 0, 0);
    return v;
}

/* Whether the code since `from` changes numbers of `v`. */
static int changed(Compiler *c, const Val *v, int from) {
    if (KIND_OF(v->base) != IN_TEMP) return 0;
    uint32_t first = v->moves ? v->range : v->base;
    uint32_t end = first + (v->moves ? v->length : v->chosen ? 200u : (uint32_t)size_of(v->type));
    for (int i = from; i < c->out->count; i++) {
        const Ins *p = &c->out->code[i];
        if (p->op >= OP_IF || p->op == OP_NOP) continue;
        uint32_t size = p->op == OP_STOREX ? p->c & 0xFFFF : p->op >= OP_TEX && p->op <= OP_TEXL ? 4 : 1;
        if (p->dst < end && p->dst + size > first) return 1;
    }
    return 0;
}

/* Keeps the old numbers of `v` if the code since `from` has changed them, as in `x + f(x)`. */
static void guard(Compiler *c, Val *v, int from) {
    if (v->moves || is_sampler(v->type) || !changed(c, v, from)) return;
    Val copy = fresh(c, v->type);
    for (int i = size_of(v->type) - 1; i >= 0; i--) {
        uint32_t at = v->base + (v->chosen ? v->choice[i] : (uint32_t)i);
        emit_at(c, from, (Ins){ OP_MOV, copy.base + (uint32_t)i, at, 0, 0 });
    }
    *v = copy;
}

static int reads(const Ins *p, uint32_t temp) {
    int n = p->op == OP_LOADX ? 3 : numbers_used(p->op);
    return p->a == temp || (n > 1 && p->b == temp) || (n > 2 && p->op != OP_LOADX && p->c == temp)
        || (p->op == OP_LOADX && KIND_OF(p->a) == IN_TEMP && temp >= p->a && temp < p->a + (p->c & 0xFFFF));
}

/* Puts `from` where `to` is. `free_from`: temporaries from there on belong only to this statement. */
static void store(Compiler *c, const Val *to, Val from, int free_from) {
    int n = size_of(to->type);
    from = fixed(c, from);
    if (to->moves) {
        for (int i = 0; i < n; i++) {
            uint32_t at = to->base + (to->chosen ? to->choice[i] : (uint32_t)i);
            emit(c, OP_STOREX, to->range, to->index, part(c, &from, i), at << 16 | to->length);
        }
        return;
    }
    Glsl *o = c->out;
    /* The code that has just made the numbers puts them there itself. */
    if (!from.chosen && !to->chosen && KIND_OF(from.base) == IN_TEMP && (int)from.base >= free_from
        && n <= o->count) {
        Ins *p = o->code + o->count - n;
        int fine = 1;
        for (int i = 0; i < n && fine; i++) {
            fine = p[i].op < OP_STOREX && p[i].op != OP_NOP && p[i].dst == from.base + (uint32_t)i;
            for (int k = 0; k < i && fine; k++) {
                fine = !reads(&p[i], to->base + (uint32_t)k) && !reads(&p[i], from.base + (uint32_t)k);
            }
        }
        if (fine) {
            for (int i = 0; i < n; i++) p[i].dst = to->base + (uint32_t)i;
            return;
        }
    }
    uint32_t a[4];
    int mixes = 0;
    if (n <= 4) {
        for (int i = 0; i < n; i++) a[i] = part(c, &from, i);
        for (int i = 0; i < n; i++) for (int k = 0; k < i; k++) mixes |= a[i] == part(c, to, k);
        if (mixes) for (int i = 0; i < n; i++) {
            uint32_t t = temps(c, 1);
            emit(c, OP_MOV, t, a[i], 0, 0);
            a[i] = t;
        }
    }
    for (int i = 0; i < n; i++) {
        uint32_t x = n <= 4 ? a[i] : part(c, &from, i), y = part(c, to, i);
        if (x != y) emit(c, OP_MOV, y, x, 0, 0);
    }
}

/* Does the same with each number. A single number goes with all of the others. */
static Val each(Compiler *c, Type t, uint32_t op, const Val *x, const Val *y, const Val *z) {
    int n = size_of(t);
    uint32_t v[16][3], out[16];
    int need = 0;
    Val copies[3];
    const Val *all[3] = { x, y, z };
    for (int k = 0; k < 3; k++) {
        if (!all[k]) continue;
        copies[k] = fixed(c, *all[k]);
        int single = size_of(copies[k].type) == 1;
        for (int i = 0; i < n; i++) v[i][k] = part(c, &copies[k], single ? 0 : i);
    }
    for (int i = 0; i < n; i++) {
        for (int k = 0; k < 3; k++) if (!all[k]) v[i][k] = 0;
        out[i] = UINT32_MAX;
        if (!simple(c, op, v[i], &out[i])) { out[i] = UINT32_MAX; need = 1; }
    }
    if (!need) return gathered(c, t, out, n);
    Val r = fresh(c, t);
    for (int i = 0; i < n; i++) {
        if (out[i] != UINT32_MAX) emit(c, OP_MOV, r.base + (uint32_t)i, out[i], 0, 0);
        else emit(c, op, r.base + (uint32_t)i, v[i][0], v[i][1], v[i][2]);
    }
    return r;
}

/* ---- Reading ---- */

static const Word *now(Compiler *c) {
    const Word *w = &c->words.all[c->at];
    c->line = w->line;
    return w;
}
static int see(Compiler *c, int sign) { return is_sign(now(c), sign); }
static int skip(Compiler *c, int sign) {
    if (!see(c, sign)) return 0;
    c->at++;
    return 1;
}
static void need(Compiler *c, int sign) {
    if (!skip(c, sign)) fail(c, "'%c' is missing before '%s'", sign, now(c)->text);
}
static int see_name(Compiler *c, const char *name) {
    const Word *w = now(c);
    return w->kind == W_NAME && strcmp(w->text, name) == 0;
}
static int skip_name(Compiler *c, const char *name) {
    if (!see_name(c, name)) return 0;
    c->at++;
    return 1;
}
static const char *need_name(Compiler *c) {
    if (now(c)->kind != W_NAME) fail(c, "a name is missing before '%s'", now(c)->text);
    return c->words.all[c->at++].text;
}
/* To the word behind the bracket that closes the one here. */
static void skip_block(Compiler *c, int open, int close) {
    int inside = 0;
    do {
        if (now(c)->kind == W_END) fail(c, "'%c' is missing", close);
        if (see(c, open)) inside++;
        if (see(c, close)) inside--;
        c->at++;
    } while (inside);
}

static int basic_type(const char *s, Type *t) {
    static const struct { const char *name; uint8_t base, rows, cols; } all[] = {
        { "void", B_VOID, 0, 0 }, { "float", B_FLOAT, 1, 1 }, { "int", B_INT, 1, 1 },
        { "bool", B_BOOL, 1, 1 }, { "vec2", B_FLOAT, 2, 1 }, { "vec3", B_FLOAT, 3, 1 },
        { "vec4", B_FLOAT, 4, 1 }, { "ivec2", B_INT, 2, 1 }, { "ivec3", B_INT, 3, 1 },
        { "ivec4", B_INT, 4, 1 }, { "bvec2", B_BOOL, 2, 1 }, { "bvec3", B_BOOL, 3, 1 },
        { "bvec4", B_BOOL, 4, 1 }, { "mat2", B_FLOAT, 2, 2 }, { "mat3", B_FLOAT, 3, 3 },
        { "mat4", B_FLOAT, 4, 4 }, { "sampler2D", B_SAMPLER, 1, 1 }, { "samplerCube", B_CUBE, 1, 1 },
    };
    for (size_t i = 0; i < sizeof all / sizeof all[0]; i++) {
        if (strcmp(all[i].name, s) == 0) { *t = type(all[i].base, all[i].rows, all[i].cols); return 1; }
    }
    return 0;
}

static Name *find(Compiler *c, const char *name) {
    for (int i = c->name_count - 1; i >= 0; i--) {
        if (c->names[i].name && strcmp(c->names[i].name, name) == 0) return &c->names[i];
    }
    return NULL;
}

static void declare(Compiler *c, const char *name, Val v) {
    if (c->name_count == c->name_room) {
        int room = c->name_room * 2 + 64;
        c->names = grown(c, c->names, (size_t)c->name_count * sizeof(Name), (size_t)room * sizeof(Name));
        c->name_room = room;
    }
    c->names[c->name_count++] = (Name){ name, v };
}

static int see_type(Compiler *c, Type *t) {
    const Word *w = now(c);
    if (w->kind != W_NAME) return 0;
    if (basic_type(w->text, t)) return 1;
    for (int i = c->struct_count - 1; i >= 0; i--) {
        if (strcmp(c->structs[i]->name, w->text) == 0) {
            if (find(c, w->text)) return 0;
            *t = (Type){ .base = B_STRUCT, .st = c->structs[i] };
            return 1;
        }
    }
    return 0;
}

static int skip_precision(Compiler *c) {
    return skip_name(c, "highp") || skip_name(c, "mediump") || skip_name(c, "lowp");
}

static Val expression(Compiler *c);
static Val assignment(Compiler *c);

static int array_size(Compiler *c) {
    if (!skip(c, '[')) return 0;
    Val v = expression(c);
    float n;
    if (!is_single(v.type) || v.moves || !known(c, part(c, &v, 0), &n) || n < 1 || n > 4096) {
        fail(c, "the size of an array must be a constant from 1 on");
    }
    need(c, ']');
    return (int)n;
}

static Type need_type(Compiler *c) {
    Type t;
    skip_precision(c);
    if (skip_name(c, "struct")) {
        Struct *s = take(c, sizeof *s);
        s->name = see(c, '{') ? "struct" : need_name(c);
        need(c, '{');
        while (!skip(c, '}')) {
            Type f = need_type(c);
            do {
                if (s->count == 32) fail(c, "too many fields");
                Type g = f;
                s->field[s->count].name = need_name(c);
                g.array = array_size(c);
                if (g.base == B_VOID) fail(c, "a field cannot be void");
                s->field[s->count].type = g;
                s->field[s->count++].at = s->size;
                s->size += size_of(g);
            } while (skip(c, ','));
            need(c, ';');
        }
        if (c->struct_count == 64) fail(c, "too many structs");
        c->structs[c->struct_count++] = s;
        return (Type){ .base = B_STRUCT, .st = s };
    }
    if (!see_type(c, &t)) fail(c, "'%s' is not a type", now(c)->text);
    c->at++;
    return t;
}

/* ---- Expressions ---- */

/* A row of values between parentheses. Returns how many. */
static int arguments(Compiler *c, Val *args, int most) {
    int n = 0, from[24];
    if (skip(c, ')')) return 0;
    do {
        if (see_name(c, "void")) { c->at++; break; }
        if (n == most) fail(c, "too many arguments");
        from[n] = c->out->count;
        args[n++] = assignment(c);
        /* What the later ones change is seen only by them. */
        for (int i = 0; i < n - 1; i++) guard(c, &args[i], from[n - 1]);
    } while (skip(c, ','));
    need(c, ')');
    return n;
}

static uint32_t converted(Compiler *c, uint32_t x, int from, int to) {
    if (to == B_BOOL && from != B_BOOL) return one(c, OP_NE, x, number(c, 0), 0);
    if (to == B_INT && from == B_FLOAT) return one(c, OP_TRUNC, x, 0, 0);
    return x;
}

static Val construct(Compiler *c, Type t) {
    Val args[24];
    int n = arguments(c, args, 24);
    if (!n) fail(c, "%s() needs a value", name_of(c, t));
    if (t.base == B_STRUCT) {
        if (n != t.st->count) fail(c, "wrong number of values for %s", t.st->name);
        Val out = fresh(c, t);
        for (int i = 0; i < n; i++) {
            if (!same(args[i].type, t.st->field[i].type)) {
                fail(c, "field %s cannot be %s", t.st->field[i].name, name_of(c, args[i].type));
            }
            Val field = value(args[i].type, out.base + (uint32_t)t.st->field[i].at);
            store(c, &field, args[i], INT32_MAX);
        }
        return out;
    }
    if (is_sampler(t) || t.base == B_VOID) fail(c, "%s cannot be made", name_of(c, t));
    uint32_t from[16];
    int size = size_of(t), count = 0;
    for (int i = 0; i < n; i++) {
        if (!is_plain(args[i].type)) fail(c, "%s cannot be made of %s", name_of(c, t), name_of(c, args[i].type));
        args[i] = fixed(c, args[i]);
    }
    const Val *v = &args[0];
    if (n == 1 && t.cols > 1 && v->type.cols > 1) {
        for (int x = 0; x < t.cols; x++) for (int y = 0; y < t.rows; y++) {
            from[count++] = x < v->type.cols && y < v->type.rows ? part(c, v, x * v->type.rows + y)
                                                                 : number(c, x == y);
        }
    } else if (n == 1 && is_single(v->type)) {
        uint32_t x = converted(c, part(c, v, 0), v->type.base, t.base);
        for (int i = 0; i < size; i++) {
            from[count++] = t.cols > 1 && i / t.rows != i % t.rows ? number(c, 0) : x;
        }
    } else {
        for (int i = 0; i < n; i++) {
            if (count == size) fail(c, "too many values for %s", name_of(c, t));
            for (int k = 0; k < size_of(args[i].type) && count < size; k++) {
                from[count++] = converted(c, part(c, &args[i], k), args[i].type.base, t.base);
            }
        }
        if (count < size) fail(c, "too few values for %s", name_of(c, t));
    }
    return gathered(c, t, from, size);
}

static uint32_t dot(Compiler *c, const Val *a, const Val *b, int n) {
    uint32_t sum = one(c, OP_MUL, part(c, a, 0), part(c, b, 0), 0);
    for (int i = 1; i < n; i++) sum = one(c, OP_MAD, part(c, a, i), part(c, b, i), sum);
    return sum;
}

/* a * b where one of them is a matrix, and both have more than one number. */
static Val product(Compiler *c, Val a, Val b) {
    a = fixed(c, a);
    b = fixed(c, b);
    uint32_t out[16];
    Type t = a.type.cols > 1 ? a.type : b.type;
    int n = t.rows;
    if (a.type.cols == 1) {
        if (a.type.rows != n) fail(c, "a %s and a %s cannot be multiplied", name_of(c, a.type), name_of(c, b.type));
        for (int x = 0; x < n; x++) {
            Val column = value(a.type, b.base + (uint32_t)(x * n));
            out[x] = dot(c, &a, &column, n);
        }
        return gathered(c, a.type, out, n);
    }
    if (b.type.rows != n) fail(c, "a %s and a %s cannot be multiplied", name_of(c, a.type), name_of(c, b.type));
    /* Row after row, so that the last code writes the numbers in their order. */
    for (int x = 0; x < b.type.cols; x++) {
        uint32_t sum[4];
        for (int y = 0; y < n; y++) sum[y] = one(c, OP_MUL, a.base + (uint32_t)y, part(c, &b, x * n), 0);
        for (int k = 1; k < n; k++) for (int y = 0; y < n; y++) {
            sum[y] = one(c, OP_MAD, a.base + (uint32_t)(k * n + y), part(c, &b, x * n + k), sum[y]);
        }
        memcpy(out + x * n, sum, (size_t)n * 4);
    }
    return gathered(c, b.type.cols > 1 ? t : b.type, out, n * b.type.cols);
}

static Val arithmetic(Compiler *c, int sign, Val a, Val b) {
    if (!is_plain(a.type) || !is_plain(b.type) || a.type.base != b.type.base || a.type.base == B_BOOL) {
        fail(c, "'%c' cannot be used with %s and %s", sign, name_of(c, a.type), name_of(c, b.type));
    }
    int single = is_single(a.type) || is_single(b.type);
    if (sign == '*' && !single && (a.type.cols > 1 || b.type.cols > 1)) return product(c, a, b);
    if (!single && !same(a.type, b.type)) {
        fail(c, "'%c' cannot be used with %s and %s", sign, name_of(c, a.type), name_of(c, b.type));
    }
    Type t = is_single(a.type) ? b.type : a.type;
    uint32_t op = sign == '+' ? OP_ADD : sign == '-' ? OP_SUB : sign == '*' ? OP_MUL : OP_DIV;
    Val out = each(c, t, op, &a, &b, NULL);
    return sign == '/' && t.base == B_INT ? each(c, t, OP_TRUNC, &out, NULL, NULL) : out;
}

static uint32_t length_of(Compiler *c, const Val *v) {
    int n = size_of(v->type);
    if (n == 1) return one(c, OP_ABS, part(c, v, 0), 0, 0);
    return one(c, OP_SQRT, dot(c, v, v, n), 0, 0);
}

/* All numbers of both are the same. */
static uint32_t equal(Compiler *c, Val a, Val b) {
    a = fixed(c, a);
    b = fixed(c, b);
    uint32_t all = number(c, 1);
    for (int i = 0; i < size_of(a.type); i++) {
        uint32_t x = one(c, OP_EQ, part(c, &a, i), part(c, &b, i), 0);
        all = i ? one(c, OP_AND, all, x, 0) : x;
    }
    return all;
}

static int sampler_number(Compiler *c, uint32_t uniform, int cube) {
    Glsl *o = c->out;
    for (int i = 0; i < o->sampler_count; i++) {
        if (o->samplers[i].uniform == (int)uniform) return i;
    }
    if (o->sampler_count == MOST_SAMPLERS) fail(c, "a shader can use at most %d textures", MOST_SAMPLERS);
    o->samplers[o->sampler_count].uniform = (int)uniform;
    o->samplers[o->sampler_count].cube = cube;
    return o->sampler_count++;
}

/* A texture at `at`. `kind`: 0, 1 with a difference of the level, 2 with a level. */
static Val texture(Compiler *c, const Val *sampler, const uint32_t at[3], int kind, uint32_t level) {
    Type vec4 = type(B_FLOAT, 4, 1);
    /* Corners have no neighbours, so the level is given or the first. */
    if (!c->out->is_fragment && kind < 2) {
        if (kind == 0) level = number(c, 0);
        kind = 2;
    }
    uint32_t place = temps(c, 3);
    for (uint32_t i = 0; i < 3; i++) emit(c, OP_MOV, place + i, at[i], 0, 0);
    Val out = fresh(c, vec4);
    int cube = sampler->type.base == B_CUBE;
    if (!sampler->moves) {
        uint32_t n = (uint32_t)sampler_number(c, INDEX_OF(sampler->base), cube);
        emit(c, OP_TEX + (uint32_t)kind, out.base, place, n, level);
        return out;
    }
    /* One of an array: a texture cannot be chosen when the code runs, so all are tried. */
    for (uint32_t i = sampler->base; i < sampler->length; i++) {
        uint32_t n = (uint32_t)sampler_number(c, INDEX_OF(sampler->range) + i, cube);
        uint32_t is = one(c, OP_EQ, sampler->index, number(c, (float)(i - sampler->base)), 0);
        emit(c, OP_IF, 0, is, 0, 0);
        emit(c, OP_TEX + (uint32_t)kind, out.base, place, n, level);
        emit(c, OP_ENDIF, 0, 0, 0, 0);
    }
    return out;
}

/* Functions that do something with each number: a letter for each argument says what it may be. `g` is
 * the first type, `f` that or a single number. */
static const struct { const char *name; uint32_t op; const char *args; } plain[] = {
    { "sin", OP_SIN, "g" }, { "cos", OP_COS, "g" }, { "tan", OP_TAN, "g" }, { "asin", OP_ASIN, "g" },
    { "acos", OP_ACOS, "g" }, { "atan", OP_ATAN, "g" }, { "atan", OP_ATAN2, "gg" },
    { "pow", OP_POW, "gg" }, { "exp", OP_EXP, "g" }, { "log", OP_LOG, "g" }, { "exp2", OP_EXP2, "g" },
    { "log2", OP_LOG2, "g" }, { "sqrt", OP_SQRT, "g" }, { "inversesqrt", OP_RSQRT, "g" },
    { "abs", OP_ABS, "g" }, { "sign", OP_SIGN, "g" }, { "floor", OP_FLOOR, "g" },
    { "ceil", OP_CEIL, "g" }, { "fract", OP_FRACT, "g" }, { "min", OP_MIN, "gf" },
    { "max", OP_MAX, "gf" }, { "dFdx", OP_DFDX, "g" }, { "dFdy", OP_DFDY, "g" },
};
static const struct { const char *name; uint32_t op; int swap; } compares[] = {
    { "lessThan", OP_LT, 0 }, { "lessThanEqual", OP_LE, 0 }, { "greaterThan", OP_LT, 1 },
    { "greaterThanEqual", OP_LE, 1 }, { "equal", OP_EQ, 0 }, { "notEqual", OP_NE, 0 },
};

static int is_floats(Type t) { return is_plain(t) && t.base == B_FLOAT && t.cols == 1; }

static Val single(uint32_t from) { return value(FLOAT, from); }

static int builtin(Compiler *c, const char *name, Val *a, int n, Val *out) {
    int fits = n > 0 && is_floats(a[0].type);
    for (int i = 1; i < n; i++) fits &= is_floats(a[i].type);
    Type t = n ? a[0].type : FLOAT;
    #define IS(s, count) (n == (count) && strcmp(name, s) == 0)
    #define WITH(i) (same(a[i].type, t))
    #define WITH_OR_ONE(i) (WITH(i) || is_single(a[i].type))
    if (fits) {
        for (size_t i = 0; i < sizeof plain / sizeof plain[0]; i++) {
            if (strcmp(plain[i].name, name) || (int)strlen(plain[i].args) != n) continue;
            if (n == 2 && !(plain[i].args[1] == 'g' ? WITH(1) : WITH_OR_ONE(1))) continue;
            if (plain[i].op == OP_DFDX || plain[i].op == OP_DFDY) {
                if (!c->out->is_fragment) fail(c, "%s is only for fragment shaders", name);
                /* The neighbours must have their numbers in temporaries. */
                Val v = fixed(c, a[0]);
                *out = fresh(c, t);
                for (int k = 0; k < size_of(t); k++) {
                    emit(c, plain[i].op, out->base + (uint32_t)k, part(c, &v, k), 0, 0);
                }
                return 1;
            }
            *out = each(c, t, plain[i].op, &a[0], n > 1 ? &a[1] : NULL, NULL);
            return 1;
        }
        for (int i = 0; i < n; i++) a[i] = fixed(c, a[i]);
        int size = size_of(t);
        if (IS("radians", 1) || IS("degrees", 1)) {
            Val k = single(number(c, name[0] == 'r' ? 0.017453292519943295f : 57.29577951308232f));
            *out = each(c, t, OP_MUL, &a[0], &k, NULL);
            return 1;
        }
        if (IS("fwidth", 1)) {
            Val x, y;
            Val copy = a[0];
            builtin(c, "dFdx", &copy, 1, &x);
            builtin(c, "dFdy", &a[0], 1, &y);
            x = each(c, t, OP_ABS, &x, NULL, NULL);
            y = each(c, t, OP_ABS, &y, NULL, NULL);
            *out = each(c, t, OP_ADD, &x, &y, NULL);
            return 1;
        }
        if (IS("mod", 2) && WITH_OR_ONE(1)) {
            Val q = each(c, t, OP_DIV, &a[0], &a[1], NULL), minus = single(number(c, -1));
            q = each(c, t, OP_FLOOR, &q, NULL, NULL);
            q = each(c, t, OP_MUL, &q, &minus, NULL);
            *out = each(c, t, OP_MAD, &q, &a[1], &a[0]);
            return 1;
        }
        if (IS("clamp", 3) && WITH_OR_ONE(1) && same(a[1].type, a[2].type)) {
            Val v = each(c, t, OP_MAX, &a[0], &a[1], NULL);
            *out = each(c, t, OP_MIN, &v, &a[2], NULL);
            return 1;
        }
        if (IS("mix", 3) && WITH(1) && WITH_OR_ONE(2)) {
            Val d = each(c, t, OP_SUB, &a[1], &a[0], NULL);
            *out = each(c, t, OP_MAD, &d, &a[2], &a[0]);
            return 1;
        }
        if (IS("step", 2) && (WITH(1) || is_single(t))) {
            *out = each(c, a[1].type, OP_LE, &a[0], &a[1], NULL);
            return 1;
        }
        if (IS("smoothstep", 3) && WITH(1) && (WITH(2) || is_single(t))) {
            Type r = a[2].type;
            Val zero = single(number(c, 0)), full = single(number(c, 1));
            Val x = each(c, r, OP_SUB, &a[2], &a[0], NULL), w = each(c, t, OP_SUB, &a[1], &a[0], NULL);
            x = each(c, r, OP_DIV, &x, &w, NULL);
            x = each(c, r, OP_MAX, &x, &zero, NULL);
            x = each(c, r, OP_MIN, &x, &full, NULL);
            Val k = single(number(c, -2)), three = single(number(c, 3));
            k = each(c, r, OP_MAD, &x, &k, &three);
            x = each(c, r, OP_MUL, &x, &x, NULL);
            *out = each(c, r, OP_MUL, &x, &k, NULL);
            return 1;
        }
        if (IS("length", 1)) { *out = single(length_of(c, &a[0])); return 1; }
        if (IS("distance", 2) && WITH(1)) {
            Val d = each(c, t, OP_SUB, &a[0], &a[1], NULL);
            *out = single(length_of(c, &d));
            return 1;
        }
        if (IS("dot", 2) && WITH(1)) { *out = single(dot(c, &a[0], &a[1], size)); return 1; }
        if (IS("cross", 2) && WITH(1) && size == 3) {
            uint32_t r[3], first[3];
            for (int i = 0; i < 3; i++) {
                int j = (i + 1) % 3, k = (i + 2) % 3;
                first[i] = one(c, OP_MUL, part(c, &a[0], k), part(c, &a[1], j), 0);
                first[i] = one(c, OP_MUL, first[i], number(c, -1), 0);
            }
            for (int i = 0; i < 3; i++) {
                int j = (i + 1) % 3, k = (i + 2) % 3;
                r[i] = one(c, OP_MAD, part(c, &a[0], j), part(c, &a[1], k), first[i]);
            }
            *out = gathered(c, t, r, 3);
            return 1;
        }
        if (IS("normalize", 1)) {
            Val k = single(size == 1 ? 0 : one(c, OP_RSQRT, dot(c, &a[0], &a[0], size), 0, 0));
            *out = size == 1 ? each(c, t, OP_SIGN, &a[0], NULL, NULL) : each(c, t, OP_MUL, &a[0], &k, NULL);
            return 1;
        }
        if (IS("faceforward", 3) && WITH(1) && WITH(2)) {
            Val minus = single(number(c, -1));
            Val is = single(one(c, OP_LT, dot(c, &a[2], &a[1], size), number(c, 0), 0));
            Val back = each(c, t, OP_MUL, &a[0], &minus, NULL);
            *out = each(c, t, OP_SEL, &is, &a[0], &back);
            return 1;
        }
        if (IS("reflect", 2) && WITH(1)) {
            Val k = single(one(c, OP_MUL, dot(c, &a[1], &a[0], size), number(c, -2), 0));
            *out = each(c, t, OP_MAD, &a[1], &k, &a[0]);
            return 1;
        }
        if (IS("refract", 3) && WITH(1) && is_single(a[2].type)) {
            uint32_t eta = part(c, &a[2], 0), d = dot(c, &a[1], &a[0], size);
            uint32_t x = one(c, OP_SUB, number(c, 1), one(c, OP_MUL, d, d, 0), 0);
            uint32_t k = one(c, OP_SUB, number(c, 1), one(c, OP_MUL, one(c, OP_MUL, eta, eta, 0), x, 0), 0);
            uint32_t root = one(c, OP_SQRT, one(c, OP_MAX, k, number(c, 0), 0), 0, 0);
            Val minus = single(one(c, OP_MUL, one(c, OP_MAD, eta, d, root), number(c, -1), 0));
            Val r = each(c, t, OP_MUL, &a[1], &minus, NULL), zero = single(number(c, 0));
            r = each(c, t, OP_MAD, &a[0], &a[2], &r);
            Val none = single(one(c, OP_LT, k, number(c, 0), 0));
            *out = each(c, t, OP_SEL, &none, &zero, &r);
            return 1;
        }
    }
    if (n == 2 && is_plain(t) && t.cols == 1 && t.rows > 1 && WITH(1)) {
        for (size_t i = 0; i < sizeof compares / sizeof compares[0]; i++) {
            if (strcmp(compares[i].name, name) || (t.base == B_BOOL && i < 4)) continue;
            int s = compares[i].swap;
            *out = each(c, type(B_BOOL, t.rows, 1), compares[i].op, &a[s], &a[!s], NULL);
            return 1;
        }
    }
    if (n == 1 && is_plain(t) && t.base == B_BOOL && t.rows > 1) {
        if (!strcmp(name, "not")) { *out = each(c, t, OP_NOT, &a[0], NULL, NULL); return 1; }
        if (!strcmp(name, "any") || !strcmp(name, "all")) {
            a[0] = fixed(c, a[0]);
            uint32_t r = part(c, &a[0], 0);
            for (int i = 1; i < t.rows; i++) r = one(c, name[1] == 'n' ? OP_OR : OP_AND, r, part(c, &a[0], i), 0);
            *out = value(BOOL, r);
            return 1;
        }
    }
    if (IS("matrixCompMult", 2) && is_plain(t) && t.cols > 1 && WITH(1)) {
        *out = each(c, t, OP_MUL, &a[0], &a[1], NULL);
        return 1;
    }
    if (n >= 2 && n <= 3 && is_sampler(t) && !t.array && !strncmp(name, "texture", 7)) {
        const char *rest = name + 7;
        int cube = t.base == B_CUBE, projects = 0, level = 0;
        if (strncmp(rest, cube ? "Cube" : "2D", cube ? 4 : 2)) return 0;
        rest += cube ? 4 : 2;
        if (!cube && !strncmp(rest, "Proj", 4)) { projects = 1; rest += 4; }
        if (!strcmp(rest, "Lod") || !strcmp(rest, "LodEXT")) level = 1;
        else if (*rest) return 0;
        int size = size_of(a[1].type);
        if (!is_floats(a[1].type) || (projects ? size < 3 : size != (cube ? 3 : 2))) return 0;
        if ((level && n != 3) || (n == 3 && !(is_floats(a[2].type) && is_single(a[2].type)))) return 0;
        a[1] = fixed(c, a[1]);
        uint32_t at[3] = { part(c, &a[1], 0), part(c, &a[1], 1), cube ? part(c, &a[1], 2) : number(c, 0) };
        if (projects) for (int i = 0; i < 2; i++) at[i] = one(c, OP_DIV, at[i], part(c, &a[1], size - 1), 0);
        uint32_t other = n == 3 ? part(c, &a[2], 0) : 0;
        if (!c->out->is_fragment && !level) { level = 1; other = number(c, 0); }
        *out = texture(c, &a[0], at, level ? 2 : n == 3, other);
        return 1;
    }
    #undef IS
    #undef WITH
    #undef WITH_OR_ONE
    return 0;
}

static int is_builtin_name(const char *name) {
    static const char *const more =
        " radians degrees fwidth mod clamp mix step smoothstep length distance dot cross normalize"
        " faceforward reflect refract not any all matrixCompMult texture2D texture2DProj texture2DLod"
        " texture2DProjLod textureCube textureCubeLod texture2DLodEXT texture2DProjLodEXT"
        " textureCubeLodEXT ";
    char wanted[64];
    if (snprintf(wanted, sizeof wanted, " %s ", name) >= (int)sizeof wanted) return 0;
    if (strstr(more, wanted)) return 1;
    for (size_t i = 0; i < sizeof plain / sizeof plain[0]; i++) if (!strcmp(plain[i].name, name)) return 1;
    for (size_t i = 0; i < sizeof compares / sizeof compares[0]; i++) {
        if (!strcmp(compares[i].name, name)) return 1;
    }
    return 0;
}

static void block(Compiler *c);
static void statement(Compiler *c);

/* Whether a function has a `return` before its last statement. `at` is its '{'. */
static int returns_early(Compiler *c, int at) {
    int inside = 0, last = -1, count = 0, last_inside = 0;
    for (int i = at; ; i++) {
        const Word *w = &c->words.all[i];
        if (w->kind == W_END) return 1;
        if (is_sign(w, '{')) inside++;
        if (is_sign(w, '}') && --inside == 0) {
            if (!count) return 0;
            if (count > 1 || last_inside != 1) return 1;
            /* The word before it tells if it belongs to an `if` without braces. */
            const Word *before = &c->words.all[last - 1];
            if (!is_sign(before, ';') && !is_sign(before, '{') && !is_sign(before, '}')) return 1;
            int k = last;
            while (k < i && !is_sign(&c->words.all[k], ';')) k++;
            return k + 1 != i;
        }
        if (w->kind == W_NAME && !strcmp(w->text, "return")) { count++; last = i; last_inside = inside; }
    }
}

static Val call(Compiler *c, Func *f, Val *args) {
    if (!f->body) fail(c, "the function %s has no body", f->name);
    if (f->active) fail(c, "the function %s calls itself", f->name);
    if (++c->depth > 60) fail(c, "too many calls inside of each other");
    int names = c->name_count, at = c->at, line = c->line;
    Call this = { .func = f }, *outer = c->call;
    Loop *loop = c->loop;
    Val places[24];
    this.result = fresh(c, f->type);
    for (int i = 0; i < f->params; i++) {
        if (is_sampler(f->param[i].type)) { places[i] = args[i]; continue; }
        /* What the function never changes needs no copy, but that is hard to know here. */
        places[i] = fresh(c, f->param[i].type);
        places[i].place = 1;
        if (f->param[i].in) store(c, &places[i], args[i], INT32_MAX);
    }
    /* Names of this function must not hide those of the one that calls it, and the other way round. */
    int globals = 0;
    while (globals < names && c->names[globals].name) globals++;
    Name *kept = NULL;
    int kept_count = outer ? names - globals : 0;
    if (kept_count) {
        kept = take(c, (size_t)kept_count * sizeof(Name));
        memcpy(kept, c->names + globals, (size_t)kept_count * sizeof(Name));
        c->name_count = globals;
    }
    declare(c, NULL, (Val){ 0 });
    for (int i = 0; i < f->params; i++) {
        if (f->param[i].name) declare(c, f->param[i].name, places[i]);
    }
    this.wrapped = returns_early(c, f->body);
    if (this.wrapped) {
        this.left = temps(c, 1);
        emit(c, OP_MOV, this.left, number(c, 0), 0, 0);
        emit(c, OP_LOOP, 0, 0, 0, 0);
    }
    f->active = 1;
    c->call = &this;
    c->loop = NULL;
    c->at = f->body;
    int top = c->top;
    block(c);
    c->top = top;
    c->call = outer;
    c->loop = loop;
    f->active = 0;
    if (this.wrapped) {
        emit(c, OP_BREAK, 0, 0, 0, 0);
        emit(c, OP_ENDLOOP, 0, 0, 0, 0);
    }
    if (kept_count) memcpy(c->names + globals, kept, (size_t)kept_count * sizeof(Name));
    c->name_count = names;
    c->at = at;
    c->line = line;
    for (int i = 0; i < f->params; i++) {
        if (f->param[i].out) store(c, &args[i], places[i], INT32_MAX);
    }
    c->depth--;
    return this.result;
}

static Val call_name(Compiler *c, const char *name) {
    Val args[24];
    int n = arguments(c, args, 24), is_user = 0;
    for (Func *f = c->funcs; f; f = f->next) {
        if (strcmp(f->name, name)) continue;
        is_user = 1;
        int fits = f->params == n;
        for (int i = 0; fits && i < n; i++) fits = same(f->param[i].type, args[i].type);
        if (!fits) continue;
        for (int i = 0; i < n; i++) {
            if (f->param[i].out && !args[i].place) fail(c, "argument %d of %s cannot be changed", i + 1, name);
        }
        return call(c, f, args);
    }
    Val out;
    if (builtin(c, name, args, n, &out)) return out;
    if (!is_user && !is_builtin_name(name)) fail(c, "there is no function %s", name);
    char types[200] = "";
    for (int i = 0; i < n && strlen(types) < 150; i++) {
        strcat(strcat(types, i ? ", " : ""), name_of(c, args[i].type));
    }
    fail(c, "%s cannot be called with (%s)", name, types);
}

static Val primary(Compiler *c) {
    const Word *w = now(c);
    Type t;
    if (w->kind == W_INT || w->kind == W_FLOAT) {
        c->at++;
        return value(w->kind == W_INT ? INT : FLOAT, number(c, w->value));
    }
    if (skip(c, '(')) {
        Val v = expression(c);
        need(c, ')');
        return v;
    }
    if (w->kind != W_NAME) fail(c, "'%s' is not expected here", w->text);
    if (skip_name(c, "true")) return value(BOOL, number(c, 1));
    if (skip_name(c, "false")) return value(BOOL, number(c, 0));
    int calls = is_sign(&c->words.all[c->at + 1], '(');
    if (calls && see_type(c, &t)) {
        c->at += 2;
        return construct(c, t);
    }
    c->at++;
    if (calls) {
        c->at++;
        return call_name(c, w->text);
    }
    Name *found = find(c, w->text);
    if (!found) fail(c, "'%s' is not known", w->text);
    return found->val;
}

/* Element `i` of an array, a matrix or a vector. */
static Val indexed(Compiler *c, Val v, Val i) {
    if (!is_single(i.type) || i.type.base != B_INT) fail(c, "an index must be an int");
    Type t = v.type;
    int count;
    if (t.array) { count = t.array; t = element(t); }
    else if (is_plain(t) && t.cols > 1) { count = t.cols; t.cols = 1; }
    else if (is_plain(t) && t.rows > 1) { count = t.rows; t.rows = 1; }
    else fail(c, "%s has no elements", name_of(c, t));
    int size = size_of(t);
    uint32_t at = part(c, &i, 0);
    float n;
    if (known(c, at, &n)) {
        if (n < 0 || n >= (float)count) fail(c, "index %d is outside of %s", (int)n, name_of(c, v.type));
        if (v.chosen) { v.chosen = 1; v.choice[0] = v.choice[(int)n]; }
        else v.base += (uint32_t)n * (uint32_t)size;
        v.type = t;
        return v;
    }
    if (v.chosen) {
        /* A choice like v.zyx[i] is copied first. */
        Val copy = fresh(c, v.type);
        store(c, &copy, v, INT32_MAX);
        v = copy;
    }
    uint32_t step = one(c, OP_MUL, at, number(c, (float)size), 0);
    if (step == at) {
        /* The index may be a variable that changes before the value is used. */
        step = temps(c, 1);
        emit(c, OP_MOV, step, at, 0, 0);
    }
    if (v.moves) {
        v.index = one(c, OP_ADD, v.index, step, 0);
    } else {
        v.range = v.base;
        v.length = (uint32_t)size_of(v.type);
        v.base = 0;
        v.index = step;
        v.moves = 1;
        if (v.length > 0xFFFF) fail(c, "the array is too large");
    }
    v.type = t;
    return v;
}

static Val field(Compiler *c, Val v) {
    const char *name = need_name(c);
    if (v.type.base == B_STRUCT && !v.type.array) {
        const Struct *s = v.type.st;
        for (int i = 0; i < s->count; i++) {
            if (strcmp(s->field[i].name, name)) continue;
            v.type = s->field[i].type;
            v.base += (uint32_t)s->field[i].at;
            return v;
        }
        fail(c, "%s has no field %s", s->name, name);
    }
    if (!is_plain(v.type) || v.type.cols > 1 || v.type.rows < 2) {
        fail(c, "%s has no field %s", name_of(c, v.type), name);
    }
    static const char *const sets[] = { "xyzw", "rgba", "stpq" };
    size_t n = strlen(name);
    Val out = v;
    int fine = 0;
    for (int s = 0; s < 3 && !fine && n <= 4; s++) {
        fine = 1;
        for (size_t i = 0; i < n && fine; i++) {
            const char *p = strchr(sets[s], name[i]);
            fine = p && p - sets[s] < v.type.rows;
            if (!fine) break;
            int k = (int)(p - sets[s]);
            out.choice[i] = v.chosen ? v.choice[k] : (uint8_t)k;
            for (size_t j = 0; j < i; j++) if (name[j] == name[i]) out.place = 0;
        }
    }
    if (!fine) fail(c, "%s has no field %s", name_of(c, v.type), name);
    out.chosen = (uint8_t)n;
    out.type.rows = (uint8_t)n;
    int row = 1;
    for (size_t i = 0; i < n; i++) row &= out.choice[i] == out.choice[0] + i;
    if (row) { out.base += out.choice[0]; out.chosen = 0; }
    return out;
}

static void need_place(Compiler *c, const Val *v) {
    if (!v->place) fail(c, "this cannot be changed");
}

static Val copied(Compiler *c, Val v) {
    Val copy = fresh(c, v.type);
    store(c, &copy, v, INT32_MAX);
    return copy;
}

static Val postfix(Compiler *c) {
    Val v = primary(c);
    for (;;) {
        if (skip(c, '[')) {
            int from = c->out->count;
            Val i = expression(c);
            need(c, ']');
            if (!v.place) guard(c, &v, from);
            v = indexed(c, v, i);
        } else if (skip(c, '.')) {
            v = field(c, v);
        } else if (see(c, two('+', '+')) || see(c, two('-', '-'))) {
            need_place(c, &v);
            int plus = see(c, two('+', '+'));
            c->at++;
            if (!is_plain(v.type) || v.type.base == B_BOOL) fail(c, "%s cannot count", name_of(c, v.type));
            Val old = copied(c, v), step = value(element(v.type), number(c, 1));
            step.type.rows = step.type.cols = 1;
            store(c, &v, arithmetic(c, plus ? '+' : '-', old, step), INT32_MAX);
            v = old;
        } else {
            return v;
        }
    }
}

static Val unary(Compiler *c) {
    if (skip(c, '+')) return unary(c);
    if (skip(c, '-')) {
        Val v = unary(c), minus = value(FLOAT, number(c, -1));
        if (!is_plain(v.type) || v.type.base == B_BOOL) fail(c, "'-' cannot be used with %s", name_of(c, v.type));
        return each(c, v.type, OP_MUL, &v, &minus, NULL);
    }
    if (skip(c, '!')) {
        Val v = unary(c);
        if (!is_single(v.type) || v.type.base != B_BOOL) fail(c, "'!' cannot be used with %s", name_of(c, v.type));
        return value(BOOL, one(c, OP_NOT, part(c, &v, 0), 0, 0));
    }
    if (see(c, two('+', '+')) || see(c, two('-', '-'))) {
        int plus = see(c, two('+', '+'));
        c->at++;
        Val v = unary(c), step = value(element(v.type), number(c, 1));
        need_place(c, &v);
        step.type.rows = step.type.cols = 1;
        store(c, &v, arithmetic(c, plus ? '+' : '-', v, step), INT32_MAX);
        v.place = 0;
        return v;
    }
    return postfix(c);
}

/* Whether code only computes temporaries from `free_from` on, so that it may run without need. */
static int harmless(Compiler *c, int from, int free_from) {
    for (int i = from; i < c->out->count; i++) {
        const Ins *p = &c->out->code[i];
        if (p->op >= OP_STOREX && p->op != OP_NOP && !(p->op >= OP_TEX && p->op <= OP_TEXL)) return 0;
        if ((int)p->dst < free_from) return 0;
    }
    return c->out->count - from < 40;
}

static int level_of(int sign) {
    switch (sign) {
    case '|' << 8 | '|': return 1;
    case '^' << 8 | '^': return 2;
    case '&' << 8 | '&': return 3;
    case '=' << 8 | '=': case '!' << 8 | '=': return 4;
    case '<': case '>': case '<' << 8 | '=': case '>' << 8 | '=': return 5;
    case '+': case '-': return 6;
    case '*': case '/': return 7;
    default: return 0;
    }
}

static Val binary(Compiler *c, int least) {
    Val a = unary(c);
    for (;;) {
        const Word *w = now(c);
        int sign = w->kind == W_SIGN ? w->sign : 0, level = level_of(sign);
        if (sign == '%' || sign == '&' || sign == '|' || sign == '^') fail(c, "'%s' is not allowed", w->text);
        if (!level || level <= least) return a;
        c->at++;
        int from = c->out->count, free_from = c->top;
        if (level <= 3) {
            if (!is_single(a.type) || a.type.base != B_BOOL) fail(c, "'%s' needs a bool", w->text);
            a = fixed(c, a);
            from = c->out->count;
        }
        Val b = binary(c, level);
        guard(c, &a, from);
        c->line = w->line;
        if (level <= 3) {
            if (!is_single(b.type) || b.type.base != B_BOOL) fail(c, "'%s' needs a bool", w->text);
            uint32_t x = part(c, &a, 0), y = part(c, &b, 0);
            uint32_t op = level == 1 ? OP_OR : level == 3 ? OP_AND : OP_NE;
            if (level == 2 || harmless(c, from, free_from)) { a = value(BOOL, one(c, op, x, y, 0)); continue; }
            /* The right side runs only if it is needed. */
            Val r = fresh(c, BOOL);
            Ins first[3] = { { OP_MOV, r.base, x, 0, 0 }, { OP_IF, 0, r.base, 0, 0 } };
            if (level == 1) {
                first[1] = (Ins){ OP_NOT, temps(c, 1), r.base, 0, 0 };
                first[2] = (Ins){ OP_IF, 0, first[1].dst, 0, 0 };
            }
            for (int i = level == 1 ? 2 : 1; i >= 0; i--) emit_at(c, from, first[i]);
            emit(c, OP_MOV, r.base, y, 0, 0);
            emit(c, OP_ENDIF, 0, 0, 0, 0);
            a = r;
        } else if (level == 4) {
            if (!same(a.type, b.type) || has_sampler(a.type)) {
                fail(c, "%s and %s cannot be compared", name_of(c, a.type), name_of(c, b.type));
            }
            uint32_t r = equal(c, a, b);
            a = value(BOOL, sign == two('!', '=') ? one(c, OP_NOT, r, 0, 0) : r);
        } else if (level == 5) {
            if (!is_single(a.type) || !same(a.type, b.type) || a.type.base == B_BOOL) {
                fail(c, "%s and %s cannot be compared with '%s'", name_of(c, a.type), name_of(c, b.type), w->text);
            }
            int swap = (sign >> 8 ? sign >> 8 : sign) == '>';
            uint32_t x = part(c, &a, 0), y = part(c, &b, 0);
            a = value(BOOL, one(c, sign >> 8 ? OP_LE : OP_LT, swap ? y : x, swap ? x : y, 0));
        } else {
            a = arithmetic(c, sign, a, b);
        }
    }
}

static Val conditional(Compiler *c) {
    Val test = binary(c, 0);
    if (!skip(c, '?')) return test;
    if (!is_single(test.type) || test.type.base != B_BOOL) fail(c, "'?' needs a bool");
    uint32_t is = part(c, &test, 0);
    float k;
    if (!known(c, is, &k)) { uint32_t copy = temps(c, 1); emit(c, OP_MOV, copy, is, 0, 0); is = copy; }
    int free_from = c->top, first = c->out->count;
    Val a = fixed(c, expression(c));
    need(c, ':');
    int second = c->out->count;
    Val b = fixed(c, assignment(c));
    if (!same(a.type, b.type) || has_sampler(a.type)) {
        fail(c, "'?' cannot choose between %s and %s", name_of(c, a.type), name_of(c, b.type));
    }
    if (is_plain(a.type) && harmless(c, first, free_from)) {
        Val t = value(BOOL, is);
        return each(c, a.type, OP_SEL, &t, &a, &b);
    }
    int n = size_of(a.type);
    Val r = fresh(c, a.type);
    for (int i = 0; i < n; i++) emit(c, OP_MOV, r.base + (uint32_t)i, part(c, &b, i), 0, 0);
    emit(c, OP_ENDIF, 0, 0, 0, 0);
    emit_at(c, second, (Ins){ OP_ELSE, 0, 0, 0, 0 });
    for (int i = n - 1; i >= 0; i--) {
        emit_at(c, second, (Ins){ OP_MOV, r.base + (uint32_t)i, part(c, &a, i), 0, 0 });
    }
    emit_at(c, first, (Ins){ OP_IF, 0, is, 0, 0 });
    return r;
}

static Val assignment(Compiler *c) {
    int free_from = c->top;
    Val a = conditional(c);
    const Word *w = now(c);
    int sign = w->kind == W_SIGN ? w->sign : 0;
    int is = sign == '=' || sign == two('+', '=') || sign == two('-', '=') || sign == two('*', '=')
          || sign == two('/', '=');
    if (!is) return a;
    need_place(c, &a);
    c->at++;
    Val b = assignment(c);
    c->line = w->line;
    if (sign != '=') b = arithmetic(c, sign >> 8, a, b);
    if (!same(a.type, b.type) || has_sampler(a.type)) {
        fail(c, "%s cannot be put into %s", name_of(c, b.type), name_of(c, a.type));
    }
    store(c, &a, b, free_from);
    a.place = 0;
    return a;
}

static Val expression(Compiler *c) {
    Val v = assignment(c);
    while (skip(c, ',')) v = assignment(c);
    return v;
}

/* ---- Statements ---- */

static uint32_t test(Compiler *c) {
    Val v = expression(c);
    if (!is_single(v.type) || v.type.base != B_BOOL) fail(c, "a condition must be a bool, not %s", name_of(c, v.type));
    return part(c, &v, 0);
}

/* Variables of one type up to the ';'. */
static void variables(Compiler *c, Type t, int is_const) {
    if (skip(c, ';')) return;
    do {
        const char *name = need_name(c);
        Type v = t;
        v.array = array_size(c);
        if (v.base == B_VOID || has_sampler(v)) fail(c, "%s cannot be a variable", name_of(c, v));
        Val place;
        int top = c->top;
        if (skip(c, '=')) {
            place = fresh(c, v);
            int free_from = c->top;
            Val from = assignment(c);
            if (!same(from.type, v)) fail(c, "%s cannot be put into %s", name_of(c, from.type), name_of(c, v));
            if (is_const && KIND_OF(from.base) == IN_CONST && !from.moves) {
                c->top = top;
                from.place = 0;
                declare(c, name, from);
                continue;
            }
            store(c, &place, from, free_from);
            c->top = free_from;
        } else {
            if (is_const) fail(c, "the constant %s has no value", name);
            place = fresh(c, v);
        }
        place.place = !is_const;
        declare(c, name, place);
    } while (skip(c, ','));
    need(c, ';');
}

static int see_declaration(Compiler *c) {
    Type t;
    if (see_name(c, "const") || see_name(c, "struct") || see_name(c, "highp") || see_name(c, "mediump")
        || see_name(c, "lowp")) return 1;
    return see_type(c, &t) && c->words.all[c->at + 1].kind == W_NAME;
}

static void declaration(Compiler *c) {
    int is_const = skip_name(c, "const");
    variables(c, need_type(c), is_const);
}

/* What `continue` does before the next turn. */
static void next_turn(Compiler *c, const Loop *l) {
    int at = c->at, top = c->top;
    if (l->step) {
        c->at = l->step;
        if (!see(c, ')')) expression(c);
    } else if (l->until) {
        c->at = l->until;
        uint32_t is = one(c, OP_NOT, test(c), 0, 0);
        emit(c, OP_IF, 0, is, 0, 0);
        emit(c, OP_BREAK, 0, 0, 0, 0);
        emit(c, OP_ENDIF, 0, 0, 0, 0);
    }
    c->at = at;
    c->top = top;
}

static void leave_unless(Compiler *c, uint32_t is) {
    float k;
    if (known(c, is, &k) && k != 0) return;
    emit(c, OP_IF, 0, one(c, OP_NOT, is, 0, 0), 0, 0);
    emit(c, OP_BREAK, 0, 0, 0, 0);
    emit(c, OP_ENDIF, 0, 0, 0, 0);
}

static void end_loop(Compiler *c, Loop *l) {
    emit(c, OP_ENDLOOP, 0, 0, 0, 0);
    c->loop = NULL;
    c->call->loops--;
    if (!l->returns) return;
    emit(c, OP_IF, 0, c->call->left, 0, 0);
    emit(c, OP_BREAK, 0, 0, 0, 0);
    emit(c, OP_ENDIF, 0, 0, 0, 0);
}

static void loop_statement(Compiler *c, const char *kind) {
    int names = c->name_count, top = c->top;
    Loop l = { 0 }, *outer = c->loop;
    if (kind[0] == 'd') {
        /* The condition is behind the body. */
        int body = c->at, word = c->at;
        if (see(c, '{')) skip_block(c, '{', '}');
        else fail(c, "'{' is missing after do");
        if (!skip_name(c, "while")) fail(c, "'while' is missing");
        need(c, '(');
        l.until = c->at;
        c->at = word;
        emit(c, OP_LOOP, 0, 0, 0, 0);
        c->loop = &l;
        c->call->loops++;
        c->at = body;
        statement(c);
        c->at = l.until;
        leave_unless(c, test(c));
        need(c, ')');
        need(c, ';');
    } else {
        need(c, '(');
        if (kind[0] == 'f') {
            if (see_declaration(c)) declaration(c);
            else if (!skip(c, ';')) { int t = c->top; expression(c); need(c, ';'); c->top = t; }
        }
        int inner = c->top;
        emit(c, OP_LOOP, 0, 0, 0, 0);
        if (kind[0] == 'f') {
            if (!see(c, ';')) leave_unless(c, test(c));
            need(c, ';');
            l.step = c->at;
            int inside = 1;
            while (inside) {
                if (now(c)->kind == W_END) fail(c, "')' is missing");
                if (see(c, '(')) inside++;
                if (see(c, ')')) inside--;
                c->at++;
            }
        } else {
            leave_unless(c, test(c));
            need(c, ')');
        }
        c->top = inner;
        c->loop = &l;
        c->call->loops++;
        statement(c);
        next_turn(c, &l);
    }
    end_loop(c, &l);
    c->loop = outer;
    if (l.returns && outer) outer->returns = 1;
    c->name_count = names;
    c->top = top;
}

static void statement(Compiler *c) {
    if (see(c, '{')) { block(c); return; }
    if (skip(c, ';')) return;
    if (skip_name(c, "precision")) {
        skip_precision(c);
        need_type(c);
        need(c, ';');
        return;
    }
    if (see_declaration(c)) { declaration(c); return; }
    int top = c->top;
    if (skip_name(c, "if")) {
        need(c, '(');
        uint32_t is = test(c);
        need(c, ')');
        emit(c, OP_IF, 0, is, 0, 0);
        int names = c->name_count;
        c->top = top;
        statement(c);
        c->name_count = names;
        c->top = top;
        if (skip_name(c, "else")) {
            emit(c, OP_ELSE, 0, 0, 0, 0);
            statement(c);
            c->name_count = names;
        }
        emit(c, OP_ENDIF, 0, 0, 0, 0);
    } else if (skip_name(c, "for")) {
        loop_statement(c, "for");
    } else if (skip_name(c, "while")) {
        loop_statement(c, "while");
    } else if (skip_name(c, "do")) {
        loop_statement(c, "do");
    } else if (see_name(c, "break") || see_name(c, "continue")) {
        int stops = skip_name(c, "break");
        if (!stops) c->at++;
        need(c, ';');
        if (!c->loop) fail(c, "'%s' outside of a loop", stops ? "break" : "continue");
        if (!stops) next_turn(c, c->loop);
        emit(c, stops ? OP_BREAK : OP_CONTINUE, 0, 0, 0, 0);
    } else if (skip_name(c, "discard")) {
        need(c, ';');
        if (!c->out->is_fragment) fail(c, "'discard' is only for fragment shaders");
        emit(c, OP_KILL, 0, 0, 0, 0);
    } else if (skip_name(c, "return")) {
        Call *f = c->call;
        if (see(c, ';')) {
            if (f->func->type.base != B_VOID) fail(c, "%s must return a value", f->func->name);
        } else {
            Val v = expression(c);
            if (!same(v.type, f->func->type)) {
                fail(c, "%s cannot return %s", f->func->name, name_of(c, v.type));
            }
            store(c, &f->result, v, top);
        }
        need(c, ';');
        if (f->wrapped) {
            if (f->loops) {
                emit(c, OP_MOV, f->left, number(c, 1), 0, 0);
                c->loop->returns = 1;
            }
            emit(c, OP_BREAK, 0, 0, 0, 0);
        }
    } else {
        expression(c);
        need(c, ';');
    }
    c->top = top;
}

static void block(Compiler *c) {
    int names = c->name_count, top = c->top, structs = c->struct_count;
    need(c, '{');
    if (++c->depth > 200) fail(c, "too many blocks inside of each other");
    while (!skip(c, '}')) {
        if (now(c)->kind == W_END) fail(c, "'}' is missing");
        statement(c);
    }
    c->depth--;
    c->name_count = names;
    c->struct_count = structs;
    c->top = top;
}

/* ---- The whole shader ---- */

static uint32_t gl_type(Type t) {
    static const uint32_t floats[] = { 0x1406, 0x8B50, 0x8B51, 0x8B52 };
    static const uint32_t ints[] = { 0x1404, 0x8B53, 0x8B54, 0x8B55 };
    static const uint32_t bools[] = { 0x8B56, 0x8B57, 0x8B58, 0x8B59 };
    if (t.base == B_SAMPLER) return 0x8B5E;
    if (t.base == B_CUBE) return 0x8B60;
    if (t.cols > 1) return 0x8B5Au + t.cols - 2;
    return (t.base == B_FLOAT ? floats : t.base == B_INT ? ints : bools)[t.rows - 1];
}

static void add_var(Compiler *c, GlslVar **all, int *count, const char *name, Type t, int at) {
    if (t.base == B_STRUCT) {
        for (int i = 0; i < (t.array ? t.array : 1); i++) for (int k = 0; k < t.st->count; k++) {
            char full[128];
            char index[16] = "";
            if (t.array) snprintf(index, sizeof index, "[%d]", i);
            snprintf(full, sizeof full, "%.60s%s.%.45s", name, index, t.st->field[k].name);
            add_var(c, all, count, full, t.st->field[k].type, at + i * t.st->size + t.st->field[k].at);
        }
        return;
    }
    if (*count >= 1024) fail(c, "too many uniforms");
    *all = grown(c, *all, (size_t)*count * sizeof **all, (size_t)(*count + 1) * sizeof **all);
    GlslVar *v = &(*all)[(*count)++];
    snprintf(v->name, sizeof v->name, "%s", name);
    v->type = gl_type(t);
    v->count = t.array ? t.array : 1;
    v->is_array = t.array > 0;
    v->at = at;
    v->size = size_of(element(t));
}

static void constant(Compiler *c, const char *name, float x) { declare(c, name, value(INT, number(c, x))); }

static void known_names(Compiler *c) {
    Glsl *o = c->out;
    Type vec4 = type(B_FLOAT, 4, 1), vec2 = type(B_FLOAT, 2, 1);
    #define PLACE(n, t, at) { Val v = value(t, at); v.place = 1; declare(c, n, v); }
    if (o->is_fragment) {
        temps(c, 4);
        o->input_numbers = FRAG_VARYINGS;
        PLACE("gl_FragColor", vec4, OUT_COLOR)
        Type data = vec4;
        data.array = 1;
        PLACE("gl_FragData", data, OUT_COLOR)
        declare(c, "gl_FragCoord", value(vec4, IN_INPUT | FRAG_COORD));
        declare(c, "gl_FrontFacing", value(BOOL, IN_INPUT | FRAG_FRONT));
        declare(c, "gl_PointCoord", value(vec2, IN_INPUT | FRAG_POINT));
    } else {
        temps(c, 5);
        PLACE("gl_Position", vec4, OUT_POSITION)
        PLACE("gl_PointSize", FLOAT, OUT_POINT_SIZE)
    }
    #undef PLACE
    constant(c, "gl_MaxVertexAttribs", MOST_ATTRIBS);
    constant(c, "gl_MaxVertexUniformVectors", MOST_UNIFORMS / 8);
    constant(c, "gl_MaxFragmentUniformVectors", MOST_UNIFORMS / 8);
    constant(c, "gl_MaxVaryingVectors", MOST_VARYINGS / 4);
    constant(c, "gl_MaxVertexTextureImageUnits", MOST_SAMPLERS);
    constant(c, "gl_MaxCombinedTextureImageUnits", MOST_SAMPLERS);
    constant(c, "gl_MaxTextureImageUnits", MOST_SAMPLERS);
    constant(c, "gl_MaxDrawBuffers", 1);
    define_number(c, "GL_ES", 1);
    define_number(c, "__VERSION__", 100);
    define_number(c, "__FILE__", 0);
    define_number(c, "GL_FRAGMENT_PRECISION_HIGH", 1);
    define_number(c, "GL_OES_standard_derivatives", 1);
    define_number(c, "GL_EXT_shader_texture_lod", 1);
}

static void function(Compiler *c, Type t, const char *name) {
    Func *f = take(c, sizeof *f);
    f->name = name;
    f->type = t;
    if (has_sampler(t) || t.array) fail(c, "a function cannot return %s", name_of(c, t));
    while (!skip(c, ')')) {
        if (see_name(c, "void") && is_sign(&c->words.all[c->at + 1], ')')) { c->at++; continue; }
        if (f->params == 24) fail(c, "too many parameters");
        int i = f->params++;
        skip_name(c, "const");
        f->param[i].in = 1;
        if (skip_name(c, "out")) { f->param[i].in = 0; f->param[i].out = 1; }
        else if (skip_name(c, "inout")) f->param[i].out = 1;
        else skip_name(c, "in");
        Type p = need_type(c);
        if (now(c)->kind == W_NAME) f->param[i].name = need_name(c);
        p.array = array_size(c);
        if (p.base == B_VOID) fail(c, "a parameter cannot be void");
        f->param[i].type = p;
        if (!skip(c, ',') && !see(c, ')')) fail(c, "')' is missing before '%s'", now(c)->text);
    }
    for (Func *g = c->funcs; g; g = g->next) {
        if (strcmp(g->name, name) || g->params != f->params) continue;
        int is = 1;
        for (int i = 0; i < f->params; i++) is &= same(g->param[i].type, f->param[i].type);
        if (!is) continue;
        if (!same(g->type, t)) fail(c, "%s was declared with another type", name);
        if (skip(c, ';')) return;
        if (g->body) fail(c, "%s has two bodies", name);
        struct Func *next = g->next;
        *g = *f;
        g->next = next;
        f = g;
        goto body;
    }
    f->next = c->funcs;
    c->funcs = f;
    if (skip(c, ';')) return;
body:
    if (!see(c, '{')) fail(c, "'{' is missing before '%s'", now(c)->text);
    f->body = c->at;
    skip_block(c, '{', '}');
}

static void global(Compiler *c) {
    Glsl *o = c->out;
    if (skip(c, ';')) return;
    if (skip_name(c, "precision")) {
        skip_precision(c);
        need_type(c);
        need(c, ';');
        return;
    }
    if (skip_name(c, "invariant") && !see_name(c, "varying")) {
        do need_name(c); while (skip(c, ','));
        need(c, ';');
        return;
    }
    const char *kind = "";
    if (see_name(c, "uniform") || see_name(c, "attribute") || see_name(c, "varying")) kind = need_name(c);
    int is_const = skip_name(c, "const");
    Type t = need_type(c);
    if (!*kind) {
        if (!is_const && now(c)->kind == W_NAME && is_sign(&c->words.all[c->at + 1], '(')) {
            const char *name = need_name(c);
            c->at++;
            function(c, t, name);
            return;
        }
        variables(c, t, is_const);
        return;
    }
    do {
        const char *name = need_name(c);
        Type v = t;
        v.array = array_size(c);
        int size = size_of(v);
        if (find(c, name)) fail(c, "%s is declared twice", name);
        if (kind[0] == 'u') {
            if (v.base == B_VOID || o->uniform_numbers + size > MOST_UNIFORMS) fail(c, "too many uniforms");
            add_var(c, &o->uniforms, &o->uniform_count, name, v, o->uniform_numbers);
            declare(c, name, value(v, IN_UNIFORM | (uint32_t)o->uniform_numbers));
            o->uniform_numbers += size;
            continue;
        }
        if (v.base != B_FLOAT) fail(c, "%s %s must be made of floats", kind, name);
        if (kind[0] == 'a') {
            if (o->is_fragment || v.array) fail(c, "the attribute %s is not possible here", name);
            add_var(c, &o->attributes, &o->attribute_count, name, v, o->input_numbers);
            declare(c, name, value(v, IN_INPUT | (uint32_t)o->input_numbers));
            o->input_numbers += size;
            if (o->input_numbers > MOST_ATTRIBS * 4) fail(c, "too many attributes");
            continue;
        }
        if (o->varying_numbers + size > MOST_VARYINGS) fail(c, "too many varyings");
        if (o->is_fragment) {
            add_var(c, &o->varyings, &o->varying_count, name, v, o->varying_numbers);
            declare(c, name, value(v, IN_INPUT | (uint32_t)(FRAG_VARYINGS + o->varying_numbers)));
            o->input_numbers += size;
        } else {
            Val place = fresh(c, v);
            place.place = 1;
            add_var(c, &o->varyings, &o->varying_count, name, v, (int)place.base);
            declare(c, name, place);
        }
        o->varying_numbers += size;
    } while (skip(c, ','));
    need(c, ';');
}

/* Removes code whose numbers nobody reads. */
static void tidy(Compiler *c) {
    Glsl *o = c->out;
    uint8_t *used = take(c, MOST_TEMPS + 4);
    for (int again = 1; again;) {
        again = 0;
        memset(used, 0, MOST_TEMPS);
        memset(used, 1, o->is_fragment ? 4 : 5);
        if (!o->is_fragment) {
            for (int i = 0; i < o->varying_count; i++) {
                memset(used + o->varyings[i].at, 1, (size_t)(o->varyings[i].size * o->varyings[i].count));
            }
        }
        for (int i = 0; i < o->count; i++) {
            const Ins *p = &o->code[i];
            if (p->op == OP_NOP || (p->op >= OP_ELSE && p->op != OP_IF)) continue;
            if (p->op == OP_LOADX && KIND_OF(p->a) == IN_TEMP) memset(used + p->a, 1, p->c & 0xFFFF);
            if (p->op >= OP_TEX && p->op <= OP_TEXL) memset(used + p->a, 1, 3);
            int n = p->op == OP_IF ? 1 : p->op == OP_LOADX || p->op == OP_STOREX ? 2
                  : p->op == OP_TEX ? 1 : p->op == OP_TEXB || p->op == OP_TEXL ? 3 : numbers_used(p->op);
            if (KIND_OF(p->a) == IN_TEMP) used[p->a] = 1;
            if (n > 1 && !(p->op >= OP_TEX && p->op <= OP_TEXL) && KIND_OF(p->b) == IN_TEMP) used[p->b] = 1;
            if (n > 2 && KIND_OF(p->c) == IN_TEMP) used[p->c] = 1;
        }
        int to = 0;
        for (int i = 0; i < o->count; i++) {
            const Ins *p = &o->code[i];
            int needed = p->op >= OP_IF || (p->op != OP_NOP && used[p->dst]);
            if (p->op == OP_STOREX) needed = 1;
            if (p->op >= OP_TEX && p->op <= OP_TEXL) {
                needed = used[p->dst] | used[p->dst + 1] | used[p->dst + 2] | used[p->dst + 3];
            }
            if (needed && p->op == OP_IF && i + 1 < o->count && o->code[i + 1].op == OP_ENDIF) { i++; needed = 0; }
            if (needed) o->code[to++] = *p; else again = 1;
        }
        o->count = to;
    }
}

static void mark(GlslVar *all, int count, uint32_t at, uint32_t length) {
    for (int i = 0; i < count; i++) {
        uint32_t from = (uint32_t)all[i].at, to = from + (uint32_t)(all[i].size * all[i].count);
        if (at < to && at + length > from) all[i].used = 1;
    }
}

static void look_at_code(Compiler *c) {
    Glsl *o = c->out;
    /* Only textures that are still read. */
    int seen[MOST_SAMPLERS] = { 0 }, to[MOST_SAMPLERS] = { 0 }, count = 0;
    for (int i = 0; i < o->count; i++) {
        if (o->code[i].op >= OP_TEX && o->code[i].op <= OP_TEXL) seen[o->code[i].b] = 1;
    }
    for (int i = 0; i < o->sampler_count; i++) {
        if (!seen[i]) continue;
        to[i] = count;
        o->samplers[count++] = o->samplers[i];
    }
    o->sampler_count = count;
    for (int i = 0; i < count; i++) mark(o->uniforms, o->uniform_count, (uint32_t)o->samplers[i].uniform, 1);
    for (int i = 0; i < o->count; i++) {
        Ins *p = &o->code[i];
        if (p->op == OP_KILL) o->kills = 1;
        if (p->op == OP_DFDX || p->op == OP_DFDY || p->op == OP_TEX || p->op == OP_TEXB) o->derives = 1;
        uint32_t from[3] = { p->a, 0, 0 };
        if (p->op >= OP_TEX && p->op <= OP_TEXL) {
            p->b = (uint32_t)to[p->b];
            if (p->op != OP_TEX) from[1] = p->c;
        } else if (p->op >= OP_ELSE) {
            continue;
        } else if (p->op == OP_LOADX || p->op == OP_STOREX) {
            from[1] = p->b;
        } else if (p->op != OP_IF) {
            int n = numbers_used(p->op);
            if (n > 1) from[1] = p->b;
            if (n > 2) from[2] = p->c;
        }
        for (int k = 0; k < 3; k++) {
            uint32_t length = p->op == OP_LOADX && k == 0 ? p->c & 0xFFFF : 1, at = INDEX_OF(from[k]);
            if (KIND_OF(from[k]) == IN_UNIFORM) mark(o->uniforms, o->uniform_count, at, length);
            if (KIND_OF(from[k]) != IN_INPUT) continue;
            if (!o->is_fragment) mark(o->attributes, o->attribute_count, at, length);
            else if (at + length > FRAG_VARYINGS) {
                uint32_t first = at < FRAG_VARYINGS ? 0 : at - FRAG_VARYINGS;
                mark(o->varyings, o->varying_count, first, length);
            }
        }
    }
}

Glsl *glsl_compile(const char *source, int is_fragment) {
    Glsl *out = calloc(1, sizeof *out);
    Compiler *c = calloc(1, sizeof *c);
    if (!out || !c) { free(out); free(c); return NULL; }
    out->is_fragment = is_fragment;
    c->out = out;
    if (setjmp(c->stop) == 0) {
        known_names(c);
        preprocess(c, source);
        /* What globals begin with is code before that of main. */
        Func start = { .name = "main" };
        Call first = { .func = &start };
        c->call = &first;
        while (now(c)->kind != W_END) global(c);
        Func *begin = NULL;
        for (Func *f = c->funcs; f; f = f->next) {
            if (!strcmp(f->name, "main") && !f->params && f->type.base == B_VOID && f->body) begin = f;
        }
        if (!begin) fail(c, "there is no function main");
        /* Each function is read once, so that mistakes are found in those that nobody calls. */
        int count = out->count, top = c->top, most = out->temps;
        int textures = out->sampler_count;
        declare(c, NULL, (Val){ 0 });
        c->name_count--;
        c->call = NULL;
        for (Func *f = c->funcs; f; f = f->next) {
            Val args[24];
            if (!f->body) continue;
            int samplers = 0;
            for (int i = 0; i < f->params; i++) {
                args[i] = is_sampler(f->param[i].type) ? value(f->param[i].type, IN_UNIFORM)
                                                       : fresh(c, f->param[i].type);
                args[i].place = 1;
                samplers |= has_sampler(f->param[i].type);
            }
            if (!samplers) call(c, f, args);
            out->count = count;
            c->top = top;
            out->sampler_count = textures;
        }
        out->temps = most;
        c->line = 0;
        call(c, begin, NULL);
        tidy(c);
        look_at_code(c);
        out->fine = 1;
        out->log = strdup("");
    }
    while (c->blocks) {
        Block *b = c->blocks;
        c->blocks = b->next;
        free(b);
    }
    free(c->names);
    free(c);
    return out;
}

void glsl_free(Glsl *s) {
    if (!s) return;
    free(s->log);
    free(s->code);
    free(s->consts);
    free(s->uniforms);
    free(s->attributes);
    free(s->varyings);
    free(s);
}
