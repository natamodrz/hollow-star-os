/* Reading and writing at a place in a file (libdelta-posix, LGPL-2.1-or-later). In its own file, so
 * that programs with functions of the same names can still be linked. */
#include <errno.h>
#include <unistd.h>

static ssize_t at(int fd, void *data, size_t count, off_t offset, int write_it) {
    off_t before = lseek(fd, 0, SEEK_CUR);
    if (before < 0 || lseek(fd, offset, SEEK_SET) < 0) return -1;
    ssize_t n = write_it ? write(fd, data, count) : read(fd, data, count);
    int error = errno;
    lseek(fd, before, SEEK_SET);
    errno = error;
    return n;
}

ssize_t pread(int fd, void *data, size_t count, off_t offset) {
    return at(fd, data, count, offset, 0);
}

ssize_t pwrite(int fd, const void *data, size_t count, off_t offset) {
    return at(fd, (void *)data, count, offset, 1);
}
