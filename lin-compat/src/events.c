/* `epoll`: our C library has it, but only for one thread that waits and changes the list. Here
 * threads may wait for one list together, while others change it. */
#include "linux.h"

#include <errno.h>
#include <fcntl.h>
#include <signal.h>
#include <sys/epoll.h>
#include <sys/eventfd.h>
#include <time.h>
#include <unistd.h>

#define LISTS 8
/* The upper half of the data of our own entry in a list; the lower one is its descriptor. */
#define OURS 0x68734F53ull

/* Waits like `epoll_wait`, but takes no event, and may return too early. */
extern int delta_epoll_look(int list, int ms);

/* A list for which a thread has waited while there were others. */
static struct list {
    /* The descriptor of it, and one in the list that ends the waiting when the list changes. */
    int used, fd, wake;
    int waiting;
} lists[LISTS];

static struct list *list_of(int fd) {
    for (int i = 0; i < LISTS; i++)
        if (lists[i].used && lists[i].fd == fd) return &lists[i];
    return 0;
}

int events_keep(int fd) {
    for (int i = 0; i < LISTS; i++)
        if (lists[i].used && lists[i].wake == fd) return 1;
    return 0;
}

void close_events(int fd) {
    struct list *list = list_of(fd);
    if (!list) return;
    list->used = 0;
    close(list->wake);
}

/* After `fork`, in the child: the threads that waited are not there. */
void events_forked(void) {
    for (int i = 0; i < LISTS; i++) lists[i].waiting = 0;
}

static struct list *watch(int fd) {
    struct list *list = list_of(fd);
    for (int i = 0; i < LISTS && !list; i++)
        if (!lists[i].used) list = &lists[i];
    if (!list || list->used) return list;
    int wake = eventfd(0, EFD_NONBLOCK | EFD_CLOEXEC);
    if (wake < 0) return 0;
    /* Far away, so that the program gets the numbers that it expects. */
    int far = fcntl(wake, F_DUPFD_CLOEXEC, 100);
    if (far >= 0) {
        close(wake);
        wake = far;
    }
    struct epoll_event event = {.events = EPOLLIN, .data.u64 = OURS << 32 | (unsigned)wake};
    if (epoll_ctl(fd, EPOLL_CTL_ADD, wake, &event)) {
        close(wake);
        return 0;
    }
    *list = (struct list){1, fd, wake, 0};
    return list;
}

long linux_epoll_ctl(int fd, int what, int of, struct epoll_event *event) {
    if (events_keep(of)) return -EBADF;
    long done = result(epoll_ctl(fd, what, of, event));
    struct list *list = list_of(fd);
    if (!done && list && list->waiting) eventfd_write(list->wake, 1);
    return done;
}

/* Takes what is ready, without our own entry. */
static long take(int fd, struct epoll_event *events, int most, int ms, int *woken) {
    long count = result(epoll_wait(fd, events, most, ms)), kept = 0;
    *woken = 0;
    for (long i = 0; i < count; i++) {
        if (events[i].data.u64 >> 32 == OURS && events_keep(events[i].data.fd)) {
            eventfd_t value;
            eventfd_read(events[i].data.fd, &value);
            *woken = 1;
        } else {
            events[kept++] = events[i];
        }
    }
    return count < 0 ? count : kept;
}

static long now_ms(void) {
    struct timespec now;
    clock_gettime(CLOCK_MONOTONIC, &now);
    return now.tv_sec * 1000 + now.tv_nsec / 1000000;
}

/* `ms` < 0: without an end. Runs without the lock for system calls and takes it itself. */
static long wait_for_events(int fd, struct epoll_event *events, int most, long ms) {
    long end = ms < 0 ? 0 : now_ms() + ms;
    int several = threads_used;
    struct list *list = 0;
    if (several) {
        lock_calls();
        list = ms ? watch(fd) : 0;
        if (list) list->waiting++;
        unlock_calls();
    }
    long count;
    for (;;) {
        long left = ms < 0 ? -1 : end - now_ms();
        if (ms >= 0 && left < 0) left = 0;
        if (left > 1 << 30) left = 1 << 30;
        int woken;
        if (several) lock_calls();
        /* With other threads, only one at a time takes events, so none gets what another has. */
        count = take(fd, events, most, several ? 0 : left, &woken);
        if (several) unlock_calls();
        if (count || !left) break;
        if (several && !woken && delta_epoll_look(fd, left) < 0) {
            count = -errno;
            break;
        }
    }
    if (list) {
        lock_calls();
        /* Another thread may have closed it. */
        if (list->used && list->fd == fd && list->waiting) list->waiting--;
        unlock_calls();
    }
    return count;
}

long linux_epoll_wait(int fd, void *events, int most, long ms, const unsigned long *mask) {
    if (!mask) return wait_for_events(fd, events, most, ms);
    /* Linux counts signals from bit 0. */
    sigset_t wanted = *mask << 1, before;
    sigprocmask(SIG_SETMASK, &wanted, &before);
    long count = wait_for_events(fd, events, most, ms);
    sigprocmask(SIG_SETMASK, &before, 0);
    return count;
}
