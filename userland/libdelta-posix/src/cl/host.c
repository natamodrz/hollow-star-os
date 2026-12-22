/* See host.h (LGPL-2.1-or-later). */
#include "host.h"
#include <string.h>

enum {
    HOST_MEMORY = 22, HOST_WRITE, HOST_READ, HOST_FILL, HOST_COPY, HOST_KERNEL, HOST_DELETE_KERNEL, HOST_COMPUTE,
    HOST_COMPUTES = 4,                  /* of its features */
    HOST_FAULTS = 10, HOST_MOST = 11, HOST_NAME = 16,
    HOST_HALF = 2 << 20, HOST_KERNELS = 4096,
    PIECE = 4 << 20                     /* read at once */
};

extern int delta_hostcl_open(uint32_t bytes);
extern void delta_hostcl_close(void);
extern uint32_t delta_hostcl_word(uint32_t place);
extern uint32_t *delta_hostcl_command(uint32_t kind, uint32_t words);
extern int delta_hostcl_submit(void);
extern int delta_hostcl_finish(void);
extern const uint8_t *delta_hostcl_read(uint32_t at, uint32_t bytes);

static int works;
static char name[65];
static uint8_t taken[HOST_KERNELS];
static uint32_t before;             /* what it told about faults */

int host_cl_open(void) {
    if (!delta_hostcl_open(PIECE)) return 0;
    if (!(delta_hostcl_word(9) & HOST_COMPUTES)) { delta_hostcl_close(); return 0; }
    for (uint32_t i = 0; i < 16; i++) { uint32_t w = delta_hostcl_word(HOST_NAME + i); memcpy(name + i * 4, &w, 4); }
    before = delta_hostcl_word(HOST_FAULTS);
    return works = 1;
}
const char *host_cl_name(void) { return name; }
uint32_t host_cl_most(void) { return delta_hostcl_word(HOST_MOST); }

static int lost(void) {
    if (works) delta_hostcl_close();
    return works = 0;
}

void host_cl_close(void) {
    lost();
    memset(taken, 0, sizeof taken);
}

static int send(uint32_t kind, const uint32_t *words, uint32_t count) {
    uint32_t *to = works ? delta_hostcl_command(kind, count) : NULL;
    if (!to) return lost();
    memcpy(to, words, count * 4);
    return 1;
}
#define SEND(kind, ...) send(kind, (const uint32_t[]){ __VA_ARGS__ }, sizeof((const uint32_t[]){ __VA_ARGS__ }) / 4)

int host_cl_memory(uint32_t size) { return SEND(HOST_MEMORY, size); }

int host_cl_write(uint32_t at, const void *data, size_t size) {
    const uint8_t *from = data;
    while (size) {
        uint32_t part = size < HOST_HALF / 2 ? (uint32_t)size : HOST_HALF / 2;
        uint32_t *to = works ? delta_hostcl_command(HOST_WRITE, 2 + (part + 3) / 4) : NULL;
        if (!to) return lost();
        to[0] = at;
        to[1] = part;
        memcpy(to + 2, from, part);
        at += part;
        from += part;
        size -= part;
    }
    return 1;
}

int host_cl_read(uint32_t at, void *data, size_t size) {
    uint8_t *to = data;
    while (size) {
        uint32_t part = size < PIECE ? (uint32_t)size : PIECE;
        const uint8_t *from = works ? delta_hostcl_read(at, part) : NULL;
        if (!from) return lost();
        memcpy(to, from, part);
        at += part;
        to += part;
        size -= part;
    }
    return 1;
}

int host_cl_fill(uint32_t at, size_t size, const void *pattern, uint32_t pattern_size) {
    uint32_t words[3 + 32] = { at, (uint32_t)size, pattern_size };
    memcpy(words + 3, pattern, pattern_size);
    return send(HOST_FILL, words, 3 + (pattern_size + 3) / 4);
}

int host_cl_copy(uint32_t from, uint32_t to, size_t size) { return SEND(HOST_COPY, from, to, (uint32_t)size); }

uint32_t host_cl_kernel(const Clc *o, const ClKernel *k) {
    uint32_t number = 1;
    while (number < HOST_KERNELS && taken[number]) number++;
    size_t words = 7 + (size_t)o->const_count + (size_t)k->count * 5;
    if (number == HOST_KERNELS || words >= HOST_HALF / 4 || !works) return 0;
    uint32_t *to = delta_hostcl_command(HOST_KERNEL, (uint32_t)words);
    if (!to) return (uint32_t)lost();
    to[0] = number;
    to[1] = (uint32_t)k->temps;
    to[2] = (uint32_t)k->uniforms;
    to[3] = (uint32_t)k->private_size;
    to[4] = (uint32_t)o->fast_math;
    to[5] = (uint32_t)o->const_count;
    to[6] = (uint32_t)k->count;
    memcpy(to + 7, o->consts, (size_t)o->const_count * 4);
    memcpy(to + 7 + o->const_count, k->code, (size_t)k->count * sizeof(ClIns));
    taken[number] = 1;
    return number;
}

int host_cl_forget(uint32_t number) {
    if (!number || !works) return 1;
    taken[number] = 0;
    return SEND(HOST_DELETE_KERNEL, number);
}

int host_cl_run(uint32_t number, const ClJob *job, int uniforms) {
    uint32_t *to = works ? delta_hostcl_command(HOST_COMPUTE, 11 + (uint32_t)uniforms) : NULL;
    if (!to) return lost();
    to[0] = number;
    for (int d = 0; d < 3; d++) {
        to[1 + d] = (uint32_t)job->groups[d];
        to[4 + d] = (uint32_t)job->local[d];
        to[7 + d] = job->offset[d];
    }
    to[10] = job->local_size;
    memcpy(to + 11, job->uniforms, (size_t)uniforms * 4);
    return 1;
}

int host_cl_submit(void) { return works && delta_hostcl_submit() ? 1 : lost(); }

int host_cl_finish(uint32_t *faults) {
    if (!works || !delta_hostcl_finish()) return lost();
    uint32_t now = delta_hostcl_word(HOST_FAULTS);
    /* Above the 8 bits it counts how often it told something. */
    *faults = now == before ? 0 : now & 255;
    before = now;
    return 1;
}
