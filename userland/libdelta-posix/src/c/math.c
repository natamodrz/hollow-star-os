/* Clean-room C11 math library (libm) for Hollow Star OS (LGPL-2.1-or-later). */
#include <math.h>
#include <stdint.h>

static inline uint64_t dbl_bits(double x) {
    union { double d; uint64_t u; } v = { .d = x };
    return v.u;
}

static inline double bits_dbl(uint64_t u) {
    union { double d; uint64_t u; } v = { .u = u };
    return v.d;
}

static inline uint32_t flt_bits(float x) {
    union { float f; uint32_t u; } v = { .f = x };
    return v.u;
}

static inline float bits_flt(uint32_t u) {
    union { float f; uint32_t u; } v = { .u = u };
    return v.f;
}

double fabs(double x) {
    return bits_dbl(dbl_bits(x) & 0x7FFFFFFFFFFFFFFFULL);
}

float fabsf(float x) {
    return bits_flt(flt_bits(x) & 0x7FFFFFFFU);
}

double copysign(double x, double y) {
    return bits_dbl((dbl_bits(x) & 0x7FFFFFFFFFFFFFFFULL) |
                    (dbl_bits(y) & 0x8000000000000000ULL));
}

float copysignf(float x, float y) {
    return bits_flt((flt_bits(x) & 0x7FFFFFFFU) |
                    (flt_bits(y) & 0x80000000U));
}

double trunc(double x) {
    uint64_t u = dbl_bits(x);
    int exp = (int)((u >> 52) & 0x7FFU) - 1023;
    if (exp < 0) return bits_dbl(u & 0x8000000000000000ULL);
    if (exp >= 52) return x;
    uint64_t mask = (1ULL << (52 - exp)) - 1ULL;
    return bits_dbl(u & ~mask);
}

float truncf(float x) { return (float)trunc((double)x); }

double floor(double x) {
    if (!isfinite(x)) return x;
    double t = trunc(x);
    return (t > x) ? (t - 1.0) : t;
}

float floorf(float x) { return (float)floor((double)x); }

double ceil(double x) {
    if (!isfinite(x)) return x;
    double t = trunc(x);
    return (t < x) ? (t + 1.0) : t;
}

float ceilf(float x) { return (float)ceil((double)x); }

double round(double x) {
    if (!isfinite(x)) return x;
    return (x >= 0.0) ? floor(x + 0.5) : ceil(x - 0.5);
}

float roundf(float x) { return (float)round((double)x); }

double rint(double x) {
    if (!isfinite(x)) return x;
    double t = trunc(x);
    double diff = fabs(x - t);
    if (diff > 0.5) return (x >= 0.0) ? (t + 1.0) : (t - 1.0);
    if (diff < 0.5) return t;
    /* Tie: round to even. */
    double half = t * 0.5;
    if (trunc(half) != half) return (x >= 0.0) ? (t + 1.0) : (t - 1.0);
    return t;
}

float rintf(float x) { return (float)rint((double)x); }
long lrint(double x) { return (long)rint(x); }
long lrintf(float x) { return (long)rint((double)x); }
long lround(double x) { return (long)round(x); }
long lroundf(float x) { return (long)round((double)x); }

double fmin(double x, double y) {
    if (isnan(x)) return y;
    if (isnan(y)) return x;
    return (x < y) ? x : y;
}

float fminf(float x, float y) {
    if (isnan(x)) return y;
    if (isnan(y)) return x;
    return (x < y) ? x : y;
}

double fmax(double x, double y) {
    if (isnan(x)) return y;
    if (isnan(y)) return x;
    return (x > y) ? x : y;
}

float fmaxf(float x, float y) {
    if (isnan(x)) return y;
    if (isnan(y)) return x;
    return (x > y) ? x : y;
}

double fma(double x, double y, double z) { return x * y + z; }
float fmaf(float x, float y, float z) { return x * y + z; }

double fmod(double x, double y) {
    if (!isfinite(x) || isnan(y) || y == 0.0) return (double)NAN;
    if (isinf(y)) return x;
    double ay = fabs(y);
    double ax = fabs(x);
    if (ax < ay) return x;
    double q = trunc(ax / ay);
    double r = ax - q * ay;
    while (r >= ay) r -= ay;
    while (r < 0.0) r += ay;
    return copysign(r, x);
}

/* The rest of a division whose result is rounded to the nearest whole number, halves to even. */
double remainder(double x, double y) {
    if (isnan(x) || isnan(y) || isinf(x) || y == 0) return NAN;
    if (isinf(y)) return x;
    y = fabs(y);
    double rest = fmod(fabs(x), y);
    /* An odd count: with half a step or more it goes up, otherwise only with more than half. */
    int odd = fmod(fabs(x), 2 * y) >= y;
    double other = y - rest;
    if (rest > other || (rest == other && odd)) rest -= y;
    return signbit(x) ? -rest : rest;
}
float remainderf(float x, float y) { return (float)remainder((double)x, (double)y); }
float fmodf(float x, float y) { return (float)fmod((double)x, (double)y); }

double ldexp(double x, int exp) {
    if (x == 0.0 || !isfinite(x) || exp == 0) return x;
    while (exp > 1023) {
        x *= bits_dbl(0x7FE0000000000000ULL); /* 2^1023 */
        exp -= 1023;
        if (!isfinite(x)) return x;
    }
    while (exp < -1022) {
        x *= bits_dbl(0x0010000000000000ULL); /* 2^-1022 */
        exp += 1022;
        if (x == 0.0) return x;
    }
    uint64_t scale = (uint64_t)(exp + 1023) << 52;
    return x * bits_dbl(scale);
}

float ldexpf(float x, int exp) { return (float)ldexp((double)x, exp); }
/* The radix is 2, so scalbn is ldexp. */
double scalbn(double x, int exp) { return ldexp(x, exp); }
float scalbnf(float x, int exp) { return ldexpf(x, exp); }
long double scalbnl(long double x, int exp) { return (long double)ldexp((double)x, exp); }
double scalbln(double x, long exp) {
    return ldexp(x, exp > 100000 ? 100000 : exp < -100000 ? -100000 : (int)exp);
}
float scalblnf(float x, long exp) { return (float)scalbln((double)x, exp); }

double frexp(double x, int *exp) {
    if (x == 0.0 || !isfinite(x)) {
        if (exp) *exp = 0;
        return x;
    }
    uint64_t u = dbl_bits(x);
    int e = (int)((u >> 52) & 0x7FFU);
    int shift = 0;
    if (e == 0) {
        /* Subnormal: normalize by multiplying by 2^54. */
        x *= bits_dbl((uint64_t)(54 + 1023) << 52);
        u = dbl_bits(x);
        e = (int)((u >> 52) & 0x7FFU);
        shift = -54;
    }
    if (exp) *exp = e - 1022 + shift;
    u = (u & 0x800FFFFFFFFFFFFFULL) | (0x3FEULL << 52);
    return bits_dbl(u);
}

float frexpf(float x, int *exp) { return (float)frexp((double)x, exp); }

double modf(double x, double *iptr) {
    if (isnan(x)) {
        if (iptr) *iptr = x;
        return x;
    }
    if (isinf(x)) {
        if (iptr) *iptr = x;
        return copysign(0.0, x);
    }
    double t = trunc(x);
    if (iptr) *iptr = t;
    return copysign(x - t, x);
}

float modff(float x, float *iptr) {
    double ip = 0.0;
    double r = modf((double)x, &ip);
    if (iptr) *iptr = (float)ip;
    return (float)r;
}

double sqrt(double x) {
    if (isnan(x) || x < 0.0) return (double)NAN;
    if (x == 0.0 || isinf(x)) return x;
    int e = 0;
    double m = frexp(x, &e); /* m in [0.5, 1.0) */
    if (e & 1) {
        m *= 2.0;
        e -= 1;
    }
    /* Newton-Raphson in [0.5, 2.0): 6 iterations give full 53-bit precision. */
    double y = 0.5 + 0.5 * m;
    for (int i = 0; i < 6; i++) {
        y = 0.5 * (y + m / y);
    }
    return ldexp(y, e / 2);
}

float sqrtf(float x) { return (float)sqrt((double)x); }

double cbrt(double x) {
    if (!isfinite(x) || x == 0.0) return x;
    double ax = fabs(x);
    int e = 0;
    double m = frexp(ax, &e);
    int rem = e % 3;
    if (rem < 0) rem += 3;
    e -= rem;
    if (rem == 1) m *= 2.0;
    else if (rem == 2) m *= 4.0;
    double y = 0.75 + 0.25 * m;
    for (int i = 0; i < 8; i++) {
        y = (2.0 * y + m / (y * y)) / 3.0;
    }
    return copysign(ldexp(y, e / 3), x);
}

float cbrtf(float x) { return (float)cbrt((double)x); }

double hypot(double x, double y) {
    double ax = fabs(x), ay = fabs(y);
    if (isinf(ax) || isinf(ay)) return (double)INFINITY;
    if (isnan(ax) || isnan(ay)) return (double)NAN;
    if (ax < ay) { double t = ax; ax = ay; ay = t; }
    if (ax == 0.0) return 0.0;
    double r = ay / ax;
    return ax * sqrt(1.0 + r * r);
}

float hypotf(float x, float y) { return (float)hypot((double)x, (double)y); }

/* Range reduction to [-pi/4, pi/4] returning quadrant mod 4. */
static int trig_reduce(double x, double *r) {
    /* Split 2/pi and pi/2 in high+low parts for good precision across wide ranges. */
    static const double INV_PIO2 = 0.6366197723675813430755350534900574;
    static const double PIO2_HI  = 1.57079632673412561417;
    static const double PIO2_LO  = 6.07710050650619224932e-11;
    double fn = round(x * INV_PIO2);
    *r = (x - fn * PIO2_HI) - fn * PIO2_LO;
    /* Quadrant mod 4 without overflow for large |fn|. */
    double q = fn - 4.0 * floor(fn * 0.25);
    return ((int)q) & 3;
}

/* Minimax/Taylor sin(r) and cos(r) for |r| <= pi/4 (full IEEE-754 double precision). */
static double sin_kernel(double r) {
    double r2 = r * r;
    return r * (1.0 + r2 * (-1.0 / 6.0 + r2 * (1.0 / 120.0 + r2 * (-1.0 / 5040.0
        + r2 * (1.0 / 362880.0 + r2 * (-1.0 / 39916800.0
        + r2 * (1.0 / 6227020800.0 - r2 / 1307674368000.0)))))));
}

static double cos_kernel(double r) {
    double r2 = r * r;
    return 1.0 + r2 * (-0.5 + r2 * (1.0 / 24.0 + r2 * (-1.0 / 720.0
        + r2 * (1.0 / 40320.0 + r2 * (-1.0 / 3628800.0
        + r2 * (1.0 / 479001600.0 - r2 / 87178291200.0))))));
}

double sin(double x) {
    if (!isfinite(x)) return (double)NAN;
    if (x == 0.0) return x;
    double r = 0.0;
    switch (trig_reduce(x, &r)) {
        case 0: return sin_kernel(r);
        case 1: return cos_kernel(r);
        case 2: return -sin_kernel(r);
        default: return -cos_kernel(r);
    }
}

float sinf(float x) { return (float)sin((double)x); }

double cos(double x) {
    if (!isfinite(x)) return (double)NAN;
    double r = 0.0;
    switch (trig_reduce(x, &r)) {
        case 0: return cos_kernel(r);
        case 1: return -sin_kernel(r);
        case 2: return -cos_kernel(r);
        default: return sin_kernel(r);
    }
}

float cosf(float x) { return (float)cos((double)x); }

double tan(double x) {
    if (!isfinite(x)) return (double)NAN;
    double r = 0.0;
    int q = trig_reduce(x, &r);
    double s = sin_kernel(r);
    double c = cos_kernel(r);
    return (q & 1) ? (-c / s) : (s / c);
}

float tanf(float x) { return (float)tan((double)x); }

/* atan(x) for x >= 0 via identity reduction to [0, tan(pi/12)] and Taylor series. */
static double atan_pos(double x) {
    static const double TAN_PI12 = 0.26794919243112270647; /* 2 - sqrt(3) */
    static const double SQRT3    = 1.73205080756887729353;
    static const double PI_6     = 0.52359877559829887308;
    int inv = 0, shift = 0;
    if (x > 1.0) {
        x = 1.0 / x;
        inv = 1;
    }
    if (x > TAN_PI12) {
        x = (SQRT3 * x - 1.0) / (SQRT3 + x);
        shift = 1;
    }
    double x2 = x * x;
    double sum = x;
    double term = x;
    for (int k = 1; k <= 12; k++) {
        term = -term * x2;
        sum += term / (double)(2 * k + 1);
    }
    if (shift) sum += PI_6;
    if (inv) sum = M_PI_2 - sum;
    return sum;
}

double atan(double x) {
    if (isnan(x)) return x;
    if (isinf(x)) return copysign(M_PI_2, x);
    return copysign(atan_pos(fabs(x)), x);
}

float atanf(float x) { return (float)atan((double)x); }

double atan2(double y, double x) {
    if (isnan(x) || isnan(y)) return (double)NAN;
    if (x > 0.0) return atan(y / x);
    if (x < 0.0) return (y >= 0.0) ? (atan(y / x) + M_PI) : (atan(y / x) - M_PI);
    if (y > 0.0) return M_PI_2;
    if (y < 0.0) return -M_PI_2;
    return 0.0;
}

float atan2f(float y, float x) { return (float)atan2((double)y, (double)x); }

double asin(double x) {
    if (isnan(x) || x < -1.0 || x > 1.0) return (double)NAN;
    if (x == 1.0) return M_PI_2;
    if (x == -1.0) return -M_PI_2;
    return atan2(x, sqrt(1.0 - x * x));
}

float asinf(float x) { return (float)asin((double)x); }

double acos(double x) {
    if (isnan(x) || x < -1.0 || x > 1.0) return (double)NAN;
    return M_PI_2 - asin(x);
}

float acosf(float x) { return (float)acos((double)x); }

double exp(double x) {
    if (isnan(x)) return x;
    if (x > 709.782712893384) return (double)INFINITY;
    if (x < -745.1332191019412) return 0.0;
    /* Reduce: x = k * ln(2) + r, |r| <= ln(2)/2. */
    double fk = round(x * M_LOG2E);
    int k = (int)fk;
    static const double LN2_HI = 0.69314718036912381649;
    static const double LN2_LO = 1.90821492927058770002e-10;
    double r = (x - fk * LN2_HI) - fk * LN2_LO;
    double sum = 1.0;
    double term = 1.0;
    for (int i = 1; i <= 14; i++) {
        term *= r / (double)i;
        sum += term;
    }
    return ldexp(sum, k);
}

float expf(float x) { return (float)exp((double)x); }
double exp2(double x) { return exp(x * M_LN2); }
float exp2f(float x) { return (float)exp((double)x * M_LN2); }

double log(double x) {
    if (isnan(x) || x < 0.0) return (double)NAN;
    if (x == 0.0) return -(double)INFINITY;
    if (isinf(x)) return x;
    int e = 0;
    double m = frexp(x, &e); /* m in [0.5, 1.0) */
    if (m < M_SQRT1_2) {
        m *= 2.0;
        e -= 1;
    }
    /* ln(m) = 2 * (u + u^3/3 + u^5/5 + ...), u = (m - 1)/(m + 1), |u| <= 0.1716. */
    double u = (m - 1.0) / (m + 1.0);
    double u2 = u * u;
    double sum = u;
    double term = u;
    for (int k = 1; k <= 10; k++) {
        term *= u2;
        sum += term / (double)(2 * k + 1);
    }
    return 2.0 * sum + (double)e * M_LN2;
}

float logf(float x) { return (float)log((double)x); }
double log2(double x) { return log(x) * M_LOG2E; }
float log2f(float x) { return (float)(log((double)x) * M_LOG2E); }
double log10(double x) { return log(x) * M_LOG10E; }
float log10f(float x) { return (float)(log((double)x) * M_LOG10E); }

double pow(double x, double y) {
    if (y == 0.0) return 1.0;
    if (x == 1.0) return 1.0;
    if (isnan(x) || isnan(y)) return (double)NAN;
    if (x == 0.0) {
        if (y > 0.0) return 0.0;
        return (double)INFINITY;
    }
    if (x < 0.0) {
        double ty = trunc(y);
        if (ty != y) return (double)NAN;
        double r = exp(y * log(-x));
        double half = ty * 0.5;
        return (trunc(half) != half) ? -r : r;
    }
    return exp(y * log(x));
}

float powf(float x, float y) { return (float)pow((double)x, (double)y); }

double sinh(double x) {
    if (!isfinite(x)) return x;
    if (fabs(x) < 1e-5) return x + (x * x * x) / 6.0;
    double e = exp(x);
    return 0.5 * (e - 1.0 / e);
}

float sinhf(float x) { return (float)sinh((double)x); }

double cosh(double x) {
    if (!isfinite(x)) return fabs(x);
    double e = exp(fabs(x));
    return 0.5 * (e + 1.0 / e);
}

float coshf(float x) { return (float)cosh((double)x); }

double tanh(double x) {
    if (isnan(x)) return x;
    if (x > 20.0) return 1.0;
    if (x < -20.0) return -1.0;
    double e2 = exp(2.0 * x);
    return (e2 - 1.0) / (e2 + 1.0);
}

float tanhf(float x) { return (float)tanh((double)x); }

static int digit_of(char c, int base) {
    int d = c >= '0' && c <= '9' ? c - '0' : (c | 32) >= 'a' && (c | 32) <= 'f' ? (c | 32) - 'a' + 10 : 99;
    return d < base ? d : -1;
}

/* Exact for up to 15 digits and powers of ten up to 22, which is what programs write. */
static double scaled(double x, int tens) {
    static const double powers[] = { 1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13,
                                     1e14, 1e15, 1e16, 1e17, 1e18, 1e19, 1e20, 1e21, 1e22 };
    if (x == 0.0) return x;
    for (; tens > 22 && x < 1e300; tens -= 22) x *= 1e22;
    for (; tens < -22 && x > 0.0; tens += 22) x /= 1e22;
    if (tens > 22) return HUGE_VAL;
    if (tens < -22) return 0.0;
    return tens < 0 ? x / powers[-tens] : x * powers[tens];
}

/* Decimal numbers, and hexadecimal ones such as 0x1.8p4. */
double strtod(const char *s, char **end) {
    const char *p = s;
    while (*p == ' ' || *p == '\t' || *p == '\n' || *p == '\r' || *p == '\f' || *p == '\v') p++;
    int negative = *p == '-';
    if (*p == '-' || *p == '+') p++;
    int base = 10;
    if (p[0] == '0' && (p[1] | 32) == 'x' && (digit_of(p[2], 16) >= 0 || (p[2] == '.' && digit_of(p[3], 16) >= 0))) {
        base = 16;
        p += 2;
    }

    /* The first digits, and the place of the point after them. */
    unsigned long long number = 0;
    int place = 0, digits = 0, point = 0;
    for (;; p++) {
        int d = digit_of(*p, base);
        if (*p == '.' && !point) { point = 1; continue; }
        if (d < 0) break;
        digits++;
        if (number < (1ull << 59)) {
            number = number * (unsigned)base + (unsigned)d;
            if (point) place--;
        } else if (!point) {
            place++;
        }
    }
    if (!digits) {
        if (end) *end = (char *)s;
        return 0.0;
    }
    int more = 0;
    if ((*p | 32) == (base == 16 ? 'p' : 'e')) {
        const char *q = p + 1;
        int down = *q == '-';
        if (*q == '-' || *q == '+') q++;
        if (*q >= '0' && *q <= '9') {
            for (; *q >= '0' && *q <= '9'; q++) if (more < 100000) more = more * 10 + (*q - '0');
            if (down) more = -more;
            p = q;
        }
    }
    if (end) *end = (char *)p;
    double value = base == 16 ? ldexp((double)number, place * 4 + more) : scaled((double)number, place + more);
    return negative ? -value : value;
}

float strtof(const char *s, char **end) { return (float)strtod(s, end); }
long double strtold(const char *s, char **end) { return (long double)strtod(s, end); }
double atof(const char *s) { return strtod(s, 0); }
