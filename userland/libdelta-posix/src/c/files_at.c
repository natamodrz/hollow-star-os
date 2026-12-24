/* More file functions for C and C++ programs: the *at() family for the current folder, realpath,
 * truncate, statfs/statvfs (libdelta-posix, LGPL-2.1-or-later). The file systems have no links,
 * owners or modes, and descriptors do not remember folders, so the *at() functions work for
 * AT_FDCWD and for absolute paths. */
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <stdarg.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <sys/eventfd.h>
#include <sys/stat.h>
#include <sys/statfs.h>
#include <sys/statvfs.h>
#include <unistd.h>

int __delta_space(const char *path, unsigned long long *total, unsigned long long *free);

long pathconf(const char *path, int name)
{
    (void)path;
    switch (name) {
    case _PC_LINK_MAX: return 1;
    case _PC_NAME_MAX: return NAME_MAX;
    case _PC_PATH_MAX: return PATH_MAX;
    case _PC_PIPE_BUF: return PIPE_BUF;
    default: errno = EINVAL; return -1;
    }
}

long fpathconf(int fd, int name)
{
    (void)fd;
    return pathconf("/", name);
}

/* Whether an *at() call can be made with a plain path. */
static int plain(int dirfd, const char *path)
{
    if (dirfd == AT_FDCWD || (path && path[0] == '/')) {
        return 1;
    }
    errno = dirfd < 0 ? EBADF : ENOTSUP;
    return 0;
}

int dirfd(DIR *dir)
{
    errno = dir ? ENOTSUP : EINVAL;
    return -1;
}

DIR *fdopendir(int fd)
{
    errno = fcntl(fd, F_GETFD) < 0 ? EBADF : ENOTSUP;
    return NULL;
}

int openat(int dirfd, const char *path, int flags, ...)
{
    mode_t mode = 0;
    if (flags & O_CREAT) {
        va_list args;
        va_start(args, flags);
        mode = (mode_t)va_arg(args, int);
        va_end(args);
    }
    return plain(dirfd, path) ? open(path, flags, mode) : -1;
}

int fstatat(int dirfd, const char *path, struct stat *out, int flags)
{
    (void)flags;
    return plain(dirfd, path) ? stat(path, out) : -1;
}

int unlinkat(int dirfd, const char *path, int flags)
{
    if (!plain(dirfd, path)) {
        return -1;
    }
    return (flags & AT_REMOVEDIR) ? rmdir(path) : unlink(path);
}

int fchmodat(int dirfd, const char *path, mode_t mode, int flags)
{
    (void)flags;
    return plain(dirfd, path) ? chmod(path, mode) : -1;
}

/* Shared memory (src/memory.rs) and files (src/files.rs): 1 if `fd` is something else. */
int __delta_resize_memory(int fd, int64_t length);
int __delta_resize_file(int fd, int64_t length);

int ftruncate(int fd, off_t length)
{
    int result = __delta_resize_memory(fd, length);
    if (result > 0) {
        result = __delta_resize_file(fd, length);
    }
    if (result > 0) {
        errno = EINVAL;
        return -1;
    }
    return result;
}

int truncate(const char *path, off_t length)
{
    int result, error, fd = open(path, O_WRONLY);
    if (fd < 0) {
        return -1;
    }
    result = ftruncate(fd, length);
    error = errno;
    if (close(fd) != 0) {
        return -1;
    }
    errno = error;
    return result;
}

/* Returns the error instead of setting errno. */
int posix_fallocate(int fd, off_t offset, off_t length)
{
    struct stat info;
    int old = errno, error = 0;
    if (offset < 0 || length <= 0) {
        return EINVAL;
    }
    if (fstat(fd, &info) != 0 ||
        (info.st_size < offset + length && ftruncate(fd, offset + length) != 0)) {
        error = errno;
    }
    errno = old;
    return error;
}

/* An absolute path without ".", ".." and double slashes; the file must exist. */
char *realpath(const char *path, char *out)
{
    char whole[PATH_MAX];
    char *result = out;
    size_t len = 0;
    const char *part;
    struct stat info;

    if (!path || !*path) {
        errno = path ? ENOENT : EINVAL;
        return NULL;
    }
    if (path[0] == '/') {
        whole[0] = '\0';
    } else if (!getcwd(whole, sizeof whole)) {
        return NULL;
    }
    if (strlen(whole) + strlen(path) + 2 > sizeof whole) {
        errno = ENAMETOOLONG;
        return NULL;
    }
    strcat(whole, "/");
    strcat(whole, path);
    if (!result) {
        result = (char *)malloc(PATH_MAX);
        if (!result) {
            errno = ENOMEM;
            return NULL;
        }
    }
    result[0] = '\0';
    for (part = whole; *part;) {
        size_t n;
        while (*part == '/') {
            part++;
        }
        n = strcspn(part, "/");
        if (n == 0 || (n == 1 && part[0] == '.')) {
            /* nothing */
        } else if (n == 2 && part[0] == '.' && part[1] == '.') {
            while (len > 0 && result[len - 1] != '/') {
                len--;
            }
            if (len > 0) {
                len--;
            }
            result[len] = '\0';
        } else {
            if (len + n + 2 > PATH_MAX) {
                errno = ENAMETOOLONG;
                goto failed;
            }
            result[len++] = '/';
            memcpy(result + len, part, n);
            len += n;
            result[len] = '\0';
        }
        part += n;
    }
    if (len == 0) {
        strcpy(result, "/");
    }
    if (stat(result, &info) != 0) {
        goto failed;
    }
    return result;
failed:
    if (!out) {
        free(result);
    }
    return NULL;
}

int statfs(const char *path, struct statfs *info)
{
    unsigned long long total = 0, free_bytes = 0;
    if (__delta_space(path, &total, &free_bytes) != 0) {
        return -1;
    }
    memset(info, 0, sizeof *info);
    info->f_bsize = 4096;
    info->f_frsize = 4096;
    info->f_blocks = (fsblkcnt_t)(total / 4096);
    info->f_bfree = (fsblkcnt_t)(free_bytes / 4096);
    info->f_bavail = info->f_bfree;
    info->f_namelen = 255;
    return 0;
}

int fstatfs(int fd, struct statfs *info)
{
    (void)fd;
    return statfs("/user", info);
}

int statvfs(const char *path, struct statvfs *info)
{
    struct statfs fs;
    if (statfs(path, &fs) != 0) {
        return -1;
    }
    memset(info, 0, sizeof *info);
    info->f_bsize = (unsigned long)fs.f_bsize;
    info->f_frsize = (unsigned long)fs.f_frsize;
    info->f_blocks = fs.f_blocks;
    info->f_bfree = fs.f_bfree;
    info->f_bavail = fs.f_bavail;
    info->f_namemax = 255;
    return 0;
}

int fstatvfs(int fd, struct statvfs *info)
{
    (void)fd;
    return statvfs("/user", info);
}

/* dlopen and friends (<dlfcn.h>): there are no shared objects to load. */
static int dl_failed;
void *dlopen(const char *file, int mode)
{
    (void)file;
    (void)mode;
    dl_failed = 1;
    return NULL;
}
void *dlsym(void *handle, const char *name)
{
    (void)handle;
    (void)name;
    dl_failed = 1;
    return NULL;
}
int dlclose(void *handle)
{
    (void)handle;
    return 0;
}
char *dlerror(void)
{
    static char message[] = "shared objects are not supported";
    if (!dl_failed) {
        return NULL;
    }
    dl_failed = 0;
    return message;
}

/* Message catalogs (<nl_types.h>): there are none. */
#include <nl_types.h>
nl_catd catopen(const char *name, int flag)
{
    (void)name;
    (void)flag;
    errno = ENOENT;
    return (nl_catd)-1;
}
char *catgets(nl_catd catalog, int set, int number, const char *text)
{
    (void)catalog;
    (void)set;
    (void)number;
    return (char *)text;
}
int catclose(nl_catd catalog)
{
    (void)catalog;
    return 0;
}

int eventfd_read(int fd, eventfd_t *value)
{
    return read(fd, value, sizeof *value) == sizeof *value ? 0 : -1;
}

int eventfd_write(int fd, eventfd_t value)
{
    return write(fd, &value, sizeof value) == sizeof value ? 0 : -1;
}
