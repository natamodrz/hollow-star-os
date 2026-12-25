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
    check(call(9999, 0, 0, 0, 0, 0, 0) == -38, "unknown system call");
    say("LINUX OK\n");
    leave(0);
}

__asm__(".global _start\n_start:\n    mov %rsp, %rdi\n    call start\n");
