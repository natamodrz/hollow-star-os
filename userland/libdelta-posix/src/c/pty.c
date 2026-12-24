/* Pseudoterminals: `openpty`, `login_tty`, `forkpty`.
 *
 * Both sides are the ends of a socketpair, and `svc.pipe` knows the size. The programs on the other side
 * talk to a terminal through `svc.uart`, so a program has to be that service for them:
 * /system/bin/pty. It must be above them in the tree of processes, so `login_tty` makes a copy of the
 * program that goes on, and becomes the terminal itself. */
#include <errno.h>
#include <fcntl.h>
#include <pty.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/socket.h>
#include <unistd.h>

#define TERMINAL "/system/bin/pty"
#define DESCRIPTORS 256

int __delta_pty_new(int fd, unsigned short columns, unsigned short rows);
void __delta_tty_new(void);
void __delta_tty_defaults(void);

int openpty(int *master, int *slave, char *name, const struct termios *settings, const struct winsize *size) {
    (void)settings;
    int ends[2];
    if (socketpair(AF_UNIX, SOCK_STREAM, 0, ends)) return -1;
    if (__delta_pty_new(ends[1], size ? size->ws_col : 80, size ? size->ws_row : 24)) {
        int error = errno;
        close(ends[0]);
        close(ends[1]);
        errno = error;
        return -1;
    }
    *master = ends[0];
    *slave = ends[1];
    if (name) *name = 0;
    return 0;
}

int login_tty(int slave) {
    struct winsize size;
    int ready[2];
    if (ioctl(slave, TIOCGWINSZ, &size) || pipe(ready)) return -1;
    pid_t program = fork();
    if (program < 0) {
        int error = errno;
        close(ready[0]);
        close(ready[1]);
        errno = error;
        return -1;
    }
    if (program > 0) {
        /* Only these two go on, so that nothing else stays open here. */
        for (int fd = 3; fd < DESCRIPTORS; fd++)
            if (fd != slave && fd != ready[1]) fcntl(fd, F_SETFD, FD_CLOEXEC);
        fcntl(slave, F_SETFD, 0);
        fcntl(ready[1], F_SETFD, 0);
        setsid();
        char numbers[3][12];
        snprintf(numbers[0], sizeof numbers[0], "%d", slave);
        snprintf(numbers[1], sizeof numbers[1], "%d", ready[1]);
        snprintf(numbers[2], sizeof numbers[2], "%d", (int)program);
        char *arguments[] = {"pty", numbers[0], numbers[1], numbers[2], NULL};
        execve(TERMINAL, arguments, environ);
        _exit(127);
    }
    close(ready[1]);
    char byte;
    ssize_t got;
    while ((got = read(ready[0], &byte, 1)) < 0 && errno == EINTR) {}
    /* There is no way back: the caller has become the terminal. */
    if (got != 1) _exit(127);
    close(ready[0]);
    if (slave > 2) close(slave);
    setsid();
    __delta_tty_new();
    __delta_tty_defaults();
    clearerr(stdin);
    return 0;
}

pid_t forkpty(int *master, char *name, const struct termios *settings, const struct winsize *size) {
    int ours, theirs;
    if (openpty(&ours, &theirs, name, settings, size)) return -1;
    pid_t pid = fork();
    if (pid == 0) {
        close(ours);
        if (login_tty(theirs)) _exit(1);
        return 0;
    }
    int error = errno;
    close(theirs);
    if (pid < 0) {
        close(ours);
        errno = error;
        return -1;
    }
    *master = ours;
    return pid;
}
