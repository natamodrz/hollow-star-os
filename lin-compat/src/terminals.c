/* `/dev/ptmx` and `/dev/pts`: programs open them by name, our C library gives both sides at once. */
#include "linux.h"

#include <errno.h>
#include <fcntl.h>
#include <pty.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <unistd.h>

#define PAIRS 16

/* Of a new terminal in Linux: four words of flags, the line discipline, then the control letters. */
static const uint32_t usual[9] = {0x500, 5, 0xBF, 0x8A3B, 0x7F1C0300, 0x01000415, 0x1A131100,
                                  0x170F1200, 0x16};

static struct pair {
    int used, process, master;
    /* The other side, until the program or its child has opened it, or -1. */
    int hidden;
    /* The last descriptor that the program got for it, or -1. */
    int opened;
    /* `struct termios` of Linux. */
    uint32_t settings[9];
} pairs[PAIRS];

static struct pair *pair_of(int fd) {
    for (int i = 0; i < PAIRS; i++)
        if (pairs[i].used && pairs[i].master == fd && pairs[i].process == getpid()) return &pairs[i];
    return 0;
}

static void hide(struct pair *pair) {
    if (pair->hidden >= 0) close(pair->hidden);
    pair->hidden = -1;
}

long open_pty(const char *path, int flags) {
    int cloexec = flags & O_CLOEXEC;
    if (!strcmp(path, "/dev/ptmx") || !strcmp(path, "/dev/pts/ptmx")) {
        struct pair *pair = 0;
        for (int i = 0; i < PAIRS && !pair; i++)
            if (!pairs[i].used) pair = &pairs[i];
        if (!pair) return -ENOSPC;
        int master, slave;
        if (openpty(&master, &slave, 0, 0, 0)) return result(-1);
        /* Far away, so that the program gets the numbers that it expects. */
        int hidden = fcntl(slave, F_DUPFD_CLOEXEC, 100);
        if (hidden < 0) hidden = fcntl(slave, F_DUPFD_CLOEXEC, 3);
        close(slave);
        if (cloexec) fcntl(master, F_SETFD, FD_CLOEXEC);
        *pair = (struct pair){1, getpid(), master, hidden, -1, {0}};
        memcpy(pair->settings, usual, sizeof usual);
        return master;
    }
    if (strncmp(path, "/dev/pts/", 9)) return -ENOENT;
    char *end;
    unsigned long number = strtoul(path + 9, &end, 10);
    if (end == path + 9 || *end || number >= PAIRS || !pairs[number].used) return -ENOENT;
    struct pair *pair = &pairs[number];
    int from = pair->hidden >= 0 ? pair->hidden : pair->opened;
    if (from < 0) return -EIO;
    int fd = fcntl(from, cloexec ? F_DUPFD_CLOEXEC : F_DUPFD, 0);
    if (fd >= 0) pair->opened = fd;
    return result(fd);
}

void close_pty(int fd) {
    struct pair *pair = pair_of(fd);
    if (pair) {
        hide(pair);
        pair->used = 0;
    }
    for (int i = 0; i < PAIRS; i++)
        if (pairs[i].used && pairs[i].opened == fd) pairs[i].opened = -1;
}

int pty_keeps(int fd) {
    for (int i = 0; i < PAIRS; i++)
        if (pairs[i].used && pairs[i].hidden == fd) return fd >= 0;
    return 0;
}

/* After `fork`, in the program itself: the child has the other side now. As long as it stays open
 * here too, the program would not notice the end of the child. */
void pty_forked(void) {
    for (int i = 0; i < PAIRS; i++)
        if (pairs[i].used) hide(&pairs[i]);
}

long pty_ioctl(int fd, unsigned long request, void *argument, int *known) {
    enum { SET_LOCK = 0x40045431, CONTROLLING = 0x540E, GET = 0x5401, SET_LAST = 0x5404 };
    const unsigned long GET_NUMBER = 0x80045430;
    struct pair *pair = pair_of(fd);
    *known = 1;
    if (pair && request == GET_NUMBER) {
        *(unsigned *)argument = pair - pairs;
        return 0;
    }
    if (pair && request == SET_LOCK) return 0;
    /* Settings before a program uses the other side. Our terminal begins with the usual ones, so
     * these are only kept. */
    for (int i = 0; request >= GET && request <= SET_LAST && !pair && i < PAIRS; i++)
        if (pairs[i].used && pairs[i].opened == fd) pair = &pairs[i];
    if (pair && request == GET) {
        memcpy(argument, pair->settings, sizeof pair->settings);
        return 0;
    }
    if (pair && request > GET && request <= SET_LAST) {
        memcpy(pair->settings, argument, sizeof pair->settings);
        return 0;
    }
    if (request == CONTROLLING) {
        for (int i = 0; i < PAIRS; i++) {
            if (!pairs[i].used || pairs[i].opened != fd) continue;
            /* Our terminals are programs: from here on this one is a child of its terminal. */
            int copy = fcntl(fd, F_DUPFD, 3);
            hide(&pairs[i]);
            if (copy < 0 || login_tty(copy)) return result(-1);
            int terminal = open("/dev/tty", O_RDWR);
            if (terminal < 0) return result(-1);
            if (terminal != fd) {
                dup2(terminal, fd);
                close(terminal);
            }
            pairs[i].used = 0;
            return 0;
        }
    }
    *known = 0;
    return 0;
}
