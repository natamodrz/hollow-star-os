/* The compiler for OpenCL C 1.2 (LGPL-2.1-or-later). See clc.h.
 *
 * It reads the words of a program and writes code at the same time. A function is read again for each
 * call, with its own memory. A variable is in temporaries, unless its address is taken or it is an
 * array. */
#include "clc.h"
#include <ctype.h>
#include <math.h>
#include <setjmp.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

enum { W_END, W_NAME, W_INT, W_FLOAT, W_SIGN, W_TEXT };
typedef struct {
    int kind, line;
    int sign;           /* the characters of a sign, the last one in the lowest byte */
    uint8_t starts;     /* the first word of a line */
    uint8_t near;       /* no space before it */
    uint8_t is_long, is_unsigned;
    const char *text;
    uint64_t whole;
    float real;
} Word;
typedef struct { Word *all; int count, room; } Words;

typedef struct Macro {
    struct Macro *next;
    const char *name;
    int params;         /* -1 without parentheses */
    int more;           /* the last one takes the rest */
    const char **param;
    Words body;
    int active, gone;
} Macro;

enum {
    T_VOID, T_BOOL, T_CHAR, T_UCHAR, T_SHORT, T_USHORT, T_INT, T_UINT, T_LONG, T_ULONG, T_HALF, T_FLOAT,
    T_STRUCT, T_POINTER, T_ARRAY
};
typedef struct Type Type;
typedef struct { const char *name; const Type *type; int at; } Field;
struct Type {
    int kind;
    int n;                      /* numbers of a vector, or 1 */
    int size, align;
    int space;                  /* of what a pointer points to */
    int count;                  /* of an array */
    const Type *to;             /* what a pointer or an array has */
    const char *name;           /* of a struct */
    Field *fields;
    int field_count, is_union, is_whole;
    int is_const;               /* what the pointer points to must not change (only told to the host) */
    /* All single numbers in it, or -1 if it can only be in memory. */
    int leaves;
    const Type **leaf;
    int *leaf_at;
};

/* A value, or a place for one. */
enum { V_VALUE, V_PLACE, V_MEMORY };
typedef struct {
    const Type *type;
    int what;
    int n;                      /* numbers */
    uint32_t *r;                /* where they are, unless they are in memory */
    /* In memory: address, and bytes behind it. */
    uint32_t base;
    int32_t at;
    int space;
    int chosen;                 /* some numbers of a vector */
    uint8_t choice[16];
} Val;

typedef struct { const char *name; Val val; const Type *type; } Name;     /* `type` for a typedef */
typedef struct Func {
    struct Func *next;
    const char *name;
    const Type *type;
    int params, is_kernel, is_ours, active, body, line;
    struct { const char *name; const Type *type; int access; } param[MOST_ARGS];
    int fixed[3], hint[3];
} Func;

typedef struct {
    const Func *func;
    Val result;
    int wrapped;                /* its code is in a loop, which a return leaves */
    uint32_t left;              /* 1 when it returned inside of another loop */
    int loops;
} Call;

enum { L_LOOP, L_SWITCH };
typedef struct {
    int kind;
    int step, step_end;         /* words of what `continue` must do */
    int until;                  /* for do: the word after `while (` */
    int returns, continues;
    uint32_t again;             /* for a switch: 1 if the loop around it goes on with the next round */
} Loop;

typedef struct Block { struct Block *next; } Block;
typedef struct Taken { const char *name; struct Taken *next; } Taken;

typedef struct {
    Clc *out;
    ClKernel *kernel;
    jmp_buf stop;
    const Type *vectors[T_FLOAT + 1][5];   /* those that were needed, by kind and size */
    Block *blocks;
    char *free_part;
    size_t free_size;
    Macro *macros;
    Words words;
    int at;
    int code_room, const_room, data_room;
    int top;                    /* temporaries in use */
    int memory;                 /* bytes of private memory in use */
    Name *names;
    int name_count, name_room, global_names;
    int hide_from, hide_to;     /* names that the function does not see */
    Name tags[256];
    int tag_count;
    Func *funcs;
    Call *call;
    Loop *loop;
    Taken *taken;               /* variables with an address */
    int depth, line;
    int from_ours;              /* words of the functions below */
    uint32_t zero, one_;
} Compiler;

static _Noreturn void fail(Compiler *c, const char *format, ...) {
    char text[400];
    int n = snprintf(text, sizeof text, "%s:%d: error: ", c->at && c->at < c->from_ours ? "built-in" : "<source>", c->line);
    va_list list;
    va_start(list, format);
    vsnprintf(text + n, sizeof text - (size_t)n - 2, format, list);
    va_end(list);
    strcat(text, "\n");
    c->out->log = strdup(text);
    longjmp(c->stop, 1);
}

/* Memory until the program is freed. */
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
        if (room > 1 << 22) fail(c, "the program is too long");
        Word *all = take(c, (size_t)room * sizeof(Word));
        if (to->count) memcpy(all, to->all, (size_t)to->count * sizeof(Word));
        to->all = all;
        to->room = room;
    }
    to->all[to->count++] = w;
}

#define TWO(a, b) ((a) << 8 | (b))
#define THREE(a, b, d) ((a) << 16 | (b) << 8 | (d))

/* A character of a text or in ' '. */
static int letter(const char **s) {
    int x = (unsigned char)*(*s)++;
    if (x != '\\') return x;
    x = (unsigned char)*(*s)++;
    switch (x) {
    case 'n': return '\n';
    case 't': return '\t';
    case 'r': return '\r';
    case 'a': return '\a';
    case 'b': return '\b';
    case 'f': return '\f';
    case 'v': return '\v';
    case 'x': { char *end; int v = (int)strtoul(*s, &end, 16); *s = end; return (signed char)v; }
    case 0: (*s)--; return 0;
    }
    if (x >= '0' && x <= '7') {
        int v = x - '0';
        for (int i = 0; i < 2 && **s >= '0' && **s <= '7'; i++) v = v * 8 + *(*s)++ - '0';
        return (signed char)v;
    }
    return x;
}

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
        Word w = { .line = line, .starts = (uint8_t)starts, .text = "", .near = s == end_of_last };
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
            w.whole = strtoull(s, &whole, 0);
            w.real = strtof(s, &end);
            int is_hex = s[0] == '0' && (s[1] | 32) == 'x';
            if (whole >= end || (is_hex && *whole != '.' && (*whole | 32) != 'p')) {
                w.kind = W_INT;
                end = whole;
                for (;; end++) {
                    if ((*end | 32) == 'u') w.is_unsigned = 1;
                    else if ((*end | 32) == 'l') w.is_long = 1;
                    else break;
                }
                w.real = (float)w.whole;
            }
            s = end;
            if ((*s | 32) == 'f') { s++; w.kind = W_FLOAT; }
            if (w.kind == W_FLOAT && (*s | 32) == 'l') s++;
        } else if (*s == '\'') {
            s++;
            w.kind = W_INT;
            w.whole = (uint64_t)(int64_t)letter(&s);
            if (*s++ != '\'') fail(c, "' is missing");
        } else if (*s == '"') {
            for (s++; *s && *s != '"' && *s != '\n'; s++) if (*s == '\\' && s[1]) s++;
            if (*s++ != '"') fail(c, "\" is missing");
            w.kind = W_TEXT;
        } else {
            static const char *const pairs = "++--+=-=*=/=%=<=>===!=&&||^^<<>>##&=|=^=->";
            w.kind = W_SIGN;
            w.sign = *s++;
            for (const char *p = pairs; *p; p += 2) {
                if (p[0] == from[0] && p[1] == from[1]) { w.sign = TWO(p[0], p[1]); s++; break; }
            }
            if ((w.sign == TWO('<', '<') || w.sign == TWO('>', '>')) && *s == '=') { w.sign = w.sign << 8 | '='; s++; }
            if (from[0] == '.' && from[1] == '.' && from[2] == '.') { w.sign = THREE('.', '.', '.'); s += 2; }
            if (!strchr("+-*/%<>=!&|^~?:;,.(){}[]#", from[0])) fail(c, "a program cannot have the character '%c'", from[0]);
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
static int is_word(const Word *w, const char *text) { return w->kind == W_NAME && strcmp(w->text, text) == 0; }

static int param_of(const Macro *m, const Word *w) {
    for (int p = 0; w->kind == W_NAME && p < m->params; p++) if (strcmp(m->param[p], w->text) == 0) return p;
    return -1;
}

static void expand(Compiler *c, const Word *in, int count, Words *out, int depth) {
    if (depth > 60) fail(c, "macros inside of macros without an end");
    for (int i = 0; i < count; i++) {
        Macro *m = in[i].kind == W_NAME ? macro(c, in[i].text) : NULL;
        if (!m || m->active) {
            Word w = in[i];
            if (is_word(&w, "__LINE__")) { w.kind = W_INT; w.whole = (uint64_t)w.line; }
            put(c, out, w);
            continue;
        }
        Words args[32] = { 0 }, body = { 0 };
        int line = in[i].line;
        c->line = line;
        if (m->params >= 0) {
            if (i + 1 >= count || !is_sign(&in[i + 1], '(')) { put(c, out, in[i]); continue; }
            int n = 0, inside = 1;
            for (i += 2; ; i++) {
                if (i >= count || in[i].kind == W_END) fail(c, "the macro %s has no ')'", m->name);
                if (is_sign(&in[i], '(')) inside++;
                if (is_sign(&in[i], ')') && --inside == 0) break;
                if (is_sign(&in[i], ',') && inside == 1 && !(m->more && n == m->params - 1)) {
                    if (++n >= 32) fail(c, "too many arguments for %s", m->name);
                    continue;
                }
                put(c, &args[n], in[i]);
            }
            if (n + 1 != m->params && !(m->params == 0 && args[0].count == 0) && !(m->more && n + 2 == m->params)) {
                fail(c, "wrong number of arguments for the macro %s", m->name);
            }
        }
        for (int k = 0; k < m->body.count; k++) {
            Word w = m->body.all[k];
            int found = param_of(m, &w);
            int joins = k + 1 < m->body.count && is_sign(&m->body.all[k + 1], TWO('#', '#'));
            if (is_sign(&w, TWO('#', '#'))) {
                /* Joins the words before and behind it. */
                Words next = { 0 };
                if (++k < m->body.count) {
                    int p = param_of(m, &m->body.all[k]);
                    if (p < 0) put(c, &next, m->body.all[k]);
                    else for (int j = 0; j < args[p].count; j++) put(c, &next, args[p].all[j]);
                }
                if (body.count && next.count) {
                    const char *a = body.all[body.count - 1].text, *b = next.all[0].text;
                    char *text = take(c, strlen(a) + strlen(b) + 1);
                    strcat(strcpy(text, a), b);
                    Words both = split(c, text);
                    body.all[body.count - 1] = both.all[0];
                }
                for (int j = body.count ? 1 : 0; j < next.count; j++) put(c, &body, next.all[j]);
                continue;
            }
            w.line = line;
            if (found < 0) put(c, &body, w);
            else if (joins) for (int j = 0; j < args[found].count; j++) put(c, &body, args[found].all[j]);
            else expand(c, args[found].all, args[found].count, &body, depth + 1);
        }
        for (int k = 0; k < body.count; k++) { body.all[k].line = line; body.all[k].starts = 0; }
        m->active = 1;
        /* The rest is read too, for a macro whose arguments come behind it. */
        if (body.count && i + 1 < count && is_sign(&in[i + 1], '(') && body.all[body.count - 1].kind == W_NAME
            && macro(c, body.all[body.count - 1].text) && macro(c, body.all[body.count - 1].text)->params >= 0) {
            int inside = 0;
            for (i++; i < count; i++) {
                put(c, &body, in[i]);
                if (is_sign(&in[i], '(')) inside++;
                if (is_sign(&in[i], ')') && --inside == 0) break;
            }
        }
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

static void define_text(Compiler *c, const char *name, const char *text) {
    Words body = split(c, text);
    body.count--;
    define(c, name, body);
}

/* The number of a condition of #if. */
static int64_t condition(Compiler *c, const Word *w, int *at, int least) {
    int64_t a;
    if (is_sign(&w[*at], '!')) { ++*at; a = !condition(c, w, at, 20); }
    else if (is_sign(&w[*at], '-')) { ++*at; a = -condition(c, w, at, 20); }
    else if (is_sign(&w[*at], '+')) { ++*at; a = condition(c, w, at, 20); }
    else if (is_sign(&w[*at], '~')) { ++*at; a = ~condition(c, w, at, 20); }
    else if (is_sign(&w[*at], '(')) {
        ++*at;
        a = condition(c, w, at, 0);
        if (!is_sign(&w[*at], ')')) fail(c, "')' is missing after #if");
        ++*at;
    } else if (w[*at].kind == W_INT) a = (int64_t)w[(*at)++].whole;
    else if (w[*at].kind == W_NAME) { ++*at; a = 0; }
    else fail(c, "a condition after #if is missing");
    static const struct { int sign, level; } signs[] = {
        { '?', 1 }, { TWO('|', '|'), 2 }, { TWO('&', '&'), 3 }, { '|', 4 }, { '^', 5 }, { '&', 6 },
        { TWO('=', '='), 7 }, { TWO('!', '='), 7 }, { '<', 8 }, { '>', 8 }, { TWO('<', '='), 8 },
        { TWO('>', '='), 8 }, { TWO('<', '<'), 9 }, { TWO('>', '>'), 9 }, { '+', 10 }, { '-', 10 },
        { '*', 11 }, { '/', 11 }, { '%', 11 },
    };
    for (;;) {
        int level = 0, sign = w[*at].kind == W_SIGN ? w[*at].sign : 0;
        for (size_t i = 0; i < sizeof signs / sizeof signs[0]; i++) if (signs[i].sign == sign) level = signs[i].level;
        if (!level || level <= least) return a;
        ++*at;
        if (sign == '?') {
            int64_t yes = condition(c, w, at, 0);
            if (!is_sign(&w[*at], ':')) fail(c, "':' is missing after #if");
            ++*at;
            int64_t no = condition(c, w, at, 0);
            a = a ? yes : no;
            continue;
        }
        int64_t b = condition(c, w, at, level);
        switch (sign) {
        case TWO('|', '|'): a = a || b; break;
        case TWO('&', '&'): a = a && b; break;
        case '|': a |= b; break;
        case '^': a ^= b; break;
        case '&': a &= b; break;
        case TWO('=', '='): a = a == b; break;
        case TWO('!', '='): a = a != b; break;
        case '<': a = a < b; break;
        case '>': a = a > b; break;
        case TWO('<', '='): a = a <= b; break;
        case TWO('>', '='): a = a >= b; break;
        case TWO('<', '<'): a = (int64_t)((uint64_t)a << (b & 63)); break;
        case TWO('>', '>'): a >>= b & 63; break;
        case '+': a = (int64_t)((uint64_t)a + (uint64_t)b); break;
        case '-': a = (int64_t)((uint64_t)a - (uint64_t)b); break;
        case '*': a = (int64_t)((uint64_t)a * (uint64_t)b); break;
        default:
            if (!b) fail(c, "division by zero after #if");
            a = b == -1 ? (sign == '/' ? (int64_t)(0 - (uint64_t)a) : 0) : sign == '/' ? a / b : a % b;
        }
    }
}

static int holds(Compiler *c, const Word *w, int count) {
    Words known = { 0 }, all = { 0 };
    for (int i = 0; i < count; i++) {
        if (is_word(&w[i], "defined")) {
            int round = i + 1 < count && is_sign(&w[i + 1], '(');
            i += round ? 2 : 1;
            if (i >= count) fail(c, "a name after 'defined' is missing");
            put(c, &known, (Word){ .kind = W_INT, .whole = macro(c, w[i].text) != NULL, .text = "" });
            i += round;
        } else {
            put(c, &known, w[i]);
        }
    }
    expand(c, known.all, known.count, &all, 0);
    put(c, &all, (Word){ .kind = W_END, .text = "" });
    int at = 0;
    int64_t value = condition(c, all.all, &at, 0);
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
        if (!(w->starts && is_sign(w, '#'))) {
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
            int i = 2, params = -1, more = 0;
            const char *param[32];
            if (count > 2 && is_sign(&w[2], '(') && w[2].near) {
                params = 0;
                for (i = 3; i < count && !is_sign(&w[i], ')'); i++) {
                    if (is_sign(&w[i], ',')) continue;
                    if (params == 32) fail(c, "the macro %s is wrong", w[1].text);
                    if (is_sign(&w[i], THREE('.', '.', '.'))) { more = 1; param[params++] = "__VA_ARGS__"; continue; }
                    if (w[i].kind != W_NAME) fail(c, "the macro %s is wrong", w[1].text);
                    param[params++] = w[i].text;
                }
                if (i++ >= count) fail(c, "the macro %s has no ')'", w[1].text);
            }
            Words body = { 0 };
            for (; i < count; i++) put(c, &body, w[i]);
            define(c, w[1].text, body);
            c->macros->params = params;
            c->macros->more = more;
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
        } else if (!strcmp(what, "include")) {
            fail(c, "#include is not supported: put the text into the source");
        } else if (strcmp(what, "pragma") && strcmp(what, "line") && strcmp(what, "warning")) {
            fail(c, "unknown: #%s", what);
        }
    }
    c->line = raw.all[from].line;
    if (depth) fail(c, "#endif is missing");
    put(c, &c->words, raw.all[from]);
}

/* ---- Code ---- */

static uint32_t bits_of(float x) { uint32_t v; memcpy(&v, &x, 4); return v; }
static float float_of(uint32_t x) { float v; memcpy(&v, &x, 4); return v; }

static void emit_at(Compiler *c, int at, ClIns ins) {
    ClKernel *k = c->kernel;
    if (!k) fail(c, "this must be known when the program is built");
    if (k->count >= MOST_CODE) fail(c, "the program is too long");
    if (k->count == c->code_room) {
        int room = c->code_room ? c->code_room * 2 : 512;
        k->code = grown(c, k->code, (size_t)k->count * sizeof(ClIns), (size_t)room * sizeof(ClIns));
        c->code_room = room;
    }
    memmove(k->code + at + 1, k->code + at, (size_t)(k->count - at) * sizeof(ClIns));
    k->code[at] = ins;
    k->count++;
}

static int here(Compiler *c) { return c->kernel ? c->kernel->count : 0; }
static void emit(Compiler *c, uint32_t op, uint32_t dst, uint32_t a, uint32_t b, uint32_t d) {
    emit_at(c, here(c), (ClIns){ op, dst, a, b, d });
}

static uint32_t temps(Compiler *c, int count) {
    uint32_t first = (uint32_t)c->top;
    c->top += count;
    if (c->top > MOST_TEMPS) fail(c, "the function needs too much memory");
    if (c->kernel && c->top > c->kernel->temps) c->kernel->temps = c->top;
    return first;
}

/* Constants that follow each other. */
static uint32_t constants(Compiler *c, const uint32_t *values, int count) {
    Clc *o = c->out;
    int first = o->const_count > 2000 ? o->const_count - 2000 : 0;
    for (int i = first; i + count <= o->const_count; i++) {
        if (memcmp(o->consts + i, values, (size_t)count * 4) == 0) return OF_CONST | (uint32_t)i;
    }
    if (o->const_count + count > c->const_room) {
        int room = (o->const_count + count) * 2 + 256;
        if (room > 1 << 18) fail(c, "too many constants");
        o->consts = grown(c, o->consts, (size_t)o->const_count * 4, (size_t)room * 4);
        c->const_room = room;
    }
    memcpy(o->consts + o->const_count, values, (size_t)count * 4);
    o->const_count += count;
    return OF_CONST | (uint32_t)(o->const_count - count);
}

static uint32_t word(Compiler *c, uint32_t value) { return constants(c, &value, 1); }
static uint32_t real(Compiler *c, float value) { return word(c, bits_of(value)); }

static int known(Compiler *c, uint32_t from, uint32_t *value) {
    if (KIND_OF(from) != OF_CONST) return 0;
    *value = c->out->consts[INDEX_OF(from)];
    return 1;
}
static int known_long(Compiler *c, uint32_t from, uint64_t *value) {
    if (KIND_OF(from) != OF_CONST) return 0;
    memcpy(value, c->out->consts + INDEX_OF(from), 8);
    return 1;
}
static uint32_t word_long(Compiler *c, uint64_t value) {
    uint32_t both[2] = { (uint32_t)value, (uint32_t)(value >> 32) };
    return constants(c, both, 2);
}

static int numbers_used(uint32_t op) {
    if (op == CL_FMAD || op == CL_SEL) return 3;
    if (op == CL_MOV || (op >= CL_FLOOR && op <= CL_ATAN) || (op >= CL_EXP && op <= CL_LOG2)
        || (op >= CL_CLZ && op <= CL_F2H) || (op >= CL_S2F64 && op <= CL_F2U64)) return 1;
    return 2;
}

static int fold(uint32_t op, uint32_t a, uint32_t b, uint32_t d, uint32_t *out) {
    float x = float_of(a), y = float_of(b), r;
    int32_t s = (int32_t)a, t = (int32_t)b;
    switch (op) {
    case CL_MOV: *out = a; return 1;
    case CL_FADD: r = x + y; break;
    case CL_FSUB: r = x - y; break;
    case CL_FMUL: r = x * y; break;
    case CL_FDIV: r = x / y; break;
    case CL_FMAD: r = x * y + float_of(d); break;
    case CL_FMIN: r = y < x || x != x ? y : x; break;
    case CL_FMAX: r = x < y || x != x ? y : x; break;
    case CL_FLOOR: r = floorf(x); break;
    case CL_CEIL: r = ceilf(x); break;
    case CL_TRUNC: r = truncf(x); break;
    case CL_RINT: r = rintf(x); break;
    case CL_SQRT: r = sqrtf(x); break;
    case CL_RSQRT: r = 1 / sqrtf(x); break;
    case CL_SIN: r = sinf(x); break;
    case CL_COS: r = cosf(x); break;
    case CL_TAN: r = tanf(x); break;
    case CL_ATAN: r = atanf(x); break;
    case CL_POW: r = powf(x, y); break;
    case CL_EXP: r = expf(x); break;
    case CL_LOG: r = logf(x); break;
    case CL_EXP2: r = powf(2, x); break;
    case CL_FLT: *out = x < y; return 1;
    case CL_FLE: *out = x <= y; return 1;
    case CL_FEQ: *out = x == y; return 1;
    case CL_FNE: *out = x != y; return 1;
    case CL_ADD: *out = a + b; return 1;
    case CL_SUB: *out = a - b; return 1;
    case CL_MUL: *out = a * b; return 1;
    case CL_DIV_S: if (!b || (t == -1 && s == INT32_MIN)) return 0; *out = (uint32_t)(s / t); return 1;
    case CL_REM_S: if (!b || (t == -1 && s == INT32_MIN)) return 0; *out = (uint32_t)(s % t); return 1;
    case CL_DIV_U: if (!b) return 0; *out = a / b; return 1;
    case CL_REM_U: if (!b) return 0; *out = a % b; return 1;
    case CL_AND: *out = a & b; return 1;
    case CL_OR: *out = a | b; return 1;
    case CL_XOR: *out = a ^ b; return 1;
    case CL_SHL: *out = a << (b & 31); return 1;
    case CL_SHR_S: *out = (uint32_t)(s >> (b & 31)); return 1;
    case CL_SHR_U: *out = a >> (b & 31); return 1;
    case CL_LT_S: *out = s < t; return 1;
    case CL_LE_S: *out = s <= t; return 1;
    case CL_LT_U: *out = a < b; return 1;
    case CL_LE_U: *out = a <= b; return 1;
    case CL_EQ: *out = a == b; return 1;
    case CL_NE: *out = a != b; return 1;
    case CL_MIN_S: *out = s < t ? a : b; return 1;
    case CL_MAX_S: *out = s > t ? a : b; return 1;
    case CL_MIN_U: *out = a < b ? a : b; return 1;
    case CL_MAX_U: *out = a > b ? a : b; return 1;
    case CL_SEL: *out = a ? b : d; return 1;
    case CL_SX8: *out = (uint32_t)(int32_t)(int8_t)a; return 1;
    case CL_ZX8: *out = a & 0xFF; return 1;
    case CL_SX16: *out = (uint32_t)(int32_t)(int16_t)a; return 1;
    case CL_ZX16: *out = a & 0xFFFF; return 1;
    case CL_F2S: *out = x != x ? 0 : x >= 2147483648.0f ? INT32_MAX : x < -2147483648.0f ? 0x80000000u : (uint32_t)(int32_t)x; return 1;
    case CL_F2U: *out = !(x > 0) ? 0 : x >= 4294967296.0f ? UINT32_MAX : (uint32_t)x; return 1;
    case CL_S2F: r = (float)s; break;
    case CL_U2F: r = (float)a; break;
    default: return 0;
    }
    *out = bits_of(r);
    return 1;
}

static int is_wide_op(uint32_t op) { return op >= CL_LADD && op <= CL_F2U64; }
static int gives_wide(uint32_t op) {
    return is_wide_op(op) && op != CL_LLT_S && op != CL_LLT_U && op != CL_S2F64 && op != CL_U2F64;
}

/* The result of an operation, which may need no code because it is known or is one of the numbers. */
static uint32_t one(Compiler *c, uint32_t op, uint32_t a, uint32_t b, uint32_t d) {
    uint32_t v[3] = { a, b, d }, k[3] = { 0, 0, 0 }, out;
    int is[3] = { 0, 0, 0 }, n = numbers_used(op), all = 1;
    if (!is_wide_op(op)) {
        for (int i = 0; i < n; i++) all &= is[i] = known(c, v[i], &k[i]);
        if (all && fold(op, k[0], k[1], k[2], &out)) return word(c, out);
        switch (op) {
        case CL_MOV: return a;
        case CL_ADD: case CL_OR: case CL_XOR:
            if (is[0] && k[0] == 0) return b;
            if (is[1] && k[1] == 0) return a;
            break;
        case CL_SUB: case CL_SHL: case CL_SHR_S: case CL_SHR_U: if (is[1] && k[1] == 0) return a; break;
        case CL_MUL:
            if (is[0] && k[0] == 1) return b;
            if (is[1] && k[1] == 1) return a;
            if ((is[0] && k[0] == 0) || (is[1] && k[1] == 0)) return c->zero;
            if (is[1] && !(k[1] & (k[1] - 1))) { op = CL_SHL; b = word(c, (uint32_t)__builtin_ctz(k[1])); }
            break;
        case CL_DIV_U:
            if (is[1] && k[1] == 1) return a;
            if (is[1] && k[1] && !(k[1] & (k[1] - 1))) { op = CL_SHR_U; b = word(c, (uint32_t)__builtin_ctz(k[1])); }
            break;
        case CL_REM_U: if (is[1] && k[1] && !(k[1] & (k[1] - 1))) { op = CL_AND; b = word(c, k[1] - 1); } break;
        case CL_FMUL:
            if (is[0] && k[0] == 0x3F800000) return b;
            if (is[1] && k[1] == 0x3F800000) return a;
            break;
        case CL_FDIV: if (is[1] && k[1] == 0x3F800000) return a; break;
        case CL_FSUB: if (is[1] && k[1] == 0) return a; break;
        case CL_SEL:
            if (is[0]) return k[0] ? b : d;
            if (b == d) return b;
            break;
        }
    }
    out = temps(c, gives_wide(op) ? 2 : 1);
    emit(c, op, out, a, b, d);
    return out;
}
#define OP2(op, a, b) one(c, op, a, b, 0)
#define OP1(op, a) one(c, op, a, 0, 0)

/* ---- Types ---- */

static const Type KNOWN[] = {
    { .kind = T_VOID, .n = 1, .size = 1, .align = 1 }, { .kind = T_BOOL, .n = 1, .size = 1, .align = 1 },
    { .kind = T_CHAR, .n = 1, .size = 1, .align = 1 }, { .kind = T_UCHAR, .n = 1, .size = 1, .align = 1 },
    { .kind = T_SHORT, .n = 1, .size = 2, .align = 2 }, { .kind = T_USHORT, .n = 1, .size = 2, .align = 2 },
    { .kind = T_INT, .n = 1, .size = 4, .align = 4 }, { .kind = T_UINT, .n = 1, .size = 4, .align = 4 },
    { .kind = T_LONG, .n = 1, .size = 8, .align = 8 }, { .kind = T_ULONG, .n = 1, .size = 8, .align = 8 },
    { .kind = T_HALF, .n = 1, .size = 2, .align = 2 }, { .kind = T_FLOAT, .n = 1, .size = 4, .align = 4 },
};
static const char *const NAMES[] = {
    "void", "bool", "char", "uchar", "short", "ushort", "int", "uint", "long", "ulong", "half", "float",
};

static int is_number(const Type *t) { return t->kind >= T_BOOL && t->kind <= T_FLOAT; }
static int is_single(const Type *t) { return is_number(t) && t->n == 1; }
static int is_wide(const Type *t) { return t->kind == T_LONG || t->kind == T_ULONG; }
static int is_real(const Type *t) { return t->kind == T_FLOAT || t->kind == T_HALF; }
static int is_whole(const Type *t) { return t->kind >= T_BOOL && t->kind <= T_ULONG; }
static int is_unsigned(const Type *t) {
    return t->kind == T_BOOL || t->kind == T_UCHAR || t->kind == T_USHORT || t->kind == T_UINT || t->kind == T_ULONG;
}

static const Type *single(int kind) { return &KNOWN[kind]; }

static void find_leaves(Compiler *c, Type *t);

static const Type *vector(Compiler *c, int kind, int n) {
    static const uint8_t place[17] = { [2] = 0, [3] = 1, [4] = 2, [8] = 3, [16] = 4 };
    if (n == 1) return single(kind);
    const Type **at = &c->vectors[kind][place[n]];
    if (*at) return *at;
    Type *t = take(c, sizeof *t);
    *t = (Type){ .kind = kind, .n = n };
    t->size = t->align = KNOWN[kind].size * (n == 3 ? 4 : n);
    find_leaves(c, t);
    return *at = t;
}

static const Type *pointer(Compiler *c, const Type *to, int space) {
    Type *t = take(c, sizeof *t);
    *t = (Type){ .kind = T_POINTER, .n = 1, .size = 4, .align = 4, .space = space, .to = to };
    return t;
}

static const Type *array(Compiler *c, const Type *to, int count) {
    Type *t = take(c, sizeof *t);
    if (count > 0 && to->size > (1 << 28) / count) fail(c, "the array is too large");
    *t = (Type){ .kind = T_ARRAY, .n = 1, .size = to->size * count, .align = to->align, .to = to, .count = count, .leaves = -1 };
    return t;
}

/* The single numbers of a type, for a value in temporaries. */
static int leaves(const Type *t) { return t->kind <= T_FLOAT && t->n == 1 ? 1 : t->kind == T_POINTER ? 1 : t->leaves; }
static const Type *leaf(const Type *t, int i) { return t->leaf ? t->leaf[i] : t; }
static int leaf_at(const Type *t, int i) { return t->leaf_at ? t->leaf_at[i] : 0; }

static void find_leaves(Compiler *c, Type *t) {
    int n = 0;
    if (t->kind == T_STRUCT) {
        if (t->is_union) n = -1;
        for (int i = 0; i < t->field_count && n >= 0; i++) {
            int more = leaves(t->fields[i].type);
            n = more < 0 || n + more > 48 ? -1 : n + more;
        }
    } else {
        n = t->n;
    }
    t->leaves = n;
    if (n <= 0) return;
    t->leaf = take(c, (size_t)n * sizeof *t->leaf);
    t->leaf_at = take(c, (size_t)n * sizeof *t->leaf_at);
    int at = 0;
    if (t->kind != T_STRUCT) {
        for (int i = 0; i < n; i++) { t->leaf[i] = single(t->kind); t->leaf_at[i] = i * KNOWN[t->kind].size; }
        return;
    }
    for (int i = 0; i < t->field_count; i++) {
        const Type *f = t->fields[i].type;
        for (int k = 0; k < leaves(f); k++, at++) {
            t->leaf[at] = leaf(f, k);
            t->leaf_at[at] = t->fields[i].at + leaf_at(f, k);
        }
    }
}

static const char *name_of(Compiler *c, const Type *t) {
    char *out;
    if (t->kind == T_STRUCT) return t->name ? t->name : "struct";
    if (t->kind == T_POINTER || t->kind == T_ARRAY) {
        const char *to = name_of(c, t->to);
        out = take(c, strlen(to) + 20);
        if (t->kind == T_POINTER) sprintf(out, "%s*", to);
        else sprintf(out, "%s[%d]", to, t->count);
        return out;
    }
    if (t->n == 1) return NAMES[t->kind];
    out = take(c, 16);
    sprintf(out, "%s%d", NAMES[t->kind], t->n);
    return out;
}

static int same(const Type *a, const Type *b) {
    if (a == b) return 1;
    if (a->kind != b->kind || a->n != b->n) return 0;
    if (a->kind == T_POINTER) return a->space == b->space && same(a->to, b->to);
    if (a->kind == T_ARRAY) return a->count == b->count && same(a->to, b->to);
    return a->kind != T_STRUCT;
}

/* ---- Values ---- */

static Val value(Compiler *c, const Type *t, int n) {
    return (Val){ .type = t, .what = V_VALUE, .n = n, .r = take(c, (size_t)(n ? n : 1) * 4) };
}
static Val value1(Compiler *c, const Type *t, uint32_t r) { Val v = value(c, t, 1); v.r[0] = r; return v; }

/* Temporaries for a value. */
static Val fresh(Compiler *c, const Type *t) {
    Val v = value(c, t, leaves(t));
    for (int i = 0; i < v.n; i++) v.r[i] = temps(c, is_wide(leaf(t, i)) ? 2 : 1);
    return v;
}

static uint32_t as_what(const Type *t) {
    switch (t->kind) {
    case T_BOOL: case T_UCHAR: return AS_U8;
    case T_CHAR: return AS_S8;
    case T_SHORT: return AS_S16;
    case T_USHORT: case T_HALF: return AS_U16;
    default: return AS_WORD;
    }
}

static Val in_memory(const Type *t, uint32_t base, int32_t at, int space) {
    return (Val){ .type = t, .what = V_MEMORY, .base = base, .at = at, .space = space };
}

static uint32_t address(Compiler *c, const Val *v) { return OP2(CL_ADD, v->base, word(c, (uint32_t)v->at)); }

static uint32_t load(Compiler *c, uint32_t base, int32_t at, int space, const Type *t) {
    uint32_t to = temps(c, is_wide(t) ? 2 : 1);
    emit(c, CL_LOAD, to, base, (uint32_t)at, (uint32_t)space | as_what(t));
    if (is_wide(t)) emit(c, CL_LOAD, to + 1, base, (uint32_t)at + 4, (uint32_t)space);
    if (t->kind == T_HALF) return OP1(CL_H2F, to);
    return to;
}

static void save(Compiler *c, uint32_t base, int32_t at, int space, const Type *t, uint32_t from) {
    if (t->kind == T_HALF) from = OP1(CL_F2H, from);
    emit(c, CL_STORE, (uint32_t)at, base, from, (uint32_t)space | as_what(t));
    if (is_wide(t)) emit(c, CL_STORE, (uint32_t)at + 4, base, from + 1, (uint32_t)space);
}

/* The numbers themselves. An array becomes a pointer to its first element. */
static Val get(Compiler *c, Val v) {
    if (v.type->kind == T_ARRAY) {
        Val out = value1(c, pointer(c, v.type->to, v.space), address(c, &v));
        return out;
    }
    if (v.what != V_MEMORY) { v.what = V_VALUE; return v; }
    int n = v.chosen ? v.chosen : leaves(v.type);
    if (n < 0) return v;                    /* stays in memory */
    Val out = value(c, v.type, n);
    for (int i = 0; i < n; i++) {
        const Type *t = v.chosen ? single(v.type->kind) : leaf(v.type, i);
        int at = v.chosen ? v.choice[i] * t->size : leaf_at(v.type, i);
        out.r[i] = load(c, v.base, v.at + at, v.space, t);
    }
    return out;
}

/* Whether the code since `from` changes numbers of `v`. */
static int changed(Compiler *c, const Val *v, int from) {
    if (v->what == V_MEMORY) return 0;
    for (int i = from; i < here(c); i++) {
        const ClIns *p = &c->kernel->code[i];
        if (p->op == CL_STORE || p->op >= CL_IF || p->op == CL_NOP) continue;
        uint32_t size = gives_wide(p->op) ? 2 : 1;
        for (int k = 0; k < v->n; k++) {
            if (KIND_OF(v->r[k]) == OF_TEMP && p->dst <= v->r[k] + is_wide(leaf(v->type, k)) && p->dst + size > v->r[k]) return 1;
        }
    }
    return 0;
}

/* Keeps the old numbers of `v` if the code since `from` has changed them, as in `x + f(&x)`. */
static void guard(Compiler *c, Val *v, int from) {
    if (!changed(c, v, from)) return;
    Val copy = fresh(c, v->type);
    for (int i = v->n - 1; i >= 0; i--) {
        if (is_wide(leaf(v->type, i))) emit_at(c, from, (ClIns){ CL_MOV, copy.r[i] + 1, v->r[i] + 1, 0, 0 });
        emit_at(c, from, (ClIns){ CL_MOV, copy.r[i], v->r[i], 0, 0 });
    }
    *v = copy;
}

static int reads(const ClIns *p, uint32_t temp) {
    if (p->op == CL_LOAD) return p->a == temp;
    int n = numbers_used(p->op), wide = is_wide_op(p->op);
    #define IS(x) ((x) == temp || (wide && (x) + 1 == temp))
    return IS(p->a) || (n > 1 && IS(p->b)) || (n > 2 && IS(p->c));
    #undef IS
}

static void move(Compiler *c, uint32_t to, uint32_t from, int wide) {
    if (to == from) return;
    emit(c, CL_MOV, to, from, 0, 0);
    if (wide) emit(c, CL_MOV, to + 1, from + 1, 0, 0);
}

static void copy_memory(Compiler *c, const Val *to, const Val *from, int size) {
    static const struct { int size; uint32_t as; } ways[] = { { 4, AS_WORD }, { 2, AS_U16 }, { 1, AS_U8 } };
    int at = 0;
    for (int w = 0; w < 3; w++) {
        for (; at + ways[w].size <= size && (w || to->type->align >= 4); at += ways[w].size) {
            uint32_t x = temps(c, 1);
            emit(c, CL_LOAD, x, from->base, (uint32_t)(from->at + at), (uint32_t)from->space | ways[w].as);
            emit(c, CL_STORE, (uint32_t)(to->at + at), to->base, x, (uint32_t)to->space | ways[w].as);
            c->top--;
        }
    }
}

/* Puts `from` where `to` is. `free_from`: temporaries from there on belong only to this statement. */
static void store(Compiler *c, const Val *to, Val from, int free_from) {
    if (to->what == V_VALUE) fail(c, "this cannot be changed");
    from = get(c, from);
    if (to->what == V_MEMORY) {
        if (from.what == V_MEMORY) { copy_memory(c, to, &from, to->type->size); return; }
        for (int i = 0; i < from.n; i++) {
            const Type *t = to->chosen ? single(to->type->kind) : leaf(to->type, i);
            save(c, to->base, to->at + (to->chosen ? to->choice[i] * t->size : leaf_at(to->type, i)), to->space, t, from.r[i]);
        }
        return;
    }
    ClKernel *o = c->kernel;
    int n = from.n, wide = 0;
    for (int i = 0; i < n; i++) wide |= is_wide(leaf(to->type, i));
    /* The code that has just made the numbers puts them there itself. */
    if (!wide && o && n <= o->count) {
        ClIns *p = o->code + o->count - n;
        int fine = 1;
        for (int i = 0; i < n && fine; i++) {
            fine = p[i].op != CL_NOP && p[i].op != CL_STORE && p[i].op < CL_ATOMIC && !gives_wide(p[i].op)
                && KIND_OF(from.r[i]) == OF_TEMP && (int)from.r[i] >= free_from && p[i].dst == from.r[i];
            for (int k = 0; k < i && fine; k++) fine = !reads(&p[i], to->r[k]) && !reads(&p[i], from.r[k]) && from.r[k] != from.r[i];
        }
        if (fine) { for (int i = 0; i < n; i++) p[i].dst = to->r[i]; return; }
    }
    /* `v.xy = v.yx` reads what it changes. */
    int mixes = 0;
    for (int i = 0; i < n; i++) for (int k = i + 1; k < n; k++) mixes |= from.r[k] == to->r[i];
    if (mixes) {
        Val copy = fresh(c, from.type);
        for (int i = 0; i < n; i++) move(c, copy.r[i], from.r[i], is_wide(leaf(to->type, i)));
        from = copy;
    }
    for (int i = 0; i < n; i++) move(c, to->r[i], from.r[i], is_wide(leaf(to->type, i)));
}

/* ---- One number to another type ---- */

static uint32_t narrow(Compiler *c, uint32_t x, int kind) {
    switch (kind) {
    case T_CHAR: return OP1(CL_SX8, x);
    case T_UCHAR: return OP1(CL_ZX8, x);
    case T_SHORT: return OP1(CL_SX16, x);
    case T_USHORT: return OP1(CL_ZX16, x);
    default: return x;
    }
}

static uint32_t pair(Compiler *c, uint32_t low, uint32_t high) {
    uint32_t a, b;
    if (known(c, low, &a) && known(c, high, &b)) return word_long(c, a | (uint64_t)b << 32);
    uint32_t to = temps(c, 2);
    emit(c, CL_MOV, to, low, 0, 0);
    emit(c, CL_MOV, to + 1, high, 0, 0);
    return to;
}

static uint32_t truth(Compiler *c, uint32_t x, const Type *t) {
    if (t->kind == T_BOOL) return x;
    if (is_real(t)) return OP2(CL_FNE, x, c->zero);
    if (is_wide(t)) return OP2(CL_NE, OP2(CL_OR, x, x + 1), c->zero);
    return OP2(CL_NE, x, c->zero);
}

static uint32_t converted(Compiler *c, uint32_t x, const Type *from, const Type *to) {
    int a = from->kind, b = to->kind;
    if (a == T_POINTER) a = T_UINT;
    if (b == T_POINTER) b = T_UINT;
    if (a == b || (is_real(from) && is_real(to))) return x;
    if (b == T_BOOL) return truth(c, x, from);
    if (is_real(from)) {
        if (b == T_LONG) return OP1(CL_F2S64, x);
        if (b == T_ULONG) return OP1(CL_F2U64, x);
        return narrow(c, OP1(b == T_UINT ? CL_F2U : CL_F2S, x), b);
    }
    if (b == T_FLOAT || b == T_HALF) {
        uint64_t k;
        if (is_wide(from)) {
            if (known_long(c, x, &k)) return real(c, a == T_LONG ? (float)(int64_t)k : (float)k);
            return OP1(a == T_LONG ? CL_S2F64 : CL_U2F64, x);
        }
        return OP1(a == T_UINT ? CL_U2F : CL_S2F, x);
    }
    if (b == T_LONG || b == T_ULONG) {
        if (is_wide(from)) return x;
        return pair(c, x, is_unsigned(from) || from->kind == T_POINTER ? c->zero : OP2(CL_SHR_S, x, word(c, 31)));
    }
    if (is_wide(from)) return narrow(c, x, b);
    /* A smaller type always fits. */
    if (KNOWN[b].size > KNOWN[a].size || b == T_INT || b == T_UINT) return x;
    return narrow(c, x, b);
}

/* What `convert_..._sat` does. */
static uint32_t saturated(Compiler *c, uint32_t x, const Type *from, const Type *to) {
    static const int64_t least[] = { 0, 0, -128, 0, -32768, 0, INT32_MIN, 0 }, most[] = { 0, 1, 127, 255, 32767, 65535, INT32_MAX, UINT32_MAX };
    int b = to->kind;
    if (b >= T_LONG || is_wide(from)) return converted(c, x, from, to);
    if (is_real(from)) {
        if (b == T_UINT) return OP1(CL_F2U, x);
        x = OP1(CL_F2S, x);
        from = single(T_INT);
    }
    if (is_unsigned(from)) return OP2(CL_MIN_U, x, word(c, (uint32_t)most[b]));
    if (b == T_UINT) return OP2(CL_MAX_S, x, c->zero);
    return OP2(CL_MIN_S, OP2(CL_MAX_S, x, word(c, (uint32_t)least[b])), word(c, (uint32_t)most[b]));
}

/* The value as another type: every number of a vector, or one number for all. */
static Val cast(Compiler *c, Val v, const Type *to) {
    v = get(c, v);
    if (to->kind == T_VOID) return value(c, to, 0);
    if (same(v.type, to)) { v.type = to; return v; }
    if (to->kind == T_POINTER) {
        if (v.type->kind == T_POINTER) {
            uint32_t k;
            if (v.type->space != to->space && !(known(c, v.r[0], &k) && k == 0)) fail(c, "a pointer cannot go into another memory");
            v.type = to;
            return v;
        }
        if (!is_single(v.type) || !is_whole(v.type)) fail(c, "%s cannot become a pointer", name_of(c, v.type));
        return value1(c, to, converted(c, v.r[0], v.type, single(T_UINT)));
    }
    if (v.type->kind == T_POINTER && is_single(to) && is_whole(to)) return value1(c, to, converted(c, v.r[0], v.type, to));
    if (!is_number(v.type) || !is_number(to) || (v.type->n != 1 && v.type->n != to->n)) {
        fail(c, "%s cannot become %s", name_of(c, v.type), name_of(c, to));
    }
    Val out = value(c, to, to->n);
    for (int i = 0; i < to->n; i++) {
        if (i && v.n == 1) { out.r[i] = out.r[0]; continue; }
        out.r[i] = converted(c, v.r[i], v.type, single(to->kind));
        /* The truth of a vector is -1. */
        if (v.type->kind == T_BOOL && to->n > 1 && !is_real(to)) out.r[i] = converted(c, OP2(CL_SUB, c->zero, v.r[i]), single(T_INT), single(to->kind));
    }
    return out;
}

/* A number for all items that is known now. */
static int64_t known_number(Compiler *c, Val v) {
    v = get(c, v);
    uint32_t k;
    if (v.n != 1 || !is_whole(v.type)) fail(c, "a whole number is missing");
    if (is_wide(v.type)) {
        uint64_t l;
        if (!known_long(c, v.r[0], &l)) fail(c, "this number must be known when the program is built");
        return (int64_t)l;
    }
    if (!known(c, v.r[0], &k)) fail(c, "this number must be known when the program is built");
    return is_unsigned(v.type) ? (int64_t)k : (int32_t)k;
}

static Val integer(Compiler *c, int32_t x) { return value1(c, single(T_INT), word(c, (uint32_t)x)); }

/* ---- Reading ---- */

static const Word *now(Compiler *c) { return &c->words.all[c->at]; }
static const Word *next(Compiler *c) {
    const Word *w = now(c);
    c->line = w->line;
    if (w->kind != W_END) c->at++;
    return w;
}
static int accept(Compiler *c, int sign) {
    if (!is_sign(now(c), sign)) return 0;
    next(c);
    return 1;
}
static int accept_word(Compiler *c, const char *text) {
    if (!is_word(now(c), text)) return 0;
    next(c);
    return 1;
}
static void expect(Compiler *c, int sign) {
    const Word *w = now(c);
    c->line = w->line;
    if (!is_sign(w, sign)) fail(c, "'%c' is missing before '%s'", sign, w->text);
    next(c);
}

static void deeper(Compiler *c) { if (++c->depth > 400) fail(c, "too much inside of each other"); }

static void *add_name(Compiler *c, const char *name, Val v, const Type *type) {
    if (c->name_count == c->name_room) {
        int room = c->name_room ? c->name_room * 2 : 128;
        c->names = grown(c, c->names, (size_t)c->name_count * sizeof(Name), (size_t)room * sizeof(Name));
        c->name_room = room;
    }
    c->names[c->name_count] = (Name){ name, v, type };
    return &c->names[c->name_count++];
}
static Name *find_name(Compiler *c, const char *name) {
    for (int i = c->name_count - 1; i >= 0; i--) {
        if (i >= c->hide_from && i < c->hide_to) continue;
        if (strcmp(c->names[i].name, name) == 0) return &c->names[i];
    }
    return NULL;
}

typedef struct { int space, has_space, is_typedef, is_const, access; int fixed[3], hint[3], is_kernel, align, packed; } Marks;

static Val expression(Compiler *c);
static Val assignment(Compiler *c);
static const Type *type_of_words(Compiler *c, Marks *m);
static const Type *declarator(Compiler *c, const Type *t, Marks *m, const char **name);

/* A name such as `float4`, or 0. */
static const Type *known_type(Compiler *c, const char *s) {
    static const struct { const char *name; int kind; } more[] = {
        { "size_t", T_UINT }, { "ptrdiff_t", T_INT }, { "intptr_t", T_INT }, { "uintptr_t", T_UINT },
        { "_Bool", T_BOOL }, { "cl_mem_fence_flags", T_UINT },
    };
    for (size_t i = 0; i < sizeof more / sizeof more[0]; i++) if (!strcmp(s, more[i].name)) return single(more[i].kind);
    if (!strncmp(s, "double", 6) && !s[6 + strspn(s + 6, "0123456789")]) fail(c, "double is not supported (there is no cl_khr_fp64)");
    if (!strncmp(s, "image", 5) && strstr(s, "_t")) fail(c, "images are not supported (CL_DEVICE_IMAGE_SUPPORT is CL_FALSE)");
    for (int k = T_VOID; k <= T_FLOAT; k++) {
        size_t n = strlen(NAMES[k]);
        if (strncmp(s, NAMES[k], n)) continue;
        if (!s[n]) return single(k);
        if (k < T_CHAR) continue;
        static const char *const sizes[] = { "2", "3", "4", "8", "16" };
        static const int numbers[] = { 2, 3, 4, 8, 16 };
        for (int i = 0; i < 5; i++) if (!strcmp(s + n, sizes[i])) return vector(c, k, numbers[i]);
    }
    return NULL;
}

static int space_of(const char *s) {
    if (s[0] == '_' && s[1] == '_') s += 2;
    return !strcmp(s, "global") || !strcmp(s, "constant") ? IN_GLOBAL : !strcmp(s, "local") ? IN_LOCAL
         : !strcmp(s, "private") ? IN_PRIVATE : -1;
}

static const char *const MARKS[] = {
    "const", "volatile", "restrict", "__restrict", "inline", "static", "extern", "register", "typedef", "kernel",
    "__kernel", "__attribute__", "struct", "union", "enum", "unsigned", "signed", "__inline", "__const",
    "read_only", "write_only", "__read_only", "__write_only", "read_write", "__read_write",
};

static int begins_type(Compiler *c, const Word *w) {
    if (w->kind != W_NAME) return 0;
    if (space_of(w->text) >= 0) return 1;
    for (size_t i = 0; i < sizeof MARKS / sizeof MARKS[0]; i++) if (!strcmp(w->text, MARKS[i])) return 1;
    Name *n = find_name(c, w->text);
    if (n) return n->type != NULL;
    return known_type(c, w->text) != NULL;
}

static void attributes(Compiler *c, Marks *m) {
    while (accept_word(c, "__attribute__")) {
        expect(c, '(');
        expect(c, '(');
        while (!is_sign(now(c), ')')) {
            const char *what = next(c)->text;
            int numbers[3] = { 0, 0, 0 }, n = 0;
            if (accept(c, '(')) {
                while (!accept(c, ')')) {
                    if (begins_type(c, now(c))) { Marks ignored = { 0 }; type_of_words(c, &ignored); }
                    else if (n < 3) numbers[n++] = (int)known_number(c, assignment(c));
                    else next(c);
                    accept(c, ',');
                }
            }
            if (strstr(what, "reqd_work_group_size")) memcpy(m->fixed, numbers, sizeof numbers);
            else if (strstr(what, "work_group_size_hint")) memcpy(m->hint, numbers, sizeof numbers);
            else if (strstr(what, "aligned")) m->align = n ? numbers[0] : 16;
            else if (strstr(what, "packed")) m->packed = 1;
            if (!accept(c, ',')) break;
        }
        expect(c, ')');
        expect(c, ')');
    }
}

static void lay_out(Compiler *c, Type *t, int packed, int align) {
    int at = 0, most = 1;
    for (int i = 0; i < t->field_count; i++) {
        const Type *f = t->fields[i].type;
        int a = packed ? 1 : f->align;
        if (a > most) most = a;
        if (t->is_union) { t->fields[i].at = 0; if (f->size > at) at = f->size; continue; }
        at = (at + a - 1) / a * a;
        t->fields[i].at = at;
        at += f->size;
    }
    if (align > most) most = align;
    t->align = most;
    t->size = (at + most - 1) / most * most;
    t->is_whole = 1;
    find_leaves(c, t);
    if (packed) t->leaves = -1;     /* its numbers may lie anywhere */
}

static const Type *struct_type(Compiler *c, int is_union) {
    Marks m = { 0 };
    attributes(c, &m);
    const char *name = NULL;
    Type *t = NULL;
    if (now(c)->kind == W_NAME) {
        name = next(c)->text;
        for (int i = c->tag_count - 1; i >= 0 && !t; i--) if (!strcmp(c->tags[i].name, name)) t = (Type *)c->tags[i].type;
    }
    if (!t || (is_sign(now(c), '{') && t->is_whole)) {
        t = take(c, sizeof *t);
        *t = (Type){ .kind = T_STRUCT, .n = 1, .name = name, .is_union = is_union, .align = 1 };
        if (name) {
            if (c->tag_count == 256) fail(c, "too many structs");
            c->tags[c->tag_count++] = (Name){ .name = name, .type = t };
        }
    }
    if (!accept(c, '{')) return t;
    Field fields[256];
    int n = 0;
    while (!accept(c, '}')) {
        Marks own = { 0 };
        const Type *base = type_of_words(c, &own);
        if (accept(c, ';')) {
            /* A struct without a name: its fields belong to this one. */
            if (base->kind == T_STRUCT && n < 256) fields[n++] = (Field){ "", base, 0 };
            continue;
        }
        do {
            const char *field;
            const Type *type = declarator(c, base, &own, &field);
            if (n == 256) fail(c, "too many fields");
            if (!field) fail(c, "a field has no name");
            if (type->kind == T_VOID || (type->kind == T_STRUCT && !type->is_whole)) fail(c, "the type of %s is not known", field);
            if (accept(c, ':')) fail(c, "fields of single bits are not supported");
            fields[n++] = (Field){ field, type, 0 };
        } while (accept(c, ','));
        attributes(c, &own);
        expect(c, ';');
    }
    attributes(c, &m);
    t->fields = take(c, (size_t)(n ? n : 1) * sizeof(Field));
    memcpy(t->fields, fields, (size_t)n * sizeof(Field));
    t->field_count = n;
    lay_out(c, t, m.packed, m.align);
    return t;
}

static const Type *enum_type(Compiler *c) {
    if (now(c)->kind == W_NAME) next(c);
    if (accept(c, '{')) {
        int32_t value = 0;
        while (!accept(c, '}')) {
            const char *name = next(c)->text;
            if (accept(c, '=')) value = (int32_t)known_number(c, assignment(c));
            add_name(c, name, integer(c, value++), NULL);
            if (!accept(c, ',')) { expect(c, '}'); break; }
        }
    }
    return single(T_INT);
}

/* The words of a type up to the name: `global const float4`. */
static const Type *type_of_words(Compiler *c, Marks *m) {
    const Type *t = NULL;
    int has_sign = 0, is_unsigned_ = 0;
    for (;;) {
        const Word *w = now(c);
        if (w->kind != W_NAME) break;
        const char *s = w->text;
        c->line = w->line;
        int space = space_of(s);
        if (space >= 0) {
            m->space = space;
            m->has_space = strstr(s, "constant") ? 2 : 1;
            if (m->has_space == 2) m->is_const = 1;
        } else if (!strcmp(s, "const") || !strcmp(s, "__const")) { m->is_const = 1; m->access |= 1; }
        else if (!strcmp(s, "restrict") || !strcmp(s, "__restrict")) m->access |= 2;
        else if (!strcmp(s, "volatile")) m->access |= 4;
        else if (!strcmp(s, "typedef")) m->is_typedef = 1;
        else if (!strcmp(s, "kernel") || !strcmp(s, "__kernel")) m->is_kernel = 1;
        else if (!strcmp(s, "__attribute__")) { attributes(c, m); continue; }
        else if (!strcmp(s, "unsigned") || !strcmp(s, "signed")) { has_sign = 1; is_unsigned_ = s[0] == 'u'; }
        else if (!strcmp(s, "struct") || !strcmp(s, "union")) { next(c); t = struct_type(c, s[0] == 'u'); continue; }
        else if (!strcmp(s, "enum")) { next(c); t = enum_type(c); continue; }
        else if (!strcmp(s, "inline") || !strcmp(s, "__inline") || !strcmp(s, "static") || !strcmp(s, "extern")
                 || !strcmp(s, "register")) { }
        else {
            /* `long long`, `short int` */
            if (t && t->n == 1 && (t->kind == T_LONG || t->kind == T_SHORT) && (!strcmp(s, "int") || !strcmp(s, "long"))) { next(c); continue; }
            if (t || (has_sign && find_name(c, s))) break;
            Name *n = find_name(c, s);
            const Type *found = n ? n->type : known_type(c, s);
            if (!found) break;
            t = found;
        }
        next(c);
    }
    if (!t) {
        if (!has_sign) fail(c, "a type is missing before '%s'", now(c)->text);
        t = single(T_INT);
    }
    if (is_unsigned_ && t->kind >= T_CHAR && t->kind <= T_LONG && !is_unsigned(t)) t = single(t->kind + 1);
    return t;
}

/* The rest of a type: pointers, the name and arrays. */
static const Type *declarator(Compiler *c, const Type *t, Marks *m, const char **name) {
    *name = NULL;
    int space = m->has_space ? m->space : IN_PRIVATE;
    while (accept(c, '*')) {
        Type *p = (Type *)pointer(c, t, space);
        p->is_const = m->is_const;
        t = p;
        space = IN_PRIVATE;
        for (;;) {
            const Word *w = now(c);
            if (w->kind != W_NAME) break;
            int own = space_of(w->text);
            if (own >= 0) space = own;
            else if (is_word(w, "restrict") || is_word(w, "__restrict")) m->access |= 2;
            else if (is_word(w, "volatile")) m->access |= 4;
            else if (!is_word(w, "const")) break;
            next(c);
        }
    }
    if (is_sign(now(c), '(') && is_sign(&c->words.all[c->at + 1], '*')) fail(c, "pointers to arrays and functions are not supported");
    attributes(c, m);
    if (now(c)->kind == W_NAME) *name = next(c)->text;
    int counts[8], n = 0;
    while (accept(c, '[')) {
        if (n == 8) fail(c, "too many dimensions");
        counts[n] = -1;
        if (!is_sign(now(c), ']')) {
            int64_t count = known_number(c, assignment(c));
            if (count < 0 || count > 1 << 28) fail(c, "the size of an array is wrong");
            counts[n] = (int)count;
        }
        n++;
        expect(c, ']');
    }
    for (int i = n - 1; i >= 0; i--) {
        if (counts[i] < 0) {
            /* Its size comes from the values behind it. */
            Type *open = take(c, sizeof *open);
            *open = (Type){ .kind = T_ARRAY, .n = 1, .align = t->align, .to = t, .count = -1, .leaves = -1 };
            t = open;
        } else {
            t = array(c, t, counts[i]);
        }
    }
    attributes(c, m);
    return t;
}

/* A type in parentheses or in sizeof. */
static const Type *type_name(Compiler *c) {
    Marks m = { 0 };
    const char *name;
    const Type *t = type_of_words(c, &m);
    t = declarator(c, t, &m, &name);
    if (name) fail(c, "'%s' does not belong here", name);
    return t;
}

/* ---- Operations ---- */

static const Type *common(Compiler *c, const Type *a, const Type *b) {
    if (!is_number(a) || !is_number(b)) fail(c, "%s and %s do not go together", name_of(c, a), name_of(c, b));
    if (a->n > 1 && b->n > 1) {
        if (a->n != b->n || a->kind != b->kind) fail(c, "%s and %s do not go together", name_of(c, a), name_of(c, b));
        return a;
    }
    if (a->n > 1) return a;
    if (b->n > 1) return b;
    int k = a->kind > b->kind ? a->kind : b->kind;
    if (k == T_HALF) k = T_FLOAT;
    return single(k < T_INT ? T_INT : k);
}

/* One operation on single numbers of a type. Truths are 0 or 1. */
static uint32_t operate(Compiler *c, int sign, uint32_t a, uint32_t b, const Type *t) {
    if (is_real(t)) {
        switch (sign) {
        case '+': return OP2(CL_FADD, a, b);
        case '-': return OP2(CL_FSUB, a, b);
        case '*': return OP2(CL_FMUL, a, b);
        case '/': return OP2(CL_FDIV, a, b);
        case '<': return OP2(CL_FLT, a, b);
        case '>': return OP2(CL_FLT, b, a);
        case TWO('<', '='): return OP2(CL_FLE, a, b);
        case TWO('>', '='): return OP2(CL_FLE, b, a);
        case TWO('=', '='): return OP2(CL_FEQ, a, b);
        case TWO('!', '='): return OP2(CL_FNE, a, b);
        }
        fail(c, "float has no such operation");
    }
    int u = is_unsigned(t);
    if (is_wide(t)) {
        uint64_t x, y;
        if (known_long(c, a, &x) && known_long(c, b, &y)) {
            int64_t p = (int64_t)x, q = (int64_t)y;
            switch (sign) {
            case '+': return word_long(c, x + y);
            case '-': return word_long(c, x - y);
            case '*': return word_long(c, x * y);
            case '&': return word_long(c, x & y);
            case '|': return word_long(c, x | y);
            case '^': return word_long(c, x ^ y);
            case '/': if (y && q != -1) return word_long(c, u ? x / y : (uint64_t)(p / q)); break;
            case '%': if (y && q != -1) return word_long(c, u ? x % y : (uint64_t)(p % q)); break;
            }
        }
        switch (sign) {
        case '+': return OP2(CL_LADD, a, b);
        case '-': return OP2(CL_LSUB, a, b);
        case '*': return OP2(CL_LMUL, a, b);
        case '/': return OP2(u ? CL_LDIV_U : CL_LDIV_S, a, b);
        case '%': return OP2(u ? CL_LREM_U : CL_LREM_S, a, b);
        case '&': case '|': case '^': {
            uint32_t op = sign == '&' ? CL_AND : sign == '|' ? CL_OR : CL_XOR;
            uint32_t low = OP2(op, a, b), high = OP2(op, a + 1, b + 1);
            return pair(c, low, high);
        }
        case '<': return OP2(u ? CL_LLT_U : CL_LLT_S, a, b);
        case '>': return OP2(u ? CL_LLT_U : CL_LLT_S, b, a);
        case TWO('<', '='): return OP2(CL_XOR, OP2(u ? CL_LLT_U : CL_LLT_S, b, a), c->one_);
        case TWO('>', '='): return OP2(CL_XOR, OP2(u ? CL_LLT_U : CL_LLT_S, a, b), c->one_);
        case TWO('=', '='): return OP2(CL_AND, OP2(CL_EQ, a, b), OP2(CL_EQ, a + 1, b + 1));
        case TWO('!', '='): return OP2(CL_OR, OP2(CL_NE, a, b), OP2(CL_NE, a + 1, b + 1));
        }
        fail(c, "long has no such operation");
    }
    uint32_t out;
    switch (sign) {
    case '+': out = OP2(CL_ADD, a, b); break;
    case '-': out = OP2(CL_SUB, a, b); break;
    case '*': out = OP2(CL_MUL, a, b); break;
    case '/': out = OP2(u ? CL_DIV_U : CL_DIV_S, a, b); break;
    case '%': out = OP2(u ? CL_REM_U : CL_REM_S, a, b); break;
    case '&': return OP2(CL_AND, a, b);
    case '|': return OP2(CL_OR, a, b);
    case '^': return OP2(CL_XOR, a, b);
    case '<': return OP2(u ? CL_LT_U : CL_LT_S, a, b);
    case '>': return OP2(u ? CL_LT_U : CL_LT_S, b, a);
    case TWO('<', '='): return OP2(u ? CL_LE_U : CL_LE_S, a, b);
    case TWO('>', '='): return OP2(u ? CL_LE_U : CL_LE_S, b, a);
    case TWO('=', '='): return OP2(CL_EQ, a, b);
    case TWO('!', '='): return OP2(CL_NE, a, b);
    default: fail(c, "%s has no such operation", name_of(c, t));
    }
    return narrow(c, out, t->kind);
}

static uint32_t shifted(Compiler *c, int left, uint32_t a, uint32_t b, const Type *t) {
    if (is_wide(t)) return OP2(left ? CL_LSHL : is_unsigned(t) ? CL_LSHR_U : CL_LSHR_S, a, b);
    int most = KNOWN[t->kind].size * 8 - 1;
    b = OP2(CL_AND, b, word(c, (uint32_t)most));
    return left ? narrow(c, OP2(CL_SHL, a, b), t->kind) : OP2(is_unsigned(t) ? CL_SHR_U : CL_SHR_S, a, b);
}

static const Type *signed_kind(Compiler *c, const Type *t) {
    static const uint8_t to[] = {
        [T_CHAR] = T_CHAR, [T_UCHAR] = T_CHAR, [T_SHORT] = T_SHORT, [T_USHORT] = T_SHORT, [T_INT] = T_INT,
        [T_UINT] = T_INT, [T_LONG] = T_LONG, [T_ULONG] = T_LONG, [T_HALF] = T_SHORT, [T_FLOAT] = T_INT, [T_BOOL] = T_INT,
    };
    return vector(c, to[t->kind], t->n);
}

static int is_test(int sign) {
    return sign == '<' || sign == '>' || sign == TWO('<', '=') || sign == TWO('>', '=') || sign == TWO('=', '=')
        || sign == TWO('!', '=');
}

static Val plus(Compiler *c, Val p, Val i, int minus) {
    if (!is_single(i.type) || !is_whole(i.type)) fail(c, "only a whole number can be added to a pointer");
    uint32_t n = converted(c, i.r[0], i.type, single(T_UINT));
    n = OP2(CL_MUL, n, word(c, (uint32_t)p.type->to->size));
    return value1(c, p.type, OP2(minus ? CL_SUB : CL_ADD, p.r[0], n));
}

static Val binary(Compiler *c, int sign, Val a, Val b) {
    a = get(c, a);
    b = get(c, b);
    if (a.type->kind == T_POINTER || b.type->kind == T_POINTER) {
        if (is_test(sign) || (sign == '-' && b.type->kind == T_POINTER)) {
            Val x = cast(c, a, single(T_UINT)), y = cast(c, b, single(T_UINT));
            if (is_test(sign)) return value1(c, single(T_INT), operate(c, sign, x.r[0], y.r[0], x.type));
            int size = a.type->kind == T_POINTER ? a.type->to->size : 1;
            return value1(c, single(T_INT), OP2(CL_DIV_S, OP2(CL_SUB, x.r[0], y.r[0]), word(c, (uint32_t)size)));
        }
        if (sign == '+' && a.type->kind == T_POINTER) return plus(c, a, b, 0);
        if (sign == '+') return plus(c, b, a, 0);
        if (sign == '-') return plus(c, a, b, 1);
        fail(c, "pointers have no such operation");
    }
    if (sign == TWO('<', '<') || sign == TWO('>', '>')) {
        if (!is_whole(a.type) || !is_whole(b.type)) fail(c, "only whole numbers can be shifted");
        const Type *t = a.type->n == 1 && a.type->kind < T_INT ? single(T_INT) : a.type;
        if (a.type->n == 1 && b.type->n > 1) t = vector(c, a.type->kind, b.type->n);
        a = cast(c, a, t);
        if (b.n != 1 && b.n != a.n) fail(c, "%s and %s do not go together", name_of(c, a.type), name_of(c, b.type));
        Val out = value(c, t, t->n);
        for (int i = 0; i < t->n; i++) {
            uint32_t by = b.r[b.n == 1 ? 0 : i];
            out.r[i] = shifted(c, sign == TWO('<', '<'), a.r[i], by, t);
        }
        return out;
    }
    const Type *t = common(c, a.type, b.type);
    a = cast(c, a, t);
    b = cast(c, b, t);
    if (is_test(sign)) {
        Val out = value(c, t->n == 1 ? single(T_INT) : signed_kind(c, t), t->n);
        for (int i = 0; i < t->n; i++) {
            out.r[i] = operate(c, sign, a.r[i], b.r[i], single(t->kind));
            if (t->n > 1) out.r[i] = converted(c, OP2(CL_SUB, c->zero, out.r[i]), single(T_INT), single(out.type->kind));
        }
        return out;
    }
    Val out = value(c, t, t->n);
    for (int i = 0; i < t->n; i++) out.r[i] = operate(c, sign, a.r[i], b.r[i], single(t->kind));
    return out;
}

/* 0 or 1 of a condition. */
static uint32_t condition_of(Compiler *c, Val v) {
    v = get(c, v);
    if (v.type->kind == T_POINTER) return OP2(CL_NE, v.r[0], c->zero);
    if (!is_single(v.type)) fail(c, "%s is not a condition", name_of(c, v.type));
    /* A comparison is one already. */
    if (v.type->kind == T_INT && KIND_OF(v.r[0]) == OF_TEMP && here(c)) {
        const ClIns *p = &c->kernel->code[c->kernel->count - 1];
        if (p->dst == v.r[0] && ((p->op >= CL_FLT && p->op <= CL_FNE) || (p->op >= CL_LT_S && p->op <= CL_NE)
                                 || p->op == CL_LLT_S || p->op == CL_LLT_U)) return v.r[0];
    }
    return truth(c, v.r[0], v.type);
}

/* Whether the code since `from` does more than compute temporaries from `top` on. */
static int has_effects(Compiler *c, int from, int top) {
    for (int i = from; i < here(c); i++) {
        const ClIns *p = &c->kernel->code[i];
        /* `i < n ? list[i] : 0` must not look behind the end. */
        if (p->op >= CL_STORE || (int)p->dst < top || (p->op == CL_LOAD && KIND_OF(p->a) != OF_CONST)) return 1;
    }
    return here(c) - from > 24;     /* or is long */
}

#include "clc_builtin.h"
#include "clc_parse.h"
