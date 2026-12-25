/* Text and memory, for C programs (libdelta-posix). memcpy, memmove, memset and memcmp come from
 * Rust's compiler_builtins. */
#include <errno.h>
#include <stdlib.h>
#include <string.h>

void *memchr(const void *data, int c, size_t count) {
    const unsigned char *p = data;
    for (; count; count--, p++)
        if (*p == (unsigned char)c) return (void *)p;
    return NULL;
}

size_t strlen(const char *s) {
    const char *p = s;
    while (*p) p++;
    return (size_t)(p - s);
}

size_t strnlen(const char *s, size_t most) {
    size_t n = 0;
    while (n < most && s[n]) n++;
    return n;
}

int strcmp(const char *a, const char *b) {
    while (*a && *a == *b) a++, b++;
    return (unsigned char)*a - (unsigned char)*b;
}

int strncmp(const char *a, const char *b, size_t count) {
    for (; count; count--, a++, b++) {
        if (*a != *b || !*a) return (unsigned char)*a - (unsigned char)*b;
    }
    return 0;
}

char *strcpy(char *to, const char *from) {
    char *start = to;
    while ((*to++ = *from++)) {}
    return start;
}

char *strncpy(char *to, const char *from, size_t count) {
    size_t i = 0;
    for (; i < count && from[i]; i++) to[i] = from[i];
    for (; i < count; i++) to[i] = 0;
    return to;
}

char *strcat(char *to, const char *from) {
    strcpy(to + strlen(to), from);
    return to;
}

char *strncat(char *to, const char *from, size_t count) {
    char *end = to + strlen(to);
    size_t i = 0;
    for (; i < count && from[i]; i++) end[i] = from[i];
    end[i] = 0;
    return to;
}

char *strchr(const char *s, int c) {
    for (;; s++) {
        if (*s == (char)c) return (char *)s;
        if (!*s) return NULL;
    }
}

char *strrchr(const char *s, int c) {
    const char *found = NULL;
    for (;; s++) {
        if (*s == (char)c) found = s;
        if (!*s) return (char *)found;
    }
}

char *strstr(const char *s, const char *part) {
    size_t len = strlen(part);
    for (; *s; s++)
        if (!strncmp(s, part, len)) return (char *)s;
    return len ? NULL : (char *)s;
}

char *strdup(const char *s) {
    return strndup(s, (size_t)-1);
}

char *strndup(const char *s, size_t most) {
    size_t len = strnlen(s, most);
    char *copy = malloc(len + 1);
    if (copy) {
        memcpy(copy, s, len);
        copy[len] = 0;
    }
    return copy;
}

size_t strspn(const char *s, const char *accept) {
    size_t n = 0;
    while (s[n] && strchr(accept, s[n])) n++;
    return n;
}

size_t strcspn(const char *s, const char *reject) {
    size_t n = 0;
    while (s[n] && !strchr(reject, s[n])) n++;
    return n;
}

char *strtok(char *s, const char *separators) {
    static char *rest;
    if (!s) s = rest;
    if (!s) return NULL;
    s += strspn(s, separators);
    if (!*s) return rest = NULL;
    char *end = s + strcspn(s, separators);
    rest = *end ? end + 1 : NULL;
    *end = 0;
    return s;
}

char *strerror(int code) {
    switch (code) {
    case 0: return "No error";
    case EPERM: return "Operation not permitted";
    case EACCES: return "Permission denied";
    case EBUSY: return "Device or resource busy";
    case ENOTDIR: return "Not a directory";
    case ENOTEMPTY: return "Directory not empty";
    case ENOENT: return "No such file or directory";
    case EIO: return "Input/output error";
    case EBADF: return "Bad file descriptor";
    case ENOMEM: return "Out of memory";
    case EEXIST: return "File exists";
    case EISDIR: return "Is a directory";
    case EINVAL: return "Invalid argument";
    case EMFILE: return "Too many open files";
    case ENOSPC: return "No space left on device";
    case EROFS: return "Read-only file system";
    case ENOSYS: return "Function not implemented";
    case EPROTO: return "Protocol error";
    case EPIPE: return "Broken pipe";
    case EAGAIN: return "Resource temporarily unavailable";
    case EINTR: return "Interrupted system call";
    case ESRCH: return "No such process";
    case ECHILD: return "No child processes";
    case ERANGE: return "Numerical result out of range";
    case EDOM: return "Numerical argument out of domain";
    case ENAMETOOLONG: return "File name too long";
    case EFBIG: return "File too large";
    case ESPIPE: return "Illegal seek";
    case ENOTTY: return "Inappropriate ioctl for device";
    case ENOTSOCK: return "Socket operation on non-socket";
    case EADDRINUSE: return "Address already in use";
    case ECONNREFUSED: return "Connection refused";
    case ECONNRESET: return "Connection reset by peer";
    case ENOTCONN: return "Transport endpoint is not connected";
    case ETIMEDOUT: return "Connection timed out";
    case EHOSTUNREACH: return "No route to host";
    case ENETUNREACH: return "Network is unreachable";
    case EINPROGRESS: return "Operation now in progress";
    case EAFNOSUPPORT: return "Address family not supported by protocol";
    case EPROTONOSUPPORT: return "Protocol not supported";
    case ENOBUFS: return "No buffer space available";
    case ENOTSUP: return "Operation not supported";
    case ENOMSG: return "No message of desired type";
    case EIDRM: return "Identifier removed";
    case ENODATA: return "No data available";
    case EBADMSG: return "Bad message";
    case EDESTADDRREQ: return "Destination address required";
    case EMSGSIZE: return "Message too long";
    case EPROTOTYPE: return "Protocol wrong type for socket";
    case ENOPROTOOPT: return "Protocol not available";
    case EADDRNOTAVAIL: return "Cannot assign requested address";
    case ENETDOWN: return "Network is down";
    case ECONNABORTED: return "Software caused connection abort";
    case EISCONN: return "Transport endpoint is already connected";
    case ESTALE: return "Stale file handle";
    case EDQUOT: return "Disk quota exceeded";
    default: return "Unknown error";
    }
}
