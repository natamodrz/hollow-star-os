/* A program for Linux on x86_64, without a C library: only system calls, a thread pointer, memory
 * and another process. `./delta.sh smoke` builds it and runs it with `linux`. */
typedef unsigned long word;

static long call(long number, long a, long b, long c, long d, long e, long f) {
    long value;
    register long r10 __asm__("r10") = d;
    register long r8 __asm__("r8") = e;
    register long r9 __asm__("r9") = f;
    __asm__ volatile("syscall"
                     : "=a"(value)
                     : "a"(number), "D"(a), "S"(b), "d"(c), "r"(r10), "r"(r8), "r"(r9)
                     : "rcx", "r11", "memory");
    return value;
}

static void say(const char *text) {
    word length = 0;
    while (text[length]) length++;
    call(1, 1, (long)text, length, 0, 0, 0);
}

static void leave(int code) {
    call(231, code, 0, 0, 0, 0, 0);
    __builtin_unreachable();
}

static void check(int good, const char *what) {
    if (good) return;
    say("LINUX FAILED: ");
    say(what);
    say("\n");
    leave(1);
}

static word own[4];

/* Memory that a file of `memfd_create` shares with another process, as Vulkan programs use it. */
static void test_shared(void) {
    enum { MMAP = 9, MUNMAP = 11, MINCORE = 27, FORK = 57, WAIT = 61, FCNTL = 72, TRUNCATE = 77 };
    enum { MEMFD = 319 };
    int status = 0;
    long fd = call(MEMFD, (long)"test", 1, 0, 0, 0, 0);
    check(fd >= 0 && !call(TRUNCATE, fd, 8192, 0, 0, 0, 0), "memfd_create");
    short lock[16] = {1};
    check(!call(FCNTL, fd, 5, (long)lock, 0, 0, 0) && lock[0] == 2, "a file that nobody has locked");
    volatile word *memory = (word *)call(MMAP, 0, 8192, 3, 1, fd, 0);
    check((word)memory < 1ul << 31, "shared mmap");
    unsigned char pages[2] = {0};
    check(!call(MINCORE, (long)memory, 8192, (long)pages, 0, 0, 0) && pages[1] == 1, "mincore");
    long child = call(FORK, 0, 0, 0, 0, 0, 0);
    if (!child) {
        memory[600] = 9;
        leave(0);
    }
    check(call(WAIT, child, (long)&status, 0, 0, 0, 0) == child && !status, "wait4 after memfd");
    check(memory[600] == 9, "shared memory");
    check(!call(MUNMAP, (long)memory, 8192, 0, 0, 0, 0), "munmap of shared memory");
}

/* All descriptors but the first ones, as Python closes them before it starts a program. */
static void test_close_range(void) {
    enum { FCNTL = 72, DUP = 32, RANGE = 436, GET = 1, ON_EXEC = 4, BAD = -9 };
    long first = call(DUP, 1, 0, 0, 0, 0, 0), second = call(DUP, 1, 0, 0, 0, 0, 0);
    check(first > 2 && second > first, "dup");
    check(!call(RANGE, first, first, ON_EXEC, 0, 0, 0), "close_range at exec");
    check(call(FCNTL, first, GET, 0, 0, 0, 0) == 1 && !call(FCNTL, second, GET, 0, 0, 0, 0), "flags");
    check(call(RANGE, second, first, 0, 0, 0, 0) == -22, "close_range the wrong way round");
    check(!call(RANGE, first, 0xFFFFFFFF, 0, 0, 0, 0), "close_range");
    check(call(FCNTL, first, GET, 0, 0, 0, 0) == BAD && call(FCNTL, second, GET, 0, 0, 0, 0) == BAD,
          "both are closed");
}

/* A lock as `groupadd` makes it: a second name, and then the file has two. */
static void test_lock(void) {
    enum { STAT = 4, OPEN = 2, CLOSE = 3, LINK = 86, UNLINK = 87, CAPGET = 125 };
    const char *first = "/tmp/linux-test.1", *second = "/tmp/linux-test.lock";
    word one[18], two[18];
    call(UNLINK, (long)second, 0, 0, 0, 0, 0);
    call(CLOSE, call(OPEN, (long)first, 0x41, 0600, 0, 0, 0), 0, 0, 0, 0, 0);
    check(!call(LINK, (long)first, (long)second, 0, 0, 0, 0), "link");
    check(!call(STAT, (long)first, (long)one, 0, 0, 0, 0) && one[2] == 2, "two names");
    check(!call(STAT, (long)second, (long)two, 0, 0, 0, 0) && two[1] == one[1], "of one file");
    check(call(LINK, (long)first, (long)second, 0, 0, 0, 0) == -17, "the lock is taken");
    check(!call(UNLINK, (long)first, 0, 0, 0, 0, 0), "unlink");
    check(!call(STAT, (long)second, (long)two, 0, 0, 0, 0) && two[2] == 1, "one name");
    check(!call(UNLINK, (long)second, 0, 0, 0, 0, 0), "unlink of the lock");
    unsigned version[2] = {1, 0}, sets[6];
    check(call(CAPGET, (long)version, (long)sets, 0, 0, 0, 0) == -22, "capget with a wrong version");
    check(!call(CAPGET, (long)version, (long)sets, 0, 0, 0, 0), "capget");
}

/* The user and the group for files: each call gives the one before. */
static void test_file_ids(void) {
    enum { GETUID = 102, GETGID = 104, SET_USER = 122, SET_GROUP = 123 };
    long user = call(GETUID, 0, 0, 0, 0, 0, 0), group = call(GETGID, 0, 0, 0, 0, 0, 0);
    /* Only user 0 may take another one. */
    long other = user ? user : 5, others = user ? group : group + 6;
    check(call(SET_USER, user + 5, 0, 0, 0, 0, 0) == user, "setfsuid");
    check(call(SET_USER, -1, 0, 0, 0, 0, 0) == other, "setfsuid is remembered");
    check(call(SET_USER, user, 0, 0, 0, 0, 0) == other, "setfsuid back");
    check(call(SET_GROUP, group + 6, 0, 0, 0, 0, 0) == group, "setfsgid");
    check(call(SET_GROUP, -1, 0, 0, 0, 0, 0) == others, "setfsgid is remembered");
    check(call(SET_GROUP, group, 0, 0, 0, 0, 0) == others, "setfsgid back");
}

struct event {
    unsigned events;
    word data;
} __attribute__((packed));

/* Numbers and timers to read and to wait for, as programs with a loop of events use them. */
static void test_events(void) {
    enum { READ = 0, WRITE = 1, CLOSE = 3, WAIT = 232, CONTROL = 233, PWAIT = 281, TIMER = 283 };
    enum { SET = 286, GET = 287, EVENT = 290, CREATE = 291, PWAIT2 = 441, NOW = 04000 };
    word value = 5, mask = 0, times[4] = {0, 0, 0, 20000000}, limit[2] = {0, 1000000};
    struct event one = {1, 0x123456789ABCDEF0}, got[2];
    long list = call(CREATE, 02000000, 0, 0, 0, 0, 0), number = call(EVENT, 2, NOW, 0, 0, 0, 0);
    check(list >= 0 && number >= 0, "epoll_create1 and eventfd2");
    check(call(CREATE, NOW, 0, 0, 0, 0, 0) == -22 && call(EVENT, 0, 2, 0, 0, 0, 0) == -22, "wrong flags");
    check(call(WRITE, number, (long)&value, 8, 0, 0, 0) == 8, "write to an eventfd");
    check(!call(CONTROL, list, 1, number, (long)&one, 0, 0), "epoll_ctl");
    check(call(CONTROL, list, 1, number, (long)&one, 0, 0) == -17, "epoll_ctl twice");
    check(call(WAIT, list, (long)got, 2, -1, 0, 0) == 1 && got[0].data == one.data, "epoll_wait");
    check(call(READ, number, (long)&value, 8, 0, 0, 0) == 8 && value == 7, "read of an eventfd");
    check(call(READ, number, (long)&value, 8, 0, 0, 0) == -11, "an empty eventfd");
    check(!call(PWAIT, list, (long)got, 2, 0, (long)&mask, 8), "epoll_pwait");
    check(!call(PWAIT2, list, (long)got, 2, (long)limit, 0, 8), "epoll_pwait2");
    long timer = call(TIMER, 1, NOW, 0, 0, 0, 0);
    one.data = 3;
    check(timer >= 0 && !call(CONTROL, list, 1, timer, (long)&one, 0, 0), "timerfd_create");
    check(!call(SET, timer, 0, (long)times, 0, 0, 0), "timerfd_settime");
    check(!call(GET, timer, (long)times, 0, 0, 0, 0) && times[3] > 0, "timerfd_gettime");
    check(call(WAIT, list, (long)got, 2, 3000, 0, 0) == 1 && got[0].data == 3, "a timer in epoll");
    check(call(READ, timer, (long)&value, 8, 0, 0, 0) == 8 && value == 1, "read of a timer");
    call(CLOSE, timer, 0, 0, 0, 0, 0);
    call(CLOSE, number, 0, 0, 0, 0, 0);
    check(!call(WAIT, list, (long)got, 2, 0, 0, 0), "closed ones are gone");
    check(!call(CLOSE, list, 0, 0, 0, 0, 0), "close of a list");
}

/* Older forms of calls, and ones that programs use only when they are there. */
static void test_simple(void) {
    enum { OPEN = 2, CLOSE = 3, SEEK = 8, FORK = 57, TRUNCATE = 76, DENTS = 78 };
    enum { CREAT = 85, UNLINK = 87, MKNOD = 133, WAITID = 247, WRITEV = 296, COPY = 326, READV = 327 };
    enum { STATX = 332, SET_TIMER = 38, GET_TIMER = 36, PRIORITY = 146, PERSONALITY = 135 };
    const char *first = "/tmp/linux-test.a", *second = "/tmp/linux-test.b";
    word parts[4] = {(word) "hello ", 6, (word) "world", 5}, info[32], place = 6;
    char text[16] = "", more[16] = "";
    call(UNLINK, (long)first, 0, 0, 0, 0, 0);
    call(UNLINK, (long)second, 0, 0, 0, 0, 0);
    long fd = call(CREAT, (long)first, 0600, 0, 0, 0, 0);
    check(fd >= 0 && call(WRITEV, fd, (long)parts, 2, 0, 0, 0) == 11, "creat and pwritev");
    call(CLOSE, fd, 0, 0, 0, 0, 0);
    check(!call(STATX, -100, (long)first, 0, 0x7FF, (long)info, 0) && info[5] == 11, "statx");
    check((info[3] >> 32 & 0170000) == 0100000 && (unsigned)info[2] == 1, "statx of a file");
    /* seccomp, also the older way with prctl. */
    check(call(317, 1, 0, 0, 0, 0, 0) == -22 && call(157, 22, 2, 0, 0, 0, 0) == -22, "no filters");
    /* Namespaces: clone, unshare and setns. */
    check(call(56, 0x10000011, 0, 0, 0, 0, 0) == -22 && call(272, 0x10000000, 0, 0, 0, 0, 0) == -22
              && !call(272, 0x400, 0, 0, 0, 0, 0) && call(308, 1, 0, 0, 0, 0, 0) == -22
              && call(308, 999, 0, 0, 0, 0, 0) == -9,
          "no namespaces");
    /* name_to_handle_at and open_by_handle_at. */
    check(call(303, -100, (long)first, (long)info, (long)&place, 0, 0) == -95
              && call(303, -100, (long)second, (long)info, (long)&place, 0, 0) == -2
              && call(304, -100, (long)info, 0, 0, 0, 0) == -116,
          "no handles of files");
    fd = call(OPEN, (long)first, 0, 0, 0, 0, 0);
    word into[4] = {(word)text, 5, (word)more, 10};
    check(call(READV, fd, (long)into, 2, 1, 0, 0) == 10 && text[0] == 'e' && more[4] == 'd', "preadv2");
    check(!call(MKNOD, (long)second, 0100600, 0, 0, 0, 0), "mknod");
    check(call(MKNOD, (long)second, 0100600, 0, 0, 0, 0) == -17, "mknod twice");
    long out = call(OPEN, (long)second, 2, 0, 0, 0, 0);
    check(call(COPY, fd, (long)&place, out, 0, 100, 0) == 5 && place == 11, "copy_file_range");
    check(call(SEEK, out, 0, 1, 0, 0, 0) == 5 && !call(SEEK, fd, 0, 1, 0, 0, 0), "places after it");
    check(!call(COPY, fd, (long)&place, out, 0, 100, 0), "copy_file_range at the end");
    call(CLOSE, fd, 0, 0, 0, 0, 0);
    call(CLOSE, out, 0, 0, 0, 0, 0);
    check(!call(TRUNCATE, (long)second, 3, 0, 0, 0, 0), "truncate");
    check(!call(STATX, -100, (long)second, 0, 0x7FF, (long)info, 0) && info[5] == 3, "size after it");
    char names[1024];
    long length, seen = 0;
    fd = call(OPEN, (long)"/tmp", 0200000, 0, 0, 0, 0);
    long rounds = 0, entries = 0, last = 0;
again:
    while ((length = call(DENTS, fd, (long)names, sizeof names, 0, 0, 0)) > 0)
        for (long at = 0; at < length; at += *(unsigned short *)(names + at + 16)) {
            char *name = names + at + 18;
            int same = 0;
            while (name[same] && name[same] == (second + 5)[same]) same++;
            seen += !name[same] && !(second + 5)[same];
            entries++;
            last = *(long *)(names + at + 8);
        }
    /* `rewinddir`: pacman counts the packages first and then reads them. */
    if (!length && !rounds++ && !call(SEEK, fd, 0, 0, 0, 0, 0)) goto again;
    check(!length && seen == 2, "getdents");
    check(last * 2 == entries && call(SEEK, fd, 0, 1, 0, 0, 0) == last, "the place in a folder");
    check(call(SEEK, fd, last - 1, 0, 0, 0, 0) == last - 1
              && (length = call(DENTS, fd, (long)names, sizeof names, 0, 0, 0)) > 0
              && length == *(unsigned short *)(names + 16),
          "seekdir");
    call(CLOSE, fd, 0, 0, 0, 0, 0);
    call(UNLINK, (long)first, 0, 0, 0, 0, 0);
    call(UNLINK, (long)second, 0, 0, 0, 0, 0);

    int child[32] = {0};
    long id = call(FORK, 0, 0, 0, 0, 0, 0);
    if (!id) leave(9);
    check(call(WAITID, 1, id, (long)child, 0, 0, 0) == -22, "waitid for nothing");
    check(!call(WAITID, 1, id, (long)child, 4, 0, 0), "waitid");
    check(child[0] == 17 && child[2] == 1 && child[4] == id && child[6] == 9, "what waitid says");
    check(call(WAITID, 0, 0, (long)child, 4, 0, 0) == -10, "no child left");
    word timer[4] = {0, 0, 50, 0}, left[4] = {0};
    check(!call(SET_TIMER, 0, (long)timer, 0, 0, 0, 0), "setitimer");
    check(!call(GET_TIMER, 0, (long)left, 0, 0, 0, 0) && left[2] >= 48 && left[2] <= 50, "getitimer");
    timer[2] = 0;
    check(!call(SET_TIMER, 0, (long)timer, 0, 0, 0, 0), "setitimer stops");
    check(call(PRIORITY, 1, 0, 0, 0, 0, 0) == 99 && !call(PRIORITY, 0, 0, 0, 0, 0, 0), "priorities");
    call(PERSONALITY, 0x40000, 0, 0, 0, 0, 0);
    check(call(PERSONALITY, 0, 0, 0, 0, 0, 0) == 0x40000, "personality");
}

/* What programs hear about the files in a folder. */
static void test_watch(void) {
    enum { WRITE = 1, OPEN = 2, CLOSE = 3, POLL = 7, IOCTL = 16, RENAME = 82, MKDIR = 83 };
    enum { RMDIR = 84, UNLINK = 87, ADD = 254, REMOVE = 255, INIT = 294, NOW = 04000 };
    const char *folder = "/tmp/watched", *old = "/tmp/watched/a", *new = "/tmp/watched/b";
    unsigned masks[] = {0x100, 0x20, 0x2, 0x8, 0x20, 0x1, 0x10, 0x40, 0x80, 0x200}, room[256];
    enum { ALL = sizeof masks / sizeof *masks };
    call(UNLINK, (long)old, 0, 0, 0, 0, 0);
    call(UNLINK, (long)new, 0, 0, 0, 0, 0);
    call(RMDIR, (long)folder, 0, 0, 0, 0, 0);
    check(!call(MKDIR, (long)folder, 0700, 0, 0, 0, 0), "mkdir");
    long fd = call(INIT, NOW, 0, 0, 0, 0, 0);
    check(fd >= 0 && call(INIT, 1, 0, 0, 0, 0, 0) == -22, "inotify_init1");
    check(call(ADD, fd, (long)"/tmp/no-such-file", 0xFFF, 0, 0, 0) == -2, "watch of nothing");
    long watch = call(ADD, fd, (long)folder, 0xFFF, 0, 0, 0);
    check(watch > 0 && call(ADD, fd, (long)folder, 0xFFF, 0, 0, 0) == watch, "inotify_add_watch");
    check(call(0, fd, (long)room, sizeof room, 0, 0, 0) == -11, "no events yet");
    long file = call(OPEN, (long)old, 0101, 0600, 0, 0, 0);
    call(WRITE, file, (long)"text", 4, 0, 0, 0);
    call(CLOSE, file, 0, 0, 0, 0, 0);
    file = call(OPEN, (long)old, 0, 0, 0, 0, 0);
    call(0, file, (long)room, 4, 0, 0, 0);
    call(CLOSE, file, 0, 0, 0, 0, 0);
    call(RENAME, (long)old, (long)new, 0, 0, 0, 0);
    call(UNLINK, (long)new, 0, 0, 0, 0, 0);
    struct { int fd; short events, found; } wait = {fd, 1, 0};
    int size = 0;
    check(call(POLL, (long)&wait, 1, 1000, 0, 0, 0) == 1, "poll of inotify");
    check(!call(IOCTL, fd, 0x541B, (long)&size, 0, 0, 0) && size == ALL * 32, "FIONREAD of inotify");
    check(call(0, fd, (long)room, 40, 0, 0, 0) == 32 && room[1] == masks[0], "one event");
    check(call(POLL, (long)&wait, 1, 1000, 0, 0, 0) == 1, "more events");
    check(call(0, fd, (long)(room + 8), sizeof room - 32, 0, 0, 0) == (ALL - 1) * 32, "read of inotify");
    int good = 1;
    for (int i = 0; i < ALL; i++) {
        unsigned *event = room + 8 * i;
        good &= event[0] == watch && event[1] == masks[i] && event[3] == 16;
        good &= ((char *)(event + 4))[0] == (i < ALL - 2 ? 'a' : 'b');
    }
    check(good && room[8 * ALL - 22] && room[8 * ALL - 22] == room[8 * ALL - 14], "events of a file");
    check(!call(POLL, (long)&wait, 1, 0, 0, 0, 0), "all events were read");
    check(!call(REMOVE, fd, watch, 0, 0, 0, 0), "inotify_rm_watch");
    check(call(0, fd, (long)room, sizeof room, 0, 0, 0) == 16 && room[1] == 0x8000, "IN_IGNORED");
    check(call(REMOVE, fd, watch, 0, 0, 0, 0) == -22, "removed twice");
    check(!call(CLOSE, fd, 0, 0, 0, 0, 0), "close of inotify");
    check(!call(RMDIR, (long)folder, 0, 0, 0, 0, 0), "rmdir");
}

/* Memory of System V, between two programs. */
static void test_shared_memory(void) {
    enum { GET = 29, ATTACH = 30, CONTROL = 31, DETACH = 67, FORK = 57, WAIT = 61, KEY = 0x4853 };
    enum { CREATE = 01000, ONLY_NEW = 02000, REMOVE = 0, STAT = 2 };
    word about[14];
    long old = call(GET, KEY, 0, 0, 0, 0, 0);
    if (old >= 0) call(CONTROL, old, REMOVE, 0, 0, 0, 0);
    check(call(GET, KEY, 100, 0600, 0, 0, 0) == -2, "shmget of nothing");
    long id = call(GET, KEY, 5000, CREATE | 0640, 0, 0, 0);
    check(id >= 0 && call(GET, KEY, 100, 0, 0, 0, 0) == id, "shmget");
    check(call(GET, KEY, 100, CREATE | ONLY_NEW, 0, 0, 0) == -17, "shmget with IPC_EXCL");
    check(call(GET, KEY, 6000, 0, 0, 0, 0) == -22, "shmget of more than there is");
    long at = call(ATTACH, id, 0, 0, 0, 0, 0);
    check(at > 0 && !(at & 4095), "shmat");
    volatile int *numbers = (volatile int *)at;
    /* Also memory without a number. */
    volatile int *common = (volatile int *)call(9, 0, 5000, 3, 0x21, -1, 0);
    check((long)common > 0 && !common[1249], "shared mmap");
    check(!numbers[0] && !numbers[1249], "new memory is empty");
    int status = 0;
    long child = call(FORK, 0, 0, 0, 0, 0, 0);
    if (!child) {
        numbers[0] = 41;
        common[1249] = 5;
        long again = call(ATTACH, id, 0, 0, 0, 0, 0);
        ((volatile int *)again)[0]++;
        leave(again > 0 && !call(DETACH, again, 0, 0, 0, 0, 0) ? 7 : 1);
    }
    call(WAIT, child, (long)&status, 0, 0, 0, 0);
    check(status == 7 << 8 && numbers[0] == 42 && common[1249] == 5, "memory of two programs");
    check(!call(11, (long)common, 5000, 0, 0, 0, 0), "munmap of shared memory");
    check(!call(CONTROL, id, STAT, (long)about, 0, 0, 0) && about[6] == 5000, "IPC_STAT");
    check((int)about[0] == KEY && (about[2] >> 32 & 0777) == 0640, "key and mode");
    check(!call(CONTROL, id, REMOVE, 0, 0, 0, 0), "IPC_RMID");
    check(call(GET, KEY, 100, 0, 0, 0, 0) == -2 && numbers[0] == 42, "removed, but still attached");
    check(!call(DETACH, at, 0, 0, 0, 0, 0) && call(DETACH, at, 0, 0, 0, 0, 0) == -22, "shmdt");
    id = call(GET, 0, 10, 0600, 0, 0, 0);
    check(id >= 0 && !call(CONTROL, id, REMOVE, 0, 0, 0, 0), "IPC_PRIVATE");
    check(call(ATTACH, id, 0, 0, 0, 0, 0) == -22, "shmat of nothing");
}

/* Semaphores of System V between two programs, and what a program that ended has left. */
static void test_semaphores(void) {
    enum { GET = 64, OPERATE = 65, CONTROL = 66, TIMED = 220, FORK = 57, WAIT = 61 };
    enum { CREATE = 01000, REMOVE = 0, STAT = 2, VALUE = 12, ALL = 13, SET_VALUE = 16, SET_ALL = 17 };
    struct step {
        unsigned short place;
        short add, flags;
    } take = {1, -2, 0}, give = {1, 2, 0}, undo = {0, -1, 010000}, now = {0, -9, 04000};
    word about[13], limit[2] = {0, 30000000};
    unsigned short values[3] = {5, 0, 7}, read[3] = {0};
    int status = 0;
    long id = call(GET, 0, 3, CREATE | 0600, 0, 0, 0);
    check(id >= 0, "semget");
    check(!call(CONTROL, id, 0, SET_ALL, (long)values, 0, 0), "SETALL");
    check(!call(CONTROL, id, 0, ALL, (long)read, 0, 0) && read[0] == 5 && read[2] == 7, "GETALL");
    check(call(OPERATE, id, (long)&now, 1, 0, 0, 0) == -11, "semop with IPC_NOWAIT");
    check(call(TIMED, id, (long)&take, 1, (long)limit, 0, 0) == -11, "semtimedop");
    long child = call(FORK, 0, 0, 0, 0, 0, 0);
    if (!child) leave(call(OPERATE, id, (long)&undo, 1, 0, 0, 0) || call(OPERATE, id, (long)&give, 1, 0, 0, 0));
    check(!call(OPERATE, id, (long)&take, 1, 0, 0, 0), "semop that waits");
    call(WAIT, child, (long)&status, 0, 0, 0, 0);
    check(!status && call(CONTROL, id, 0, VALUE, 0, 0, 0) == 5, "SEM_UNDO");
    check(!call(CONTROL, id, 2, SET_VALUE, 9, 0, 0) && call(CONTROL, id, 2, VALUE, 0, 0, 0) == 9, "SETVAL");
    check(!call(CONTROL, id, 0, STAT, (long)about, 0, 0) && about[10] == 3, "IPC_STAT of semaphores");
    check(!call(CONTROL, id, 0, REMOVE, 0, 0, 0), "IPC_RMID of semaphores");
    check(call(OPERATE, id, (long)&give, 1, 0, 0, 0) == -22, "semop of nothing");
}

/* Message queues of System V. */
static void test_messages(void) {
    enum { GET = 68, SEND = 69, RECEIVE = 70, CONTROL = 71, FORK = 57, WAIT = 61 };
    enum { CREATE = 01000, REMOVE = 0, STAT = 2, NOWAIT = 04000, CUT = 010000 };
    static struct {
        long kind;
        char text[4000];
    } out, in;
    word about[15];
    int status = 0;
    long id = call(GET, 0, CREATE | 0600, 0, 0, 0, 0);
    check(id >= 0 && call(RECEIVE, id, (long)&in, 9, 0, NOWAIT, 0) == -42, "msgget");
    out.kind = 3, out.text[0] = 'a', out.text[3999] = 'z';
    check(!call(SEND, id, (long)&out, 4000, 0, 0, 0), "msgsnd of much");
    out.kind = 2, out.text[0] = 'b';
    check(!call(SEND, id, (long)&out, 1, 0, 0, 0), "msgsnd");
    check(!call(CONTROL, id, STAT, (long)about, 0, 0, 0) && about[9] == 4001 && about[10] == 2,
          "IPC_STAT of messages");
    check(call(RECEIVE, id, (long)&in, 9, -5, 0, 0) == 1 && in.kind == 2 && in.text[0] == 'b',
          "the message with the lowest type");
    check(call(RECEIVE, id, (long)&in, 9, 0, 0, 0) == -7, "msgrcv with little room");
    check(call(RECEIVE, id, (long)&in, 4000, 3, 0, 0) == 4000 && in.text[3999] == 'z',
          "msgrcv of much");
    long child = call(FORK, 0, 0, 0, 0, 0, 0);
    if (!child) {
        long length = call(RECEIVE, id, (long)&in, 2, 0, CUT, 0);
        leave(length != 2 || in.text[1] != 'k');
    }
    out.text[0] = 'o', out.text[1] = 'k';
    check(!call(SEND, id, (long)&out, 3, 0, 0, 0), "msgsnd to another program");
    call(WAIT, child, (long)&status, 0, 0, 0, 0);
    check(!status, "msgrcv that waits");
    check(!call(CONTROL, id, REMOVE, 0, 0, 0, 0), "IPC_RMID of messages");
}

/* A pseudoterminal opened by name, as `apt` does. */
static void test_terminal(void) {
    enum { READ = 0, WRITE = 1, OPEN = 2, CLOSE = 3, IOCTL = 16 };
    int number = -1, unlock = 0;
    char name[] = "/dev/pts/0", text[8];
    long master = call(OPEN, (long)"/dev/ptmx", 2, 0, 0, 0, 0);
    check(master >= 0, "/dev/ptmx");
    check(!call(IOCTL, master, 0x80045430, (long)&number, 0, 0, 0) && number == 0, "number of it");
    check(!call(IOCTL, master, 0x40045431, (long)&unlock, 0, 0, 0), "unlock");
    long slave = call(OPEN, (long)name, 2, 0, 0, 0, 0);
    check(slave >= 0, "/dev/pts/0");
    check(call(WRITE, slave, (long)"hi", 2, 0, 0, 0) == 2, "write to the terminal");
    check(call(READ, master, (long)text, 8, 0, 0, 0) >= 2 && text[0] == 'h', "read what it shows");
    call(CLOSE, slave, 0, 0, 0, 0, 0);
    call(CLOSE, master, 0, 0, 0, 0, 0);
    check(call(OPEN, (long)name, 2, 0, 0, 0, 0) == -2, "a closed terminal is gone");
}

/* Code that a program makes while it runs, in pages that may be written and executed. The system turns
 * them from one to the other. */
static void test_code(void) {
    enum { MMAP = 9, MUNMAP = 11 };
    unsigned char *code = (unsigned char *)call(MMAP, 0, 4096, 7, 0x22, -1, 0);
    check((word)code < 1ul << 47, "memory for code");
    int (*run)(void) = (int (*)(void))code;
    for (int i = 1; i < 100; i++) {
        /* mov $i, %eax; ret */
        code[0] = 0xB8, code[1] = i, code[2] = code[3] = code[4] = 0, code[5] = 0xC3;
        __asm__ volatile("" ::: "memory");
        check(run() == i && code[1] == i, "new code");
    }
    check(!call(MUNMAP, (long)code, 4096, 0, 0, 0, 0), "munmap of code");
}

/* Much more addresses than memory, as JavaScript reserves them. */
static void test_address_space(void) {
    enum { READ = 0, OPEN = 2, CLOSE = 3, MMAP = 9, MPROTECT = 10, MUNMAP = 11, MADVISE = 28 };
    word size = 16ul << 30;
    char *room = (char *)call(MMAP, 0, size, 0, 0x4022, -1, 0);
    check((word)room < 1ul << 47, "16 GiB of addresses");
    char *part = room + (9ul << 30);
    check(!call(MPROTECT, (long)part, 1 << 20, 3, 0, 0, 0), "a part of them gets memory");
    part[5000] = 1;
    check(!call(MADVISE, (long)part, 1 << 20, 4, 0, 0, 0) && !part[5000], "MADV_DONTNEED");
    part[5000] = 2;
    char line[13] = {0};
    long maps = call(OPEN, (long)"/proc/self/maps", 0, 0, 0, 0, 0);
    check(maps >= 0 && call(READ, maps, (long)line, 12, 0, 0, 0) == 12, "/proc/self/maps");
    call(CLOSE, maps, 0, 0, 0, 0, 0);
    check(!call(MUNMAP, (long)room, size, 0, 0, 0, 0), "munmap of the addresses");
}

/* A child that is looked at first and waited for later. */
static void test_children(void) {
    enum { FORK = 57, WAIT = 61, WAITID = 247, ENDED = 4, NOW = 1, KEEP = 0x1000000 };
    long child = call(FORK, 0, 0, 0, 0, 0, 0);
    if (!child) leave(3);
    int info[32] = {0}, status = 0;
    check(!call(WAITID, 1, child, (long)info, ENDED | KEEP, 0, 0), "waitid with WNOWAIT");
    check(info[0] == 17 && info[4] == child && info[6] == 3, "how it has ended");
    check(!call(WAITID, 1, child, (long)info, ENDED | KEEP | NOW, 0, 0), "a second look");
    check(call(WAIT, child, (long)&status, 0, 0, 0, 0) == child && status == 3 << 8, "wait4 after it");
    check(call(WAIT, child, (long)&status, 0, 0, 0, 0) == -10, "but only once");
}

struct message {
    void *name;
    unsigned name_length;
    word *parts;
    word count;
    void *control;
    word control_length;
    int flags;
};

/* Messages that keep their borders and carry descriptors, as parts of a browser talk to each other. */
static void test_packets(void) {
    enum { READ = 0, WRITE = 1, OPEN = 2, CLOSE = 3, SEND = 46, RECEIVE = 47, PAIR = 53, MEMFD = 319 };
    int ends[2], got = -1;
    check(!call(PAIR, 1, 5, 0, (long)ends, 0, 0), "socketpair of packets");
    call(WRITE, ends[0], (long)"one", 3, 0, 0, 0);
    long file = call(MEMFD, (long)"passed", 0, 0, 0, 0, 0);
    check(call(WRITE, file, (long)"inside", 6, 0, 0, 0) == 6, "a file to pass on");
    char text[8] = "two";
    word parts[2] = {(word)text, 3};
    /* The length, SOL_SOCKET and SCM_RIGHTS, and the descriptor. */
    struct { word length; int level, kind, fd, rest; } control = {20, 1, 1, file, 0};
    struct message message = {0, 0, parts, 1, &control, sizeof control, 0};
    check(call(SEND, ends[0], (long)&message, 0, 0, 0, 0) == 3, "sendmsg with a descriptor");
    check(call(READ, ends[1], (long)text, 8, 0, 0, 0) == 3 && text[0] == 'o', "the first packet alone");
    parts[1] = 8, control.fd = -1;
    message.control_length = sizeof control;
    check(call(RECEIVE, ends[1], (long)&message, 0, 0, 0, 0) == 3 && text[0] == 't', "recvmsg");
    got = control.fd;
    check(got > 2 && got != file, "the descriptor in it");
    /* It has the same file, which can be opened once more. */
    char name[] = "/proc/self/fd/00";
    name[14] += got / 10, name[15] += got % 10;
    if (got < 10) name[14] = '0' + got, name[15] = 0;
    long again = call(OPEN, (long)name, 0, 0, 0, 0, 0);
    check(again >= 0 && call(READ, again, (long)text, 8, 0, 0, 0) == 6 && text[0] == 'i', "/proc/self/fd");
    int all[] = {ends[0], ends[1], file, got, again};
    for (int i = 0; i < 5; i++) check(!call(CLOSE, all[i], 0, 0, 0, 0, 0), "close");
}

/* A browser with some pages has more than a hundred open files, and still gets new ones in messages. */
static void test_many_files(void) {
    enum { WRITE = 1, OPEN = 2, CLOSE = 3, SEND = 46, RECEIVE = 47, PAIR = 53, UNLINK = 87, MANY = 300 };
    int files[MANY], ends[2];
    char name[] = "/tmp/many-files", text[1] = "m";
    for (int i = 0; i < MANY; i++) {
        files[i] = call(OPEN, (long)name, i ? 0 : 0102, 0600, 0, 0, 0);
        check(files[i] > 2, "many open files");
        if (!i) check(call(WRITE, files[0], (long)"abc", 3, 0, 0, 0) == 3, "write to the first");
    }
    check(!call(PAIR, 1, 1, 0, (long)ends, 0, 0), "socketpair");
    word parts[2] = {(word)text, 1};
    struct { word length; int level, kind, fd, rest; } control = {20, 1, 1, files[MANY - 1], 0};
    struct message message = {0, 0, parts, 1, &control, sizeof control, 0};
    check(call(SEND, ends[0], (long)&message, 0, 0, 0, 0) == 1, "sendmsg with an open file");
    control.fd = -1;
    check(call(RECEIVE, ends[1], (long)&message, 0, 0, 0, 0) == 1, "recvmsg with many open files");
    check(control.fd > files[MANY - 1] && !message.flags, "one more open file");
    call(CLOSE, control.fd, 0, 0, 0, 0, 0);
    for (int i = 0; i < 2; i++) call(CLOSE, ends[i], 0, 0, 0, 0, 0);
    for (int i = 0; i < MANY; i++) check(!call(CLOSE, files[i], 0, 0, 0, 0, 0), "close many files");
    check(!call(UNLINK, (long)name, 0, 0, 0, 0, 0), "unlink");
}

/* An open file by its name in /proc. systemd writes /etc/machine-id this way: it opens the file only
 * as a place first, and then opens that for writing. */
static void test_named_files(void) {
    enum { READ = 0, WRITE = 1, OPEN = 2, CLOSE = 3, SYNC = 74, TRUNCATE = 77, UNLINK = 87, CHMOD = 90 };
    enum { READLINK = 89, DENTS = 217, PLACE = 0x200000, FOLDER = 0200000 };
    char file[] = "/tmp/named-file", name[] = "/proc/self/fd/00", text[600];
    long fd = call(OPEN, (long)file, 0102, 0600, 0, 0, 0);
    check(fd >= 0 && call(WRITE, fd, (long)"old text", 8, 0, 0, 0) == 8, "write a file");
    check(!call(CLOSE, fd, 0, 0, 0, 0, 0), "close it");
    long place = call(OPEN, (long)file, PLACE, 0, 0, 0, 0);
    check(place >= 0 && place < 100, "open a file as a place");
    name[14] = '0' + place / 10;
    name[15] = '0' + place % 10;
    long length = call(READLINK, (long)name, (long)text, sizeof text, 0, 0, 0);
    check(length == sizeof file - 1 && text[5] == 'n' && text[length - 1] == 'e', "the name of an open file");
    check(!call(CHMOD, (long)name, 0600, 0, 0, 0, 0), "chmod of an open file");
    check(call(OPEN, (long)name, 0302, 0600, 0, 0, 0) == -17, "an open file is not new");
    fd = call(OPEN, (long)name, 2, 0, 0, 0, 0);
    check(fd >= 0 && fd != place && !call(TRUNCATE, fd, 0, 0, 0, 0, 0), "open it for writing");
    check(call(WRITE, fd, (long)"new", 3, 0, 0, 0) == 3 && !call(SYNC, fd, 0, 0, 0, 0, 0), "write to it");
    check(!call(CLOSE, fd, 0, 0, 0, 0, 0), "close what was written");
    fd = call(OPEN, (long)name, 0, 0, 0, 0, 0);
    check(call(READ, fd, (long)text, sizeof text, 0, 0, 0) == 3 && text[0] == 'n', "read it again");
    /* The folder has that file at least. */
    long folder = call(OPEN, (long)"/tmp", PLACE | FOLDER, 0, 0, 0, 0);
    check(folder >= 0 && folder < 100, "open a folder as a place");
    name[14] = '0' + folder / 10;
    name[15] = '0' + folder % 10;
    long again = call(OPEN, (long)name, FOLDER, 0, 0, 0, 0);
    check(again >= 0 && again != folder, "open a folder once more");
    check(call(DENTS, again, (long)text, sizeof text, 0, 0, 0) > 0, "read that folder");
    call(CLOSE, again, 0, 0, 0, 0, 0);
    call(CLOSE, folder, 0, 0, 0, 0, 0);
    check(!call(UNLINK, (long)file, 0, 0, 0, 0, 0), "unlink while it is open");
    call(CLOSE, fd, 0, 0, 0, 0, 0);
    call(CLOSE, place, 0, 0, 0, 0, 0);
}

/* Wishes for the order of disk requests are remembered. */
static void test_disk_wishes(void) {
    enum { SET = 251, GET = 252 };
    check(!call(GET, 1, 0, 0, 0, 0, 0), "ioprio_get without a wish");
    check(!call(SET, 1, 0, 2 << 13 | 5, 0, 0, 0), "ioprio_set");
    check(call(GET, 1, 0, 0, 0, 0, 0) == (2 << 13 | 5), "ioprio_get");
    check(call(SET, 9, 0, 0, 0, 0, 0) == -22, "ioprio_set for nobody");
}

/* What Mesa says to a server of virgl: a picture of 4 times 4 pixels, which is cleared and read. */
static void test_drawing(void) {
    enum { READ = 0, WRITE = 1, CLOSE = 3, SOCKET = 41, CONNECT = 42, HALF = 0x3F000000, ONE = 0x3F800000 };
    static const struct { short family; char path[108]; } server = {1, "/tmp/.virgl_test"};
    static const unsigned text[] = {
        /* A picture (1): flat, blue first, to draw into. */
        10, 2, 1, 2, 1, 2, 4, 4, 1, 1, 0, 0,
        /* It becomes the target (2) and is cleared: red, half of green, no blue, opaque. */
        19, 6, 5 << 16 | 8 << 8 | 1, 2, 1, 1, 0, 0, 3 << 16 | 5, 1, 0, 2,
        8 << 16 | 7, 4, ONE, HALF, 0, ONE, 0, 0, 0,
        /* All of it: rows of 16 bytes, 64 bytes. */
        11, 4, 1, 0, 16, 0, 0, 0, 0, 4, 4, 1, 64,
    };
    long link = call(SOCKET, 1, 1, 0, 0, 0, 0);
    check(link >= 0 && !call(CONNECT, link, (long)&server, sizeof server, 0, 0, 0), "connect to draw");
    /* In two parts, which do not end with a message. */
    check(call(WRITE, link, (long)text, 60, 0, 0, 0) == 60, "write a part of what to draw");
    check(call(WRITE, link, (long)text + 60, sizeof text - 60, 0, 0, 0) == sizeof text - 60, "write the rest");
    unsigned pixels[16] = {0};
    check(call(READ, link, (long)pixels, sizeof pixels, 0, 0, 0) == sizeof pixels, "read the picture");
    for (int i = 0; i < 16; i++) check((pixels[i] | 0x100) == 0xFFFF8100 || pixels[i] == 0xFFFF7F00, "its color");
    check(!call(CLOSE, link, 0, 0, 0, 0, 0), "close what draws");
}

/* The name of a program in lists of processes. */
static void test_name(void) {
    enum { READ = 0, OPEN = 2, CLOSE = 3, PRCTL = 157, SET = 15, GET = 16 };
    char name[16] = {0}, line[16] = {0};
    check(!call(PRCTL, GET, (long)name, 0, 0, 0, 0) && name[0], "PR_GET_NAME");
    check(!call(PRCTL, SET, (long)"A longer name than fits", 0, 0, 0, 0), "PR_SET_NAME");
    check(!call(PRCTL, GET, (long)line, 0, 0, 0, 0) && line[14] == 't' && !line[15], "15 letters of it");
    long file = call(OPEN, (long)"/proc/self/comm", 0, 0, 0, 0, 0);
    check(file >= 0 && call(READ, file, (long)line, 16, 0, 0, 0) == 16, "/proc/self/comm");
    check(line[0] == 'A' && line[14] == 't' && line[15] == '\n', "the name without ours in front");
    call(CLOSE, file, 0, 0, 0, 0, 0);
    call(PRCTL, SET, (long)name, 0, 0, 0, 0);
}

/* A short tone on the sound card, with the calls that ALSA's library makes. */
/* System calls leave alone what lies below the stack. */
static void test_stack(void) {
    word changed;
    __asm__ volatile("lea -8192(%%rsp), %%rdi\n"
                     "mov $1000, %%ecx\n"
                     "mov $0x5A5A, %%eax\n"
                     "rep stosq\n"
                     "mov $39, %%eax\n"
                     "syscall\n"
                     "lea -8192(%%rsp), %%rdi\n"
                     "mov $1000, %%ecx\n"
                     "xor %%edx, %%edx\n"
                     "1: cmpq $0x5A5A, (%%rdi)\n"
                     "je 2f\n"
                     "inc %%rdx\n"
                     "2: add $8, %%rdi\n"
                     "dec %%ecx\n"
                     "jnz 1b\n"
                     : "=d"(changed)
                     :
                     : "rax", "rcx", "rdi", "r11", "memory", "cc");
    check(!changed, "memory below the stack");
}

static void test_sound(void) {
    enum { OPEN = 2, CLOSE = 3, POLL = 7, MMAP = 9, MUNMAP = 11, IOCTL = 16, OUT = 4 };
    enum { REFINE = 0xC2604110, PARAMS, FREE = 0x4112, PREPARE = 0x4140, DRAIN = 0x4144, SEND = 0x40184150 };
    enum { RATE = 48000, LENGTH = 9600, PERIOD = 3600 };
    static unsigned params[608 / 4];
    static short tone[LENGTH * 2];
    long fd = call(OPEN, (long)"/dev/snd/controlC0", 02, 0, 0, 0, 0);
    if (fd < 0) return; /* This computer has no sound. */
    call(CLOSE, fd, 0, 0, 0, 0, 0);
    fd = call(OPEN, (long)"/dev/snd/pcmC0D0p", 02, 0, 0, 0, 0);
    check(fd >= 0, "open the sound card");
    for (int i = 0; i < 24; i++) params[1 + i] = ~0u;
    for (int i = 0; i < 12; i++) params[65 + i * 3 + 1] = ~0u;
    check(!call(IOCTL, fd, REFINE, (long)params, 0, 0, 0), "what the card can do");
    unsigned *rate = &params[65 + 3 * 3], *period = &params[65 + 5 * 3], *size = &params[65 + 9 * 3];
    check(rate[0] < RATE && rate[1] > RATE && period[0] < PERIOD && period[1] > PERIOD, "its limits");
    rate[0] = rate[1] = RATE;
    period[0] = period[1] = PERIOD;
    size[0] = size[1] = PERIOD * 4;
    check(!call(IOCTL, fd, PARAMS, (long)params, 0, 0, 0) && size[0] == PERIOD * 4, "choose a buffer");
    long memory = call(MMAP, 0, PERIOD * 16, 3, 1, fd, 0);
    check(memory > 0 && !call(MUNMAP, memory, PERIOD * 16, 0, 0, 0, 0), "memory of the card");
    check(!call(IOCTL, fd, PREPARE, 0, 0, 0, 0), "prepare to play");
    for (int i = 0; i < LENGTH; i++) tone[i * 2] = tone[i * 2 + 1] = i / 50 % 2 ? 800 : -800;
    struct { long done; const short *from; word count; } transfer = {0, tone, LENGTH};
    check(!call(IOCTL, fd, SEND, (long)&transfer, 0, 0, 0) && transfer.done == LENGTH, "play a tone");
    struct { int fd; short wanted, found; } wait = {fd, OUT, 0};
    check(call(POLL, (long)&wait, 1, 2000, 0, 0, 0) == 1 && wait.found == OUT, "poll of the card");
    check(!call(IOCTL, fd, DRAIN, 0, 0, 0, 0), "play to the end");
    check(!call(IOCTL, fd, FREE, 0, 0, 0, 0) && !call(CLOSE, fd, 0, 0, 0, 0, 0), "close the card");
}

__attribute__((used)) static void start(word *stack) {
    enum { MMAP = 9, MPROTECT = 10, MUNMAP = 11, BRK = 12, FORK = 57, WAIT = 61, PRCTL = 158 };
    word *memory, value;
    int status = 0;
    check(stack[0] == 2 && ((char *)stack[2])[0] == 'x', "arguments");
    own[1] = 42;
    check(!call(PRCTL, 0x1002, (long)own, 0, 0, 0, 0), "arch_prctl");
    long child = call(FORK, 0, 0, 0, 0, 0, 0);
    __asm__("mov %%fs:8, %0" : "=r"(value));
    check(value == 42, "thread pointer");
    if (!child) leave(7);
    check(call(WAIT, child, (long)&status, 0, 0, 0, 0) == child && status == 7 << 8, "wait4");
    memory = (word *)call(MMAP, 0, 1 << 20, 3, 0x22, -1, 0);
    check((word)memory < 1ul << 47, "mmap");
    memory[1000] = 5;
    check(!memory[0] && memory[1000] == 5, "zeroed memory");
    check(!call(MPROTECT, (long)memory, 4096, 1, 0, 0, 0), "mprotect");
    check(!call(MUNMAP, (long)memory, 1 << 20, 0, 0, 0, 0), "munmap");
    word end = call(BRK, 0, 0, 0, 0, 0, 0);
    check(call(BRK, end + 100000, 0, 0, 0, 0, 0) == (long)(end + 100000), "brk");
    ((char *)end)[99999] = 1;
    test_shared();
    test_terminal();
    test_close_range();
    test_lock();
    test_file_ids();
    test_events();
    test_simple();
    test_watch();
    test_shared_memory();
    test_semaphores();
    test_messages();
    test_code();
    test_address_space();
    test_children();
    test_packets();
    test_many_files();
    test_named_files();
    test_disk_wishes();
    test_name();
    test_stack();
    test_sound();
    test_drawing();
    check(call(9999, 0, 0, 0, 0, 0, 0) == -38, "unknown system call");
    say("LINUX OK\n");
    leave(0);
}

__asm__(".global _start\n_start:\n    mov %rsp, %rdi\n    call start\n");
