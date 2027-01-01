/* Signals, time, terminal settings and other small calls, for C programs (libdelta-posix). */
#include <errno.h>
#include <stdarg.h>
#include <signal.h>
#include <stdio.h>
#include <string.h>
#include <fcntl.h>
#include <sys/socket.h>
#include <sys/ioctl.h>
#include <sys/msg.h>
#include <sys/sem.h>
#include <termios.h>
#include <time.h>
#include <unistd.h>

int sigemptyset(sigset_t *set) { *set = 0; return 0; }
int sigfillset(sigset_t *set) { *set = ~0UL; return 0; }
int sigaddset(sigset_t *set, int n) { *set |= 1UL << n; return 0; }
int sigdelset(sigset_t *set, int n) { *set &= ~(1UL << n); return 0; }
int sigismember(const sigset_t *set, int n) { return (*set >> n) & 1; }
int setpgrp(void) { return setpgid(0, 0); }
gid_t getgid(void) { return 0; }
gid_t getegid(void) { return 0; }
mode_t umask(mode_t mask) { (void)mask; return 022; }

int gethostname(char *name, size_t size) {
    if (size < 12) {
        errno = EINVAL;
        return -1;
    }
    strcpy(name, "hollow-star");
    return 0;
}

long __delta_cpu_count(void);
long __delta_memory_pages(void);

long sysconf(int name) {
    switch (name) {
    case _SC_PAGESIZE: return 4096;
    case _SC_OPEN_MAX: return sizeof(void *) == 8 ? 1024 : 512; /* `MOST` in files.rs */
    case _SC_CLK_TCK: return 100;
    case _SC_ARG_MAX: return 2 << 20;
    case _SC_NPROCESSORS_CONF:
    case _SC_NPROCESSORS_ONLN: return __delta_cpu_count();
    case _SC_PHYS_PAGES: return __delta_memory_pages();
    default: errno = EINVAL; return -1;
    }
}

/* The terminal edits whole lines and shows what is typed; programs may only ask. */
#define NEW_SETTINGS                                                                \
    {ICRNL, OPOST | ONLCR, CS8 | CREAD, ISIG | ICANON | ECHO | ECHOE | ECHOCTL,      \
     {3, 28, 127, 21, 4, 0, 1, 0}, B38400, B38400}
static struct termios settings = NEW_SETTINGS;

/* For `src/terminal.rs`. */
void __delta_tty_flags(unsigned *local, unsigned *input, unsigned *output) {
    *output = settings.c_oflag;
    *local = settings.c_lflag;
    *input = settings.c_iflag;
}

void __delta_tty_size(unsigned short *columns, unsigned short *rows);

int tcgetattr(int fd, struct termios *out) {
    if (!isatty(fd)) return -1;
    *out = settings;
    return 0;
}

void __delta_tty_mode(void);

int tcsetattr(int fd, int when, const struct termios *new) {
    (void)when;
    if (!isatty(fd)) return -1;
    settings = *new;
    __delta_tty_mode();
    return 0;
}

/* A new terminal (login_tty in pty.c). */
void __delta_tty_defaults(void) {
    static const struct termios new = NEW_SETTINGS;
    settings = new;
}

/* The terminal writes at once and has no flow control. */
int tcflow(int fd, int action) {
    (void)action;
    return isatty(fd) ? 0 : -1;
}

int tcflush(int fd, int queue) {
    (void)queue;
    return isatty(fd) ? 0 : -1;
}

int tcdrain(int fd) { return isatty(fd) ? 0 : -1; }

void cfmakeraw(struct termios *t) {
    t->c_iflag &= ~(unsigned)(ICRNL | IXON);
    t->c_oflag &= ~(unsigned)OPOST;
    t->c_lflag &= ~(unsigned)(ECHO | ECHOE | ICANON | ISIG | IEXTEN);
}

speed_t cfgetospeed(const struct termios *t) { return t->c_ospeed; }
speed_t cfgetispeed(const struct termios *t) { return t->c_ispeed; }
int cfsetospeed(struct termios *t, speed_t s) { t->c_ospeed = s; return 0; }
int cfsetispeed(struct termios *t, speed_t s) { t->c_ispeed = s; return 0; }

int __delta_watch_size(int fd);
int __delta_pty_size(int fd, unsigned short *columns, unsigned short *rows, int set);

int ioctl(int fd, unsigned long request, ...) {
    va_list args;
    va_start(args, request);
    void *out = va_arg(args, void *);
    va_end(args);
    if ((request == TIOCGWINSZ || request == TIOCSWINSZ) && out && !isatty(fd)) {
        /* One side of a pseudoterminal, or no terminal. */
        struct winsize *size = out, all = {0, 0, 0, 0};
        if (request == TIOCSWINSZ) all = *size;
        if (__delta_pty_size(fd, &all.ws_col, &all.ws_row, request == TIOCSWINSZ)) return -1;
        *size = all;
        return 0;
    }
    if (request == TIOCSPGRP && out) return tcsetpgrp(fd, *(pid_t *)out);
    if (request == TIOCGPGRP && out) {
        pid_t group = tcgetpgrp(fd);
        if (group < 0) return -1;
        *(pid_t *)out = group;
        return 0;
    }
    if (request == FIONREAD && out && !isatty(fd)) {
        int size = __delta_watch_size(fd);
        if (size >= 0) {
            *(int *)out = size;
            return 0;
        }
        char waiting[4096];
        ssize_t count = recv(fd, waiting, sizeof waiting, MSG_PEEK | MSG_DONTWAIT);
        if (count < 0 && errno != EAGAIN) return -1;
        *(int *)out = count < 0 ? 0 : (int)count;
        return 0;
    }
    if (request == FIONBIO && out) {
        int flags = fcntl(fd, F_GETFL);
        if (flags < 0) return -1;
        return fcntl(fd, F_SETFL, *(int *)out ? flags | O_NONBLOCK : flags & ~O_NONBLOCK);
    }
    if (!isatty(fd)) return -1;
    if (request == TIOCGWINSZ && out) {
        struct winsize size = {24, 80, 0, 0};
        __delta_tty_size(&size.ws_col, &size.ws_row);
        memcpy(out, &size, sizeof size);
        return 0;
    }
    /* It is the terminal of this program already. */
    if (request == TIOCSCTTY) return 0;
    errno = EINVAL;
    return -1;
}

char *ttyname(int fd) { return isatty(fd) ? "/dev/terminal" : NULL; }

int ttyname_r(int fd, char *out, size_t size) {
    const char *name = ttyname(fd);
    if (!name) return errno;
    if (strlen(name) >= size) return ERANGE;
    strcpy(out, name);
    return 0;
}

/* Days in months, for the dates below. */
static const int months[12] = {31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31};

static int leap(long year) { return (year % 4 == 0 && year % 100 != 0) || year % 400 == 0; }

struct tm *gmtime_r(const time_t *when, struct tm *out) {
    long long t = *when;
    long long days = t / 86400, rest = t % 86400;
    if (rest < 0) rest += 86400, days--;
    out->tm_hour = (int)(rest / 3600);
    out->tm_min = (int)(rest % 3600 / 60);
    out->tm_sec = (int)(rest % 60);
    out->tm_wday = (int)((days % 7 + 11) % 7);
    long year = 1970;
    for (;;) {
        long length = 365 + leap(year);
        if (days >= 0 && days < length) break;
        if (days < 0) days += 365 + leap(--year);
        else days -= length, year++;
    }
    out->tm_year = (int)(year - 1900);
    out->tm_yday = (int)days;
    int month = 0;
    for (; month < 11; month++) {
        int length = months[month] + (month == 1 && leap(year));
        if (days < length) break;
        days -= length;
    }
    out->tm_mon = month;
    out->tm_mday = (int)days + 1;
    out->tm_isdst = 0;
    return out;
}

/* The clock of the PC shows local time already. */
struct tm *localtime_r(const time_t *when, struct tm *out) { return gmtime_r(when, out); }

struct tm *gmtime(const time_t *when) {
    static struct tm result;
    return gmtime_r(when, &result);
}

struct tm *localtime(const time_t *when) { return gmtime(when); }

/* Also puts values that are too large or too small in order, such as the 32nd day of a month. */
time_t mktime(struct tm *tm) {
    long long month = tm->tm_mon % 12, year = tm->tm_year + 1900LL + tm->tm_mon / 12, days = 0;
    if (month < 0) month += 12, year--;
    for (long long y = 1970; y < year; y++) days += 365 + leap((long)y);
    for (long long y = year; y < 1970; y++) days -= 365 + leap((long)y);
    for (int m = 0; m < month; m++) days += months[m] + (m == 1 && leap((long)year));
    days += tm->tm_mday - 1;
    time_t when = (time_t)(days * 86400 + tm->tm_hour * 3600LL + tm->tm_min * 60LL + tm->tm_sec);
    gmtime_r(&when, tm);
    return when;
}

clock_t clock(void) {
    struct timespec now;
    clock_gettime(CLOCK_MONOTONIC, &now);
    return (clock_t)(now.tv_sec * 1000000 + now.tv_nsec / 1000);
}

/* Semaphores and messages of System V. The rest is in src/semaphores.rs. */
static long finished(long result) {
    if (result >= 0) return result;
    errno = (int)-result;
    return -1;
}

int semctl(int id, int semaphore, int command, ...) {
    void *argument = NULL;
    switch (command) {
    case IPC_SET:
    case IPC_STAT:
    case IPC_INFO:
    case GETALL:
    case SETALL:
    case SETVAL: {
        va_list args;
        va_start(args, command);
        argument = va_arg(args, void *);
        va_end(args);
    }
    }
    return (int)finished(delta_semctl(id, semaphore, command, argument));
}

int semtimedop(int id, struct sembuf *steps, size_t count, const struct timespec *limit) {
    long long ms = -1;
    if (limit) {
        if (limit->tv_sec < 0 || limit->tv_nsec < 0 || limit->tv_nsec > 999999999)
            return (int)finished(-EINVAL);
        /* Never shorter than asked for. */
        ms = limit->tv_sec > 1000000000 ? -1
                                        : limit->tv_sec * 1000LL + (limit->tv_nsec + 999999) / 1000000;
    }
    return (int)finished(delta_semop(id, steps, count, ms));
}

int semop(int id, struct sembuf *steps, size_t count) {
    return (int)finished(delta_semop(id, steps, count, -1));
}

int msgsnd(int id, const void *message, size_t size, int flags) {
    return (int)finished(delta_msgsnd(id, message, size, flags));
}

ssize_t msgrcv(int id, void *message, size_t most, long type, int flags) {
    return finished(delta_msgrcv(id, message, most, type, flags));
}
