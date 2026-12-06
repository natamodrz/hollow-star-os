/* Signals, time, terminal settings and other small calls, for C programs (libdelta-posix). */
#include <errno.h>
#include <signal.h>
#include <stdio.h>
#include <string.h>
#include <sys/ioctl.h>
#include <termios.h>
#include <time.h>
#include <unistd.h>

int sigemptyset(sigset_t *set) { *set = 0; return 0; }
int sigfillset(sigset_t *set) { *set = ~0UL; return 0; }
int sigaddset(sigset_t *set, int n) { *set |= 1UL << n; return 0; }
int sigdelset(sigset_t *set, int n) { *set &= ~(1UL << n); return 0; }
int sigismember(const sigset_t *set, int n) { return (*set >> n) & 1; }
int sigprocmask(int how, const sigset_t *set, sigset_t *old) {
    (void)how;
    (void)set;
    if (old) *old = 0;
    return 0;
}

int sigaction(int n, const struct sigaction *new, struct sigaction *old) {
    sighandler_t before = new ? signal(n, new->sa_handler) : signal(n, SIG_DFL);
    if (!new) signal(n, before);
    if (before == SIG_ERR) return -1;
    if (old) {
        memset(old, 0, sizeof *old);
        old->sa_handler = before;
    }
    return 0;
}

uid_t getuid(void) { return 0; }
uid_t geteuid(void) { return 0; }
gid_t getgid(void) { return 0; }
gid_t getegid(void) { return 0; }
pid_t getppid(void) { return 1; }
pid_t getpgrp(void) { return getpid(); }
pid_t setsid(void) { return getpid(); }
int setpgid(pid_t pid, pid_t group) { (void)pid; (void)group; return 0; }
mode_t umask(mode_t mask) { (void)mask; return 022; }

int gethostname(char *name, size_t size) {
    if (size < 12) {
        errno = EINVAL;
        return -1;
    }
    strcpy(name, "hollow-star");
    return 0;
}

long sysconf(int name) {
    switch (name) {
    case _SC_PAGESIZE: return 4096;
    case _SC_OPEN_MAX: return 32;
    case _SC_CLK_TCK: return 100;
    case _SC_ARG_MAX: return 4088;
    default: errno = EINVAL; return -1;
    }
}

int system(const char *command) {
    (void)command;
    errno = ENOSYS;
    return -1;
}

/* The terminal edits whole lines and shows what is typed; programs may only ask. */
static struct termios settings = {ICRNL, OPOST | ONLCR, CS8 | CREAD, ISIG | ICANON | ECHO | ECHOE,
                                  {3, 28, 127, 21, 4, 0, 1, 0}, B38400, B38400};

/* For `src/terminal.rs`. */
void __delta_tty_flags(unsigned *local, unsigned *input) {
    *local = settings.c_lflag;
    *input = settings.c_iflag;
}

void __delta_tty_size(unsigned short *columns, unsigned short *rows);

int tcgetattr(int fd, struct termios *out) {
    if (!isatty(fd)) return -1;
    *out = settings;
    return 0;
}

int tcsetattr(int fd, int when, const struct termios *new) {
    (void)when;
    if (!isatty(fd)) return -1;
    settings = *new;
    return 0;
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

int ioctl(int fd, unsigned long request, ...) {
    va_list args;
    va_start(args, request);
    void *out = va_arg(args, void *);
    va_end(args);
    if (!isatty(fd)) return -1;
    if (request == TIOCGWINSZ && out) {
        struct winsize size = {24, 80, 0, 0};
        __delta_tty_size(&size.ws_col, &size.ws_row);
        memcpy(out, &size, sizeof size);
        return 0;
    }
    errno = EINVAL;
    return -1;
}

char *ttyname(int fd) { return isatty(fd) ? "/dev/terminal" : NULL; }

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

time_t mktime(struct tm *tm) {
    long year = tm->tm_year + 1900;
    long long days = 0;
    for (long y = 1970; y < year; y++) days += 365 + leap(y);
    for (long y = year; y < 1970; y++) days -= 365 + leap(y);
    for (int m = 0; m < tm->tm_mon && m < 12; m++) days += months[m] + (m == 1 && leap(year));
    days += tm->tm_mday - 1;
    return (time_t)(days * 86400 + tm->tm_hour * 3600 + tm->tm_min * 60 + tm->tm_sec);
}

static const char *const day_names[7] = {"Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"};
static const char *const month_names[12] = {"Jan", "Feb", "Mar", "Apr", "May", "Jun",
                                            "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"};

size_t strftime(char *out, size_t size, const char *f, const struct tm *tm) {
    size_t len = 0;
    char part[32];
    for (; *f; f++) {
        if (*f != '%' || !f[1]) {
            part[0] = *f;
            part[1] = 0;
        } else {
            switch (*++f) {
            case 'Y': snprintf(part, sizeof part, "%d", tm->tm_year + 1900); break;
            case 'm': snprintf(part, sizeof part, "%02d", tm->tm_mon + 1); break;
            case 'd': snprintf(part, sizeof part, "%02d", tm->tm_mday); break;
            case 'e': snprintf(part, sizeof part, "%2d", tm->tm_mday); break;
            case 'H': snprintf(part, sizeof part, "%02d", tm->tm_hour); break;
            case 'M': snprintf(part, sizeof part, "%02d", tm->tm_min); break;
            case 'S': snprintf(part, sizeof part, "%02d", tm->tm_sec); break;
            case 'a': snprintf(part, sizeof part, "%s", day_names[tm->tm_wday % 7]); break;
            case 'b': snprintf(part, sizeof part, "%s", month_names[tm->tm_mon % 12]); break;
            case 'F':
                snprintf(part, sizeof part, "%d-%02d-%02d", tm->tm_year + 1900, tm->tm_mon + 1,
                         tm->tm_mday);
                break;
            case 'T':
                snprintf(part, sizeof part, "%02d:%02d:%02d", tm->tm_hour, tm->tm_min, tm->tm_sec);
                break;
            case '%': strcpy(part, "%"); break;
            default: snprintf(part, sizeof part, "%%%c", *f); break;
            }
        }
        size_t n = strlen(part);
        if (len + n >= size) return 0;
        memcpy(out + len, part, n);
        len += n;
    }
    if (size) out[len] = 0;
    return len;
}

clock_t clock(void) {
    struct timespec now;
    clock_gettime(CLOCK_MONOTONIC, &now);
    return (clock_t)(now.tv_sec * 1000000 + now.tv_nsec / 1000);
}
