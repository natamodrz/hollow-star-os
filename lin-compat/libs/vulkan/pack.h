/* How calls of Vulkan go from a program for Linux to Hollow Star VM (`app`: `VulkanServer.c`). Both sides
 * are 64-bit and have the same layout of structures, so a message is a copy of the arguments with all
 * that they point to behind them. Pointers become places in the message, and handles become numbers.
 * `shapes.h` tells where they are.
 *
 * A message: `struct head`, arguments, and what they point to, in the order in which the fields name it.
 * So each part begins behind the one before, and the other side accepts nothing else: no part can be used
 * twice. A pointer is 0 or 1 there. What the function fills in is there too, as the program has it. The
 * answer: `struct back`, then only those parts. A handle that the function makes gets its number from the
 * program, so nobody has to wait for it. */
#ifndef DELTA_PACK_H
#define DELTA_PACK_H

#include "vk.h"

struct head {
    uint32_t size; /* of the message, a multiple of 8 */
    uint32_t command; /* C_* or HELLO */
    uint32_t back; /* bytes of the answer, 0: nobody waits for one. Only the last message has one. */
    uint32_t region; /* for vkAllocateMemory: memory that both sides have, or 0 */
};
struct back {
    int64_t result;
    uint64_t good; /* 0: the message was wrong */
};
/* Not a function of Vulkan. Without arguments; the result is PACK_SUM of the other side. */
enum { HELLO = 4096 };

enum field_kind {
    HANDLE, /* `size` handles in the structure itself */
    INSIDE, /* `size` structures in the structure itself */
    DROP, /* a pointer that the other side never gets */
    CHAIN, /* pNext */
    PLAIN, /* pointers to: bytes */
    SHAPES, /* structures */
    HANDLES,
    TEXT,
    TEXTS,
};
/* How many: the member `by` tells it, or what it points to, or the member `then` of that. */
enum field_count { ONE, WORD, WORD_AT, LONG, LONG_AT, MASKS, VIA };
enum field_when {
    ALWAYS, WHEN_IMAGE, WHEN_BUFFER, WHEN_TEXEL, WHEN_SAMPLER, WHEN_SHARED_BUFFER, WHEN_SHARED_IMAGE,
    WHEN_TESSELLATION, WHEN_PIXELS,
};

struct field {
    uint16_t at;
    uint8_t kind, given, count, when; /* `given`: the function fills it in */
    uint16_t type;
    uint32_t size;
    uint16_t by, then;
};
struct shape {
    int32_t stype; /* -1: none */
    uint32_t first, fields, size;
};

#include "shapes.h"

/* The shape of a structure in a chain, or 0 if it is not known. */
static const struct shape *chained(int32_t stype) {
    static uint16_t places[1024]; /* number + 1, by the type; several threads may fill it with the same */
    static volatile int ready;
    enum { MASK = sizeof places / sizeof *places - 1 };
    if (!__atomic_load_n(&ready, __ATOMIC_ACQUIRE)) {
        for (uint32_t i = 0; i < SHAPE_COUNT; i++) {
            if (shapes[i].stype < 0) continue;
            uint32_t at = (uint32_t)shapes[i].stype * 2654435761u >> 22;
            while (places[at] && places[at] != i + 1) at = (at + 1) & MASK;
            places[at] = (uint16_t)(i + 1);
        }
        __atomic_store_n(&ready, 1, __ATOMIC_RELEASE);
    }
    uint32_t at = (uint32_t)stype * 2654435761u >> 22;
    for (; places[at]; at = (at + 1) & MASK)
        if (shapes[places[at] - 1].stype == stype) return &shapes[places[at] - 1];
    return 0;
}

static const struct shape *shape_of(uint32_t command) { return &shapes[SHAPE_COUNT + command]; }

/* What the pointer in this field has. -1: a pointer on the way is missing. */
static int64_t count_of(const struct field *f, const void *structure) {
    const char *from = (const char *)structure + f->by;
    const void *there;
    switch (f->count) {
    case ONE: return 1;
    case WORD: return *(const uint32_t *)from;
    case LONG: return *(const int64_t *)from;
    case MASKS: return (*(const uint32_t *)from + 31) / 32;
    default: break;
    }
    there = *(const void *const *)from;
    if (!there) return -1;
    if (f->count == LONG_AT) return *(const int64_t *)there;
    return *(const uint32_t *)((const char *)there + (f->count == VIA ? f->then : 0));
}

#define ROUND8(n) (((n) + 7) & ~(size_t)7)

/* A part that the function fills in. */
struct given { void *to; const void *from; size_t size; const struct shape *shape; };
enum { MOST_GIVEN = 512, MOST_DEPTH = 24, MOST_NUMBER = 1 << 20 };

#endif
