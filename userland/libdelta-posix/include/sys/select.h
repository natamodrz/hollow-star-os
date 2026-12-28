/* select (libdelta-posix, src/socket.rs): over poll; sockets wait in svc.net, pipes and AF_UNIX in svc.pipe; files count as ready. */
#ifndef _SYS_SELECT_H
#define _SYS_SELECT_H
#include <sys/time.h>
#ifdef __cplusplus
extern "C" {
#endif
#define FD_SETSIZE 1024
/* One word of a set (BSD). */
typedef unsigned long fd_mask;
#define NFDBITS (8 * (int)sizeof(fd_mask))
typedef struct {
    unsigned long fds_bits[FD_SETSIZE / (8 * sizeof(unsigned long))];
} fd_set;
#define __FD_WORD(fd) ((fd) / (8 * sizeof(unsigned long)))
#define __FD_BIT(fd) (1UL << ((fd) % (8 * sizeof(unsigned long))))
#define FD_ZERO(set) __builtin_memset((set), 0, sizeof(fd_set))
#define FD_SET(fd, set) ((set)->fds_bits[__FD_WORD(fd)] |= __FD_BIT(fd))
#define FD_CLR(fd, set) ((set)->fds_bits[__FD_WORD(fd)] &= ~__FD_BIT(fd))
#define FD_ISSET(fd, set) (((set)->fds_bits[__FD_WORD(fd)] & __FD_BIT(fd)) != 0)
/* <sys/time.h> may be the file that is being read. */
struct timeval;
int select(int count, fd_set *read, fd_set *write, fd_set *error, struct timeval *timeout);
#ifdef __cplusplus
}
#endif
#endif
