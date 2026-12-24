/* Memory maps (libdelta-posix, src/memory.rs). MAP_SHARED is really shared for memfd_create,
 * shm_open and MAP_ANONYMOUS (after fork); a mapped file is a copy that msync writes back. */
#ifndef _SYS_MMAN_H
#define _SYS_MMAN_H
#include <sys/types.h>
#ifdef __cplusplus
extern "C" {
#endif
#define PROT_NONE 0
#define PROT_READ 1
#define PROT_WRITE 2
#define PROT_EXEC 4
#define MAP_SHARED 0x01
#define MAP_PRIVATE 0x02
#define MAP_FIXED 0x10
#define MAP_ANONYMOUS 0x20
#define MAP_ANON MAP_ANONYMOUS
#define MAP_FAILED ((void *)-1)
#define MS_ASYNC 1
#define MS_SYNC 4
void *mmap(void *address, size_t length, int protection, int flags, int fd, off_t offset);
int munmap(void *address, size_t length);
int mprotect(void *address, size_t length, int protection);
int msync(void *address, size_t length, int flags);
int mlock(const void *address, size_t length);
int munlock(const void *address, size_t length);
#define MREMAP_MAYMOVE 1
#define MFD_CLOEXEC 1u
#define MFD_ALLOW_SEALING 2u
void *mremap(void *address, size_t old_length, size_t new_length, int flags, ...);
int memfd_create(const char *name, unsigned int flags);
int shm_open(const char *name, int oflag, mode_t mode);
int shm_unlink(const char *name);
#ifdef __cplusplus
}
#endif
#endif
