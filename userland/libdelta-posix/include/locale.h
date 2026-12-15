/* Minimal locale.h (C locale) for Hollow Star OS (LGPL-2.1-or-later). */
#ifndef _DELTA_LOCALE_H
#define _DELTA_LOCALE_H

#include <ctype.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <wctype.h>

#ifdef __cplusplus
extern "C" {
#endif

#define LC_CTYPE    0
#define LC_NUMERIC  1
#define LC_TIME     2
#define LC_COLLATE  3
#define LC_MONETARY 4
#define LC_MESSAGES 5
#define LC_ALL      6

#define LC_CTYPE_MASK    (1 << 0)
#define LC_NUMERIC_MASK  (1 << 1)
#define LC_TIME_MASK     (1 << 2)
#define LC_COLLATE_MASK  (1 << 3)
#define LC_MONETARY_MASK (1 << 4)
#define LC_MESSAGES_MASK (1 << 5)
#define LC_ALL_MASK      0x3F

typedef void *locale_t;
#define LC_GLOBAL_LOCALE ((locale_t)-1)

static inline locale_t newlocale(int mask, const char *locale, locale_t base) {
    (void)mask; (void)locale; (void)base;
    return (locale_t)1;
}
static inline void freelocale(locale_t loc) { (void)loc; }
static inline locale_t uselocale(locale_t loc) { (void)loc; return (locale_t)1; }

static inline long long strtoll_l(const char *s, char **e, int b, locale_t l) { (void)l; return strtoll(s, e, b); }
static inline unsigned long long strtoull_l(const char *s, char **e, int b, locale_t l) { (void)l; return strtoull(s, e, b); }
static inline float strtof_l(const char *s, char **e, locale_t l) { (void)l; return strtof(s, e); }
static inline double strtod_l(const char *s, char **e, locale_t l) { (void)l; return strtod(s, e); }
static inline long double strtold_l(const char *s, char **e, locale_t l) { (void)l; return (long double)strtod(s, e); }
static inline int isdigit_l(int c, locale_t l) { (void)l; return isdigit(c); }
static inline int isxdigit_l(int c, locale_t l) { (void)l; return isxdigit(c); }
static inline int islower_l(int c, locale_t l) { (void)l; return islower(c); }
static inline int isupper_l(int c, locale_t l) { (void)l; return isupper(c); }
static inline int tolower_l(int c, locale_t l) { (void)l; return tolower(c); }
static inline int toupper_l(int c, locale_t l) { (void)l; return toupper(c); }
static inline int iswlower_l(wint_t c, locale_t l) { (void)l; return iswlower(c); }
static inline int iswupper_l(wint_t c, locale_t l) { (void)l; return iswupper(c); }
static inline int iswspace_l(wint_t c, locale_t l) { (void)l; return iswspace(c); }
static inline int iswprint_l(wint_t c, locale_t l) { (void)l; return iswprint(c); }
static inline int iswcntrl_l(wint_t c, locale_t l) { (void)l; return iswcntrl(c); }
static inline int iswalpha_l(wint_t c, locale_t l) { (void)l; return iswalpha(c); }
static inline int iswdigit_l(wint_t c, locale_t l) { (void)l; return iswdigit(c); }
static inline int iswpunct_l(wint_t c, locale_t l) { (void)l; return iswpunct(c); }
static inline int iswxdigit_l(wint_t c, locale_t l) { (void)l; return iswxdigit(c); }
static inline int iswblank_l(wint_t c, locale_t l) { (void)l; return iswblank(c); }
static inline int iswalnum_l(wint_t c, locale_t l) { (void)l; return iswalnum(c); }
static inline int iswgraph_l(wint_t c, locale_t l) { (void)l; return iswgraph(c); }
static inline wint_t towlower_l(wint_t c, locale_t l) { (void)l; return towlower(c); }
static inline wint_t towupper_l(wint_t c, locale_t l) { (void)l; return towupper(c); }
static inline int strcoll_l(const char *a, const char *b, locale_t l) { (void)l; return strcmp(a, b); }
static inline int wcscoll_l(const wchar_t *a, const wchar_t *b, locale_t l) { (void)l; return wcscmp(a, b); }
static inline size_t wcsxfrm_l(wchar_t *d, const wchar_t *s, size_t n, locale_t l) { (void)l; return wcsxfrm(d, s, n); }
static inline size_t strftime_l(char *s, size_t n, const char *f, const struct tm *t, locale_t l) { (void)l; return strftime(s, n, f, t); }
static inline int isalnum_l(int c, locale_t l) { (void)l; return isalnum(c); }
static inline int isalpha_l(int c, locale_t l) { (void)l; return isalpha(c); }
static inline int isblank_l(int c, locale_t l) { (void)l; return isblank(c); }
static inline int iscntrl_l(int c, locale_t l) { (void)l; return iscntrl(c); }
static inline int isgraph_l(int c, locale_t l) { (void)l; return isgraph(c); }
static inline int isprint_l(int c, locale_t l) { (void)l; return isprint(c); }
static inline int ispunct_l(int c, locale_t l) { (void)l; return ispunct(c); }
static inline int isspace_l(int c, locale_t l) { (void)l; return isspace(c); }
static inline size_t strxfrm_l(char *d, const char *s, size_t n, locale_t l) {
    (void)l;
    size_t len = strlen(s);
    if (d && n > 0) {
        size_t c = len < n - 1 ? len : n - 1;
        memcpy(d, s, c);
        d[c] = 0;
    }
    return len;
}

struct lconv {
    char *decimal_point;
    char *thousands_sep;
    char *grouping;
    char *int_curr_symbol;
    char *currency_symbol;
    char *mon_decimal_point;
    char *mon_thousands_sep;
    char *mon_grouping;
    char *positive_sign;
    char *negative_sign;
    char int_frac_digits;
    char frac_digits;
    char p_cs_precedes;
    char p_sep_by_space;
    char n_cs_precedes;
    char n_sep_by_space;
    char p_sign_posn;
    char n_sign_posn;
    char int_p_cs_precedes;
    char int_p_sep_by_space;
    char int_n_cs_precedes;
    char int_n_sep_by_space;
    char int_p_sign_posn;
    char int_n_sign_posn;
};

char *setlocale(int category, const char *locale);
struct lconv *localeconv(void);

#ifdef __cplusplus
}
#endif

#endif
