#ifndef _ERRNO_H
#define _ERRNO_H
#ifdef __cplusplus
extern "C" {
#endif
extern int errno;
#define EPERM 1
#define ENOENT 2
#define ESRCH 3
#define EINTR 4
#define EIO 5
#define EBADF 9
#define ECHILD 10
#define EAGAIN 11
#define ENOMEM 12
#define EEXIST 17
#define ENOTDIR 20
#define EISDIR 21
#define EINVAL 22
#define ENFILE 23
#define EMFILE 24
#define ENOTTY 25
#define ENOSPC 28
#define ESPIPE 29
#define EROFS 30
#define EPIPE 32
#define ERANGE 34
#define ENAMETOOLONG 36
#define E2BIG 7
#define ENOSYS 38
#define ENXIO 6
#define ENOEXEC 8
#define EACCES 13
#define EFAULT 14
#define EBUSY 16
#define EXDEV 18
#define ENODEV 19
#define ETXTBSY 26
#define EFBIG 27
#define EMLINK 31
#define EDOM 33
#define EDEADLK 35
#define ENOLCK 37
#define ENOTEMPTY 39
#define ELOOP 40
#define EWOULDBLOCK EAGAIN
#define ENOTSUP 95
#define EOPNOTSUPP ENOTSUP
#define EAFNOSUPPORT 97
#define EADDRINUSE 98
#define ENETUNREACH 101
#define ECONNRESET 104
#define ENOBUFS 105
#define ENOTCONN 107
#define ETIMEDOUT 110
#define ECONNREFUSED 111
#define EHOSTUNREACH 113
#define EALREADY 114
#define EINPROGRESS 115
#define EPROTO 71
#define EOVERFLOW 75
#define EILSEQ 84
#define ENOTSOCK 88
#define EPROTONOSUPPORT 93
#define ECANCELED 125
#define ENOMSG 42
#define EIDRM 43
#define ENODATA 61
#define EBADMSG 74
#define EDESTADDRREQ 89
#define EMSGSIZE 90
#define EPROTOTYPE 91
#define ENOPROTOOPT 92
#define EADDRNOTAVAIL 99
#define ENETDOWN 100
#define ECONNABORTED 103
#define EISCONN 106
#define ESTALE 116
#define EDQUOT 122
/* The highest error number. */
#define ELAST 125
#ifdef __cplusplus
}
#endif
#endif
