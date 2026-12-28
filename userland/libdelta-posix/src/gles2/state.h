/* What the parts of OpenGL ES 2.0 share (LGPL-2.1-or-later). gles2.c has the functions of OpenGL,
 * raster.c draws with the processor, host.c with the computer around a virtual machine. */
#ifndef DELTA_GLES2_STATE_H
#define DELTA_GLES2_STATE_H

#include <GLES2/gl2.h>
#include <GLES2/gl2ext.h>
#include "glsl.h"
#include "shade.h"

#define LEVELS 14
#define MOST_SIDE 8192
#define IS_FLAT 0x8000u

/* Pixels, row 0 is the lowest one for OpenGL. Only the picture of a window is the other way round. */
typedef struct {
    int width, height;
    uint32_t *pixels;           /* 0xAARRGGBB */
    float *depth;
    uint8_t *stencil;
    /* Rows that the other computer does not have yet, and whether it has drawn what is not here. */
    int from, to, there;
} Image;

/* A texture or a renderbuffer. */
typedef struct {
    int is_cube, bound;         /* it was bound once, so it exists */
    Image image[6][LEVELS];
    int has_alpha, has_depth, has_stencil, has_color;
    GLenum format;              /* of a renderbuffer */
    GLenum min, mag, wrap_s, wrap_t;
    int old_mips;               /* the smaller pictures must be made from the first one */
    uint32_t host;              /* its number there, or 0 */
} Surface;

typedef struct {
    uint8_t *data;
    size_t size, from, to;      /* and bytes that the other computer does not have */
    GLenum usage;
    int bound;
    uint32_t host;
} Buffer;

typedef struct {
    Surface *surface;
    GLuint name;
    int is_texture, face, level;
} Attachment;

typedef struct {
    Attachment color, depth, stencil;
    int bound;
} Framebuffer;

typedef struct {
    int is_shader;              /* or a program */
    /* Shader */
    int is_fragment, attached;
    char *source;
    Glsl *code;
    /* Program */
    GLuint shader[2];
    int linked, deleted;
    char *log;
    struct { char *name; GLuint index; } *wanted;
    int wanted_count;
    Glsl vertex, fragment;      /* their code with numbers for both */
    Shader *run[2];
    float *values;
    int numbers;
    GlslVar *uniforms, *attributes;
    int uniform_count, attribute_count;
    int *place;                 /* location of each attribute */
    struct { int uniform, cube; } samplers[MOST_SAMPLERS];
    int sampler_count;
    uint8_t slots[MOST_ATTRIBS * 4];        /* location * 4 + number, for each input */
    /* Temporaries of the vertex shader. With `IS_FLAT`, all of a shape has what its first corner has. */
    uint16_t varyings[MOST_VARYINGS];
    int varying_count;
    uint32_t host;
} Program;

typedef struct {
    int on, size, normalized;
    GLenum type;
    GLsizei stride;
    const void *pointer;
    GLuint buffer;
} Attribute;

typedef struct {
    Attribute attribute[MOST_ATTRIBS];
    GLuint indices;
    int bound;
} Arrays;

typedef struct { GLenum func; int ref; uint32_t read, write; GLenum fail, hidden, pass; } Stencil;

/* Objects by their name. */
typedef struct { void **all; GLuint room; } Table;

typedef struct {
    GLenum error;
    Surface window;             /* picture, depth and stencil of the window */
    int window_set;
    Table textures, buffers, renderbuffers, framebuffers, programs, arrays;
    Surface none[2];            /* texture 0 */
    int unit;
    GLuint bound[MOST_SAMPLERS][2];
    GLuint buffer, framebuffer, renderbuffer, program, array;
    Arrays first_arrays;
    float constant[MOST_ATTRIBS][4];
    int viewport[4], scissor[4];
    float range[2], clear[4], clear_depth, blend_color[4], line_width, offset[2], coverage;
    int clear_stencil;
    int blends, culls, tests_depth, tests_stencil, cuts, shifts, dithers, coverage_on[2], coverage_inverts;
    GLenum blend[4], equation[2], cull, front, depth_func;
    int depth_mask, color_mask[4];
    Stencil stencil[2];
    int unpack, pack;
    GLenum mipmap_hint;
    /* The computer around a virtual machine: 0 not tried, 1 it draws, -1 the processor. */
    int host, host_pixels, host_width, host_height, host_drawn;
} State;

extern State gl;

void *table_get(const Table *table, GLuint name);
void gl_fault(GLenum error);

/* Where to draw now. Returns 0 if nothing can be drawn there. */
typedef struct {
    Surface *color, *depth, *stencil;
    Image *picture, *deep, *marks;
    int color_face, color_level;
    int width, height, turned;  /* the upper row first */
} Target;
int gl_target(Target *out);

/* The texture for sampler `i` of the program, and its smaller pictures if it uses them. NULL if it is
 * not complete. */
Surface *gl_texture(const Program *program, int i);
void gl_make_mips(Surface *surface);
int gl_index(const void *indices, int k, GLenum type);
int gl_type_bytes(GLenum type);

typedef struct {
    GLenum mode, type;
    int first, count;
    const void *indices;        /* their address in this memory, or NULL */
} Drawing;

void raster_draw(Program *program, const Target *target, const Drawing *drawing);
void raster_clear(const Target *target, GLbitfield mask);

/* All of these return 0 if the processor must do it. */
void host_begin(void);
void host_end(void);
void host_flush(void);
int host_draw(Program *program, const Target *target, const Drawing *drawing);
int host_clear(const Target *target, GLbitfield mask);
int host_mips(Surface *surface);
/* A part of a picture into another one, which has the same kind of colors: `x, y, w, h` there, and the edges
 * in the first one, also turned. Returns 0 if the processor must do it. */
int host_copy(Surface *from, int from_side, int from_level, const float edges[4], Surface *to, int to_side,
              int to_level, const int area[4], int smooth);
/* Brings back what the other computer has drawn. */
void host_fetch(Surface *surface, int face, int level);
void host_forget_surface(Surface *surface);
void host_forget_buffer(Buffer *buffer);
void host_forget_program(Program *program);

#endif
