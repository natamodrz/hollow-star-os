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

static inline int iswalnum(wint_t c) { return c < 128 ? isalnum((int)c) : 0; }
static inline int iswalpha(wint_t c) { return c < 128 ? isalpha((int)c) : 0; }
static inline int iswblank(wint_t c) { return c == ' ' || c == '\t'; }
static inline int iswcntrl(wint_t c) { return c < 128 ? iscntrl((int)c) : 0; }
static inline int iswdigit(wint_t c) { return c < 128 ? isdigit((int)c) : 0; }
static inline int iswgraph(wint_t c) { return c > 32 && c < 127; }
static inline int iswlower(wint_t c) { return c < 128 ? islower((int)c) : 0; }
static inline int iswprint(wint_t c) { return c < 128 ? isprint((int)c) : 0; }
static inline int iswpunct(wint_t c) { return c < 128 ? ispunct((int)c) : 0; }
static inline int iswspace(wint_t c) { return c < 128 ? isspace((int)c) : 0; }
static inline int iswupper(wint_t c) { return c < 128 ? isupper((int)c) : 0; }
static inline int iswxdigit(wint_t c) { return c < 128 ? isxdigit((int)c) : 0; }
static inline wint_t towlower(wint_t c) { return c < 128 ? (wint_t)tolower((int)c) : c; }
static inline wint_t towupper(wint_t c) { return c < 128 ? (wint_t)toupper((int)c) : c; }

#ifdef __cplusplus
}
#endif

#endif
