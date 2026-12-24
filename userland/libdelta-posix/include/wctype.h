/* Minimal wctype.h for C++ standard library compatibility (LGPL-2.1-or-later). */
#ifndef _DELTA_WCTYPE_H
#define _DELTA_WCTYPE_H

#include <wchar.h>
#include <ctype.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef unsigned long wctype_t;
typedef const int *wctrans_t;

/* Characters beyond ASCII, in src/c/utf8.c. */
wint_t __delta_wide_lower(wint_t c);
wint_t __delta_wide_upper(wint_t c);
int __delta_wide_print(wint_t c);
int __delta_wide_space(wint_t c);
int __delta_wide_alpha(wint_t c);

static inline int iswalnum(wint_t c) { return c < 128 ? isalnum((int)c) : __delta_wide_alpha(c); }
static inline int iswalpha(wint_t c) { return c < 128 ? isalpha((int)c) : __delta_wide_alpha(c); }
static inline int iswblank(wint_t c) { return c == ' ' || c == '\t'; }
static inline int iswcntrl(wint_t c) { return c < 128 ? iscntrl((int)c) : (c < 0xA0 || c == 0x2028 || c == 0x2029); }
static inline int iswdigit(wint_t c) { return c < 128 ? isdigit((int)c) : 0; }
static inline int iswlower(wint_t c) { return c < 128 ? islower((int)c) : __delta_wide_upper(c) != c; }
static inline int iswprint(wint_t c) { return c < 128 ? isprint((int)c) : __delta_wide_print(c); }
static inline int iswpunct(wint_t c) { return c < 128 ? ispunct((int)c) : (__delta_wide_print(c) && !__delta_wide_alpha(c) && !__delta_wide_space(c)); }
static inline int iswspace(wint_t c) { return c < 128 ? isspace((int)c) : __delta_wide_space(c); }
static inline int iswgraph(wint_t c) { return iswprint(c) && !iswspace(c); }
static inline int iswupper(wint_t c) { return c < 128 ? isupper((int)c) : __delta_wide_lower(c) != c; }
static inline int iswxdigit(wint_t c) { return c < 128 ? isxdigit((int)c) : 0; }
static inline wint_t towlower(wint_t c) { return c < 128 ? (wint_t)tolower((int)c) : __delta_wide_lower(c); }
static inline wint_t towupper(wint_t c) { return c < 128 ? (wint_t)toupper((int)c) : __delta_wide_upper(c); }

#ifdef __cplusplus
}
#endif

#endif
