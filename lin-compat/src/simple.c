/* System calls that are small: older forms of others, and ones that programs use only when they
 * are there. */
#include "linux.h"

#include <errno.h>
#include <fcntl.h>
#include <stdlib.h>
#include <string.h>
#include <sys/inotify.h>
#include <sys/sem.h>
#include <sys/stat.h>
#include <sys/uio.h>
#include <sys/wait.h>
#include <unistd.h>

struct linux_statx_time {
    int64_t seconds;
    uint32_t nanoseconds, unused;
};

struct linux_statx {
    uint32_t mask, blksize;
    uint64_t attributes;
    uint32_t nlink, uid, gid;
    uint16_t mode, unused;
    uint64_t ino, size, blocks, attributes_mask;
    struct linux_statx_time atime, btime, ctime, mtime;
    uint32_t rdev_major, rdev_minor, dev_major, dev_minor;
    uint64_t more[14];
};
_Static_assert(sizeof(struct linux_statx) == 256, "struct statx");

long linux_statx(int folder, const char *path, int flags, unsigned mask, void *out) {
    enum { BASIC = 0x7FF, RESERVED = 0x80000000 };
    struct linux_stat info;
    if (mask & RESERVED) return -EINVAL;
    long error = linux_stat(folder, path, &info, flags);
    if (error) return error;
    struct linux_statx all = {
        .mask = BASIC,
        .blksize = info.blksize,
        .nlink = info.nlink,
        .uid = info.uid,
        .gid = info.gid,
        .mode = info.mode,
        .ino = info.ino,
        .size = info.size,
        .blocks = info.blocks,
        .atime = {info.times[0], info.times[1], 0},
        .mtime = {info.times[2], info.times[3], 0},
        .ctime = {info.times[4], info.times[5], 0},
        .rdev_major = info.rdev >> 8 & 0xFFF,
        .rdev_minor = info.rdev & 0xFF,
        .dev_major = info.dev >> 8 & 0xFFF,
        .dev_minor = info.dev & 0xFF,
    };
    memcpy(out, &all, sizeof all);
    return 0;
}

/* The beginning of `siginfo_t`, which has 128 bytes. */
struct linux_child {
    int32_t signal, error, code, pad, process, user, status, more[25];
};
_Static_assert(sizeof(struct linux_child) == 128, "siginfo_t");

/* Children that somebody has looked at with WNOWAIT, so that they are still to be waited for: the number
 * in the upper half, 0 for a free place, and what `waitpid` gave. */
#define SEEN 32
static uint64_t seen[SEEN];

/* `waitpid`, also for those in `seen`. With `keep` it can be waited for again. */
long linux_wait(int target, int *status, int options, int keep) {
    for (int i = 0; i < SEEN; i++) {
        uint64_t one = __atomic_load_n(&seen[i], __ATOMIC_SEQ_CST);
        int child = one >> 32;
        if (!child || (target > 0 && target != child)) continue;
        if (!keep && !__atomic_compare_exchange_n(&seen[i], &one, 0, 0, __ATOMIC_SEQ_CST, __ATOMIC_SEQ_CST))
            continue;
        *status = (int)one;
        return child;
    }
    long child = result(waitpid(target, status, options));
    for (int i = 0; keep && child > 0 && i < SEEN; i++) {
        uint64_t none = 0, one = (uint64_t)child << 32 | (uint32_t)*status;
        if (__atomic_compare_exchange_n(&seen[i], &none, one, 0, __ATOMIC_SEQ_CST, __ATOMIC_SEQ_CST)) break;
    }
    return child;
}

void forget_seen(void) {
    for (int i = 0; i < SEEN; i++) seen[i] = 0;
}

long linux_waitid(int kind, int id, void *out, int options) {
    enum { ALL, ONE, GROUP };
    enum { NOW = 1, STOPPED = 2, ENDED = 4, CONTINUED = 8, CHILD = 17, KEEP = 0x1000000 };
    enum { EXITED = 1, KILLED, DUMPED, HALTED = 5 };
    /* A child that ended is always reported. */
    if (!(options & ENDED) || options & ~(NOW | STOPPED | ENDED | CONTINUED | KEEP)) return -EINVAL;
    if (kind < ALL || kind > GROUP || (kind == ONE && id <= 0)) return -EINVAL;
    int status = 0;
    int target = kind == ALL ? -1 : kind == ONE ? id : -id;
    int ours = (options & NOW ? WNOHANG : 0) | (options & STOPPED ? WUNTRACED : 0);
    long child = linux_wait(target, &status, ours, options & KEEP);
    if (child < 0) return child;
    struct linux_child info = {0};
    if (child) {
        info.signal = CHILD;
        info.process = child;
        info.user = getenv("LINUX_USER_0") ? 0 : getuid();
        if (WIFEXITED(status)) {
            info.code = EXITED;
            info.status = WEXITSTATUS(status);
        } else if (WIFSTOPPED(status)) {
            info.code = HALTED;
            info.status = WSTOPSIG(status);
        } else {
            info.code = status & 128 ? DUMPED : KILLED;
            info.status = WTERMSIG(status);
        }
    }
    if (out) memcpy(out, &info, sizeof info);
    return 0;
}

/* `preadv` and `pwritev`, and with `flags` the second ones. `place` -1 is where the file is. */
long linux_parts(int fd, const struct iovec *parts, int count, long place, int flags, int writes) {
    enum { FAST = 1, DATA_SYNC = 2, SYNC = 4 };
    if (flags & ~(FAST | DATA_SYNC | SYNC)) return -EOPNOTSUPP;
    if (count < 0 || count > 1024 || place < -1) return -EINVAL;
    long done = 0;
    if (place == -1) {
        done = result(writes ? writev(fd, parts, count) : readv(fd, parts, count));
    } else {
        for (int i = 0; i < count; i++) {
            void *at = parts[i].iov_base;
            size_t length = parts[i].iov_len;
            if (!length) continue;
            long n = result(writes ? pwrite(fd, at, length, place + done)
                                   : pread(fd, at, length, place + done));
            if (n < 0) return done ? done : n;
            done += n;
            if ((size_t)n < length) break;
        }
    }
    if (writes && done > 0 && (flags & (DATA_SYNC | SYNC))) fsync(fd);
    return done;
}

long linux_copy_range(int from, int64_t *from_place, int to, int64_t *to_place, size_t length,
                      unsigned flags) {
    /* So much in one call, so that a signal can come in between. */
    enum { MOST = 16 << 20 };
    static char part[65536];
    struct stat first, second;
    if (flags) return -EINVAL;
    if (fstat(from, &first) || fstat(to, &second)) return result(-1);
    if (!S_ISREG(first.st_mode) || !S_ISREG(second.st_mode)) return -EINVAL;
    if (length > MOST) length = MOST;
    long in = from_place ? *from_place : result(lseek(from, 0, SEEK_CUR));
    long out = to_place ? *to_place : result(lseek(to, 0, SEEK_CUR));
    if (in < 0 || out < 0) return -EINVAL;
    if (first.st_ino == second.st_ino && in < out + (long)length && out < in + (long)length)
        return -EINVAL;
    size_t done = 0;
    long error = 0;
    while (done < length) {
        size_t wanted = length - done < sizeof part ? length - done : sizeof part;
        long n = result(pread(from, part, wanted, in + done));
        if (n > 0) n = result(pwrite(to, part, n, out + done));
        if (n <= 0) {
            error = n;
            break;
        }
        done += n;
    }
    if (from_place) *from_place = in + done;
    else lseek(from, in + done, SEEK_SET);
    if (to_place) *to_place = out + done;
    else lseek(to, out + done, SEEK_SET);
    return done ? (long)done : error;
}

/* Only files: there are no named pipes, and devices belong to drivers. */
long linux_mknod(int folder, const char *path, unsigned mode) {
    if ((mode & S_IFMT) && !S_ISREG(mode)) return -EPERM;
    long fd = linux_open(folder, path, O_WRONLY | O_CREAT | O_EXCL, mode & 07777);
    return fd < 0 ? fd : linux_close(fd);
}

/* The highest (`most`) or lowest priority of a way to share the processor. */
long linux_priority(int policy, int most) {
    enum { OTHER, FIFO, ROUND, BATCH, IDLE = 5, DEADLINE };
    if (policy == FIFO || policy == ROUND) return most ? 99 : 1;
    return policy == OTHER || policy == BATCH || policy == IDLE || policy == DEADLINE ? 0 : -EINVAL;
}

long linux_semtimedop(int id, const void *steps, size_t count, const struct timespec *limit) {
    if (!limit) return delta_semop(id, steps, count, -1);
    if (limit->tv_sec < 0 || limit->tv_nsec < 0 || limit->tv_nsec > 999999999) return -EINVAL;
    if (limit->tv_sec > 1000000000) return delta_semop(id, steps, count, -1);
    return delta_semop(id, steps, count, limit->tv_sec * 1000 + (limit->tv_nsec + 999999) / 1000000);
}

/* `inotify_add_watch`. Symbolic links are files here, so their folder tells about them. */
long linux_watch(int fd, const char *path, unsigned mask) {
    char real[PATH_LENGTH];
    long kind = find_file(AT_FDCWD, path, !(mask & IN_DONT_FOLLOW), real);
    if (kind < 0) return kind;
    if (kind == MISSING) return -ENOENT;
    return result(inotify_add_watch(fd, real, mask));
}
