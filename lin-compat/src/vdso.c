/* The small library that every program made for Linux finds in its memory. Its C library asks there
 * what time it is, without a system call. Large programs do that thousands of times each second.
 *
 * It is an ELF file that is made here, as the ELF specification and vdso(7) describe it. It lies
 * outside of this program, so that its system calls are those of Linux. */
#include "linux.h"

#ifdef __x86_64__

#include <string.h>

/* Set by `new_time`, read by the code below: 1970 in milliseconds before the start of the system,
 * and the uptime when that was asked last. */
__attribute__((used)) static volatile int64_t offset;
__attribute__((used)) static volatile uint64_t checked;
/* Where the kernel writes the uptime in milliseconds. */
__attribute__((used)) static const volatile uint64_t *uptime;

/* Like the system call, the time moves on in steps of the timer. The PC's clock is compared with it
 * once a second, by the system call. */
__asm__(".pushsection .rodata\n"
        "code_start:\n"
        /* edi = clock, rsi = where to. Clocks 0 and 5 are the time of day, others the uptime. */
        "code_clock:\n"
        "    cmp $7, %edi\n"
        "    ja 2f\n"
        "    mov $0xF3, %eax\n"
        "    bt %edi, %eax\n"
        "    jnc 2f\n"
        "    movabs uptime, %rax\n"
        "    mov (%rax), %rax\n"
        "    mov $0x21, %ecx\n"
        "    bt %edi, %ecx\n"
        "    jnc 1f\n"
        "    mov %rax, %r8\n"
        "    movabs $checked, %rcx\n"
        "    sub (%rcx), %r8\n"
        "    cmp $1000, %r8\n"
        "    jae 2f\n"
        "    movabs $offset, %rcx\n"
        "    add (%rcx), %rax\n"
        "1:  xor %edx, %edx\n"
        "    mov $1000, %ecx\n"
        "    div %rcx\n"
        "    imul $1000000, %rdx, %rdx\n"
        "    mov %rax, (%rsi)\n"
        "    mov %rdx, 8(%rsi)\n"
        "    xor %eax, %eax\n"
        "    ret\n"
        "2:  mov $228, %eax\n"
        "    syscall\n"
        "    ret\n"
        /* rdi = where to, rsi = the time zone, which nobody uses. */
        "code_day:\n"
        "    test %rdi, %rdi\n"
        "    jz 3f\n"
        "    test %rsi, %rsi\n"
        "    jnz 3f\n"
        "    movabs uptime, %rax\n"
        "    mov (%rax), %rax\n"
        "    mov %rax, %r8\n"
        "    movabs $checked, %rcx\n"
        "    sub (%rcx), %r8\n"
        "    cmp $1000, %r8\n"
        "    jae 3f\n"
        "    movabs $offset, %rcx\n"
        "    add (%rcx), %rax\n"
        "    xor %edx, %edx\n"
        "    mov $1000, %ecx\n"
        "    div %rcx\n"
        "    imul $1000, %rdx, %rdx\n"
        "    mov %rax, (%rdi)\n"
        "    mov %rdx, 8(%rdi)\n"
        "    xor %eax, %eax\n"
        "    ret\n"
        "3:  mov $96, %eax\n"
        "    syscall\n"
        "    ret\n"
        "code_end:\n"
        ".popsection\n");
extern const char code_start[], code_clock[], code_day[], code_end[];

struct symbol {
    uint32_t name;
    uint8_t info, other;
    uint16_t section;
    uint64_t value, size;
};

struct image {
    struct elf header;
    struct segment parts[2];
    uint64_t dynamic[7][2];
    struct symbol symbols[3];
    /* One list with all symbols. */
    uint32_t hash[2 + 1 + 3];
    char names[64];
    char code[512];
};

void new_time(void) {
    extern int64_t __delta_clock_offset(void);
    if (!uptime) return;
    uint64_t now = *uptime;
    offset = __delta_clock_offset();
    checked = now;
}

/* Puts it into memory. Returns where, or 0 without a clock in the kernel. */
uintptr_t make_vdso(void) {
    static const char names[] = "\0linux-vdso.so.1\0__vdso_clock_gettime\0__vdso_gettimeofday";
    enum { NAME = 1, CLOCK = 17, DAY = 38 };
    enum { HASH = 4, STRINGS, SYMBOLS, STRINGS_SIZE = 10, SYMBOL_SIZE, OWN_NAME = 14 };
    enum { DYNAMIC = 2, READ = 4, FUNCTION = 1 << 4 | 2 };
    _Static_assert(sizeof names <= 64 && sizeof(struct image) <= PAGE, "it is one page");
    size_t length = code_end - code_start;
    uint64_t address;
    if (delta_call(FOREIGN, FOREIGN_CLOCK, (long)&address, 0, 0) < 0) return 0;
    long place = delta_call(VM_ALLOCATE, 1, 0, 0, 0);
    if (place < 0 || length > sizeof((struct image *)0)->code) return 0;
    struct image *it = (struct image *)place;
#define AT(member) offsetof(struct image, member)
    *it = (struct image){
        .header = {.magic = "\177ELF", .class = 2, .data = 1, .version = 1,
                   .type = TYPE_ANYWHERE, .machine = MACHINE_X86_64,
                   .version2 = 1, .segments = AT(parts), .size = sizeof(struct elf),
                   .segment_size = sizeof(struct segment), .segment_count = 2},
        .parts = {{.type = LOAD, .flags = READ | EXECUTE, .file_size = sizeof *it,
                   .memory_size = sizeof *it, .align = PAGE},
                  {.type = DYNAMIC, .flags = READ, .offset = AT(dynamic), .address = AT(dynamic),
                   .physical = AT(dynamic), .file_size = sizeof it->dynamic,
                   .memory_size = sizeof it->dynamic, .align = 8}},
        .dynamic = {{HASH, AT(hash)}, {STRINGS, AT(names)}, {SYMBOLS, AT(symbols)},
                    {STRINGS_SIZE, sizeof names}, {SYMBOL_SIZE, sizeof(struct symbol)},
                    {OWN_NAME, NAME}},
        .symbols = {{0},
                    {CLOCK, FUNCTION, 0, 1, AT(code) + (code_clock - code_start), code_day - code_clock},
                    {DAY, FUNCTION, 0, 1, AT(code) + (code_day - code_start), code_end - code_day}},
        .hash = {1, 3, 1, 0, 2, 0},
    };
    memcpy(it->names, names, sizeof names);
    memcpy(it->code, code_start, length);
    if (delta_call(VM_PROTECT, place, 1, 1 | 4, 0) < 0) return 0;
    uptime = (const volatile uint64_t *)address;
    new_time();
    return place;
}

#else

void new_time(void) {}
uintptr_t make_vdso(void) {
    return 0;
}

#endif
