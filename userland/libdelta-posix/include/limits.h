/* limits.h: the compiler's limits of numbers, and those of the system (libdelta-posix,
 * LGPL-2.1-or-later). */
#ifndef _DELTA_LIMITS_H
#define _DELTA_LIMITS_H
#include_next <limits.h>

/* Text is UTF-8; the compiler says 1. */
#undef MB_LEN_MAX
#define MB_LEN_MAX 4

/* Paths of the file servers are short (64 bytes); buffers of this size always fit them. */
#ifndef PATH_MAX
#define PATH_MAX 256
#endif
#ifndef NAME_MAX
#define NAME_MAX 255
#endif
#ifndef PIPE_BUF
#define PIPE_BUF 4096
#endif
#ifndef IOV_MAX
#define IOV_MAX 64
#endif
#ifndef HOST_NAME_MAX
#define HOST_NAME_MAX 64
#endif
#ifndef LINE_MAX
#define LINE_MAX 2048
#endif
#ifndef SSIZE_MAX
#define SSIZE_MAX LONG_MAX
#endif

#endif
