/* Reading and writing several places at once (libdelta-posix, src/socket.rs). */
#ifndef _SYS_UIO_H
#define _SYS_UIO_H
#include <sys/types.h>
#ifdef __cplusplus
extern "C" {
#endif
struct iovec {
    void *iov_base;
    size_t iov_len;
};
ssize_t readv(int fd, const struct iovec *parts, int count);
ssize_t writev(int fd, const struct iovec *parts, int count);
#ifdef __cplusplus
}
#endif
#endif
