/* The functions of OpenCL C, a part of clc.c (LGPL-2.1-or-later). */

/* Those that are written in OpenCL C. With vectors they are called for each number. */
static const char OURS[] =
    "float mix(float a, float b, float t) { return a + (b - a) * t; }\n"
    "float step(float e, float x) { return x < e ? 0.0f : 1.0f; }\n"
    "float smoothstep(float a, float b, float x) { float t = clamp((x - a) / (b - a), 0.0f, 1.0f); return t * t * (3.0f - 2.0f * t); }\n"
    "float sign(float x) { return x > 0.0f ? 1.0f : x < 0.0f ? -1.0f : x == x ? x : 0.0f; }\n"
    "float degrees(float x) { return x * 57.295779513f; }\n"
    "float radians(float x) { return x * 0.017453292520f; }\n"
    "float copysign(float x, float y) { return as_float((as_uint(x) & 0x7FFFFFFFu) | (as_uint(y) & 0x80000000u)); }\n"
    "float round(float x) { float t = trunc(x); return fabs(x - t) >= 0.5f ? t + copysign(1.0f, x) : t; }\n"
    "float pow(float x, float y) { float r = __pow(fabs(x), y); if (x >= 0.0f) return r;\n"
    "    if (x != x || y != trunc(y)) return y == 0.0f ? 1.0f : NAN; return fmod(fabs(y), 2.0f) == 1.0f ? -r : r; }\n"
    "float powr(float x, float y) { return x < 0.0f ? NAN : __pow(x, y); }\n"
    "float pown(float x, int n) { return pow(x, (float)n); }\n"
    "float rootn(float x, int n) { float r = __pow(fabs(x), 1.0f / (float)n); return x >= 0.0f ? r : (n & 1) ? -r : NAN; }\n"
    "float cbrt(float x) { return x == 0.0f ? x : copysign(__pow(fabs(x), 0.33333333333f), x); }\n"
    "float exp10(float x) { return exp2(x * 3.3219280949f); }\n"
    "float log10(float x) { return log2(x) * 0.30102999566f; }\n"
    "float expm1(float x) { float u = exp(x), v = u - 1.0f; return u == 1.0f ? x : v == -1.0f ? -1.0f : fabs(x) < 0.5f ? v * x / log(u) : v; }\n"
    "float log1p(float x) { float u = 1.0f + x; return u == 1.0f ? x : fabs(x) < 0.5f ? log(u) * x / (u - 1.0f) : log(u); }\n"
    "float sinh(float x) { if (fabs(x) < 0.4f) { float s = x * x; return x * (1.0f + s * (0.16666667f + s * (0.0083333333f + s * 0.0001984127f))); }\n"
    "    float e = exp(fabs(x) * 0.5f); return copysign(0.5f * e * e - 0.5f / e / e, x); }\n"
    "float cosh(float x) { float e = exp(fabs(x) * 0.5f); return 0.5f * e * e + 0.5f / e / e; }\n"
    "float tanh(float x) { if (fabs(x) < 0.3f) { float s = x * x; return x * (1.0f + s * (-0.33333333f + s * (0.13333333f + s * (-0.053968254f + s * 0.021869489f)))); }\n"
    "    return fabs(x) > 10.0f ? copysign(1.0f, x) : 1.0f - 2.0f / (exp(2.0f * x) + 1.0f); }\n"
    "float asinh(float x) { float a = fabs(x); return copysign(a < 0.001f ? a : log1p(a + a * a / (1.0f + sqrt(a * a + 1.0f))), x); }\n"
    "float acosh(float x) { return log(x + sqrt((x - 1.0f) * (x + 1.0f))); }\n"
    "float atanh(float x) { return 0.5f * log1p(2.0f * x / (1.0f - x)); }\n"
    "float sinpi(float x) { float r = x - 2.0f * rint(x * 0.5f), a = fabs(r); return copysign(sin((a > 0.5f ? 1.0f - a : a) * M_PI_F), r); }\n"
    "float cospi(float x) { return sin((0.5f - fabs(x - 2.0f * rint(x * 0.5f))) * M_PI_F); }\n"
    "float tanpi(float x) { return tan((x - rint(x)) * M_PI_F); }\n"
    "float asinpi(float x) { return asin(x) * M_1_PI_F; }\n"
    "float acospi(float x) { return acos(x) * M_1_PI_F; }\n"
    "float atanpi(float x) { return atan(x) * M_1_PI_F; }\n"
    "float atan2pi(float y, float x) { return atan2(y, x) * M_1_PI_F; }\n"
    "float hypot(float x, float y) { x = fabs(x); y = fabs(y); float a = fmax(x, y), b = fmin(x, y) / a; return a == 0.0f ? 0.0f : a * sqrt(1.0f + b * b); }\n"
    "float fdim(float x, float y) { return x > y ? x - y : x <= y ? 0.0f : NAN; }\n"
    "float remainder(float x, float y) { return x - y * rint(x / y); }\n"
    "float maxmag(float x, float y) { return fabs(x) > fabs(y) ? x : fabs(y) > fabs(x) ? y : fmax(x, y); }\n"
    "float minmag(float x, float y) { return fabs(x) < fabs(y) ? x : fabs(y) < fabs(x) ? y : fmin(x, y); }\n"
    "float divide(float x, float y) { return x / y; }\n"
    "float recip(float x) { return 1.0f / x; }\n"
    "float nan(uint x) { return as_float(x | 0x7FC00000u); }\n"
    "float sincos(float x, float *p) { *p = cos(x); return sin(x); }\n"
    "float fract(float x, float *p) { *p = floor(x); return fmin(x - floor(x), 0x1.fffffep-1f); }\n"
    "float modf(float x, float *p) { *p = trunc(x); return isinf(x) ? copysign(0.0f, x) : copysign(x - trunc(x), x); }\n"
    "int ilogb(float x) { return x == 0.0f ? -2147483647 : fabs(x) < 0x1p-126f ? ((as_int(x * 0x1p24f) >> 23) & 255) - 151 : ((as_int(x) >> 23) & 255) - 127; }\n"
    "float logb(float x) { return x == 0.0f ? -INFINITY : (float)ilogb(x); }\n"
    "float ldexp(float x, int n) { n = clamp(n, -300, 300); int a = n / 3, b = n - 2 * a;\n"
    "    float f = as_float((a + 127) << 23); return x * f * f * as_float((b + 127) << 23); }\n"
    "float frexp(float x, int *p) { if (x == 0.0f || isnan(x) || isinf(x)) { *p = 0; return x; }\n"
    "    int e = ilogb(x) + 1; *p = e; return ldexp(x, -e); }\n"
    "float nextafter(float x, float y) { int a = as_int(x); if (x != x || y != y) return NAN; if (x == y) return y;\n"
    "    if (x == 0.0f) return copysign(as_float(1), y); return as_float((x < y) == (x > 0.0f) ? a + 1 : a - 1); }\n";

static uint32_t select_(Compiler *c, uint32_t is, uint32_t yes, uint32_t no, int wide) {
    if (!wide) return one(c, CL_SEL, is, yes, no);
    uint32_t low = one(c, CL_SEL, is, yes, no), high = one(c, CL_SEL, is, yes + 1, no + 1);
    return pair(c, low, high);
}

static uint32_t extreme(Compiler *c, uint32_t a, uint32_t b, const Type *t, int most) {
    int u = is_unsigned(t);
    if (is_real(t)) return OP2(most ? CL_FMAX : CL_FMIN, a, b);
    if (is_wide(t)) return select_(c, OP2(u ? CL_LLT_U : CL_LLT_S, a, b), most ? b : a, most ? a : b, 1);
    return OP2(most ? (u ? CL_MAX_U : CL_MAX_S) : u ? CL_MIN_U : CL_MIN_S, a, b);
}

static uint32_t dot(Compiler *c, const Val *a, const Val *b) {
    uint32_t sum = OP2(CL_FMUL, a->r[0], b->r[0]);
    for (int i = 1; i < a->n; i++) sum = one(c, CL_FMAD, a->r[i], b->r[i], sum);
    return sum;
}

/* The numbers of arguments: vectors stay, and single numbers become as long as they are. */
static const Type *alike(Compiler *c, Val *args, int n, const char *name) {
    const Type *t = args[0].type;
    int most = 1;
    for (int i = 0; i < n; i++) {
        if (!is_number(args[i].type)) fail(c, "%s cannot take %s", name, name_of(c, args[i].type));
        if (args[i].type->n > most) { most = args[i].type->n; t = args[i].type; }
    }
    if (most == 1) for (int i = 1; i < n; i++) if (args[i].type->kind > t->kind) t = args[i].type;
    for (int i = 0; i < n; i++) args[i] = cast(c, args[i], t);
    return t;
}

static const Type *floats(Compiler *c, Val *args, int n, const char *name) {
    int most = 1;
    for (int i = 0; i < n; i++) if (is_number(args[i].type) && args[i].type->n > most) most = args[i].type->n;
    const Type *t = vector(c, T_FLOAT, most);
    for (int i = 0; i < n; i++) {
        if (!is_number(args[i].type)) fail(c, "%s cannot take %s", name, name_of(c, args[i].type));
        args[i] = cast(c, args[i], t);
    }
    return t;
}

static void need_args(Compiler *c, const char *name, int n, int want) {
    if (n != want) fail(c, "%s needs %d arguments, not %d", name, want, n);
}

/* One of three numbers that follow each other, or `other`. */
static uint32_t of_three(Compiler *c, uint32_t first, Val which, uint32_t other) {
    uint32_t k, w = converted(c, which.r[0], which.type, single(T_UINT));
    if (known(c, w, &k)) return k < 3 ? first + k : other;
    uint32_t out = other;
    for (uint32_t i = 0; i < 3; i++) out = one(c, CL_SEL, OP2(CL_EQ, w, word(c, i)), first + i, out);
    return out;
}

static Val tested(Compiler *c, const Type *from, const uint32_t *is) {
    const Type *t = from->n == 1 ? single(T_INT) : signed_kind(c, from);
    Val out = value(c, t, from->n);
    for (int i = 0; i < from->n; i++) out.r[i] = from->n == 1 ? is[i] : OP2(CL_SUB, c->zero, is[i]);
    return out;
}

static const char *after(const char *s, const char *start) {
    size_t n = strlen(start);
    return strncmp(s, start, n) ? NULL : s + n;
}

static int is_pointer_to(const Val *v, int size) { return v->type->kind == T_POINTER && (!size || v->type->to->size == size); }

/* Calls one of the functions that become a few operations. Returns 0 if there is no such one. */
static int builtin(Compiler *c, const char *name, Val *a, int n, Val *out) {
    const char *rest;
    static const struct { const char *name; uint32_t op; } ones[] = {
        { "floor", CL_FLOOR }, { "ceil", CL_CEIL }, { "trunc", CL_TRUNC }, { "rint", CL_RINT }, { "sqrt", CL_SQRT },
        { "rsqrt", CL_RSQRT }, { "sin", CL_SIN }, { "cos", CL_COS }, { "tan", CL_TAN }, { "asin", CL_ASIN },
        { "acos", CL_ACOS }, { "atan", CL_ATAN }, { "exp", CL_EXP }, { "log", CL_LOG }, { "exp2", CL_EXP2 },
        { "log2", CL_LOG2 },
    }, twos[] = { { "fmin", CL_FMIN }, { "fmax", CL_FMAX }, { "fmod", CL_FMOD }, { "atan2", CL_ATAN2 }, { "__pow", CL_POW } };
    for (size_t i = 0; i < sizeof ones / sizeof ones[0]; i++) {
        if (strcmp(name, ones[i].name)) continue;
        need_args(c, name, n, 1);
        const Type *t = floats(c, a, 1, name);
        *out = value(c, t, t->n);
        for (int k = 0; k < t->n; k++) out->r[k] = OP1(ones[i].op, a[0].r[k]);
        return 1;
    }
    for (size_t i = 0; i < sizeof twos / sizeof twos[0]; i++) {
        if (strcmp(name, twos[i].name)) continue;
        need_args(c, name, n, 2);
        const Type *t = floats(c, a, 2, name);
        *out = value(c, t, t->n);
        for (int k = 0; k < t->n; k++) out->r[k] = OP2(twos[i].op, a[0].r[k], a[1].r[k]);
        return 1;
    }

    /* ---- Where the item is ---- */
    if ((rest = after(name, "get_"))) {
        static const struct { const char *name; uint32_t from, other; } places[] = {
            { "global_id", OF_INPUT | I_GLOBAL, 0 }, { "local_id", OF_INPUT | I_LOCAL, 0 },
            { "group_id", OF_INPUT | I_GROUP, 0 }, { "global_size", OF_UNIFORM | U_GLOBAL, 1 },
            { "local_size", OF_UNIFORM | U_LOCAL, 1 }, { "enqueued_local_size", OF_UNIFORM | U_LOCAL, 1 },
            { "num_groups", OF_UNIFORM | U_GROUPS, 1 }, { "global_offset", OF_UNIFORM | U_OFFSET, 0 },
        };
        if (!strcmp(rest, "work_dim")) {
            *out = value1(c, single(T_UINT), OF_UNIFORM | U_DIMENSIONS);
            return 1;
        }
        for (size_t i = 0; i < sizeof places / sizeof places[0]; i++) {
            if (strcmp(rest, places[i].name)) continue;
            need_args(c, name, n, 1);
            *out = value1(c, single(T_UINT), of_three(c, places[i].from, a[0], places[i].other ? c->one_ : c->zero));
            return 1;
        }
    }
    if (!strcmp(name, "barrier") || !strcmp(name, "work_group_barrier")) {
        emit(c, CL_BARRIER, 0, 0, 0, 0);
        c->kernel->waits = 1;
        *out = value(c, single(T_VOID), 0);
        return 1;
    }
    if (!strcmp(name, "mem_fence") || !strcmp(name, "read_mem_fence") || !strcmp(name, "write_mem_fence") || !strcmp(name, "prefetch")) {
        *out = value(c, single(T_VOID), 0);
        return 1;
    }
    if (!strcmp(name, "printf")) fail(c, "printf is not supported in kernels");

    /* ---- Memory ---- */
    if (((rest = after(name, "atomic_")) || (rest = after(name, "atom_"))) && n) {
        static const struct { const char *name; int args, op; } ops[] = {
            { "add", 2, AT_ADD }, { "sub", 2, AT_ADD }, { "inc", 1, AT_ADD }, { "dec", 1, AT_ADD }, { "xchg", 2, AT_XCHG },
            { "cmpxchg", 3, AT_CAS }, { "min", 2, AT_MIN_S }, { "max", 2, AT_MAX_S }, { "and", 2, AT_AND }, { "or", 2, AT_OR },
            { "xor", 2, AT_XOR },
        };
        for (size_t i = 0; i < sizeof ops / sizeof ops[0]; i++) {
            if (strcmp(rest, ops[i].name)) continue;
            need_args(c, name, n, ops[i].args);
            const Type *t = is_pointer_to(&a[0], 4) ? a[0].type->to : NULL;
            if (!t || !is_single(t) || a[0].type->space == IN_PRIVATE) fail(c, "%s needs a pointer to a global or local int", name);
            uint32_t b;
            int op = ops[i].op;
            if (op == AT_CAS) {
                b = pair(c, cast(c, a[1], t).r[0], cast(c, a[2], t).r[0]);
            } else if (n == 1) {
                b = word(c, rest[0] == 'i' ? 1 : UINT32_MAX);
            } else {
                b = cast(c, a[1], t).r[0];
                if (!strcmp(rest, "sub")) b = OP2(CL_SUB, c->zero, b);
            }
            if (is_unsigned(t) && (op == AT_MIN_S || op == AT_MAX_S)) op += 2;
            uint32_t to = temps(c, 1);
            emit(c, CL_ATOMIC, to, a[0].r[0], b, (uint32_t)a[0].type->space | (uint32_t)op << AT_SHIFT);
            *out = value1(c, t, to);
            return 1;
        }
    }
    if ((rest = after(name, "vload")) || (rest = after(name, "vstore"))) {
        int saves = name[1] == 's', half = 0, size = 1;
        if (saves && n != 3) need_args(c, name, n, 3);
        if (!saves && n != 2) need_args(c, name, n, 2);
        const char *all = rest;
        int whole = *rest == 'a' && rest[1] == '_';
        rest += whole;
        if (*rest == '_') { rest++; half = after(rest, "half") != NULL; rest += half ? 4 : 0; }
        if (*rest && *rest != '_') size = (int)strtol(rest, (char **)&rest, 10);
        if (*rest == '_') rest += strlen(rest);
        Val *p = &a[saves ? 2 : 1], by = a[saves ? 1 : 0];
        if (*rest || (size != 1 && size != 2 && size != 3 && size != 4 && size != 8 && size != 16) || p->type->kind != T_POINTER
            || !is_single(p->type->to) || (p->type->to->kind == T_HALF) != half) fail(c, "%s: the function or its pointer is wrong", all - (saves ? 6 : 5));
        const Type *t = p->type->to, *v = vector(c, half ? T_FLOAT : t->kind, size);
        uint32_t step = (uint32_t)(t->size * (whole && size == 3 ? 4 : size));
        uint32_t base = OP2(CL_ADD, p->r[0], OP2(CL_MUL, converted(c, by.r[0], by.type, single(T_UINT)), word(c, step)));
        if (saves) {
            Val from = cast(c, a[0], v);
            for (int i = 0; i < size; i++) save(c, base, i * t->size, p->type->space, t, from.r[i]);
            *out = value(c, single(T_VOID), 0);
        } else {
            *out = value(c, v, size);
            for (int i = 0; i < size; i++) out->r[i] = load(c, base, i * t->size, p->type->space, t);
        }
        return 1;
    }

    /* ---- Other types ---- */
    if ((rest = after(name, "convert_"))) {
        char kind[24];
        size_t k = strcspn(rest, "_");
        if (k >= sizeof kind) return 0;
        memcpy(kind, rest, k);
        kind[k] = 0;
        rest += k;
        const Type *t = known_type(c, kind);
        if (!t || !is_number(t)) return 0;
        need_args(c, name, n, 1);
        int saturates = 0;
        const char *more = after(rest, "_sat");
        if (more) { saturates = 1; rest = more; }
        Val v = a[0];
        if (!is_number(v.type) || v.type->n != t->n) fail(c, "%s cannot take %s", name, name_of(c, v.type));
        *out = value(c, t, t->n);
        for (int i = 0; i < t->n; i++) {
            uint32_t x = v.r[i];
            if (is_real(v.type) && !is_real(t)) {
                if (!strcmp(rest, "_rte")) x = OP1(CL_RINT, x);
                else if (!strcmp(rest, "_rtn")) x = OP1(CL_FLOOR, x);
                else if (!strcmp(rest, "_rtp")) x = OP1(CL_CEIL, x);
            }
            out->r[i] = saturates ? saturated(c, x, single(v.type->kind), single(t->kind)) : converted(c, x, single(v.type->kind), single(t->kind));
        }
        return 1;
    }
    if ((rest = after(name, "as_"))) {
        const Type *t = known_type(c, rest);
        if (!t || !is_number(t)) return 0;
        need_args(c, name, n, 1);
        const Type *f = a[0].type;
        if (!is_number(f) || f->size != t->size) fail(c, "%s cannot take %s", name, name_of(c, f));
        *out = value(c, t, t->n);
        int from = KNOWN[f->kind].size, to = KNOWN[t->kind].size;
        for (int i = 0; i < t->n; i++) {
            if (from == to) { out->r[i] = i < f->n ? narrow(c, a[0].r[i], t->kind) : c->zero; continue; }
            uint32_t part[2] = { c->zero, c->zero };
            for (int b = 0; b < to; b += from < 4 && from < to ? from : 4) {
                int at = i * to + b, k = at / from;
                uint32_t x = k >= f->n ? c->zero : from == 8 ? a[0].r[k] + (uint32_t)(at % 8 / 4) : a[0].r[k];
                if (from >= 4 && at % 4) x = OP2(CL_SHR_U, x, word(c, (uint32_t)(at % 4) * 8));
                else if (from == 2 && at % 2) x = OP2(CL_SHR_U, x, word(c, 8));
                if (from < 4 && from < to) {
                    x = OP2(CL_SHL, OP1(from == 1 ? CL_ZX8 : CL_ZX16, x), word(c, (uint32_t)(b % 4) * 8));
                    part[b / 4] = OP2(CL_OR, part[b / 4], x);
                } else {
                    part[b / 4] = x;
                }
            }
            out->r[i] = to == 8 ? pair(c, part[0], part[1]) : narrow(c, part[0], t->kind);
        }
        return 1;
    }

    /* ---- Vectors ---- */
    const char *plain = after(name, "fast_") ? after(name, "fast_") : name;
    if (!strcmp(plain, "dot") || !strcmp(plain, "distance")) {
        need_args(c, name, n, 2);
        floats(c, a, 2, name);
        if (plain[1] == 'o') { *out = value1(c, single(T_FLOAT), dot(c, &a[0], &a[1])); return 1; }
        Val d = binary(c, '-', a[0], a[1]);
        *out = value1(c, single(T_FLOAT), OP1(CL_SQRT, dot(c, &d, &d)));
        return 1;
    }
    if (!strcmp(plain, "length") || !strcmp(plain, "normalize")) {
        need_args(c, name, n, 1);
        const Type *t = floats(c, a, 1, name);
        uint32_t s = dot(c, &a[0], &a[0]);
        if (plain[0] == 'l') { *out = value1(c, single(T_FLOAT), OP1(CL_SQRT, s)); return 1; }
        /* The vector without a length stays. */
        s = one(c, CL_SEL, OP2(CL_FEQ, s, c->zero), real(c, 1), OP1(CL_RSQRT, s));
        *out = value(c, t, t->n);
        for (int i = 0; i < t->n; i++) out->r[i] = OP2(CL_FMUL, a[0].r[i], s);
        return 1;
    }
    if (!strcmp(name, "cross")) {
        need_args(c, name, n, 2);
        const Type *t = floats(c, a, 2, name);
        if (t->n != 3 && t->n != 4) fail(c, "cross needs float3 or float4");
        *out = value(c, t, t->n);
        for (int i = 0; i < 3; i++) {
            int j = (i + 1) % 3, k = (i + 2) % 3;
            out->r[i] = OP2(CL_FSUB, OP2(CL_FMUL, a[0].r[j], a[1].r[k]), OP2(CL_FMUL, a[0].r[k], a[1].r[j]));
        }
        if (t->n == 4) out->r[3] = c->zero;
        return 1;
    }
    if (!strcmp(name, "shuffle") || !strcmp(name, "shuffle2")) {
        int two = name[7] != 0;
        need_args(c, name, n, two ? 3 : 2);
        const Val *mask = &a[n - 1];
        if (!is_number(a[0].type) || !is_whole(mask->type) || (two && !same(a[0].type, a[1].type))) fail(c, "%s has wrong arguments", name);
        *out = value(c, vector(c, a[0].type->kind, mask->n), mask->n);
        int size = a[0].n == 3 ? 4 : a[0].n;
        for (int i = 0; i < mask->n; i++) {
            uint32_t k;
            if (!known(c, mask->r[i], &k)) fail(c, "the mask of %s must be known when the program is built", name);
            k &= (uint32_t)(size * (two ? 2 : 1) - 1);
            const Val *v = &a[k / (uint32_t)size];
            k %= (uint32_t)size;
            out->r[i] = (int)k < v->n ? v->r[k] : c->zero;
        }
        return 1;
    }

    /* ---- Any type ---- */
    if (!strcmp(name, "min") || !strcmp(name, "max") || !strcmp(name, "clamp")) {
        int three = name[0] == 'c';
        need_args(c, name, n, three ? 3 : 2);
        const Type *t = alike(c, a, n, name);
        *out = value(c, t, t->n);
        for (int i = 0; i < t->n; i++) {
            uint32_t x = extreme(c, a[0].r[i], a[1].r[i], t, three || name[1] == 'a');
            out->r[i] = three ? extreme(c, x, a[2].r[i], t, 0) : x;
        }
        return 1;
    }
    if (!strcmp(name, "mad") || !strcmp(name, "fma")) {
        need_args(c, name, n, 3);
        const Type *t = floats(c, a, 3, name);
        *out = value(c, t, t->n);
        for (int i = 0; i < t->n; i++) out->r[i] = one(c, CL_FMAD, a[0].r[i], a[1].r[i], a[2].r[i]);
        return 1;
    }
    if (!strcmp(name, "fabs")) {
        need_args(c, name, n, 1);
        const Type *t = floats(c, a, 1, name);
        *out = value(c, t, t->n);
        for (int i = 0; i < t->n; i++) out->r[i] = OP2(CL_AND, a[0].r[i], word(c, 0x7FFFFFFF));
        return 1;
    }
    if (!strcmp(name, "select") || !strcmp(name, "bitselect")) {
        need_args(c, name, n, 3);
        const Type *t = alike(c, a, 2, name);
        int wide = is_wide(t), bits = name[0] == 'b';
        if (a[2].n != t->n) fail(c, "%s has wrong arguments", name);
        *out = value(c, t, t->n);
        for (int i = 0; i < t->n; i++) {
            uint32_t s = a[2].r[i], x = a[0].r[i], y = a[1].r[i];
            if (bits) {
                uint32_t half[2];
                for (int k = 0; k <= wide; k++) half[k] = OP2(CL_XOR, x + (uint32_t)k, OP2(CL_AND, OP2(CL_XOR, x + (uint32_t)k, y + (uint32_t)k), s + (uint32_t)k));
                out->r[i] = wide ? pair(c, half[0], half[1]) : half[0];
                continue;
            }
            if (t->n == 1) s = truth(c, s, a[2].type);
            else {
                int size = KNOWN[a[2].type->kind].size;
                s = OP2(CL_AND, size == 8 ? s + 1 : s, word(c, size == 1 ? 0x80u : size == 2 ? 0x8000u : 0x80000000u));
            }
            out->r[i] = select_(c, s, y, x, wide);
        }
        return 1;
    }
    if (!strcmp(name, "any") || !strcmp(name, "all")) {
        need_args(c, name, n, 1);
        if (!is_whole(a[0].type)) fail(c, "%s needs whole numbers", name);
        uint32_t sum = 0;
        for (int i = 0; i < a[0].n; i++) {
            uint32_t x = is_wide(a[0].type) ? a[0].r[i] + 1 : a[0].r[i];
            sum = !i ? x : OP2(name[1] == 'n' ? CL_OR : CL_AND, sum, x);
        }
        int size = KNOWN[a[0].type->kind].size;
        *out = value1(c, single(T_INT), OP2(CL_AND, OP2(CL_SHR_U, sum, word(c, size >= 4 ? 31 : (uint32_t)size * 8 - 1)), c->one_));
        return 1;
    }

    /* ---- Tests of floats ---- */
    static const struct { const char *name; int sign; } tests[] = {
        { "isequal", TWO('=', '=') }, { "isnotequal", TWO('!', '=') }, { "isgreater", '>' }, { "isgreaterequal", TWO('>', '=') },
        { "isless", '<' }, { "islessequal", TWO('<', '=') },
    };
    for (size_t i = 0; i < sizeof tests / sizeof tests[0]; i++) {
        if (strcmp(name, tests[i].name)) continue;
        need_args(c, name, n, 2);
        floats(c, a, 2, name);
        *out = binary(c, tests[i].sign, a[0], a[1]);
        return 1;
    }
    if ((rest = after(name, "is")) || (rest = after(name, "signbit"))) {
        static const char *const all[] = { "nan", "inf", "finite", "normal", "ordered", "unordered", "lessgreater", "" };
        int which = 0;
        while (which < 8 && strcmp(rest, all[which])) which++;
        if (which < 8) {
            int twice = which >= 4 && which <= 6;
            uint32_t is[16];
            need_args(c, name, n, twice ? 2 : 1);
            const Type *t = floats(c, a, n, name);
            for (int i = 0; i < t->n; i++) {
                uint32_t x = OP2(CL_AND, a[0].r[i], word(c, 0x7FFFFFFF)), infinite = word(c, 0x7F800000);
                uint32_t y = twice ? OP2(CL_AND, a[1].r[i], word(c, 0x7FFFFFFF)) : 0;
                switch (which) {
                case 0: is[i] = OP2(CL_LT_U, infinite, x); break;
                case 1: is[i] = OP2(CL_EQ, x, infinite); break;
                case 2: is[i] = OP2(CL_LT_U, x, infinite); break;
                case 3: is[i] = OP2(CL_LT_U, OP2(CL_SUB, x, word(c, 0x00800000)), word(c, 0x7F000000)); break;
                case 4: is[i] = OP2(CL_LE_U, OP2(CL_MAX_U, x, y), infinite); break;
                case 5: is[i] = OP2(CL_LT_U, infinite, OP2(CL_MAX_U, x, y)); break;
                case 6: is[i] = OP2(CL_OR, OP2(CL_FLT, a[0].r[i], a[1].r[i]), OP2(CL_FLT, a[1].r[i], a[0].r[i])); break;
                default: is[i] = OP2(CL_SHR_U, a[0].r[i], word(c, 31));
                }
            }
            *out = tested(c, t, is);
            return 1;
        }
    }

    /* ---- Whole numbers ---- */
    static const char *const whole[] = {
        "abs", "clz", "popcount", "rotate", "mul_hi", "mad_hi", "mul24", "mad24", "add_sat", "sub_sat", "hadd", "rhadd", "abs_diff", "upsample",
    };
    enum { ABS, CLZ, POPCOUNT, ROTATE, MUL_HI, MAD_HI, MUL24, MAD24, ADD_SAT, SUB_SAT, HADD, RHADD, ABS_DIFF, UPSAMPLE, WHOLE };
    int which = 0;
    while (which < WHOLE && strcmp(name, whole[which])) which++;
    if (which == WHOLE) return 0;
    need_args(c, name, n, which <= POPCOUNT ? 1 : which == MAD_HI || which == MAD24 ? 3 : 2);
    const Type *t = which == UPSAMPLE ? a[0].type : alike(c, a, n, name);
    if (!is_whole(t)) fail(c, "%s needs whole numbers", name);
    const Type *s = single(t->kind), *back = t;
    int u = is_unsigned(t), wide = is_wide(t), bits = KNOWN[t->kind].size * 8;
    if ((which == ABS || which == ABS_DIFF) && !u) back = vector(c, t->kind + 1, t->n);
    if (which == UPSAMPLE) back = vector(c, t->kind + 2, t->n);
    if (wide && which != ABS && which != ABS_DIFF && which != ROTATE && which != MUL_HI && which != MAD_HI && which != HADD && which != RHADD && which != CLZ && which != POPCOUNT) {
        fail(c, "%s is not supported for long", name);
    }
    *out = value(c, back, t->n);
    for (int i = 0; i < t->n; i++) {
        uint32_t x = a[0].r[i], y = n > 1 ? a[1].r[i] : 0, r = 0;
        uint32_t zero = wide ? word_long(c, 0) : c->zero;
        switch (which) {
        case ABS: r = u ? x : extreme(c, x, operate(c, '-', zero, x, s), s, 1); r = narrow(c, r, back->kind); break;
        case ABS_DIFF: r = narrow(c, operate(c, '-', extreme(c, x, y, s, 1), extreme(c, x, y, s, 0), s), back->kind); break;
        case CLZ:
            if (wide) {
                uint32_t high = OP1(CL_CLZ, x + 1);
                r = pair(c, OP2(CL_ADD, high, one(c, CL_SEL, OP2(CL_EQ, x + 1, c->zero), OP1(CL_CLZ, x), c->zero)), c->zero);
            } else {
                r = bits == 32 ? OP1(CL_CLZ, x) : OP2(CL_SUB, OP1(CL_CLZ, OP1(bits == 8 ? CL_ZX8 : CL_ZX16, x)), word(c, 32 - (uint32_t)bits));
            }
            break;
        case POPCOUNT:
            if (wide) r = pair(c, OP2(CL_ADD, OP1(CL_POPCOUNT, x), OP1(CL_POPCOUNT, x + 1)), c->zero);
            else r = OP1(CL_POPCOUNT, bits == 32 ? x : OP1(bits == 8 ? CL_ZX8 : CL_ZX16, x));
            break;
        case ROTATE: {
            uint32_t by = OP2(CL_AND, y, word(c, (uint32_t)bits - 1)), other = OP2(CL_AND, OP2(CL_SUB, c->zero, by), word(c, (uint32_t)bits - 1));
            const Type *plain_ = single(u ? t->kind : t->kind + 1);
            uint32_t z = narrow(c, x, plain_->kind);
            r = narrow(c, operate(c, '|', shifted(c, 1, z, by, plain_), shifted(c, 0, z, other, plain_), plain_), t->kind);
            break;
        }
        case MUL_HI: case MAD_HI:
            if (wide) r = OP2(u ? CL_LMULHI_U : CL_LMULHI_S, x, y);
            else if (bits == 32) r = OP2(u ? CL_MULHI_U : CL_MULHI_S, x, y);
            else r = OP2(u ? CL_SHR_U : CL_SHR_S, OP2(CL_MUL, x, y), word(c, (uint32_t)bits));
            if (which == MAD_HI) r = operate(c, '+', r, a[2].r[i], s);
            break;
        case MUL24: case MAD24:
            r = OP2(CL_MUL, x, y);
            if (which == MAD24) r = OP2(CL_ADD, r, a[2].r[i]);
            break;
        case ADD_SAT: case SUB_SAT: {
            int adds = which == ADD_SAT;
            r = OP2(adds ? CL_ADD : CL_SUB, x, y);
            if (bits < 32) { r = saturated(c, r, single(T_INT), s); break; }
            if (u) { r = adds ? one(c, CL_SEL, OP2(CL_LT_U, r, x), word(c, UINT32_MAX), r) : one(c, CL_SEL, OP2(CL_LT_U, x, y), c->zero, r); break; }
            uint32_t over = adds ? OP2(CL_AND, OP2(CL_XOR, x, r), OP2(CL_XOR, y, r)) : OP2(CL_AND, OP2(CL_XOR, x, y), OP2(CL_XOR, x, r));
            r = one(c, CL_SEL, OP2(CL_LT_S, over, c->zero), OP2(CL_XOR, OP2(CL_SHR_S, x, word(c, 31)), word(c, INT32_MAX)), r);
            break;
        }
        case HADD: r = operate(c, '+', operate(c, '&', x, y, s), shifted(c, 0, operate(c, '^', x, y, s), c->one_, s), s); break;
        case RHADD: r = operate(c, '-', operate(c, '|', x, y, s), shifted(c, 0, operate(c, '^', x, y, s), c->one_, s), s); break;
        default:
            if (a[1].n != a[0].n) fail(c, "upsample has wrong arguments");
            if (bits == 32) r = pair(c, y, x);
            else r = narrow(c, OP2(CL_OR, OP2(CL_SHL, x, word(c, (uint32_t)bits)), narrow(c, y, bits == 8 ? T_UCHAR : T_USHORT)), back->kind);
        }
        out->r[i] = r;
    }
    return 1;
}

static void define_all(Compiler *c) {
    static const char *const all[][2] = {
        { "__OPENCL_VERSION__", "120" }, { "__OPENCL_C_VERSION__", "120" }, { "CL_VERSION_1_0", "100" },
        { "CL_VERSION_1_1", "110" }, { "CL_VERSION_1_2", "120" }, { "__ENDIAN_LITTLE__", "1" }, { "__delta__", "1" },
        { "cl_khr_global_int32_base_atomics", "1" }, { "cl_khr_global_int32_extended_atomics", "1" },
        { "cl_khr_local_int32_base_atomics", "1" }, { "cl_khr_local_int32_extended_atomics", "1" },
        { "cl_khr_byte_addressable_store", "1" }, { "NULL", "((void *)0)" }, { "true", "1" }, { "false", "0" },
        { "CLK_LOCAL_MEM_FENCE", "1" }, { "CLK_GLOBAL_MEM_FENCE", "2" },
        { "INFINITY", "(as_float(0x7F800000))" }, { "HUGE_VALF", "(as_float(0x7F800000))" }, { "NAN", "(as_float(0x7FC00000))" },
        { "MAXFLOAT", "0x1.fffffep127f" }, { "FLT_MAX", "0x1.fffffep127f" }, { "FLT_MIN", "0x1.0p-126f" },
        { "FLT_EPSILON", "0x1.0p-23f" }, { "FLT_DIG", "6" }, { "FLT_MANT_DIG", "24" }, { "FLT_MAX_EXP", "+128" },
        { "FLT_MIN_EXP", "-125" }, { "FLT_MAX_10_EXP", "+38" }, { "FLT_MIN_10_EXP", "-37" }, { "FLT_RADIX", "2" },
        { "CHAR_BIT", "8" }, { "SCHAR_MAX", "127" }, { "SCHAR_MIN", "(-128)" }, { "CHAR_MAX", "127" }, { "CHAR_MIN", "(-128)" },
        { "UCHAR_MAX", "255" }, { "SHRT_MAX", "32767" }, { "SHRT_MIN", "(-32768)" }, { "USHRT_MAX", "65535" },
        { "INT_MAX", "2147483647" }, { "INT_MIN", "(-2147483647-1)" }, { "UINT_MAX", "0xffffffffU" },
        { "LONG_MAX", "0x7fffffffffffffffL" }, { "LONG_MIN", "(-0x7fffffffffffffffL-1)" }, { "ULONG_MAX", "0xffffffffffffffffUL" },
        { "M_E", "2.7182818284590452f" }, { "M_LOG2E", "1.4426950408889634f" }, { "M_LOG10E", "0.43429448190325182f" },
        { "M_LN2", "0.69314718055994530f" }, { "M_LN10", "2.3025850929940456f" }, { "M_PI", "3.1415926535897932f" },
        { "M_PI_2", "1.5707963267948966f" }, { "M_PI_4", "0.78539816339744830f" }, { "M_1_PI", "0.31830988618379067f" },
        { "M_2_PI", "0.63661977236758134f" }, { "M_2_SQRTPI", "1.1283791670955125f" }, { "M_SQRT2", "1.4142135623730950f" },
        { "M_SQRT1_2", "0.70710678118654752f" },
    };
    for (size_t i = 0; i < sizeof all / sizeof all[0]; i++) {
        define_text(c, all[i][0], all[i][1]);
        if (all[i][0][0] != 'M' || all[i][0][1] != '_') continue;
        char *f = take(c, strlen(all[i][0]) + 3);
        strcat(strcpy(f, all[i][0]), "_F");
        define_text(c, f, all[i][1]);
    }
}
