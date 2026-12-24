/* BSD string functions (libdelta-posix). */
#ifndef _STRINGS_H
#define _STRINGS_H
#include <stddef.h>
#ifdef __cplusplus
extern "C" {
#endif
int strcasecmp(const char *a, const char *b);
int strncasecmp(const char *a, const char *b, size_t count);
int ffs(int value);
int ffsl(long value);
int ffsll(long long value);
void bcopy(const void *from, void *to, size_t count);
void bzero(void *to, size_t count);
char *index(const char *text, int c);
char *rindex(const char *text, int c);
#ifdef __cplusplus
}
#endif
#endif
