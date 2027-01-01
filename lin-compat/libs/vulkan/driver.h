/* What driver.c needs of the C library and of `linux`, and what it knows about its objects. */
#ifndef DELTA_DRIVER_H
#define DELTA_DRIVER_H

#include "pack.h"

#define VERSION ((1u << 22 | 3u << 12) | 280u) /* of Vulkan */
#define PAGE 4096ull
#define PAGE_UP(n) (((n) + PAGE - 1) & ~(PAGE - 1))
enum { MOST_MESSAGE = 8 << 20, MOST_ARENAS = 16 };
#define ARENA (16ull << 20)
#define MOST_ARENA (256ull << 20)

/* Of the C library that the program has. */
void *malloc(size_t size);
void *calloc(size_t count, size_t size);
void *realloc(void *memory, size_t size);
void free(void *memory);
void *memcpy(void *to, const void *from, size_t size);
void *memset(void *to, int value, size_t size);
size_t strlen(const char *text);
int strcmp(const char *a, const char *b);
int sched_yield(void);
int clock_gettime(int clock, void *to);
int nanosleep(const void *time, void *rest);
#ifdef __APPLE__ /* only for the tests on a Mac */
typedef struct { long kind; char more[56]; } pthread_mutex_t;
#define NEW_LOCK {0x32AAABA7, {0}}
enum { STEADY_CLOCK = 6 };
#else
typedef struct { long more[5]; } pthread_mutex_t;
#define NEW_LOCK {{0}}
enum { STEADY_CLOCK = 1 };
#endif
int pthread_mutex_lock(pthread_mutex_t *mutex);
int pthread_mutex_unlock(pthread_mutex_t *mutex);

/* calls.c; `linux` does them (src/vulkan.c, `gpu.rs` of libdelta-posix). They return 0 if the app does
 * not answer. Only one thread at a time may be in one of them. */
int delta_vulkan_open(void);
/* Sends messages. With `back` it waits for the answer of the last one, which has at most MOST_ANSWER bytes. */
enum { MOST_ANSWER = 4 << 20 };
int delta_vulkan_say(const void *messages, uint32_t size, void *answer, uint32_t back);
/* Makes memory number `region`, or takes it away with 0 bytes. */
int delta_vulkan_region(uint32_t region, uint64_t size);
/* Memory number `which` of this program, which the app sees. */
void *delta_vulkan_arena(uint32_t which, uint32_t size);
/* Copies what has changed since the last time between a region and an arena. */
enum { COPY_BACK = 1 /* to the program */, COPY_ALL = 2 /* changed or not */ };
int delta_vulkan_copy(uint32_t how, uint32_t region, uint64_t at, uint32_t arena, uint64_t place, uint64_t size);
/* Until all copies are done. */
int delta_vulkan_wait(void);

/* All handles are addresses of these. */
struct object {
    uintptr_t magic;
    uint32_t number, type;
    struct object *parent, *children, *next;
    struct object *device; /* of a queue */
    void *more; /* struct device, struct memory */
    /* Buffer: whether the graphics processor may write it. Command buffer: level. Queue: both numbers. */
    uint32_t a, b;
    /* Fence: number of the work. Semaphore: the last value seen. */
    uint64_t submitted;
};
#define OBJECT(handle) ((struct object *)(uintptr_t)(handle))

struct device {
    VkPhysicalDeviceMemoryProperties memory;
    const char *extensions[128]; /* of a physical device */
    uint32_t names;
    struct object *queues;
};

struct memory {
    struct memory *next;
    uint64_t size, place, seen;
    uint8_t *here;
    uint32_t region, arena;
    int mapped, unmapped, written;
};

#endif
