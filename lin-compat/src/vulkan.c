/* Vulkan for programs made for Linux: the driver in `libs/vulkan` sends its messages here, in the same
 * process, and they go on to Hollow Star VM (`host_3d::VULKAN`). */
#include "linux.h"

#include <pthread.h>
#include <string.h>

/* gpu.rs of libdelta-posix */
extern int delta_hostvk_open(uint32_t bytes);
extern uint32_t *delta_hostvk_command(uint32_t kind, uint32_t words);
extern int delta_hostvk_submit(void);
extern const void *delta_hostvk_answer(uint32_t bytes);
extern void *delta_hostvk_memory(uint32_t bytes, uint32_t part, uint32_t *names);

enum { SAY = 34, MEMORY, COPY }; /* host_3d of delta-abi */
enum {
    ANSWER = 4 << 20, /* bytes of the longest one (MOST_ANSWER) */
    PART = 1 << 20, /* bytes of messages in one command */
    SHARE = 32 << 20, /* larger memory has several parts of this size */
    ARENAS = 16,
    SHARES = 32,
};

/* The driver has a lock too, but a program can have two copies of it. */
static pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;
static int opened, is_child;
static struct { uint32_t name[4]; } shares[SHARES];
static uint32_t share_count;
static struct { uint32_t first, count; uint64_t size; } arenas[ARENAS];

/* The link belongs to the parent. */
void vulkan_forked(void) {
    pthread_mutex_init(&lock, 0);
    is_child = opened;
}

static int begin(void) {
    pthread_mutex_lock(&lock);
    return opened && !is_child;
}

static int end(int result) {
    pthread_mutex_unlock(&lock);
    return result;
}

int delta_vulkan_open(void) {
    pthread_mutex_lock(&lock);
    if (!opened && !is_child) opened = delta_hostvk_open(ANSWER);
    return end(opened && !is_child);
}

int delta_vulkan_say(const void *messages, uint32_t size, void *answer, uint32_t back) {
    if (!begin() || back > ANSWER) return end(0);
    const char *from = messages;
    do {
        uint32_t some = size < PART ? size : PART;
        uint32_t *to = delta_hostvk_command(SAY, 3 + (some + 3) / 4);
        if (!to) return end(0);
        size -= some;
        to[0] = some, to[1] = size ? 0 : back, to[2] = !size;
        memcpy(to + 3, from, some);
        from += some;
    } while (size);
    if (!back) return end(delta_hostvk_submit());
    const void *there = delta_hostvk_answer(back);
    if (there) memcpy(answer, there, back);
    return end(there != 0);
}

int delta_vulkan_region(uint32_t region, uint64_t size) {
    uint32_t *to = begin() ? delta_hostvk_command(MEMORY, 3) : 0;
    if (to) to[0] = region, to[1] = (uint32_t)size, to[2] = (uint32_t)(size >> 32);
    return end(to != 0);
}

void *delta_vulkan_arena(uint32_t which, uint32_t size) {
    uint32_t count = (size + SHARE - 1) / SHARE;
    void *start = 0;
    if (begin() && which < ARENAS && !arenas[which].count && count && share_count + count <= SHARES)
        start = delta_hostvk_memory(size, SHARE, shares[share_count].name);
    if (start) {
        arenas[which].first = share_count, arenas[which].count = count, arenas[which].size = size;
        share_count += count;
    }
    return end(1), start;
}

int delta_vulkan_copy(uint32_t how, uint32_t region, uint64_t at, uint32_t arena, uint64_t place, uint64_t size) {
    if (!begin() || arena >= ARENAS || place > arenas[arena].size || size > arenas[arena].size - place) return end(0);
    while (size) {
        uint64_t in = place % SHARE, some = SHARE - in < size ? SHARE - in : size;
        uint32_t *to = delta_hostvk_command(COPY, 10);
        if (!to) return end(0);
        to[0] = how, to[1] = region, to[2] = (uint32_t)at, to[3] = (uint32_t)(at >> 32);
        memcpy(to + 4, shares[arenas[arena].first + place / SHARE].name, 16);
        to[8] = (uint32_t)in, to[9] = (uint32_t)some;
        at += some, place += some, size -= some;
    }
    return end(1);
}

int delta_vulkan_wait(void) { return end(begin() && delta_hostvk_answer(0)); }
