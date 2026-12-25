/* The system calls of Linux on x86_64, by their numbers. */
#include "linux.h"

#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/random.h>
#include <sys/select.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/time.h>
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

/* `fork`, `vfork` and `clone` for new processes. Threads come later. */
static long new_process(struct frame *frame, unsigned long flags, uintptr_t stack,
                        int *parent_id, int *child_id, uintptr_t thread_pointer) {
    enum { VM = 0x100, VFORK = 0x4000, SET_POINTER = 0x80000, PARENT = 0x100000, CHILD = 0x1000000 };
    if ((flags & VM) && !(flags & VFORK)) return -ENOSYS;
    int child = fork();
    if (child < 0) return result(-1);
    if (child) {
        if (flags & PARENT) *parent_id = child;
        return child;
    }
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

static long read_link(int folder, const char *path, char *out, size_t size) {
    extern char program_path[PATH_LENGTH];
    char real[PATH_LENGTH];
    if (!strcmp(path, "/proc/self/exe")) {
        size_t length = strlen(program_path);
        if (length > size) length = size;
        memcpy(out, program_path, length);
        return length;
    }
    long error = real_path(folder, path, real);
    return error ? error : result(readlink(real, out, size));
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
        long wrong = real_path(folder, path, real);                                                \
        wrong ? wrong : result(call);                                                              \
    })

static long rename_at(int folder, const char *from, int new_folder, const char *to) {
    char real[PATH_LENGTH];
    long error = real_path(new_folder, to, real);
    if (error) return error;
    char *target = real;
    return ({
        char source[PATH_LENGTH];
        long wrong = real_path(folder, from, source);
        wrong ? wrong : result(rename(source, target));
    });
}

static long unlink_at(int folder, const char *path, int flags) {
    return WITH_PATH(folder, path, flags & AT_REMOVEDIR ? rmdir(real) : unlink(real));
}

static long call(struct frame *f) {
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
    case 8: return result(lseek(a, b, c));
    case 9: return linux_mmap(a, b, c, d, e, g);
    case 10: return linux_mprotect(a, b, c);
    case 11: return linux_munmap(a, b);
    case 12: return linux_brk(a);
    case 13: return change_action(a, P(b), P(c));
    case 14: return change_mask(f, a, P(b), P(c));
    case 16: return linux_ioctl(a, b, P(c));
    case 17: return result(pread(a, P(b), c, d));
    case 18: return result(pwrite(a, P(b), c, d));
    case 19: return result(readv(a, P(b), c));
    case 20: return result(writev(a, P(b), c));
    case 21: return WITH_PATH(AT_FDCWD, P(a), access(real, b));
    case 22: return result(pipe(P(a)));
    case 23: return result(select(a, P(b), P(c), P(d), P(e)));
    case 24: return delta_call(1, 0, 0, 0, 0), 0; /* sched_yield */
    case 25: return linux_mremap(a, b, c, d);
    case 28: return 0; /* madvise: only advice */
    case 32: {
        long copy = result(dup(a));
        if (copy >= 0) folder_copied(a, copy);
        return copy;
    }
    case 33:
    case 292: { /* dup2, dup3 */
        long copy = result(dup2(a, b));
        if (copy >= 0) folder_copied(a, copy);
        if (copy >= 0 && f->rax == 292 && (c & O_CLOEXEC)) fcntl(copy, F_SETFD, FD_CLOEXEC);
        return copy;
    }
    case 35: return result(nanosleep(P(a), P(b)));
    case 37: return alarm(a);
    case 39: return getpid();
    case 40: return c ? -EINVAL : copy_file(a, b, d); /* sendfile */
    case 41: return result(socket(a, b, c));
    case 42: return result(connect(a, P(b), c));
    case 44: return result(sendto(a, P(b), c, d, P(e), g));
    case 45: return result(recvfrom(a, P(b), c, d, P(e), P(g)));
    case 48: return result(shutdown(a, b));
    case 49: return result(bind(a, P(b), c));
    case 50: return result(listen(a, b));
    case 53: return result(socketpair(a, b, c, P(d)));
    case 56: return new_process(f, a, b, P(c), P(d), e);
    case 57: return new_process(f, 0, 0, 0, 0, 0);
    case 58: return new_process(f, 0, 0, 0, 0, 0);
    case 59: return linux_execve(P(a), P(b), P(c));
    case 60:
    case 231: _exit(a);
    case 61: return result(waitpid(a, P(b), c)); /* wait4, without the use of resources */
    case 62: return result(kill(a, b));
    case 63: return name_system(P(a));
    case 72: {
        long value = result(fcntl(a, b, c));
        if (value >= 0 && (b == F_DUPFD || b == F_DUPFD_CLOEXEC)) folder_copied(a, value);
        return value;
    }
    case 74:
    case 75: return result(fsync(a));
    case 77: return result(ftruncate(a, b));
    case 79: return linux_getcwd(P(a), b);
    case 80: return WITH_PATH(AT_FDCWD, P(a), chdir(real));
    case 82: return rename_at(AT_FDCWD, P(a), AT_FDCWD, P(b));
    case 83: return WITH_PATH(AT_FDCWD, P(a), mkdir(real, b));
    case 84: return unlink_at(AT_FDCWD, P(a), AT_REMOVEDIR);
    case 87: return unlink_at(AT_FDCWD, P(a), 0);
    case 89: return read_link(AT_FDCWD, P(a), P(b), c);
    case 90: return WITH_PATH(AT_FDCWD, P(a), chmod(real, b));
    case 91:
    case 93: return 0; /* fchmod, fchown: every file has the rights of its folder */
    case 92:
    case 94:
    case 260: return 0; /* chown */
    case 95: return umask(a);
    case 96: return result(gettimeofday(P(a), 0));
    case 97: /* getrlimit */
    case 302: { /* prlimit64 */
        uint64_t *out = f->rax == 97 ? P(b) : P(d);
        if (out) out[0] = out[1] = a == 3 || b == 3 ? 8ul << 20 : a == 7 || b == 7 ? 256 : ~0ul;
        return 0;
    }
    case 102:
    case 107: return getuid();
    case 104:
    case 108: return getgid();
    case 105:
    case 106: return 0; /* setuid, setgid: checked by the system at every file */
    case 109: return result(setpgid(a, b));
    case 110: return getppid();
    case 111: return getpgrp();
    case 112: return result(setsid());
    case 115: return 0; /* getgroups: none */
    case 121: return result(getpgid(a));
    case 124: return getpgrp();
    case 130: return result(sigsuspend(&(sigset_t){*(unsigned long *)P(a) << 1}));
    case 131: return 0; /* sigaltstack */
    case 157: return 0; /* prctl */
    case 158: { /* arch_prctl */
        enum { SET_FS = 0x1002 };
        return a == SET_FS ? delta_call(FOREIGN, FOREIGN_THREAD_POINTER, b, 0, 0) : -EINVAL;
    }
    case 186: return getpid(); /* gettid */
    case 200: return result(kill(a, b)); /* tkill */
    case 201: { /* time */
        long now = time(0);
        if (a) *(long *)P(a) = now;
        return now;
    }
    case 202: return 0; /* futex: nobody else could hold the lock */
    case 203: return 0;
    case 217: return linux_getdents(a, P(b), c);
    case 218: return getpid(); /* set_tid_address */
    case 221: return 0;        /* fadvise64 */
    case 228: return result(clock_gettime(a, P(b)));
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
    case 234: return result(kill(b, c)); /* tgkill */
    case 235:
    case 280: return 0; /* utimes, utimensat: files get the time when they are written */
    case 257: return linux_open(a, P(b), c, d);
    case 258: return WITH_PATH(a, P(b), mkdir(real, c));
    case 262: return linux_stat(a, P(b), P(c), d);
    case 263: return unlink_at(a, P(b), c);
    case 264: return rename_at(a, P(b), c, P(d));
    case 267: return read_link(a, P(b), P(c), d);
    case 268: return WITH_PATH(a, P(b), chmod(real, c));
    case 269:
    case 439: return WITH_PATH(a, P(b), access(real, c));
    case 270: { /* pselect6 */
        struct timespec *limit = P(e);
        struct timeval time;
        if (limit) time = (struct timeval){limit->tv_sec, limit->tv_nsec / 1000};
        return result(select(a, P(b), P(c), P(d), limit ? &time : 0));
    }
    case 271: return wait_until(P(a), b, P(c));
    case 273: return 0; /* set_robust_list */
    case 293: return result(pipe2(P(a), b));
    case 316: return e ? -EINVAL : rename_at(a, P(b), c, P(d));
    case 318: return result(getrandom(P(a), b, c));
    }
    if (f->rax >= 188 && f->rax <= 199) return -EOPNOTSUPP; /* extended attributes of files */
    if (getenv("LINUX_TRACE")) dprintf(2, "linux: system call %lu is missing\n", f->rax);
    return -ENOSYS;
}

void linux_call(struct frame *frame) {
    long number = frame->rax;
    frame->rax = call(frame);
    const char *trace = getenv("LINUX_TRACE");
    if (trace && *trace == '2')
        dprintf(2, "linux: %ld(%lx, %lx, %lx) = %ld\n", number, (long)frame->rdi, (long)frame->rsi,
                (long)frame->rdx, (long)frame->rax);
}
