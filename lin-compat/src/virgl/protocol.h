/* What Mesa's `virpipe` sends through its socket: the numbers of the virgl protocol, which is part of
 * Mesa and virglrenderer (MIT license, Copyright 2014, 2015 Red Hat). Written for Hollow Star OS after
 * virgl_protocol.h, virgl_hw.h and vtest_protocol.h; only what is used here. */
#ifndef LINUX_VIRGL_PROTOCOL_H
#define LINUX_VIRGL_PROTOCOL_H

#include <stdint.h>

/* Messages: how many words follow, what it is. */
enum {
    SAY_CAPS = 1, SAY_NEW, SAY_DROP, SAY_GET, SAY_PUT, SAY_COMMANDS, SAY_WAIT, SAY_HELLO, SAY_CAPS2
};
enum { NEW_NAME, NEW_TARGET, NEW_FORMAT, NEW_BIND, NEW_WIDTH, NEW_HEIGHT, NEW_DEPTH, NEW_ARRAY, NEW_LEVEL, NEW_SAMPLES, NEW_WORDS };
enum { MOVE_NAME, MOVE_LEVEL, MOVE_STRIDE, MOVE_LAYER, MOVE_X, MOVE_Y, MOVE_Z, MOVE_W, MOVE_H, MOVE_D, MOVE_SIZE, MOVE_WORDS };

/* Commands: number, kind of object << 8, words that follow << 16. */
enum {
    DO_CREATE = 1, DO_BIND, DO_DESTROY, DO_VIEWPORT, DO_FRAMEBUFFER, DO_VERTEX_BUFFERS, DO_CLEAR, DO_DRAW,
    DO_WRITE, DO_VIEWS, DO_INDEX_BUFFER, DO_CONSTANTS, DO_STENCIL_REF, DO_BLEND_COLOR, DO_SCISSOR,
    DO_BLIT, DO_COPY, DO_SAMPLERS, DO_BEGIN_QUERY, DO_END_QUERY, DO_QUERY_RESULT, DO_STIPPLE, DO_CLIP,
    DO_UNIFORM_BUFFER = 27, DO_SET_CONTEXT, DO_NEW_CONTEXT, DO_DROP_CONTEXT, DO_BIND_SHADER,
};
enum {
    IS_BLEND = 1, IS_RASTERIZER, IS_DEPTH, IS_SHADER, IS_VERTICES, IS_VIEW, IS_SAMPLER, IS_SURFACE, IS_QUERY
};

/* Formats of pixels. */
enum {
    F_B8G8R8A8 = 1, F_B8G8R8X8 = 2, F_B5G5R5A1 = 5, F_B4G4R4A4 = 6, F_B5G6R5 = 7, F_L8 = 9, F_A8 = 10, F_I8 = 11,
    F_L8A8 = 12, F_Z16 = 16, F_Z32F = 18, F_Z24S8 = 19, F_Z24X8 = 21, F_R8 = 64, F_R8G8 = 65, F_R8G8B8A8 = 67,
    F_L8_SRGB = 95, F_L8A8_SRGB = 96, F_B8G8R8A8_SRGB = 100, F_B8G8R8X8_SRGB = 101, F_R8G8B8A8_SRGB = 104,
    F_R8G8B8X8 = 134, F_R8G8B8X8_SRGB = 230,
    /* Only of corners. */
    F_R32F = 28, F_R32G32F, F_R32G32B32F, F_R32G32B32A32F,
    F_R16_UNORM = 48, F_R16_USCALED = 52, F_R16_SNORM = 56, F_R16_SSCALED = 60,
    F_R8_UNORM = 64, F_R8_USCALED = 69, F_R8_SNORM = 74, F_R8_SSCALED = 82,
};

/* What a buffer is for. */
enum { BIND_VERTEX = 1 << 4, BIND_INDEX = 1 << 5, BIND_CONSTANT = 1 << 6 };

struct mask { uint32_t bits[16]; };

struct caps1 {
    uint32_t version;
    struct mask sampler, render, depth, vertex;
    uint32_t can;               /* CAN_... */
    uint32_t glsl, layers, streams, dual_targets, targets, samples, shapes, texel_buffer, blocks, viewports, gather;
};
enum { CAN_BLEND_SEPARATELY = 1 << 7, CAN_SEAMLESS = 1 << 10, CAN_COUNT = 1 << 11 };

struct caps2 {
    struct caps1 one;
    float points[4], lines[4], lod_bias;
    uint32_t geometry[2], outputs, attributes, patches;
    int32_t offsets[4];
    uint32_t alignment[3], can, sample_places[8], stride, buffers[5], compute[8], side_2d, side_3d, side_cube;
    uint32_t counters[15], version;
    struct mask read, scanout;
    uint32_t can2, memory;
    char name[64];
    float anisotropy;
    uint32_t samplers;
    struct mask multisample;
    uint32_t constants[6], videos, video[32][4], block, patch_outputs[2], storage[6];
};
_Static_assert(sizeof(struct caps1) == 308 && sizeof(struct caps2) == 1408, "as in virgl_hw.h");

#endif
