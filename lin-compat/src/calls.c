/* The system calls of Linux on x86_64, by their numbers. */
#include "linux.h"
#include "../libs/calls.h"

#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/epoll.h>
#include <sys/mman.h>
#include <sys/eventfd.h>
#include <sys/inotify.h>
#include <sys/random.h>
#include <sys/select.h>
#include <sys/msg.h>
#include <sys/sem.h>
#include <sys/shm.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/statfs.h>
#include <sys/time.h>
#include <sys/timerfd.h>
#include <sys/uio.h>
#include <sys/utsname.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

long result(long value) {
    return value < 0 ? -errno : value;
}

/* As the kernel of Linux has it. */
struct linux_sigaction {
    uintptr_t handler;
    unsigned long flags;
    uintptr_t restorer;
    unsigned long mask;
};

static long change_action(int number, const struct linux_sigaction *new,
                          struct linux_sigaction *old) {
    enum { SIGINFO = 4 };
    struct sigaction ours = {0}, before = {0};
    if (new) {
        ours.sa_handler = (sighandler_t)new->handler;
        ours.sa_flags = new->flags & (SA_NOCLDSTOP | SA_NOCLDWAIT | SA_RESTART | SA_NODEFER);
        /* Linux counts signals from bit 0. */
        ours.sa_mask = new->mask << 1;
    }
    if (sigaction(number, new ? &ours : 0, &before)) return result(-1);
    if (old)
        *old = (struct linux_sigaction){(uintptr_t)before.sa_handler, before.sa_flags & ~SIGINFO, 0,
                                        before.sa_mask >> 1};
    return 0;
}

static long change_mask(struct frame *frame, int how, const unsigned long *new,
                        unsigned long *old) {
    /* The kernel sets the mask in the frame when the program goes on. */
    unsigned long before = frame->mask >> 1;
    if (new) {
        unsigned long mask = how == SIG_BLOCK     ? before | *new
                             : how == SIG_UNBLOCK ? before & ~*new
                             : how == SIG_SETMASK ? *new
                                                  : ~0ul;
        if (how < SIG_BLOCK || how > SIG_SETMASK) return -EINVAL;
        frame->mask = mask << 1;
    }
    if (old) *old = before;
    return 0;
}

/* Flags of `clone`, `unshare` and `setns` for new namespaces: mounts, control groups, names, IPC,
 * users, processes and networks. There are none, as in a Linux built without them. */
#define NAMESPACES 0x7E020000ul

/* `unshare`. One process with one thread shares its folder, files and semaphores with nobody. */
static long unshare_parts(unsigned long flags) {
    enum { FOLDER = 0x200, FILES = 0x400, SEMAPHORES = 0x40000 };
    if (flags & ~(unsigned long)(FOLDER | FILES | SEMAPHORES)) return -EINVAL;
    return flags && threads_used ? -EINVAL : 0;
}

/* `fork`, `vfork` and `clone`. */
static long new_process(struct frame *frame, unsigned long flags, uintptr_t stack,
                        int *parent_id, int *child_id, uintptr_t thread_pointer) {
    enum { VM = 0x100, VFORK = 0x4000, THREAD = 0x10000, SET_POINTER = 0x80000, PARENT = 0x100000, CHILD = 0x1000000 };
    /* A program must not believe that its child is locked in. */
    if (flags & NAMESPACES) return -EINVAL;
    if (flags & THREAD) return new_thread(frame, flags, stack, parent_id, child_id, thread_pointer);
    if ((flags & VM) && !(flags & VFORK)) return -ENOSYS;
    int child = fork();
    if (child < 0) return result(-1);
    if (child) {
        pty_forked();
        if (flags & PARENT) *parent_id = child;
        return child;
    }
    forget_threads();
    events_forked();
    sound_forked();
    drawing_forked();
    forget_seen();
    if (stack) frame->rsp = stack;
    if (flags & CHILD) *child_id = getpid();
    if (flags & SET_POINTER) delta_call(FOREIGN, FOREIGN_THREAD_POINTER, thread_pointer, 0, 0);
    return 0;
}

static long name_system(char *out) {
    enum { FIELD = 65 };
    static const char *names[] = {"Linux", 0, "6.1.0-hollow-star", "#1 SMP Hollow Star OS",
                                  "x86_64", "(none)"};
    struct utsname ours;
    if (uname(&ours)) return result(-1);
    memset(out, 0, 6 * FIELD);
    for (int i = 0; i < 6; i++)
        snprintf(out + i * FIELD, FIELD, "%s", names[i] ? names[i] : ours.nodename);
    return 0;
}

/* `sendfile` and `copy_file_range`, without offsets. */
static long copy_file(int to, int from, size_t length) {
    char part[4096];
    size_t done = 0;
    while (done < length) {
        ssize_t n = read(from, part, length - done < sizeof part ? length - done : sizeof part);
        if (n <= 0) return done ? (long)done : result(n);
        if (write(to, part, n) != n) return result(-1);
        done += n;
    }
    return done;
}

static long wait_until(struct pollfd *list, size_t count, const struct timespec *limit) {
    long ms = -1;
    if (limit) ms = limit->tv_sec * 1000 + limit->tv_nsec / 1000000;
    return result(poll(list, count, ms));
}

/* One path, a function of the C library that takes it, and more arguments. */
#define WITH_PATH(folder, path, call)                                                              \
    ({                                                                                             \
        char real[PATH_LENGTH];                                                                    \
        long kind = find_file(folder, path, 1, real);                                              \
        kind < 0 ? kind : result(call);                                                            \
    })

static long make_folder(int folder, const char *path, int mode) {
    char real[PATH_LENGTH];
    long kind = find_file(folder, path, 0, real);
    if (kind < 0) return kind;
    return kind != MISSING ? -EEXIST : result(mkdir(real, mode));
}

/* `struct msghdr` with the sizes of Linux. */
struct linux_message {
    void *name;
    uint32_t name_length;
    struct iovec *parts;
    size_t count;
    void *control;
    size_t control_length;
    int flags;
};

/* What a message has besides its bytes. Only descriptors are passed; `size` counts the head too. */
struct linux_addition {
    size_t size;
    int level, kind;
    int values[];
};

/* Most descriptors in one message of our C library. */
enum { PASS = 28 };

/* Collects the descriptors of all additions and returns how many there are. */
static long find_descriptors(const struct linux_message *theirs, int out[PASS]) {
    size_t at = 0, count = 0, head = sizeof(struct linux_addition);
    while (theirs->control && at + head <= theirs->control_length) {
        const struct linux_addition *one = (void *)((uintptr_t)theirs->control + at);
        if (one->size < head || one->size > theirs->control_length - at) return -EINVAL;
        size_t values = (one->size - head) / sizeof(int);
        if (one->level == SOL_SOCKET && one->kind == SCM_RIGHTS) {
            if (values > PASS - count) return -EINVAL;
            memcpy(out + count, one->values, values * sizeof(int));
            count += values;
        }
        at += (one->size + 7) & ~7ul;
    }
    return count;
}

static long message(int fd, struct linux_message *theirs, int flags, int send) {
    _Alignas(8) char control[CMSG_SPACE(PASS * sizeof(int))];
    struct cmsghdr *first = (struct cmsghdr *)control;
    struct msghdr ours = {.msg_name = theirs->name,
                          .msg_namelen = theirs->name_length,
                          .msg_iov = theirs->parts,
                          .msg_iovlen = theirs->count};
    if (send) {
        int list[PASS];
        long count = find_descriptors(theirs, list);
        if (count < 0) return count;
        if (count) {
            *first = (struct cmsghdr){CMSG_LEN(count * sizeof(int)), SOL_SOCKET, SCM_RIGHTS};
            memcpy(CMSG_DATA(first), list, count * sizeof(int));
            ours.msg_control = control;
            ours.msg_controllen = CMSG_SPACE(count * sizeof(int));
        }
        return result(sendmsg(fd, &ours, flags));
    }
    size_t head = sizeof(struct linux_addition), room = 0;
    if (theirs->control && theirs->control_length > head)
        room = (theirs->control_length - head) / sizeof(int);
    if (room > PASS) room = PASS;
    if (room) {
        ours.msg_control = control;
        ours.msg_controllen = CMSG_LEN(room * sizeof(int));
    }
    long length = result(recvmsg(fd, &ours, flags));
    if (length < 0) return length;
    theirs->name_length = ours.msg_namelen;
    size_t space = theirs->control_length;
    theirs->control_length = 0;
    if (room && ours.msg_controllen > CMSG_LEN(0)) {
        size_t size = first->cmsg_len - CMSG_LEN(0);
        struct linux_addition *one = theirs->control;
        *one = (struct linux_addition){head + size, SOL_SOCKET, SCM_RIGHTS};
        memcpy(one->values, CMSG_DATA(first), size);
        size_t whole = (one->size + 7) & ~7ul;
        theirs->control_length = whole < space ? whole : space;
    }
    theirs->flags = ours.msg_flags;
    return length;
}

/* `sendmmsg` and `recvmmsg`: the name service of glibc asks for both kinds of addresses at once. */
static long messages(int fd, void *list, unsigned count, int flags, int send) {
    struct {
        struct linux_message message;
        unsigned length;
    } *next = list;
    for (unsigned i = 0; i < count; i++) {
        long length = message(fd, &next[i].message, flags, send);
        if (length < 0) return i ? (long)i : length;
        next[i].length = length;
        if (!send) flags |= MSG_DONTWAIT;
    }
    return count;
}

/* `linux -r`: programs see user 0, which some insist on. The file server still knows better. */
static int user(int ours) {
    return getenv("LINUX_USER_0") ? 0 : ours;
}

static long give_ids(int id, int *real, int *effective, int *saved) {
    *real = *effective = *saved = id;
    return 0;
}

/* `setfsuid` and `setfsgid` give the number before and no errors, so programs ask twice whether it
 * was changed. Rights are checked by the system at every file, as for `setuid`. */
static long change_file_id(int *now, int own, int wanted) {
    int before = *now < 0 ? own : *now;
    if (wanted >= 0 && (!user(getuid()) || wanted == own)) *now = wanted;
    return before;
}

/* Flags that a new descriptor cannot have. */
static int unknown_flags(long flags) {
    return (flags & ~(long)(O_NONBLOCK | O_CLOEXEC)) != 0;
}

/* User 0 has all the rights that Linux knows, others none. */
static long linux_capget(uint32_t *version, uint32_t *sets) {
    enum { FIRST = 0x19980330, SECOND = 0x20071026, THIRD = 0x20080522 };
    if (*version != FIRST && *version != SECOND && *version != THIRD) {
        *version = THIRD;
        return sets ? -EINVAL : 0;
    }
    if (!sets) return -EFAULT;
    uint32_t words[2] = {0xFFFFFFFF, 0x1FF};
    for (int i = 0; i < (*version == FIRST ? 1 : 2); i++) {
        sets[3 * i] = sets[3 * i + 1] = user(getuid()) ? 0 : words[i];
        sets[3 * i + 2] = 0;
    }
    return 0;
}

static unsigned long free_memory(void) {
    char text[1024];
    int fd = open("/proc/meminfo", O_RDONLY | O_CLOEXEC);
    ssize_t n = fd < 0 ? 0 : read(fd, text, sizeof text - 1);
    if (fd >= 0) close(fd);
    text[n > 0 ? n : 0] = 0;
    const char *line = strstr(text, "MemFree:");
    return line ? strtoul(line + 8, 0, 10) << 10 : 0;
}

/* `struct rusage` of Linux. */
#define RUSAGE_BYTES 144

static static int path_is(const char *path, const char *prefix) {
    size_t n = strlen(prefix);
    return !strncmp(path, prefix, n) && (!path[n] || path[n] == '/');
}

static long linux_statfs(const char *real, struct statfs *out) {
    /* Linux filesystem magic numbers expected by systemd / libmount / coreutils. */
    enum {
        PROC_SUPER_MAGIC = 0x9fa0,
        SYSFS_MAGIC = 0x62656572,
        TMPFS_MAGIC = 0x01021994,
        EXT4_SUPER_MAGIC = 0xef53,
    };
    const char *seen = seen_path(real);
    if (path_is(seen, "/proc")) {
        memset(out, 0, sizeof *out);
        out->f_type = PROC_SUPER_MAGIC;
        out->f_bsize = 4096;
        out->f_frsize = 4096;
        out->f_namelen = 255;
        return 0;
    }
    if (path_is(seen, "/sys")) {
        memset(out, 0, sizeof *out);
        out->f_type = SYSFS_MAGIC;
        out->f_bsize = 4096;
        out->f_frsize = 4096;
        out->f_namelen = 255;
        return 0;
    }
    if (path_is(seen, "/dev") || path_is(seen, "/tmp") || path_is(seen, "/run")) {
        if (statfs("/user", out) < 0) memset(out, 0, sizeof *out);
        out->f_type = TMPFS_MAGIC;
        out->f_bsize = 4096;
        out->f_frsize = 4096;
        out->f_namelen = 255;
        return 0;
    }
    if (statfs(real, out) < 0) return result(-1);
    if (!out->f_type) out->f_type = EXT4_SUPER_MAGIC;
    return 0;
}

long call(struct frame *f) {
    long a = f->rdi, b = f->rsi, c = f->rdx, d = f->r10, e = f->r8, g = f->r9;
#define P(n) ((void *)(uintptr_t)(n))
    switch (f->rax) {
    case 0: return result(read(a, P(b), c));
    case 1: return result(write(a, P(b), c));
    case 2: return linux_open(AT_FDCWD, P(a), b, c);
    case 3: return linux_close(a);
    case 4: return linux_stat(AT_FDCWD, P(a), P(b), 0);
    case 5: return linux_fstat(a, P(b));
    case 6: return linux_stat(AT_FDCWD, P(a), P(b), AT_SYMLINK_NOFOLLOW);
    case 7: return result(poll(P(a), b, c));
    case 8: return linux_seek(a, b, c);
    case 9: {
        int known = 0;
        long at = d & MAP_ANONYMOUS ? 0 : sound_mmap(e, b, g, &known);
        return known ? at : linux_mmap(a, b, c, d, e, g);
    }
    case 10: return linux_mprotect(a, b, c);
    case 11: return sound_munmap(a) ? 0 : linux_munmap(a, b);
    case 12: return linux_brk(a);
    case 13: return change_action(a, P(b), P(c));
    case 14: return change_mask(f, a, P(b), P(c));
    case 16: return linux_ioctl(a, b, P(c));
    case 17: return result(pread(a, P(b), c, d));
    case 18: return result(pwrite(a, P(b), c, d));
    case 19: return result(readv(a, P(b), c));
    case 20: return result(writev(a, P(b), c));
    case 21:
        if (is_sound(P(a))) return 0;
        return WITH_PATH(AT_FDCWD, P(a), access(real, b));
    case 22: return result(pipe(P(a)));
    case 23: return result(select(a, P(b), P(c), P(d), P(e)));
    case 24: return delta_call(1, 0, 0, 0, 0), 0; /* sched_yield */
    case 25: return linux_mremap(a, b, c, d);
    case 26: return linux_msync(a, b);
    case 27: return linux_mincore(a, b, P(c));
    case 28: return linux_madvise(a, b, c);
    case 29: return result(shmget(a, b, c));
    case 30: return result((long)shmat(a, P(b), c));
    case 31: return result(shmctl(a, b, P(c)));
    case 64: return result(semget(a, b, c));
    case 65: return delta_semop(a, P(b), c, -1);
    case 66: return delta_semctl(a, b, c, P(d));
    case 67: return result(shmdt(P(a)));
    case 68: return result(msgget(a, b));
    case 69: return delta_msgsnd(a, P(b), c, d);
    case 70: return delta_msgrcv(a, P(b), c, d, e);
    case 71: return result(msgctl(a, b, P(c)));
    case 220: return linux_semtimedop(a, P(b), c, P(d));
    case 32: {
        long copy = result(dup(a));
        if (copy >= 0) folder_copied(a, copy);
        return copy;
    }
    case 33:
    case 292: { /* dup2, dup3 */
        long copy = result(dup2(a, b));
        if (copy >= 0 && a != b) close_events(b);
        if (copy >= 0) folder_copied(a, copy);
        if (copy >= 0 && f->rax == 292 && (c & O_CLOEXEC)) fcntl(copy, F_SETFD, FD_CLOEXEC);
        return copy;
    }
    case 35: return result(nanosleep(P(a), P(b)));
    case 34: return result(pause());
    case 36: return result(getitimer(a, P(b)));
    case 38: return result(setitimer(a, P(b), P(c)));
    case 37: return alarm(a);
    case 39: return getpid();
    case 40: return c ? -EINVAL : copy_file(a, b, d); /* sendfile */
    case 41: return result(socket(a, b, c));
    case 42: {
        long answer;
        return drawing_connect(a, P(b), c, &answer) ? answer : result(connect(a, P(b), c));
    }
    case 43: return result(accept(a, P(b), P(c)));
    case 44: return result(sendto(a, P(b), c, d, P(e), g));
    case 45: return result(recvfrom(a, P(b), c, d, P(e), P(g)));
    case 46: return message(a, P(b), c, 1);
    case 47: return message(a, P(b), c, 0);
    case 48: return result(shutdown(a, b));
    case 49: return result(bind(a, P(b), c));
    case 50: return result(listen(a, b));
    case 51: return result(getsockname(a, P(b), P(c)));
    case 52: return result(getpeername(a, P(b), P(c)));
    case 53: return result(socketpair(a, b, c, P(d)));
    case 54: return result(setsockopt(a, b, c, P(d), e));
    case 55: return result(getsockopt(a, b, c, P(d), P(e)));
    case 56: return new_process(f, a, b, P(c), P(d), e);
    case 57: return new_process(f, 0, 0, 0, 0, 0);
    case 58: return new_process(f, 0, 0, 0, 0, 0);
    case 59: return linux_execve(P(a), P(b), P(c));
    case 60: end_thread(); /* fall through */
    case 231: save_mappings(); _exit(a);
    case 61: { /* wait4. What programs have used is not counted yet. */
        int status = 0;
        long child = linux_wait(a, &status, c, 0);
        if (b && child > 0) *(int *)P(b) = status;
        if (d) memset(P(d), 0, RUSAGE_BYTES);
        return child;
    }
    case 62: return result(kill(a, b));
    case 63: return name_system(P(a));
    case 72: {
        if (b == F_GETLK) {
            /* Nobody has a lock. TODO(TBA-15): real ones, two programs may change one file. */
            if ((uintptr_t)c < PAGE || (uintptr_t)c >= WIDE_END) return -EFAULT;
            *(short *)P(c) = 2; /* F_UNLCK */
            return 0;
        }
        long value = result(fcntl(a, b, c));
        if (value >= 0 && (b == F_DUPFD || b == F_DUPFD_CLOEXEC)) folder_copied(a, value);
        return value;
    }
    case 73: return 0; /* flock: TODO(TBA-15), two programs may change one file */
    case 74:
    case 75: {
        char real[PATH_LENGTH];
        if (folder_path(a, real)) return result(fsync(a));
        /* New names in a folder are changes like others. */
        sync();
        return 0;
    }
    case 76: return WITH_PATH(AT_FDCWD, P(a), truncate(real, b));
    case 77: return result(ftruncate(a, b));
    case 78: return linux_getdents(a, P(b), c, 1);
    case 85: return linux_open(AT_FDCWD, P(a), O_WRONLY | O_CREAT | O_TRUNC, b);
    case 79: return linux_getcwd(P(a), b);
    case 81: { /* fchdir */
        char real[PATH_LENGTH];
        long error = folder_path(a, real);
        return error ? error : result(chdir(real));
    }
    case 80: return WITH_PATH(AT_FDCWD, P(a), chdir(real));
    case 82: return linux_rename(AT_FDCWD, P(a), AT_FDCWD, P(b), 0);
    case 83: return make_folder(AT_FDCWD, P(a), b);
    case 84: return linux_unlink(AT_FDCWD, P(a), 1);
    case 86: return linux_link(AT_FDCWD, P(a), AT_FDCWD, P(b), 0);
    case 87: return linux_unlink(AT_FDCWD, P(a), 0);
    case 88: return linux_symlink(P(a), AT_FDCWD, P(b));
    case 89: return linux_readlink(AT_FDCWD, P(a), P(b), c);
    case 90: return WITH_PATH(AT_FDCWD, P(a), chmod(real, b));
    case 91:
    case 93: return 0; /* fchmod, fchown: every file has the rights of its folder */
    case 92:
    case 94:
    case 260: return 0; /* chown */
    case 95: return umask(a);
    case 96: new_time(); return result(gettimeofday(P(a), 0));
    case 97: /* getrlimit */
    case 302: { /* prlimit64 */
        uint64_t *out = f->rax == 97 ? P(b) : P(d);
        if (out) out[0] = out[1] = a == 3 || b == 3 ? 8ul << 20 : a == 7 || b == 7 ? 512 : ~0ul;
        return 0;
    }
    case 98: memset(P(b), 0, RUSAGE_BYTES); return 0; /* getrusage */
    case 100: { /* times */
        struct timespec now;
        if (a) memset(P(a), 0, 4 * sizeof(long));
        clock_gettime(CLOCK_MONOTONIC, &now);
        return now.tv_sec * 100 + now.tv_nsec / 10000000;
    }
    case 99: { /* sysinfo */
        struct {
            long uptime;
            unsigned long loads[3], total, free, shared, buffers, swap, free_swap;
            unsigned short processes, pad;
            unsigned long high, free_high;
            unsigned unit;
        } *out = P(a);
        struct timespec now;
        clock_gettime(CLOCK_MONOTONIC, &now);
        memset(out, 0, sizeof *out);
        out->uptime = now.tv_sec;
        out->total = sysconf(_SC_PHYS_PAGES) * PAGE;
        out->free = free_memory();
        out->unit = 1;
        return 0;
    }
    case 102:
    case 107: return user(getuid());
    case 104:
    case 108: return user(getgid());
    case 105:
    case 106:
    case 113:
    case 114:
    case 116:
    case 117:
    case 119: return 0; /* setuid and so on: checked by the system at every file */
    case 118: return give_ids(user(getuid()), P(a), P(b), P(c));
    case 120: return give_ids(user(getgid()), P(a), P(b), P(c));
    case 109: return result(setpgid(a, b));
    case 110: return getppid();
    case 111: return getpgrp();
    case 112: return result(setsid());
    case 115: return 0; /* getgroups: none */
    case 121: return result(getpgid(a));
    case 122: {
        static int file_user = -1;
        return change_file_id(&file_user, user(getuid()), a);
    }
    case 123: {
        static int file_group = -1;
        return change_file_id(&file_group, user(getgid()), a);
    }
    case 124: return getpgrp();
    case 125: return linux_capget(P(a), P(b));
    case 126: return user(getuid()) ? -EPERM : 0; /* capset */
    case 130: return result(sigsuspend(&(sigset_t){*(unsigned long *)P(a) << 1}));
    case 131: return 0; /* sigaltstack */
    case 133: return linux_mknod(AT_FDCWD, P(a), b);
    case 259: return linux_mknod(a, P(b), c);
    case 135: { /* personality: kept, but everything stays as it is */
        static unsigned kept;
        unsigned before = kept;
        if ((unsigned)a != ~0u) kept = a;
        return before;
    }
    case 142: return 0; /* sched_setparam: only a wish */
    case 143: *(int *)P(b) = 0; return 0;
    case 146:
    case 147: return linux_priority(a, f->rax == 146);
    case 148: *(struct timespec *)P(b) = (struct timespec){0, 10000000}; return 0;
    case 149:
    case 150:
    case 151:
    case 152:
    case 325: return 0; /* mlock and so on: only wishes */
    case 160: return 0; /* setrlimit, as prlimit64 */
    case 187: return 0; /* readahead */
    case 247: {
        long error = linux_waitid(a, b, P(c), d);
        if (e) memset(P(e), 0, RUSAGE_BYTES);
        return error;
    }
    case 295: return linux_parts(a, P(b), c, d < 0 ? -2 : d, 0, 0);
    case 296: return linux_parts(a, P(b), c, d < 0 ? -2 : d, 0, 1);
    case 327: return linux_parts(a, P(b), c, d, g, 0);
    case 328: return linux_parts(a, P(b), c, d, g, 1);
    case 309: /* getcpu */
        if (a) *(unsigned *)P(a) = 0;
        if (b) *(unsigned *)P(b) = 0;
        return 0;
    case 326: return linux_copy_range(a, P(b), c, P(d), e, g);
    case 332: return linux_statx(a, P(b), c, d, P(e));
    case 140: return 20; /* getpriority: 20 - 0 */
    case 141:
    case 144: return 0; /* setpriority, sched_setscheduler: only wishes */
    case 145: return 0; /* sched_getscheduler */
    case 251: /* ioprio_set */
    case 252: { /* ioprio_get: class in the bits from 13 on, 0 to 3, and level. Only remembered. */
        static int wished;
        if (a < 1 || a > 3) return -EINVAL;
        if (f->rax == 252) return wished;
        if (c < 0 || c >> 13 > 3 || (c & 0x1FFF) > 7) return -EINVAL;
        wished = c;
        return 0;
    }
    case 137: {
        char real[PATH_LENGTH];
        long kind = find_file(AT_FDCWD, P(a), 1, real);
        if (kind < 0) return kind;
        if (kind == MISSING) return -ENOENT;
        return linux_statfs(real, P(b));
    }
    case 138: { /* fstatfs; the structure is the same */
        char real[PATH_LENGTH];
        if (!folder_path(a, real)) return linux_statfs(real, P(b));
        struct statfs *out = P(b);
        if (fstatfs(a, out) < 0) return result(-1);
        if (!out->f_type) out->f_type = 0xef53;
        return 0;
    }
    case 157: { /* prctl */
        enum { SET_NAME = 15, GET_NAME, GET_SECCOMP = 21, SET_SECCOMP };
        if (a == SET_NAME || a == GET_NAME) return own_name(P(b), a == SET_NAME);
        return a == GET_SECCOMP || a == SET_SECCOMP ? -EINVAL : 0;
    }
    /* seccomp: as Linux built without filters. A program must not believe that it has locked itself
     * in; libseccomp, and with it man-db, goes on without a filter. */
    case 317: return -EINVAL;
    case 272: return unshare_parts(a);
    case 303: { /* name_to_handle_at: our disks have no lasting names for files. */
        enum { NO_FOLLOW = 0x100, FOLLOW = 0x400, EMPTY = 0x1000 };
        struct linux_stat info;
        if (e & ~(unsigned long)(FOLLOW | EMPTY)) return -EINVAL;
        long error = linux_stat(a, P(b), &info, (e & EMPTY) | (e & FOLLOW ? 0 : NO_FOLLOW));
        return error ? error : -EOPNOTSUPP;
    }
    case 304: return -ESTALE; /* open_by_handle_at: so nobody can have one */
    case 308: return fcntl(a, F_GETFD) < 0 ? -EBADF : -EINVAL; /* setns */
    case 158: { /* arch_prctl */
        enum { SET_GS = 0x1001, SET_FS };
        if (a != SET_FS && a != SET_GS) return -EINVAL;
        return delta_call(FOREIGN, FOREIGN_THREAD_POINTER, b, a == SET_GS, 0);
    }
    case 162: sync(); return 0;
    case 186: return delta_call(GET_TID, 0, 0, 0, 0);
    case 200: return result(kill(getpid(), b)); /* tkill: any thread may take the signal */
    case 201: { /* time */
        long now = time(0);
        if (a) *(long *)P(a) = now;
        return now;
    }
    case 202: return linux_futex(P(a), b, c, P(d));
    case 203: return 0;
    case 204: /* sched_getaffinity: one processor: threads work, but system calls wait
               * for each other */
        if (b < 8) return -EINVAL;
        *(uint64_t *)P(c) = 1;
        return 8;
    case 217: return linux_getdents(a, P(b), c, 0);
    case 218: set_clear_address(P(a)); return delta_call(GET_TID, 0, 0, 0, 0);
    case 221: return 0;        /* fadvise64 */
    case 213: return result(epoll_create(a));
    case 228:
        /* 5, 8 and 11 are other names for the time of day; there is no 10 and nothing after 11. */
        if ((int)a == 10 || (int)a > 11) return -EINVAL;
        if (a == 5 || a == 8 || a == 11) a = 0;
        if (a == 0) new_time();
        return result(clock_gettime(a, P(b)));
    case 229: { /* clock_getres */
        struct timespec *out = P(b);
        if (out) *out = (struct timespec){0, 1000000};
        return 0;
    }
    case 230: { /* clock_nanosleep */
        struct timespec wanted = *(struct timespec *)P(c), now;
        if (b & 1) {
            if (clock_gettime(a, &now)) return result(-1);
            wanted.tv_sec -= now.tv_sec;
            wanted.tv_nsec -= now.tv_nsec;
            if (wanted.tv_nsec < 0) wanted.tv_nsec += 1000000000, wanted.tv_sec--;
            if (wanted.tv_sec < 0) return 0;
        }
        return result(nanosleep(&wanted, P(d)));
    }
    case 234: return result(kill(a, c)); /* tgkill */
    case 132:
    case 235:
    case 261:
    case 280: return 0; /* utime, utimes, futimesat, utimensat: files get the time when they are written */
    case 253: return result(inotify_init1(0));
    case 294: return result(inotify_init1(a));
    case 254: return linux_watch(a, P(b), c);
    case 255: return result(inotify_rm_watch(a, b));
    case 257: return linux_open(a, P(b), c, d);
    case 258: return make_folder(a, P(b), c);
    case 262: return linux_stat(a, P(b), P(c), d);
    case 263: return linux_unlink(a, P(b), c & AT_REMOVEDIR);
    case 264: return linux_rename(a, P(b), c, P(d), 0);
    case 265: return linux_link(a, P(b), c, P(d), e & 0x400);
    case 266: return linux_symlink(P(a), b, P(c));
    case 267: return linux_readlink(a, P(b), P(c), d);
    case 452: /* fchmodat2 */
    case 268: return WITH_PATH(a, P(b), chmod(real, c));
    case 269:
    case 439:
        if (is_sound(P(b))) return 0;
        return WITH_PATH(a, P(b), access(real, c));
    case 270: { /* pselect6 */
        struct timespec *limit = P(e);
        struct timeval time;
        if (limit) time = (struct timeval){limit->tv_sec, limit->tv_nsec / 1000};
        return result(select(a, P(b), P(c), P(d), limit ? &time : 0));
    }
    case 271: return wait_until(P(a), b, P(c));
    case 277: return 0; /* sync_file_range: only advice to begin with writing */
    case 306: sync(); return 0; /* syncfs */
    case 285: return -EOPNOTSUPP;      /* fallocate */
    case 288: return result(accept4(a, P(b), P(c), d));
    case 299: return messages(a, P(b), c, d, 0);
    case 307: return messages(a, P(b), c, d, 1);
    case 273: return 0; /* set_robust_list */
    case 232: return linux_epoll_wait(a, P(b), c, (int)d, 0);
    case 233: return linux_epoll_ctl(a, b, c, P(d));
    case 281: return linux_epoll_wait(a, P(b), c, (int)d, P(e));
    case 441: { /* epoll_pwait2 */
        const struct timespec *limit = P(d);
        long ms = limit ? limit->tv_sec * 1000 + (limit->tv_nsec + 999999) / 1000000 : -1;
        return linux_epoll_wait(a, P(b), c, ms, P(e));
    }
    case 291: return a & ~(long)O_CLOEXEC ? -EINVAL : result(epoll_create1(a));
    case 283: return unknown_flags(b) ? -EINVAL : result(timerfd_create(a, b));
    case 286: return result(timerfd_settime(a, b, P(c), P(d)));
    case 287: return result(timerfd_gettime(a, P(b)));
    case 284: return result(eventfd(a, 0));
    case 290: return unknown_flags(b & ~EFD_SEMAPHORE) ? -EINVAL : result(eventfd(a, b));
    case 293: return result(pipe2(P(a), b));
    case 316: return linux_rename(a, P(b), c, P(d), e);
    case 319: return linux_memfd(P(a), b);
    case 334:
    case 435: return -ENOSYS; /* rseq and clone3: the C library has another way */
    case 436: return linux_close_range(a, b, c);
    case 318: return result(getrandom(P(a), b, c));
#ifdef __x86_64__
    case GRAPHICS_CALL: return graphics_call(a, P(b));
#endif
    }
    if (f->rax >= 188 && f->rax <= 199) return -EOPNOTSUPP; /* extended attributes of files */
    if (getenv("LINUX_TRACE")) dprintf(2, "linux: system call %lu is missing\n", f->rax);
    return -ENOSYS;
}

/* Calls that wait and need no lock: they use nothing that others change. */
static int runs_alone(long number) {
    /* The libraries have locks of their own, and one thread may wait there for another. */
    if (number == GRAPHICS_CALL) return 1;
    static const short list[] = {7,   23,  24,  34,  35,  60,  61,  65,  69,  70,  130, 202, 220,
                                 230, 232, 247, 270, 271, 281, 441};
    for (size_t i = 0; i < sizeof list / sizeof *list; i++)
        if (list[i] == number) return 1;
    return 0;
}

/* files.rs of libdelta-posix */
extern int delta_is_file(int fd);

/* Whether a call may use files, or things that calls about files change while they wait. */
static int uses_files(const struct frame *f) {
    enum { GET_PRIVATE = 1, SET_FLAGS = 4 };
    switch (f->rax) {
    case 0:
    case 1:
    case 3:
    case 16:
    case 19:
    case 20: return delta_is_file(f->rdi);
    case 72: return (int)f->rsi < GET_PRIVATE || (int)f->rsi > SET_FLAGS || delta_is_file(f->rdi);
    case 9: return !(f->r10 & MAP_ANONYMOUS);
    case 11: return maps_file(f->rdi, f->rsi);
    /* With descriptors, which may be files. */
    case 46: return ((const struct linux_message *)f->rsi)->control_length != 0;
    }
    /* Memory, sockets, events, signals and the time. */
    static const short others[] = {10, 12, 13,  14,  28,  39,  43,  44,  45,  47,  96,  98,
                                   131, 186, 213, 228, 233, 283, 286, 287, 288, 290, 291, 299};
    for (size_t i = 0; i < sizeof others / sizeof *others; i++)
        if (others[i] == f->rax) return 0;
    return 1;
}

void linux_call(struct frame *frame) {
    long number = frame->rax, answer;
    if (drawing_used && drawing_call(frame, &answer)) {
        frame->rax = answer;
        return;
    }
    int locked = threads_used && !runs_alone(number);
    int about_files = locked && uses_files(frame);
    if (locked) {
        if (about_files) lock_files();
        lock_for(frame);
        /* Another thread may have changed what the descriptor is. */
        if (!about_files && uses_files(frame)) {
            unlock_calls();
            about_files = 1;
            lock_files();
            lock_for(frame);
        }
        locked = clean_threads();
    }
    frame->rax = call(frame);
    if (sound_used) tidy_stack(frame, number);
    const char *trace = getenv("LINUX_TRACE");
    if (trace && *trace == '2')
        dprintf(2, "linux %d.%ld: %ld(%lx, %lx, %lx, %lx) = %ld %s\n", (int)getpid(),
                delta_call(GET_TID, 0, 0, 0, 0), number, (long)frame->rdi, (long)frame->rsi,
                (long)frame->rdx, (long)frame->r10, (long)frame->rax,
                number == 257 && frame->rsi ? (const char *)frame->rsi : "");
    if (locked && threads_used) unlock_calls();
    if (about_files && has_files()) unlock_files();
}
