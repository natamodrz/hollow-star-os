/* The Linux layer: runs programs made for Linux on x86_64. Written from the public descriptions of
 * the system calls (man-pages, the System V ABI), not from the Linux kernel. */
#ifndef LINUX_H
#define LINUX_H

#include <stddef.h>
#include <stdint.h>
#include <sys/types.h>
#include <sys/uio.h>
#include <time.h>

#define PAGE 4096ul
#define PAGE_UP(n) (((n) + PAGE - 1) & ~(PAGE - 1))
/* Where this program lies (`build.rs`), so that the usual addresses are free for the others. */
#define OWN_START 0x1F000000ul
#define OWN_END 0x20000000ul
#define USER_END 0x80000000ul
/* Addresses above those that our system gives programs: this layer chooses them for `mmap`. */
#define WIDE_START 0x100000000ul
#define WIDE_END 0x7FFFFFFFF000ul

/* The registers of the program, as the kernel saves them (`delta_abi::signal::Frame`). */
struct frame {
    uint64_t r15, r14, r13, r12, r11, r10, r9, r8, rbp, rdi, rsi, rdx, rcx, rbx, rax;
    uint64_t vector, error, rip, cs, rflags, rsp, ss;
    uint32_t mask, pad;
};

/* `struct msghdr` with the sizes of Linux. */
struct linux_message {
    void *name;
    uint32_t name_length;
    struct iovec *parts;
    size_t count;
    void *control;
    size_t control_length;
    int flags;
};

/* What a message has besides its bytes. Only descriptors are passed; `size` counts the head too. */
struct linux_addition {
    size_t size;
    int level, kind;
    int values[];
};

/* ELF files. */
struct elf {
    uint8_t magic[4], class, data, version, system, rest[8];
    uint16_t type, machine;
    uint32_t version2;
    uint64_t entry, segments, sections;
    uint32_t flags;
    uint16_t size, segment_size, segment_count, section_size, section_count, names;
};

struct segment {
    uint32_t type, flags;
    uint64_t offset, address, physical, file_size, memory_size, align;
};

enum { TYPE_FIXED = 2, TYPE_ANYWHERE = 3, MACHINE_X86_64 = 62 };
enum { LOAD = 1, INTERPRETER = 3, MAX_SEGMENTS = 32 };
enum { EXECUTE = 1, WRITE = 2, READ = 4 };

/* System calls of the Delta Kernel. The result is negative on errors, with the numbers of Linux. */
long delta_call(long number, long a, long b, long c, long d);
enum { VM_ALLOCATE = 50, VM_PROTECT = 51, FOREIGN = 127 };
enum { THREAD_CREATE = 114, THREAD_EXIT = 115, THREAD_JOIN = 116, GET_TID = 117, THREAD_SLEEP = 118 };
enum {
    FOREIGN_HANDLER,
    FOREIGN_THREAD_POINTER,
    FOREIGN_MAP,
    FOREIGN_UNMAP,
    FOREIGN_WAIT,
    FOREIGN_WAKE,
    FOREIGN_SWITCH,
    FOREIGN_AREA,
    FOREIGN_CLOCK,
    FOREIGN_NAME,
    FOREIGN_STACK
};

/* vdso.c */
uintptr_t make_vdso(void);
/* The time was asked with a system call. */
void new_time(void);

/* memory.c */
/* A file that is only memory and that programs can share. */
long linux_memfd(const char *name, unsigned flags);
long linux_mincore(uintptr_t at, size_t length, unsigned char *out);
void set_break(uintptr_t end);
long linux_brk(uintptr_t end);
long linux_mmap(uintptr_t at, size_t length, int protection, int flags, int fd, long offset);
long linux_munmap(uintptr_t at, size_t length);
long linux_mprotect(uintptr_t at, size_t length, int protection);
int is_memory(int fd);
/* The descriptor that `path` names (/proc/self/fd/1), or -1. */
int named_descriptor(const char *path);
/* Takes the name of shared memory away. 1: `path` is not in /dev/shm. */
int unlink_shared(const char *path);
long linux_madvise(uintptr_t at, size_t length, int advice);
/* Writes changed files of shared mappings. */
long linux_msync(uintptr_t at, size_t length);
void save_mappings(void);
/* Whether a file is written when these addresses are given back. */
int maps_file(uintptr_t at, size_t length);
long linux_mremap(uintptr_t at, size_t old, size_t length, int flags);

/* The stack of the first thread, for /proc/self/maps. */
extern uintptr_t first_stack;
/* Writes what is in /proc/self/maps to a file. */
void write_maps(int fd);

/* threads.c */
/* Whether there are other threads. Then `linux_call` holds a lock. */
extern volatile int threads_used;
void lock_calls(void);
void unlock_calls(void);
/* A second lock, for calls that use files. It is taken before the other one, and a thread that has both
 * waits for the file server without the other one. So a slow disk stops only calls about files. */
void lock_files(void);
void unlock_files(void);
int has_files(void);
/* Around each request to the file server. */
void linux_watch_waiting(void); /* main.rs */
unsigned before_waiting(void);
void after_waiting(unsigned token);
/* Waits without the lock until `call` would not wait, and takes it. */
void lock_for(const struct frame *frame);
/* Forgets the threads that have ended. Called with the lock; returns whether it is still held, which
 * it is not when no thread is left. */
int clean_threads(void);
/* Gives the first thread a stack for the work of this layer. That of the program may be too small for
 * it, and there are programs that read what lies below their own stack pointer. */
void use_own_stack(void);
/* In the child of `fork`, which has only one thread. */
void forget_threads(void);
long new_thread(const struct frame *frame, unsigned long flags, uintptr_t stack, int *parent_id,
                int *child_id, uintptr_t thread_pointer);
/* The end of the calling thread. Returns if it is the last one. */
void end_thread(void);
void set_clear_address(int *address);
long linux_futex(uint32_t *at, int what, uint32_t value, const void *limit);

/* names.c */
#define PATH_LENGTH 256
/* Files of this layer: libraries, `sudo` and `debian-full` (lin-compat/files). Always shown. */
#define OWN_FILES "/system/share/linux"
extern const char *linux_root;
enum kind { MISSING, OTHER, FOLDER, LINK };
/* Finds the path of a file for our system. `folder` is a descriptor or AT_FDCWD, `follow` tells
 * whether a link at the end is followed. Returns an `enum kind` or an error. */
long find_file(int folder, const char *path, int follow, char real[PATH_LENGTH]);
/* A path of our system as the program knows it. */
const char *seen_path(const char *real);
int is_listed(const char *folder, const char *name);
/* Length of the target of the link in the file `real`, or 0. */
int read_target(const char *real, char target[PATH_LENGTH]);
void forget_names(void);
/* Whether this program has just made a second name for the file, and the number of both. */
int has_two_names(const char *real, uint64_t *number);
long linux_readlink(int folder, const char *path, char *out, size_t size);
long linux_symlink(const char *target, int folder, const char *path);
long linux_link(int from_folder, const char *from, int folder, const char *path, int follow);
long linux_unlink(int folder, const char *path, int remove_folder);
long linux_rename(int from_folder, const char *from, int folder, const char *path, int flags);

/* files.c */
/* The path of an open folder or of the current one (AT_FDCWD). */
long folder_path(int fd, char out[PATH_LENGTH]);
/* The name of an open file or folder as programs see it, or 0. */
int descriptor_name(int fd, char out[PATH_LENGTH]);
long linux_open(int folder, const char *path, int flags, int mode);
long linux_close(int fd);
long linux_close_range(unsigned first, unsigned last, unsigned flags);
/* `struct stat` of Linux. */
struct linux_stat {
    uint64_t dev, ino, nlink;
    uint32_t mode, uid, gid, pad;
    uint64_t rdev;
    int64_t size, blksize, blocks;
    int64_t times[6], unused[3];
};
long linux_stat(int folder, const char *path, void *out, int flags);
long linux_fstat(int fd, void *out);
/* `old`: as `getdents` gives it, not `getdents64`. */
long linux_getdents(int fd, void *out, size_t size, int old);
long linux_seek(int fd, int64_t place, int from);
long linux_ioctl(int fd, unsigned long request, void *argument);
long linux_getcwd(char *out, size_t size);
void folder_copied(int fd, int copy);

/* terminals.c */
/* Opens `/dev/ptmx` or `/dev/pts/<number>`. */
long open_pty(const char *path, int flags);
void close_pty(int fd);
/* Whether we keep `fd` for ourselves. */
int pty_keeps(int fd);
int memory_keeps(int fd);
int events_keep(int fd);
void close_events(int fd);
void events_forked(void);
long linux_statx(int folder, const char *path, int flags, unsigned mask, void *out);
long linux_wait(int target, int *status, int options, int keep);
void forget_seen(void);
long linux_waitid(int kind, int id, void *out, int options);
struct iovec;
long linux_parts(int fd, const struct iovec *parts, int count, long place, int flags, int writes);
long linux_copy_range(int from, int64_t *from_place, int to, int64_t *to_place, size_t length,
                      unsigned flags);
long linux_mknod(int folder, const char *path, unsigned mode);
long linux_priority(int policy, int most);
long linux_watch(int fd, const char *path, unsigned mask);
long linux_semtimedop(int id, const void *steps, size_t count, const struct timespec *limit);
struct epoll_event;
long linux_epoll_ctl(int fd, int what, int of, struct epoll_event *event);
/* `mask` is one of Linux, or null. */
long linux_epoll_wait(int fd, void *events, int most, long ms, const unsigned long *mask);
void pty_forked(void);
/* Sets `known` to whether the request was one for a pseudoterminal. */
long pty_ioctl(int fd, unsigned long request, void *argument, int *known);

/* sound.c */
struct stat;
/* Whether `path` is a file of the sound card, which is only there if the system has one. */
int is_sound(const char *path);
/* 0 if `path` is none of them. */
int sound_stat(const char *path, struct stat *info);
long open_sound(const char *path, int flags);
/* After a system call, once a card was opened. */
extern int sound_used;
void tidy_stack(const struct frame *frame, long number);
void close_sound(int fd);
void sound_forked(void);
/* Sets `known` to whether `fd` belongs to the sound card. */
long sound_ioctl(int fd, unsigned long request, void *argument, int *known);
long sound_mmap(int fd, size_t length, long offset, int *known);
/* Whether `at` is memory of the card, which goes away with it. */
int sound_munmap(uintptr_t at);

/* main.c */
/* For /proc/self/exe. */
extern char program_path[PATH_LENGTH];
void linux_entry(void);
int is_linux_program(const char *path);
long own_name(char *name, int set);
long linux_execve(const char *path, char **arguments, char **variables);

/* graphics.c */
struct call_values;
long graphics_call(unsigned long number, const struct call_values *values);

/* drawing.c */
/* Whether a computer around this one can draw. */
int drawing_known(void);
/* Whether it is Hollow Star VM with a server for OpenGL 3.3, which is asked. */
/* What Hollow Star VM can do (`host_3d::FEATURES`), or 0. */
unsigned drawing_features(void);
int drawing_far(void);
/* These return whether they knew the descriptor, or the address. */
int drawing_connect(int fd, const void *address, size_t length, long *answer);
int drawing_call(const struct frame *frame, long *answer);
int drawing_map(size_t length, int protection, int fd, long *answer);
/* Once a program was connected. */
extern volatile int drawing_used;
void close_drawing(int fd);
void drawing_forked(void);

/* vulkan.c */
void vulkan_forked(void);
/* For the driver, which explains them (libs/vulkan/driver.h). */
int delta_vulkan_open(void);
int delta_vulkan_say(const void *messages, uint32_t size, void *answer, uint32_t back);
int delta_vulkan_region(uint32_t region, uint64_t size);
void *delta_vulkan_arena(uint32_t which, uint32_t size);
int delta_vulkan_copy(uint32_t how, uint32_t region, uint64_t at, uint32_t arena, uint64_t place, uint64_t size);
int delta_vulkan_wait(void);

/* calls.c */
void linux_call(struct frame *frame);

/* Result of a function of the C library, as Linux gives it. */
long result(long value);

#endif
