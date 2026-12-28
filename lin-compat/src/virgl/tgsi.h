/* Shaders that Mesa sends as text (TGSI), and the code of `glsl.h` that they become. */
#ifndef LINUX_TGSI_H
#define LINUX_TGSI_H

#include "glsl.h"

/* What a number between the shaders means. */
enum {
    MEANS_POSITION, MEANS_COLOR, MEANS_BACK_COLOR, MEANS_FOG, MEANS_SIZE, MEANS_GENERIC, MEANS_FACE,
    MEANS_CLIP_DISTANCE, MEANS_CLIP_VERTEX, MEANS_TEXTURE, MEANS_POINT, MEANS_OTHER
};
typedef struct { uint8_t means, index, flat; } Link;

#define MOST_LINKS 32

/* What is not in the text of a shader, but in the other states. */
typedef struct {
    struct {
        uint8_t from[4];        /* 0 to 3 a part, 4 zero, 5 one */
        uint8_t is_srgb;
        uint8_t compares;       /* 0, or 1 + the function */
        /* A picture with a depth, whose layers lie next to each other in a flat one. */
        uint16_t size[3];
        uint8_t goes_on[3];     /* 0 not at all, 1 again, 2 mirrored */
        uint8_t is_smooth;
    } picture[MOST_SAMPLERS];
    uint32_t points;            /* generic numbers that are the place in a point */
    uint8_t points_up;          /* which begin below */
    uint8_t alpha;              /* 0, or 1 + the function */
    uint8_t two_sides, planes, sized, flat;
} Extra;

/* Uniforms that every program has, before the constants of both shaders. */
enum {
    U_FLIP, U_SIZE, U_ALPHA, U_HEIGHT, U_SCALES = 4 /* 1 / width and height */, U_PLANES = 36,
    U_UNITS = 68, U_CONSTANTS = 84
};

typedef struct {
    int is_fragment;
    Link in[MOST_LINKS], out[MOST_LINKS];
    int ins, outs, constants /* with 4 numbers each */;
    uint32_t pictures, cubes;   /* bits of the units */
} Tgsi;

/* How many layers of such a picture are in a row. */
int tgsi_columns(int layers);

/* Reads what the shader declares. Returns 0 if it cannot be used. */
int tgsi_look(const char *text, Tgsi *out);

/* Makes the code. The constants of this shader begin with the uniform `constants`, and `units` tells
 * the number of each texture in the program. A vertex shader leaves what `wanted` says in the
 * temporaries `places`; for a fragment shader, `wanted` is what it needs, which grows by what `extra`
 * asks for. NULL if the shader cannot be used. */
typedef struct {
    Link wanted[MOST_LINKS];
    int count;
    uint32_t places[MOST_LINKS];
    int distances;              /* of clip planes, behind the others, 4 in each */
} Between;
Glsl *tgsi_make(const char *text, const Tgsi *about, const Extra *extra, int constants,
                const uint8_t *units, Between *between);
void tgsi_free(Glsl *code);

#endif
