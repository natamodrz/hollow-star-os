/* The Linux layer: runs programs made for Linux on x86_64. Written from the public descriptions of
 * the system calls (man-pages, the System V ABI), not from the Linux kernel. */
#ifndef LINUX_H
#define LINUX_H

#include <stddef.h>
#include <stdint.h>
#include <sys/types.h>

#define PAGE 4096ul
#define PAGE_UP(n) (((n) + PAGE - 1) & ~(PAGE - 1))
/* Where this program lies (`build.rs`), so that the usual addresses are free for the others. */
#define OWN_START 0x1F000000ul
#define OWN_END 0x20000000ul
#define USER_END 0x80000000ul

/* The registers of the program, as the kernel saves them (`delta_abi::signal::Frame`). */
struct frame {
    uint64_t r15, r14, r13, r12, r11, r10, r9, r8, rbp, rdi, rsi, rdx, rcx, rbx, rax;
    uint64_t vector, error, rip, cs, rflags, rsp, ss;
    uint32_t mask, pad;
};

/* System calls of the Delta Kernel. The result is negative on errors, with the numbers of Linux. */
long delta_call(long number, long a, long b, long c, long d);
enum { VM_ALLOCATE = 50, VM_PROTECT = 51, FOREIGN = 127 };
enum { FOREIGN_HANDLER, FOREIGN_THREAD_POINTER, FOREIGN_MAP, FOREIGN_UNMAP };

/* memory.c */
void set_break(uintptr_t end);
long linux_brk(uintptr_t end);
long linux_mmap(uintptr_t at, size_t length, int protection, int flags, int fd, long offset);
long linux_munmap(uintptr_t at, size_t length);
long linux_mprotect(uintptr_t at, size_t length, int protection);
long linux_mremap(uintptr_t at, size_t old, size_t length, int flags);

/* files.c */
#define PATH_LENGTH 256
extern const char *linux_root;
/* The path of a file for our system. `folder` is a descriptor or AT_FDCWD. Returns 0 or an error. */
int real_path(int folder, const char *path, char out[PATH_LENGTH]);
long linux_open(int folder, const char *path, int flags, int mode);
long linux_close(int fd);
long linux_stat(int folder, const char *path, void *out, int flags);
long linux_fstat(int fd, void *out);
long linux_getdents(int fd, void *out, size_t size);
long linux_ioctl(int fd, unsigned long request, void *argument);
long linux_getcwd(char *out, size_t size);
void folder_copied(int fd, int copy);

/* main.c */
int is_linux_program(const char *path);
long linux_execve(const char *path, char **arguments, char **variables);

/* calls.c */
void linux_call(struct frame *frame);

/* Result of a function of the C library, as Linux gives it. */
long result(long value);

#endif
