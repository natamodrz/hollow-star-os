/* Minimal Itanium C++ ABI runtime for Hollow Star OS (LGPL-2.1-or-later). */
#include <locale.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>

typedef void (*init_fn_t)(void);

extern init_fn_t __init_array_start[] __attribute__((weak));
extern init_fn_t __init_array_end[] __attribute__((weak));

void __delta_run_init_array(void) {
    if (!__init_array_start || !__init_array_end) return;
    for (init_fn_t *fn = __init_array_start; fn < __init_array_end; fn++) {
        if (*fn) (*fn)();
    }
}

void *__dso_handle = (void *)&__dso_handle;

#define MAX_CXA_ATEXIT 128

struct cxa_entry {
    void (*func)(void *);
    void *arg;
    void *dso;
};

static struct cxa_entry cxa_entries[MAX_CXA_ATEXIT];
static int cxa_count = 0;

int __cxa_atexit(void (*func)(void *), void *arg, void *dso) {
    if (!func) return 0;
    int idx = __atomic_fetch_add(&cxa_count, 1, __ATOMIC_ACQ_REL);
    if (idx >= MAX_CXA_ATEXIT) {
        __atomic_store_n(&cxa_count, MAX_CXA_ATEXIT, __ATOMIC_RELEASE);
        return -1;
    }
    cxa_entries[idx].func = func;
    cxa_entries[idx].arg = arg;
    cxa_entries[idx].dso = dso;
    return 0;
}

void __cxa_finalize(void *dso) {
    int n = __atomic_load_n(&cxa_count, __ATOMIC_ACQUIRE);
    if (n > MAX_CXA_ATEXIT) n = MAX_CXA_ATEXIT;
    for (int i = n - 1; i >= 0; i--) {
        if (cxa_entries[i].func && (!dso || cxa_entries[i].dso == dso)) {
            void (*fn)(void *) = cxa_entries[i].func;
            void *arg = cxa_entries[i].arg;
            cxa_entries[i].func = 0;
            fn(arg);
        }
    }
}

/* Thread-safe function-local static initialization guards (Itanium C++ ABI).
 * Byte 0 = 1 once initialized; byte 1 = 1 while initialization is in progress. */
int __cxa_guard_acquire(uint64_t *guard) {
    uint8_t *done = (uint8_t *)guard;
    uint8_t *busy = done + 1;
    if (__atomic_load_n(done, __ATOMIC_ACQUIRE) != 0) return 0;
    for (;;) {
        uint8_t expected = 0;
        if (__atomic_compare_exchange_n(busy, &expected, 1, 0, __ATOMIC_ACQ_REL, __ATOMIC_RELAXED)) {
            if (__atomic_load_n(done, __ATOMIC_ACQUIRE) != 0) {
                __atomic_store_n(busy, 0, __ATOMIC_RELEASE);
                return 0;
            }
            return 1;
        }
        while (__atomic_load_n(busy, __ATOMIC_RELAXED) != 0) {
            __builtin_ia32_pause();
        }
        if (__atomic_load_n(done, __ATOMIC_ACQUIRE) != 0) return 0;
    }
}

void __cxa_guard_release(uint64_t *guard) {
    uint8_t *done = (uint8_t *)guard;
    uint8_t *busy = done + 1;
    __atomic_store_n(done, 1, __ATOMIC_RELEASE);
    __atomic_store_n(busy, 0, __ATOMIC_RELEASE);
}

void __cxa_guard_abort(uint64_t *guard) {
    uint8_t *busy = ((uint8_t *)guard) + 1;
    __atomic_store_n(busy, 0, __ATOMIC_RELEASE);
}

void __cxa_pure_virtual(void) { abort(); }
void __cxa_deleted_virtual(void) { abort(); }

void *aligned_alloc(size_t alignment, size_t size) {
    (void)alignment;
    return malloc(size ? size : 1);
}

/* Minimal C-locale & wide-char functions needed by C++ standard library headers. */
static struct lconv c_lconv = {
    ".", "", "", "", "", "", "", "", "", "",
    127, 127, 127, 127, 127, 127, 127, 127,
    127, 127, 127, 127, 127, 127
};

char *setlocale(int category, const char *locale) {
    (void)category;
    if (!locale || locale[0] == '\0' || strcmp(locale, "C") == 0 || strcmp(locale, "POSIX") == 0) {
        return (char *)"C";
    }
    return 0;
}

struct lconv *localeconv(void) { return &c_lconv; }

size_t wcslen(const wchar_t *s) {
    size_t n = 0;
    while (s[n]) n++;
    return n;
}

int wmemcmp(const wchar_t *a, const wchar_t *b, size_t n) {
    for (size_t i = 0; i < n; i++) {
        if (a[i] != b[i]) return a[i] < b[i] ? -1 : 1;
    }
    return 0;
}

wchar_t *wmemcpy(wchar_t *dst, const wchar_t *src, size_t n) {
    return (wchar_t *)memcpy(dst, src, n * sizeof(wchar_t));
}

wchar_t *wmemmove(wchar_t *dst, const wchar_t *src, size_t n) {
    return (wchar_t *)memmove(dst, src, n * sizeof(wchar_t));
}

wchar_t *wmemset(wchar_t *dst, wchar_t c, size_t n) {
    for (size_t i = 0; i < n; i++) dst[i] = c;
    return dst;
}

wchar_t *wmemchr(const wchar_t *s, wchar_t c, size_t n) {
    for (size_t i = 0; i < n; i++) {
        if (s[i] == c) return (wchar_t *)(s + i);
    }
    return 0;
}

wchar_t *wcschr(const wchar_t *s, wchar_t c) {
    for (;; s++) {
        if (*s == c) return (wchar_t *)s;
        if (*s == 0) return 0;
    }
}

wchar_t *wcsrchr(const wchar_t *s, wchar_t c) {
    const wchar_t *last = 0;
    for (;; s++) {
        if (*s == c) last = s;
        if (*s == 0) return (wchar_t *)last;
    }
}

wchar_t *wcspbrk(const wchar_t *s, const wchar_t *accept) {
    for (; *s; s++) {
        for (const wchar_t *a = accept; *a; a++) {
            if (*s == *a) return (wchar_t *)s;
        }
    }
    return 0;
}

wchar_t *wcsstr(const wchar_t *h, const wchar_t *n) {
    if (!*n) return (wchar_t *)h;
    size_t len = wcslen(n);
    for (; *h; h++) {
        if (*h == *n && wmemcmp(h, n, len) == 0) return (wchar_t *)h;
    }
    return 0;
}

int mbsinit(const mbstate_t *ps) { return !ps || ps->__count == 0; }

size_t mbrlen(const char *s, size_t n, mbstate_t *ps) {
    return mbrtowc(0, s, n, ps);
}

size_t mbrtowc(wchar_t *pwc, const char *s, size_t n, mbstate_t *ps) {
    (void)ps;
    if (!s) return 0;
    if (n == 0) return (size_t)-2;
    unsigned char c = (unsigned char)s[0];
    if (pwc) *pwc = (wchar_t)c;
    return c == 0 ? 0 : 1;
}

size_t wcrtomb(char *s, wchar_t wc, mbstate_t *ps) {
    (void)ps;
    if (!s) return 1;
    if (wc < 0 || wc > 255) return (size_t)-1;
    *s = (char)wc;
    return 1;
}

size_t mbsrtowcs(wchar_t *dst, const char **src, size_t len, mbstate_t *ps) {
    (void)ps;
    const char *s = *src;
    size_t n = 0;
    while (!dst || n < len) {
        unsigned char c = (unsigned char)*s;
        if (dst) dst[n] = (wchar_t)c;
        if (c == 0) { *src = 0; return n; }
        s++;
        n++;
    }
    *src = s;
    return n;
}

size_t wcsrtombs(char *dst, const wchar_t **src, size_t len, mbstate_t *ps) {
    (void)ps;
    const wchar_t *s = *src;
    size_t n = 0;
    while (!dst || n < len) {
        wchar_t wc = *s;
        if (wc < 0 || wc > 255) return (size_t)-1;
        if (dst) dst[n] = (char)wc;
        if (wc == 0) { *src = 0; return n; }
        s++;
        n++;
    }
    *src = s;
    return n;
}

wint_t btowc(int c) { return (c >= 0 && c <= 127) ? (wint_t)c : WEOF; }
int wctob(wint_t c) { return c <= 127 ? (int)c : -1; }

div_t div(int n, int d) { div_t r = { n / d, n % d }; return r; }
ldiv_t ldiv(long n, long d) { ldiv_t r = { n / d, n % d }; return r; }
lldiv_t lldiv(long long n, long long d) { lldiv_t r = { n / d, n % d }; return r; }

size_t mbsnrtowcs(wchar_t *dst, const char **src, size_t nms, size_t len, mbstate_t *ps) {
    (void)ps;
    const char *s = *src;
    size_t n = 0;
    while (n < nms && (!dst || n < len)) {
        unsigned char c = (unsigned char)*s;
        if (dst) dst[n] = (wchar_t)c;
        if (c == 0) { *src = 0; return n; }
        s++;
        n++;
    }
    *src = s;
    return n;
}

size_t wcsnrtombs(char *dst, const wchar_t **src, size_t nwc, size_t len, mbstate_t *ps) {
    (void)ps;
    const wchar_t *s = *src;
    size_t n = 0;
    while (n < nwc && (!dst || n < len)) {
        wchar_t wc = *s;
        if (wc < 0 || wc > 255) return (size_t)-1;
        if (dst) dst[n] = (char)wc;
        if (wc == 0) { *src = 0; return n; }
        s++;
        n++;
    }
    *src = s;
    return n;
}

int mbtowc(wchar_t *pwc, const char *s, size_t n) {
    if (!s) return 0;
    if (n == 0) return -1;
    unsigned char c = (unsigned char)*s;
    if (pwc) *pwc = (wchar_t)c;
    return c == 0 ? 0 : 1;
}

int wctomb(char *s, wchar_t wc) {
    if (!s) return 0;
    if (wc < 0 || wc > 255) return -1;
    *s = (char)wc;
    return 1;
}

int mblen(const char *s, size_t n) {
    if (!s) return 0;
    if (n == 0) return -1;
    return *s == 0 ? 0 : 1;
}

size_t mbstowcs(wchar_t *dst, const char *src, size_t len) {
    const char *p = src;
    return mbsrtowcs(dst, &p, len, 0);
}

size_t wcstombs(char *dst, const wchar_t *src, size_t len) {
    const wchar_t *p = src;
    return wcsrtombs(dst, &p, len, 0);
}

wint_t fgetwc(FILE *fp) {
    int c = fgetc(fp);
    return c == EOF ? WEOF : (wint_t)(unsigned char)c;
}

wint_t getwc(FILE *fp) { return fgetwc(fp); }

wint_t ungetwc(wint_t c, FILE *fp) {
    if (c == WEOF) return WEOF;
    int r = ungetc((int)(unsigned char)c, fp);
    return r == EOF ? WEOF : c;
}

wint_t fputwc(wchar_t c, FILE *fp) {
    int r = fputc((int)(unsigned char)c, fp);
    return r == EOF ? WEOF : (wint_t)c;
}

wint_t putwc(wchar_t c, FILE *fp) { return fputwc(c, fp); }

int wcscmp(const wchar_t *a, const wchar_t *b) {
    while (*a && *a == *b) { a++; b++; }
    return *a < *b ? -1 : (*a > *b ? 1 : 0);
}

int wcscoll(const wchar_t *a, const wchar_t *b) { return wcscmp(a, b); }

size_t wcsxfrm(wchar_t *dst, const wchar_t *src, size_t n) {
    size_t len = wcslen(src);
    if (dst && n > 0) {
        size_t c = len < n - 1 ? len : n - 1;
        wmemcpy(dst, src, c);
        dst[c] = 0;
    }
    return len;
}

static size_t wcs_to_ascii(const wchar_t *s, char *buf, size_t cap) {
    size_t i = 0;
    while (i + 1 < cap && s[i] && s[i] >= 0 && s[i] < 128) {
        buf[i] = (char)s[i];
        i++;
    }
    buf[i] = 0;
    return i;
}

long wcstol(const wchar_t *s, wchar_t **end, int base) {
    char buf[128], *e = 0;
    wcs_to_ascii(s, buf, sizeof buf);
    long v = strtol(buf, &e, base);
    if (end) *end = (wchar_t *)(s + (e - buf));
    return v;
}

unsigned long wcstoul(const wchar_t *s, wchar_t **end, int base) {
    char buf[128], *e = 0;
    wcs_to_ascii(s, buf, sizeof buf);
    unsigned long v = strtoul(buf, &e, base);
    if (end) *end = (wchar_t *)(s + (e - buf));
    return v;
}

long long wcstoll(const wchar_t *s, wchar_t **end, int base) {
    char buf[128], *e = 0;
    wcs_to_ascii(s, buf, sizeof buf);
    long long v = strtoll(buf, &e, base);
    if (end) *end = (wchar_t *)(s + (e - buf));
    return v;
}

unsigned long long wcstoull(const wchar_t *s, wchar_t **end, int base) {
    char buf[128], *e = 0;
    wcs_to_ascii(s, buf, sizeof buf);
    unsigned long long v = strtoull(buf, &e, base);
    if (end) *end = (wchar_t *)(s + (e - buf));
    return v;
}

double wcstod(const wchar_t *s, wchar_t **end) {
    char buf[128], *e = 0;
    wcs_to_ascii(s, buf, sizeof buf);
    double v = strtod(buf, &e);
    if (end) *end = (wchar_t *)(s + (e - buf));
    return v;
}

float wcstof(const wchar_t *s, wchar_t **end) { return (float)wcstod(s, end); }
long double wcstold(const wchar_t *s, wchar_t **end) { return (long double)wcstod(s, end); }

int swprintf(wchar_t *dst, size_t n, const wchar_t *fmt, ...) {
    char fbuf[128], out[256];
    wcs_to_ascii(fmt, fbuf, sizeof fbuf);
    va_list ap;
    va_start(ap, fmt);
    int r = vsnprintf(out, sizeof out, fbuf, ap);
    va_end(ap);
    if (r < 0 || (size_t)r >= n) {
        if (n > 0) dst[0] = 0;
        return -1;
    }
    for (int i = 0; i <= r; i++) dst[i] = (wchar_t)(unsigned char)out[i];
    return r;
}

int strerror_r(int code, char *buf, size_t buflen) {
    const char *msg = strerror(code);
    if (!msg) msg = "error";
    if (buf && buflen > 0) {
        size_t len = strlen(msg);
        if (len >= buflen) len = buflen - 1;
        memcpy(buf, msg, len);
        buf[len] = 0;
    }
    return 0;
}
