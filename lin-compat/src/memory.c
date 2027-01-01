/* Memory of programs for Linux. The kernel gives pages when they are used, so reserving much costs
 * little. */
#include "linux.h"

#include <errno.h>
#include <stdio.h>
#include <string.h>
#include <fcntl.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <unistd.h>

/* Files that are mapped to be written: they are written when the program asks for it or ends. */
#define SHARED 16
static struct shared {
    uintptr_t at;
    size_t length;
    int fd, process;
    long offset;
} shared[SHARED];

static long save(const struct shared *file, uintptr_t from, uintptr_t to) {
    if (from < file->at) from = file->at;
    if (to > file->at + file->length) to = file->at + file->length;
    /* A child of `fork` has only a copy. */
    if (file->process != getpid()) return 0;
    while (from < to) {
        ssize_t n = pwrite(file->fd, (void *)from, to - from, file->offset + (from - file->at));
        if (n <= 0) return n ? result(-1) : -EIO;
        from += n;
    }
    return 0;
}

long linux_msync(uintptr_t at, size_t length) {
    for (int i = 0; i < SHARED; i++) {
        struct shared *file = &shared[i];
        if (!file->length || at >= file->at + file->length || at + length <= file->at) continue;
        long error = save(file, at, at + length);
        if (error) return error;
    }
    return 0;
}

void save_mappings(void) {
    linux_msync(0, WIDE_END);
}

/* Free parts of the wide addresses below `next_room`, never side by side. Reserved memory that nobody
 * may use yet (PROT_NONE) has no pages, so only this knows that its addresses are taken. */
#define ROOMS 1024
static struct room {
    uintptr_t at, end;
} rooms[ROOMS];
static uintptr_t next_room = WIDE_START;

/* `from..to` is free from now on, whatever of it was free before. */
static void free_room(uintptr_t from, uintptr_t to) {
    struct room *place = 0;
    if (to > next_room) to = next_room;
    if (from < WIDE_START || from >= to) return;
    for (struct room *r = rooms; r < rooms + ROOMS; r++) {
        if (r->at && r->at <= to && r->end >= from) {
            if (r->at < from) from = r->at;
            if (r->end > to) to = r->end;
            r->at = 0;
        }
        if (!r->at) place = r;
    }
    if (to == next_room) next_room = from;
    /* Without a place for it, the addresses are lost. There are enough. */
    else if (place) *place = (struct room){from, to};
}

/* `from..to` is taken. */
static void use_room(uintptr_t from, uintptr_t to) {
    if (from < WIDE_START || from >= to) return;
    if (to > next_room) {
        uintptr_t gap = next_room;
        next_room = to;
        if (gap < from) free_room(gap, from);
    }
    for (struct room *r = rooms; r < rooms + ROOMS; r++) {
        if (!r->at || r->at >= to || r->end <= from) continue;
        struct room old = *r;
        r->at = 0;
        if (old.at < from) free_room(old.at, from);
        if (old.end > to) free_room(to, old.end);
        /* The parts may lie at any place now. */
        r = rooms - 1;
    }
}

/* Addresses for `length` bytes, or 0: the smallest free part that is large enough, else new ones. */
static uintptr_t find_room(size_t length) {
    struct room *best = 0;
    for (struct room *r = rooms; r < rooms + ROOMS; r++)
        if (r->at && r->end - r->at >= length && (!best || r->end - r->at < best->end - best->at))
            best = r;
    uintptr_t at = best ? best->at : next_room;
    if (!best && length > WIDE_END - next_room) return 0;
    use_room(at, at + length);
    return at;
}

/* Parts with the contents of files, as far as there is room for all. */
#define FILES 1024
static struct room files[FILES];
static int more_files;

static void add_file(uintptr_t at, uintptr_t end) {
    for (int i = 0; i < FILES; i++) {
        if (files[i].at) continue;
        files[i] = (struct room){at, end};
        return;
    }
    more_files = 1;
}

static long give_back(uintptr_t at, size_t length) {
    long error = delta_call(FOREIGN, FOREIGN_UNMAP, at, length / PAGE, 0);
    if (error) return error;
    for (int i = 0; i < FILES; i++)
        if (files[i].at >= at && files[i].end <= at + length) files[i].at = 0;
    free_room(at, at + length);
    return 0;
}

/* Maps of `memfd_create`, which our C library really shares. */
#define MEMORIES 1024
static struct {
    uintptr_t at;
    size_t length;
} memories[MEMORIES];

long linux_memfd(const char *name, unsigned flags) {
    enum { CLOSE = 1, SEALING = 2 };
    return result(memfd_create(name, flags & (CLOSE | SEALING)));
}

int is_memory(int fd) {
    return fcntl(fd, F_GET_SEALS, 0) >= 0;
}

static int memory_at(uintptr_t at) {
    for (int i = 0; i < MEMORIES; i++)
        if (memories[i].length && at >= memories[i].at && at - memories[i].at < memories[i].length)
            return i;
    return -1;
}

static long map_memory(size_t length, int protection, int fd, long offset) {
    for (int i = 0; i < MEMORIES; i++) {
        if (memories[i].length) continue;
        void *at = mmap(0, length, protection, MAP_SHARED | (fd < 0 ? MAP_ANONYMOUS : 0), fd, offset);
        if (at == MAP_FAILED) return result(-1);
        memories[i].at = (uintptr_t)at;
        memories[i].length = PAGE_UP(length);
        return (long)at;
    }
    return -ENOMEM;
}

/* Everything that is mapped is in memory: programs ask to learn whether an address is mapped. */
long linux_mincore(uintptr_t at, size_t length, unsigned char *out) {
    if (at % PAGE) return -EINVAL;
    size_t pages = PAGE_UP(length) / PAGE;
    if (!at || at >= WIDE_END || at + length > WIDE_END) return -ENOMEM;
    /* The kernel refuses to wait at an address that is not there. */
    for (size_t i = 0; i < pages; i++)
        if (delta_call(FOREIGN, FOREIGN_WAIT, at + i * PAGE, 0, 0) == -EFAULT) return -ENOMEM;
    memset(out, 1, pages);
    return 0;
}

/* Zeroed memory at `at`, whatever was there before. */
static long map_over(uintptr_t at, size_t length) {
    long error = linux_munmap(at, length);
    if (error < 0) return error;
    use_room(at, at + length);
    return delta_call(FOREIGN, FOREIGN_MAP, at, length / PAGE, 0);
}

/* The next memory from `from` on. */
static int next_area(uintptr_t from, uint64_t area[3]) {
    return delta_call(FOREIGN, FOREIGN_AREA, from, (long)area, 0) == 1;
}

/* Changes the rights where some of the pages are missing. `fill`: makes those. */
static long protect_parts(uintptr_t at, uintptr_t end, long wanted, int fill) {
    uint64_t area[3];
    for (uintptr_t from = at; from < end; from = area[1]) {
        if (!next_area(from, area) || area[0] >= end) area[0] = area[1] = end;
        if (area[1] > end) area[1] = end;
        long error = 0;
        if (fill && area[0] > from)
            error = delta_call(FOREIGN, FOREIGN_MAP, from, (area[0] - from) / PAGE, 0);
        if (!error && !fill && area[1] > area[0])
            error = delta_call(VM_PROTECT, area[0], (area[1] - area[0]) / PAGE, wanted, 0);
        if (error) return error;
    }
    return fill ? delta_call(VM_PROTECT, at, (end - at) / PAGE, wanted, 0) : 0;
}

static uintptr_t break_start, break_end;
uintptr_t first_stack;

/* C libraries look for the ends of their first stack here. The kernel does not know which file
 * something came from. */
void write_maps(int fd) {
    uint64_t area[3];
    uintptr_t from = 0;
    while (next_area(from, area)) {
        const char *name = area[0] <= first_stack && first_stack < area[1]  ? "[stack]"
                           : break_start <= area[0] && area[0] < break_end ? "[heap]"
                                                                           : "";
        dprintf(fd, "%08lx-%08lx r%c%cp 00000000 00:00 0 %*s%s\n", area[0], area[1],
                area[2] & PROT_WRITE ? 'w' : '-', area[2] & PROT_EXEC ? 'x' : '-', *name ? 26 : 0, "",
                name);
        from = area[1];
    }
}

void set_break(uintptr_t end) {
    break_start = break_end = PAGE_UP(end);
}

long linux_brk(uintptr_t end) {
    if (end < break_start || end > OWN_START) return break_end;
    uintptr_t old = PAGE_UP(break_end), new = PAGE_UP(end);
    if (new > old && delta_call(FOREIGN, FOREIGN_MAP, old, (new - old) / PAGE, 0) < 0)
        return break_end;
    if (new < old && delta_call(FOREIGN, FOREIGN_UNMAP, new, (old - new) / PAGE, 0) < 0)
        return break_end;
    break_end = end;
    return end;
}

/* Rights of `mprotect` as the kernel knows them: all can be read. Pages that may be written and
 * executed turn from one to the other in the kernel and are never both. */
static long rights(int protection) {
    return PROT_READ | protection;
}

long linux_mprotect(uintptr_t at, size_t length, int protection) {
    if (at % PAGE) return -EINVAL;
    if (!length) return 0;
    long wanted = rights(protection);
    /* Shared memory can always be read and written. */
    if (memory_at(at) >= 0) return protection & PROT_EXEC ? -EACCES : 0;
    length = PAGE_UP(length);
    long error = delta_call(VM_PROTECT, at, length / PAGE, wanted, 0);
    /* Reserved memory gets its pages when it may be used. */
    if (error == -EFAULT && at >= WIDE_START)
        error = protect_parts(at, at + length, wanted, protection != PROT_NONE);
    return error == -EFAULT ? -ENOMEM : error < 0 ? error : 0;
}

long linux_madvise(uintptr_t at, size_t length, int advice) {
    enum { DO_NOT_NEED = 4 };
    if (at % PAGE) return -EINVAL;
    /* All other advice may be left alone. After this one private memory must be zeroed. */
    if (advice != DO_NOT_NEED || !length || more_files) return 0;
    uintptr_t end = at + PAGE_UP(length);
    for (int i = 0; i < MEMORIES; i++)
        if (memories[i].length && memories[i].at < end && memories[i].at + memories[i].length > at) return 0;
    /* It would have to be read again. */
    for (int i = 0; i < FILES; i++)
        if (files[i].at && files[i].at < end && files[i].end > at) return 0;
    long error = delta_call(FOREIGN, FOREIGN_UNMAP, at, (end - at) / PAGE, 1);
    return error < 0 ? -EINVAL : 0;
}

long linux_munmap(uintptr_t at, size_t length) {
    if (at % PAGE || !length || at + length < at) return -EINVAL;
    /* Our own code and shared memory are elsewhere, and the kernel refuses other addresses. */
    if (at < OWN_END && at + length > OWN_START) return -EINVAL;
    int memory = memory_at(at);
    if (memory >= 0) {
        /* Only as a whole. */
        if (at != memories[memory].at || PAGE_UP(length) < memories[memory].length) return 0;
        memories[memory].length = 0;
        return result(munmap((void *)at, length));
    }
    linux_msync(at, length);
    for (int i = 0; i < SHARED; i++)
        if (shared[i].length && at <= shared[i].at &&
            at + PAGE_UP(length) >= shared[i].at + shared[i].length) {
            close(shared[i].fd);
            shared[i].length = 0;
        }
    return give_back(at, PAGE_UP(length));
}

int maps_file(uintptr_t at, size_t length) {
    for (int i = 0; i < SHARED; i++)
        if (shared[i].length && at < shared[i].at + shared[i].length && at + length > shared[i].at) return 1;
    return 0;
}

int memory_keeps(int fd) {
    for (int i = 0; i < SHARED; i++)
        if (shared[i].length && shared[i].fd == fd) return 1;
    return 0;
}

/* Files are read into memory. Two programs do not see the changes of each other in a shared mapping,
 * but `save` writes them to the file. */
long linux_mmap(uintptr_t at, size_t length, int protection, int flags, int fd, long offset) {
    int anonymous = flags & MAP_ANONYMOUS;
    if (!length || length > WIDE_END || offset % PAGE) return -EINVAL;
    long drawn;
    if (drawing_used && !anonymous && drawing_map(length, protection, fd, &drawn)) return drawn;
    if ((flags & MAP_SHARED) && !anonymous && !(flags & MAP_FIXED) && is_memory(fd))
        return map_memory(length, protection, fd, offset);
    if ((flags & MAP_SHARED) && anonymous && !(flags & MAP_FIXED)) {
        long start = map_memory(length, protection, -1, 0);
        /* Without room for more of it, programs after `fork` do not share it. */
        if (start >= 0) return start;
    }
    struct shared *file = 0;
    if ((flags & MAP_SHARED) && !anonymous && (protection & PROT_WRITE)) {
        for (int i = 0; i < SHARED && !file; i++)
            if (!shared[i].length) file = &shared[i];
        if (!file) return -ENOMEM;
    }
    long wanted = rights(protection);
    size_t pages = PAGE_UP(length) / PAGE;
    /* Only reserved so far. */
    int empty = anonymous && protection == PROT_NONE;
    if (flags & MAP_FIXED) {
        if (at >= WIDE_START && empty) {
            long error = linux_munmap(at, length);
            if (!error) use_room(at, at + pages * PAGE);
            return error ? error : (long)at;
        }
        long error = map_over(at, pages * PAGE);
        if (error < 0) return error;
    } else {
        at = find_room(pages * PAGE);
        if (!at) return -ENOMEM;
        long error = empty ? 0 : delta_call(FOREIGN, FOREIGN_MAP, at, pages, 0);
        if (error) free_room(at, at + pages * PAGE);
        if (error || empty) return error ? error : (long)at;
    }
    if (!anonymous) {
        add_file(at, at + pages * PAGE);
        size_t done = 0;
        while (done < length) {
            ssize_t n = pread(fd, (char *)at + done, length - done, offset + done);
            if (n < 0) {
                long error = result(-1);
                linux_munmap(at, length);
                return error;
            }
            if (!n) break;
            done += n;
        }
    }
    if (file) {
        struct stat info;
        int copy = fcntl(fd, F_DUPFD_CLOEXEC, 100);
        if (copy < 0) copy = fcntl(fd, F_DUPFD_CLOEXEC, 0);
        if (copy < 0 || fstat(copy, &info)) return result(-1);
        /* What lies behind the end of the file is not part of it. */
        size_t left = info.st_size > offset ? info.st_size - offset : 0;
        *file = (struct shared){at, left < length ? left : length, copy, getpid(), offset};
        if (!file->length) close(copy);
    }
    if (wanted != (PROT_READ | PROT_WRITE)) {
        long error = delta_call(VM_PROTECT, at, pages, wanted, 0);
        if (error < 0) return error;
    }
    return at;
}

long linux_mremap(uintptr_t at, size_t old, size_t length, int flags) {
    enum { MAY_MOVE = 1 };
    if (at % PAGE || !length || flags & ~MAY_MOVE) return -EINVAL;
    size_t before = PAGE_UP(old), after = PAGE_UP(length);
    if (after == before) return at;
    if (after < before) {
        long error = linux_munmap(at + after, before - after);
        return error < 0 ? error : (long)at;
    }
    /* What lies behind it may be reserved, but not at the end of all. */
    if (at + before == next_room &&
        !delta_call(FOREIGN, FOREIGN_MAP, at + before, (after - before) / PAGE, 0)) {
        next_room = at + after;
        return at;
    }
    if (!(flags & MAY_MOVE)) return -ENOMEM;
    uintptr_t new = find_room(after);
    if (!new) return -ENOMEM;
    long error = delta_call(FOREIGN, FOREIGN_MAP, new, after / PAGE, 0);
    if (error) {
        free_room(new, new + after);
        return error;
    }
    memcpy((void *)new, (void *)at, before);
    linux_munmap(at, before);
    return new;
}
