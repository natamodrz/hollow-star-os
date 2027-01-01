/* More of POSIX for ported Unix programs (BusyBox, Bash): jumps, options, patterns, users,
 * limits and small string functions (libdelta-posix, LGPL-2.1-or-later).
 *
 * Hollow Star OS has one user (root), no file modes or links yet, and no floating point. Calls
 * that cannot do anything useful succeed quietly when nothing is lost (chmod, chown, utimes)
 * and fail with ENOSYS otherwise (link, symlink, mknod). */
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <fnmatch.h>
#include <getopt.h>
#include <glob.h>
#include <grp.h>
#include <libgen.h>
#include <poll.h>
#include <sys/ipc.h>
#include <sys/select.h>
#include <strings.h>
#include <pwd.h>
#include <sched.h>
#include <setjmp.h>
#include <signal.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/resource.h>
#include <sys/stat.h>
#include <sys/time.h>
#include <sys/times.h>
#include <sys/utsname.h>
#include <time.h>
#include <unistd.h>

/* setjmp and longjmp keep the registers that a call must keep, the stack pointer after the
 * return and the return address. */
#if defined(__x86_64__)
__asm__(".text\n"
        ".globl setjmp\n.globl _setjmp\n"
        "setjmp:\n_setjmp:\n"
        "  mov %rbx, 0(%rdi)\n  mov %rbp, 8(%rdi)\n  mov %r12, 16(%rdi)\n"
        "  mov %r13, 24(%rdi)\n  mov %r14, 32(%rdi)\n  mov %r15, 40(%rdi)\n"
        "  lea 8(%rsp), %rdx\n  mov %rdx, 48(%rdi)\n  mov (%rsp), %rdx\n  mov %rdx, 56(%rdi)\n"
        "  xor %eax, %eax\n  ret\n"
        ".globl longjmp\n.globl _longjmp\n"
        "longjmp:\n_longjmp:\n"
        "  mov %esi, %eax\n  test %eax, %eax\n  jnz 1f\n  inc %eax\n1:\n"
        "  mov 0(%rdi), %rbx\n  mov 8(%rdi), %rbp\n  mov 16(%rdi), %r12\n"
        "  mov 24(%rdi), %r13\n  mov 32(%rdi), %r14\n  mov 40(%rdi), %r15\n"
        "  mov 48(%rdi), %rsp\n  jmp *56(%rdi)\n");
#else
__asm__(".text\n"
        ".globl setjmp\n.globl _setjmp\n"
        "setjmp:\n_setjmp:\n"
        "  mov 4(%esp), %eax\n"
        "  mov %ebx, 0(%eax)\n  mov %esi, 4(%eax)\n  mov %edi, 8(%eax)\n  mov %ebp, 12(%eax)\n"
        "  lea 4(%esp), %ecx\n  mov %ecx, 16(%eax)\n  mov (%esp), %ecx\n  mov %ecx, 20(%eax)\n"
        "  xor %eax, %eax\n  ret\n"
        ".globl longjmp\n.globl _longjmp\n"
        "longjmp:\n_longjmp:\n"
        "  mov 4(%esp), %edx\n  mov 8(%esp), %eax\n  test %eax, %eax\n  jnz 1f\n  inc %eax\n1:\n"
        "  mov 0(%edx), %ebx\n  mov 4(%edx), %esi\n  mov 8(%edx), %edi\n  mov 12(%edx), %ebp\n"
        "  mov 16(%edx), %esp\n  jmp *20(%edx)\n");
#endif

/* Options. Setting optind to 0 starts again, as in GNU. */
char *optarg;
int optind = 1, opterr = 1, optopt;
static int option_place;

int getopt(int argc, char *const argv[], const char *options) {
    if (optind == 0) {
        optind = 1;
        option_place = 0;
    }
    optarg = NULL;
    if (option_place == 0) {
        if (optind >= argc || !argv[optind] || argv[optind][0] != '-' || !argv[optind][1])
            return -1;
        if (strcmp(argv[optind], "--") == 0) {
            optind++;
            return -1;
        }
        option_place = 1;
    }
    const char *word = argv[optind];
    int c = (unsigned char)word[option_place++];
    const char *colon = options[0] == ':' ? options + 1 : options;
    const char *found = c == ':' ? NULL : strchr(colon, c);
    if (!word[option_place]) {
        optind++;
        option_place = 0;
    }
    if (!found) {
        optopt = c;
        if (opterr && options[0] != ':') fprintf(stderr, "%s: unknown option -%c\n", argv[0], c);
        return '?';
    }
    if (found[1] == ':') {
        if (option_place) {
            optarg = (char *)word + option_place;
            optind++;
            option_place = 0;
        } else if (found[2] == ':') {
            /* An optional argument must be in the same word. */
        } else if (optind < argc) {
            optarg = argv[optind++];
        } else {
            optopt = c;
            if (options[0] == ':') return ':';
            if (opterr) fprintf(stderr, "%s: option -%c needs a value\n", argv[0], c);
            return '?';
        }
    }
    return c;
}

/* Long options: --name, --name=value and --name value, then the short ones. */
int getopt_long(int argc, char *const argv[], const char *options, const struct option *longs,
                int *index) {
    if (optind == 0) {
        optind = 1;
        option_place = 0;
    }
    if (option_place == 0 && optind < argc && argv[optind] && argv[optind][0] == '-' &&
        argv[optind][1] == '-' && argv[optind][2]) {
        const char *word = argv[optind] + 2;
        const char *equals = strchr(word, '=');
        size_t length = equals ? (size_t)(equals - word) : strlen(word);
        const struct option *found = NULL;
        int matches = 0;
        for (const struct option *o = longs; o && o->name; o++) {
            if (strncmp(o->name, word, length) != 0) continue;
            if (strlen(o->name) == length) {
                found = o;
                matches = 1;
                break;
            }
            found = o;
            matches++;
        }
        optind++;
        if (matches != 1) {
            if (opterr) fprintf(stderr, "%s: %s option --%.*s\n", argv[0],
                                matches ? "ambiguous" : "unknown", (int)length, word);
            optopt = 0;
            return '?';
        }
        if (index) *index = (int)(found - longs);
        optarg = NULL;
        if (found->has_arg != no_argument) {
            if (equals) {
                optarg = (char *)equals + 1;
            } else if (found->has_arg == required_argument) {
                if (optind >= argc) {
                    if (opterr) fprintf(stderr, "%s: option --%s needs a value\n", argv[0], found->name);
                    optopt = found->val;
                    return options[0] == ':' ? ':' : '?';
                }
                optarg = argv[optind++];
            }
        } else if (equals) {
            if (opterr) fprintf(stderr, "%s: option --%s takes no value\n", argv[0], found->name);
            optopt = found->val;
            return '?';
        }
        if (found->flag) {
            *found->flag = found->val;
            return 0;
        }
        return found->val;
    }
    return getopt(argc, argv, options);
}

int getopt_long_only(int argc, char *const argv[], const char *options,
                     const struct option *longs, int *index) {
    return getopt_long(argc, argv, options, longs, index);
}

/* Shell patterns: *, ?, [abc], [a-z], [!x] and \ escapes. */
static int class_matches(const char **pattern, int c, int flags) {
    const char *p = *pattern;
    int negate = *p == '!' || *p == '^';
    if (negate) p++;
    int matched = 0, first = 1;
    while (*p && (first || *p != ']')) {
        first = 0;
        int low = (unsigned char)*p++;
        if (low == '\\' && !(flags & FNM_NOESCAPE) && *p) low = (unsigned char)*p++;
        int high = low;
        if (*p == '-' && p[1] && p[1] != ']') {
            p++;
            high = (unsigned char)*p++;
            if (high == '\\' && !(flags & FNM_NOESCAPE) && *p) high = (unsigned char)*p++;
        }
        if (flags & FNM_CASEFOLD) {
            int lower = c | 0x20;
            if (lower >= (low | 0x20) && lower <= (high | 0x20)) matched = 1;
        }
        if (c >= low && c <= high) matched = 1;
    }
    if (*p != ']') return -1;
    *pattern = p + 1;
    return matched != negate;
}

static int match_here(const char *pattern, const char *name, int flags, int start) {
    for (;;) {
        int c = (unsigned char)*pattern++;
        int leading_dot = (flags & FNM_PERIOD) && *name == '.' &&
                          (start || ((flags & FNM_PATHNAME) && name[-1] == '/'));
        switch (c) {
        case 0:
            return *name == 0 || ((flags & FNM_LEADING_DIR) && *name == '/') ? 0 : FNM_NOMATCH;
        case '?':
            if (!*name || ((flags & FNM_PATHNAME) && *name == '/') || leading_dot) return FNM_NOMATCH;
            name++;
            break;
        case '*':
            if (leading_dot) return FNM_NOMATCH;
            while (*pattern == '*') pattern++;
            for (;; name++) {
                if (match_here(pattern, name, flags, 0) == 0) return 0;
                if (!*name || ((flags & FNM_PATHNAME) && *name == '/')) return FNM_NOMATCH;
            }
        case '[': {
            if (!*name || ((flags & FNM_PATHNAME) && *name == '/') || leading_dot) return FNM_NOMATCH;
            int result = class_matches(&pattern, (unsigned char)*name, flags);
            if (result < 0) {
                if (*name != '[') return FNM_NOMATCH;
            } else if (!result) {
                return FNM_NOMATCH;
            }
            name++;
            break;
        }
        case '\\':
            if (!(flags & FNM_NOESCAPE) && *pattern) c = (unsigned char)*pattern++;
            /* fall through */
        default: {
            int n = (unsigned char)*name;
            if (flags & FNM_CASEFOLD) {
                if ((c | 0x20) != (n | 0x20) || !n) return FNM_NOMATCH;
            } else if (c != n) {
                return FNM_NOMATCH;
            }
            name++;
        }
        }
        start = 0;
    }
}

int fnmatch(const char *pattern, const char *name, int flags) {
    return match_here(pattern, name, flags, 1);
}

/* Patterns in the last part of a path only; earlier parts are taken as written. */
static int compare_names(const void *a, const void *b) {
    return strcmp(*(char *const *)a, *(char *const *)b);
}

static int glob_add(glob_t *found, const char *path) {
    char **more = realloc(found->gl_pathv, (found->gl_offs + found->gl_pathc + 2) * sizeof(char *));
    if (!more) return GLOB_NOSPACE;
    found->gl_pathv = more;
    char *copy = strdup(path);
    if (!copy) return GLOB_NOSPACE;
    more[found->gl_offs + found->gl_pathc++] = copy;
    more[found->gl_offs + found->gl_pathc] = NULL;
    return 0;
}

int glob(const char *pattern, int flags, int (*error)(const char *, int), glob_t *found) {
    if (!(flags & GLOB_APPEND)) {
        found->gl_pathc = 0;
        found->gl_pathv = NULL;
        if (!(flags & GLOB_DOOFFS)) found->gl_offs = 0;
        found->gl_pathv = calloc(found->gl_offs + 1, sizeof(char *));
        if (!found->gl_pathv) return GLOB_NOSPACE;
    }
    size_t before = found->gl_pathc;
    const char *slash = strrchr(pattern, '/');
    const char *last = slash ? slash + 1 : pattern;
    if (!strpbrk(last, "*?[")) {
        struct stat info;
        if (stat(pattern, &info) == 0 || (flags & GLOB_NOCHECK)) return glob_add(found, pattern);
        return GLOB_NOMATCH;
    }
    char folder[512];
    size_t length = slash ? (size_t)(slash - pattern) : 0;
    if (length >= sizeof folder) return GLOB_NOSPACE;
    memcpy(folder, pattern, length);
    folder[length] = 0;
    DIR *dir = opendir(slash ? (length ? folder : "/") : ".");
    if (!dir) {
        if ((error && error(folder, errno)) || (flags & GLOB_ERR)) return GLOB_ABORTED;
    } else {
        struct dirent *entry;
        while ((entry = readdir(dir))) {
            if (fnmatch(last, entry->d_name, FNM_PERIOD) != 0) continue;
            char path[768];
            snprintf(path, sizeof path, "%s%s%s", folder, slash ? "/" : "", entry->d_name);
            if (glob_add(found, path)) {
                closedir(dir);
                return GLOB_NOSPACE;
            }
        }
        closedir(dir);
    }
    if (found->gl_pathc == before) {
        if (flags & GLOB_NOCHECK) return glob_add(found, pattern);
        return GLOB_NOMATCH;
    }
    if (!(flags & GLOB_NOSORT))
        qsort(found->gl_pathv + found->gl_offs + before, found->gl_pathc - before, sizeof(char *),
              compare_names);
    return 0;
}

void globfree(glob_t *found) {
    if (!found->gl_pathv) return;
    for (size_t i = 0; i < found->gl_pathc; i++) free(found->gl_pathv[found->gl_offs + i]);
    free(found->gl_pathv);
    found->gl_pathv = NULL;
    found->gl_pathc = 0;
}

/* The only user and group. */
static struct passwd root_user = {"root", "x", 0, 0, "root", "/user", "/system/bin/bash"};
static char *root_members[] = {NULL};
static struct group root_group = {"root", "x", 0, root_members};
static int user_listed, group_listed;

/* The folder of the account, as the terminal says. */
static struct passwd *root(void) {
    char *home = getenv("HOME");
    if (home && *home) root_user.pw_dir = home;
    return &root_user;
}

struct passwd *getpwnam(const char *name) { return strcmp(name, "root") ? NULL : root(); }

/* Accounts have user numbers while they are logged in: `/proc/users` has them in the order of the
 * names in `/proc/logins`. Programs see them as the owners of folders in `/proc`; for themselves
 * they are root. */
static struct passwd *logged_in(uid_t uid) {
    static char name[33], home[sizeof name + 6];
    static struct passwd user = {name, "x", 0, 0, name, home, "/system/bin/bash"};
    char number[16];
    int found = 0;
    FILE *names = fopen("/proc/logins", "r"), *numbers = fopen("/proc/users", "r");
    while (!found && names && numbers && fgets(name, sizeof name, names) &&
           fgets(number, sizeof number, numbers)) {
        found = strtoul(number, NULL, 10) == uid;
    }
    if (names) fclose(names);
    if (numbers) fclose(numbers);
    if (!found) return NULL;
    name[strcspn(name, "\n")] = '\0';
    snprintf(home, sizeof home, "/user/%s", name);
    user.pw_uid = uid;
    return &user;
}
struct passwd *getpwuid(uid_t uid) { return uid ? logged_in(uid) : root(); }

/* The shells that people may choose: only Bash. */
static int shells_told;
char *getusershell(void) { return shells_told++ ? NULL : "/system/bin/bash"; }
void setusershell(void) { shells_told = 0; }
void endusershell(void) { shells_told = 0; }

/* A copy of `user` with its text in `buffer`, for programs with threads. */
static int copy_user(const struct passwd *user, struct passwd *out, char *buffer, size_t size,
                     struct passwd **result) {
    *result = NULL;
    if (!user) return 0;
    *out = *user;
    char **texts[] = {&out->pw_name, &out->pw_passwd, &out->pw_gecos, &out->pw_dir, &out->pw_shell};
    for (size_t i = 0; i < sizeof texts / sizeof *texts; i++) {
        size_t length = strlen(*texts[i]) + 1;
        if (length > size) return ERANGE;
        *texts[i] = memcpy(buffer, *texts[i], length);
        buffer += length;
        size -= length;
    }
    *result = out;
    return 0;
}
int getpwnam_r(const char *name, struct passwd *out, char *buffer, size_t size, struct passwd **result) {
    return copy_user(getpwnam(name), out, buffer, size, result);
}
int getpwuid_r(uid_t uid, struct passwd *out, char *buffer, size_t size, struct passwd **result) {
    return copy_user(getpwuid(uid), out, buffer, size, result);
}
void setpwent(void) { user_listed = 0; }
void endpwent(void) { user_listed = 0; }
struct passwd *getpwent(void) { return user_listed++ ? NULL : root(); }
struct group *getgrnam(const char *name) { return strcmp(name, "root") ? NULL : &root_group; }
struct group *getgrgid(gid_t gid) { return gid ? NULL : &root_group; }
void setgrent(void) { group_listed = 0; }
void endgrent(void) { group_listed = 0; }
struct group *getgrent(void) { return group_listed++ ? NULL : &root_group; }
int getgroups(int size, gid_t list[]) {
    if (size > 0) list[0] = 0;
    return 1;
}
int setgroups(size_t size, const gid_t *list) {
    (void)size;
    (void)list;
    return 0;
}
int initgroups(const char *user, gid_t group) {
    (void)user;
    (void)group;
    return 0;
}
/* Nobody changes the account with these, but a program may ask for the one that it has. */
int setuid(uid_t user) { return user && user != getuid() ? (errno = EPERM, -1) : 0; }
int setgid(gid_t group) { return group && group != getgid() ? (errno = EPERM, -1) : 0; }
int seteuid(uid_t user) { return setuid(user); }
int setegid(gid_t group) { return setgid(group); }

/* Files without modes, owners or links. */
static int exists(const char *path) {
    struct stat info;
    return stat(path, &info);
}
int chmod(const char *path, mode_t mode) { (void)mode; return exists(path); }
int fchmod(int fd, mode_t mode) { (void)fd; (void)mode; return 0; }
int chown(const char *path, uid_t user, gid_t group) { (void)user; (void)group; return exists(path); }
int lchown(const char *path, uid_t user, gid_t group) { return chown(path, user, group); }
int fchown(int fd, uid_t user, gid_t group) { (void)fd; (void)user; (void)group; return 0; }
int utimes(const char *path, const struct timeval times[2]) { (void)times; return exists(path); }
int utimensat(int dirfd, const char *path, const struct timespec times[2], int flags) {
    (void)dirfd;
    (void)times;
    (void)flags;
    return exists(path);
}
int futimens(int fd, const struct timespec times[2]) { (void)fd; (void)times; return 0; }
static int unsupported(void) {
    errno = ENOSYS;
    return -1;
}
int link(const char *from, const char *to) { (void)from; (void)to; return unsupported(); }
int symlink(const char *target, const char *path) { (void)target; (void)path; return unsupported(); }
int mknod(const char *path, mode_t mode, dev_t device) {
    (void)path;
    (void)mode;
    (void)device;
    return unsupported();
}
/* As usual, from the number of the file and that of its disk. */
key_t ftok(const char *path, int project) {
    struct stat info;
    if (stat(path, &info)) return -1;
    return (key_t)((unsigned)(project & 0xFF) << 24 | (unsigned)(info.st_dev & 0xFF) << 16 |
                   (unsigned)(info.st_ino & 0xFFFF));
}

int mkfifo(const char *path, mode_t mode) { return mknod(path, mode, 0); }
const char *delta_program_path(void);

/* There are no symbolic links, except /proc/self/exe as on Linux: the program's own file, which
 * ports use to find their data beside it. */
ssize_t readlink(const char *path, char *out, size_t size) {
    if (strcmp(path, "/proc/self/exe") == 0) {
        const char *program = delta_program_path();
        size_t len = strlen(program);
        const char *bundle_end = ".hsapp";
        int bundle = len >= 6 && strcmp(program + len - 6, bundle_end) == 0;
        char whole[256];
        if (program[0] != '/' || len + 6 >= sizeof whole) {
            errno = ENOENT;
            return -1;
        }
        memcpy(whole, program, len + 1);
        if (bundle) {
            memcpy(whole + len, "/exec", 6);
            len += 5;
        }
        if (len > size) len = size;
        memcpy(out, whole, len);
        return (ssize_t)len;
    }
    if (exists(path)) return -1;
    errno = EINVAL;
    return -1;
}
int chroot(const char *path) { (void)path; errno = EPERM; return -1; }

/* poll and select: src/socket.rs. */

int getrlimit(int resource, struct rlimit *limit) {
    rlim_t value = resource == RLIMIT_NOFILE ? (rlim_t)sysconf(_SC_OPEN_MAX) : RLIM_INFINITY;
    limit->rlim_cur = limit->rlim_max = value;
    return 0;
}
int setrlimit(int resource, const struct rlimit *limit) {
    (void)resource;
    (void)limit;
    return 0;
}
int getrusage(int who, struct rusage *usage) {
    (void)who;
    memset(usage, 0, sizeof *usage);
    return 0;
}
int getpriority(int which, int who) { (void)which; (void)who; return 0; }
int setpriority(int which, int who, int priority) { (void)which; (void)who; (void)priority; return 0; }

clock_t times(struct tms *out) {
    struct timespec now;
    clock_gettime(CLOCK_MONOTONIC, &now);
    if (out) memset(out, 0, sizeof *out);
    return (clock_t)(now.tv_sec * 100 + now.tv_nsec / 10000000);
}

int uname(struct utsname *out) {
    memset(out, 0, sizeof *out);
    strcpy(out->sysname, "HollowStar");
    if (gethostname(out->nodename, sizeof out->nodename) != 0) strcpy(out->nodename, "hollow-star");
    /* The version of the system, without the line's end. */
    FILE *release = fopen("/proc/sys/kernel/osrelease", "r");
    if (!release || !fgets(out->release, sizeof out->release, release)) strcpy(out->release, "0");
    if (release) fclose(release);
    out->release[strcspn(out->release, "\n")] = '\0';
    strcpy(out->version, "Delta Kernel");
#if defined(__x86_64__)
    strcpy(out->machine, "x86_64");
#else
    strcpy(out->machine, "i686");
#endif
    return 0;
}

int sched_yield(void) {
    usleep(0);
    return 0;
}
int sched_get_priority_max(int policy) { (void)policy; return 0; }
int sched_get_priority_min(int policy) { (void)policy; return 0; }
int __hollow_cpu_count(const cpu_set_t *set) {
    int count = 0;
    for (unsigned i = 0; i < sizeof set->bits / sizeof set->bits[0]; i++)
        count += __builtin_popcountl(set->bits[i]);
    return count;
}
int sched_getaffinity(pid_t pid, size_t size, cpu_set_t *set) {
    (void)pid;
    (void)size;
    CPU_ZERO(set);
    long cpus = sysconf(84 /* _SC_NPROCESSORS_ONLN */);
    for (long i = 0; i < (cpus > 0 ? cpus : 1); i++) CPU_SET(i, set);
    return 0;
}
int sched_setaffinity(pid_t pid, size_t size, const cpu_set_t *set) {
    (void)pid;
    (void)size;
    (void)set;
    return 0;
}

/* Formatted output to descriptors and to new memory. */
int vasprintf(char **out, const char *format, va_list args) {
    va_list copy;
    va_copy(copy, args);
    int length = vsnprintf(NULL, 0, format, copy);
    va_end(copy);
    if (length < 0) return -1;
    *out = malloc((size_t)length + 1);
    if (!*out) return -1;
    return vsnprintf(*out, (size_t)length + 1, format, args);
}
int asprintf(char **out, const char *format, ...) {
    va_list args;
    va_start(args, format);
    int length = vasprintf(out, format, args);
    va_end(args);
    return length;
}
int vdprintf(int fd, const char *format, va_list args) {
    char *text;
    int length = vasprintf(&text, format, args);
    if (length < 0) return -1;
    ssize_t written = write(fd, text, (size_t)length);
    free(text);
    return written < 0 ? -1 : length;
}
int dprintf(int fd, const char *format, ...) {
    va_list args;
    va_start(args, format);
    int length = vdprintf(fd, format, args);
    va_end(args);
    return length;
}

/* Paths. Both may change `path`, as POSIX allows. */
char *dirname(char *path) {
    if (!path || !*path) return ".";
    size_t end = strlen(path);
    while (end > 1 && path[end - 1] == '/') end--;
    while (end > 0 && path[end - 1] != '/') end--;
    if (end == 0) return ".";
    while (end > 1 && path[end - 1] == '/') end--;
    path[end] = 0;
    return path;
}
char *basename(char *path) {
    if (!path || !*path) return ".";
    size_t end = strlen(path);
    while (end > 1 && path[end - 1] == '/') path[--end] = 0;
    char *slash = strrchr(path, '/');
    return slash && slash[1] ? slash + 1 : path;
}

/* Searching. */
void *bsearch(const void *key, const void *items, size_t count, size_t size,
              int (*compare)(const void *, const void *)) {
    const char *base = items;
    while (count > 0) {
        const char *middle = base + (count / 2) * size;
        int order = compare(key, middle);
        if (order == 0) return (void *)middle;
        if (order > 0) {
            base = middle + size;
            count -= count / 2 + 1;
        } else {
            count /= 2;
        }
    }
    return NULL;
}

/* Strings. */
static int lower(int c) { return c >= 'A' && c <= 'Z' ? c + 32 : c; }
int strcasecmp(const char *a, const char *b) {
    while (*a && lower((unsigned char)*a) == lower((unsigned char)*b)) a++, b++;
    return lower((unsigned char)*a) - lower((unsigned char)*b);
}
int strncasecmp(const char *a, const char *b, size_t count) {
    for (; count > 0; count--, a++, b++) {
        int d = lower((unsigned char)*a) - lower((unsigned char)*b);
        if (d || !*a) return d;
    }
    return 0;
}
char *strcasestr(const char *s, const char *part) {
    size_t length = strlen(part);
    for (; *s; s++)
        if (strncasecmp(s, part, length) == 0) return (char *)s;
    return length ? NULL : (char *)s;
}
int strcoll(const char *a, const char *b) { return strcmp(a, b); }
char *stpcpy(char *to, const char *from) {
    while ((*to = *from++)) to++;
    return to;
}
char *stpncpy(char *to, const char *from, size_t count) {
    size_t length = strnlen(from, count);
    memcpy(to, from, length);
    memset(to + length, 0, count - length);
    return to + length;
}
void *mempcpy(void *to, const void *from, size_t count) {
    return (char *)memcpy(to, from, count) + count;
}
void *memrchr(const void *data, int c, size_t count) {
    const unsigned char *bytes = data;
    while (count--)
        if (bytes[count] == (unsigned char)c) return (void *)(bytes + count);
    return NULL;
}
void *memmem(const void *data, size_t size, const void *part, size_t part_size) {
    const char *bytes = data;
    if (part_size == 0) return (void *)data;
    for (size_t i = 0; i + part_size <= size; i++)
        if (memcmp(bytes + i, part, part_size) == 0) return (void *)(bytes + i);
    return NULL;
}
char *strchrnul(const char *s, int c) {
    while (*s && *s != (char)c) s++;
    return (char *)s;
}
char *strpbrk(const char *s, const char *accept) {
    s += strcspn(s, accept);
    return *s ? (char *)s : NULL;
}
char *strsep(char **s, const char *separators) {
    char *start = *s;
    if (!start) return NULL;
    char *end = start + strcspn(start, separators);
    *s = *end ? end + 1 : NULL;
    *end = 0;
    return start;
}
char *strtok_r(char *s, const char *separators, char **state) {
    if (!s) s = *state;
    if (!s) return NULL;
    s += strspn(s, separators);
    if (!*s) {
        *state = NULL;
        return NULL;
    }
    char *end = s + strcspn(s, separators);
    if (*end) *end++ = 0;
    *state = end;
    return s;
}
size_t strlcpy(char *to, const char *from, size_t size) {
    size_t length = strlen(from);
    if (size) {
        size_t n = length < size - 1 ? length : size - 1;
        memcpy(to, from, n);
        to[n] = 0;
    }
    return length;
}
size_t strlcat(char *to, const char *from, size_t size) {
    size_t have = strnlen(to, size);
    if (have == size) return size + strlen(from);
    return have + strlcpy(to + have, from, size - have);
}
int ffs(int value) { return __builtin_ffs(value); }
int ffsl(long value) { return __builtin_ffsl(value); }
int ffsll(long long value) { return __builtin_ffsll(value); }

static const char *const signal_names[32] = {
    "Unknown signal", "Hangup", "Interrupt", "Quit", "Illegal instruction", "Trace trap",
    "Aborted", "Bus error", "Floating point exception", "Killed", "User signal 1",
    "Segmentation fault", "User signal 2", "Broken pipe", "Alarm clock", "Terminated",
    "Stack fault", "Child exited", "Continued", "Stopped (signal)", "Stopped",
    "Stopped (tty input)", "Stopped (tty output)", "Urgent I/O condition",
    "CPU time limit exceeded", "File size limit exceeded", "Virtual timer expired",
    "Profiling timer expired", "Window changed", "I/O possible", "Power failure", "Bad system call",
};
char *strsignal(int signal) {
    return (char *)signal_names[signal > 0 && signal < 32 ? signal : 0];
}

int clearenv(void) {
    extern char **environ;
    environ = NULL;
    return 0;
}

/* Dates as text: "Sat Dec  5 23:10:00 2026\n". */
char *asctime_r(const struct tm *time, char *out) {
    static const char days[] = "SunMonTueWedThuFriSat";
    static const char months[] = "JanFebMarAprMayJunJulAugSepOctNovDec";
    int day = time->tm_wday >= 0 && time->tm_wday < 7 ? time->tm_wday : 0;
    int month = time->tm_mon >= 0 && time->tm_mon < 12 ? time->tm_mon : 0;
    snprintf(out, 26, "%.3s %.3s %2d %02d:%02d:%02d %d\n", days + day * 3, months + month * 3,
             time->tm_mday, time->tm_hour, time->tm_min, time->tm_sec, time->tm_year + 1900);
    return out;
}
char *asctime(const struct tm *time) {
    static char text[32];
    return asctime_r(time, text);
}
char *ctime_r(const time_t *when, char *out) {
    struct tm parts;
    return localtime_r(when, &parts) ? asctime_r(&parts, out) : NULL;
}
char *ctime(const time_t *when) {
    static char text[32];
    return ctime_r(when, text);
}

/* Functions that exit runs, the last registered first. */
static void (*exit_handlers[32])(void);
static int exit_handler_count;

int atexit(void (*handler)(void)) {
    if (exit_handler_count == 32) return -1;
    exit_handlers[exit_handler_count++] = handler;
    return 0;
}

/* Called by exit (src/lib.rs) before the files are flushed. */
void __delta_run_atexit(void) {
    while (exit_handler_count > 0) exit_handlers[--exit_handler_count]();
}

/* Replaces the XXXXXX at the end of `pattern` and creates the file, with more `flags` of open. */
int mkostemp(char *pattern, int flags) {
    size_t length = strlen(pattern);
    if (length < 6 || strcmp(pattern + length - 6, "XXXXXX") != 0) {
        errno = EINVAL;
        return -1;
    }
    static const char letters[] = "abcdefghijklmnopqrstuvwxyz0123456789";
    struct timespec now;
    clock_gettime(CLOCK_MONOTONIC, &now);
    unsigned long long seed = (unsigned long long)now.tv_nsec ^ ((unsigned long long)getpid() << 16);
    for (int attempt = 0; attempt < 100; attempt++) {
        for (int i = 0; i < 6; i++) {
            seed = seed * 6364136223846793005ULL + 1442695040888963407ULL;
            pattern[length - 6 + i] = letters[(seed >> 33) % 36];
        }
        int fd = open(pattern, flags | O_RDWR | O_CREAT | O_EXCL, 0600);
        if (fd >= 0 || errno != EEXIST) return fd;
    }
    errno = EEXIST;
    return -1;
}

int mkstemp(char *pattern) { return mkostemp(pattern, 0); }

/* Threads share the blocked signals here. The error is the result, not errno. */
int pthread_sigmask(int how, const sigset_t *set, sigset_t *old) {
    return sigprocmask(how, set, old) ? errno : 0;
}

char *mkdtemp(char *pattern) {
    int fd = mkstemp(pattern);
    if (fd < 0) return NULL;
    close(fd);
    unlink(pattern);
    return mkdir(pattern, 0700) == 0 ? pattern : NULL;
}

/* Compares like strcmp, but numbers inside by their value: "file9" < "file10". */
int strverscmp(const char *a, const char *b) {
    while (*a && *a == *b && !(*a >= '0' && *a <= '9')) a++, b++;
    if (*a >= '0' && *a <= '9' && *b >= '0' && *b <= '9') {
        const char *x = a, *y = b;
        while (*x == '0') x++;
        while (*y == '0') y++;
        size_t lx = 0, ly = 0;
        while (x[lx] >= '0' && x[lx] <= '9') lx++;
        while (y[ly] >= '0' && y[ly] <= '9') ly++;
        if (lx != ly) return lx < ly ? -1 : 1;
        int order = strncmp(x, y, lx);
        if (order) return order;
        return strverscmp(x + lx, y + ly);
    }
    return (unsigned char)*a - (unsigned char)*b;
}

/* For Bash. */

char *mktemp(char *pattern) {
    int fd = mkstemp(pattern);
    if (fd < 0) {
        pattern[0] = 0;
        return pattern;
    }
    close(fd);
    unlink(pattern);
    return pattern;
}

void bcopy(const void *from, void *to, size_t count) { memmove(to, from, count); }
void bzero(void *to, size_t count) { memset(to, 0, count); }
char *index(const char *text, int c) { return strchr(text, c); }
char *rindex(const char *text, int c) { return strrchr(text, c); }

