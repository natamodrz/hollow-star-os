#ifndef _STRING_H
#define _STRING_H
#include <stddef.h>
#ifdef __cplusplus
extern "C" {
#endif
void *memcpy(void *to, const void *from, size_t count);
void *memmove(void *to, const void *from, size_t count);
void *memset(void *to, int value, size_t count);
int memcmp(const void *a, const void *b, size_t count);
void *memchr(const void *data, int c, size_t count);
size_t strlen(const char *s);
size_t strnlen(const char *s, size_t most);
int strcmp(const char *a, const char *b);
int strncmp(const char *a, const char *b, size_t count);
char *strcpy(char *to, const char *from);
char *strncpy(char *to, const char *from, size_t count);
char *strcat(char *to, const char *from);
char *strncat(char *to, const char *from, size_t count);
char *strchr(const char *s, int c);
char *strrchr(const char *s, int c);
char *strstr(const char *s, const char *part);
char *strdup(const char *s);
char *strndup(const char *s, size_t most);
size_t strspn(const char *s, const char *accept);
size_t strcspn(const char *s, const char *reject);
char *strtok(char *s, const char *separators);
char *strerror(int code);
int strerror_r(int code, char *buf, size_t buflen);
char *stpcpy(char *to, const char *from);
char *stpncpy(char *to, const char *from, size_t count);
void *mempcpy(void *to, const void *from, size_t count);
void *memrchr(const void *data, int c, size_t count);
void *memmem(const void *data, size_t size, const void *part, size_t part_size);
char *strchrnul(const char *s, int c);
char *strsep(char **s, const char *separators);
char *strpbrk(const char *s, const char *accept);
char *strcasestr(const char *s, const char *part);
char *strtok_r(char *s, const char *separators, char **state);
char *strsignal(int signal);
size_t strlcpy(char *to, const char *from, size_t size);
size_t strlcat(char *to, const char *from, size_t size);
int strcasecmp(const char *a, const char *b);
int strncasecmp(const char *a, const char *b, size_t count);
int strcoll(const char *a, const char *b);
int strverscmp(const char *a, const char *b);
#ifdef __cplusplus
}
#endif
#include <strings.h>
#endif
