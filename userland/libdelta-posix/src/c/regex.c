/* Regular expressions for ported programs (grep, sed, expr, test =~) (libdelta-posix,
 * LGPL-2.1-or-later).
 *
 * regcomp parses the pattern into a tree of nodes; regexec tries each start position and walks
 * the tree with backtracking, passing what is left to match as a chain of continuations on the
 * stack. The first match found is taken; repetitions are greedy. */
#include <errno.h>
#include <regex.h>
#include <stdlib.h>
#include <string.h>

enum kind { EMPTY, CHAR, ANY, SET, BOL, EOL, CAT, ALT, REP, GROUP, BACKREF, WORD_EDGE };

struct node {
    enum kind kind;
    int a, b;          /* children */
    int min, max;      /* REP; max < 0: no limit */
    int value;         /* CHAR: the byte; GROUP and BACKREF: the group */
    unsigned char set[32];
};

struct parser {
    const char *p;
    int extended, icase;
    struct node *nodes;
    int count, capacity;
    int groups;
    int error;
};

static int add(struct parser *ps, enum kind kind) {
    if (ps->count == ps->capacity) {
        int capacity = ps->capacity ? ps->capacity * 2 : 32;
        struct node *more = realloc(ps->nodes, (size_t)capacity * sizeof *more);
        if (!more) {
            ps->error = REG_ESPACE;
            return -1;
        }
        ps->nodes = more;
        ps->capacity = capacity;
    }
    struct node *n = &ps->nodes[ps->count];
    memset(n, 0, sizeof *n);
    n->kind = kind;
    n->a = n->b = -1;
    return ps->count++;
}

static int pair(struct parser *ps, enum kind kind, int a, int b) {
    if (a < 0) return b;
    if (b < 0) return a;
    int n = add(ps, kind);
    if (n >= 0) {
        ps->nodes[n].a = a;
        ps->nodes[n].b = b;
    }
    return n;
}

static void set_add(unsigned char *set, int c) { set[(unsigned char)c >> 3] |= 1 << (c & 7); }
static int set_has(const unsigned char *set, int c) { return set[(unsigned char)c >> 3] >> (c & 7) & 1; }
static int lower(int c) { return c >= 'A' && c <= 'Z' ? c + 32 : c; }
static int upper(int c) { return c >= 'a' && c <= 'z' ? c - 32 : c; }

static int in_class(const char *name, size_t length, int c) {
#define IS(text) (length == sizeof(text) - 1 && memcmp(name, text, length) == 0)
    int alpha = (c | 32) >= 'a' && (c | 32) <= 'z', digit = c >= '0' && c <= '9';
    if (IS("alpha")) return alpha;
    if (IS("digit")) return digit;
    if (IS("alnum")) return alpha || digit;
    if (IS("upper")) return c >= 'A' && c <= 'Z';
    if (IS("lower")) return c >= 'a' && c <= 'z';
    if (IS("space")) return c == ' ' || (c >= '\t' && c <= '\r');
    if (IS("blank")) return c == ' ' || c == '\t';
    if (IS("punct")) return c > 32 && c < 127 && !alpha && !digit;
    if (IS("print")) return c >= 32 && c < 127;
    if (IS("graph")) return c > 32 && c < 127;
    if (IS("cntrl")) return c < 32 || c == 127;
    if (IS("xdigit")) return digit || ((c | 32) >= 'a' && (c | 32) <= 'f');
    return -1;
#undef IS
}

/* After the '['. */
static int bracket(struct parser *ps) {
    int n = add(ps, SET);
    if (n < 0) return -1;
    unsigned char set[32] = {0};
    int negate = *ps->p == '^';
    if (negate) ps->p++;
    int first = 1;
    while (*ps->p && (first || *ps->p != ']')) {
        first = 0;
        if (ps->p[0] == '[' && ps->p[1] == ':') {
            const char *end = strstr(ps->p + 2, ":]");
            if (!end) return ps->error = REG_EBRACK, -1;
            size_t length = (size_t)(end - ps->p - 2);
            for (int c = 1; c < 256; c++) {
                int has = in_class(ps->p + 2, length, c);
                if (has < 0) return ps->error = REG_ECTYPE, -1;
                if (has) set_add(set, c);
            }
            ps->p = end + 2;
            continue;
        }
        int low = (unsigned char)*ps->p++, high = low;
        if (ps->p[0] == '-' && ps->p[1] && ps->p[1] != ']') {
            high = (unsigned char)ps->p[1];
            ps->p += 2;
            if (high < low) return ps->error = REG_ERANGE, -1;
        }
        for (int c = low; c <= high; c++) {
            set_add(set, c);
            if (ps->icase) {
                set_add(set, lower(c));
                set_add(set, upper(c));
            }
        }
    }
    if (*ps->p != ']') return ps->error = REG_EBRACK, -1;
    ps->p++;
    for (int i = 0; i < 32; i++) ps->nodes[n].set[i] = negate ? (unsigned char)~set[i] : set[i];
    if (negate) ps->nodes[n].set[0] &= (unsigned char)~1; /* never the end of the text */
    return n;
}

static int alternatives(struct parser *ps, int depth);

/* Whether the parser is at the end of a branch: |, ) or the end of the pattern. */
static int branch_ends(struct parser *ps) {
    const char *p = ps->p;
    if (!*p) return 1;
    if (ps->extended) return *p == '|' || *p == ')';
    return p[0] == '\\' && (p[1] == '|' || p[1] == ')');
}

static int atom(struct parser *ps, int depth, int at_start) {
    const char *p = ps->p;
    int c = (unsigned char)*p;
    if (c == '^' && (ps->extended || at_start)) {
        ps->p++;
        return add(ps, BOL);
    }
    if (c == '$') {
        ps->p++;
        if (ps->extended || branch_ends(ps)) return add(ps, EOL);
        int n = add(ps, CHAR);
        if (n >= 0) ps->nodes[n].value = '$';
        return n;
    }
    if (c == '.') {
        ps->p++;
        return add(ps, ANY);
    }
    if (c == '[') {
        ps->p++;
        return bracket(ps);
    }
    int open = ps->extended ? c == '(' : c == '\\' && p[1] == '(';
    if (open) {
        ps->p += ps->extended ? 1 : 2;
        int group = ++ps->groups;
        int inside = alternatives(ps, depth + 1);
        if (ps->error) return -1;
        int close = ps->extended ? *ps->p == ')' : ps->p[0] == '\\' && ps->p[1] == ')';
        if (!close) return ps->error = REG_EPAREN, -1;
        ps->p += ps->extended ? 1 : 2;
        int n = add(ps, GROUP);
        if (n >= 0) {
            ps->nodes[n].a = inside < 0 ? add(ps, EMPTY) : inside;
            ps->nodes[n].value = group;
        }
        return n;
    }
    if (c == '\\') {
        int e = (unsigned char)p[1];
        if (!e) return ps->error = REG_EESCAPE, -1;
        ps->p += 2;
        if (e >= '1' && e <= '9') {
            if (e - '0' > ps->groups) return ps->error = REG_ESUBREG, -1;
            int n = add(ps, BACKREF);
            if (n >= 0) ps->nodes[n].value = e - '0';
            return n;
        }
        if (e == 'b' || e == '<' || e == '>') return add(ps, WORD_EDGE);
        if (e == 'w' || e == 'W' || e == 's' || e == 'S' || e == 'd' || e == 'D') {
            int n = add(ps, SET);
            if (n < 0) return -1;
            const char *name = e == 'w' || e == 'W' ? "alnum" : e == 's' || e == 'S' ? "space" : "digit";
            for (int ch = 1; ch < 256; ch++) {
                int has = in_class(name, strlen(name), ch) || ((e | 32) == 'w' && ch == '_');
                if (has != (e < 'a')) set_add(ps->nodes[n].set, ch);
            }
            return n;
        }
        int n = add(ps, CHAR);
        if (n >= 0) ps->nodes[n].value = e == 'n' ? '\n' : e == 't' ? '\t' : e;
        return n;
    }
    ps->p++;
    int n = add(ps, CHAR);
    if (n >= 0) ps->nodes[n].value = c;
    return n;
}

/* Reads {m}, {m,} or {m,n}; `p` is after the '{'. */
static int bounds(struct parser *ps, int *min, int *max) {
    char *end;
    long low = strtol(ps->p, &end, 10);
    if (end == ps->p) return ps->error = REG_BADBR, 0;
    long high = low;
    if (*end == ',') {
        const char *after = end + 1;
        high = strtol(after, &end, 10);
        if (end == after) high = -1;
    }
    int closes = ps->extended ? *end == '}' : end[0] == '\\' && end[1] == '}';
    if (!closes || low > 255 || high > 255 || (high >= 0 && high < low)) return ps->error = REG_BADBR, 0;
    ps->p = end + (ps->extended ? 1 : 2);
    *min = (int)low;
    *max = (int)high;
    return 1;
}

static int repeated(struct parser *ps, int depth, int at_start) {
    /* A '*' at the start of a basic expression is an ordinary character. */
    if (!ps->extended && at_start && *ps->p == '*') {
        ps->p++;
        int n = add(ps, CHAR);
        if (n >= 0) ps->nodes[n].value = '*';
        return n;
    }
    if (ps->extended && (*ps->p == '*' || *ps->p == '+' || *ps->p == '?'))
        return ps->error = REG_BADRPT, -1;
    int n = atom(ps, depth, at_start);
    for (;;) {
        if (n < 0 || ps->error) return -1;
        const char *p = ps->p;
        int min, max;
        if (*p == '*') {
            ps->p++, min = 0, max = -1;
        } else if (ps->extended && (*p == '+' || *p == '?')) {
            ps->p++, min = *p == '+', max = *p == '+' ? -1 : 1;
        } else if (!ps->extended && p[0] == '\\' && (p[1] == '+' || p[1] == '?')) {
            ps->p += 2, min = p[1] == '+', max = p[1] == '+' ? -1 : 1;
        } else if (ps->extended ? *p == '{' : p[0] == '\\' && p[1] == '{') {
            ps->p += ps->extended ? 1 : 2;
            if (!bounds(ps, &min, &max)) return -1;
        } else {
            return n;
        }
        int r = add(ps, REP);
        if (r < 0) return -1;
        ps->nodes[r].a = n;
        ps->nodes[r].min = min;
        ps->nodes[r].max = max;
        n = r;
    }
}

static int branch(struct parser *ps, int depth) {
    int result = -1, at_start = 1;
    while (!branch_ends(ps) && !ps->error) {
        int n = repeated(ps, depth, at_start);
        if (n < 0) return -1;
        at_start = ps->nodes[n].kind == BOL;
        result = pair(ps, CAT, result, n);
    }
    return result;
}

static int alternatives(struct parser *ps, int depth) {
    int result = branch(ps, depth);
    for (;;) {
        if (ps->error) return -1;
        if (ps->extended ? *ps->p == '|' : ps->p[0] == '\\' && ps->p[1] == '|') {
            ps->p += ps->extended ? 1 : 2;
            int left = result < 0 ? add(ps, EMPTY) : result;
            int right = branch(ps, depth);
            if (right < 0 && !ps->error) right = add(ps, EMPTY);
            result = pair(ps, ALT, left, right);
            continue;
        }
        if (depth == 0 && *ps->p) return ps->error = REG_EPAREN, -1;
        return result;
    }
}

int regcomp(regex_t *compiled, const char *pattern, int flags) {
    struct parser ps = {pattern, flags & REG_EXTENDED, flags & REG_ICASE, NULL, 0, 0, 0, 0};
    int root = alternatives(&ps, 0);
    if (!ps.error && root < 0) root = add(&ps, EMPTY);
    if (ps.error) {
        free(ps.nodes);
        return ps.error;
    }
    compiled->re_nsub = (size_t)ps.groups;
    compiled->__nodes = ps.nodes;
    compiled->__count = ps.count;
    compiled->__root = root;
    compiled->__flags = flags;
    return 0;
}

void regfree(regex_t *compiled) {
    free(compiled->__nodes);
    compiled->__nodes = NULL;
}

/* Matching. */
#define GROUPS 10

struct matcher {
    const struct node *nodes;
    const char *text, *end;
    int flags, exec_flags;
    const char *start[GROUPS], *stop[GROUPS];
    const char *found;
    long steps;
};

/* What is left to match after the current node. */
struct next {
    int node;       /* -1: a group ends (value), -2: one more repetition of node `value` */
    int value;
    int count;
    const char *from;
    const struct next *rest;
};

static int run(struct matcher *m, const struct next *k, const char *s);

static int same(const struct matcher *m, int a, int b) {
    return (m->flags & REG_ICASE) ? lower(a) == lower(b) : a == b;
}

static int word(int c) {
    return c == '_' || (c >= '0' && c <= '9') || ((c | 32) >= 'a' && (c | 32) <= 'z');
}

static int repeat(struct matcher *m, int n, int count, const char *s, const struct next *k);

static int match(struct matcher *m, int n, const char *s, const struct next *k) {
    if (++m->steps > 5000000) return 0;
    const struct node *node = &m->nodes[n];
    int c = s < m->end ? (unsigned char)*s : -1;
    switch (node->kind) {
    case EMPTY:
        return run(m, k, s);
    case CHAR:
        return c >= 0 && same(m, c, node->value) && run(m, k, s + 1);
    case ANY:
        return c > 0 && !(c == '\n' && (m->flags & REG_NEWLINE)) && run(m, k, s + 1);
    case SET:
        return c > 0 && set_has(node->set, c) && !(c == '\n' && (m->flags & REG_NEWLINE)) &&
               run(m, k, s + 1);
    case BOL: {
        int at = s == m->text ? !(m->exec_flags & REG_NOTBOL)
                              : (m->flags & REG_NEWLINE) && s[-1] == '\n';
        return at && run(m, k, s);
    }
    case EOL: {
        int at = s == m->end ? !(m->exec_flags & REG_NOTEOL) : (m->flags & REG_NEWLINE) && *s == '\n';
        return at && run(m, k, s);
    }
    case WORD_EDGE: {
        int before = s > m->text && word((unsigned char)s[-1]), after = c >= 0 && word(c);
        return before != after && run(m, k, s);
    }
    case CAT: {
        struct next then = {node->b, 0, 0, NULL, k};
        return match(m, node->a, s, &then);
    }
    case ALT:
        return match(m, node->a, s, k) || match(m, node->b, s, k);
    case GROUP: {
        int g = node->value;
        const char *old = g < GROUPS ? m->start[g] : NULL;
        if (g < GROUPS) m->start[g] = s;
        struct next close = {-1, g, 0, NULL, k};
        if (match(m, node->a, s, &close)) return 1;
        if (g < GROUPS) m->start[g] = old;
        return 0;
    }
    case BACKREF: {
        int g = node->value;
        if (g >= GROUPS || !m->start[g] || !m->stop[g]) return 0;
        long length = m->stop[g] - m->start[g];
        if (m->end - s < length) return 0;
        for (long i = 0; i < length; i++)
            if (!same(m, (unsigned char)s[i], (unsigned char)m->start[g][i])) return 0;
        return run(m, k, s + length);
    }
    case REP:
        return repeat(m, n, 0, s, k);
    }
    return 0;
}

static int repeat(struct matcher *m, int n, int count, const char *s, const struct next *k) {
    const struct node *node = &m->nodes[n];
    if (node->max < 0 || count < node->max) {
        struct next again = {-2, n, count + 1, s, k};
        if (match(m, node->a, s, &again)) return 1;
    }
    return count >= node->min && run(m, k, s);
}

static int run(struct matcher *m, const struct next *k, const char *s) {
    if (!k) {
        m->found = s;
        return 1;
    }
    if (k->node == -1) {
        int g = k->value;
        const char *old = g < GROUPS ? m->stop[g] : NULL;
        if (g < GROUPS) m->stop[g] = s;
        if (run(m, k->rest, s)) return 1;
        if (g < GROUPS) m->stop[g] = old;
        return 0;
    }
    if (k->node == -2) {
        /* A repetition that matched nothing would repeat forever. */
        if (s == k->from && k->count > m->nodes[k->value].min) return 0;
        return repeat(m, k->value, k->count, s, k->rest);
    }
    return match(m, k->node, s, k->rest);
}

int regexec(const regex_t *compiled, const char *text, size_t count, regmatch_t matches[], int flags) {
    struct matcher m = {0};
    m.nodes = compiled->__nodes;
    m.flags = compiled->__flags;
    m.exec_flags = flags;
    const char *from = text;
    m.text = text;
    m.end = text + strlen(text);
    if ((flags & REG_STARTEND) && matches) {
        from = text + matches[0].rm_so;
        m.end = text + matches[0].rm_eo;
    }
    if (compiled->__flags & REG_NOSUB) count = 0;
    for (const char *s = from; s <= m.end; s++) {
        memset(m.start, 0, sizeof m.start);
        memset(m.stop, 0, sizeof m.stop);
        m.steps = 0;
        if (match(&m, compiled->__root, s, NULL)) {
            m.start[0] = s;
            m.stop[0] = m.found;
            for (size_t i = 0; i < count; i++) {
                int known = i < GROUPS && m.start[i] && m.stop[i];
                matches[i].rm_so = known ? m.start[i] - text : -1;
                matches[i].rm_eo = known ? m.stop[i] - text : -1;
            }
            return 0;
        }
    }
    return REG_NOMATCH;
}

size_t regerror(int code, const regex_t *compiled, char *out, size_t size) {
    static const char *const messages[] = {
        "Success", "No match", "Invalid regular expression", "Invalid collation character",
        "Invalid character class name", "Trailing backslash", "Invalid back reference",
        "Unmatched [ or [^", "Unmatched ( or \\(", "Unmatched \\{", "Invalid content of \\{\\}",
        "Invalid range end", "Memory exhausted", "Invalid preceding regular expression",
    };
    (void)compiled;
    const char *message = code >= 0 && code <= REG_BADRPT ? messages[code] : "Unknown error";
    size_t length = strlen(message) + 1;
    if (size) {
        size_t n = length < size ? length : size;
        memcpy(out, message, n - 1);
        out[n - 1] = 0;
    }
    return length;
}
