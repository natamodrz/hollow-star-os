/* Threads of programs for Linux. They are threads of our kernel. Our C library was not made to be
 * called from all of them at once (`errno` is one variable), so one lock is held during system
 * calls, except where a thread waits. */
#include "linux.h"

#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <string.h>
#include <sys/socket.h>
#include <time.h>
#include <unistd.h>

volatile int threads_used;

#ifdef __x86_64__

#define MOST 64
#define NO_LIMIT (-1l)

static struct thread {
    int used, ended, id;
    /* Set to 0 at the end of the thread, for `pthread_join`. */
    int *clear;
} threads[MOST];

/* 0 = free, 1 = held, 2 = held and somebody waits. */
static volatile uint32_t held;
static volatile int owner;
static int depth;

static int my_id(void) {
    return delta_call(GET_TID, 0, 0, 0, 0);
}

void lock_calls(void) {
    int me = my_id();
    /* A signal handler of the program can come in the middle of a call. */
    if (owner == me) {
        depth++;
        return;
    }
    uint32_t free = 0;
    if (!__atomic_compare_exchange_n(&held, &free, 1, 0, __ATOMIC_ACQUIRE, __ATOMIC_RELAXED))
        while (__atomic_exchange_n(&held, 2, __ATOMIC_ACQUIRE))
            delta_call(FOREIGN, FOREIGN_WAIT, (long)&held, 2, NO_LIMIT);
    owner = me;
    depth = 1;
}

void unlock_calls(void) {
    if (--depth) return;
    owner = 0;
    if (__atomic_exchange_n(&held, 0, __ATOMIC_RELEASE) == 2)
        delta_call(FOREIGN, FOREIGN_WAKE, (long)&held, 1, 0);
}

void forget_threads(void) {
    memset(threads, 0, sizeof threads);
    threads_used = held = owner = depth = 0;
}

int clean_threads(void) {
    if (depth != 1 || my_id() != getpid()) return 1;
    int left = 0;
    for (int i = 0; i < MOST; i++) {
        struct thread *thread = &threads[i];
        if (!thread->used) continue;
        if (!thread->ended) {
            left++;
            continue;
        }
        delta_call(THREAD_JOIN, thread->id, 0, 0, 0);
        thread->used = 0;
    }
    if (left) return 1;
    unlock_calls();
    threads_used = 0;
    unmap_kept();
    return 0;
}

/* On the stack of a new thread. */
struct start {
    struct frame frame;
    uintptr_t pointer;
    /* 1 when the number of the thread is in its places. */
    volatile uint32_t ready;
};

void thread_entry(void);
__asm__(".global thread_entry\n"
        "thread_entry:\n"
        "    and $-16, %rsp\n"
        "    call thread_start\n"
        "    ud2\n");

__attribute__((used, noreturn)) static void go_on(struct frame *frame) {
    enum { SIGNAL_RETURN = 105 };
    __asm__ volatile("int $0x80" : : "a"(SIGNAL_RETURN), "D"(frame) : "memory");
    __builtin_unreachable();
}

__attribute__((used, noreturn)) void thread_start(struct start *start) {
    while (!__atomic_load_n(&start->ready, __ATOMIC_ACQUIRE))
        delta_call(FOREIGN, FOREIGN_WAIT, (long)&start->ready, 0, NO_LIMIT);
    delta_call(FOREIGN, FOREIGN_HANDLER, (long)linux_entry, OWN_START, OWN_END);
    delta_call(FOREIGN, FOREIGN_THREAD_POINTER, start->pointer, 0, 0);
    go_on(&start->frame);
}

long new_thread(const struct frame *frame, unsigned long flags, uintptr_t stack, int *parent_id,
                int *child_id, uintptr_t thread_pointer) {
    enum { SET_POINTER = 0x80000, PARENT = 0x100000, CLEAR = 0x200000, CHILD = 0x1000000 };
    if (!stack || !(flags & SET_POINTER)) return -EINVAL;
    int first = !threads_used;
    if (first) {
        threads_used = 1;
        lock_calls();
    }
    struct thread *thread = 0;
    for (int i = 0; i < MOST && !thread; i++)
        if (!threads[i].used) thread = &threads[i];
    long id = -EAGAIN;
    if (thread) {
        *thread = (struct thread){.used = 1, .clear = flags & CLEAR ? child_id : 0};
        struct start *start = (struct start *)((stack - sizeof *start) & ~15ul);
        *start = (struct start){.frame = *frame,
                                .pointer = thread_pointer};
        start->frame.rax = 0;
        start->frame.rsp = stack;
        id = delta_call(THREAD_CREATE, (long)thread_entry, (long)start, (long)start, 0);
        if (id < 0) {
            thread->used = 0;
            id = -EAGAIN;
        } else {
            /* Before the thread runs and before this returns: `pthread_join` takes 0 for its end. */
            thread->id = id;
            if (flags & PARENT) *parent_id = id;
            if (flags & CHILD) *child_id = id;
            __atomic_store_n(&start->ready, 1, __ATOMIC_RELEASE);
            delta_call(FOREIGN, FOREIGN_WAKE, (long)&start->ready, 1, 0);
        }
    }
    if (first) unlock_calls();
    return id;
}

static struct thread *me(void) {
    int id = my_id();
    for (int i = 0; i < MOST; i++)
        if (threads[i].used && threads[i].id == id) return &threads[i];
    return 0;
}

void set_clear_address(int *address) {
    struct thread *thread = threads_used ? me() : 0;
    if (thread) thread->clear = address;
}

static int others(void) {
    int count = 0;
    for (int i = 0; i < MOST; i++) count += threads[i].used && !threads[i].ended;
    return count;
}

void end_thread(void) {
    if (!threads_used) return;
    struct thread *thread = me();
    if (!thread) {
        /* The first thread stands for the process, so it waits for the others. */
        while (others()) delta_call(THREAD_SLEEP, 10, 0, 0, 0);
        return;
    }
    int *clear = thread->clear;
    lock_calls();
    thread->ended = 1;
    unlock_calls();
    /* As soon as `clear` is 0, the stack may belong to another thread, so this uses none. */
    __asm__ volatile("test %%rbx, %%rbx\n"
                     "jz 1f\n"
                     "movl $0, (%%rbx)\n"
                     "mov %0, %%eax\n"
                     "mov %1, %%edi\n"
                     "mov %%rbx, %%rsi\n"
                     "mov $64, %%edx\n"
                     "int $0x80\n"
                     "1: mov %2, %%eax\n"
                     "xor %%edi, %%edi\n"
                     "int $0x80\n"
                     "ud2\n"
                     :
                     : "i"(FOREIGN), "i"(FOREIGN_WAKE), "i"(THREAD_EXIT), "b"(clear)
                     : "memory");
    __builtin_unreachable();
}

/* Milliseconds from `limit` on, at least 0. `clock` < 0: `limit` is a length of time. */
static long ms_until(const struct timespec *limit, int clock) {
    struct timespec now = {0};
    if (clock >= 0) clock_gettime(clock, &now);
    long ms = (limit->tv_sec - now.tv_sec) * 1000 + (limit->tv_nsec - now.tv_nsec + 999999) / 1000000;
    return ms < 0 ? 0 : ms;
}

long linux_futex(uint32_t *at, int what, uint32_t value, const void *limit) {
    enum { WAIT, WAKE, REQUEUE = 3, CMP_REQUEUE, WAIT_BITS = 9, WAKE_BITS, REAL_TIME = 256 };
    if ((uintptr_t)at % sizeof *at) return -EINVAL;
    switch (what & 127) {
    case WAIT:
    case WAIT_BITS: {
        int clock = (what & 127) == WAIT ? -1 : what & REAL_TIME ? CLOCK_REALTIME : CLOCK_MONOTONIC;
        long ms = limit ? ms_until(limit, clock) : NO_LIMIT;
        /* Nobody else could change the value. */
        if (!threads_used && !limit) return __atomic_load_n(at, __ATOMIC_ACQUIRE) == value ? 0 : -EAGAIN;
        return delta_call(FOREIGN, FOREIGN_WAIT, (long)at, value, ms);
    }
    /* Too many may wake up: they look again. */
    case REQUEUE:
    case CMP_REQUEUE: value = MOST; /* fall through */
    case WAKE:
    case WAKE_BITS: return threads_used ? delta_call(FOREIGN, FOREIGN_WAKE, (long)at, value, 0) : 0;
    }
    return -ENOSYS;
}

void lock_for(const struct frame *f) {
    struct pollfd file = {.fd = f->rdi};
    int flags = 0;
    switch (f->rax) {
    case 45: flags = f->r10; /* fall through */
    case 0:
    case 19:
    case 43:
    case 288: file.events = POLLIN; break;
    case 47: flags = f->rdx, file.events = POLLIN; break;
    case 299: flags = f->r10, file.events = POLLIN; break;
    case 44:
    case 307: flags = f->r10, file.events = POLLOUT; break;
    case 46: flags = f->rdx; /* fall through */
    case 1:
    case 20: file.events = POLLOUT; break;
    }
    lock_calls();
    if (!file.events || (flags & MSG_DONTWAIT) || (fcntl(file.fd, F_GETFL) & O_NONBLOCK)) return;
    /* Another thread may be faster. */
    while (!poll(&file, 1, 0)) {
        unlock_calls();
        poll(&file, 1, -1);
        lock_calls();
    }
}

#else

/* TODO(TBA-15): 32-bit programs. */
void lock_calls(void) {}
void unlock_calls(void) {}
void lock_for(const struct frame *frame) { (void)frame; }
int clean_threads(void) { return 0; }
void forget_threads(void) {}
void end_thread(void) {}
void set_clear_address(int *address) { (void)address; }

long new_thread(const struct frame *frame, unsigned long flags, uintptr_t stack, int *parent_id,
                int *child_id, uintptr_t thread_pointer) {
    (void)frame, (void)flags, (void)stack, (void)parent_id, (void)child_id, (void)thread_pointer;
    return -ENOSYS;
}

long linux_futex(uint32_t *at, int what, uint32_t value, const void *limit) {
    (void)at, (void)what, (void)value, (void)limit;
    return -ENOSYS;
}

#endif
