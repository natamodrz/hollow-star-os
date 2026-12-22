/* The functions of OpenGL ES 2.0 for Hollow Star OS (LGPL-2.1-or-later). See state.h. */
#include "state.h"
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

State gl;
static int begun;

void gl_fault(GLenum error) { if (gl.error == GL_NO_ERROR) gl.error = error; }
#define FAULT(error) do { gl_fault(error); return; } while (0)

static void begin(void) {
    if (begun) return;
    begun = 1;
    gl.clear_depth = gl.range[1] = gl.line_width = gl.coverage = 1;
    gl.dithers = gl.depth_mask = 1;
    gl.blend[0] = gl.blend[2] = GL_ONE;
    gl.equation[0] = gl.equation[1] = GL_FUNC_ADD;
    gl.cull = GL_BACK;
    gl.front = GL_CCW;
    gl.depth_func = GL_LESS;
    gl.unpack = gl.pack = 4;
    gl.mipmap_hint = GL_DONT_CARE;
    for (int i = 0; i < 4; i++) gl.color_mask[i] = 1;
    for (int i = 0; i < 2; i++) {
        gl.stencil[i] = (Stencil){ GL_ALWAYS, 0, 0xFFFFFFFFu, 0xFFFFFFFFu, GL_KEEP, GL_KEEP, GL_KEEP };
        gl.none[i].min = GL_NEAREST_MIPMAP_LINEAR;
        gl.none[i].mag = GL_LINEAR;
        gl.none[i].wrap_s = gl.none[i].wrap_t = GL_REPEAT;
        gl.none[i].is_cube = i;
        gl.none[i].has_color = 1;
    }
    for (int i = 0; i < MOST_ATTRIBS; i++) {
        gl.constant[i][3] = 1;
        gl.first_arrays.attribute[i].size = 4;
        gl.first_arrays.attribute[i].type = GL_FLOAT;
    }
    gl.window.has_color = gl.window.has_depth = gl.window.has_stencil = 1;
}

/* ---- Names ---- */

void *table_get(const Table *t, GLuint name) { return name && name < t->room ? t->all[name] : NULL; }

static int table_set(Table *t, GLuint name, void *object) {
    if (name >= t->room) {
        if (name > 1 << 20) return 0;
        GLuint room = name * 2 + 64;
        void **all = realloc(t->all, room * sizeof(void *));
        if (!all) return 0;
        memset(all + t->room, 0, (room - t->room) * sizeof(void *));
        t->all = all;
        t->room = room;
    }
    t->all[name] = object;
    return 1;
}

static GLuint table_add(Table *t, size_t size) {
    GLuint name = 1;
    while (name < t->room && t->all[name]) name++;
    void *object = calloc(1, size);
    if (!object || !table_set(t, name, object)) { free(object); gl_fault(GL_OUT_OF_MEMORY); return 0; }
    return name;
}

/* The object of a name, which programs may also make up. */
static void *table_need(Table *t, GLuint name, size_t size) {
    void *object = table_get(t, name);
    if (object || !name) return object;
    object = calloc(1, size);
    if (!object || !table_set(t, name, object)) { free(object); gl_fault(GL_OUT_OF_MEMORY); return NULL; }
    return object;
}

static void generate(Table *t, GLsizei n, GLuint *names, size_t size) {
    if (n < 0) FAULT(GL_INVALID_VALUE);
    for (GLsizei i = 0; i < n; i++) names[i] = table_add(t, size);
}

/* ---- Simple states ---- */

static int *state_of(GLenum cap) {
    switch (cap) {
    case GL_BLEND: return &gl.blends;
    case GL_CULL_FACE: return &gl.culls;
    case GL_DEPTH_TEST: return &gl.tests_depth;
    case GL_STENCIL_TEST: return &gl.tests_stencil;
    case GL_SCISSOR_TEST: return &gl.cuts;
    case GL_POLYGON_OFFSET_FILL: return &gl.shifts;
    case GL_DITHER: return &gl.dithers;
    case GL_SAMPLE_ALPHA_TO_COVERAGE: return &gl.coverage_on[0];
    case GL_SAMPLE_COVERAGE: return &gl.coverage_on[1];
    default: gl_fault(GL_INVALID_ENUM); return NULL;
    }
}
void glEnable(GLenum cap) { begin(); int *s = state_of(cap); if (s) *s = 1; }
void glDisable(GLenum cap) { begin(); int *s = state_of(cap); if (s) *s = 0; }
GLboolean glIsEnabled(GLenum cap) { begin(); int *s = state_of(cap); return s ? (GLboolean)*s : 0; }

static float part(float x) { return x > 0 ? x < 1 ? x : 1 : 0; }

void glClearColor(GLfloat r, GLfloat g, GLfloat b, GLfloat a) {
    begin();
    gl.clear[0] = part(r); gl.clear[1] = part(g); gl.clear[2] = part(b); gl.clear[3] = part(a);
}
void glClearDepthf(GLfloat d) { begin(); gl.clear_depth = part(d); }
void glClearStencil(GLint s) { begin(); gl.clear_stencil = s; }
void glColorMask(GLboolean r, GLboolean g, GLboolean b, GLboolean a) {
    begin();
    gl.color_mask[0] = r != 0; gl.color_mask[1] = g != 0; gl.color_mask[2] = b != 0; gl.color_mask[3] = a != 0;
}
void glDepthMask(GLboolean on) { begin(); gl.depth_mask = on != 0; }
void glDepthRangef(GLfloat n, GLfloat f) { begin(); gl.range[0] = part(n); gl.range[1] = part(f); }
void glDepthFunc(GLenum f) {
    begin();
    if (f < GL_NEVER || f > GL_ALWAYS) FAULT(GL_INVALID_ENUM);
    gl.depth_func = f;
}
void glCullFace(GLenum mode) {
    begin();
    if (mode != GL_FRONT && mode != GL_BACK && mode != GL_FRONT_AND_BACK) FAULT(GL_INVALID_ENUM);
    gl.cull = mode;
}
void glFrontFace(GLenum mode) {
    begin();
    if (mode != GL_CW && mode != GL_CCW) FAULT(GL_INVALID_ENUM);
    gl.front = mode;
}
void glLineWidth(GLfloat w) { begin(); if (!(w > 0)) FAULT(GL_INVALID_VALUE); gl.line_width = w; }
void glPolygonOffset(GLfloat f, GLfloat u) { begin(); gl.offset[0] = f; gl.offset[1] = u; }
void glSampleCoverage(GLfloat v, GLboolean i) { begin(); gl.coverage = part(v); gl.coverage_inverts = i != 0; }
void glBlendColor(GLfloat r, GLfloat g, GLfloat b, GLfloat a) {
    begin();
    gl.blend_color[0] = part(r); gl.blend_color[1] = part(g);
    gl.blend_color[2] = part(b); gl.blend_color[3] = part(a);
}
void glBlendEquationSeparate(GLenum rgb, GLenum alpha) {
    begin();
    const GLenum all[2] = { rgb, alpha };
    for (int i = 0; i < 2; i++) {
        if (all[i] != GL_FUNC_ADD && all[i] != GL_FUNC_SUBTRACT && all[i] != GL_FUNC_REVERSE_SUBTRACT
            && all[i] != GL_MIN_EXT && all[i] != GL_MAX_EXT) FAULT(GL_INVALID_ENUM);
    }
    gl.equation[0] = rgb;
    gl.equation[1] = alpha;
}
void glBlendEquation(GLenum mode) { glBlendEquationSeparate(mode, mode); }
void glBlendFuncSeparate(GLenum sc, GLenum dc, GLenum sa, GLenum da) {
    begin();
    const GLenum all[4] = { sc, dc, sa, da };
    for (int i = 0; i < 4; i++) {
        if (all[i] > 1 && !(all[i] >= GL_SRC_COLOR && all[i] <= GL_SRC_ALPHA_SATURATE)
            && !(all[i] >= GL_CONSTANT_COLOR && all[i] <= GL_ONE_MINUS_CONSTANT_ALPHA)) FAULT(GL_INVALID_ENUM);
    }
    memcpy(gl.blend, all, sizeof all);
}
void glBlendFunc(GLenum s, GLenum d) { glBlendFuncSeparate(s, d, s, d); }

static int sides(GLenum face, int *from, int *to) {
    if (face != GL_FRONT && face != GL_BACK && face != GL_FRONT_AND_BACK) { gl_fault(GL_INVALID_ENUM); return 0; }
    *from = face == GL_BACK;
    *to = face == GL_FRONT ? 0 : 1;
    return 1;
}
void glStencilFuncSeparate(GLenum face, GLenum func, GLint ref, GLuint mask) {
    begin();
    int i, to;
    if (func < GL_NEVER || func > GL_ALWAYS) FAULT(GL_INVALID_ENUM);
    if (!sides(face, &i, &to)) return;
    for (; i <= to; i++) {
        gl.stencil[i].func = func;
        gl.stencil[i].ref = ref < 0 ? 0 : ref > 255 ? 255 : ref;
        gl.stencil[i].read = mask;
    }
}
void glStencilFunc(GLenum func, GLint ref, GLuint mask) { glStencilFuncSeparate(GL_FRONT_AND_BACK, func, ref, mask); }
void glStencilMaskSeparate(GLenum face, GLuint mask) {
    begin();
    int i, to;
    if (sides(face, &i, &to)) for (; i <= to; i++) gl.stencil[i].write = mask;
}
void glStencilMask(GLuint mask) { glStencilMaskSeparate(GL_FRONT_AND_BACK, mask); }
void glStencilOpSeparate(GLenum face, GLenum fail, GLenum hidden, GLenum pass) {
    begin();
    int i, to;
    const GLenum all[3] = { fail, hidden, pass };
    for (int k = 0; k < 3; k++) {
        if (all[k] != GL_ZERO && all[k] != GL_INVERT && all[k] != GL_INCR_WRAP && all[k] != GL_DECR_WRAP
            && !(all[k] >= GL_KEEP && all[k] <= GL_DECR)) FAULT(GL_INVALID_ENUM);
    }
    if (!sides(face, &i, &to)) return;
    for (; i <= to; i++) {
        gl.stencil[i].fail = fail;
        gl.stencil[i].hidden = hidden;
        gl.stencil[i].pass = pass;
    }
}
void glStencilOp(GLenum fail, GLenum hidden, GLenum pass) { glStencilOpSeparate(GL_FRONT_AND_BACK, fail, hidden, pass); }
static int clamped(int x) { return x < -16384 ? -16384 : x > 16384 ? 16384 : x; }
void glViewport(GLint x, GLint y, GLsizei w, GLsizei h) {
    begin();
    if (w < 0 || h < 0) FAULT(GL_INVALID_VALUE);
    gl.viewport[0] = clamped(x); gl.viewport[1] = clamped(y);
    gl.viewport[2] = w > MOST_SIDE ? MOST_SIDE : w;
    gl.viewport[3] = h > MOST_SIDE ? MOST_SIDE : h;
}
void glScissor(GLint x, GLint y, GLsizei w, GLsizei h) {
    begin();
    if (w < 0 || h < 0) FAULT(GL_INVALID_VALUE);
    gl.scissor[0] = clamped(x); gl.scissor[1] = clamped(y);
    gl.scissor[2] = clamped(w); gl.scissor[3] = clamped(h);
}
void glPixelStorei(GLenum p, GLint v) {
    begin();
    if (p != GL_PACK_ALIGNMENT && p != GL_UNPACK_ALIGNMENT) FAULT(GL_INVALID_ENUM);
    if (v != 1 && v != 2 && v != 4 && v != 8) FAULT(GL_INVALID_VALUE);
    if (p == GL_PACK_ALIGNMENT) gl.pack = v; else gl.unpack = v;
}
void glHint(GLenum target, GLenum mode) {
    begin();
    if (mode < GL_DONT_CARE || mode > GL_NICEST) FAULT(GL_INVALID_ENUM);
    if (target == GL_GENERATE_MIPMAP_HINT) gl.mipmap_hint = mode;
    else if (target != GL_FRAGMENT_SHADER_DERIVATIVE_HINT_OES) FAULT(GL_INVALID_ENUM);
}
GLenum glGetError(void) {
    begin();
    GLenum e = gl.error;
    gl.error = GL_NO_ERROR;
    return e;
}
void glFlush(void) { begin(); host_flush(); }
void glFinish(void) { begin(); delta_gl2_finish(); }

/* ---- Buffers ---- */

static GLuint *index_buffer(void) {
    Arrays *a = gl.array ? table_get(&gl.arrays, gl.array) : &gl.first_arrays;
    return &a->indices;
}
static GLuint *buffer_place(GLenum target) {
    if (target == GL_ARRAY_BUFFER) return &gl.buffer;
    if (target == GL_ELEMENT_ARRAY_BUFFER) return index_buffer();
    gl_fault(GL_INVALID_ENUM);
    return NULL;
}
static Buffer *bound_buffer(GLenum target) {
    GLuint *place = buffer_place(target);
    if (!place) return NULL;
    Buffer *b = table_get(&gl.buffers, *place);
    if (!b) gl_fault(GL_INVALID_OPERATION);
    return b;
}
void glGenBuffers(GLsizei n, GLuint *names) { begin(); generate(&gl.buffers, n, names, sizeof(Buffer)); }
void glDeleteBuffers(GLsizei n, const GLuint *names) {
    begin();
    if (n < 0) FAULT(GL_INVALID_VALUE);
    for (GLsizei i = 0; i < n; i++) {
        Buffer *b = table_get(&gl.buffers, names[i]);
        if (!b) continue;
        if (gl.buffer == names[i]) gl.buffer = 0;
        if (*index_buffer() == names[i]) *index_buffer() = 0;
        for (GLuint k = 0; k <= gl.arrays.room; k++) {
            Arrays *a = k ? table_get(&gl.arrays, k) : &gl.first_arrays;
            for (int j = 0; a && j < MOST_ATTRIBS; j++) {
                if (a->attribute[j].buffer == names[i]) { a->attribute[j].buffer = 0; a->attribute[j].pointer = NULL; }
            }
        }
        host_forget_buffer(b);
        free(b->data);
        free(b);
        gl.buffers.all[names[i]] = NULL;
    }
}
GLboolean glIsBuffer(GLuint name) { begin(); Buffer *b = table_get(&gl.buffers, name); return b && b->bound; }
void glBindBuffer(GLenum target, GLuint name) {
    begin();
    GLuint *place = buffer_place(target);
    if (!place) return;
    Buffer *b = table_need(&gl.buffers, name, sizeof(Buffer));
    if (name && !b) return;
    if (b) b->bound = 1;
    *place = name;
}
void glBufferData(GLenum target, GLsizeiptr size, const void *data, GLenum usage) {
    begin();
    if (usage != GL_STREAM_DRAW && usage != GL_STATIC_DRAW && usage != GL_DYNAMIC_DRAW) FAULT(GL_INVALID_ENUM);
    if (size < 0) FAULT(GL_INVALID_VALUE);
    Buffer *b = bound_buffer(target);
    if (!b) return;
    if ((size_t)size != b->size || !b->data) {
        uint8_t *new = malloc((size_t)size + 1);
        if (!new) FAULT(GL_OUT_OF_MEMORY);
        host_forget_buffer(b);
        free(b->data);
        b->data = new;
        b->size = (size_t)size;
    }
    if (data) memcpy(b->data, data, (size_t)size); else memset(b->data, 0, (size_t)size);
    b->from = 0;
    b->to = (size_t)size;
    b->usage = usage;
}
void glBufferSubData(GLenum target, GLintptr offset, GLsizeiptr size, const void *data) {
    begin();
    Buffer *b = bound_buffer(target);
    if (!b) return;
    if (offset < 0 || size < 0 || (size_t)offset > b->size || (size_t)size > b->size - (size_t)offset) FAULT(GL_INVALID_VALUE);
    if (!size) return;
    memcpy(b->data + offset, data, (size_t)size);
    if (b->from == b->to) b->from = b->to = (size_t)offset;
    if ((size_t)offset < b->from) b->from = (size_t)offset;
    if ((size_t)(offset + size) > b->to) b->to = (size_t)(offset + size);
}
void glGetBufferParameteriv(GLenum target, GLenum p, GLint *out) {
    begin();
    Buffer *b = bound_buffer(target);
    if (!b) return;
    if (p == GL_BUFFER_SIZE) *out = (GLint)b->size;
    else if (p == GL_BUFFER_USAGE) *out = (GLint)(b->usage ? b->usage : GL_STATIC_DRAW);
    else FAULT(GL_INVALID_ENUM);
}

/* ---- Attributes ---- */

static Arrays *arrays(void) { return gl.array ? table_get(&gl.arrays, gl.array) : &gl.first_arrays; }

int gl_type_bytes(GLenum type) {
    switch (type) {
    case GL_BYTE: case GL_UNSIGNED_BYTE: return 1;
    case GL_SHORT: case GL_UNSIGNED_SHORT: return 2;
    case GL_FLOAT: case GL_FIXED: return 4;
    default: return 0;
    }
}
int gl_index(const void *from, int k, GLenum type) {
    if (type == GL_UNSIGNED_BYTE) return ((const uint8_t *)from)[k];
    if (type == GL_UNSIGNED_SHORT) { uint16_t v; memcpy(&v, (const uint8_t *)from + k * 2, 2); return v; }
    int32_t v;
    memcpy(&v, (const uint8_t *)from + (size_t)k * 4, 4);
    return v;
}
void glEnableVertexAttribArray(GLuint i) { begin(); if (i >= MOST_ATTRIBS) FAULT(GL_INVALID_VALUE); arrays()->attribute[i].on = 1; }
void glDisableVertexAttribArray(GLuint i) { begin(); if (i >= MOST_ATTRIBS) FAULT(GL_INVALID_VALUE); arrays()->attribute[i].on = 0; }
void glVertexAttribPointer(GLuint i, GLint size, GLenum type, GLboolean normalized, GLsizei stride, const void *pointer) {
    begin();
    if (i >= MOST_ATTRIBS || size < 1 || size > 4 || stride < 0) FAULT(GL_INVALID_VALUE);
    if (!gl_type_bytes(type)) FAULT(GL_INVALID_ENUM);
    Attribute *a = &arrays()->attribute[i];
    a->size = size;
    a->type = type;
    a->normalized = normalized != 0;
    a->stride = stride;
    a->pointer = pointer;
    a->buffer = gl.buffer;
}
void glVertexAttrib4f(GLuint i, GLfloat x, GLfloat y, GLfloat z, GLfloat w) {
    begin();
    if (i >= MOST_ATTRIBS) FAULT(GL_INVALID_VALUE);
    gl.constant[i][0] = x; gl.constant[i][1] = y; gl.constant[i][2] = z; gl.constant[i][3] = w;
}
void glVertexAttrib1f(GLuint i, GLfloat x) { glVertexAttrib4f(i, x, 0, 0, 1); }
void glVertexAttrib2f(GLuint i, GLfloat x, GLfloat y) { glVertexAttrib4f(i, x, y, 0, 1); }
void glVertexAttrib3f(GLuint i, GLfloat x, GLfloat y, GLfloat z) { glVertexAttrib4f(i, x, y, z, 1); }
void glVertexAttrib1fv(GLuint i, const GLfloat *v) { glVertexAttrib4f(i, v[0], 0, 0, 1); }
void glVertexAttrib2fv(GLuint i, const GLfloat *v) { glVertexAttrib4f(i, v[0], v[1], 0, 1); }
void glVertexAttrib3fv(GLuint i, const GLfloat *v) { glVertexAttrib4f(i, v[0], v[1], v[2], 1); }
void glVertexAttrib4fv(GLuint i, const GLfloat *v) { glVertexAttrib4f(i, v[0], v[1], v[2], v[3]); }
void glGetVertexAttribiv(GLuint i, GLenum p, GLint *out) {
    begin();
    if (i >= MOST_ATTRIBS) FAULT(GL_INVALID_VALUE);
    const Attribute *a = &arrays()->attribute[i];
    switch (p) {
    case GL_VERTEX_ATTRIB_ARRAY_ENABLED: *out = a->on; break;
    case GL_VERTEX_ATTRIB_ARRAY_SIZE: *out = a->size; break;
    case GL_VERTEX_ATTRIB_ARRAY_STRIDE: *out = a->stride; break;
    case GL_VERTEX_ATTRIB_ARRAY_TYPE: *out = (GLint)a->type; break;
    case GL_VERTEX_ATTRIB_ARRAY_NORMALIZED: *out = a->normalized; break;
    case GL_VERTEX_ATTRIB_ARRAY_BUFFER_BINDING: *out = (GLint)a->buffer; break;
    case GL_CURRENT_VERTEX_ATTRIB: for (int k = 0; k < 4; k++) out[k] = (GLint)lrintf(gl.constant[i][k]); break;
    default: FAULT(GL_INVALID_ENUM);
    }
}
void glGetVertexAttribfv(GLuint i, GLenum p, GLfloat *out) {
    begin();
    if (i < MOST_ATTRIBS && p == GL_CURRENT_VERTEX_ATTRIB) { memcpy(out, gl.constant[i], 16); return; }
    GLint v = 0;
    glGetVertexAttribiv(i, p, &v);
    *out = (GLfloat)v;
}
void glGetVertexAttribPointerv(GLuint i, GLenum p, void **out) {
    begin();
    if (i >= MOST_ATTRIBS) FAULT(GL_INVALID_VALUE);
    if (p != GL_VERTEX_ATTRIB_ARRAY_POINTER) FAULT(GL_INVALID_ENUM);
    *out = (void *)(uintptr_t)arrays()->attribute[i].pointer;
}
static void new_arrays(Arrays *a) {
    for (int i = 0; i < MOST_ATTRIBS; i++) { a->attribute[i].size = 4; a->attribute[i].type = GL_FLOAT; }
}
void glGenVertexArraysOES(GLsizei n, GLuint *names) {
    begin();
    generate(&gl.arrays, n, names, sizeof(Arrays));
    for (GLsizei i = 0; i < n; i++) { Arrays *a = table_get(&gl.arrays, names[i]); if (a) new_arrays(a); }
}
void glBindVertexArrayOES(GLuint name) {
    begin();
    Arrays *a = table_get(&gl.arrays, name);
    if (name && !a) FAULT(GL_INVALID_OPERATION);
    if (a) a->bound = 1;
    gl.array = name;
}
void glDeleteVertexArraysOES(GLsizei n, const GLuint *names) {
    begin();
    for (GLsizei i = 0; i < n; i++) {
        Arrays *a = table_get(&gl.arrays, names[i]);
        if (!a) continue;
        if (gl.array == names[i]) gl.array = 0;
        free(a);
        gl.arrays.all[names[i]] = NULL;
    }
}
GLboolean glIsVertexArrayOES(GLuint name) { begin(); Arrays *a = table_get(&gl.arrays, name); return a && a->bound; }

/* ---- Textures ---- */

static void drop_image(Image *m) {
    free(m->pixels);
    free(m->depth);
    free(m->stencil);
    memset(m, 0, sizeof *m);
}
static void drop_surface(Surface *s) {
    host_forget_surface(s);
    for (int f = 0; f < 6; f++) for (int l = 0; l < LEVELS; l++) drop_image(&s->image[f][l]);
}

/* Returns 0 without memory. */
static int make_image(const Surface *s, Image *m, int w, int h) {
    drop_image(m);
    size_t count = (size_t)w * (size_t)h;
    if (!count) return 1;
    if (s->has_color) m->pixels = calloc(count, 4);
    if (s->has_depth) m->depth = calloc(count, 4);
    if (s->has_stencil) m->stencil = calloc(count, 1);
    if ((s->has_color && !m->pixels) || (s->has_depth && !m->depth) || (s->has_stencil && !m->stencil)) {
        drop_image(m);
        gl_fault(GL_OUT_OF_MEMORY);
        return 0;
    }
    if (m->pixels && !s->has_alpha) for (size_t i = 0; i < count; i++) m->pixels[i] = 0xFF000000u;
    m->width = w;
    m->height = h;
    m->to = m->pixels ? h : 0;
    return 1;
}

static void look_by_default(Surface *s) {
    s->min = GL_NEAREST_MIPMAP_LINEAR;
    s->mag = GL_LINEAR;
    s->wrap_s = s->wrap_t = GL_REPEAT;
    s->has_color = 1;
}
void glActiveTexture(GLenum unit) {
    begin();
    if (unit < GL_TEXTURE0 || unit >= GL_TEXTURE0 + MOST_SAMPLERS) FAULT(GL_INVALID_ENUM);
    gl.unit = (int)(unit - GL_TEXTURE0);
}
void glGenTextures(GLsizei n, GLuint *names) {
    begin();
    generate(&gl.textures, n, names, sizeof(Surface));
    for (GLsizei i = 0; i < n; i++) { Surface *s = table_get(&gl.textures, names[i]); if (s) look_by_default(s); }
}
static void forget_attachment(const void *surface) {
    Framebuffer *f = table_get(&gl.framebuffers, gl.framebuffer);
    if (!f) return;
    if (f->color.surface == surface) f->color = (Attachment){ 0 };
    if (f->depth.surface == surface) f->depth = (Attachment){ 0 };
    if (f->stencil.surface == surface) f->stencil = (Attachment){ 0 };
}
/* Framebuffers that are not bound keep nothing of a deleted object either, because it is freed. */
static void forget_everywhere(const void *surface) {
    GLuint now = gl.framebuffer;
    for (gl.framebuffer = 1; gl.framebuffer < gl.framebuffers.room; gl.framebuffer++) forget_attachment(surface);
    gl.framebuffer = now;
}
void glDeleteTextures(GLsizei n, const GLuint *names) {
    begin();
    if (n < 0) FAULT(GL_INVALID_VALUE);
    for (GLsizei i = 0; i < n; i++) {
        Surface *s = table_get(&gl.textures, names[i]);
        if (!s) continue;
        for (int u = 0; u < MOST_SAMPLERS; u++) for (int k = 0; k < 2; k++) {
            if (gl.bound[u][k] == names[i]) gl.bound[u][k] = 0;
        }
        forget_everywhere(s);
        drop_surface(s);
        free(s);
        gl.textures.all[names[i]] = NULL;
    }
}
GLboolean glIsTexture(GLuint name) { begin(); Surface *s = table_get(&gl.textures, name); return s && s->bound; }
void glBindTexture(GLenum target, GLuint name) {
    begin();
    if (target != GL_TEXTURE_2D && target != GL_TEXTURE_CUBE_MAP) FAULT(GL_INVALID_ENUM);
    int cube = target == GL_TEXTURE_CUBE_MAP;
    if (name) {
        int is_new = !table_get(&gl.textures, name);
        Surface *s = table_need(&gl.textures, name, sizeof(Surface));
        if (!s) return;
        if (is_new) look_by_default(s);
        if (s->bound && s->is_cube != cube) FAULT(GL_INVALID_OPERATION);
        s->bound = 1;
        s->is_cube = cube;
    }
    gl.bound[gl.unit][cube] = name;
}
static Surface *texture_at(int unit, int cube) {
    GLuint name = gl.bound[unit][cube];
    return name ? table_get(&gl.textures, name) : &gl.none[cube];
}
static Surface *texture_for(GLenum target, int *face) {
    *face = 0;
    if (target == GL_TEXTURE_2D) return texture_at(gl.unit, 0);
    if (target >= GL_TEXTURE_CUBE_MAP_POSITIVE_X && target <= GL_TEXTURE_CUBE_MAP_NEGATIVE_Z) {
        *face = (int)(target - GL_TEXTURE_CUBE_MAP_POSITIVE_X);
        return texture_at(gl.unit, 1);
    }
    gl_fault(GL_INVALID_ENUM);
    return NULL;
}
void glTexParameteri(GLenum target, GLenum p, GLint v) {
    begin();
    if (target != GL_TEXTURE_2D && target != GL_TEXTURE_CUBE_MAP) FAULT(GL_INVALID_ENUM);
    Surface *s = texture_at(gl.unit, target == GL_TEXTURE_CUBE_MAP);
    GLenum e = (GLenum)v;
    switch (p) {
    case GL_TEXTURE_MAG_FILTER:
        if (e != GL_NEAREST && e != GL_LINEAR) FAULT(GL_INVALID_ENUM);
        s->mag = e;
        break;
    case GL_TEXTURE_MIN_FILTER:
        if (e != GL_NEAREST && e != GL_LINEAR && !(e >= GL_NEAREST_MIPMAP_NEAREST && e <= GL_LINEAR_MIPMAP_LINEAR)) {
            FAULT(GL_INVALID_ENUM);
        }
        s->min = e;
        break;
    case GL_TEXTURE_WRAP_S: case GL_TEXTURE_WRAP_T:
        if (e != GL_REPEAT && e != GL_CLAMP_TO_EDGE && e != GL_MIRRORED_REPEAT) FAULT(GL_INVALID_ENUM);
        if (p == GL_TEXTURE_WRAP_S) s->wrap_s = e; else s->wrap_t = e;
        break;
    default: FAULT(GL_INVALID_ENUM);
    }
}
void glTexParameterf(GLenum t, GLenum p, GLfloat v) { glTexParameteri(t, p, (GLint)v); }
void glTexParameterfv(GLenum t, GLenum p, const GLfloat *v) { glTexParameteri(t, p, (GLint)*v); }
void glTexParameteriv(GLenum t, GLenum p, const GLint *v) { glTexParameteri(t, p, *v); }
void glGetTexParameteriv(GLenum target, GLenum p, GLint *out) {
    begin();
    if (target != GL_TEXTURE_2D && target != GL_TEXTURE_CUBE_MAP) FAULT(GL_INVALID_ENUM);
    const Surface *s = texture_at(gl.unit, target == GL_TEXTURE_CUBE_MAP);
    switch (p) {
    case GL_TEXTURE_MAG_FILTER: *out = (GLint)s->mag; break;
    case GL_TEXTURE_MIN_FILTER: *out = (GLint)s->min; break;
    case GL_TEXTURE_WRAP_S: *out = (GLint)s->wrap_s; break;
    case GL_TEXTURE_WRAP_T: *out = (GLint)s->wrap_t; break;
    default: FAULT(GL_INVALID_ENUM);
    }
}
void glGetTexParameterfv(GLenum t, GLenum p, GLfloat *out) {
    GLint v = 0;
    glGetTexParameteriv(t, p, &v);
    *out = (GLfloat)v;
}

/* Bytes of one pixel, or 0 if the two do not go together. */
static int pixel_bytes(GLenum format, GLenum type) {
    switch (type) {
    case GL_UNSIGNED_BYTE:
        return format == GL_RGBA || format == GL_BGRA_EXT ? 4 : format == GL_RGB ? 3 : format == GL_LUMINANCE_ALPHA ? 2
             : format == GL_LUMINANCE || format == GL_ALPHA ? 1 : 0;
    case GL_UNSIGNED_SHORT_5_6_5: return format == GL_RGB ? 2 : 0;
    case GL_UNSIGNED_SHORT_4_4_4_4: case GL_UNSIGNED_SHORT_5_5_5_1: return format == GL_RGBA ? 2 : 0;
    case GL_UNSIGNED_SHORT: return format == GL_DEPTH_COMPONENT ? 2 : 0;
    case GL_UNSIGNED_INT: return format == GL_DEPTH_COMPONENT ? 4 : 0;
    case GL_UNSIGNED_INT_24_8_OES: return format == GL_DEPTH_STENCIL_OES ? 4 : 0;
    default: return 0;
    }
}

static uint32_t argb(uint32_t r, uint32_t g, uint32_t b, uint32_t a) { return a << 24 | r << 16 | g << 8 | b; }

static void read_row(Image *m, int x, int y, int count, GLenum format, GLenum type, const uint8_t *from) {
    size_t at = (size_t)y * (size_t)m->width + (size_t)x;
    for (int i = 0; i < count; i++, at++) {
        uint32_t v = 0;
        uint16_t h = 0;
        if (type == GL_UNSIGNED_BYTE) {
            const uint8_t *p;
            switch (format) {
            case GL_RGBA: p = from + i * 4; v = argb(p[0], p[1], p[2], p[3]); break;
            case GL_BGRA_EXT: p = from + i * 4; v = argb(p[2], p[1], p[0], p[3]); break;
            case GL_RGB: p = from + i * 3; v = argb(p[0], p[1], p[2], 255); break;
            case GL_LUMINANCE_ALPHA: p = from + i * 2; v = argb(p[0], p[0], p[0], p[1]); break;
            case GL_LUMINANCE: v = argb(from[i], from[i], from[i], 255); break;
            default: v = argb(0, 0, 0, from[i]); break;
            }
            m->pixels[at] = v;
            continue;
        }
        if (type == GL_UNSIGNED_INT || type == GL_UNSIGNED_INT_24_8_OES) memcpy(&v, from + i * 4, 4);
        else memcpy(&h, from + i * 2, 2);
        switch (type) {
        case GL_UNSIGNED_SHORT_5_6_5:
            m->pixels[at] = argb((h >> 11) * 255u / 31, (h >> 5 & 63) * 255u / 63, (h & 31) * 255u / 31, 255);
            break;
        case GL_UNSIGNED_SHORT_4_4_4_4:
            m->pixels[at] = argb((h >> 12) * 17u, (h >> 8 & 15) * 17u, (h >> 4 & 15) * 17u, (h & 15) * 17u);
            break;
        case GL_UNSIGNED_SHORT_5_5_5_1:
            m->pixels[at] = argb((h >> 11) * 255u / 31, (h >> 6 & 31) * 255u / 31, (h >> 1 & 31) * 255u / 31, (h & 1) * 255u);
            break;
        case GL_UNSIGNED_SHORT: m->depth[at] = (float)h / 65535; break;
        case GL_UNSIGNED_INT: m->depth[at] = (float)((double)v / 4294967295.0); break;
        default:
            m->depth[at] = (float)(v >> 8) / 16777215.0f;
            m->stencil[at] = (uint8_t)v;
        }
    }
}

static void changed_rows(Surface *s, int level, Image *m, int from, int to) {
    if (m->from >= m->to) { m->from = from; m->to = to; }
    if (from < m->from) m->from = from;
    if (to > m->to) m->to = to;
    (void)s;
    (void)level;
}

static void fill(Surface *s, int level, Image *m, int x, int y, int w, int h, GLenum format, GLenum type, const void *from) {
    size_t row = (size_t)w * (size_t)pixel_bytes(format, type), all = (row + (size_t)gl.unpack - 1) & ~((size_t)gl.unpack - 1);
    for (int i = 0; i < h; i++) read_row(m, x, y + i, w, format, type, (const uint8_t *)from + (size_t)i * all);
    changed_rows(s, level, m, y, y + h);
}

void glTexImage2D(GLenum target, GLint level, GLint internal, GLsizei w, GLsizei h, GLint border, GLenum format, GLenum type, const void *from) {
    begin();
    int face;
    Surface *s = texture_for(target, &face);
    if (!s) return;
    int cube = target != GL_TEXTURE_2D;
    if (level < 0 || level >= LEVELS || w < 0 || h < 0 || w > MOST_SIDE >> level || h > MOST_SIDE >> level
        || border || (cube && w != h)) FAULT(GL_INVALID_VALUE);
    if (!pixel_bytes(format, type)) FAULT(pixel_bytes(format, GL_UNSIGNED_BYTE) || format == GL_DEPTH_COMPONENT ? GL_INVALID_OPERATION : GL_INVALID_ENUM);
    GLenum i = (GLenum)internal;
    int is_rgba = format == GL_RGBA && i == GL_RGBA8_OES, is_rgb = format == GL_RGB && i == GL_RGB8_OES;
    int is_bgra = format == GL_BGRA_EXT && (i == GL_RGBA || i == GL_BGRA8_EXT);
    if (i != format && !is_rgba && !is_rgb && !is_bgra) FAULT(GL_INVALID_OPERATION);
    int depth = format == GL_DEPTH_COMPONENT || format == GL_DEPTH_STENCIL_OES;
    if (depth && (cube || level)) FAULT(GL_INVALID_OPERATION);
    int alpha = format == GL_RGBA || format == GL_BGRA_EXT || format == GL_ALPHA || format == GL_LUMINANCE_ALPHA;
    Image *m = &s->image[face][level];
    int same = m->width == w && m->height == h && s->has_depth == depth && s->has_alpha == alpha && w && h;
    if (!same) {
        /* The other computer makes a new texture for the first picture, which has room for all others. */
        if (level == 0 || !s->image[0][0].width || s->has_depth != depth) {
            for (int f = 0; f < 6; f++) for (int l = 0; l < LEVELS; l++) {
                if (s->host && s->image[f][l].there && &s->image[f][l] != m) host_fetch(s, f, l);
            }
            host_forget_surface(s);
        }
        s->has_depth = depth;
        s->has_color = !depth;
        s->has_stencil = format == GL_DEPTH_STENCIL_OES;
        s->has_alpha = alpha;
        if (!make_image(s, m, w, h)) return;
    } else {
        m->there = 0;
        m->from = 0;
        m->to = m->pixels ? h : 0;
    }
    s->format = format;
    if (level == 0) s->old_mips = 0;
    if (from && w && h) fill(s, level, m, 0, 0, w, h, format, type, from);
}
void glTexSubImage2D(GLenum target, GLint level, GLint x, GLint y, GLsizei w, GLsizei h, GLenum format, GLenum type, const void *from) {
    begin();
    int face;
    Surface *s = texture_for(target, &face);
    if (!s) return;
    if (level < 0 || level >= LEVELS || x < 0 || y < 0 || w < 0 || h < 0) FAULT(GL_INVALID_VALUE);
    Image *m = &s->image[face][level];
    if (!pixel_bytes(format, type)) FAULT(GL_INVALID_ENUM);
    if (!m->width || format != s->format) FAULT(GL_INVALID_OPERATION);
    if (x + w > m->width || y + h > m->height) FAULT(GL_INVALID_VALUE);
    if (!w || !h) return;
    if (s->old_mips) gl_make_mips(s);
    if (m->there) host_fetch(s, face, level);
    fill(s, level, m, x, y, w, h, format, type, from);
}
void glCompressedTexImage2D(GLenum t, GLint l, GLenum f, GLsizei w, GLsizei h, GLint b, GLsizei n, const void *d) {
    (void)t; (void)l; (void)f; (void)w; (void)h; (void)b; (void)n; (void)d;
    begin();
    gl_fault(GL_INVALID_ENUM);
}
void glCompressedTexSubImage2D(GLenum t, GLint l, GLint x, GLint y, GLsizei w, GLsizei h, GLenum f, GLsizei n, const void *d) {
    (void)t; (void)l; (void)x; (void)y; (void)w; (void)h; (void)f; (void)n; (void)d;
    begin();
    gl_fault(GL_INVALID_ENUM);
}

static uint32_t mean(uint32_t a, uint32_t b, uint32_t c, uint32_t d) {
    uint32_t rb = (a & 0xFF00FF) + (b & 0xFF00FF) + (c & 0xFF00FF) + (d & 0xFF00FF) + 0x20002;
    uint32_t ag = (a >> 8 & 0xFF00FF) + (b >> 8 & 0xFF00FF) + (c >> 8 & 0xFF00FF) + (d >> 8 & 0xFF00FF) + 0x20002;
    return (rb >> 2 & 0xFF00FF) | (ag >> 2 & 0xFF00FF) << 8;
}
/* Computes the smaller pictures here. */
void gl_make_mips(Surface *s) {
    if (!s->old_mips) return;
    s->old_mips = 0;
    for (int f = 0; f < (s->is_cube ? 6 : 1); f++) {
        if (s->image[f][0].there) host_fetch(s, f, 0);
        for (int l = 1; l < LEVELS; l++) {
            const Image *a = &s->image[f][l - 1];
            Image *b = &s->image[f][l];
            if (a->width <= 1 && a->height <= 1) break;
            if (!a->pixels || !b->pixels) return;
            for (int y = 0; y < b->height; y++) for (int x = 0; x < b->width; x++) {
                int x1 = 2 * x + 1 < a->width ? 2 * x + 1 : a->width - 1, y1 = 2 * y + 1 < a->height ? 2 * y + 1 : a->height - 1;
                int x0 = 2 * x < a->width ? 2 * x : a->width - 1, y0 = 2 * y < a->height ? 2 * y : a->height - 1;
                const uint32_t *p = a->pixels + y0 * a->width, *q = a->pixels + y1 * a->width;
                b->pixels[y * b->width + x] = mean(p[x0], p[x1], q[x0], q[x1]);
            }
            b->there = 0;
        }
    }
}
void glGenerateMipmap(GLenum target) {
    begin();
    if (target != GL_TEXTURE_2D && target != GL_TEXTURE_CUBE_MAP) FAULT(GL_INVALID_ENUM);
    Surface *s = texture_at(gl.unit, target == GL_TEXTURE_CUBE_MAP);
    int w = s->image[0][0].width, h = s->image[0][0].height;
    if (!w || !s->has_color) FAULT(GL_INVALID_OPERATION);
    for (int f = 0; f < (s->is_cube ? 6 : 1); f++) {
        if (s->image[f][0].width != w) FAULT(GL_INVALID_OPERATION);
        for (int l = 1; l < LEVELS; l++) {
            int lw = w >> l ? w >> l : 1, lh = h >> l ? h >> l : 1;
            if (!(w >> l) && !(h >> l)) break;
            Image *m = &s->image[f][l];
            if ((m->width != lw || m->height != lh) && !make_image(s, m, lw, lh)) return;
            m->there = 0;
            m->from = m->to = 0;
        }
    }
    s->old_mips = 1;
    if (host_mips(s)) return;
    gl_make_mips(s);
    for (int f = 0; f < 6; f++) for (int l = 1; l < LEVELS; l++) { s->image[f][l].from = 0; s->image[f][l].to = s->image[f][l].height; }
}

Surface *gl_texture(const Program *p, int i) {
    float unit = p->values[p->samplers[i].uniform];
    if (!(unit >= 0 && unit < MOST_SAMPLERS)) return NULL;
    Surface *s = texture_at((int)unit, p->samplers[i].cube);
    int w = s->image[0][0].width, h = s->image[0][0].height, mips = s->min != GL_NEAREST && s->min != GL_LINEAR;
    if (!w || !h) return NULL;
    for (int f = 0; f < (s->is_cube ? 6 : 1); f++) for (int l = 0; l < LEVELS; l++) {
        if (l && (!mips || (!(w >> l) && !(h >> l)))) break;
        const Image *m = &s->image[f][l];
        if (m->width != (w >> l ? w >> l : 1) || m->height != (h >> l ? h >> l : 1)) return NULL;
    }
    return s;
}

/* ---- Framebuffers ---- */

void glGenRenderbuffers(GLsizei n, GLuint *names) { begin(); generate(&gl.renderbuffers, n, names, sizeof(Surface)); }
void glDeleteRenderbuffers(GLsizei n, const GLuint *names) {
    begin();
    if (n < 0) FAULT(GL_INVALID_VALUE);
    for (GLsizei i = 0; i < n; i++) {
        Surface *s = table_get(&gl.renderbuffers, names[i]);
        if (!s) continue;
        if (gl.renderbuffer == names[i]) gl.renderbuffer = 0;
        forget_everywhere(s);
        drop_surface(s);
        free(s);
        gl.renderbuffers.all[names[i]] = NULL;
    }
}
GLboolean glIsRenderbuffer(GLuint name) { begin(); Surface *s = table_get(&gl.renderbuffers, name); return s && s->bound; }
void glBindRenderbuffer(GLenum target, GLuint name) {
    begin();
    if (target != GL_RENDERBUFFER) FAULT(GL_INVALID_ENUM);
    Surface *s = table_need(&gl.renderbuffers, name, sizeof(Surface));
    if (name && !s) return;
    if (s) s->bound = 1;
    gl.renderbuffer = name;
}
void glRenderbufferStorage(GLenum target, GLenum format, GLsizei w, GLsizei h) {
    begin();
    if (target != GL_RENDERBUFFER) FAULT(GL_INVALID_ENUM);
    if (w < 0 || h < 0 || w > MOST_SIDE || h > MOST_SIDE) FAULT(GL_INVALID_VALUE);
    Surface *s = table_get(&gl.renderbuffers, gl.renderbuffer);
    if (!s) FAULT(GL_INVALID_OPERATION);
    int color = 0, depth = 0, stencil = 0, alpha = 0;
    switch (format) {
    case GL_RGBA4: case GL_RGB5_A1: case GL_RGBA8_OES: alpha = 1; /* fall through */
    case GL_RGB565: case GL_RGB8_OES: color = 1; break;
    case GL_DEPTH24_STENCIL8_OES: stencil = 1; /* fall through */
    case GL_DEPTH_COMPONENT16: case GL_DEPTH_COMPONENT24_OES: case GL_DEPTH_COMPONENT32_OES: depth = 1; break;
    case GL_STENCIL_INDEX8: stencil = 1; break;
    default: FAULT(GL_INVALID_ENUM);
    }
    host_forget_surface(s);
    s->has_color = color;
    s->has_depth = depth;
    s->has_stencil = stencil;
    s->has_alpha = alpha;
    s->format = format;
    make_image(s, &s->image[0][0], w, h);
}
void glGetRenderbufferParameteriv(GLenum target, GLenum p, GLint *out) {
    begin();
    if (target != GL_RENDERBUFFER) FAULT(GL_INVALID_ENUM);
    const Surface *s = table_get(&gl.renderbuffers, gl.renderbuffer);
    if (!s) FAULT(GL_INVALID_OPERATION);
    switch (p) {
    case GL_RENDERBUFFER_WIDTH: *out = s->image[0][0].width; break;
    case GL_RENDERBUFFER_HEIGHT: *out = s->image[0][0].height; break;
    case GL_RENDERBUFFER_INTERNAL_FORMAT: *out = (GLint)(s->format ? s->format : GL_RGBA4); break;
    case GL_RENDERBUFFER_RED_SIZE: case GL_RENDERBUFFER_GREEN_SIZE: case GL_RENDERBUFFER_BLUE_SIZE: *out = s->has_color * 8; break;
    case GL_RENDERBUFFER_ALPHA_SIZE: *out = s->has_alpha * 8; break;
    case GL_RENDERBUFFER_DEPTH_SIZE: *out = s->has_depth * 24; break;
    case GL_RENDERBUFFER_STENCIL_SIZE: *out = s->has_stencil * 8; break;
    default: FAULT(GL_INVALID_ENUM);
    }
}
void glGenFramebuffers(GLsizei n, GLuint *names) { begin(); generate(&gl.framebuffers, n, names, sizeof(Framebuffer)); }
void glDeleteFramebuffers(GLsizei n, const GLuint *names) {
    begin();
    if (n < 0) FAULT(GL_INVALID_VALUE);
    for (GLsizei i = 0; i < n; i++) {
        Framebuffer *f = table_get(&gl.framebuffers, names[i]);
        if (!f) continue;
        if (gl.framebuffer == names[i]) gl.framebuffer = 0;
        free(f);
        gl.framebuffers.all[names[i]] = NULL;
    }
}
GLboolean glIsFramebuffer(GLuint name) { begin(); Framebuffer *f = table_get(&gl.framebuffers, name); return f && f->bound; }
void glBindFramebuffer(GLenum target, GLuint name) {
    begin();
    if (target != GL_FRAMEBUFFER) FAULT(GL_INVALID_ENUM);
    Framebuffer *f = table_need(&gl.framebuffers, name, sizeof(Framebuffer));
    if (name && !f) return;
    if (f) f->bound = 1;
    gl.framebuffer = name;
}
static void attach(GLenum attachment, Attachment a) {
    Framebuffer *f = table_get(&gl.framebuffers, gl.framebuffer);
    if (!f) FAULT(GL_INVALID_OPERATION);
    if (attachment == GL_COLOR_ATTACHMENT0) f->color = a;
    else if (attachment == GL_DEPTH_ATTACHMENT) f->depth = a;
    else if (attachment == GL_STENCIL_ATTACHMENT) f->stencil = a;
    else if (attachment == 0x821A) f->depth = f->stencil = a;   /* both, as in WebGL */
    else FAULT(GL_INVALID_ENUM);
}
void glFramebufferRenderbuffer(GLenum target, GLenum attachment, GLenum kind, GLuint name) {
    begin();
    if (target != GL_FRAMEBUFFER || (name && kind != GL_RENDERBUFFER)) FAULT(GL_INVALID_ENUM);
    Surface *s = table_get(&gl.renderbuffers, name);
    if (name && !s) FAULT(GL_INVALID_OPERATION);
    attach(attachment, (Attachment){ .surface = s, .name = name });
}
void glFramebufferTexture2D(GLenum target, GLenum attachment, GLenum kind, GLuint name, GLint level) {
    begin();
    if (target != GL_FRAMEBUFFER) FAULT(GL_INVALID_ENUM);
    Surface *s = table_get(&gl.textures, name);
    if (!name) { attach(attachment, (Attachment){ 0 }); return; }
    if (!s) FAULT(GL_INVALID_OPERATION);
    int face = 0;
    if (kind >= GL_TEXTURE_CUBE_MAP_POSITIVE_X && kind <= GL_TEXTURE_CUBE_MAP_NEGATIVE_Z) face = (int)(kind - GL_TEXTURE_CUBE_MAP_POSITIVE_X);
    else if (kind != GL_TEXTURE_2D) FAULT(GL_INVALID_ENUM);
    if (s->is_cube != (kind != GL_TEXTURE_2D)) FAULT(GL_INVALID_OPERATION);
    if (level < 0 || level >= LEVELS) FAULT(GL_INVALID_VALUE);
    attach(attachment, (Attachment){ s, name, 1, face, level });
}
static Image *image_of(const Attachment *a) { return a->surface ? &a->surface->image[a->face][a->level] : NULL; }

GLenum glCheckFramebufferStatus(GLenum target) {
    begin();
    if (target != GL_FRAMEBUFFER) { gl_fault(GL_INVALID_ENUM); return 0; }
    const Framebuffer *f = table_get(&gl.framebuffers, gl.framebuffer);
    if (!f) return GL_FRAMEBUFFER_COMPLETE;
    const Attachment *all[3] = { &f->color, &f->depth, &f->stencil };
    int w = 0, h = 0, count = 0;
    for (int i = 0; i < 3; i++) {
        const Surface *s = all[i]->surface;
        if (!s) continue;
        const Image *m = image_of(all[i]);
        if (!m->width || !m->height || !(i == 0 ? s->has_color : i == 1 ? s->has_depth : s->has_stencil)) {
            return GL_FRAMEBUFFER_INCOMPLETE_ATTACHMENT;
        }
        if (count++ && (m->width != w || m->height != h)) return GL_FRAMEBUFFER_INCOMPLETE_DIMENSIONS;
        w = m->width;
        h = m->height;
    }
    /* A graphics processor has only one place for both. */
    if (f->depth.surface && f->stencil.surface && f->depth.surface != f->stencil.surface) return GL_FRAMEBUFFER_UNSUPPORTED;
    return count ? GL_FRAMEBUFFER_COMPLETE : GL_FRAMEBUFFER_INCOMPLETE_MISSING_ATTACHMENT;
}
void glGetFramebufferAttachmentParameteriv(GLenum target, GLenum attachment, GLenum p, GLint *out) {
    begin();
    if (target != GL_FRAMEBUFFER) FAULT(GL_INVALID_ENUM);
    const Framebuffer *f = table_get(&gl.framebuffers, gl.framebuffer);
    if (!f) FAULT(GL_INVALID_OPERATION);
    const Attachment *a = attachment == GL_COLOR_ATTACHMENT0 ? &f->color : attachment == GL_DEPTH_ATTACHMENT ? &f->depth
                        : attachment == GL_STENCIL_ATTACHMENT ? &f->stencil : NULL;
    if (!a) FAULT(GL_INVALID_ENUM);
    switch (p) {
    case GL_FRAMEBUFFER_ATTACHMENT_OBJECT_TYPE: *out = !a->surface ? GL_NONE : a->is_texture ? GL_TEXTURE : GL_RENDERBUFFER; break;
    case GL_FRAMEBUFFER_ATTACHMENT_OBJECT_NAME: *out = (GLint)a->name; break;
    case GL_FRAMEBUFFER_ATTACHMENT_TEXTURE_LEVEL: *out = a->level; break;
    case GL_FRAMEBUFFER_ATTACHMENT_TEXTURE_CUBE_MAP_FACE:
        *out = a->surface && a->surface->is_cube ? GL_TEXTURE_CUBE_MAP_POSITIVE_X + a->face : 0;
        break;
    default: FAULT(GL_INVALID_ENUM);
    }
}

int gl_target(Target *t) {
    memset(t, 0, sizeof *t);
    const Framebuffer *f = table_get(&gl.framebuffers, gl.framebuffer);
    if (!f) {
        Image *m = &gl.window.image[0][0];
        if (!m->pixels) return 0;
        *t = (Target){ .color = &gl.window, .depth = &gl.window, .stencil = &gl.window, .picture = m, .deep = m,
                       .marks = m, .width = m->width, .height = m->height, .turned = 1 };
        return 1;
    }
    if (glCheckFramebufferStatus(GL_FRAMEBUFFER) != GL_FRAMEBUFFER_COMPLETE) {
        gl_fault(GL_INVALID_FRAMEBUFFER_OPERATION);
        return 0;
    }
    t->color = f->color.surface;
    t->depth = f->depth.surface;
    t->stencil = f->stencil.surface;
    t->picture = image_of(&f->color);
    t->deep = image_of(&f->depth);
    t->marks = image_of(&f->stencil);
    t->color_face = f->color.face;
    t->color_level = f->color.level;
    const Image *m = t->picture ? t->picture : t->deep ? t->deep : t->marks;
    t->width = m->width;
    t->height = m->height;
    return 1;
}

void delta_gl2_set_framebuffer(uint32_t *pixels, int w, int h) {
    begin();
    Image *m = &gl.window.image[0][0];
    if (m->pixels != pixels || m->width != w || m->height != h) delta_gl2_finish();
    if (!pixels || w <= 0 || h <= 0 || w > MOST_SIDE || h > MOST_SIDE) { m->pixels = NULL; return; }
    m->pixels = pixels;
    if (m->width != w || m->height != h || !m->depth) {
        free(m->depth);
        free(m->stencil);
        m->depth = malloc((size_t)w * (size_t)h * 4);
        m->stencil = calloc((size_t)w, (size_t)h);
        m->width = w;
        m->height = h;
        if (!m->depth || !m->stencil) { m->pixels = NULL; return; }
        for (int i = 0; i < w * h; i++) m->depth[i] = 1;
    }
    if (!gl.window_set) {
        gl.window_set = 1;
        glViewport(0, 0, w, h);
        glScissor(0, 0, w, h);
    }
    host_begin();
}

void glClear(GLbitfield mask) {
    begin();
    Target t;
    if (mask & ~(GLbitfield)(GL_COLOR_BUFFER_BIT | GL_DEPTH_BUFFER_BIT | GL_STENCIL_BUFFER_BIT)) FAULT(GL_INVALID_VALUE);
    if (!gl_target(&t) || host_clear(&t, mask)) return;
    raster_clear(&t, mask);
    if (t.picture && gl.host != 1) { t.picture->from = 0; t.picture->to = t.height; }
}

/* `x, y` from the lower left, as rows of 0xAARRGGBB in a memory that the next call uses again. */
static const uint32_t *read_back(int x, int y, int w, int h) {
    static uint32_t *room;
    static size_t space;
    Target t;
    if (!gl_target(&t) || !t.picture) { if (!gl.error) gl_fault(GL_INVALID_OPERATION); return NULL; }
    size_t count = (size_t)w * (size_t)h;
    if (count > space) {
        free(room);
        room = malloc(count * 4);
        space = room ? count : 0;
        if (!room) { gl_fault(GL_OUT_OF_MEMORY); return NULL; }
    }
    if (t.turned) delta_gl2_finish();
    else if (t.picture->there) host_fetch(t.color, t.color_face, t.color_level);
    for (int i = 0; i < h; i++) for (int k = 0; k < w; k++) {
        int px = x + k, py = t.turned ? t.height - 1 - (y + i) : y + i;
        uint32_t v = 0;
        if (px >= 0 && px < t.width && py >= 0 && py < t.height) {
            v = t.picture->pixels[(size_t)py * (size_t)t.width + (size_t)px];
            if (!t.color->has_alpha) v |= 0xFF000000u;
        }
        room[(size_t)i * (size_t)w + (size_t)k] = v;
    }
    return room;
}
void glReadPixels(GLint x, GLint y, GLsizei w, GLsizei h, GLenum format, GLenum type, void *to) {
    begin();
    if (w < 0 || h < 0 || w > MOST_SIDE || h > MOST_SIDE) FAULT(GL_INVALID_VALUE);
    if (type != GL_UNSIGNED_BYTE || (format != GL_RGBA && format != GL_BGRA_EXT)) FAULT(GL_INVALID_ENUM);
    const uint32_t *from = w && h ? read_back(x, y, w, h) : NULL;
    if (!from) return;
    size_t row = ((size_t)w * 4 + (size_t)gl.pack - 1) & ~((size_t)gl.pack - 1);
    for (int i = 0; i < h; i++) for (int k = 0; k < w; k++) {
        uint32_t v = *from++;
        if (format == GL_RGBA) v = (v & 0xFF00FF00u) | (v >> 16 & 0xFF) | (v & 0xFF) << 16;
        memcpy((uint8_t *)to + (size_t)i * row + (size_t)k * 4, &v, 4);
    }
}
static uint32_t as_format(uint32_t v, GLenum format) {
    switch (format) {
    case GL_RGB: return v | 0xFF000000u;
    case GL_LUMINANCE: return 0xFF000000u | (v >> 16 & 0xFF) * 0x10101u;
    case GL_LUMINANCE_ALPHA: return (v & 0xFF000000u) | (v >> 16 & 0xFF) * 0x10101u;
    case GL_ALPHA: return v & 0xFF000000u;
    default: return v;
    }
}
void glCopyTexSubImage2D(GLenum target, GLint level, GLint tx, GLint ty, GLint x, GLint y, GLsizei w, GLsizei h) {
    begin();
    int face;
    Surface *s = texture_for(target, &face);
    if (!s) return;
    if (level < 0 || level >= LEVELS || tx < 0 || ty < 0 || w < 0 || h < 0) FAULT(GL_INVALID_VALUE);
    Image *m = &s->image[face][level];
    if (!m->pixels) FAULT(GL_INVALID_OPERATION);
    if (tx + w > m->width || ty + h > m->height) FAULT(GL_INVALID_VALUE);
    if (!w || !h) return;
    const uint32_t *from = read_back(x, y, w, h);
    if (!from) return;
    if (s->old_mips) gl_make_mips(s);
    if (m->there) host_fetch(s, face, level);
    for (int i = 0; i < h; i++) for (int k = 0; k < w; k++) {
        m->pixels[(size_t)(ty + i) * (size_t)m->width + (size_t)(tx + k)] = as_format(*from++, s->format);
    }
    changed_rows(s, level, m, ty, ty + h);
}
void glCopyTexImage2D(GLenum target, GLint level, GLenum format, GLint x, GLint y, GLsizei w, GLsizei h, GLint border) {
    begin();
    if (!pixel_bytes(format, GL_UNSIGNED_BYTE)) FAULT(GL_INVALID_ENUM);
    GLenum before = gl.error;
    gl.error = GL_NO_ERROR;
    glTexImage2D(target, level, (GLint)format, w, h, border, format, GL_UNSIGNED_BYTE, NULL);
    if (gl.error == GL_NO_ERROR) glCopyTexSubImage2D(target, level, 0, 0, x, y, w, h);
    if (before) gl.error = before;
}

/* ---- Shaders and programs ---- */

static Program *shader_of(GLuint name, int is_shader) {
    Program *p = table_get(&gl.programs, name);
    if (p && p->is_shader == is_shader) return p;
    gl_fault(p ? GL_INVALID_OPERATION : GL_INVALID_VALUE);
    return NULL;
}
GLuint glCreateShader(GLenum type) {
    begin();
    if (type != GL_VERTEX_SHADER && type != GL_FRAGMENT_SHADER) { gl_fault(GL_INVALID_ENUM); return 0; }
    GLuint name = table_add(&gl.programs, sizeof(Program));
    Program *p = table_get(&gl.programs, name);
    if (p) { p->is_shader = 1; p->is_fragment = type == GL_FRAGMENT_SHADER; }
    return name;
}
GLuint glCreateProgram(void) { begin(); return table_add(&gl.programs, sizeof(Program)); }
static void unlink_program(Program *p) {
    host_forget_program(p);
    free(p->vertex.code);
    free(p->fragment.code);
    free(p->uniforms);
    free(p->attributes);
    free(p->values);
    free(p->place);
    shade_free(p->run[0]);
    shade_free(p->run[1]);
    memset(&p->vertex, 0, sizeof p->vertex);
    memset(&p->fragment, 0, sizeof p->fragment);
    p->uniforms = p->attributes = NULL;
    p->values = NULL;
    p->place = NULL;
    p->run[0] = p->run[1] = NULL;
    p->uniform_count = p->attribute_count = p->sampler_count = p->varying_count = p->numbers = p->linked = 0;
}
static void drop_shader(GLuint name) {
    Program *p = table_get(&gl.programs, name);
    if (!p || !p->deleted || p->attached) return;
    free(p->source);
    glsl_free(p->code);
    free(p);
    gl.programs.all[name] = NULL;
}
void glDeleteShader(GLuint name) {
    begin();
    Program *p = name ? shader_of(name, 1) : NULL;
    if (!p) return;
    p->deleted = 1;
    drop_shader(name);
}
static void drop_program(GLuint name) {
    Program *p = table_get(&gl.programs, name);
    if (!p || !p->deleted || gl.program == name) return;
    for (int i = 0; i < 2; i++) {
        Program *s = table_get(&gl.programs, p->shader[i]);
        if (s) { s->attached--; drop_shader(p->shader[i]); }
    }
    unlink_program(p);
    for (int i = 0; i < p->wanted_count; i++) free(p->wanted[i].name);
    free(p->wanted);
    free(p->log);
    free(p);
    gl.programs.all[name] = NULL;
}
void glDeleteProgram(GLuint name) {
    begin();
    Program *p = name ? shader_of(name, 0) : NULL;
    if (!p) return;
    p->deleted = 1;
    drop_program(name);
}
GLboolean glIsShader(GLuint name) { begin(); Program *p = table_get(&gl.programs, name); return p && p->is_shader; }
GLboolean glIsProgram(GLuint name) { begin(); Program *p = table_get(&gl.programs, name); return p && !p->is_shader; }
void glShaderSource(GLuint name, GLsizei count, const GLchar *const *strings, const GLint *lengths) {
    begin();
    Program *p = shader_of(name, 1);
    if (!p) return;
    if (count < 0) FAULT(GL_INVALID_VALUE);
    size_t size = 1;
    #define LENGTH(i) (lengths && lengths[i] >= 0 ? (size_t)lengths[i] : strlen(strings[i]))
    for (GLsizei i = 0; i < count; i++) size += LENGTH(i);
    char *all = malloc(size), *to = all;
    if (!all) FAULT(GL_OUT_OF_MEMORY);
    for (GLsizei i = 0; i < count; i++) { size_t n = LENGTH(i); memcpy(to, strings[i], n); to += n; }
    #undef LENGTH
    *to = 0;
    free(p->source);
    p->source = all;
}
void glCompileShader(GLuint name) {
    begin();
    Program *p = shader_of(name, 1);
    if (!p) return;
    glsl_free(p->code);
    p->code = glsl_compile(p->source ? p->source : "", p->is_fragment);
    if (!p->code) gl_fault(GL_OUT_OF_MEMORY);
}
void glReleaseShaderCompiler(void) { begin(); }
void glShaderBinary(GLsizei n, const GLuint *s, GLenum f, const void *b, GLsizei l) {
    (void)n; (void)s; (void)f; (void)b; (void)l;
    begin();
    gl_fault(GL_INVALID_ENUM);
}
void glAttachShader(GLuint program, GLuint shader) {
    begin();
    Program *p = shader_of(program, 0), *s = shader_of(shader, 1);
    if (!p || !s) return;
    if (p->shader[s->is_fragment]) FAULT(GL_INVALID_OPERATION);
    p->shader[s->is_fragment] = shader;
    s->attached++;
}
void glDetachShader(GLuint program, GLuint shader) {
    begin();
    Program *p = shader_of(program, 0), *s = shader_of(shader, 1);
    if (!p || !s) return;
    if (p->shader[s->is_fragment] != shader) FAULT(GL_INVALID_OPERATION);
    p->shader[s->is_fragment] = 0;
    s->attached--;
    drop_shader(shader);
}
void glBindAttribLocation(GLuint program, GLuint index, const GLchar *name) {
    begin();
    Program *p = shader_of(program, 0);
    if (!p) return;
    if (index >= MOST_ATTRIBS) FAULT(GL_INVALID_VALUE);
    if (!strncmp(name, "gl_", 3)) FAULT(GL_INVALID_OPERATION);
    for (int i = 0; i < p->wanted_count; i++) if (!strcmp(p->wanted[i].name, name)) { p->wanted[i].index = index; return; }
    void *new = realloc(p->wanted, (size_t)(p->wanted_count + 1) * sizeof *p->wanted);
    if (!new) FAULT(GL_OUT_OF_MEMORY);
    p->wanted = new;
    p->wanted[p->wanted_count].name = strdup(name);
    p->wanted[p->wanted_count++].index = index;
}

static int link_fails(Program *p, const char *format, const char *name) {
    char text[300];
    snprintf(text, sizeof text, format, name);
    p->log = strdup(text);
    return 0;
}

/* Numbers of a shader's uniforms and textures become those of the program. */
static int joined(Program *p, Glsl *to, const Glsl *from) {
    int *place = malloc((size_t)(from->uniform_numbers + 1) * sizeof(int)), sampler[MOST_SAMPLERS];
    *to = *from;
    to->log = NULL;
    to->uniforms = to->attributes = to->varyings = NULL;
    to->code = malloc((size_t)(from->count + 1) * sizeof(Ins));
    if (!place || !to->code) { free(place); return link_fails(p, "ERROR: out of memory%s\n", ""); }
    if (from->count) memcpy(to->code, from->code, (size_t)from->count * sizeof(Ins));
    for (int i = 0; i <= from->uniform_numbers; i++) place[i] = 0;
    for (int i = 0; i < from->uniform_count; i++) {
        const GlslVar *v = &from->uniforms[i];
        int found = -1;
        for (int k = 0; k < p->uniform_count; k++) if (!strcmp(p->uniforms[k].name, v->name)) found = k;
        if (found >= 0 && (p->uniforms[found].type != v->type || p->uniforms[found].count != v->count)) {
            free(place);
            return link_fails(p, "ERROR: the uniform %s has two types\n", v->name);
        }
        if (found < 0) {
            /* All of them are kept here, because arrays of structs must stay together. */
            void *new = realloc(p->uniforms, (size_t)(p->uniform_count + 1) * sizeof(GlslVar));
            if (!new) { free(place); return link_fails(p, "ERROR: out of memory%s\n", ""); }
            p->uniforms = new;
            found = p->uniform_count++;
            p->uniforms[found] = *v;
            p->uniforms[found].at = p->numbers + v->at;
        }
        p->uniforms[found].used |= v->used;
        for (int k = 0; k < v->size * v->count; k++) place[v->at + k] = p->uniforms[found].at + k;
    }
    p->numbers += from->uniform_numbers;
    for (int i = 0; i < from->sampler_count; i++) {
        int uniform = place[from->samplers[i].uniform], k = 0;
        while (k < p->sampler_count && p->samplers[k].uniform != uniform) k++;
        if (k == MOST_SAMPLERS) { free(place); return link_fails(p, "ERROR: too many textures%s\n", ""); }
        if (k == p->sampler_count) {
            p->samplers[k].uniform = uniform;
            p->samplers[k].cube = from->samplers[i].cube;
            p->sampler_count++;
        }
        sampler[i] = k;
    }
    #define MOVE(x) if (KIND_OF(x) == IN_UNIFORM) (x) = IN_UNIFORM | (uint32_t)place[INDEX_OF(x)]
    for (int i = 0; i < to->count; i++) {
        Ins *q = &to->code[i];
        MOVE(q->a);
        if (q->op >= OP_TEX && q->op <= OP_TEXL) q->b = (uint32_t)sampler[q->b];
        else MOVE(q->b);
        if (q->op != OP_LOADX && q->op != OP_STOREX) MOVE(q->c);
    }
    #undef MOVE
    free(place);
    return 1;
}

static int columns(const GlslVar *v) { return v->type >= GL_FLOAT_MAT2 && v->type <= GL_FLOAT_MAT4 ? (int)(v->type - GL_FLOAT_MAT2) + 2 : 1; }

static int linked(Program *p) {
    const Program *s[2] = { table_get(&gl.programs, p->shader[0]), table_get(&gl.programs, p->shader[1]) };
    for (int i = 0; i < 2; i++) {
        if (!s[i] || !s[i]->code || !s[i]->code->fine) return link_fails(p, "ERROR: a %s shader that was compiled is missing\n", i ? "fragment" : "vertex");
    }
    const Glsl *v = s[0]->code, *f = s[1]->code;
    if (!joined(p, &p->vertex, v) || !joined(p, &p->fragment, f)) return 0;
    if (p->numbers > MOST_UNIFORMS) return link_fails(p, "ERROR: too many uniforms%s\n", "");
    p->vertex.uniform_numbers = p->fragment.uniform_numbers = p->numbers;
    /* The fragment shader decides which varyings there are. */
    p->varying_count = f->varying_numbers;
    for (int i = 0; i < f->varying_count; i++) {
        const GlslVar *a = &f->varyings[i], *b = NULL;
        for (int k = 0; k < v->varying_count; k++) if (!strcmp(v->varyings[k].name, a->name)) b = &v->varyings[k];
        if (!b && a->used) return link_fails(p, "ERROR: the vertex shader has no varying %s\n", a->name);
        if (b && (b->type != a->type || b->count != a->count)) return link_fails(p, "ERROR: the varying %s has two types\n", a->name);
        for (int k = 0; k < a->size * a->count; k++) p->varyings[a->at + k] = (uint16_t)(b ? b->at + k : 0);
    }
    /* Places for the attributes: first those that the program has chosen. */
    uint32_t taken = 0;
    p->attributes = malloc((size_t)(v->attribute_count + 1) * sizeof(GlslVar));
    p->place = malloc((size_t)(v->attribute_count + 1) * sizeof(int));
    if (!p->attributes || !p->place) return link_fails(p, "ERROR: out of memory%s\n", "");
    for (int round = 0; round < 2; round++) for (int i = 0; i < v->attribute_count; i++) {
        const GlslVar *a = &v->attributes[i];
        int wanted = -1, n = columns(a);
        for (int k = 0; k < p->wanted_count; k++) if (!strcmp(p->wanted[k].name, a->name)) wanted = (int)p->wanted[k].index;
        if ((wanted < 0) != round || !a->used) continue;
        if (round) {
            uint32_t need = (1u << n) - 1;
            for (wanted = 0; wanted + n <= MOST_ATTRIBS && (taken & need << wanted); wanted++) {}
        }
        if (wanted + n > MOST_ATTRIBS) return link_fails(p, "ERROR: no place for the attribute %s\n", a->name);
        taken |= ((1u << n) - 1) << wanted;
        p->attributes[p->attribute_count] = *a;
        p->place[p->attribute_count++] = wanted;
        int rows = a->size / n;
        for (int k = 0; k < a->size; k++) p->slots[a->at + k] = (uint8_t)((wanted + k / rows) * 4 + k % rows);
    }
    /* Only what is used is shown, but its numbers stay where they are. */
    int count = 0;
    for (int i = 0; i < p->uniform_count; i++) if (p->uniforms[i].used) p->uniforms[count++] = p->uniforms[i];
    p->uniform_count = count;
    p->values = calloc((size_t)p->numbers + 1, 4);
    p->run[0] = shade_make(&p->vertex);
    p->run[1] = shade_make(&p->fragment);
    if (!p->values || !p->run[0] || !p->run[1]) return link_fails(p, "ERROR: out of memory%s\n", "");
    p->log = strdup("");
    return 1;
}
void glLinkProgram(GLuint name) {
    begin();
    Program *p = shader_of(name, 0);
    if (!p) return;
    unlink_program(p);
    free(p->log);
    p->log = NULL;
    memset(p->slots, 0, sizeof p->slots);
    int fine = linked(p);
    /* The constants belong to the shaders, which may go before the program. */
    float *constants[2] = { p->vertex.consts, p->fragment.consts };
    Glsl *codes[2] = { &p->vertex, &p->fragment };
    size_t size[2] = { (size_t)p->vertex.const_count, (size_t)p->fragment.const_count };
    for (int i = 0; i < 2 && codes[i]->code; i++) {
        codes[i]->code = realloc(codes[i]->code, ((size_t)codes[i]->count + 1) * sizeof(Ins) + size[i] * 4);
        if (!codes[i]->code) { fine = 0; break; }
        codes[i]->consts = (float *)(codes[i]->code + codes[i]->count + 1);
        if (size[i]) memcpy(codes[i]->consts, constants[i], size[i] * 4);
    }
    p->linked = fine;
}
void glUseProgram(GLuint name) {
    begin();
    Program *p = name ? shader_of(name, 0) : NULL;
    if (name && !p) return;
    if (p && !p->linked) FAULT(GL_INVALID_OPERATION);
    GLuint old = gl.program;
    gl.program = name;
    drop_program(old);
}
void glValidateProgram(GLuint name) { begin(); shader_of(name, 0); }

static void copy_text(const char *from, GLsizei room, GLsizei *length, GLchar *to) {
    GLsizei n = from ? (GLsizei)strlen(from) : 0;
    if (n > room - 1) n = room - 1;
    if (n < 0) n = 0;
    if (room > 0 && to) { if (n) memcpy(to, from, (size_t)n); to[n] = 0; }
    if (length) *length = n;
}
static GLint text_size(const char *s) { return s && *s ? (GLint)strlen(s) + 1 : 0; }
void glGetShaderiv(GLuint name, GLenum p, GLint *out) {
    begin();
    const Program *s = shader_of(name, 1);
    if (!s) return;
    switch (p) {
    case GL_SHADER_TYPE: *out = s->is_fragment ? GL_FRAGMENT_SHADER : GL_VERTEX_SHADER; break;
    case GL_DELETE_STATUS: *out = s->deleted; break;
    case GL_COMPILE_STATUS: *out = s->code && s->code->fine; break;
    case GL_INFO_LOG_LENGTH: *out = s->code ? text_size(s->code->log) : 0; break;
    case GL_SHADER_SOURCE_LENGTH: *out = text_size(s->source); break;
    default: FAULT(GL_INVALID_ENUM);
    }
}
void glGetShaderInfoLog(GLuint name, GLsizei room, GLsizei *length, GLchar *to) {
    begin();
    const Program *s = shader_of(name, 1);
    if (s) copy_text(s->code ? s->code->log : "", room, length, to);
}
void glGetShaderSource(GLuint name, GLsizei room, GLsizei *length, GLchar *to) {
    begin();
    const Program *s = shader_of(name, 1);
    if (s) copy_text(s->source, room, length, to);
}
void glGetShaderPrecisionFormat(GLenum shader, GLenum precision, GLint *range, GLint *bits) {
    begin();
    if (shader != GL_VERTEX_SHADER && shader != GL_FRAGMENT_SHADER) FAULT(GL_INVALID_ENUM);
    if (precision < GL_LOW_FLOAT || precision > GL_HIGH_INT) FAULT(GL_INVALID_ENUM);
    int is_float = precision <= GL_HIGH_FLOAT;
    range[0] = range[1] = is_float ? 127 : 24;
    *bits = is_float ? 23 : 0;
}
static GLint longest(const GlslVar *all, int count) {
    size_t most = 0;
    for (int i = 0; i < count; i++) if (strlen(all[i].name) + 4 > most) most = strlen(all[i].name) + 4;
    return (GLint)most;
}
void glGetProgramiv(GLuint name, GLenum q, GLint *out) {
    begin();
    const Program *p = shader_of(name, 0);
    if (!p) return;
    switch (q) {
    case GL_DELETE_STATUS: *out = p->deleted; break;
    case GL_LINK_STATUS: case GL_VALIDATE_STATUS: *out = p->linked; break;
    case GL_INFO_LOG_LENGTH: *out = text_size(p->log); break;
    case GL_ATTACHED_SHADERS: *out = (p->shader[0] != 0) + (p->shader[1] != 0); break;
    case GL_ACTIVE_ATTRIBUTES: *out = p->attribute_count; break;
    case GL_ACTIVE_ATTRIBUTE_MAX_LENGTH: *out = longest(p->attributes, p->attribute_count); break;
    case GL_ACTIVE_UNIFORMS: *out = p->uniform_count; break;
    case GL_ACTIVE_UNIFORM_MAX_LENGTH: *out = longest(p->uniforms, p->uniform_count); break;
    default: FAULT(GL_INVALID_ENUM);
    }
}
void glGetProgramInfoLog(GLuint name, GLsizei room, GLsizei *length, GLchar *to) {
    begin();
    const Program *p = shader_of(name, 0);
    if (p) copy_text(p->log, room, length, to);
}
void glGetAttachedShaders(GLuint name, GLsizei room, GLsizei *count, GLuint *out) {
    begin();
    const Program *p = shader_of(name, 0);
    GLsizei n = 0;
    if (!p) return;
    for (int i = 0; i < 2; i++) if (p->shader[i] && n < room) out[n++] = p->shader[i];
    if (count) *count = n;
}
static void show_var(const GlslVar *all, int count, GLuint i, GLsizei room, GLsizei *length, GLint *size, GLenum *type, GLchar *name) {
    if (i >= (GLuint)count) FAULT(GL_INVALID_VALUE);
    char full[140];
    snprintf(full, sizeof full, "%s%s", all[i].name, all[i].is_array ? "[0]" : "");
    copy_text(full, room, length, name);
    if (size) *size = all[i].count;
    if (type) *type = all[i].type;
}
void glGetActiveUniform(GLuint n, GLuint i, GLsizei room, GLsizei *length, GLint *size, GLenum *type, GLchar *name) {
    begin();
    const Program *p = shader_of(n, 0);
    if (p) show_var(p->uniforms, p->uniform_count, i, room, length, size, type, name);
}
void glGetActiveAttrib(GLuint n, GLuint i, GLsizei room, GLsizei *length, GLint *size, GLenum *type, GLchar *name) {
    begin();
    const Program *p = shader_of(n, 0);
    if (p) show_var(p->attributes, p->attribute_count, i, room, length, size, type, name);
}
GLint glGetAttribLocation(GLuint n, const GLchar *name) {
    begin();
    const Program *p = shader_of(n, 0);
    if (p && !p->linked) gl_fault(GL_INVALID_OPERATION);
    for (int i = 0; p && i < p->attribute_count; i++) if (!strcmp(p->attributes[i].name, name)) return p->place[i];
    return -1;
}
/* A location is the first number of the uniform, or of one element of an array. */
GLint glGetUniformLocation(GLuint n, const GLchar *name) {
    begin();
    const Program *p = shader_of(n, 0);
    if (p && !p->linked) gl_fault(GL_INVALID_OPERATION);
    size_t size = strlen(name);
    long index = 0;
    if (size && name[size - 1] == ']') {
        const char *open = strrchr(name, '[');
        if (!open) return -1;
        index = strtol(open + 1, NULL, 10);
        size = (size_t)(open - name);
    }
    for (int i = 0; p && i < p->uniform_count; i++) {
        const GlslVar *v = &p->uniforms[i];
        if (strlen(v->name) != size || memcmp(v->name, name, size)) continue;
        if (index < 0 || index >= v->count || (name[size] && !v->is_array)) return -1;
        return v->at + (GLint)index * v->size;
    }
    return -1;
}
static const GlslVar *uniform_at(const Program *p, GLint location) {
    for (int i = 0; p && i < p->uniform_count; i++) {
        const GlslVar *v = &p->uniforms[i];
        if (location >= v->at && location < v->at + v->size * v->count && (location - v->at) % v->size == 0) return v;
    }
    return NULL;
}
static int base_type(GLenum type) {
    if (type == GL_FLOAT || (type >= GL_FLOAT_VEC2 && type <= GL_FLOAT_VEC4)) return 'f';
    if (type == GL_INT || (type >= GL_INT_VEC2 && type <= GL_INT_VEC4)) return 'i';
    if (type >= GL_BOOL && type <= GL_BOOL_VEC4) return 'b';
    return type == GL_SAMPLER_2D || type == GL_SAMPLER_CUBE ? 's' : 'm';
}
static void uniform(GLint location, GLsizei count, int size, int kind, const void *from) {
    begin();
    Program *p = table_get(&gl.programs, gl.program);
    if (!p) FAULT(GL_INVALID_OPERATION);
    if (location == -1) return;
    if (count < 0) FAULT(GL_INVALID_VALUE);
    const GlslVar *v = uniform_at(p, location);
    if (!v || v->size != size || (count > 1 && !v->is_array)) FAULT(GL_INVALID_OPERATION);
    int is = base_type(v->type);
    if (!(is == kind || is == 'b' || (is == 's' && kind == 'i')) || (kind == 'm') != (is == 'm')) FAULT(GL_INVALID_OPERATION);
    int room = v->at + v->size * v->count - location, n = count * size;
    if (n > room) n = room;
    for (int i = 0; i < n; i++) {
        float x = kind == 'i' ? (float)((const GLint *)from)[i] : ((const GLfloat *)from)[i];
        if (is == 's' && !(x >= 0 && x < MOST_SAMPLERS)) FAULT(GL_INVALID_VALUE);
        p->values[location + i] = is == 'b' ? x != 0 : x;
    }
}
#define UNIFORMS(letter, type) \
void glUniform1##letter(GLint l, type x) { uniform(l, 1, 1, #letter[0], &x); } \
void glUniform2##letter(GLint l, type x, type y) { const type v[] = { x, y }; uniform(l, 1, 2, #letter[0], v); } \
void glUniform3##letter(GLint l, type x, type y, type z) { const type v[] = { x, y, z }; uniform(l, 1, 3, #letter[0], v); } \
void glUniform4##letter(GLint l, type x, type y, type z, type w) { const type v[] = { x, y, z, w }; uniform(l, 1, 4, #letter[0], v); } \
void glUniform1##letter##v(GLint l, GLsizei n, const type *v) { uniform(l, n, 1, #letter[0], v); } \
void glUniform2##letter##v(GLint l, GLsizei n, const type *v) { uniform(l, n, 2, #letter[0], v); } \
void glUniform3##letter##v(GLint l, GLsizei n, const type *v) { uniform(l, n, 3, #letter[0], v); } \
void glUniform4##letter##v(GLint l, GLsizei n, const type *v) { uniform(l, n, 4, #letter[0], v); }
UNIFORMS(f, GLfloat)
UNIFORMS(i, GLint)
static void matrix(GLint l, GLsizei n, GLboolean t, int size, const GLfloat *v) {
    begin();
    if (t) FAULT(GL_INVALID_VALUE);
    uniform(l, n, size, 'm', v);
}
void glUniformMatrix2fv(GLint l, GLsizei n, GLboolean t, const GLfloat *v) { matrix(l, n, t, 4, v); }
void glUniformMatrix3fv(GLint l, GLsizei n, GLboolean t, const GLfloat *v) { matrix(l, n, t, 9, v); }
void glUniformMatrix4fv(GLint l, GLsizei n, GLboolean t, const GLfloat *v) { matrix(l, n, t, 16, v); }
void glGetUniformfv(GLuint name, GLint l, GLfloat *out) {
    begin();
    const Program *p = shader_of(name, 0);
    const GlslVar *v = uniform_at(p, l);
    if (!p) return;
    if (!v) FAULT(GL_INVALID_OPERATION);
    memcpy(out, p->values + l, (size_t)v->size * 4);
}
void glGetUniformiv(GLuint name, GLint l, GLint *out) {
    begin();
    const Program *p = shader_of(name, 0);
    const GlslVar *v = uniform_at(p, l);
    if (!p) return;
    if (!v) FAULT(GL_INVALID_OPERATION);
    for (int i = 0; i < v->size; i++) out[i] = (GLint)lrintf(p->values[l + i]);
}

/* ---- Drawing ---- */

static void draw(const Drawing *d) {
    Target t;
    Program *p = table_get(&gl.programs, gl.program);
    if (!p || !p->linked || !d->count || !gl_target(&t) || !gl.viewport[2] || !gl.viewport[3]) return;
    if (gl.culls && gl.cull == GL_FRONT_AND_BACK && d->mode >= GL_TRIANGLES) return;
    if (host_draw(p, &t, d)) return;
    raster_draw(p, &t, d);
}
void glDrawArrays(GLenum mode, GLint first, GLsizei count) {
    begin();
    if (mode > GL_TRIANGLE_FAN) FAULT(GL_INVALID_ENUM);
    if (count < 0 || first < 0) FAULT(GL_INVALID_VALUE);
    draw(&(Drawing){ .mode = mode, .first = first, .count = count });
}
void glDrawElements(GLenum mode, GLsizei count, GLenum type, const void *indices) {
    begin();
    int size = type == GL_UNSIGNED_BYTE ? 1 : type == GL_UNSIGNED_SHORT ? 2 : type == GL_UNSIGNED_INT ? 4 : 0;
    if (mode > GL_TRIANGLE_FAN || !size) FAULT(GL_INVALID_ENUM);
    if (count < 0) FAULT(GL_INVALID_VALUE);
    const Buffer *b = table_get(&gl.buffers, *index_buffer());
    if (b) {
        size_t at = (size_t)indices;
        if (at > b->size || (size_t)count * (size_t)size > b->size - at) return;
        indices = b->data + at;
    }
    if (!indices) return;
    draw(&(Drawing){ .mode = mode, .count = count, .type = type, .indices = indices });
}

/* ---- Questions ---- */

const GLubyte *glGetString(GLenum name) {
    begin();
    switch (name) {
    case GL_VENDOR: return (const GLubyte *)"Hollow Star OS";
    case GL_RENDERER: return (const GLubyte *)(gl.host == 1 ? "Delta GLES 2 (graphics processor of the Mac)" : "Delta GLES 2 (processor)");
    case GL_VERSION: return (const GLubyte *)"OpenGL ES 2.0 Delta";
    case GL_SHADING_LANGUAGE_VERSION: return (const GLubyte *)"OpenGL ES GLSL ES 1.00 Delta";
    case GL_EXTENSIONS:
        return (const GLubyte *)"GL_OES_element_index_uint GL_OES_texture_npot GL_OES_standard_derivatives GL_OES_depth_texture "
            "GL_OES_packed_depth_stencil GL_OES_depth24 GL_OES_depth32 GL_OES_rgb8_rgba8 GL_OES_vertex_array_object "
            "GL_EXT_blend_minmax GL_EXT_texture_format_BGRA8888 GL_EXT_read_format_bgra GL_EXT_shader_texture_lod";
    default: gl_fault(GL_INVALID_ENUM); return NULL;
    }
}

/* All values as double, which holds every number exactly. Returns how many, 0 if it is not known.
 * `parts`: 1 becomes the largest whole number. */
static int question(GLenum p, double v[4], int *parts) {
    *parts = 0;
    #define ONE_VALUE(x) v[0] = (double)(x); return 1
    #define VALUES(from, n) for (int i = 0; i < (n); i++) v[i] = (double)(from)[i]; return n
    Target t;
    const Stencil *s = &gl.stencil[(p >= GL_STENCIL_BACK_FUNC && p <= GL_STENCIL_BACK_PASS_DEPTH_PASS)
                                   || (p >= GL_STENCIL_BACK_REF && p <= GL_STENCIL_BACK_WRITEMASK)];
    switch (p) {
    case GL_BLEND: case GL_CULL_FACE: case GL_DEPTH_TEST: case GL_STENCIL_TEST: case GL_SCISSOR_TEST:
    case GL_POLYGON_OFFSET_FILL: case GL_DITHER: case GL_SAMPLE_ALPHA_TO_COVERAGE: case GL_SAMPLE_COVERAGE:
        ONE_VALUE(*state_of(p));
    case GL_ACTIVE_TEXTURE: ONE_VALUE(GL_TEXTURE0 + gl.unit);
    case GL_ARRAY_BUFFER_BINDING: ONE_VALUE(gl.buffer);
    case GL_ELEMENT_ARRAY_BUFFER_BINDING: ONE_VALUE(*index_buffer());
    case GL_TEXTURE_BINDING_2D: ONE_VALUE(gl.bound[gl.unit][0]);
    case GL_TEXTURE_BINDING_CUBE_MAP: ONE_VALUE(gl.bound[gl.unit][1]);
    case GL_FRAMEBUFFER_BINDING: ONE_VALUE(gl.framebuffer);
    case GL_RENDERBUFFER_BINDING: ONE_VALUE(gl.renderbuffer);
    case GL_VERTEX_ARRAY_BINDING_OES: ONE_VALUE(gl.array);
    case GL_CURRENT_PROGRAM: ONE_VALUE(gl.program);
    case GL_BLEND_SRC_RGB: ONE_VALUE(gl.blend[0]);
    case GL_BLEND_DST_RGB: ONE_VALUE(gl.blend[1]);
    case GL_BLEND_SRC_ALPHA: ONE_VALUE(gl.blend[2]);
    case GL_BLEND_DST_ALPHA: ONE_VALUE(gl.blend[3]);
    case GL_BLEND_EQUATION_RGB: ONE_VALUE(gl.equation[0]);
    case GL_BLEND_EQUATION_ALPHA: ONE_VALUE(gl.equation[1]);
    case GL_BLEND_COLOR: *parts = 1; VALUES(gl.blend_color, 4);
    case GL_COLOR_CLEAR_VALUE: *parts = 1; VALUES(gl.clear, 4);
    case GL_COLOR_WRITEMASK: VALUES(gl.color_mask, 4);
    case GL_DEPTH_CLEAR_VALUE: *parts = 1; ONE_VALUE(gl.clear_depth);
    case GL_DEPTH_FUNC: ONE_VALUE(gl.depth_func);
    case GL_DEPTH_RANGE: *parts = 1; VALUES(gl.range, 2);
    case GL_DEPTH_WRITEMASK: ONE_VALUE(gl.depth_mask);
    case GL_CULL_FACE_MODE: ONE_VALUE(gl.cull);
    case GL_FRONT_FACE: ONE_VALUE(gl.front);
    case GL_LINE_WIDTH: ONE_VALUE(gl.line_width);
    case GL_POLYGON_OFFSET_FACTOR: ONE_VALUE(gl.offset[0]);
    case GL_POLYGON_OFFSET_UNITS: ONE_VALUE(gl.offset[1]);
    case GL_SAMPLE_COVERAGE_VALUE: *parts = 1; ONE_VALUE(gl.coverage);
    case GL_SAMPLE_COVERAGE_INVERT: ONE_VALUE(gl.coverage_inverts);
    case GL_SAMPLES: case GL_SAMPLE_BUFFERS: ONE_VALUE(0);
    case GL_VIEWPORT: VALUES(gl.viewport, 4);
    case GL_SCISSOR_BOX: VALUES(gl.scissor, 4);
    case GL_STENCIL_CLEAR_VALUE: ONE_VALUE(gl.clear_stencil);
    case GL_STENCIL_FUNC: case GL_STENCIL_BACK_FUNC: ONE_VALUE(s->func);
    case GL_STENCIL_REF: case GL_STENCIL_BACK_REF: ONE_VALUE(s->ref);
    case GL_STENCIL_VALUE_MASK: case GL_STENCIL_BACK_VALUE_MASK: ONE_VALUE((int32_t)s->read);
    case GL_STENCIL_WRITEMASK: case GL_STENCIL_BACK_WRITEMASK: ONE_VALUE((int32_t)s->write);
    case GL_STENCIL_FAIL: case GL_STENCIL_BACK_FAIL: ONE_VALUE(s->fail);
    case GL_STENCIL_PASS_DEPTH_FAIL: case GL_STENCIL_BACK_PASS_DEPTH_FAIL: ONE_VALUE(s->hidden);
    case GL_STENCIL_PASS_DEPTH_PASS: case GL_STENCIL_BACK_PASS_DEPTH_PASS: ONE_VALUE(s->pass);
    case GL_PACK_ALIGNMENT: ONE_VALUE(gl.pack);
    case GL_UNPACK_ALIGNMENT: ONE_VALUE(gl.unpack);
    case GL_GENERATE_MIPMAP_HINT: ONE_VALUE(gl.mipmap_hint);
    case GL_FRAGMENT_SHADER_DERIVATIVE_HINT_OES: ONE_VALUE(GL_DONT_CARE);
    case GL_MAX_TEXTURE_SIZE: case GL_MAX_CUBE_MAP_TEXTURE_SIZE: case GL_MAX_RENDERBUFFER_SIZE: ONE_VALUE(MOST_SIDE);
    case GL_MAX_VIEWPORT_DIMS: v[0] = v[1] = MOST_SIDE; return 2;
    case GL_ALIASED_POINT_SIZE_RANGE: v[0] = 1; v[1] = 511; return 2;
    case GL_ALIASED_LINE_WIDTH_RANGE: v[0] = v[1] = 1; if (gl.host != 1) v[1] = 16; return 2;
    case GL_MAX_VERTEX_ATTRIBS: ONE_VALUE(MOST_ATTRIBS);
    case GL_MAX_VERTEX_UNIFORM_VECTORS: case GL_MAX_FRAGMENT_UNIFORM_VECTORS: ONE_VALUE(MOST_UNIFORMS / 8);
    case GL_MAX_VARYING_VECTORS: ONE_VALUE(MOST_VARYINGS / 4);
    case GL_MAX_COMBINED_TEXTURE_IMAGE_UNITS: case GL_MAX_TEXTURE_IMAGE_UNITS: case GL_MAX_VERTEX_TEXTURE_IMAGE_UNITS:
        ONE_VALUE(MOST_SAMPLERS);
    case GL_SUBPIXEL_BITS: ONE_VALUE(8);
    case GL_RED_BITS: case GL_GREEN_BITS: case GL_BLUE_BITS: case GL_ALPHA_BITS: case GL_DEPTH_BITS: case GL_STENCIL_BITS:
        if (!gl_target(&t)) { ONE_VALUE(0); }
        if (p == GL_DEPTH_BITS) { ONE_VALUE(t.deep ? 24 : 0); }
        if (p == GL_STENCIL_BITS) { ONE_VALUE(t.marks ? 8 : 0); }
        ONE_VALUE(t.picture && (p != GL_ALPHA_BITS || t.color->has_alpha) ? 8 : 0);
    case GL_SHADER_COMPILER: ONE_VALUE(1);
    case GL_NUM_SHADER_BINARY_FORMATS: case GL_NUM_COMPRESSED_TEXTURE_FORMATS: ONE_VALUE(0);
    case GL_COMPRESSED_TEXTURE_FORMATS: case GL_SHADER_BINARY_FORMATS: return -1;
    case GL_IMPLEMENTATION_COLOR_READ_FORMAT: ONE_VALUE(GL_BGRA_EXT);
    case GL_IMPLEMENTATION_COLOR_READ_TYPE: ONE_VALUE(GL_UNSIGNED_BYTE);
    default: gl_fault(GL_INVALID_ENUM); return 0;
    }
    #undef ONE_VALUE
    #undef VALUES
}
void glGetIntegerv(GLenum p, GLint *out) {
    begin();
    double v[4];
    int parts, n = question(p, v, &parts);
    for (int i = 0; i < n; i++) out[i] = (GLint)(parts ? v[i] * 2147483647.0 : v[i] + (v[i] < 0 ? -0.5 : 0.5));
}
void glGetFloatv(GLenum p, GLfloat *out) {
    begin();
    double v[4];
    int parts, n = question(p, v, &parts);
    for (int i = 0; i < n; i++) out[i] = (GLfloat)v[i];
}
void glGetBooleanv(GLenum p, GLboolean *out) {
    begin();
    double v[4];
    int parts, n = question(p, v, &parts);
    for (int i = 0; i < n; i++) out[i] = v[i] != 0;
}

/* ---- For the window ---- */

void delta_gl2_reset(void) {
    if (!begun) return;
    delta_gl2_finish();
    gl.program = 0;
    for (GLuint i = 1; i < gl.programs.room; i++) if (glIsProgram(i)) glDeleteProgram(i);
    for (GLuint i = 1; i < gl.programs.room; i++) if (glIsShader(i)) glDeleteShader(i);
    for (GLuint i = 1; i < gl.textures.room; i++) glDeleteTextures(1, &i);
    for (GLuint i = 1; i < gl.renderbuffers.room; i++) glDeleteRenderbuffers(1, &i);
    for (GLuint i = 1; i < gl.framebuffers.room; i++) glDeleteFramebuffers(1, &i);
    for (GLuint i = 1; i < gl.arrays.room; i++) glDeleteVertexArraysOES(1, &i);
    for (GLuint i = 1; i < gl.buffers.room; i++) glDeleteBuffers(1, &i);
    drop_surface(&gl.none[0]);
    drop_surface(&gl.none[1]);
    gl.window.image[0][0].pixels = NULL;
    drop_image(&gl.window.image[0][0]);
    host_end();
    Table *all[] = { &gl.programs, &gl.textures, &gl.renderbuffers, &gl.framebuffers, &gl.arrays, &gl.buffers };
    for (size_t i = 0; i < sizeof all / sizeof all[0]; i++) free(all[i]->all);
    memset(&gl, 0, sizeof gl);
    begun = 0;
}

void *delta_gl2_get_proc(const char *name) {
    #define P(function) { "gl" #function, (void (*)(void))gl##function },
    static const struct { const char *name; void (*function)(void); } all[] = {
    P(ActiveTexture) P(AttachShader) P(BindAttribLocation) P(BindBuffer) P(BindFramebuffer)
    P(BindRenderbuffer) P(BindTexture) P(BlendColor) P(BlendEquation) P(BlendEquationSeparate) P(BlendFunc)
    P(BlendFuncSeparate) P(BufferData) P(BufferSubData) P(CheckFramebufferStatus) P(Clear) P(ClearColor)
    P(ClearDepthf) P(ClearStencil) P(ColorMask) P(CompileShader) P(CompressedTexImage2D)
    P(CompressedTexSubImage2D) P(CopyTexImage2D) P(CopyTexSubImage2D) P(CreateProgram) P(CreateShader)
    P(CullFace) P(DeleteBuffers) P(DeleteFramebuffers) P(DeleteProgram) P(DeleteRenderbuffers)
    P(DeleteShader) P(DeleteTextures) P(DepthFunc) P(DepthMask) P(DepthRangef) P(DetachShader) P(Disable)
    P(DisableVertexAttribArray) P(DrawArrays) P(DrawElements) P(Enable) P(EnableVertexAttribArray) P(Finish)
    P(Flush) P(FramebufferRenderbuffer) P(FramebufferTexture2D) P(FrontFace) P(GenBuffers) P(GenerateMipmap)
    P(GenFramebuffers) P(GenRenderbuffers) P(GenTextures) P(GetActiveAttrib) P(GetActiveUniform)
    P(GetAttachedShaders) P(GetAttribLocation) P(GetBooleanv) P(GetBufferParameteriv) P(GetError)
    P(GetFloatv) P(GetFramebufferAttachmentParameteriv) P(GetIntegerv) P(GetProgramiv) P(GetProgramInfoLog)
    P(GetRenderbufferParameteriv) P(GetShaderiv) P(GetShaderInfoLog) P(GetShaderPrecisionFormat)
    P(GetShaderSource) P(GetString) P(GetTexParameterfv) P(GetTexParameteriv) P(GetUniformfv)
    P(GetUniformiv) P(GetUniformLocation) P(GetVertexAttribfv) P(GetVertexAttribiv)
    P(GetVertexAttribPointerv) P(Hint) P(IsBuffer) P(IsEnabled) P(IsFramebuffer) P(IsProgram)
    P(IsRenderbuffer) P(IsShader) P(IsTexture) P(LineWidth) P(LinkProgram) P(PixelStorei) P(PolygonOffset)
    P(ReadPixels) P(ReleaseShaderCompiler) P(RenderbufferStorage) P(SampleCoverage) P(Scissor)
    P(ShaderBinary) P(ShaderSource) P(StencilFunc) P(StencilFuncSeparate) P(StencilMask)
    P(StencilMaskSeparate) P(StencilOp) P(StencilOpSeparate) P(TexImage2D) P(TexParameterf)
    P(TexParameterfv) P(TexParameteri) P(TexParameteriv) P(TexSubImage2D) P(Uniform1f) P(Uniform1fv)
    P(Uniform2f) P(Uniform2fv) P(Uniform3f) P(Uniform3fv) P(Uniform4f) P(Uniform4fv) P(Uniform1i)
    P(Uniform1iv) P(Uniform2i) P(Uniform2iv) P(Uniform3i) P(Uniform3iv) P(Uniform4i) P(Uniform4iv)
    P(UniformMatrix2fv) P(UniformMatrix3fv) P(UniformMatrix4fv) P(UseProgram) P(ValidateProgram)
    P(VertexAttrib1f) P(VertexAttrib1fv) P(VertexAttrib2f) P(VertexAttrib2fv) P(VertexAttrib3f)
    P(VertexAttrib3fv) P(VertexAttrib4f) P(VertexAttrib4fv) P(VertexAttribPointer) P(Viewport)
    P(BindVertexArrayOES) P(DeleteVertexArraysOES) P(GenVertexArraysOES) P(IsVertexArrayOES)
    };
    #undef P
    for (size_t i = 0; i < sizeof all / sizeof all[0]; i++) {
        if (strcmp(all[i].name, name) == 0) return (void *)(uintptr_t)all[i].function;
    }
    return NULL;
}
