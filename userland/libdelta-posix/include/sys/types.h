/* Types of the C library of Hollow Star OS (libdelta-posix). */
#ifndef _SYS_TYPES_H
#define _SYS_TYPES_H
#include <stddef.h>
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
typedef long ssize_t;
typedef int64_t off_t;
typedef int pid_t;
typedef unsigned int mode_t;
typedef unsigned int uid_t;
typedef unsigned int gid_t;
typedef int64_t time_t;
typedef long clock_t;
typedef int64_t ino_t;
typedef int64_t dev_t;
typedef unsigned int nlink_t;
typedef int64_t blkcnt_t;
typedef long blksize_t;
typedef long suseconds_t;
typedef unsigned int useconds_t;
typedef int id_t;
typedef int key_t;
typedef unsigned long fsblkcnt_t;
typedef unsigned long fsfilcnt_t;
/* BSD names. */
typedef char *caddr_t;
typedef unsigned char u_char;
typedef unsigned short u_short;
typedef unsigned int u_int;
typedef unsigned int uint;
typedef unsigned long u_long;
/* Here as well as in <signal.h>, as on Linux, where <sys/select.h> brings it. */
typedef unsigned long sigset_t;
#ifdef __cplusplus
}
#endif
/* On Linux it comes with this file too. */
#include <sys/select.h>
#endif
