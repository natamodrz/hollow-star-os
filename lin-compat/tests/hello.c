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
    check((word)memory < 1ul << 31, "mmap");
    memory[1000] = 5;
    check(!memory[0] && memory[1000] == 5, "zeroed memory");
    check(!call(MPROTECT, (long)memory, 4096, 1, 0, 0, 0), "mprotect");
    check(call(MPROTECT, (long)memory, 4096, 7, 0, 0, 0) == -13, "never writable and executable");
    check(!call(MUNMAP, (long)memory, 1 << 20, 0, 0, 0, 0), "munmap");
    word end = call(BRK, 0, 0, 0, 0, 0, 0);
    check(call(BRK, end + 100000, 0, 0, 0, 0, 0) == (long)(end + 100000), "brk");
    ((char *)end)[99999] = 1;
    test_shared();
    test_terminal();
    test_close_range();
    test_lock();
    test_file_ids();
    check(call(9999, 0, 0, 0, 0, 0, 0) == -38, "unknown system call");
    say("LINUX OK\n");
    leave(0);
}

__asm__(".global _start\n_start:\n    mov %rsp, %rdi\n    call start\n");
