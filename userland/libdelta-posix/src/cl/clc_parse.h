/* Expressions, statements and functions, a part of clc.c (LGPL-2.1-or-later). */

enum { IN_DATA = 3 };       /* a `constant` variable that is being made */

/* ---- Parts of a value ---- */

static Val element(Compiler *c, Val v, Val index) {
    index = get(c, index);
    if (!is_single(index.type) || !is_whole(index.type)) fail(c, "the index must be a whole number");
    uint32_t i = converted(c, index.r[0], index.type, single(T_UINT)), k;
    if (is_number(v.type) && v.type->n > 1) {
        if (!known(c, i, &k) || k >= (uint32_t)v.type->n) fail(c, "the index of a vector must be known when the program is built");
        if (v.what == V_MEMORY) return in_memory(single(v.type->kind), v.base, v.at + (v.chosen ? v.choice[k] : (int)k) * KNOWN[v.type->kind].size, v.space);
        Val out = value1(c, single(v.type->kind), v.r[k]);
        out.what = v.what;
        return out;
    }
    if (v.type->kind != T_ARRAY) {
        v = get(c, v);
        if (v.type->kind != T_POINTER) fail(c, "%s has no elements", name_of(c, v.type));
        v = in_memory(v.type, v.r[0], 0, v.type->space);
    }
    const Type *t = v.type->to;
    if (t->kind == T_VOID || t->size == 0) fail(c, "%s has no elements", name_of(c, v.type));
    if (known(c, i, &k)) return in_memory(t, v.base, v.at + (int32_t)(k * (uint32_t)t->size), v.space);
    return in_memory(t, OP2(CL_ADD, v.base, OP2(CL_MUL, i, word(c, (uint32_t)t->size))), v.at, v.space);
}

static Val pointed(Compiler *c, Val p) {
    p = get(c, p);
    if (p.type->kind != T_POINTER) fail(c, "%s is not a pointer", name_of(c, p.type));
    if (p.type->to->kind == T_VOID) fail(c, "a pointer to void shows nothing");
    return in_memory(p.type->to, p.r[0], 0, p.type->space);
}

static int field_of(Compiler *c, const Val *v, const char *name, Val *out) {
    const Type *t = v->type;
    int first = 0;
    for (int i = 0; i < t->field_count; i++) {
        const Field *f = &t->fields[i];
        int hidden = !f->name[0];
        if (hidden || strcmp(f->name, name) == 0) {
            Val part;
            if (v->what == V_MEMORY) part = in_memory(f->type, v->base, v->at + f->at, v->space);
            else { part = value(c, f->type, leaves(f->type)); part.what = v->what; memcpy(part.r, v->r + first, (size_t)part.n * 4); }
            if (!hidden) { *out = part; return 1; }
            if (field_of(c, &part, name, out)) return 1;
        }
        first += leaves(f->type) > 0 ? leaves(f->type) : 0;
    }
    return 0;
}

static Val part_of(Compiler *c, Val v, const char *name) {
    Val out;
    if (v.type->kind == T_STRUCT) {
        if (!v.type->is_whole) fail(c, "%s is not known", name_of(c, v.type));
        if (!field_of(c, &v, name, &out)) fail(c, "%s has no '%s'", name_of(c, v.type), name);
        return out;
    }
    if (!is_number(v.type) || v.type->n < 2) fail(c, "%s has no '%s'", name_of(c, v.type), name);
    int n = v.type->n, count = 0, even = n == 3 ? 4 : n;
    uint8_t which[16];
    if (!strcmp(name, "lo") || !strcmp(name, "hi") || !strcmp(name, "even") || !strcmp(name, "odd")) {
        count = even / 2;
        for (int i = 0; i < count; i++) which[i] = (uint8_t)(name[0] == 'l' ? i : name[0] == 'h' ? i + count : name[0] == 'e' ? 2 * i : 2 * i + 1);
        if (n == 3) for (int i = 0; i < count; i++) if (which[i] == 3) which[i] = 2;
    } else {
        int digits = name[0] == 's' || name[0] == 'S';
        for (const char *s = name + digits; *s; s++) {
            static const char *const sets[] = { "xyzw", "rgba" };
            int k = -1;
            if (digits) k = isdigit((unsigned char)*s) ? *s - '0' : isxdigit((unsigned char)*s) ? (*s | 32) - 'a' + 10 : -1;
            else for (int q = 0; q < 2; q++) if (strchr(sets[q], *s)) k = (int)(strchr(sets[q], *s) - sets[q]);
            if (k < 0 || k >= n || count == 16) fail(c, "%s has no '%s'", name_of(c, v.type), name);
            which[count++] = (uint8_t)k;
        }
        if (!count || (count > 4 && count != 8 && count != 16)) fail(c, "%s has no '%s'", name_of(c, v.type), name);
    }
    const Type *t = vector(c, v.type->kind, count);
    if (v.what != V_MEMORY) {
        out = value(c, t, count);
        out.what = v.what;
        for (int i = 0; i < count; i++) out.r[i] = v.r[which[i]];
        return out;
    }
    if (v.chosen) for (int i = 0; i < count; i++) which[i] = v.choice[which[i]];
    if (count == 1) return in_memory(t, v.base, v.at + which[0] * KNOWN[t->kind].size, v.space);
    out = in_memory(t, v.base, v.at, v.space);
    out.chosen = count;
    memcpy(out.choice, which, sizeof which);
    return out;
}

/* ---- Calls ---- */

static void statement(Compiler *c);

static void write_out(Compiler *c, Func *f, Val *args, Val *result);

static Val call(Compiler *c, const char *name) {
    Val args[MOST_ARGS];
    int n = 0;
    while (!accept(c, ')')) {
        if (n == MOST_ARGS) fail(c, "too many arguments");
        Val v = get(c, assignment(c));
        args[n++] = v;
        if (!is_sign(now(c), ')')) expect(c, ',');
        /* What comes behind may change it. */
        if (!is_sign(now(c), ')')) {
            int at = c->at, depth = 0, quiet = 1;
            for (;; at++) {
                const Word *w = &c->words.all[at];
                if (w->kind == W_END) break;
                if (is_sign(w, '(')) depth++;
                if (is_sign(w, ')') && depth-- == 0) break;
                if (w->kind == W_SIGN && (w->sign == TWO('+', '+') || w->sign == TWO('-', '-') || w->sign == '=' || w->sign == '&')) quiet = 0;
                if (w->kind == W_SIGN && w->sign > 255 && (w->sign & 255) == '=' && !is_test(w->sign)) quiet = 0;
            }
            if (!quiet && v.what != V_MEMORY && v.n) {
                Val copy = fresh(c, v.type);
                for (int i = 0; i < v.n; i++) move(c, copy.r[i], v.r[i], is_wide(leaf(v.type, i)));
                args[n - 1] = copy;
            }
        }
    }
    Func *f = NULL;
    const char *plain = name;
    for (int turn = 0; turn < 3 && !f; turn++) {
        Val out;
        if (turn == 1) {
            if (builtin(c, name, args, n, &out)) return out;
            if (after(name, "native_")) plain = after(name, "native_");
            else if (after(name, "half_")) plain = after(name, "half_");
            if (plain != name && builtin(c, plain, args, n, &out)) return out;
            continue;
        }
        for (Func *k = c->funcs; k; k = k->next) {
            if (k->is_ours == (turn == 2) && strcmp(k->name, plain) == 0 && (k->body || !f)) f = k;
        }
    }
    if (!f) fail(c, "there is no function '%s'", name);
    if (!f->body) fail(c, "the function '%s' is only declared", name);
    if (f->active) fail(c, "the function '%s' calls itself, which OpenCL does not allow", name);
    if (n != f->params) fail(c, "%s needs %d arguments, not %d", name, f->params, n);
    if (f->is_ours) {
        int most = 1;
        for (int i = 0; i < n; i++) {
            const Type *t = args[i].type->kind == T_POINTER ? args[i].type->to : args[i].type;
            if (is_number(t) && t->n > most) most = t->n;
        }
        const Type *t = vector(c, f->type->kind, most);
        Val out = value(c, t, most);
        for (int k = 0; k < most; k++) {
            Val own[8], r;
            for (int i = 0; i < n; i++) {
                const Type *want = f->param[i].type;
                if (want->kind == T_POINTER) {
                    if (args[i].type->kind != T_POINTER || args[i].type->to->n != most || KNOWN[args[i].type->to->kind].size != 4) fail(c, "%s has a wrong pointer", name);
                    own[i] = value1(c, pointer(c, want->to, args[i].type->space), OP2(CL_ADD, args[i].r[0], word(c, (uint32_t)k * 4)));
                } else {
                    if (!is_number(args[i].type)) fail(c, "%s cannot take %s", name, name_of(c, args[i].type));
                    own[i] = cast(c, value1(c, single(args[i].type->kind), args[i].r[args[i].n == 1 ? 0 : k]), want);
                }
            }
            write_out(c, f, own, &r);
            out.r[k] = r.r[0];
        }
        return out;
    }
    for (int i = 0; i < n; i++) args[i] = cast(c, args[i], f->param[i].type);
    Val result;
    write_out(c, f, args, &result);
    return result;
}

/* ---- Expressions ---- */

static Val unary(Compiler *c);

static Val list_of_vector(Compiler *c, const Type *t) {
    /* `(float4)(a, b.xy, c)`, behind the second '('. */
    Val out = value(c, t, t->n), first = { 0 };
    int n = 0, parts = 0;
    do {
        int from = here(c);
        Val v = get(c, assignment(c));
        if (!is_number(v.type)) fail(c, "a vector cannot have %s", name_of(c, v.type));
        for (int i = 0; i < n; i++) {
            Val old = value1(c, single(t->kind), out.r[i]);
            guard(c, &old, from);
            out.r[i] = old.r[0];
        }
        if (!parts++) first = v;
        for (int i = 0; i < v.n; i++) {
            if (n == t->n) fail(c, "too many numbers for %s", name_of(c, t));
            out.r[n++] = converted(c, v.r[i], single(v.type->kind), single(t->kind));
        }
    } while (accept(c, ','));
    expect(c, ')');
    if (parts == 1 && first.n == 1) { for (int i = 1; i < t->n; i++) out.r[i] = out.r[0]; return out; }
    if (n != t->n) fail(c, "too few numbers for %s", name_of(c, t));
    return out;
}

static void initialize(Compiler *c, Val to);
static Val new_memory(Compiler *c, const Type *t, int space);

static Val new_place(Compiler *c, const Type *t) {
    if (leaves(t) < 0) return new_memory(c, t, IN_PRIVATE);
    Val v = fresh(c, t);
    v.what = V_PLACE;
    return v;
}

static Val primary(Compiler *c) {
    const Word *w = next(c);
    if (w->kind == W_INT) {
        int k = w->is_long || w->whole > UINT32_MAX ? (w->is_unsigned || w->whole > INT64_MAX ? T_ULONG : T_LONG)
              : w->is_unsigned || w->whole > INT32_MAX ? T_UINT : T_INT;
        if (w->text[0] == '\'') return integer(c, (int32_t)w->whole);
        /* 3000000000 is a long, but 0xFFFFFFFF is not. */
        if (k == T_UINT && !w->is_unsigned && w->text[0] != '0') k = T_LONG;
        if (k >= T_LONG) return value1(c, single(k), word_long(c, w->whole));
        return value1(c, single(k), word(c, (uint32_t)w->whole));
    }
    if (w->kind == W_FLOAT) return value1(c, single(T_FLOAT), real(c, w->real));
    if (is_sign(w, '(')) {
        Val v = expression(c);
        expect(c, ')');
        return v;
    }
    if (w->kind == W_NAME) {
        Name *n = find_name(c, w->text);
        if (n && !n->type) return n->val;
        if (accept(c, '(')) return call(c, w->text);
        fail(c, "'%s' is not known", w->text);
    }
    if (w->kind == W_TEXT) fail(c, "texts are not supported");
    fail(c, "'%s' does not belong here", w->text);
}

static Val copied(Compiler *c, Val v) {
    Val copy = fresh(c, v.type);
    for (int i = 0; i < v.n; i++) move(c, copy.r[i], v.r[i], is_wide(leaf(v.type, i)));
    return copy;
}

/* `x++` and the like: gives the old or the new value. */
static Val counted(Compiler *c, Val place, int minus, int old) {
    Val v = get(c, place);
    int top = c->top;
    if (old && place.what != V_MEMORY) v = copied(c, v);
    Val new = binary(c, minus ? '-' : '+', v, integer(c, 1));
    if (is_number(place.type)) new = cast(c, new, place.type);
    /* Its result must not be the variable itself, which may change later. */
    store(c, &place, new, old ? c->top : top);
    return old ? v : place.what == V_MEMORY ? new : get(c, place);
}

static Val postfix(Compiler *c, Val v) {
    for (;;) {
        if (accept(c, '[')) {
            if (v.type->kind != T_ARRAY && v.what != V_MEMORY && v.type->kind == T_POINTER) v.what = V_VALUE;
            Val base = v.type->kind == T_POINTER ? get(c, v) : v;
            int from = here(c);
            Val index = expression(c);
            expect(c, ']');
            if (base.what != V_MEMORY) guard(c, &base, from);
            v = element(c, base, index);
        } else if (accept(c, '.')) {
            const Word *w = next(c);
            if (w->kind != W_NAME) fail(c, "a name is missing after '.'");
            v = part_of(c, v, w->text);
        } else if (accept(c, TWO('-', '>'))) {
            const Word *w = next(c);
            if (w->kind != W_NAME) fail(c, "a name is missing after '->'");
            v = part_of(c, pointed(c, v), w->text);
        } else if (accept(c, TWO('+', '+'))) {
            v = counted(c, v, 0, 1);
        } else if (accept(c, TWO('-', '-'))) {
            v = counted(c, v, 1, 1);
        } else {
            return v;
        }
    }
}

static Val negative(Compiler *c, Val v) {
    v = get(c, v);
    if (!is_number(v.type)) fail(c, "%s has no sign", name_of(c, v.type));
    if (!is_real(v.type)) return binary(c, '-', integer(c, 0), v);
    Val out = value(c, v.type, v.n);
    for (int i = 0; i < v.n; i++) out.r[i] = OP2(CL_XOR, v.r[i], word(c, 0x80000000u));
    return out;
}

static Val unary(Compiler *c) {
    deeper(c);
    Val v;
    const Word *w = now(c);
    if (accept(c, TWO('+', '+'))) v = counted(c, unary(c), 0, 0);
    else if (accept(c, TWO('-', '-'))) v = counted(c, unary(c), 1, 0);
    else if (accept(c, '-')) v = negative(c, unary(c));
    else if (accept(c, '+')) v = get(c, unary(c));
    else if (accept(c, '!')) {
        v = get(c, unary(c));
        if (is_number(v.type) && v.n > 1) v = binary(c, TWO('=', '='), v, integer(c, 0));
        else {
            uint32_t is = condition_of(c, v);
            v = value1(c, single(T_INT), OP2(CL_XOR, is, c->one_));
        }
    } else if (accept(c, '~')) {
        v = get(c, unary(c));
        if (!is_whole(v.type)) fail(c, "~ needs whole numbers");
        v = binary(c, '^', v, value1(c, single(T_INT), word(c, UINT32_MAX)));
    } else if (accept(c, '*')) {
        v = pointed(c, unary(c));
    } else if (accept(c, '&')) {
        v = unary(c);
        if (v.what != V_MEMORY || v.chosen) fail(c, "this has no address");
        v = value1(c, pointer(c, v.type, v.space), address(c, &v));
    } else if (accept_word(c, "sizeof")) {
        int size, count = here(c), top = c->top;
        if (is_sign(now(c), '(') && begins_type(c, now(c) + 1)) {
            next(c);
            size = type_name(c)->size;
            expect(c, ')');
        } else {
            size = unary(c).type->size;
        }
        if (c->kernel) c->kernel->count = count;
        c->top = top;
        v = value1(c, single(T_UINT), word(c, (uint32_t)size));
    } else if (is_sign(w, '(') && begins_type(c, w + 1)) {
        next(c);
        const Type *t = type_name(c);
        expect(c, ')');
        if (is_number(t) && t->n > 1 && accept(c, '(')) v = postfix(c, list_of_vector(c, t));
        else if (is_sign(now(c), '{')) {
            v = new_place(c, t);
            initialize(c, v);
            v = postfix(c, v);
        } else {
            v = cast(c, unary(c), t);
        }
    } else {
        v = postfix(c, primary(c));
    }
    c->depth--;
    return v;
}

/* Moves the lines from `from` on to `to`, before what is there. */
static void move_up(Compiler *c, int to, int from) {
    ClKernel *k = c->kernel;
    int n = k->count - from;
    if (n <= 0 || to == from) return;
    ClIns *part = take(c, (size_t)n * sizeof(ClIns));
    memcpy(part, k->code + from, (size_t)n * sizeof(ClIns));
    memmove(k->code + to + n, k->code + to, (size_t)(from - to) * sizeof(ClIns));
    memcpy(k->code + to, part, (size_t)n * sizeof(ClIns));
}

static int level_of(int sign) {
    switch (sign) {
    case TWO('|', '|'): return 1;
    case TWO('&', '&'): return 2;
    case '|': return 3;
    case '^': return 4;
    case '&': return 5;
    case TWO('=', '='): case TWO('!', '='): return 6;
    case '<': case '>': case TWO('<', '='): case TWO('>', '='): return 7;
    case TWO('<', '<'): case TWO('>', '>'): return 8;
    case '+': case '-': return 9;
    case '*': case '/': case '%': return 10;
    default: return 0;
    }
}

/* `a && b`, where the code of `b` runs only if it must. */
static Val both(Compiler *c, Val a, int is_or, int level);

static Val operation(Compiler *c, int least) {
    Val a = unary(c);
    for (;;) {
        const Word *w = now(c);
        int level = w->kind == W_SIGN ? level_of(w->sign) : 0, sign = w->sign;
        if (!level || level <= least) return a;
        next(c);
        a = get(c, a);
        if (level <= 2) { a = both(c, a, level == 1, level); continue; }
        int from = here(c);
        Val b = get(c, operation(c, level));
        guard(c, &a, from);
        c->line = w->line;
        a = binary(c, sign, a, b);
    }
}

static Val both(Compiler *c, Val a, int is_or, int level) {
    if (is_number(a.type) && a.n > 1) {
        Val b = get(c, operation(c, level));
        Val x = binary(c, TWO('!', '='), a, integer(c, 0)), y = binary(c, TWO('!', '='), b, integer(c, 0));
        return binary(c, is_or ? '|' : '&', x, y);
    }
    uint32_t x = condition_of(c, a), k;
    int from = here(c), top = c->top;
    uint32_t y = condition_of(c, operation(c, level));
    if (known(c, x, &k)) {
        if ((k != 0) == is_or) { if (c->kernel) c->kernel->count = from; return integer(c, is_or); }
        return value1(c, single(T_INT), y);
    }
    if (!has_effects(c, from, top)) return value1(c, single(T_INT), OP2(is_or ? CL_OR : CL_AND, x, y));
    uint32_t out = temps(c, 1);
    emit(c, CL_MOV, out, y, 0, 0);
    emit(c, CL_ENDIF, 0, 0, 0, 0);
    int back = here(c);
    emit(c, CL_MOV, out, is_or ? c->one_ : c->zero, 0, 0);
    uint32_t is = is_or ? OP2(CL_XOR, x, c->one_) : x;
    emit(c, CL_IF, 0, is, 0, 0);
    move_up(c, from, back);
    return value1(c, single(T_INT), out);
}

static const Type *of_both(Compiler *c, const Type *a, const Type *b) {
    if (a->kind == T_POINTER && (b->kind == T_POINTER || is_number(b))) return b->kind == T_POINTER && a->to->kind == T_VOID ? b : a;
    if (b->kind == T_POINTER) return b;
    if (is_number(a) && is_number(b)) return a->kind == b->kind && a->n == b->n ? a : common(c, a, b);
    if (same(a, b)) return a;
    fail(c, "%s and %s do not go together", name_of(c, a), name_of(c, b));
}

static Val choice(Compiler *c) {
    deeper(c);
    Val a = operation(c, 0);
    if (!accept(c, '?')) { c->depth--; return a; }
    a = get(c, a);
    if (is_number(a.type) && a.n > 1) {
        Val yes = get(c, expression(c));
        expect(c, ':');
        Val args[3] = { get(c, choice(c)), yes, a }, out;
        builtin(c, "select", args, 3, &out);
        c->depth--;
        return out;
    }
    uint32_t is = condition_of(c, a), k;
    int from = here(c), top = c->top;
    Val yes = get(c, expression(c));
    int middle = here(c);
    expect(c, ':');
    Val no = get(c, choice(c));
    c->depth--;
    if (known(c, is, &k) && !has_effects(c, from, top)) {
        const Type *t = yes.type->kind == T_VOID ? yes.type : of_both(c, yes.type, no.type);
        return cast(c, k ? yes : no, t);
    }
    int effects = has_effects(c, from, top);
    const Type *t = yes.type->kind == T_VOID || no.type->kind == T_VOID ? single(T_VOID) : of_both(c, yes.type, no.type);
    if (!effects && yes.what != V_MEMORY && no.what != V_MEMORY && t->kind != T_VOID) {
        yes = cast(c, yes, t);
        no = cast(c, no, t);
        Val out = value(c, t, yes.n);
        for (int i = 0; i < yes.n; i++) out.r[i] = select_(c, is, yes.r[i], no.r[i], is_wide(leaf(t, i)));
        return out;
    }
    Val out = t->kind == T_VOID ? value(c, t, 0) : new_place(c, t);
    if (t->kind != T_VOID) store(c, &out, cast(c, no, t), 1 << 30);
    emit(c, CL_ENDIF, 0, 0, 0, 0);
    int back = here(c);
    if (t->kind != T_VOID) store(c, &out, cast(c, yes, t), 1 << 30);
    emit(c, CL_ELSE, 0, 0, 0, 0);
    move_up(c, middle, back);
    emit_at(c, from, (ClIns){ CL_IF, 0, is, 0, 0 });
    return out;
}

static Val assignment(Compiler *c) {
    deeper(c);
    int top = c->top;
    Val to = choice(c);
    const Word *w = now(c);
    int sign = w->kind == W_SIGN ? w->sign : 0, op = 0;
    if (sign == '=') op = '=';
    else if (sign > 65535 && (sign & 255) == '=') op = sign >> 8;
    else if (sign > 255 && sign <= 65535 && (sign & 255) == '=' && strchr("+-*/%&|^", sign >> 8)) op = sign >> 8;
    if (!op) { c->depth--; return to; }
    next(c);
    if (to.what == V_VALUE || to.type->kind == T_ARRAY) fail(c, "the left side of '%s' cannot be changed", w->text);
    if (op != '=') {
        Val old = get(c, to);
        int from = here(c);
        Val by = get(c, assignment(c));
        guard(c, &old, from);
        c->line = w->line;
        Val new = binary(c, op, old, by);
        if (to.type->kind != T_POINTER) new = cast(c, new, to.type);
        store(c, &to, new, top);
    } else {
        Val from = get(c, assignment(c));
        c->line = w->line;
        store(c, &to, from.type->kind == T_STRUCT && same(from.type, to.type) ? from : cast(c, from, to.type), top);
    }
    c->depth--;
    return to;
}

static Val expression(Compiler *c) {
    Val v = assignment(c);
    while (accept(c, ',')) v = assignment(c);
    return v;
}

/* ---- Variables ---- */

static void put_data(Compiler *c, const Val *to, const Val *from) {
    for (int i = 0; i < from->n; i++) {
        const Type *t = to->chosen ? single(to->type->kind) : leaf(to->type, i);
        uint32_t v[2];
        if (!known(c, from->r[i], &v[0])) fail(c, "a constant variable needs values that are known");
        if (is_wide(t)) known(c, from->r[i] + 1, &v[1]);
        if (t->kind == T_HALF) fail(c, "a constant variable cannot be half");
        memcpy(c->out->data + to->at + leaf_at(to->type, i), v, (size_t)t->size);
    }
}

static Val new_memory(Compiler *c, const Type *t, int space) {
    int align = t->align < 4 ? 4 : t->align;
    if (space == IN_DATA) {
        int at = (c->out->data_size + align - 1) / align * align;
        if (at + t->size > c->data_room) {
            int room = (at + t->size) * 2 + 1024;
            c->out->data = grown(c, c->out->data, (size_t)c->out->data_size, (size_t)room);
            c->data_room = room;
        }
        c->out->data_size = at + t->size;
        return in_memory(t, c->zero, at, IN_DATA);
    }
    if (!c->kernel) fail(c, "only constant variables can be outside of functions");
    int *used = space == IN_LOCAL ? &c->kernel->local_size : &c->memory, most = space == IN_LOCAL ? MOST_LOCAL : MOST_PRIVATE;
    int at = (*used + align - 1) / align * align;
    if (t->size > most || at + t->size > most) fail(c, "the variables need too much memory");
    *used = at + t->size;
    if (space == IN_LOCAL) c->kernel->needs_local = 1;
    else if (c->memory > c->kernel->private_size) c->kernel->private_size = c->memory;
    return in_memory(t, c->zero, at, space);
}

static Val zeros_of(Compiler *c, const Type *t) {
    Val v = value(c, t, leaves(t));
    for (int i = 0; i < v.n; i++) v.r[i] = is_wide(leaf(t, i)) ? word_long(c, 0) : c->zero;
    return v;
}

static void clear(Compiler *c, Val to) {
    if (to.what == V_MEMORY && to.space == IN_DATA) return;
    if (leaves(to.type) >= 0) { store(c, &to, zeros_of(c, to.type), 1 << 30); return; }
    int size = to.type->size, words = size / 4;
    if (words > 32) {
        uint32_t i = temps(c, 1);
        emit(c, CL_MOV, i, c->zero, 0, 0);
        emit(c, CL_LOOP, 0, 0, 0, 0);
        emit(c, CL_STORE, (uint32_t)to.at, OP2(CL_ADD, to.base, i), c->zero, (uint32_t)to.space);
        emit(c, CL_ADD, i, i, word(c, 4), 0);
        emit(c, CL_IF, 0, OP2(CL_LE_U, word(c, (uint32_t)words * 4), i), 0, 0);
        emit(c, CL_BREAK, 0, 0, 0, 0);
        emit(c, CL_ENDIF, 0, 0, 0, 0);
        emit(c, CL_ENDLOOP, 0, 0, 0, 0);
    } else {
        for (int i = 0; i < words; i++) emit(c, CL_STORE, (uint32_t)(to.at + i * 4), to.base, c->zero, (uint32_t)to.space);
    }
    for (int i = words * 4; i < size; i++) emit(c, CL_STORE, (uint32_t)(to.at + i), to.base, c->zero, (uint32_t)to.space | AS_U8);
}

static Val nth(Compiler *c, Val to, int i) {
    if (to.type->kind == T_STRUCT) {
        Val part = to;
        const Field *f = &to.type->fields[i];
        if (to.what == V_MEMORY) return in_memory(f->type, to.base, to.at + f->at, to.space);
        int first = 0;
        for (int k = 0; k < i; k++) first += leaves(to.type->fields[k].type);
        part = value(c, f->type, leaves(f->type));
        part.what = to.what;
        memcpy(part.r, to.r + first, (size_t)part.n * 4);
        return part;
    }
    return element(c, to, integer(c, i));
}

static void put_value(Compiler *c, Val to, Val from) {
    from = from.type->kind == T_STRUCT && same(from.type, to.type) ? get(c, from) : cast(c, from, to.type);
    if (to.what == V_MEMORY && to.space == IN_DATA) put_data(c, &to, &from);
    else store(c, &to, from, 1 << 30);
}

/* The values in braces, or without them those that belong to a part. */
static void fill(Compiler *c, Val to, int braces) {
    const Type *t = to.type;
    int count = t->kind == T_ARRAY ? t->count : t->kind == T_STRUCT ? (t->is_union ? 1 : t->field_count) : t->n;
    for (int i = 0; ; i++) {
        if (braces && is_sign(now(c), '}')) break;
        if (!braces && i >= count) return;
        if (braces && accept(c, '[')) {
            i = (int)known_number(c, assignment(c));
            expect(c, ']');
            expect(c, '=');
        } else if (braces && t->kind == T_STRUCT && is_sign(now(c), '.')) {
            next(c);
            const char *name = next(c)->text;
            for (i = 0; i < t->field_count && strcmp(t->fields[i].name, name); i++) { }
            count = t->field_count;
            expect(c, '=');
        }
        if (i < 0 || i >= count) fail(c, "too many values for %s", name_of(c, t));
        Val part = nth(c, to, i);
        int kind = part.type->kind;
        int top = c->top;
        if (accept(c, '{')) {
            fill(c, part, 1);
            expect(c, '}');
        } else if (kind == T_ARRAY) {
            fill(c, part, 0);
        } else {
            put_value(c, part, get(c, assignment(c)));
        }
        if (to.space == IN_PRIVATE || to.what == V_MEMORY) c->top = top;
        if (!braces && i + 1 >= count) return;
        if (!accept(c, ',')) break;
    }
}

static void initialize(Compiler *c, Val to) {
    if (accept(c, '{')) {
        if (is_single(to.type) || to.type->kind == T_POINTER) {
            put_value(c, to, get(c, assignment(c)));
            accept(c, ',');
        } else {
            clear(c, to);
            fill(c, to, 1);
        }
        expect(c, '}');
        return;
    }
    if (to.type->kind == T_ARRAY) fail(c, "the values of an array need { }");
    put_value(c, to, get(c, assignment(c)));
}

/* How many values are behind the '{' where it reads. */
static int count_values(Compiler *c) {
    int depth = 0, n = 0, empty = 1;
    for (int i = c->at; c->words.all[i].kind != W_END; i++) {
        const Word *w = &c->words.all[i];
        if (is_sign(w, '{') || is_sign(w, '(') || is_sign(w, '[')) { if (depth) empty = 0; depth++; continue; }
        if (is_sign(w, '}') || is_sign(w, ')') || is_sign(w, ']')) { if (--depth == 0) return n + !empty; continue; }
        if (depth == 1 && is_sign(w, ',')) { n++; empty = 1; continue; }
        empty = 0;
    }
    return n;
}

/* 0 no address, 1 only through the pointer itself, 2 yes. */
static int is_taken(Compiler *c, const char *name) {
    for (Taken *t = c->taken; t; t = t->next) if (!strcmp(t->name, name)) return 1;
    return 0;
}

static Taken *find_taken(Compiler *c, int from, int to) {
    Taken *all = NULL;
    for (int i = from; i < to; i++) {
        const Word *w = &c->words.all[i];
        if (!is_sign(w, '&')) continue;
        const Word *before = w - 1;
        if (i > 0 && (before->kind == W_INT || before->kind == W_FLOAT || is_sign(before, ']')
            || (before->kind == W_NAME && strcmp(before->text, "return")))) continue;
        int k = i + 1;
        while (k < to && is_sign(&c->words.all[k], '(')) k++;
        if (k >= to || c->words.all[k].kind != W_NAME) continue;
        Taken *t = take(c, sizeof *t);
        *t = (Taken){ c->words.all[k].text, all };
        all = t;
    }
    return all;
}

static void declaration(Compiler *c) {
    Marks m = { 0 };
    const Type *base = type_of_words(c, &m);
    if (accept(c, ';')) return;
    do {
        const char *name;
        Marks own = m;
        const Type *t = declarator(c, base, &own, &name);
        if (!name) fail(c, "a name is missing before '%s'", now(c)->text);
        if (m.is_typedef) { add_name(c, name, (Val){ 0 }, t); continue; }
        if (t->kind == T_VOID || (t->kind == T_STRUCT && !t->is_whole)) fail(c, "the type of '%s' is not known", name);
        int has = accept(c, '=');
        if (t->kind == T_ARRAY && t->count < 0) {
            if (!has) fail(c, "the size of '%s' is missing", name);
            t = array(c, t->to, count_values(c));
        }
        /* The words before a '*' say where the pointer points, not where the variable is. */
        int space = t->kind == T_POINTER || !m.has_space ? IN_PRIVATE : m.space;
        if (m.has_space == 2 && space == IN_GLOBAL) space = IN_DATA;
        if (space == IN_GLOBAL) fail(c, "'%s' cannot be global", name);
        if (!c->kernel && space != IN_DATA) {
            if (!m.is_const) fail(c, "'%s' must be constant", name);
            space = IN_DATA;
        }
        if (space == IN_LOCAL) {
            if (has) fail(c, "'%s' is local and cannot have a value yet", name);
            add_name(c, name, new_memory(c, t, IN_LOCAL), NULL);
            continue;
        }
        if (space == IN_DATA) {
            if (!has) fail(c, "'%s' needs a value", name);
            if (is_number(t) && !is_taken(c, name) && !is_sign(now(c), '{')) {
                Val v = cast(c, assignment(c), t);
                v.what = V_VALUE;
                uint32_t k;
                for (int i = 0; i < v.n; i++) if (!known(c, v.r[i], &k)) fail(c, "the value of '%s' must be known", name);
                add_name(c, name, v, NULL);
                continue;
            }
            Val to = new_memory(c, t, IN_DATA);
            initialize(c, to);
            to.space = IN_GLOBAL;
            to.base = OF_UNIFORM | U_CONSTANTS;
            add_name(c, name, to, NULL);
            continue;
        }
        if (leaves(t) < 0 || is_taken(c, name)) {
            Val to = new_memory(c, t, IN_PRIVATE);
            int top = c->top;
            if (has) initialize(c, to);
            c->top = top;
            add_name(c, name, to, NULL);
            continue;
        }
        /* A constant that is known needs no memory. */
        if (has && m.is_const && is_number(t) && !is_sign(now(c), '{')) {
            int top = c->top, count = here(c);
            uint32_t k;
            int all = 1;
            Val v = cast(c, assignment(c), t);
            for (int i = 0; i < v.n; i++) all &= known(c, v.r[i], &k);
            if (all && here(c) == count) { v.what = V_VALUE; add_name(c, name, v, NULL); c->top = top; continue; }
            /* Its place comes behind what it was made of. */
            Val to = fresh(c, t);
            to.what = V_PLACE;
            store(c, &to, v, top);
            to.what = V_VALUE;
            add_name(c, name, to, NULL);
            continue;
        }
        Val to = fresh(c, t);
        to.what = V_PLACE;
        int top = c->top;
        if (has && !is_sign(now(c), '{')) {
            Val from = get(c, assignment(c));
            store(c, &to, from.type->kind == T_STRUCT && same(from.type, t) ? from : cast(c, from, t), top);
        } else if (has) {
            initialize(c, to);
        }
        c->top = top;
        add_name(c, name, to, NULL);
    } while (accept(c, ','));
    attributes(c, &m);
    expect(c, ';');
}

/* ---- Statements ---- */

static int skip_to(Compiler *c, int at, int open, int close) {
    /* Behind the bracket that closes the one at `at`. */
    int depth = 0;
    for (;; at++) {
        const Word *w = &c->words.all[at];
        if (w->kind == W_END) fail(c, "'%c' is missing", close);
        if (is_sign(w, open)) depth++;
        if (is_sign(w, close) && --depth == 0) return at + 1;
    }
}

static void leave_if_not(Compiler *c, uint32_t is) {
    emit(c, CL_IF, 0, OP2(CL_XOR, is, c->one_), 0, 0);
    emit(c, CL_BREAK, 0, 0, 0, 0);
    emit(c, CL_ENDIF, 0, 0, 0, 0);
}

static void go_on(Compiler *c);

/* Behind a loop: what a `return` or `continue` inside of it still has to do. */
static void after_loop(Compiler *c, Loop *l) {
    if (l->returns) {
        emit(c, CL_IF, 0, c->call->left, 0, 0);
        emit(c, CL_BREAK, 0, 0, 0, 0);
        emit(c, CL_ENDIF, 0, 0, 0, 0);
        if (c->loop) c->loop->returns = 1;
    }
    if (l->continues) {
        emit(c, CL_IF, 0, l->again, 0, 0);
        go_on(c);
        emit(c, CL_ENDIF, 0, 0, 0, 0);
    }
}

static void begin_loop(Compiler *c, Loop *l, Loop **before) {
    *before = c->loop;
    c->loop = l;
    c->call->loops++;
}

static void end_loop(Compiler *c, Loop *l, Loop *before) {
    emit(c, CL_ENDLOOP, 0, 0, 0, 0);
    c->loop = before;
    c->call->loops--;
    after_loop(c, l);
}

/* `continue` */
static void go_on(Compiler *c) {
    Loop *l = c->loop;
    if (!l) fail(c, "'continue' is not in a loop");
    if (l->kind == L_SWITCH) {
        l->continues = 1;
        emit(c, CL_MOV, l->again, c->one_, 0, 0);
        emit(c, CL_BREAK, 0, 0, 0, 0);
        return;
    }
    int at = c->at, top = c->top;
    if (l->step) {
        c->at = l->step;
        if (!is_sign(now(c), ')')) expression(c);
    } else if (l->until) {
        c->at = l->until;
        leave_if_not(c, condition_of(c, expression(c)));
    }
    c->at = at;
    c->top = top;
    emit(c, CL_CONTINUE, 0, 0, 0, 0);
}

static void block(Compiler *c) {
    int names = c->name_count, memory = c->memory, top = c->top, tags = c->tag_count;
    while (!accept(c, '}')) {
        if (now(c)->kind == W_END) fail(c, "'}' is missing");
        statement(c);
    }
    c->name_count = names;
    c->memory = memory;
    c->top = top;
    c->tag_count = tags;
}

static void one_statement(Compiler *c) {
    int names = c->name_count, memory = c->memory, top = c->top;
    statement(c);
    c->name_count = names;
    c->memory = memory;
    c->top = top;
}

static void switch_statement(Compiler *c) {
    expect(c, '(');
    int names = c->name_count, memory = c->memory, top = c->top;
    Val v = get(c, expression(c));
    if (!is_single(v.type) || !is_whole(v.type)) fail(c, "switch needs a whole number");
    if (KNOWN[v.type->kind].size < 4) v = cast(c, v, single(T_INT));
    v = copied(c, v);
    expect(c, ')');
    int end = skip_to(c, c->at, '{', '}') - 1;
    expect(c, '{');
    /* All cases, because `default` is what none of them is. */
    int first = c->at, depth = 0;
    uint32_t none = c->one_;
    int has_default = 0;
    for (int i = first; i < end; i++) {
        const Word *w = &c->words.all[i];
        if (is_sign(w, '{')) depth++;
        if (is_sign(w, '}')) depth--;
        if (is_word(w, "switch")) { while (!is_sign(&c->words.all[i], '{')) i++; i = skip_to(c, i, '{', '}') - 1; continue; }
        if (!depth && is_word(w, "default")) has_default = 1;
    }
    for (int i = first; i < end && has_default; i++) {
        const Word *w = &c->words.all[i];
        if (is_word(w, "switch")) { while (!is_sign(&c->words.all[i], '{')) i++; i = skip_to(c, i, '{', '}') - 1; continue; }
        if (!is_word(w, "case")) continue;
        c->at = i + 1;
        Val k = cast(c, operation(c, 0), v.type);
        none = OP2(CL_AND, none, operate(c, TWO('!', '='), v.r[0], k.r[0], v.type));
    }
    c->at = first;
    uint32_t on = temps(c, 1);
    Loop l = { .kind = L_SWITCH, .again = temps(c, 1) }, *before;
    emit(c, CL_MOV, on, c->zero, 0, 0);
    emit(c, CL_MOV, l.again, c->zero, 0, 0);
    emit(c, CL_LOOP, 0, 0, 0, 0);
    begin_loop(c, &l, &before);
    int open = 0;
    while (c->at < end) {
        const Word *w = now(c);
        if (is_word(w, "case") || is_word(w, "default")) {
            if (open) emit(c, CL_ENDIF, 0, 0, 0, 0);
            open = 1;
            uint32_t is = c->zero;
            while (is_word(now(c), "case") || is_word(now(c), "default")) {
                if (is_word(next(c), "default")) is = OP2(CL_OR, is, none);
                else {
                    Val k = cast(c, operation(c, 0), v.type);
                    is = OP2(CL_OR, is, operate(c, TWO('=', '='), v.r[0], k.r[0], v.type));
                }
                expect(c, ':');
            }
            emit(c, CL_OR, on, on, is, 0);
            emit(c, CL_IF, 0, on, 0, 0);
            continue;
        }
        if (!open) fail(c, "a statement comes before the first case");
        statement(c);
    }
    if (open) emit(c, CL_ENDIF, 0, 0, 0, 0);
    emit(c, CL_BREAK, 0, 0, 0, 0);
    c->at = end + 1;
    end_loop(c, &l, before);
    c->name_count = names;
    c->memory = memory;
    c->top = top;
}

static void statement(Compiler *c) {
    deeper(c);
    const Word *w = now(c);
    int top = c->top;
    c->line = w->line;
    if (accept(c, '{')) {
        block(c);
    } else if (accept(c, ';')) {
    } else if (accept_word(c, "if")) {
        expect(c, '(');
        uint32_t is = condition_of(c, expression(c)), k;
        expect(c, ')');
        int count = here(c), all = known(c, is, &k), waits = c->kernel->waits;
        emit(c, CL_IF, 0, is, 0, 0);
        one_statement(c);
        /* What never runs is left out. */
        if (all && !k) { c->kernel->count = count; c->kernel->waits = waits; }
        if (accept_word(c, "else")) {
            int middle = here(c);
            if (!(all && !k)) emit(c, CL_ELSE, 0, 0, 0, 0);
            one_statement(c);
            if (all && k) c->kernel->count = middle;
        }
        if (!all) emit(c, CL_ENDIF, 0, 0, 0, 0);
        else if (k) memmove(c->kernel->code + count, c->kernel->code + count + 1, (size_t)(--c->kernel->count - count) * sizeof(ClIns));
    } else if (accept_word(c, "for")) {
        int names = c->name_count, memory = c->memory;
        expect(c, '(');
        if (begins_type(c, now(c))) declaration(c);
        else if (!accept(c, ';')) { expression(c); expect(c, ';'); }
        int inside = c->top;
        Loop l = { .kind = L_LOOP }, *before;
        emit(c, CL_LOOP, 0, 0, 0, 0);
        begin_loop(c, &l, &before);
        if (!is_sign(now(c), ';')) leave_if_not(c, condition_of(c, expression(c)));
        expect(c, ';');
        c->top = inside;
        l.step = c->at;
        int depth = 0;
        while (!(is_sign(now(c), ')') && !depth)) {
            const Word *s = next(c);
            if (s->kind == W_END) fail(c, "')' is missing");
            depth += is_sign(s, '(') - is_sign(s, ')');
        }
        next(c);
        one_statement(c);
        int end = c->at;
        c->at = l.step;
        if (!is_sign(now(c), ')')) expression(c);
        c->at = end;
        end_loop(c, &l, before);
        c->name_count = names;
        c->memory = memory;
    } else if (accept_word(c, "while")) {
        Loop l = { .kind = L_LOOP }, *before;
        emit(c, CL_LOOP, 0, 0, 0, 0);
        begin_loop(c, &l, &before);
        expect(c, '(');
        leave_if_not(c, condition_of(c, expression(c)));
        expect(c, ')');
        c->top = top;
        one_statement(c);
        end_loop(c, &l, before);
    } else if (accept_word(c, "do")) {
        Loop l = { .kind = L_LOOP }, *before;
        int until = c->at;
        if (is_sign(now(c), '{')) until = skip_to(c, until, '{', '}');
        else while (!is_sign(&c->words.all[until++], ';')) if (c->words.all[until].kind == W_END) fail(c, "';' is missing");
        if (!is_word(&c->words.all[until], "while")) fail(c, "'while' is missing after 'do'");
        l.until = until + 2;
        emit(c, CL_LOOP, 0, 0, 0, 0);
        begin_loop(c, &l, &before);
        one_statement(c);
        if (!accept_word(c, "while")) fail(c, "'while' is missing after 'do'");
        expect(c, '(');
        leave_if_not(c, condition_of(c, expression(c)));
        expect(c, ')');
        expect(c, ';');
        end_loop(c, &l, before);
    } else if (is_word(w, "switch")) {
        next(c);
        switch_statement(c);
    } else if (accept_word(c, "break")) {
        if (!c->loop) fail(c, "'break' is not in a loop");
        emit(c, CL_BREAK, 0, 0, 0, 0);
        expect(c, ';');
    } else if (accept_word(c, "continue")) {
        go_on(c);
        expect(c, ';');
    } else if (accept_word(c, "return")) {
        Call *k = c->call;
        if (!is_sign(now(c), ';')) {
            Val v = get(c, expression(c));
            if (k->func->type->kind == T_VOID) { if (v.type->kind != T_VOID) fail(c, "a void function gives no value"); }
            else store(c, &k->result, v.type->kind == T_STRUCT && same(v.type, k->func->type) ? v : cast(c, v, k->func->type), top);
        } else if (k->func->type->kind != T_VOID) {
            fail(c, "'%s' must return a value", k->func->name);
        }
        expect(c, ';');
        if (k->loops) {
            emit(c, CL_MOV, k->left, c->one_, 0, 0);
            c->loop->returns = 1;
            emit(c, CL_BREAK, 0, 0, 0, 0);
        } else if (k->wrapped) {
            emit(c, CL_BREAK, 0, 0, 0, 0);
        }
    } else if (is_word(w, "goto")) {
        fail(c, "goto is not supported");
    } else if (begins_type(c, w) && !is_sign(w + 1, '(')) {
        declaration(c);
        top = c->top;
    } else {
        expression(c);
        expect(c, ';');
    }
    c->top = top;
    c->depth--;
}

/* ---- Functions ---- */

/* Whether a function returns only at its end. */
static int returns_early(Compiler *c, int from, int to) {
    int depth = 0;
    for (int i = from; i < to; i++) {
        const Word *w = &c->words.all[i];
        if (is_sign(w, '{')) depth++;
        if (is_sign(w, '}')) depth--;
        if (!is_word(w, "return")) continue;
        const Word *before = w - 1;
        if (depth != 1 || !(is_sign(before, ';') || is_sign(before, '{') || is_sign(before, '}'))) return 1;
        int k = i;
        while (!is_sign(&c->words.all[k], ';')) k++;
        if (k + 2 < to) return 1;
    }
    return 0;
}

/* The code of a function, with its own names. */
static void write_out(Compiler *c, Func *f, Val *args, Val *result) {
    int at = c->at, names = c->name_count, memory = c->memory, line = c->line;
    int from = c->hide_from, to = c->hide_to;
    Call *before = c->call, now_ = { .func = f };
    Loop *loop = c->loop;
    Taken *taken = c->taken;
    deeper(c);
    f->active = 1;
    c->at = f->body;
    int end = skip_to(c, f->body, '{', '}');
    c->taken = find_taken(c, f->body, end);
    now_.wrapped = returns_early(c, f->body, end);
    if (f->type->kind != T_VOID) now_.result = new_place(c, f->type);
    else now_.result = value(c, f->type, 0);
    int keeps = c->top;
    now_.left = temps(c, 1);
    c->hide_from = c->global_names;
    c->hide_to = names;
    for (int i = 0; i < f->params; i++) {
        const Type *t = args[i].type;
        Val place;
        if (leaves(t) < 0 || (is_taken(c, f->param[i].name))) place = new_memory(c, t, IN_PRIVATE);
        else { place = fresh(c, t); place.what = V_PLACE; }
        store(c, &place, args[i], 1 << 30);
        add_name(c, f->param[i].name, place, NULL);
    }
    c->call = &now_;
    c->loop = NULL;
    emit(c, CL_MOV, now_.left, c->zero, 0, 0);
    if (now_.wrapped) emit(c, CL_LOOP, 0, 0, 0, 0);
    expect(c, '{');
    block(c);
    if (now_.wrapped) {
        emit(c, CL_BREAK, 0, 0, 0, 0);
        emit(c, CL_ENDLOOP, 0, 0, 0, 0);
    }
    f->active = 0;
    c->hide_from = from;
    c->hide_to = to;
    c->call = before;
    c->loop = loop;
    c->taken = taken;
    c->name_count = names;
    if (now_.result.what != V_MEMORY) c->memory = memory;
    c->top = keeps;
    c->at = at;
    c->line = line;
    c->depth--;
    now_.result.what = now_.result.what == V_PLACE ? V_VALUE : now_.result.what;
    *result = now_.result;
}

static void function(Compiler *c, const Type *t, const char *name, Marks *m, int line) {
    Func *f = take(c, sizeof *f);
    *f = (Func){ .name = name, .type = t, .is_kernel = m->is_kernel, .is_ours = c->at < c->from_ours, .line = line };
    if (is_word(now(c), "void") && is_sign(now(c) + 1, ')')) next(c);
    while (!accept(c, ')')) {
        Marks own = { 0 };
        const char *param;
        const Type *p = type_of_words(c, &own);
        p = declarator(c, p, &own, &param);
        if (p->kind == T_ARRAY) p = pointer(c, p->to, own.has_space ? own.space : IN_PRIVATE);
        if (p->kind == T_VOID || (p->kind == T_STRUCT && !p->is_whole)) fail(c, "the type of a parameter is not known");
        if (f->params == MOST_ARGS) fail(c, "too many parameters");
        f->param[f->params].name = param ? param : "";
        f->param[f->params].access = own.access | (own.has_space == 2 ? 256 : 0);
        f->param[f->params++].type = p;
        if (!is_sign(now(c), ')')) expect(c, ',');
    }
    attributes(c, m);
    memcpy(f->fixed, m->fixed, sizeof f->fixed);
    memcpy(f->hint, m->hint, sizeof f->hint);
    if (!accept(c, ';')) {
        if (!is_sign(now(c), '{')) fail(c, "'{' is missing before '%s'", now(c)->text);
        for (Func *k = c->funcs; k; k = k->next) {
            if (k->body && k->is_ours == f->is_ours && !strcmp(k->name, name)) fail(c, "there are two functions '%s'", name);
        }
        f->body = c->at;
        c->at = skip_to(c, c->at, '{', '}');
    }
    Func **last = &c->funcs;
    while (*last) last = &(*last)->next;
    *last = f;
}

static void compile_kernel(Compiler *c, Func *f) {
    Clc *o = c->out;
    ClKernel *k = &o->kernels[o->kernel_count++];
    *k = (ClKernel){ .name = f->name, .private_size = 16, .local_size = 16 };
    c->kernel = k;
    c->code_room = c->top = 0;
    c->memory = 16;             /* nothing is at address 0 */
    c->line = f->line;
    memcpy(k->fixed, f->fixed, sizeof k->fixed);
    memcpy(k->hint, f->hint, sizeof k->hint);
    if (f->type->kind != T_VOID) fail(c, "the kernel '%s' must be void", f->name);
    k->args = take(c, (size_t)(f->params + 1) * sizeof(ClArg));
    k->arg_count = f->params;
    Val args[MOST_ARGS];
    int at = U_ARGS;
    for (int i = 0; i < f->params; i++) {
        const Type *t = f->param[i].type;
        ClArg *a = &k->args[i];
        *a = (ClArg){ .name = f->param[i].name, .type = name_of(c, t), .at = at, .size = t->size, .access = f->param[i].access & 7 };
        if (t->kind == T_POINTER) {
            if (t->space == IN_PRIVATE) fail(c, "the pointer '%s' of a kernel must be global, constant or local", a->name);
            a->kind = t->space == IN_LOCAL ? ARG_LOCAL : f->param[i].access & 256 ? ARG_CONSTANT : ARG_GLOBAL;
            if (a->kind == ARG_LOCAL) k->needs_local = 1;
            args[i] = value1(c, t, OF_UNIFORM | (uint32_t)at++);
            continue;
        }
        int n = leaves(t), words = 0;
        if (n < 0) {
            /* As it is, and then into the memory of the item. */
            words = (t->size + 3) / 4;
            uint16_t *from = take(c, (size_t)words * 2);
            for (int w = 0; w < words; w++) from[w] = (uint16_t)(w * 4);
            a->from = from;
            a->how = take(c, (size_t)words);
            if (words > 1024) fail(c, "the parameter '%s' is too large", a->name);
            args[i] = new_memory(c, t, IN_PRIVATE);
            for (int w = 0; w < words; w++) emit(c, CL_STORE, (uint32_t)(args[i].at + w * 4), c->zero, OF_UNIFORM | (uint32_t)(at + w), IN_PRIVATE);
        } else {
            uint16_t *from = take(c, (size_t)(n + 1) * 4);
            uint8_t *how = take(c, (size_t)(n + 1) * 2);
            args[i] = value(c, t, n);
            for (int l = 0; l < n; l++) {
                const Type *s = leaf(t, l);
                args[i].r[l] = OF_UNIFORM | (uint32_t)(at + words);
                if (s->kind == T_POINTER || s->kind == T_HALF) fail(c, "the parameter '%s' cannot have a %s", a->name, name_of(c, s));
                for (int w = 0; w <= is_wide(s); w++) {
                    from[words] = (uint16_t)(leaf_at(t, l) + w * 4);
                    how[words++] = (uint8_t)(as_what(s) >> 4);
                }
            }
            a->from = from;
            a->how = how;
        }
        a->words = words;
        at += words;
    }
    if (at > MOST_UNIFORMS) fail(c, "the parameters of '%s' are too large", f->name);
    k->uniforms = at;
    Val result;
    write_out(c, f, args, &result);
    if (k->temps < 1) k->temps = 1;
    k->private_size = (k->private_size + 3) & ~3;
    c->kernel = NULL;
}

static void options(Compiler *c, const char *s) {
    while (s && *s) {
        while (isspace((unsigned char)*s)) s++;
        const char *from = s;
        char *text;
        int quoted = 0;
        while (*s && (quoted || !isspace((unsigned char)*s))) quoted ^= *s++ == '"';
        size_t n = (size_t)(s - from);
        if (!n) return;
        if (from[0] == '-' && from[1] == 'D') {
            from += 2;
            n -= 2;
            if (!n) {
                while (isspace((unsigned char)*s)) s++;
                for (from = s; *s && !isspace((unsigned char)*s); s++) { }
                n = (size_t)(s - from);
            }
            text = take(c, n + 1);
            for (size_t i = 0, k = 0; i < n; i++) if (from[i] != '"') text[k++] = from[i];
            char *is = strchr(text, '=');
            if (is) *is = 0;
            define_text(c, text, is ? is + 1 : "1");
        } else if (!strncmp(from, "-cl-fast-relaxed-math", n) || !strncmp(from, "-cl-unsafe-math-optimizations", n)) {
            c->out->fast_math = 1;
            define_text(c, "__FAST_RELAXED_MATH__", "1");
        } else if (from[0] == '-' && from[1] == 'I' && n == 2) {
            while (isspace((unsigned char)*s)) s++;
            while (*s && !isspace((unsigned char)*s)) s++;
        }
    }
}

Clc *clc_compile(const char *source, const char *flags) {
    Clc *o = calloc(1, sizeof *o);
    Compiler *c = calloc(1, sizeof *c);
    if (!o || !c) { free(o); free(c); return NULL; }
    c->out = o;
    if (setjmp(c->stop) == 0) {
        c->zero = word(c, 0);
        c->one_ = word(c, 1);
        define_all(c);
        preprocess(c, OURS);
        c->words.count--;
        c->from_ours = c->words.count;
        options(c, flags);
        preprocess(c, source);
        c->taken = find_taken(c, c->from_ours, c->words.count);
        int kernels = 0;
        while (now(c)->kind != W_END) {
            if (accept(c, ';')) continue;
            int at = c->at, line = now(c)->line;
            Marks m = { 0 };
            const char *name;
            const Type *t = type_of_words(c, &m);
            if (is_sign(now(c), ';')) continue;
            t = declarator(c, t, &m, &name);
            if (name && !m.is_typedef && accept(c, '(')) {
                function(c, t, name, &m, line);
                kernels += m.is_kernel;
            } else {
                c->at = at;
                declaration(c);
            }
            c->global_names = c->name_count;
        }
        o->kernels = take(c, (size_t)(kernels + 1) * sizeof(ClKernel));
        for (Func *f = c->funcs; f; f = f->next) if (f->is_kernel && f->body) compile_kernel(c, f);
        o->fine = 1;
    }
    if (!o->log) o->log = strdup("");
    o->blocks = c->blocks;
    free(c->names);
    free(c);
    return o;
}

void clc_free(Clc *o) {
    if (!o) return;
    for (int i = 0; i < o->kernel_count; i++) free(o->kernels[i].code);
    for (Block *b = o->blocks, *next; b; b = next) { next = b->next; free(b); }
    free(o->consts);
    free(o->data);
    free(o->log);
    free(o);
}
