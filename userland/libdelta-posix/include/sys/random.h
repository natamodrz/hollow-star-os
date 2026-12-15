/* Entropy API (libdelta-posix, LGPL-2.1-or-later). */
#ifndef _SYS_RANDOM_H
#define _SYS_RANDOM_H

#include <stddef.h>
#include <sys/types.h>
#ifdef __cplusplus
extern "C" {
#endif

#define GRND_NONBLOCK 1u
#define GRND_RANDOM   2u

ssize_t getrandom(void *buf, size_t buflen, unsigned int flags);
void arc4random_buf(void *buf, size_t nbytes);

#ifdef __cplusplus
}
#endif
#endif
