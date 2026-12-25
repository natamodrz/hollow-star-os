/* System constants (libdelta-posix). */
#ifndef _SYS_PARAM_H
#define _SYS_PARAM_H
#include <limits.h>
#ifdef __cplusplus
extern "C" {
#endif
#define MAXPATHLEN 4096
#ifndef MAXHOSTNAMELEN
#define MAXHOSTNAMELEN 64
#endif
#define NOFILE 256
#define NGROUPS 32
#define HZ 100
#define MIN(a, b) (((a) < (b)) ? (a) : (b))
#define MAX(a, b) (((a) > (b)) ? (a) : (b))
#ifdef __cplusplus
}
#endif
#endif
