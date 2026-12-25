/* Memory of programs for Linux. The kernel gives pages when they are used, so reserving much costs
 * little. */
#include "linux.h"

#include <errno.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>

static uintptr_t break_start, break_end;

void set_break(uintptr_t end) {
    break_start = break_end = PAGE_UP(end);
}

long linux_brk(uintptr_t end) {
    if (end < break_start || end > OWN_START) return break_end;
    uintptr_t old = PAGE_UP(break_end), new = PAGE_UP(end);
    if (new > old && delta_call(FOREIGN, FOREIGN_MAP, old, (new - old) / PAGE, 0) < 0)
        return break_end;
    if (new < old) delta_call(FOREIGN, FOREIGN_UNMAP, new, (old - new) / PAGE, 0);
    break_end = end;
    return end;
}

/* Rights of `mprotect` as the kernel knows them. Never both writing and executing. */
static long rights(int protection) {
    if ((protection & (PROT_WRITE | PROT_EXEC)) == (PROT_WRITE | PROT_EXEC)) return -EACCES;
    return PROT_READ | protection;
}

long linux_mprotect(uintptr_t at, size_t length, int protection) {
    if (at % PAGE) return -EINVAL;
    if (!length) return 0;
    long wanted = rights(protection);
    if (wanted < 0) return wanted;
    long error = delta_call(VM_PROTECT, at, PAGE_UP(length) / PAGE, wanted, 0);
    return error == -EFAULT ? -ENOMEM : error < 0 ? error : 0;
}

long linux_munmap(uintptr_t at, size_t length) {
    if (at % PAGE || !length || at + length < at) return -EINVAL;
    /* Our own code and shared memory are elsewhere, and the kernel refuses other addresses. */
    if (at < OWN_END && at + length > OWN_START) return -EINVAL;
    return delta_call(FOREIGN, FOREIGN_UNMAP, at, PAGE_UP(length) / PAGE, 0);
}

/* Files are read into memory. Changes of a shared mapping would not reach the file, so those that
 * can be written are refused. */
long linux_mmap(uintptr_t at, size_t length, int protection, int flags, int fd, long offset) {
    int anonymous = flags & MAP_ANONYMOUS;
    if (!length || length > USER_END || offset % PAGE) return -EINVAL;
    if ((flags & MAP_SHARED) && !anonymous && (protection & PROT_WRITE)) return -ENODEV;
    long wanted = rights(protection);
    if (wanted < 0) return wanted;
    size_t pages = PAGE_UP(length) / PAGE;
    if (flags & MAP_FIXED) {
        long error = linux_munmap(at, length);
        if (error < 0) return error;
        error = delta_call(FOREIGN, FOREIGN_MAP, at, pages, 0);
        if (error < 0) return error;
    } else {
        long start = delta_call(VM_ALLOCATE, pages, 0, 0, 0);
        if (start < 0) return start;
        at = start;
    }
    if (!anonymous) {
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
    if (!delta_call(FOREIGN, FOREIGN_MAP, at + before, (after - before) / PAGE, 0)) return at;
    if (!(flags & MAY_MOVE)) return -ENOMEM;
    long new = delta_call(VM_ALLOCATE, after / PAGE, 0, 0, 0);
    if (new < 0) return new;
    memcpy((void *)new, (void *)at, before);
    linux_munmap(at, before);
    return new;
}
