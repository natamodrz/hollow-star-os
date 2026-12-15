/* printf and scanf formats of the C library of Hollow Star OS (libdelta-posix). */
#ifndef _INTTYPES_H
#define _INTTYPES_H
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
#define PRId8 "d"
#define PRId16 "d"
#define PRId32 "d"
#define PRId64 __INT64_FMTd__
#define PRIi8 "i"
#define PRIi16 "i"
#define PRIi32 "i"
#define PRIi64 __INT64_FMTi__
#define PRIu8 "u"
#define PRIu16 "u"
#define PRIu32 "u"
#define PRIu64 __UINT64_FMTu__
#define PRIx8 "x"
#define PRIx16 "x"
#define PRIx32 "x"
#define PRIx64 __UINT64_FMTx__
#define PRIX8 "X"
#define PRIX16 "X"
#define PRIX32 "X"
#define PRIX64 __UINT64_FMTX__
#define PRIo32 "o"
#define PRIo64 __UINT64_FMTo__
#define PRIdMAX __INTMAX_FMTd__
#define PRIuMAX __UINTMAX_FMTu__
#define PRIxMAX __UINTMAX_FMTx__
#define PRIdPTR __INTPTR_FMTd__
#define PRIuPTR __UINTPTR_FMTu__
#define PRIxPTR __UINTPTR_FMTx__
#define SCNd32 "d"
#define SCNu32 "u"
#define SCNd64 __INT64_FMTd__
#define SCNu64 __UINT64_FMTu__
#define SCNx64 __UINT64_FMTx__
intmax_t strtoimax(const char *text, char **end, int base);
uintmax_t strtoumax(const char *text, char **end, int base);
#ifdef __cplusplus
}
#endif
#endif
