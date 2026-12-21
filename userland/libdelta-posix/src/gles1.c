/* Clean-room OpenGL ES 1.1 software rasterizer for Hollow Star OS (LGPL-2.1-or-later). */
#include <GLES/gl.h>
#include <GLES/glext.h>
#include <math.h>
#include <stdlib.h>
#include <string.h>

#define MAX_MV_STACK   32
#define MAX_PROJ_STACK 8
#define MAX_TEX_STACK  4
#define MAX_TEXTURES   1024
#define MAX_BUFFERS    4096
#define UNITS          3  /* textures at once */
#define LIGHTS         8
#define CLIP_PLANES    6

/* Commands of `host_3d` in userland/delta-abi/src/lib.rs, and places of the words of a drawing. */
enum {
    HOST_TARGET = 1, HOST_CLEAR, HOST_TEXTURE, HOST_TEXELS, HOST_DELETE_TEXTURE, HOST_BUFFER,
    HOST_BUFFER_DATA, HOST_DELETE_BUFFER, HOST_READ, HOST_DRAW, HOST_DRAW_MORE,
    HOST_HALF = 2 << 20,
    DRAW_WORDS = 80,
    /* What a drawing of HOST_DRAW_MORE has behind them (`host_3d::more`). */
    MORE_NORMAL = 80, MORE_SWITCHES = 95, MORE_VIEWED = 96, MORE_NORMALS = 112, MORE_MATERIAL = 121,
    MORE_SCENE = 138, MORE_NORMAL_NOW = 142, MORE_CLIPS = 145, MORE_STENCIL = 169, MORE_OFFSET = 176,
    MORE_POINT = 178, MORE_UNITS = 184, MORE_UNIT = 21, MORE_LIGHT_COUNT = 247, MORE_LIGHTS = 248,
    MORE_LIGHT = 24, MORE_WORDS = 440,
    /* Bits of `host_3d::FEATURES`. */
    HOST_MORE = 1
};
#define HOST_NONE   0xFFFFFFFFu
#define HOST_INLINE 0xFFFFFFFEu

typedef struct { float m[16]; } Mat4;

typedef struct {
    int used;
    int width, height;
    int wrap_s, wrap_t;
    GLenum min_filter, mag_filter; /* 0: not chosen */
    int alpha; /* the format has transparency */
    uint32_t *pixels; /* 0xAARRGGBB */
    /* What the other computer of host3d has: whether it exists there, and rows that changed. */
    int known, dirty_from, dirty_to;
    int known_mips;
} GlTex;

typedef struct {
    int used;
    uint8_t *data;
    size_t size;
    int known;
    size_t dirty_from, dirty_to;
} GlBuf;

typedef struct {
    int enabled;
    GLint size;
    GLenum type;
    GLsizei stride;
    const void *ptr;
    GLuint vbo;
} ArrayPtr;

/* Only numbers, because lerp_vert treats it as an array. */
typedef struct {
    float x, y, z, w;
    float u, v;
    float r, g, b, a;
    float eye_z;
    /* Only for drawings with more, see `now`. */
    float back[4];              /* the color of the other side */
    float u1, v1, u2, v2;
    float size;                 /* of a point */
    float clip[CLIP_PLANES];
} ClipVert;
#define PLAIN_NUMBERS 11
#define ALL_NUMBERS   (int)(sizeof(ClipVert) / sizeof(float))

/* A texture unit. */
typedef struct {
    int on;
    GLuint bound;
    GLenum mode;                /* of glTexEnv, and what GL_COMBINE does: */
    GLenum function[2];         /* for the color and for the transparency */
    GLenum from[2][3], what[2][3];
    float color[4], scale[2];
    int sprite;                 /* GL_COORD_REPLACE */
    Mat4 matrix[MAX_TEX_STACK];
    int top;
    ArrayPtr array;
    float s, t;                 /* without an array */
} Unit;

typedef struct {
    int on;
    /* In the order of `host_3d::more::LIGHTS`; places are seen from the eye. */
    float place[4], ambient[4], diffuse[4], specular[4], way[3], exponent, limit, fade[3];
    float cutoff;
} Light;

typedef struct {
    float ambient[4], diffuse[4], specular[4], emission[4], shininess;
} Material;

static struct {
    uint32_t *fb;
    float *zb;
    int fb_w, fb_h;
    int zb_cap;

    int vp_x, vp_y, vp_w, vp_h;
    int sc_x, sc_y, sc_w, sc_h;
    int scissor_on;

    float clear_r, clear_g, clear_b, clear_a;
    float clear_depth;
    float depth_near, depth_far;

    int depth_test, depth_mask;
    GLenum depth_func;
    int cull_face;
    GLenum cull_mode, front_face;
    int blend_on;
    GLenum blend_src, blend_dst;
    int alpha_test;
    GLenum alpha_func;
    float alpha_ref;
    int fog_on;
    GLenum fog_mode;
    float fog_start, fog_end, fog_density;
    float fog_color[4];
    int color_mask[4];
    int lighting_on, color_material, normalize, rescale, two_sides;
    Light lights[LIGHTS];
    Material material;
    float scene[4];             /* light that is everywhere */
    int clip_on[CLIP_PLANES];
    float clip[CLIP_PLANES][4];
    int stencil_on;
    GLenum stencil_func, stencil_fail, stencil_hidden, stencil_pass;
    uint32_t stencil_ref, stencil_read, stencil_write, clear_stencil;
    uint8_t *sb;                /* only when it is used, as large as the picture */
    int offset_on;
    float offset_factor, offset_units;
    int sprites;
    float point_size, point_min, point_max, point_fade[3];
    Unit units[UNITS];
    int active, client;         /* which of them glTexEnv and glTexCoordPointer mean */
    int unpack_alignment, unpack_row;
    GLenum error;

    float cur_r, cur_g, cur_b, cur_a;
    float cur_nx, cur_ny, cur_nz;

    GLenum matrix_mode;
    Mat4 mv[MAX_MV_STACK];
    int mv_top;
    Mat4 proj[MAX_PROJ_STACK];
    int proj_top;

    ArrayPtr va_pos, va_col, va_nrm;
    GLuint bound_vbo;
    GLuint bound_ebo;

    GlTex textures[MAX_TEXTURES];
    GlBuf buffers[MAX_BUFFERS];
    int initialized;

    /* Drawing by the computer of this virtual machine (libdelta::host3d): 0 not tried yet, 1 it
     * draws, -1 the processor draws. */
    int host;
    int host_w, host_h;   /* size of the picture there */
    int host_pixels;      /* what fits */
    int host_drawn;       /* something is there that `fb` does not have yet */
    uint32_t host_features;
} gl;

/* What the drawing that is being done needs. Most need only a texture and a color; `more` is
 * anything else. */
static struct {
    int more, lit, two_sides, stencil, clips, last_unit;
    const GlTex *tex[UNITS];
    uint32_t mix[UNITS][2];     /* see mix_of */
    float normals[9];           /* matrix for them */
} now;

extern int delta_host3d_open(uint32_t pixels);
extern void delta_host3d_close(void);
extern uint32_t delta_host3d_features(void);
extern uint32_t *delta_host3d_command(uint32_t kind, uint32_t words);
extern int delta_host3d_submit(void);
extern const uint32_t *delta_host3d_picture(uint32_t pixels);
extern void delta_host3d_before_present(void (*finish)(void));
static void host_begin(void);
static void host_lost(void);
static void host_clear(GLbitfield mask, uint32_t color, int x0, int y0, int x1, int y1);
static int host_draw(GLenum mode, GLsizei count, int base, const uint8_t *indices, GLenum type);

static void mat_ident(Mat4 *m) {
    memset(m->m, 0, sizeof(m->m));
    m->m[0] = m->m[5] = m->m[10] = m->m[15] = 1.0f;
}

static void gl_ensure_init(void) {
    if (gl.initialized) return;
    gl.initialized = 1;
    gl.clear_depth = 1.0f;
    gl.depth_near = 0.0f;
    gl.depth_far = 1.0f;
    gl.depth_mask = 1;
    gl.depth_func = GL_LESS;
    gl.cull_mode = GL_BACK;
    gl.front_face = GL_CCW;
    gl.blend_src = GL_ONE;
    gl.blend_dst = GL_ZERO;
    gl.alpha_func = GL_ALWAYS;
    gl.fog_mode = GL_EXP;
    gl.fog_end = 1.0f;
    gl.fog_density = 1.0f;
    gl.color_mask[0] = gl.color_mask[1] = gl.color_mask[2] = gl.color_mask[3] = 1;
    gl.cur_r = gl.cur_g = gl.cur_b = gl.cur_a = 1.0f;
    gl.cur_nz = 1.0f;
    gl.matrix_mode = GL_MODELVIEW;
    gl.unpack_alignment = 4;
    mat_ident(&gl.mv[0]);
    mat_ident(&gl.proj[0]);
    for (int i = 0; i < UNITS; i++) {
        Unit *u = &gl.units[i];
        u->mode = GL_MODULATE;
        u->scale[0] = u->scale[1] = 1.0f;
        mat_ident(&u->matrix[0]);
        for (int k = 0; k < 2; k++) {
            u->function[k] = GL_MODULATE;
            u->from[k][0] = GL_TEXTURE;
            u->from[k][1] = GL_PREVIOUS;
            u->from[k][2] = GL_CONSTANT;
            u->what[k][0] = u->what[k][1] = k ? GL_SRC_ALPHA : GL_SRC_COLOR;
            u->what[k][2] = GL_SRC_ALPHA;
        }
    }
    for (int i = 0; i < LIGHTS; i++) {
        Light *l = &gl.lights[i];
        l->place[2] = 1.0f;
        l->ambient[3] = l->diffuse[3] = l->specular[3] = 1.0f;
        if (i == 0) for (int k = 0; k < 3; k++) l->diffuse[k] = l->specular[k] = 1.0f;
        l->way[2] = -1.0f;
        l->cutoff = 180.0f;
        l->limit = -1.0f;
        l->fade[0] = 1.0f;
    }
    for (int k = 0; k < 4; k++) {
        gl.scene[k] = gl.material.ambient[k] = k == 3 ? 1.0f : 0.2f;
        gl.material.diffuse[k] = k == 3 ? 1.0f : 0.8f;
        gl.material.specular[k] = gl.material.emission[k] = k == 3 ? 1.0f : 0.0f;
    }
    gl.stencil_func = GL_ALWAYS;
    gl.stencil_fail = gl.stencil_hidden = gl.stencil_pass = GL_KEEP;
    gl.stencil_read = gl.stencil_write = 0xFF;
    gl.point_size = 1.0f;
    gl.point_max = 256.0f;
    gl.point_fade[0] = 1.0f;
}

void delta_gl_set_framebuffer(uint32_t *pixels, int width, int height) {
    gl_ensure_init();
    /* What was drawn belongs to the old memory. */
    if (gl.fb != pixels || gl.fb_w != width || gl.fb_h != height) delta_gl_finish();
    if (gl.fb_w != width || gl.fb_h != height) { free(gl.sb); gl.sb = NULL; }
    gl.fb = pixels;
    gl.fb_w = width;
    gl.fb_h = height;
    if (gl.vp_w == 0 || gl.vp_h == 0) {
        gl.vp_x = 0; gl.vp_y = 0; gl.vp_w = width; gl.vp_h = height;
    }
    int need = width * height;
    if (need > gl.zb_cap) {
        free(gl.zb);
        gl.zb = (float *)malloc((size_t)need * sizeof(float));
        gl.zb_cap = gl.zb ? need : 0;
    }
    host_begin();
}

void delta_gl_reset(void) {
    delta_gl_finish();
    if (gl.host == 1) delta_host3d_close();
    for (int i = 0; i < MAX_TEXTURES; i++) free(gl.textures[i].pixels);
    for (int i = 0; i < MAX_BUFFERS; i++) free(gl.buffers[i].data);
    free(gl.zb);
    free(gl.sb);
    memset(&gl, 0, sizeof gl);
}

/* Keeps the first error for glGetError. */
static void fault(GLenum error) {
    if (gl.error == GL_NO_ERROR) gl.error = error;
}

static Mat4 *cur_mat(void) {
    gl_ensure_init();
    if (gl.matrix_mode == GL_PROJECTION) return &gl.proj[gl.proj_top];
    if (gl.matrix_mode == GL_TEXTURE) {
        Unit *u = &gl.units[gl.active];
        return &u->matrix[u->top];
    }
    return &gl.mv[gl.mv_top];
}

static Mat4 mat_mul(const Mat4 *a, const Mat4 *b) {
    Mat4 r;
    for (int c = 0; c < 4; c++) {
        for (int row = 0; row < 4; row++) {
            r.m[c * 4 + row] =
                a->m[0 * 4 + row] * b->m[c * 4 + 0] +
                a->m[1 * 4 + row] * b->m[c * 4 + 1] +
                a->m[2 * 4 + row] * b->m[c * 4 + 2] +
                a->m[3 * 4 + row] * b->m[c * 4 + 3];
        }
    }
    return r;
}

/* Returns 0 if there is none. */
static int mat_inverse(const Mat4 *from, Mat4 *to) {
    float a[4][8];
    for (int row = 0; row < 4; row++) {
        for (int c = 0; c < 4; c++) {
            a[row][c] = from->m[c * 4 + row];
            a[row][c + 4] = row == c ? 1.0f : 0.0f;
        }
    }
    for (int c = 0; c < 4; c++) {
        int best = c;
        for (int row = c + 1; row < 4; row++) if (fabsf(a[row][c]) > fabsf(a[best][c])) best = row;
        if (a[best][c] == 0.0f) return 0;
        for (int k = 0; k < 8; k++) {
            float swap = a[c][k];
            a[c][k] = a[best][k];
            a[best][k] = swap;
        }
        float part = 1.0f / a[c][c];
        for (int k = 0; k < 8; k++) a[c][k] *= part;
        for (int row = 0; row < 4; row++) {
            if (row == c) continue;
            float times = a[row][c];
            for (int k = 0; k < 8; k++) a[row][k] -= times * a[c][k];
        }
    }
    for (int row = 0; row < 4; row++) for (int c = 0; c < 4; c++) to->m[c * 4 + row] = a[row][c + 4];
    return 1;
}

static inline float dot3(const float *a, const float *b) {
    return a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
}

static inline float clamp01(float x) {
    return x < 0.0f ? 0.0f : (x > 1.0f ? 1.0f : x);
}

static inline uint32_t pack_rgb(float r, float g, float b) {
    uint32_t ri = (uint32_t)(clamp01(r) * 255.0f + 0.5f);
    uint32_t gi = (uint32_t)(clamp01(g) * 255.0f + 0.5f);
    uint32_t bi = (uint32_t)(clamp01(b) * 255.0f + 0.5f);
    return (ri << 16) | (gi << 8) | bi;
}

/* State & Clear */
static int *switch_of(GLenum cap) {
    gl_ensure_init();
    if (cap >= GL_LIGHT0 && cap < GL_LIGHT0 + LIGHTS) return &gl.lights[cap - GL_LIGHT0].on;
    if (cap >= GL_CLIP_PLANE0 && cap < GL_CLIP_PLANE0 + CLIP_PLANES) return &gl.clip_on[cap - GL_CLIP_PLANE0];
    switch (cap) {
        case GL_DEPTH_TEST:   return &gl.depth_test;
        case GL_CULL_FACE:    return &gl.cull_face;
        case GL_BLEND:        return &gl.blend_on;
        case GL_ALPHA_TEST:   return &gl.alpha_test;
        case GL_TEXTURE_2D:   return &gl.units[gl.active].on;
        case GL_FOG:          return &gl.fog_on;
        case GL_SCISSOR_TEST: return &gl.scissor_on;
        case GL_LIGHTING:     return &gl.lighting_on;
        case GL_COLOR_MATERIAL: return &gl.color_material;
        case GL_NORMALIZE:    return &gl.normalize;
        case GL_RESCALE_NORMAL: return &gl.rescale;
        case GL_STENCIL_TEST: return &gl.stencil_on;
        case GL_POLYGON_OFFSET_FILL: return &gl.offset_on;
        case GL_POINT_SPRITE_OES: return &gl.sprites;
        default:              return NULL;
    }
}

/* With GL_COLOR_MATERIAL the material has the color of glColor, and keeps it afterwards. */
static void color_to_material(void) {
    float color[4] = { gl.cur_r, gl.cur_g, gl.cur_b, gl.cur_a };
    memcpy(gl.material.ambient, color, sizeof color);
    memcpy(gl.material.diffuse, color, sizeof color);
}

void glEnable(GLenum cap) {
    int *on = switch_of(cap);
    if (on) *on = 1;
    if (cap == GL_COLOR_MATERIAL) color_to_material();
}

void glDisable(GLenum cap) {
    int *on = switch_of(cap);
    if (on) *on = 0;
}

GLboolean glIsEnabled(GLenum cap) {
    const int *on = switch_of(cap);
    return on && *on ? GL_TRUE : GL_FALSE;
}

void glEnableClientState(GLenum array) {
    gl_ensure_init();
    if (array == GL_VERTEX_ARRAY) gl.va_pos.enabled = 1;
    else if (array == GL_TEXTURE_COORD_ARRAY) gl.units[gl.client].array.enabled = 1;
    else if (array == GL_COLOR_ARRAY) gl.va_col.enabled = 1;
    else if (array == GL_NORMAL_ARRAY) gl.va_nrm.enabled = 1;
}

void glDisableClientState(GLenum array) {
    gl_ensure_init();
    if (array == GL_VERTEX_ARRAY) gl.va_pos.enabled = 0;
    else if (array == GL_TEXTURE_COORD_ARRAY) gl.units[gl.client].array.enabled = 0;
    else if (array == GL_COLOR_ARRAY) gl.va_col.enabled = 0;
    else if (array == GL_NORMAL_ARRAY) gl.va_nrm.enabled = 0;
}

void glClearColor(GLclampf r, GLclampf g, GLclampf b, GLclampf a) {
    gl_ensure_init();
    gl.clear_r = r; gl.clear_g = g; gl.clear_b = b; gl.clear_a = a;
}

void glClearDepthf(GLclampf depth) { gl_ensure_init(); gl.clear_depth = depth; }

void glClearStencil(GLint value) { gl_ensure_init(); gl.clear_stencil = (uint32_t)value & 0xFF; }

void glClear(GLbitfield mask) {
    gl_ensure_init();
    if (gl.stencil_write == 0) mask &= ~(GLbitfield)GL_STENCIL_BUFFER_BIT;
    if (!gl.fb || gl.fb_w <= 0 || gl.fb_h <= 0) return;
    int x0 = 0, y0 = 0, x1 = gl.fb_w, y1 = gl.fb_h;
    if (gl.scissor_on) {
        x0 = gl.sc_x;
        x1 = gl.sc_x + gl.sc_w;
        y0 = gl.fb_h - (gl.sc_y + gl.sc_h);
        y1 = gl.fb_h - gl.sc_y;
        if (x0 < 0) x0 = 0;
        if (y0 < 0) y0 = 0;
        if (x1 > gl.fb_w) x1 = gl.fb_w;
        if (y1 > gl.fb_h) y1 = gl.fb_h;
    }
    uint32_t col = pack_rgb(gl.clear_r, gl.clear_g, gl.clear_b);
    if (gl.host == 1) {
        host_clear(mask, col, x0, y0, x1, y1);
        return;
    }
    if (mask & GL_COLOR_BUFFER_BIT) {
        for (int y = y0; y < y1; y++) {
            uint32_t *row = gl.fb + y * gl.fb_w;
            for (int x = x0; x < x1; x++) row[x] = col;
        }
    }
    if ((mask & GL_DEPTH_BUFFER_BIT) && gl.zb) {
        float d = gl.clear_depth;
        for (int y = y0; y < y1; y++) {
            float *row = gl.zb + y * gl.fb_w;
            for (int x = x0; x < x1; x++) row[x] = d;
        }
    }
    if ((mask & GL_STENCIL_BUFFER_BIT) && gl.sb && x0 < x1) {
        for (int y = y0; y < y1; y++) {
            memset(gl.sb + y * gl.fb_w + x0, (int)gl.clear_stencil, (size_t)(x1 - x0));
        }
    }
}

void glViewport(GLint x, GLint y, GLsizei w, GLsizei h) {
    gl_ensure_init();
    gl.vp_x = x; gl.vp_y = y; gl.vp_w = w; gl.vp_h = h;
}

void glScissor(GLint x, GLint y, GLsizei w, GLsizei h) {
    gl_ensure_init();
    gl.sc_x = x; gl.sc_y = y; gl.sc_w = w; gl.sc_h = h;
}

void glDepthFunc(GLenum func) { gl_ensure_init(); gl.depth_func = func; }
void glDepthMask(GLboolean flag) { gl_ensure_init(); gl.depth_mask = flag ? 1 : 0; }
void glDepthRangef(GLclampf n, GLclampf f) { gl_ensure_init(); gl.depth_near = n; gl.depth_far = f; }
void glDepthRange(GLclampd n, GLclampd f) { glDepthRangef((float)n, (float)f); }
void glColorMask(GLboolean r, GLboolean g, GLboolean b, GLboolean a) {
    gl_ensure_init();
    gl.color_mask[0] = r != 0; gl.color_mask[1] = g != 0;
    gl.color_mask[2] = b != 0; gl.color_mask[3] = a != 0;
}
void glCullFace(GLenum mode) { gl_ensure_init(); gl.cull_mode = mode; }
void glFrontFace(GLenum mode) { gl_ensure_init(); gl.front_face = mode; }
void glBlendFunc(GLenum s, GLenum d) { gl_ensure_init(); gl.blend_src = s; gl.blend_dst = d; }
/* A window has no transparency of its own, so the factors for it change nothing. */
void glBlendFuncSeparateOES(GLenum s, GLenum d, GLenum sa, GLenum da) {
    (void)sa; (void)da;
    glBlendFunc(s, d);
}
void glAlphaFunc(GLenum func, GLclampf ref) { gl_ensure_init(); gl.alpha_func = func; gl.alpha_ref = ref; }
void glShadeModel(GLenum mode) { (void)mode; }
void glHint(GLenum target, GLenum mode) { (void)target; (void)mode; }
void glLineWidth(GLfloat width) { (void)width; }
void glPointSize(GLfloat size) {
    gl_ensure_init();
    if (size > 0.0f) gl.point_size = size;
    else fault(GL_INVALID_VALUE);
}
void glPointParameterfv(GLenum pname, const GLfloat *v) {
    gl_ensure_init();
    if (!v) return;
    if (pname == GL_POINT_SIZE_MIN) gl.point_min = v[0];
    else if (pname == GL_POINT_SIZE_MAX) gl.point_max = v[0];
    else if (pname == GL_POINT_DISTANCE_ATTENUATION) memcpy(gl.point_fade, v, sizeof gl.point_fade);
    else if (pname != GL_POINT_FADE_THRESHOLD_SIZE) fault(GL_INVALID_ENUM);
}
void glPointParameterf(GLenum pname, GLfloat v) {
    if (pname == GL_POINT_DISTANCE_ATTENUATION) fault(GL_INVALID_ENUM);
    else glPointParameterfv(pname, &v);
}
void glPolygonOffset(GLfloat factor, GLfloat units) {
    gl_ensure_init();
    gl.offset_factor = factor; gl.offset_units = units;
}
void glStencilFunc(GLenum f, GLint r, GLuint m) {
    gl_ensure_init();
    if (f < GL_NEVER || f > GL_ALWAYS) { fault(GL_INVALID_ENUM); return; }
    gl.stencil_func = f;
    gl.stencil_ref = r < 0 ? 0 : r > 0xFF ? 0xFF : (uint32_t)r;
    gl.stencil_read = m & 0xFF;
}
void glStencilMask(GLuint m) { gl_ensure_init(); gl.stencil_write = m & 0xFF; }
static int is_stencil_op(GLenum op) {
    return op == GL_KEEP || op == GL_ZERO || op == GL_REPLACE || op == GL_INCR || op == GL_DECR
        || op == GL_INVERT;
}
void glStencilOp(GLenum fail, GLenum hidden, GLenum pass) {
    gl_ensure_init();
    if (!is_stencil_op(fail) || !is_stencil_op(hidden) || !is_stencil_op(pass)) {
        fault(GL_INVALID_ENUM);
        return;
    }
    gl.stencil_fail = fail; gl.stencil_hidden = hidden; gl.stencil_pass = pass;
}
/* A point is inside if it is on the positive side of the plane, which turns with the model now. */
void glClipPlanef(GLenum plane, const GLfloat *from) {
    gl_ensure_init();
    if (plane < GL_CLIP_PLANE0 || plane >= GL_CLIP_PLANE0 + CLIP_PLANES) { fault(GL_INVALID_ENUM); return; }
    Mat4 back;
    if (!from || !mat_inverse(&gl.mv[gl.mv_top], &back)) return;
    float *to = gl.clip[plane - GL_CLIP_PLANE0];
    for (int c = 0; c < 4; c++) {
        to[c] = 0.0f;
        for (int row = 0; row < 4; row++) to[c] += from[row] * back.m[c * 4 + row];
    }
}
void glPixelStorei(GLenum p, GLint v) {
    gl_ensure_init();
    if (p == GL_UNPACK_ALIGNMENT && (v == 1 || v == 2 || v == 4 || v == 8)) gl.unpack_alignment = v;
    else if (p == GL_UNPACK_ROW_LENGTH && v >= 0) gl.unpack_row = v;
}
GLenum glGetError(void) {
    GLenum error = gl.error;
    gl.error = GL_NO_ERROR;
    return error;
}
void glFlush(void) {
    if (gl.host == 1 && !delta_host3d_submit()) host_lost();
}
void glFinish(void) { delta_gl_finish(); }

extern int delta_gpu_available(void);
extern int delta_gpu_draw_triangles(
    unsigned int width, unsigned int height, unsigned int *pixels,
    const float *verts, unsigned int vertex_count, unsigned int topology,
    unsigned int flags, unsigned int clear_color, const float *solid_rgba);

const GLubyte *glGetString(GLenum name) {
    switch (name) {
        case GL_VENDOR:     return (const GLubyte *)"Hollow Star OS";
        case GL_RENDERER:
            if (gl.host == 1) return (const GLubyte *)"Hollow Star VM 3D / Delta GLES 1.1";
            return (const GLubyte *)(delta_gpu_available()
                ? "Intel HD Haswell 3D (RCS0) / Delta GLES 1.1"
                : "Delta SoftGL ES 1.1 (x87/SSE)");
        case GL_VERSION:    return (const GLubyte *)"OpenGL ES-CM 1.1";
        case GL_EXTENSIONS: return (const GLubyte *)"GL_OES_blend_func_separate GL_OES_point_sprite";
        default:            return (const GLubyte *)"";
    }
}

void glGetFloatv(GLenum pname, GLfloat *params) {
    gl_ensure_init();
    if (!params) return;
    if (pname == GL_MODELVIEW_MATRIX) memcpy(params, gl.mv[gl.mv_top].m, 16 * sizeof(float));
    else if (pname == GL_PROJECTION_MATRIX) memcpy(params, gl.proj[gl.proj_top].m, 16 * sizeof(float));
    else if (pname == GL_TEXTURE_MATRIX) {
        const Unit *u = &gl.units[gl.active];
        memcpy(params, u->matrix[u->top].m, 16 * sizeof(float));
    }
    else if (pname == GL_CURRENT_COLOR) {
        params[0] = gl.cur_r; params[1] = gl.cur_g; params[2] = gl.cur_b; params[3] = gl.cur_a;
    }
}

/* An older program on the other side draws only with a texture and a color. */
static int has_more(void) { return gl.host != 1 || (gl.host_features & HOST_MORE); }

void glGetIntegerv(GLenum pname, GLint *params) {
    gl_ensure_init();
    if (!params) return;
    if (pname == GL_VIEWPORT) {
        params[0] = gl.vp_x; params[1] = gl.vp_y; params[2] = gl.vp_w; params[3] = gl.vp_h;
    } else if (pname == GL_MAX_TEXTURE_SIZE) {
        params[0] = 2048;
    } else if (pname == GL_SCISSOR_BOX) {
        params[0] = gl.sc_x; params[1] = gl.sc_y; params[2] = gl.sc_w; params[3] = gl.sc_h;
    } else {
        switch (pname) {
            case GL_RED_BITS: case GL_GREEN_BITS: case GL_BLUE_BITS: params[0] = 8; break;
            case GL_DEPTH_BITS:         params[0] = 24; break;
            case GL_MATRIX_MODE:        params[0] = (GLint)gl.matrix_mode; break;
            case GL_TEXTURE_BINDING_2D: params[0] = (GLint)gl.units[gl.active].bound; break;
            case GL_MAX_TEXTURE_UNITS:  params[0] = has_more() ? UNITS : 1; break;
            case GL_STENCIL_BITS:       params[0] = has_more() ? 8 : 0; break;
            case GL_MAX_LIGHTS:         params[0] = LIGHTS; break;
            case GL_MAX_CLIP_PLANES:    params[0] = CLIP_PLANES; break;
            case GL_ACTIVE_TEXTURE:     params[0] = GL_TEXTURE0 + gl.active; break;
            case GL_CLIENT_ACTIVE_TEXTURE: params[0] = GL_TEXTURE0 + gl.client; break;
            case GL_ARRAY_BUFFER_BINDING: params[0] = (GLint)gl.bound_vbo; break;
            case GL_ELEMENT_ARRAY_BUFFER_BINDING: params[0] = (GLint)gl.bound_ebo; break;
            case GL_MAX_MODELVIEW_STACK_DEPTH:  params[0] = MAX_MV_STACK; break;
            case GL_MAX_PROJECTION_STACK_DEPTH: params[0] = MAX_PROJ_STACK; break;
            case GL_MAX_TEXTURE_STACK_DEPTH:    params[0] = MAX_TEX_STACK; break;
            default:                    params[0] = 0; break; /* no transparency */
        }
    }
}

void glReadPixels(GLint x, GLint y, GLsizei w, GLsizei h, GLenum fmt, GLenum type, GLvoid *pixels) {
    (void)type;
    if (fmt != GL_RGBA) { fault(GL_INVALID_ENUM); return; }
    if (!gl.fb || !pixels) return;
    delta_gl_finish();
    uint8_t *dst = (uint8_t *)pixels;
    for (int row = 0; row < h; row++) {
        int sy = gl.fb_h - 1 - (y + row);
        for (int col = 0; col < w; col++) {
            int sx = x + col;
            uint32_t px = (sx >= 0 && sx < gl.fb_w && sy >= 0 && sy < gl.fb_h)
                ? gl.fb[sy * gl.fb_w + sx] : 0;
            *dst++ = (uint8_t)((px >> 16) & 0xFF);
            *dst++ = (uint8_t)((px >> 8) & 0xFF);
            *dst++ = (uint8_t)(px & 0xFF);
            *dst++ = 255;
        }
    }
}

/* Matrices */
void glMatrixMode(GLenum mode) { gl_ensure_init(); gl.matrix_mode = mode; }
void glLoadIdentity(void) { mat_ident(cur_mat()); }
void glLoadMatrixf(const GLfloat *m) { if (m) memcpy(cur_mat()->m, m, 16 * sizeof(float)); }
void glMultMatrixf(const GLfloat *m) {
    if (!m) return;
    Mat4 b;
    memcpy(b.m, m, 16 * sizeof(float));
    Mat4 *c = cur_mat();
    *c = mat_mul(c, &b);
}

void glPushMatrix(void) {
    gl_ensure_init();
    if (gl.matrix_mode == GL_PROJECTION && gl.proj_top + 1 < MAX_PROJ_STACK) {
        gl.proj[gl.proj_top + 1] = gl.proj[gl.proj_top];
        gl.proj_top++;
    } else if (gl.matrix_mode == GL_TEXTURE && gl.units[gl.active].top + 1 < MAX_TEX_STACK) {
        Unit *u = &gl.units[gl.active];
        u->matrix[u->top + 1] = u->matrix[u->top];
        u->top++;
    } else if (gl.matrix_mode == GL_MODELVIEW && gl.mv_top + 1 < MAX_MV_STACK) {
        gl.mv[gl.mv_top + 1] = gl.mv[gl.mv_top];
        gl.mv_top++;
    } else {
        fault(GL_STACK_OVERFLOW);
    }
}

void glPopMatrix(void) {
    gl_ensure_init();
    if (gl.matrix_mode == GL_PROJECTION && gl.proj_top > 0) gl.proj_top--;
    else if (gl.matrix_mode == GL_TEXTURE && gl.units[gl.active].top > 0) gl.units[gl.active].top--;
    else if (gl.matrix_mode == GL_MODELVIEW && gl.mv_top > 0) gl.mv_top--;
    else fault(GL_STACK_UNDERFLOW);
}

void glTranslatef(GLfloat x, GLfloat y, GLfloat z) {
    Mat4 t;
    mat_ident(&t);
    t.m[12] = x; t.m[13] = y; t.m[14] = z;
    Mat4 *c = cur_mat();
    *c = mat_mul(c, &t);
}

void glScalef(GLfloat x, GLfloat y, GLfloat z) {
    Mat4 s;
    mat_ident(&s);
    s.m[0] = x; s.m[5] = y; s.m[10] = z;
    Mat4 *c = cur_mat();
    *c = mat_mul(c, &s);
}

void glRotatef(GLfloat angle, GLfloat x, GLfloat y, GLfloat z) {
    float len = sqrtf(x * x + y * y + z * z);
    if (len < 1e-6f) return;
    x /= len; y /= len; z /= len;
    float rad = angle * (float)(M_PI / 180.0);
    float s = sinf(rad), c = cosf(rad), oc = 1.0f - c;
    Mat4 r;
    mat_ident(&r);
    r.m[0] = x * x * oc + c;     r.m[4] = x * y * oc - z * s; r.m[8]  = x * z * oc + y * s;
    r.m[1] = y * x * oc + z * s; r.m[5] = y * y * oc + c;     r.m[9]  = y * z * oc - x * s;
    r.m[2] = z * x * oc - y * s; r.m[6] = z * y * oc + x * s; r.m[10] = z * z * oc + c;
    Mat4 *cur = cur_mat();
    *cur = mat_mul(cur, &r);
}

void glOrthof(GLfloat l, GLfloat r, GLfloat b, GLfloat t, GLfloat n, GLfloat f) {
    if (r == l || t == b || f == n) return;
    Mat4 o;
    memset(o.m, 0, sizeof(o.m));
    o.m[0]  = 2.0f / (r - l);
    o.m[5]  = 2.0f / (t - b);
    o.m[10] = -2.0f / (f - n);
    o.m[12] = -(r + l) / (r - l);
    o.m[13] = -(t + b) / (t - b);
    o.m[14] = -(f + n) / (f - n);
    o.m[15] = 1.0f;
    Mat4 *cur = cur_mat();
    *cur = mat_mul(cur, &o);
}

void glOrtho(GLdouble l, GLdouble r, GLdouble b, GLdouble t, GLdouble n, GLdouble f) {
    glOrthof((float)l, (float)r, (float)b, (float)t, (float)n, (float)f);
}

void glFrustumf(GLfloat l, GLfloat r, GLfloat b, GLfloat t, GLfloat n, GLfloat f) {
    if (r == l || t == b || f == n || n <= 0.0f) return;
    Mat4 p;
    memset(p.m, 0, sizeof(p.m));
    p.m[0]  = 2.0f * n / (r - l);
    p.m[5]  = 2.0f * n / (t - b);
    p.m[8]  = (r + l) / (r - l);
    p.m[9]  = (t + b) / (t - b);
    p.m[10] = -(f + n) / (f - n);
    p.m[11] = -1.0f;
    p.m[14] = -2.0f * f * n / (f - n);
    Mat4 *cur = cur_mat();
    *cur = mat_mul(cur, &p);
}

void glFrustum(GLdouble l, GLdouble r, GLdouble b, GLdouble t, GLdouble n, GLdouble f) {
    glFrustumf((float)l, (float)r, (float)b, (float)t, (float)n, (float)f);
}

/* Color, Lighting, Fog */
void glColor4f(GLfloat r, GLfloat g, GLfloat b, GLfloat a) {
    gl_ensure_init();
    gl.cur_r = r; gl.cur_g = g; gl.cur_b = b; gl.cur_a = a;
    if (gl.color_material) color_to_material();
}
void glColor4ub(GLubyte r, GLubyte g, GLubyte b, GLubyte a) {
    glColor4f(r / 255.0f, g / 255.0f, b / 255.0f, a / 255.0f);
}
void glNormal3f(GLfloat nx, GLfloat ny, GLfloat nz) {
    gl_ensure_init();
    gl.cur_nx = nx; gl.cur_ny = ny; gl.cur_nz = nz;
}
/* Where a value of a light is, and how many numbers it has. */
static float *light_value(GLenum light, GLenum pname, int *count) {
    gl_ensure_init();
    *count = 0;
    if (light < GL_LIGHT0 || light >= GL_LIGHT0 + LIGHTS) return NULL;
    Light *l = &gl.lights[light - GL_LIGHT0];
    *count = pname <= GL_POSITION ? 4 : pname == GL_SPOT_DIRECTION ? 3 : 1;
    switch (pname) {
        case GL_AMBIENT:               return l->ambient;
        case GL_DIFFUSE:               return l->diffuse;
        case GL_SPECULAR:              return l->specular;
        case GL_POSITION:              return l->place;
        case GL_SPOT_DIRECTION:        return l->way;
        case GL_SPOT_EXPONENT:         return &l->exponent;
        case GL_SPOT_CUTOFF:           return &l->cutoff;
        case GL_CONSTANT_ATTENUATION:  return &l->fade[0];
        case GL_LINEAR_ATTENUATION:    return &l->fade[1];
        case GL_QUADRATIC_ATTENUATION: return &l->fade[2];
        default:                       return NULL;
    }
}
void glLightfv(GLenum light, GLenum pname, const GLfloat *v) {
    int count;
    float *to = light_value(light, pname, &count);
    if (!to) { fault(GL_INVALID_ENUM); return; }
    if (!v) return;
    /* Lights stand where the model is now. */
    const float *m = gl.mv[gl.mv_top].m;
    if (pname == GL_POSITION || pname == GL_SPOT_DIRECTION) {
        float w = pname == GL_POSITION ? v[3] : 0.0f, out[4];
        for (int k = 0; k < count; k++) out[k] = m[k] * v[0] + m[4 + k] * v[1] + m[8 + k] * v[2] + m[12 + k] * w;
        memcpy(to, out, (size_t)count * sizeof(float));
        return;
    }
    memcpy(to, v, (size_t)count * sizeof(float));
    Light *l = &gl.lights[light - GL_LIGHT0];
    if (pname == GL_SPOT_CUTOFF) l->limit = l->cutoff >= 180.0f ? -1.0f : cosf(l->cutoff * (float)(M_PI / 180.0));
}
void glLightf(GLenum light, GLenum pname, GLfloat v) {
    int count;
    light_value(light, pname, &count);
    if (count == 1) glLightfv(light, pname, &v);
    else fault(GL_INVALID_ENUM);
}
void glGetLightfv(GLenum light, GLenum pname, GLfloat *v) {
    int count;
    const float *from = light_value(light, pname, &count);
    if (from && v) memcpy(v, from, (size_t)count * sizeof(float));
    else fault(GL_INVALID_ENUM);
}
void glLightModelfv(GLenum pname, const GLfloat *v) {
    gl_ensure_init();
    if (!v) return;
    if (pname == GL_LIGHT_MODEL_AMBIENT) memcpy(gl.scene, v, sizeof gl.scene);
    else if (pname == GL_LIGHT_MODEL_TWO_SIDE) gl.two_sides = v[0] != 0.0f;
    else fault(GL_INVALID_ENUM);
}
void glLightModelf(GLenum pname, GLfloat v) {
    if (pname == GL_LIGHT_MODEL_AMBIENT) fault(GL_INVALID_ENUM);
    else glLightModelfv(pname, &v);
}
static float *material_value(GLenum pname) {
    gl_ensure_init();
    switch (pname) {
        case GL_AMBIENT:   return gl.material.ambient;
        case GL_DIFFUSE:   return gl.material.diffuse;
        case GL_SPECULAR:  return gl.material.specular;
        case GL_EMISSION:  return gl.material.emission;
        case GL_SHININESS: return &gl.material.shininess;
        default:           return NULL;
    }
}
/* In ES both sides have the same material. */
void glMaterialfv(GLenum face, GLenum pname, const GLfloat *v) {
    if (face != GL_FRONT_AND_BACK) { fault(GL_INVALID_ENUM); return; }
    if (pname == GL_AMBIENT_AND_DIFFUSE) {
        glMaterialfv(face, GL_AMBIENT, v);
        pname = GL_DIFFUSE;
    }
    float *to = material_value(pname);
    if (!to) { fault(GL_INVALID_ENUM); return; }
    int fixed = gl.color_material && (pname == GL_AMBIENT || pname == GL_DIFFUSE);
    if (v && !fixed) memcpy(to, v, pname == GL_SHININESS ? 4 : 16);
}
void glMaterialf(GLenum face, GLenum pname, GLfloat v) {
    if (pname == GL_SHININESS) glMaterialfv(face, pname, &v);
    else fault(GL_INVALID_ENUM);
}
void glGetMaterialfv(GLenum face, GLenum pname, GLfloat *v) {
    (void)face;
    const float *from = material_value(pname);
    if (from && v) memcpy(v, from, pname == GL_SHININESS ? 4 : 16);
    else fault(GL_INVALID_ENUM);
}

void glFogf(GLenum pname, GLfloat param) {
    gl_ensure_init();
    if (pname == GL_FOG_MODE) gl.fog_mode = (GLenum)(int)param;
    else if (pname == GL_FOG_DENSITY) gl.fog_density = param;
    else if (pname == GL_FOG_START) gl.fog_start = param;
    else if (pname == GL_FOG_END) gl.fog_end = param;
}
void glFogi(GLenum pname, GLint param) {
    gl_ensure_init();
    if (pname == GL_FOG_MODE) gl.fog_mode = (GLenum)param;
    else glFogf(pname, (float)param);
}
void glFogx(GLenum pname, GLfixed param) {
    if (pname == GL_FOG_MODE) glFogi(pname, param);
    else glFogf(pname, (float)param / 65536.0f);
}
void glFogfv(GLenum pname, const GLfloat *params) {
    gl_ensure_init();
    if (pname == GL_FOG_COLOR && params) {
        memcpy(gl.fog_color, params, 4 * sizeof(float));
    } else if (params) {
        glFogf(pname, params[0]);
    }
}

/* Textures */
void glGenTextures(GLsizei n, GLuint *textures) {
    gl_ensure_init();
    int found = 0;
    for (GLuint i = 1; i < MAX_TEXTURES && found < n; i++) {
        if (!gl.textures[i].used) {
            gl.textures[i].used = 1;
            gl.textures[i].wrap_s = GL_REPEAT;
            gl.textures[i].wrap_t = GL_REPEAT;
            textures[found++] = i;
        }
    }
    if (found < n) fault(GL_OUT_OF_MEMORY);
    while (found < n) textures[found++] = 0;
}

void glDeleteTextures(GLsizei n, const GLuint *textures) {
    for (GLsizei i = 0; i < n; i++) {
        GLuint id = textures[i];
        if (id > 0 && id < MAX_TEXTURES && gl.textures[id].used) {
            if (gl.host == 1 && gl.textures[id].known) {
                uint32_t *words = delta_host3d_command(HOST_DELETE_TEXTURE, 1);
                if (words) words[0] = id;
            }
            free(gl.textures[id].pixels);
            memset(&gl.textures[id], 0, sizeof(GlTex));
            for (int u = 0; u < UNITS; u++) if (gl.units[u].bound == id) gl.units[u].bound = 0;
        }
    }
}

GLboolean glIsTexture(GLuint texture) {
    return texture > 0 && texture < MAX_TEXTURES && gl.textures[texture].used;
}

void glActiveTexture(GLenum unit) {
    gl_ensure_init();
    if (unit < GL_TEXTURE0 || unit >= GL_TEXTURE0 + UNITS) fault(GL_INVALID_ENUM);
    else gl.active = (int)(unit - GL_TEXTURE0);
}

void glClientActiveTexture(GLenum unit) {
    gl_ensure_init();
    if (unit < GL_TEXTURE0 || unit >= GL_TEXTURE0 + UNITS) fault(GL_INVALID_ENUM);
    else gl.client = (int)(unit - GL_TEXTURE0);
}

void glMultiTexCoord4f(GLenum unit, GLfloat s, GLfloat t, GLfloat r, GLfloat q) {
    (void)r;
    gl_ensure_init();
    if (unit < GL_TEXTURE0 || unit >= GL_TEXTURE0 + UNITS) { fault(GL_INVALID_ENUM); return; }
    gl.units[unit - GL_TEXTURE0].s = q != 0.0f ? s / q : s;
    gl.units[unit - GL_TEXTURE0].t = q != 0.0f ? t / q : t;
}

void glBindTexture(GLenum target, GLuint texture) {
    (void)target;
    gl_ensure_init();
    if (texture < MAX_TEXTURES) {
        if (texture > 0 && !gl.textures[texture].used) {
            gl.textures[texture].used = 1;
            gl.textures[texture].wrap_s = GL_REPEAT;
            gl.textures[texture].wrap_t = GL_REPEAT;
        }
        gl.units[gl.active].bound = texture;
    }
}

void glTexParameteri(GLenum target, GLenum pname, GLint param) {
    (void)target;
    gl_ensure_init();
    GlTex *t = &gl.textures[gl.units[gl.active].bound];
    if (param == GL_CLAMP) param = GL_CLAMP_TO_EDGE;
    if (pname == GL_TEXTURE_WRAP_S) t->wrap_s = param;
    else if (pname == GL_TEXTURE_WRAP_T) t->wrap_t = param;
    /* Only the other computer has smooth pixels and smaller pictures, which it makes itself. So
     * GL_GENERATE_MIPMAP changes nothing. */
    else if (pname == GL_TEXTURE_MAG_FILTER) t->mag_filter = (GLenum)param;
    else if (pname == GL_TEXTURE_MIN_FILTER) t->min_filter = (GLenum)param;
}
void glTexParameterf(GLenum t, GLenum p, GLfloat v) { glTexParameteri(t, p, (GLint)v); }
void glTexParameteriv(GLenum t, GLenum p, const GLint *v) { if (v) glTexParameteri(t, p, v[0]); }
void glTexParameterfv(GLenum t, GLenum p, const GLfloat *v) { if (v) glTexParameterf(t, p, v[0]); }
void glTexEnvfv(GLenum target, GLenum pname, const GLfloat *v) {
    gl_ensure_init();
    if (!v) return;
    Unit *u = &gl.units[gl.active];
    GLenum value = (GLenum)(GLint)v[0];
    if (target == GL_POINT_SPRITE_OES && pname == GL_COORD_REPLACE_OES) { u->sprite = value != 0; return; }
    if (target != GL_TEXTURE_ENV) { fault(GL_INVALID_ENUM); return; }
    if (pname == GL_TEXTURE_ENV_MODE) u->mode = value;
    else if (pname == GL_TEXTURE_ENV_COLOR) memcpy(u->color, v, sizeof u->color);
    else if (pname == GL_COMBINE_RGB) u->function[0] = value;
    else if (pname == GL_COMBINE_ALPHA) u->function[1] = value;
    else if (pname == GL_RGB_SCALE) u->scale[0] = v[0];
    else if (pname == GL_ALPHA_SCALE) u->scale[1] = v[0];
    else if (pname >= GL_SRC0_RGB && pname <= GL_SRC2_RGB) u->from[0][pname - GL_SRC0_RGB] = value;
    else if (pname >= GL_SRC0_ALPHA && pname <= GL_SRC2_ALPHA) u->from[1][pname - GL_SRC0_ALPHA] = value;
    else if (pname >= GL_OPERAND0_RGB && pname <= GL_OPERAND2_RGB) u->what[0][pname - GL_OPERAND0_RGB] = value;
    else if (pname >= GL_OPERAND0_ALPHA && pname <= GL_OPERAND2_ALPHA) u->what[1][pname - GL_OPERAND0_ALPHA] = value;
    else fault(GL_INVALID_ENUM);
}
void glTexEnvf(GLenum t, GLenum p, GLfloat v) {
    if (p == GL_TEXTURE_ENV_COLOR) fault(GL_INVALID_ENUM);
    else glTexEnvfv(t, p, &v);
}
void glTexEnvi(GLenum t, GLenum p, GLint v) { glTexEnvf(t, p, (GLfloat)v); }

/* What a unit does with its texture, as `host_3d::more` has it: a function, and for each of three
 * numbers 2 bits for where it is from and 2 for what of it. */
enum { MIX_REPLACE, MIX_MODULATE, MIX_ADD, MIX_ADD_SIGNED, MIX_INTERPOLATE, MIX_SUBTRACT, MIX_DOT3, MIX_DOT3_ALL };
enum { FROM_TEXTURE, FROM_CONSTANT, FROM_COLOR, FROM_PREVIOUS };
#define MIX(i, from, what) ((uint32_t)((from) | (what) << 2) << (4 + 4 * (i)))

static uint32_t mix_of(const Unit *u, const GlTex *t, int alpha) {
    const uint32_t both = MIX(0, FROM_PREVIOUS, 0) | MIX(1, FROM_TEXTURE, 0);
    const uint32_t before = MIX_REPLACE | MIX(0, FROM_PREVIOUS, 0);
    switch (u->mode) {
        case GL_REPLACE: return alpha && !t->alpha ? before : MIX_REPLACE | MIX(0, FROM_TEXTURE, 0);
        case GL_DECAL:
            if (alpha) return before;
            return MIX_INTERPOLATE | MIX(0, FROM_TEXTURE, 0) | MIX(1, FROM_PREVIOUS, 0) | MIX(2, FROM_TEXTURE, 2);
        case GL_BLEND:
            if (alpha) return MIX_MODULATE | both;
            return MIX_INTERPOLATE | MIX(0, FROM_CONSTANT, 0) | MIX(1, FROM_PREVIOUS, 0) | MIX(2, FROM_TEXTURE, 0);
        case GL_ADD: return (alpha ? MIX_MODULATE : MIX_ADD) | both;
        case GL_COMBINE: break;
        default: return MIX_MODULATE | both;
    }
    uint32_t out;
    switch (u->function[alpha]) {
        case GL_REPLACE:     out = MIX_REPLACE; break;
        case GL_ADD:         out = MIX_ADD; break;
        case GL_ADD_SIGNED:  out = MIX_ADD_SIGNED; break;
        case GL_INTERPOLATE: out = MIX_INTERPOLATE; break;
        case GL_SUBTRACT:    out = MIX_SUBTRACT; break;
        case GL_DOT3_RGB:    out = MIX_DOT3; break;
        case GL_DOT3_RGBA:   out = MIX_DOT3_ALL; break;
        default:             out = MIX_MODULATE; break;
    }
    for (int i = 0; i < 3; i++) {
        GLenum from = u->from[alpha][i];
        uint32_t code = from == GL_CONSTANT ? FROM_CONSTANT : from == GL_PRIMARY_COLOR ? FROM_COLOR
                      : from == GL_PREVIOUS ? FROM_PREVIOUS : FROM_TEXTURE;
        out |= MIX(i, code, (u->what[alpha][i] - GL_SRC_COLOR) & 3);
    }
    return out;
}

/* GL_REPLACE: the picture without the color of the vertices. */
static int only_texture(void) {
    const GlTex *t = now.tex[0];
    if (!t || now.more) return 0;
    return gl.units[0].mode == GL_REPLACE || (gl.units[0].mode == GL_DECAL && !t->alpha);
}

/* Fills `now` before a drawing. */
static void look_at_state(GLenum mode) {
    memset(&now, 0, sizeof now);
    now.last_unit = -1;
    for (int i = 0; i < (has_more() ? UNITS : 1); i++) {
        const Unit *u = &gl.units[i];
        if (!u->on || u->bound == 0 || !gl.textures[u->bound].pixels) continue;
        now.tex[i] = &gl.textures[u->bound];
        now.last_unit = i;
    }
    if (!has_more()) return;
    now.lit = gl.lighting_on;
    now.two_sides = gl.lighting_on && gl.two_sides && mode >= GL_TRIANGLES;
    now.stencil = gl.stencil_on;
    for (int i = 0; i < CLIP_PLANES; i++) if (gl.clip_on[i]) now.clips |= 1 << i;
    const Unit *u = &gl.units[0];
    now.more = now.lit || now.stencil || now.clips || now.last_unit > 0;
    if (mode >= GL_TRIANGLES && gl.offset_on) now.more = 1;
    if (mode == GL_POINTS) {
        if (gl.sprites || gl.point_size != 1.0f || gl.point_min > 1.0f) now.more = 1;
        if (gl.point_fade[0] != 1.0f || gl.point_fade[1] != 0.0f || gl.point_fade[2] != 0.0f) now.more = 1;
    }
    if (now.tex[0]) {
        if (u->mode != GL_MODULATE && u->mode != GL_REPLACE && (u->mode != GL_DECAL || now.tex[0]->alpha)) now.more = 1;
        if (!u->array.enabled && (u->s != 0.0f || u->t != 0.0f)) now.more = 1;
    }
    if (!now.more) return;
    for (int i = 0; i < UNITS; i++) {
        if (!now.tex[i]) continue;
        for (int k = 0; k < 2; k++) now.mix[i][k] = mix_of(&gl.units[i], now.tex[i], k);
    }
    if (now.lit) {
        /* Normals turn with the inverse, so that they stay upright on stretched shapes. */
        const float *m = gl.mv[gl.mv_top].m;
        const float *x = m, *y = m + 4, *z = m + 8;
        float *n = now.normals;
        for (int row = 0; row < 3; row++) {
            int a = (row + 1) % 3, b = (row + 2) % 3;
            n[row * 3] = y[a] * z[b] - y[b] * z[a];
            n[row * 3 + 1] = z[a] * x[b] - z[b] * x[a];
            n[row * 3 + 2] = x[a] * y[b] - x[b] * y[a];
        }
        float whole = x[0] * n[0] + x[1] * n[3] + x[2] * n[6];
        if (whole != 0.0f) for (int i = 0; i < 9; i++) n[i] /= whole;
    }
}

/* Bytes from one row of a picture of the program to the next. */
static size_t row_bytes(GLsizei width, GLenum format, GLenum type) {
    size_t texel = 1;
    if (type == GL_UNSIGNED_SHORT_5_6_5 || type == GL_UNSIGNED_SHORT_4_4_4_4
        || type == GL_UNSIGNED_SHORT_5_5_5_1 || format == GL_LUMINANCE_ALPHA) texel = 2;
    else if (format == GL_RGBA) texel = 4;
    else if (format == GL_RGB) texel = 3;
    size_t step = (size_t)gl.unpack_alignment;
    size_t bytes = (size_t)(gl.unpack_row > 0 ? gl.unpack_row : width) * texel;
    return (bytes + step - 1) / step * step;
}

static uint32_t decode_texel(const uint8_t *src, int idx, GLenum format, GLenum type) {
    if (type == GL_UNSIGNED_SHORT_5_6_5) {
        uint16_t v = ((const uint16_t *)src)[idx];
        uint32_t r = ((v >> 11) & 31) * 255 / 31;
        uint32_t g = ((v >> 5) & 63) * 255 / 63;
        uint32_t b = (v & 31) * 255 / 31;
        return 0xFF000000u | (r << 16) | (g << 8) | b;
    }
    if (type == GL_UNSIGNED_SHORT_4_4_4_4) {
        uint16_t v = ((const uint16_t *)src)[idx];
        uint32_t r = ((v >> 12) & 15) * 17;
        uint32_t g = ((v >> 8) & 15) * 17;
        uint32_t b = ((v >> 4) & 15) * 17;
        uint32_t a = (v & 15) * 17;
        return (a << 24) | (r << 16) | (g << 8) | b;
    }
    if (type == GL_UNSIGNED_SHORT_5_5_5_1) {
        uint16_t v = ((const uint16_t *)src)[idx];
        uint32_t r = ((v >> 11) & 31) * 255 / 31;
        uint32_t g = ((v >> 6) & 31) * 255 / 31;
        uint32_t b = ((v >> 1) & 31) * 255 / 31;
        uint32_t a = (v & 1) ? 255 : 0;
        return (a << 24) | (r << 16) | (g << 8) | b;
    }
    if (format == GL_RGBA) {
        const uint8_t *p = src + idx * 4;
        return ((uint32_t)p[3] << 24) | ((uint32_t)p[0] << 16) | ((uint32_t)p[1] << 8) | p[2];
    }
    if (format == GL_RGB) {
        const uint8_t *p = src + idx * 3;
        return 0xFF000000u | ((uint32_t)p[0] << 16) | ((uint32_t)p[1] << 8) | p[2];
    }
    if (format == GL_LUMINANCE_ALPHA) {
        const uint8_t *p = src + idx * 2;
        return ((uint32_t)p[1] << 24) | ((uint32_t)p[0] << 16) | ((uint32_t)p[0] << 8) | p[0];
    }
    if (format == GL_ALPHA) {
        return ((uint32_t)src[idx] << 24) | 0x00FFFFFFu;
    }
    uint32_t l = src[idx];
    return 0xFF000000u | (l << 16) | (l << 8) | l;
}

void glTexImage2D(GLenum target, GLint level, GLint internalformat, GLsizei width, GLsizei height,
                  GLint border, GLenum format, GLenum type, const GLvoid *pixels) {
    (void)target; (void)internalformat; (void)border;
    gl_ensure_init();
    if (level != 0 || width <= 0 || height <= 0) return;
    GlTex *t = &gl.textures[gl.units[gl.active].bound];
    t->used = 1;
    free(t->pixels);
    t->width = width;
    t->height = height;
    t->known = 0;
    size_t count = (size_t)width * (size_t)height;
    t->pixels = (uint32_t *)malloc(count * sizeof(uint32_t));
    t->alpha = format != GL_RGB && format != GL_LUMINANCE;
    if (!t->pixels) { t->width = t->height = 0; fault(GL_OUT_OF_MEMORY); return; }
    if (!pixels) {
        memset(t->pixels, 0, count * sizeof(uint32_t));
        return;
    }
    const uint8_t *src = (const uint8_t *)pixels;
    size_t stride = row_bytes(width, format, type);
    for (int y = 0; y < height; y++) {
        uint32_t *row = t->pixels + (size_t)y * (size_t)width;
        for (int x = 0; x < width; x++) row[x] = decode_texel(src, x, format, type);
        src += stride;
    }
}

void glTexSubImage2D(GLenum target, GLint level, GLint xoffset, GLint yoffset, GLsizei width,
                     GLsizei height, GLenum format, GLenum type, const GLvoid *pixels) {
    (void)target;
    gl_ensure_init();
    if (level != 0 || !pixels) return;
    GlTex *t = &gl.textures[gl.units[gl.active].bound];
    if (!t->pixels) return;
    const uint8_t *src = (const uint8_t *)pixels;
    if (height > 0) {
        int from = yoffset < 0 ? 0 : yoffset, to = yoffset + height;
        if (to > t->height) to = t->height;
        if (t->dirty_from == t->dirty_to) {
            t->dirty_from = from; t->dirty_to = to;
        } else {
            if (from < t->dirty_from) t->dirty_from = from;
            if (to > t->dirty_to) t->dirty_to = to;
        }
    }
    size_t stride = row_bytes(width, format, type);
    for (int y = 0; y < height; y++, src += stride) {
        int dy = yoffset + y;
        if (dy < 0 || dy >= t->height) continue;
        for (int x = 0; x < width; x++) {
            int dx = xoffset + x;
            if (dx < 0 || dx >= t->width) continue;
            t->pixels[dy * t->width + dx] = decode_texel(src, x, format, type);
        }
    }
}

/* VBOs */
void glGenBuffers(GLsizei n, GLuint *buffers) {
    gl_ensure_init();
    int found = 0;
    for (GLuint i = 1; i < MAX_BUFFERS && found < n; i++) {
        if (!gl.buffers[i].used) {
            gl.buffers[i].used = 1;
            buffers[found++] = i;
        }
    }
    if (found < n) fault(GL_OUT_OF_MEMORY);
    while (found < n) buffers[found++] = 0;
}

void glDeleteBuffers(GLsizei n, const GLuint *buffers) {
    for (GLsizei i = 0; i < n; i++) {
        GLuint id = buffers[i];
        if (id > 0 && id < MAX_BUFFERS && gl.buffers[id].used) {
            if (gl.host == 1 && gl.buffers[id].known) {
                uint32_t *words = delta_host3d_command(HOST_DELETE_BUFFER, 1);
                if (words) words[0] = id;
            }
            free(gl.buffers[id].data);
            memset(&gl.buffers[id], 0, sizeof(GlBuf));
            if (gl.bound_vbo == id) gl.bound_vbo = 0;
            if (gl.bound_ebo == id) gl.bound_ebo = 0;
        }
    }
}

GLboolean glIsBuffer(GLuint buffer) {
    return buffer > 0 && buffer < MAX_BUFFERS && gl.buffers[buffer].used;
}

void glBindBuffer(GLenum target, GLuint buffer) {
    gl_ensure_init();
    if (buffer >= MAX_BUFFERS) return;
    if (target == GL_ARRAY_BUFFER) gl.bound_vbo = buffer;
    else if (target == GL_ELEMENT_ARRAY_BUFFER) gl.bound_ebo = buffer;
}

void glBufferData(GLenum target, GLsizeiptr size, const GLvoid *data, GLenum usage) {
    (void)usage;
    gl_ensure_init();
    GLuint id = (target == GL_ELEMENT_ARRAY_BUFFER) ? gl.bound_ebo : gl.bound_vbo;
    if (id == 0 || id >= MAX_BUFFERS || size < 0) return;
    GlBuf *b = &gl.buffers[id];
    b->used = 1;
    b->known = 0;
    free(b->data);
    b->data = size > 0 ? (uint8_t *)malloc((size_t)size) : NULL;
    b->size = b->data ? (size_t)size : 0;
    if (b->data && data) memcpy(b->data, data, b->size);
}

void glBufferSubData(GLenum target, GLintptr offset, GLsizeiptr size, const GLvoid *data) {
    GLuint id = (target == GL_ELEMENT_ARRAY_BUFFER) ? gl.bound_ebo : gl.bound_vbo;
    if (id == 0 || id >= MAX_BUFFERS || !data || offset < 0 || size <= 0) return;
    GlBuf *b = &gl.buffers[id];
    if (!b->data || (size_t)(offset + size) > b->size) return;
    memcpy(b->data + offset, data, (size_t)size);
    size_t from = (size_t)offset, to = from + (size_t)size;
    if (b->dirty_from == b->dirty_to) {
        b->dirty_from = from; b->dirty_to = to;
    } else {
        if (from < b->dirty_from) b->dirty_from = from;
        if (to > b->dirty_to) b->dirty_to = to;
    }
}

/* Vertex Arrays */
void glVertexPointer(GLint size, GLenum type, GLsizei stride, const GLvoid *ptr) {
    gl_ensure_init();
    gl.va_pos.size = size; gl.va_pos.type = type; gl.va_pos.stride = stride;
    gl.va_pos.ptr = ptr; gl.va_pos.vbo = gl.bound_vbo;
}
void glTexCoordPointer(GLint size, GLenum type, GLsizei stride, const GLvoid *ptr) {
    gl_ensure_init();
    ArrayPtr *a = &gl.units[gl.client].array;
    a->size = size; a->type = type; a->stride = stride;
    a->ptr = ptr; a->vbo = gl.bound_vbo;
}
void glColorPointer(GLint size, GLenum type, GLsizei stride, const GLvoid *ptr) {
    gl_ensure_init();
    gl.va_col.size = size; gl.va_col.type = type; gl.va_col.stride = stride;
    gl.va_col.ptr = ptr; gl.va_col.vbo = gl.bound_vbo;
}
void glNormalPointer(GLenum type, GLsizei stride, const GLvoid *ptr) {
    gl_ensure_init();
    gl.va_nrm.size = 3; gl.va_nrm.type = type; gl.va_nrm.stride = stride;
    gl.va_nrm.ptr = ptr; gl.va_nrm.vbo = gl.bound_vbo;
}

static const uint8_t *resolve_ptr(const ArrayPtr *a, int index, int elem_bytes) {
    int stride = a->stride ? a->stride : a->size * elem_bytes;
    if (a->vbo > 0 && a->vbo < MAX_BUFFERS && gl.buffers[a->vbo].data) {
        size_t off = (size_t)(uintptr_t)a->ptr + (size_t)index * (size_t)stride;
        if (off + (size_t)(a->size * elem_bytes) <= gl.buffers[a->vbo].size) {
            return gl.buffers[a->vbo].data + off;
        }
        return NULL;
    }
    if (!a->ptr) return NULL;
    return (const uint8_t *)a->ptr + (size_t)index * (size_t)stride;
}

static int type_bytes(GLenum type) {
    switch (type) {
        case GL_BYTE: case GL_UNSIGNED_BYTE: return 1;
        case GL_SHORT: case GL_UNSIGNED_SHORT: return 2;
        default: return 4;
    }
}

static float read_comp(const uint8_t *p, int i, GLenum type, int norm) {
    switch (type) {
        case GL_FLOAT: {
            float v;
            memcpy(&v, p + i * 4, 4);
            return v;
        }
        case GL_SHORT: {
            int16_t v;
            memcpy(&v, p + i * 2, 2);
            return norm ? (v / 32767.0f) : (float)v;
        }
        case GL_UNSIGNED_SHORT: {
            uint16_t v;
            memcpy(&v, p + i * 2, 2);
            return norm ? (v / 65535.0f) : (float)v;
        }
        case GL_UNSIGNED_BYTE:
            return norm ? (p[i] / 255.0f) : (float)p[i];
        case GL_BYTE:
            return norm ? ((int8_t)p[i] / 127.0f) : (float)(int8_t)p[i];
        case GL_FIXED: {
            int32_t v;
            memcpy(&v, p + i * 4, 4);
            return (float)v / 65536.0f;
        }
        default:
            return 0.0f;
    }
}

/* The color of a vertex in the light. The shader in the app for the Mac does the same. */
static void lit(const float eye[3], const float n[3], const float *ambient, const float *diffuse, float out[4]) {
    const Material *m = &gl.material;
    float sum[3];
    for (int k = 0; k < 3; k++) sum[k] = m->emission[k] + ambient[k] * gl.scene[k];
    for (int i = 0; i < LIGHTS; i++) {
        const Light *l = &gl.lights[i];
        if (!l->on) continue;
        float way[3], part = 1.0f;
        for (int k = 0; k < 3; k++) way[k] = l->place[3] != 0.0f ? l->place[k] / l->place[3] - eye[k] : l->place[k];
        float far = sqrtf(dot3(way, way));
        if (far > 0.0f) for (int k = 0; k < 3; k++) way[k] /= far;
        if (l->place[3] != 0.0f) {
            part = 1.0f / (l->fade[0] + l->fade[1] * far + l->fade[2] * far * far);
            if (l->limit > -1.0f) {
                float size = sqrtf(dot3(l->way, l->way));
                float angle = size > 0.0f ? -dot3(way, l->way) / size : 0.0f;
                if (angle < l->limit) part = 0.0f;
                else if (l->exponent != 0.0f) part *= powf(angle > 0.0f ? angle : 0.0f, l->exponent);
            }
        }
        float turned = dot3(n, way), shine = 0.0f;
        if (turned <= 0.0f) {
            turned = 0.0f;
        } else if (m->specular[0] != 0.0f || m->specular[1] != 0.0f || m->specular[2] != 0.0f) {
            float middle[3] = { way[0], way[1], way[2] + 1.0f };
            float size = sqrtf(dot3(middle, middle));
            float angle = size > 0.0f ? dot3(n, middle) / size : 0.0f;
            if (m->shininess == 0.0f) shine = 1.0f;
            else if (angle > 0.0f) shine = powf(angle, m->shininess);
        }
        for (int k = 0; k < 3; k++) {
            sum[k] += part * (l->ambient[k] * ambient[k] + turned * l->diffuse[k] * diffuse[k]
                              + shine * l->specular[k] * m->specular[k]);
        }
    }
    for (int k = 0; k < 3; k++) out[k] = clamp01(sum[k]);
    out[3] = clamp01(diffuse[3]);
}

static void texture_place(int unit, int idx, float *s, float *t) {
    const Unit *u = &gl.units[unit];
    float tu = u->s, tv = u->t;
    if (u->array.enabled) {
        const uint8_t *from = resolve_ptr(&u->array, idx, type_bytes(u->array.type));
        if (from) {
            tu = read_comp(from, 0, u->array.type, 0);
            tv = u->array.size >= 2 ? read_comp(from, 1, u->array.type, 0) : 0.0f;
        }
    }
    const Mat4 *m = &u->matrix[u->top];
    *s = m->m[0] * tu + m->m[4] * tv + m->m[12];
    *t = m->m[1] * tu + m->m[5] * tv + m->m[13];
}

static void fetch_more(ClipVert *v, int idx, const Mat4 *mv, const float p[4]) {
    float eye[4];
    for (int k = 0; k < 4; k++) eye[k] = mv->m[k] * p[0] + mv->m[4 + k] * p[1] + mv->m[8 + k] * p[2] + mv->m[12 + k] * p[3];
    v->u1 = v->v1 = v->u2 = v->v2 = 0.0f;
    if (now.tex[1]) texture_place(1, idx, &v->u1, &v->v1);
    if (now.tex[2]) texture_place(2, idx, &v->u2, &v->v2);
    for (int i = 0; i < CLIP_PLANES; i++) {
        const float *c = gl.clip[i];
        v->clip[i] = now.clips >> i & 1 ? c[0] * eye[0] + c[1] * eye[1] + c[2] * eye[2] + c[3] * eye[3] : 1.0f;
    }
    float far = sqrtf(dot3(eye, eye));
    float fade = gl.point_fade[0] + gl.point_fade[1] * far + gl.point_fade[2] * far * far;
    v->size = gl.point_size * (fade > 0.0f ? 1.0f / sqrtf(fade) : 1.0f);
    v->size = fminf(fmaxf(fmaxf(v->size, gl.point_min), 1.0f), gl.point_max);
    memcpy(v->back, &v->r, sizeof v->back);
    if (!now.lit) return;

    float from[3] = { gl.cur_nx, gl.cur_ny, gl.cur_nz }, n[3];
    const uint8_t *np = gl.va_nrm.enabled ? resolve_ptr(&gl.va_nrm, idx, type_bytes(gl.va_nrm.type)) : NULL;
    if (np) for (int k = 0; k < 3; k++) from[k] = read_comp(np, k, gl.va_nrm.type, 1);
    for (int k = 0; k < 3; k++) n[k] = dot3(now.normals + k * 3, from);
    float size = sqrtf(dot3(n, n));
    if ((gl.normalize || gl.rescale) && size > 0.0f) for (int k = 0; k < 3; k++) n[k] /= size;
    float own[4] = { v->r, v->g, v->b, v->a };
    const float *ambient = gl.color_material ? own : gl.material.ambient;
    const float *diffuse = gl.color_material ? own : gl.material.diffuse;
    if (eye[3] != 0.0f) for (int k = 0; k < 3; k++) eye[k] /= eye[3];
    float out[4];
    if (now.two_sides) {
        float other[3] = { -n[0], -n[1], -n[2] };
        lit(eye, other, ambient, diffuse, v->back);
    }
    lit(eye, n, ambient, diffuse, out);
    memcpy(&v->r, out, sizeof out);
    if (!now.two_sides) memcpy(v->back, out, sizeof out);
}

static ClipVert fetch_vertex(int idx, const Mat4 *mv, const Mat4 *mvp) {
    ClipVert v;
    float px = 0, py = 0, pz = 0, pw = 1.0f;
    const uint8_t *pp = resolve_ptr(&gl.va_pos, idx, type_bytes(gl.va_pos.type));
    if (pp) {
        px = read_comp(pp, 0, gl.va_pos.type, 0);
        if (gl.va_pos.size >= 2) py = read_comp(pp, 1, gl.va_pos.type, 0);
        if (gl.va_pos.size >= 3) pz = read_comp(pp, 2, gl.va_pos.type, 0);
        if (gl.va_pos.size >= 4) pw = read_comp(pp, 3, gl.va_pos.type, 0);
    }
    v.x = mvp->m[0] * px + mvp->m[4] * py + mvp->m[8]  * pz + mvp->m[12] * pw;
    v.y = mvp->m[1] * px + mvp->m[5] * py + mvp->m[9]  * pz + mvp->m[13] * pw;
    v.z = mvp->m[2] * px + mvp->m[6] * py + mvp->m[10] * pz + mvp->m[14] * pw;
    v.w = mvp->m[3] * px + mvp->m[7] * py + mvp->m[11] * pz + mvp->m[15] * pw;

    float ez = mv->m[2] * px + mv->m[6] * py + mv->m[10] * pz + mv->m[14] * pw;
    v.eye_z = fabsf(ez);

    v.u = 0.0f; v.v = 0.0f;
    if (now.tex[0]) texture_place(0, idx, &v.u, &v.v);

    if (gl.va_col.enabled) {
        const uint8_t *cp = resolve_ptr(&gl.va_col, idx, type_bytes(gl.va_col.type));
        if (cp) {
            int norm = (gl.va_col.type != GL_FLOAT);
            v.r = read_comp(cp, 0, gl.va_col.type, norm);
            v.g = gl.va_col.size >= 2 ? read_comp(cp, 1, gl.va_col.type, norm) : 0.0f;
            v.b = gl.va_col.size >= 3 ? read_comp(cp, 2, gl.va_col.type, norm) : 0.0f;
            v.a = gl.va_col.size >= 4 ? read_comp(cp, 3, gl.va_col.type, norm) : 1.0f;
        } else {
            v.r = gl.cur_r; v.g = gl.cur_g; v.b = gl.cur_b; v.a = gl.cur_a;
        }
    } else {
        v.r = gl.cur_r; v.g = gl.cur_g; v.b = gl.cur_b; v.a = gl.cur_a;
    }
    if (only_texture()) {
        v.r = v.g = v.b = 1.0f;
        if (now.tex[0]->alpha) v.a = 1.0f;
    }
    if (now.more) fetch_more(&v, idx, mv, (const float[4]){ px, py, pz, pw });
    return v;
}

static inline int depth_pass(float z, float cur) {
    switch (gl.depth_func) {
        case GL_NEVER:    return 0;
        case GL_LESS:     return z < cur;
        case GL_EQUAL:    return z == cur;
        case GL_LEQUAL:   return z <= cur;
        case GL_GREATER:  return z > cur;
        case GL_NOTEQUAL: return z != cur;
        case GL_GEQUAL:   return z >= cur;
        default:          return 1;
    }
}

static inline int alpha_pass(float a) {
    switch (gl.alpha_func) {
        case GL_NEVER:    return 0;
        case GL_LESS:     return a < gl.alpha_ref;
        case GL_EQUAL:    return a == gl.alpha_ref;
        case GL_LEQUAL:   return a <= gl.alpha_ref;
        case GL_GREATER:  return a > gl.alpha_ref;
        case GL_NOTEQUAL: return a != gl.alpha_ref;
        case GL_GEQUAL:   return a >= gl.alpha_ref;
        default:          return 1;
    }
}

static inline float blend_factor(GLenum f, float sr, float sg, float sb, float sa,
                                 float dr, float dg, float db, int ch) {
    (void)sr; (void)sg; (void)sb;
    switch (f) {
        case GL_ZERO:                return 0.0f;
        case GL_ONE:                 return 1.0f;
        case GL_SRC_ALPHA:           return sa;
        case GL_ONE_MINUS_SRC_ALPHA: return 1.0f - sa;
        case GL_DST_COLOR:           return ch == 0 ? dr : (ch == 1 ? dg : db);
        case GL_ONE_MINUS_DST_COLOR: return 1.0f - (ch == 0 ? dr : (ch == 1 ? dg : db));
        case GL_SRC_COLOR:           return ch == 0 ? sr : (ch == 1 ? sg : sb);
        case GL_ONE_MINUS_DST_ALPHA:
        case GL_SRC_ALPHA_SATURATE:  return 0.0f; /* the window is not transparent */
        case GL_ONE_MINUS_SRC_COLOR: return 1.0f - (ch == 0 ? sr : (ch == 1 ? sg : sb));
        default:                     return 1.0f;
    }
}

static inline uint32_t sample_tex(const GlTex *t, float u, float v) {
    if (!t || !t->pixels || t->width <= 0 || t->height <= 0) return 0xFFFFFFFFu;
    int tx, ty;
    if (t->wrap_s == GL_CLAMP_TO_EDGE) {
        tx = (int)(clamp01(u) * (float)t->width);
        if (tx >= t->width) tx = t->width - 1;
    } else {
        float fu = u - floorf(u);
        tx = (int)(fu * (float)t->width);
        if (tx >= t->width) tx = t->width - 1;
        if (tx < 0) tx = 0;
    }
    if (t->wrap_t == GL_CLAMP_TO_EDGE) {
        ty = (int)(clamp01(v) * (float)t->height);
        if (ty >= t->height) ty = t->height - 1;
    } else {
        float fv = v - floorf(v);
        ty = (int)(fv * (float)t->height);
        if (ty >= t->height) ty = t->height - 1;
        if (ty < 0) ty = 0;
    }
    return t->pixels[ty * t->width + tx];
}

static inline int stencil_passes(uint8_t there) {
    uint32_t a = gl.stencil_ref & gl.stencil_read, b = there & gl.stencil_read;
    switch (gl.stencil_func) {
        case GL_NEVER:    return 0;
        case GL_LESS:     return a < b;
        case GL_EQUAL:    return a == b;
        case GL_LEQUAL:   return a <= b;
        case GL_GREATER:  return a > b;
        case GL_NOTEQUAL: return a != b;
        case GL_GEQUAL:   return a >= b;
        default:          return 1;
    }
}

static inline void stencil_change(uint8_t *there, GLenum op) {
    uint32_t value = *there;
    switch (op) {
        case GL_ZERO:    value = 0; break;
        case GL_REPLACE: value = gl.stencil_ref; break;
        case GL_INCR:    if (value < 0xFF) value++; break;
        case GL_DECR:    if (value > 0) value--; break;
        case GL_INVERT:  value = ~value; break;
        default:         return;
    }
    *there = (uint8_t)((*there & ~gl.stencil_write) | (value & gl.stencil_write));
}

static inline float mix_number(uint32_t code, int i, int k, const float from[4][4]) {
    const float *all = from[code >> (4 + i * 4) & 3];
    uint32_t what = code >> (6 + i * 4) & 3;
    float value = all[what & 2 ? 3 : k];
    return what & 1 ? 1.0f - value : value;
}

static inline float mix_numbers(uint32_t code, float a, float b, float c) {
    switch (code & 15) {
        case MIX_REPLACE:     return a;
        case MIX_MODULATE:    return a * b;
        case MIX_ADD:         return a + b;
        case MIX_ADD_SIGNED:  return a + b - 0.5f;
        case MIX_INTERPOLATE: return a * c + b * (1.0f - c);
        default:              return a - b;
    }
}

/* The color after all texture units. */
static void mix_textures(float color[4], const float at[UNITS][2]) {
    /* In the order of FROM_TEXTURE and so on. */
    float from[4][4];
    memcpy(from[FROM_COLOR], color, 16);
    for (int i = 0; i <= now.last_unit; i++) {
        if (!now.tex[i]) continue;
        const Unit *u = &gl.units[i];
        uint32_t texel = sample_tex(now.tex[i], at[i][0], at[i][1]);
        for (int k = 0; k < 4; k++) from[FROM_TEXTURE][k] = (float)(texel >> (k == 3 ? 24 : 16 - 8 * k) & 0xFF) * (1.0f / 255.0f);
        memcpy(from[FROM_CONSTANT], u->color, 16);
        memcpy(from[FROM_PREVIOUS], color, 16);
        uint32_t rgb = now.mix[i][0], alpha = now.mix[i][1];
        if ((rgb & 15) >= MIX_DOT3) {
            float sum = 0.0f;
            for (int k = 0; k < 3; k++) sum += 4.0f * (mix_number(rgb, 0, k, from) - 0.5f) * (mix_number(rgb, 1, k, from) - 0.5f);
            color[0] = color[1] = color[2] = sum;
        } else {
            for (int k = 0; k < 3; k++) {
                color[k] = mix_numbers(rgb, mix_number(rgb, 0, k, from), mix_number(rgb, 1, k, from), mix_number(rgb, 2, k, from));
            }
        }
        if ((rgb & 15) == MIX_DOT3_ALL) color[3] = color[0];
        else color[3] = mix_numbers(alpha, mix_number(alpha, 0, 3, from), mix_number(alpha, 1, 3, from), mix_number(alpha, 2, 3, from));
        for (int k = 0; k < 4; k++) color[k] = clamp01(color[k] * u->scale[k == 3]);
    }
}

/* Everything that happens to a pixel after the depth test, which comes here with a stencil. */
static inline __attribute__((always_inline)) void shade(uint32_t *pixel, float *depth, const GlTex *tex, int write_color, float z,
                         float u, float v, float ez, float r, float g, float bl, float al) {
    if (tex && tex->pixels) {
        uint32_t tx = sample_tex(tex, u, v);
        r  *= (float)((tx >> 16) & 0xFF) * (1.0f / 255.0f);
        g  *= (float)((tx >> 8) & 0xFF)  * (1.0f / 255.0f);
        bl *= (float)(tx & 0xFF)         * (1.0f / 255.0f);
        al *= (float)((tx >> 24) & 0xFF) * (1.0f / 255.0f);
    }

    if (gl.alpha_test && !alpha_pass(al)) return;
    if (now.stencil) {
        uint8_t *mark = gl.sb + (pixel - gl.fb);
        if (!stencil_passes(*mark)) { stencil_change(mark, gl.stencil_fail); return; }
        if (gl.depth_test && depth && !depth_pass(z, *depth)) { stencil_change(mark, gl.stencil_hidden); return; }
        stencil_change(mark, gl.stencil_pass);
    }

    /* Without the test, nothing is written there either. */
    if (gl.depth_test && gl.depth_mask && depth) *depth = z;
    if (!write_color) return;

    if (gl.fog_on) {
        float f;
        if (gl.fog_mode == GL_LINEAR) {
            float denom = gl.fog_end - gl.fog_start;
            f = denom > 1e-5f ? (gl.fog_end - ez) / denom : 1.0f;
        } else {
            float far = gl.fog_density * ez;
            f = expf(gl.fog_mode == GL_EXP2 ? -far * far : -far);
        }
        f = clamp01(f);
        r  = r  * f + gl.fog_color[0] * (1.0f - f);
        g  = g  * f + gl.fog_color[1] * (1.0f - f);
        bl = bl * f + gl.fog_color[2] * (1.0f - f);
    }

    if (gl.blend_on) {
        uint32_t dst = *pixel;
        float dr = (float)((dst >> 16) & 0xFF) * (1.0f / 255.0f);
        float dg = (float)((dst >> 8) & 0xFF)  * (1.0f / 255.0f);
        float db = (float)(dst & 0xFF)         * (1.0f / 255.0f);
        r  = r  * blend_factor(gl.blend_src, r, g, bl, al, dr, dg, db, 0)
           + dr * blend_factor(gl.blend_dst, r, g, bl, al, dr, dg, db, 0);
        g  = g  * blend_factor(gl.blend_src, r, g, bl, al, dr, dg, db, 1)
           + dg * blend_factor(gl.blend_dst, r, g, bl, al, dr, dg, db, 1);
        bl = bl * blend_factor(gl.blend_src, r, g, bl, al, dr, dg, db, 2)
           + db * blend_factor(gl.blend_dst, r, g, bl, al, dr, dg, db, 2);
    }
    *pixel = pack_rgb(r, g, bl);
}

/* `shade` for drawings with more. */
static void shade_more(uint32_t *pixel, float *depth, int write_color, float z, const float at[UNITS][2],
                       float ez, const float from[4]) {
    float color[4];
    for (int k = 0; k < 4; k++) color[k] = clamp01(from[k]);
    if (now.last_unit >= 0) mix_textures(color, at);
    shade(pixel, depth, NULL, write_color, z, 0.0f, 0.0f, ez, color[0], color[1], color[2], color[3]);
}

static void raster_tri_clipped(const ClipVert *a, const ClipVert *b, const ClipVert *c) {
    float inv_wa = 1.0f / a->w, inv_wb = 1.0f / b->w, inv_wc = 1.0f / c->w;
    float hw = 0.5f * (float)gl.vp_w, hh = 0.5f * (float)gl.vp_h;
    float ax = (float)gl.vp_x + (a->x * inv_wa + 1.0f) * hw;
    float ay = (float)gl.fb_h - ((float)gl.vp_y + (a->y * inv_wa + 1.0f) * hh);
    float bx = (float)gl.vp_x + (b->x * inv_wb + 1.0f) * hw;
    float by = (float)gl.fb_h - ((float)gl.vp_y + (b->y * inv_wb + 1.0f) * hh);
    float cx = (float)gl.vp_x + (c->x * inv_wc + 1.0f) * hw;
    float cy = (float)gl.fb_h - ((float)gl.vp_y + (c->y * inv_wc + 1.0f) * hh);

    /* Screen-space signed area (y points down, so CCW in GL has negative area). */
    float area = (bx - ax) * (cy - ay) - (by - ay) * (cx - ax);
    if (fabsf(area) < 1e-4f) return;
    int is_front = (gl.front_face == GL_CCW) == (area < 0.0f);
    if (gl.cull_face) {
        if (gl.cull_mode == GL_FRONT_AND_BACK) return;
        if (gl.cull_mode == GL_BACK && !is_front) return;
        if (gl.cull_mode == GL_FRONT && is_front) return;
    }
    if (area < 0.0f) {
        const ClipVert *tmp = b; b = c; c = tmp;
        float t;
        t = bx; bx = cx; cx = t;
        t = by; by = cy; cy = t;
        t = inv_wb; inv_wb = inv_wc; inv_wc = t;
        area = -area;
    }

    int min_x = (int)floorf(fminf(ax, fminf(bx, cx)));
    int max_x = (int)ceilf(fmaxf(ax, fmaxf(bx, cx)));
    int min_y = (int)floorf(fminf(ay, fminf(by, cy)));
    int max_y = (int)ceilf(fmaxf(ay, fmaxf(by, cy)));

    int clip_x0 = 0, clip_y0 = 0, clip_x1 = gl.fb_w - 1, clip_y1 = gl.fb_h - 1;
    if (gl.scissor_on) {
        if (gl.sc_x > clip_x0) clip_x0 = gl.sc_x;
        if (gl.sc_x + gl.sc_w - 1 < clip_x1) clip_x1 = gl.sc_x + gl.sc_w - 1;
        int sy0 = gl.fb_h - (gl.sc_y + gl.sc_h);
        int sy1 = gl.fb_h - gl.sc_y - 1;
        if (sy0 > clip_y0) clip_y0 = sy0;
        if (sy1 < clip_y1) clip_y1 = sy1;
    }
    if (min_x < clip_x0) min_x = clip_x0;
    if (max_x > clip_x1) max_x = clip_x1;
    if (min_y < clip_y0) min_y = clip_y0;
    if (max_y > clip_y1) max_y = clip_y1;
    if (min_x > max_x || min_y > max_y) return;

    /* A pixel on the edge between two triangles belongs to the one of which it is the left or the
     * upper edge, or half transparent pictures would get a line there. */
    #define OWNS(px, py, qx, qy) (qy < py || (qy == py && qx > px))
    int own0 = OWNS(bx, by, cx, cy), own1 = OWNS(cx, cy, ax, ay), own2 = OWNS(ax, ay, bx, by);
    #undef OWNS

    float inv_area = 1.0f / area;
    float dscale = 0.5f * (gl.depth_far - gl.depth_near);
    float dbias = 0.5f * (gl.depth_far + gl.depth_near);
    float za = a->z * inv_wa * dscale + dbias;
    float zb = b->z * inv_wb * dscale + dbias;
    float zc = c->z * inv_wc * dscale + dbias;
    if (now.more && gl.offset_on) {
        float across = ((zb - za) * (cy - ay) - (zc - za) * (by - ay)) * inv_area;
        float down = ((zc - za) * (bx - ax) - (zb - za) * (cx - ax)) * inv_area;
        /* The numbers of a depth are exact to about a millionth. */
        float shift = gl.offset_factor * fmaxf(fabsf(across), fabsf(down)) + gl.offset_units * 1e-6f;
        za += shift; zb += shift; zc += shift;
    }
    const float *color_a = &a->r, *color_b = &b->r, *color_c = &c->r;
    if (now.two_sides && !is_front) { color_a = a->back; color_b = b->back; color_c = c->back; }

    float ua = a->u * inv_wa, ub = b->u * inv_wb, uc = c->u * inv_wc;
    float va = a->v * inv_wa, vb = b->v * inv_wb, vc = c->v * inv_wc;
    const GlTex *tex = now.tex[0];
    int write_color = gl.color_mask[0] | gl.color_mask[1] | gl.color_mask[2];

    for (int y = min_y; y <= max_y; y++) {
        float py = (float)y + 0.5f;
        uint32_t *fb_row = gl.fb + y * gl.fb_w;
        float *zb_row = gl.zb ? (gl.zb + y * gl.fb_w) : NULL;
        for (int x = min_x; x <= max_x; x++) {
            float px = (float)x + 0.5f;
            float w0 = (bx - px) * (cy - py) - (by - py) * (cx - px);
            float w1 = (cx - px) * (ay - py) - (cy - py) * (ax - px);
            float w2 = (ax - px) * (by - py) - (ay - py) * (bx - px);
            if (w0 < 0.0f || w1 < 0.0f || w2 < 0.0f) continue;
            if ((w0 == 0.0f && !own0) || (w1 == 0.0f && !own1) || (w2 == 0.0f && !own2)) continue;

            float l0 = w0 * inv_area, l1 = w1 * inv_area, l2 = w2 * inv_area;
            float z = l0 * za + l1 * zb + l2 * zc;
            if (gl.depth_test && zb_row && !now.stencil && !depth_pass(z, zb_row[x])) continue;

            if (now.more) {
                float color[4], at[UNITS][2];
                for (int k = 0; k < 4; k++) color[k] = l0 * color_a[k] + l1 * color_b[k] + l2 * color_c[k];
                if (now.last_unit >= 0) {
                    float pa = l0 * inv_wa, pb = l1 * inv_wb, pc = l2 * inv_wc, whole = 1.0f / (pa + pb + pc);
                    pa *= whole; pb *= whole; pc *= whole;
                    at[0][0] = pa * a->u + pb * b->u + pc * c->u;
                    at[0][1] = pa * a->v + pb * b->v + pc * c->v;
                    at[1][0] = pa * a->u1 + pb * b->u1 + pc * c->u1;
                    at[1][1] = pa * a->v1 + pb * b->v1 + pc * c->v1;
                    at[2][0] = pa * a->u2 + pb * b->u2 + pc * c->u2;
                    at[2][1] = pa * a->v2 + pb * b->v2 + pc * c->v2;
                }
                float far = gl.fog_on ? l0 * a->eye_z + l1 * b->eye_z + l2 * c->eye_z : 0.0f;
                shade_more(&fb_row[x], zb_row ? &zb_row[x] : NULL, write_color, z, at, far, color);
                continue;
            }

            float r = l0 * a->r + l1 * b->r + l2 * c->r;
            float g = l0 * a->g + l1 * b->g + l2 * c->g;
            float bl = l0 * a->b + l1 * b->b + l2 * c->b;
            float al = l0 * a->a + l1 * b->a + l2 * c->a;

            float u = 0.0f, v = 0.0f, ez = 0.0f;
            if (tex && tex->pixels) {
                float iw = l0 * inv_wa + l1 * inv_wb + l2 * inv_wc;
                u = (l0 * ua + l1 * ub + l2 * uc) / iw;
                v = (l0 * va + l1 * vb + l2 * vc) / iw;
            }
            if (gl.fog_on) ez = l0 * a->eye_z + l1 * b->eye_z + l2 * c->eye_z;
            shade(&fb_row[x], zb_row ? &zb_row[x] : NULL, tex, write_color, z, u, v, ez, r, g, bl, al);
        }
    }
}

static ClipVert lerp_vert(const ClipVert *a, const ClipVert *b, float t) {
    ClipVert o;
    const float *from = &a->x, *to = &b->x;
    float *out = &o.x;
    int count = now.more ? ALL_NUMBERS : PLAIN_NUMBERS;
    for (int i = 0; i < count; i++) out[i] = from[i] + (to[i] - from[i]) * t;
    return o;
}

/* Clips a triangle at the near plane (z + w >= 0 and w > 1e-5) and those of glClipPlanef. */
static void submit_tri(const ClipVert *v0, const ClipVert *v1, const ClipVert *v2) {
    ClipVert shapes[2][3 + 1 + CLIP_PLANES];
    ClipVert *in = shapes[0], *out = shapes[1];
    int n = 3;
    in[0] = *v0; in[1] = *v1; in[2] = *v2;
    for (int plane = -1; plane < CLIP_PLANES && n >= 3; plane++) {
        if (plane >= 0 && !(now.clips >> plane & 1)) continue;
        int count = 0;
        for (int i = 0; i < n; i++) {
            const ClipVert *a = &in[i], *b = &in[(i + 1) % n];
            float da = plane < 0 ? a->z + a->w : a->clip[plane];
            float db = plane < 0 ? b->z + b->w : b->clip[plane];
            int ina = da >= 0.0f && (plane >= 0 || a->w > 1e-5f);
            int inb = db >= 0.0f && (plane >= 0 || b->w > 1e-5f);
            if (ina) out[count++] = *a;
            if (ina != inb) out[count++] = lerp_vert(a, b, da / (da - db));
        }
        ClipVert *swap = in;
        in = out;
        out = swap;
        n = count;
    }
    for (int i = 2; i < n; i++) raster_tri_clipped(&in[0], &in[i - 1], &in[i]);
}

/* One pixel of a point or a line. */
static void submit_pixel(int x, int y, const ClipVert *at) {
    if (x < 0 || y < 0 || x >= gl.fb_w || y >= gl.fb_h) return;
    if (gl.scissor_on) {
        int up = gl.fb_h - 1 - y;
        if (x < gl.sc_x || x >= gl.sc_x + gl.sc_w || up < gl.sc_y || up >= gl.sc_y + gl.sc_h) return;
    }
    size_t place = (size_t)y * (size_t)gl.fb_w + (size_t)x;
    float *depth = gl.zb ? gl.zb + place : NULL;
    float z = 0.5f * (at->z / at->w * (gl.depth_far - gl.depth_near) + gl.depth_far + gl.depth_near);
    if (gl.depth_test && depth && !now.stencil && !depth_pass(z, *depth)) return;
    const GlTex *tex = now.tex[0];
    int write_color = gl.color_mask[0] | gl.color_mask[1] | gl.color_mask[2];
    if (now.more) {
        const float where[UNITS][2] = { { at->u, at->v }, { at->u1, at->v1 }, { at->u2, at->v2 } };
        shade_more(gl.fb + place, depth, write_color, z, where, at->eye_z, &at->r);
        return;
    }
    shade(gl.fb + place, depth, tex, write_color, z, at->u, at->v, at->eye_z, at->r, at->g, at->b, at->a);
}

/* How far a vertex is inside of one of the six sides of the visible space, or of a plane. */
#define SIDES (now.clips ? 6 + CLIP_PLANES : 6)
static inline float inside(const ClipVert *v, int side) {
    if (side >= 6) return v->clip[side - 6];
    float at = side < 2 ? v->x : side < 4 ? v->y : v->z;
    return v->w + (side & 1 ? at : -at);
}

static inline float screen_x(const ClipVert *v) {
    return (float)gl.vp_x + (v->x / v->w + 1.0f) * 0.5f * (float)gl.vp_w;
}

static inline float screen_y(const ClipVert *v) {
    return (float)gl.fb_h - ((float)gl.vp_y + (v->y / v->w + 1.0f) * 0.5f * (float)gl.vp_h);
}

static void submit_point(const ClipVert *v) {
    for (int side = 0; side < SIDES; side++) if (inside(v, side) < 0.0f) return;
    if (v->w <= 1e-5f) return;
    float x = screen_x(v), y = screen_y(v);
    if (!now.more || v->size <= 1.0f) {
        ClipVert dot = *v;
        if (now.more && gl.sprites) {
            if (gl.units[0].sprite) dot.u = dot.v = 0.5f;
            if (gl.units[1].sprite) dot.u1 = dot.v1 = 0.5f;
            if (gl.units[2].sprite) dot.u2 = dot.v2 = 0.5f;
        }
        submit_pixel((int)floorf(x), (int)floorf(y), &dot);
        return;
    }
    /* A square, over which a sprite shows its whole texture. */
    float left = x - v->size * 0.5f, top = y - v->size * 0.5f;
    int x0 = (int)ceilf(left - 0.5f), x1 = (int)ceilf(left + v->size - 0.5f);
    int y0 = (int)ceilf(top - 0.5f), y1 = (int)ceilf(top + v->size - 0.5f);
    if (x0 < 0) x0 = 0;
    if (y0 < 0) y0 = 0;
    if (x1 > gl.fb_w) x1 = gl.fb_w;
    if (y1 > gl.fb_h) y1 = gl.fb_h;
    ClipVert dot = *v;
    for (int py = y0; py < y1; py++) {
        for (int px = x0; px < x1; px++) {
            if (gl.sprites) {
                float s = ((float)px + 0.5f - left) / v->size, t = ((float)py + 0.5f - top) / v->size;
                if (gl.units[0].sprite) { dot.u = s; dot.v = t; }
                if (gl.units[1].sprite) { dot.u1 = s; dot.v1 = t; }
                if (gl.units[2].sprite) { dot.u2 = s; dot.v2 = t; }
            }
            submit_pixel(px, py, &dot);
        }
    }
}

/* A line one pixel wide, without the pixel where it ends. */
static void submit_line(const ClipVert *from, const ClipVert *to) {
    ClipVert a = *from, b = *to;
    for (int side = 0; side < SIDES; side++) {
        float da = inside(&a, side), db = inside(&b, side);
        if (da < 0.0f && db < 0.0f) return;
        if (da < 0.0f) a = lerp_vert(&a, &b, da / (da - db));
        else if (db < 0.0f) b = lerp_vert(&a, &b, da / (da - db));
    }
    if (a.w <= 1e-5f || b.w <= 1e-5f) return;
    float ax = screen_x(&a), ay = screen_y(&a), dx = screen_x(&b) - ax, dy = screen_y(&b) - ay;
    int flat = fabsf(dx) >= fabsf(dy);
    float start = flat ? ax : ay, length = flat ? dx : dy;
    if (length == 0.0f) return;
    int step = length > 0.0f ? 1 : -1;
    /* The pixels whose middle lies on the way; numbers are not exact, so a little earlier too. */
    const float slack = 0.02f;
    int first = step > 0 ? (int)ceilf(start - 0.5f - slack) : (int)floorf(start - 0.5f + slack);
    int count = (int)ceilf(fabsf(length) + slack) + 1;
    for (int i = 0; i < count; i++) {
        int at = first + i * step;
        float part = ((float)at + 0.5f - start) / length;
        if (part * fabsf(length) >= fabsf(length) - slack) break;
        ClipVert v = lerp_vert(&a, &b, clamp01(part));
        float across = flat ? ay + dy * part : ax + dx * part;
        int other = (int)floorf(across + 0.001f);
        submit_pixel(flat ? at : other, flat ? other : at, &v);
    }
}

static inline int read_index(const uint8_t *from, int k, GLenum type) {
    if (type == GL_UNSIGNED_BYTE) return from[k];
    if (type == GL_UNSIGNED_INT) return (int)((const uint32_t *)from)[k];
    return ((const uint16_t *)from)[k];
}

static void draw_indexed(GLenum mode, GLsizei count, int base,
                         const void *indices, GLenum idx_type) {
    if (!gl.fb || !gl.va_pos.enabled || count <= 0) return;
    const uint8_t *ebuf = NULL;
    /* No type: the vertices come in their own order, whatever buffer is bound. */
    if (idx_type && (indices || gl.bound_ebo > 0)) {
        if (gl.bound_ebo > 0 && gl.bound_ebo < MAX_BUFFERS && gl.buffers[gl.bound_ebo].data) {
            ebuf = gl.buffers[gl.bound_ebo].data + (uintptr_t)indices;
        } else {
            ebuf = (const uint8_t *)indices;
        }
    }
    look_at_state(mode);
    if (gl.host == 1 && host_draw(mode, count, base, ebuf, idx_type)) return;
    /* The other side may have been lost just now, and the processor can do more. */
    look_at_state(mode);
    if (now.stencil && !gl.sb) {
        size_t size = (size_t)gl.fb_w * (size_t)gl.fb_h;
        gl.sb = malloc(size);
        if (!gl.sb) { fault(GL_OUT_OF_MEMORY); return; }
        memset(gl.sb, (int)gl.clear_stencil, size);
    }

    const Mat4 *mv = &gl.mv[gl.mv_top];
    Mat4 mvp = mat_mul(&gl.proj[gl.proj_top], mv);

    #define GET_IDX(k) (ebuf \
        ? read_index(ebuf, (k), idx_type) \
        : (base + (k)))

    if (mode == GL_TRIANGLES) {
        for (int i = 0; i + 2 < count; i += 3) {
            ClipVert a = fetch_vertex(GET_IDX(i), mv, &mvp);
            ClipVert b = fetch_vertex(GET_IDX(i + 1), mv, &mvp);
            ClipVert c = fetch_vertex(GET_IDX(i + 2), mv, &mvp);
            submit_tri(&a, &b, &c);
        }
    } else if (mode == GL_QUADS) {
        for (int i = 0; i + 3 < count; i += 4) {
            ClipVert a = fetch_vertex(GET_IDX(i), mv, &mvp);
            ClipVert b = fetch_vertex(GET_IDX(i + 1), mv, &mvp);
            ClipVert c = fetch_vertex(GET_IDX(i + 2), mv, &mvp);
            ClipVert d = fetch_vertex(GET_IDX(i + 3), mv, &mvp);
            submit_tri(&a, &b, &c);
            submit_tri(&a, &c, &d);
        }
    } else if (mode == GL_TRIANGLE_STRIP && count >= 3) {
        ClipVert v0 = fetch_vertex(GET_IDX(0), mv, &mvp);
        ClipVert v1 = fetch_vertex(GET_IDX(1), mv, &mvp);
        for (int i = 2; i < count; i++) {
            ClipVert v2 = fetch_vertex(GET_IDX(i), mv, &mvp);
            if (i & 1) submit_tri(&v1, &v0, &v2);
            else submit_tri(&v0, &v1, &v2);
            v0 = v1;
            v1 = v2;
        }
    } else if (mode == GL_TRIANGLE_FAN && count >= 3) {
        ClipVert v0 = fetch_vertex(GET_IDX(0), mv, &mvp);
        ClipVert v1 = fetch_vertex(GET_IDX(1), mv, &mvp);
        for (int i = 2; i < count; i++) {
            ClipVert v2 = fetch_vertex(GET_IDX(i), mv, &mvp);
            submit_tri(&v0, &v1, &v2);
            v1 = v2;
        }
    } else if (mode == GL_POINTS) {
        for (int i = 0; i < count; i++) {
            ClipVert v = fetch_vertex(GET_IDX(i), mv, &mvp);
            submit_point(&v);
        }
    } else if (mode == GL_LINES) {
        for (int i = 0; i + 1 < count; i += 2) {
            ClipVert a = fetch_vertex(GET_IDX(i), mv, &mvp);
            ClipVert b = fetch_vertex(GET_IDX(i + 1), mv, &mvp);
            submit_line(&a, &b);
        }
    } else if ((mode == GL_LINE_STRIP || mode == GL_LINE_LOOP) && count >= 2) {
        ClipVert first = fetch_vertex(GET_IDX(0), mv, &mvp), last = first;
        for (int i = 1; i < count; i++) {
            ClipVert next = fetch_vertex(GET_IDX(i), mv, &mvp);
            submit_line(&last, &next);
            last = next;
        }
        if (mode == GL_LINE_LOOP) submit_line(&last, &first);
    }
    #undef GET_IDX
}

void glDrawArrays(GLenum mode, GLint first, GLsizei count) {
    gl_ensure_init();
    draw_indexed(mode, count, first, NULL, 0);
}

void glDrawElements(GLenum mode, GLsizei count, GLenum type, const GLvoid *indices) {
    gl_ensure_init();
    draw_indexed(mode, count, 0, indices, type);
}

/* ---- Drawing by the computer of this virtual machine ---- */

static void host_lost(void) {
    gl.host = -1;
    delta_host3d_close();
}

/* Copies the finished picture to the memory of delta_gl_set_framebuffer. */
void delta_gl_finish(void) {
    if (gl.host != 1 || !gl.host_drawn || !gl.fb) return;
    gl.host_drawn = 0;
    uint32_t count = (uint32_t)gl.fb_w * (uint32_t)gl.fb_h;
    const uint32_t *picture = delta_host3d_picture(count);
    if (picture) memcpy(gl.fb, picture, (size_t)count * 4);
    else host_lost();
}

/* Makes everything ready for a picture of this size. */
static void host_begin(void) {
    if (gl.host < 0 || !gl.fb || gl.fb_w <= 0 || gl.fb_h <= 0) return;
    if (gl.host == 0) {
        const char *software = getenv("LIBGL_ALWAYS_SOFTWARE");
        if (software && strcmp(software, "1") == 0) { gl.host = -1; return; }
    }
    int count = gl.fb_w * gl.fb_h;
    if (gl.host == 0 || count > gl.host_pixels) {
        if (gl.host == 1) delta_host3d_close();
        /* Some more, because windows grow step by step. */
        int room = count + count / 4;
        if (!delta_host3d_open((uint32_t)room)) { host_lost(); return; }
        gl.host = 1;
        gl.host_features = delta_host3d_features();
        gl.host_pixels = room;
        gl.host_w = gl.host_h = 0;
        for (int i = 0; i < MAX_TEXTURES; i++) gl.textures[i].known = 0;
        for (int i = 0; i < MAX_BUFFERS; i++) gl.buffers[i].known = 0;
        delta_host3d_before_present(delta_gl_finish);
    }
    if (gl.host_w != gl.fb_w || gl.host_h != gl.fb_h) {
        uint32_t *words = delta_host3d_command(HOST_TARGET, 2);
        if (!words) { host_lost(); return; }
        words[0] = (uint32_t)(gl.host_w = gl.fb_w);
        words[1] = (uint32_t)(gl.host_h = gl.fb_h);
    }
}

static inline uint32_t bits(float value) {
    uint32_t out;
    memcpy(&out, &value, 4);
    return out;
}

static void host_clear(GLbitfield mask, uint32_t color, int x0, int y0, int x1, int y1) {
    if (x1 <= x0 || y1 <= y0) return;
    uint32_t what = (mask & GL_COLOR_BUFFER_BIT ? 1u : 0u) | (mask & GL_DEPTH_BUFFER_BIT ? 2u : 0u);
    int stencil = (mask & GL_STENCIL_BUFFER_BIT) && (gl.host_features & HOST_MORE);
    if (stencil) what |= 4u;
    if (!what) return;
    uint32_t *words = delta_host3d_command(HOST_CLEAR, stencil ? 8 : 7);
    if (!words) { host_lost(); return; }
    words[0] = what;
    words[1] = 0xFF000000u | color;
    words[2] = bits(gl.clear_depth);
    words[3] = (uint32_t)x0;
    words[4] = (uint32_t)y0;
    words[5] = (uint32_t)(x1 - x0);
    words[6] = (uint32_t)(y1 - y0);
    if (stencil) words[7] = gl.clear_stencil;
    gl.host_drawn = 1;
}

static int host_bytes(uint32_t name, const uint8_t *data, size_t from, size_t to) {
    while (from < to) {
        size_t part = to - from < HOST_HALF / 4 ? to - from : HOST_HALF / 4;
        uint32_t *words = delta_host3d_command(HOST_BUFFER_DATA, 3 + (uint32_t)((part + 3) / 4));
        if (!words) return 0;
        words[0] = name;
        words[1] = (uint32_t)from;
        words[2] = (uint32_t)part;
        memcpy(words + 3, data + from, part);
        from += part;
    }
    return 1;
}

static int host_new_buffer(uint32_t name, const uint8_t *data, size_t size) {
    uint32_t *words = delta_host3d_command(HOST_BUFFER, 2);
    if (!words) return 0;
    words[0] = name;
    words[1] = (uint32_t)size;
    return host_bytes(name, data, 0, size);
}

/* Sends what has changed in a buffer. */
static int host_buffer(GLuint id) {
    GlBuf *b = &gl.buffers[id];
    int fine = 1;
    if (!b->known) fine = host_new_buffer(id, b->data, b->size);
    else if (b->dirty_from < b->dirty_to) fine = host_bytes(id, b->data, b->dirty_from, b->dirty_to);
    b->known = 1;
    b->dirty_from = b->dirty_to = 0;
    return fine;
}

/* How it looks larger and smaller: bits for smooth, smaller pictures, smooth ones, and in between. */
static uint32_t host_filter(const GlTex *t) {
    uint32_t out = t->mag_filter == GL_LINEAR;
    if (!(gl.host_features & HOST_MORE) || t->min_filter < GL_NEAREST_MIPMAP_NEAREST) return out;
    out |= 2;
    if (t->min_filter == GL_LINEAR_MIPMAP_NEAREST || t->min_filter == GL_LINEAR_MIPMAP_LINEAR) out |= 4;
    if (t->min_filter >= GL_NEAREST_MIPMAP_LINEAR) out |= 8;
    return out;
}

static int host_texture(GLuint id) {
    GlTex *t = &gl.textures[id];
    int mips = (host_filter(t) & 2) != 0;
    if (!t->known || t->known_mips < mips) {
        uint32_t *words = delta_host3d_command(HOST_TEXTURE, mips ? 4 : 3);
        if (words && mips) words[3] = 1;
        t->known_mips = mips;
        if (!words) return 0;
        words[0] = id;
        words[1] = (uint32_t)t->width;
        words[2] = (uint32_t)t->height;
        t->known = 1;
        t->dirty_from = 0;
        t->dirty_to = t->height;
    }
    int most = HOST_HALF / 8 / t->width;
    if (most < 1) most = 1;
    for (int y = t->dirty_from; y < t->dirty_to;) {
        int rows = t->dirty_to - y < most ? t->dirty_to - y : most;
        size_t count = (size_t)rows * (size_t)t->width;
        uint32_t *words = delta_host3d_command(HOST_TEXELS, 3 + (uint32_t)count);
        if (!words) return 0;
        words[0] = id;
        words[1] = (uint32_t)y;
        words[2] = (uint32_t)rows;
        memcpy(words + 3, t->pixels + (size_t)y * (size_t)t->width, count * 4);
        y += rows;
    }
    t->dirty_from = t->dirty_to = 0;
    return 1;
}

/* Memory of the program that goes with a drawing. */
typedef struct {
    const uint8_t *data;
    size_t size;
    uint32_t from, at;
} HostPart;

static void numbers(uint32_t *to, const float *from, int count) { memcpy(to, from, (size_t)count * 4); }

/* The words of a drawing with more, except its arrays. */
static void host_more(uint32_t *w, GLenum mode) {
    uint32_t *lights = w + MORE_LIGHTS;
    uint32_t count = 0;
    if (now.lit) {
        for (int i = 0; i < LIGHTS; i++) {
            if (gl.lights[i].on) numbers(lights + MORE_LIGHT * count++, gl.lights[i].place, MORE_LIGHT);
        }
    }
    w[MORE_LIGHT_COUNT] = count;
    w[MORE_SWITCHES] = (now.lit ? 1u : 0) | (gl.color_material ? 2u : 0)
                     | (gl.normalize || gl.rescale ? 4u : 0) | (now.two_sides ? 8u : 0)
                     | (now.stencil ? 16u : 0) | (gl.offset_on && mode >= GL_TRIANGLES ? 32u : 0)
                     | (uint32_t)now.clips << 8;
    numbers(w + MORE_VIEWED, gl.mv[gl.mv_top].m, 16);
    numbers(w + MORE_NORMALS, now.normals, 9);
    numbers(w + MORE_MATERIAL, gl.material.ambient, 17);
    numbers(w + MORE_SCENE, gl.scene, 4);
    w[MORE_NORMAL_NOW] = bits(gl.cur_nx);
    w[MORE_NORMAL_NOW + 1] = bits(gl.cur_ny);
    w[MORE_NORMAL_NOW + 2] = bits(gl.cur_nz);
    numbers(w + MORE_CLIPS, gl.clip[0], 4 * CLIP_PLANES);
    const uint32_t stencil[7] = {
        gl.stencil_func, gl.stencil_ref, gl.stencil_read, gl.stencil_write, gl.stencil_fail,
        gl.stencil_hidden, gl.stencil_pass,
    };
    memcpy(w + MORE_STENCIL, stencil, sizeof stencil);
    w[MORE_OFFSET] = bits(gl.offset_factor);
    w[MORE_OFFSET + 1] = bits(gl.offset_units);
    w[MORE_POINT] = bits(gl.point_size);
    w[MORE_POINT + 1] = bits(gl.point_min);
    w[MORE_POINT + 2] = bits(gl.point_max);
    numbers(w + MORE_POINT + 3, gl.point_fade, 3);
    for (int i = 0; i < UNITS; i++) {
        const Unit *u = &gl.units[i];
        const GlTex *t = now.tex[i];
        uint32_t *to = w + MORE_UNITS + i * MORE_UNIT;
        memset(to, 0, MORE_UNIT * 4);
        if (!t) continue;
        const float *m = u->matrix[u->top].m;
        const float rows[6] = { m[0], m[4], m[12], m[1], m[5], m[13] };
        to[0] = 1u | (gl.sprites && u->sprite ? 2u : 0);
        to[1] = u->bound;
        to[2] = (uint32_t)t->wrap_s;
        to[3] = (uint32_t)t->wrap_t;
        to[4] = host_filter(t);
        numbers(to + 5, rows, 6);
        to[11] = now.mix[i][0];
        to[12] = now.mix[i][1];
        numbers(to + 13, u->color, 4);
        numbers(to + 17, u->scale, 2);
        to[19] = bits(u->s);
        to[20] = bits(u->t);
    }
}

/* Returns 0 if the processor must draw this. */
static int host_draw(GLenum mode, GLsizei count, int base, const uint8_t *indices, GLenum type) {
    static uint16_t *wide;
    static int wide_room;
    if (gl.vp_w <= 0 || gl.vp_h <= 0) return 1;
    if (mode > GL_QUADS) return 1;
    if (mode >= GL_TRIANGLES && gl.cull_face && gl.cull_mode == GL_FRONT_AND_BACK) return 1;
    uint32_t index_size = !indices ? 0 : type == GL_UNSIGNED_INT ? 4 : 2;
    HostPart parts[7];
    int part_count = 0;

    uint32_t index_from = HOST_NONE, index_at = 0;
    int index_part = -1;
    if (indices) {
        const GlBuf *ebo = gl.bound_ebo > 0 ? &gl.buffers[gl.bound_ebo] : NULL;
        size_t size = (size_t)count * (type == GL_UNSIGNED_BYTE ? 1 : index_size);
        if (ebo && ebo->data) {
            size_t at = (size_t)(indices - ebo->data);
            if (at > ebo->size || size > ebo->size - at) return 1;
            if (type != GL_UNSIGNED_BYTE && at % index_size == 0) {
                if (!host_buffer(gl.bound_ebo)) { host_lost(); return 0; }
                index_from = gl.bound_ebo;
                index_at = (uint32_t)at;
            }
        }
        if (index_from == HOST_NONE) {
            const uint8_t *data = indices;
            if (type == GL_UNSIGNED_BYTE) {
                if (count > wide_room) {
                    free(wide);
                    wide = malloc((size_t)count * 2);
                    wide_room = wide ? count : 0;
                    if (!wide) return 0;
                }
                for (int i = 0; i < count; i++) wide[i] = indices[i];
                data = (const uint8_t *)wide;
            }
            index_part = part_count;
            parts[part_count++] = (HostPart){ data, (size_t)count * index_size, HOST_INLINE, 0 };
        }
    }

    const ArrayPtr *arrays[6] = {
        &gl.va_pos, &gl.units[0].array, &gl.va_col, &gl.va_nrm, &gl.units[1].array, &gl.units[2].array,
    };
    const int needed[6] = {
        1, now.tex[0] != NULL, !only_texture(), now.lit, now.tex[1] != NULL, now.tex[2] != NULL,
    };
    uint32_t places[6][5];
    int lowest = -1, highest = -1;
    for (int i = 0; i < 6; i++) {
        const ArrayPtr *a = arrays[i];
        uint32_t *place = places[i];
        place[0] = HOST_NONE;
        place[1] = place[2] = place[3] = place[4] = 0;
        if (!a->enabled || !needed[i]) continue;
        size_t size = (size_t)a->size * (size_t)type_bytes(a->type);
        size_t stride = a->stride ? (size_t)a->stride : size;
        place[2] = (uint32_t)stride;
        place[3] = a->type;
        place[4] = (uint32_t)a->size;
        if (a->vbo > 0 && gl.buffers[a->vbo].data) {
            if (!host_buffer(a->vbo)) { host_lost(); return 0; }
            place[0] = a->vbo;
            place[1] = (uint32_t)(uintptr_t)a->ptr;
            continue;
        }
        if (!a->ptr) continue;
        if (lowest < 0) {
            lowest = base;
            highest = base + count - 1;
            if (indices) {
                lowest = INT32_MAX;
                highest = 0;
                for (int k = 0; k < count; k++) {
                    int index = read_index(indices, k, type);
                    if (index < lowest) lowest = index;
                    if (index > highest) highest = index;
                }
            }
            if (lowest < 0) return 1;
        }
        const uint8_t *first = (const uint8_t *)a->ptr + (size_t)lowest * stride;
        size = (size_t)(highest - lowest) * stride + size;
        /* Arrays that lie in each other go only once. */
        int found = -1;
        for (int k = index_part + 1; k < part_count; k++) {
            if (first >= parts[k].data && first < parts[k].data + stride
                && first + size <= parts[k].data + parts[k].size + stride) {
                size_t needed = (size_t)(first - parts[k].data) + size;
                if (needed > parts[k].size) parts[k].size = needed;
                found = k;
            }
        }
        if (found < 0) {
            found = part_count;
            parts[part_count++] = (HostPart){ first, size, HOST_INLINE, 0 };
        }
        /* The part of the array for now, and where vertex 0 is compared with it. */
        place[0] = (uint32_t)found;
        place[1] = (uint32_t)(size_t)(first - parts[found].data) - (uint32_t)((size_t)lowest * stride);
        place[3] |= 0x80000000u;
    }

    for (int i = 0; i <= now.last_unit; i++) {
        if (now.tex[i] && !host_texture(gl.units[i].bound)) { host_lost(); return 0; }
    }
    const GlTex *t = now.tex[0];

    uint32_t words_needed = now.more ? MORE_WORDS : DRAW_WORDS;
    for (int i = 0; i < part_count; i++) {
        if (parts[i].size > HOST_HALF / 8) {
            parts[i].from = MAX_BUFFERS + (uint32_t)i;
            if (!host_new_buffer(parts[i].from, parts[i].data, parts[i].size)) {
                host_lost();
                return 0;
            }
        } else {
            parts[i].at = words_needed * 4;
            words_needed += (uint32_t)((parts[i].size + 3) / 4);
        }
    }
    if (index_part >= 0) {
        index_from = parts[index_part].from;
        index_at = parts[index_part].at;
    }
    uint32_t *w = delta_host3d_command(now.more ? HOST_DRAW_MORE : HOST_DRAW, words_needed);
    if (!w) { host_lost(); return 0; }
    for (int i = 0; i < part_count; i++) {
        if (parts[i].from == HOST_INLINE) {
            memcpy((uint8_t *)w + parts[i].at, parts[i].data, parts[i].size);
        }
    }

    const Mat4 *mv = &gl.mv[gl.mv_top], *tm = &gl.units[0].matrix[gl.units[0].top];
    Mat4 mvp = mat_mul(&gl.proj[gl.proj_top], mv);
    w[0] = mode;
    w[1] = (uint32_t)count;
    w[2] = index_size;
    w[3] = index_from;
    w[4] = index_at;
    w[5] = indices ? 0 : (uint32_t)base;
    for (int i = 0; i < (now.more ? 6 : 3); i++) {
        if (places[i][0] != HOST_NONE && places[i][3] & 0x80000000u) {
            const HostPart *part = &parts[places[i][0]];
            places[i][0] = part->from;
            places[i][1] += part->at;
            places[i][3] &= 0x7FFFFFFFu;
        }
        memcpy(w + (i < 3 ? 6 + i * 5 : MORE_NORMAL + (i - 3) * 5), places[i], sizeof places[i]);
    }
    w[21] = (gl.depth_test ? 1u : 0) | (gl.depth_test && gl.depth_mask ? 2u : 0)
          | (gl.cull_face ? 4u : 0) | (gl.blend_on ? 8u : 0) | (gl.alpha_test ? 16u : 0)
          | (t ? 32u : 0) | (gl.fog_on ? 64u : 0) | (gl.scissor_on ? 128u : 0)
          | (gl.color_mask[0] ? 256u : 0) | (gl.color_mask[1] ? 512u : 0)
          | (gl.color_mask[2] ? 1024u : 0);
    w[22] = gl.depth_func;
    w[23] = gl.cull_mode;
    w[24] = gl.front_face;
    w[25] = gl.blend_src;
    w[26] = gl.blend_dst;
    w[27] = gl.alpha_func;
    w[28] = bits(gl.alpha_ref);
    w[29] = t ? gl.units[0].bound : 0;
    w[30] = t ? (uint32_t)t->wrap_s : 0;
    w[31] = t ? (uint32_t)t->wrap_t : 0;
    w[32] = t ? host_filter(t) : 0;
    w[33] = (uint32_t)gl.vp_x;
    w[34] = (uint32_t)(gl.fb_h - (gl.vp_y + gl.vp_h));
    w[35] = (uint32_t)gl.vp_w;
    w[36] = (uint32_t)gl.vp_h;
    w[37] = bits(gl.depth_near);
    w[38] = bits(gl.depth_far);
    w[39] = (uint32_t)gl.sc_x;
    w[40] = (uint32_t)(gl.fb_h - (gl.sc_y + gl.sc_h));
    w[41] = (uint32_t)gl.sc_w;
    w[42] = (uint32_t)gl.sc_h;
    w[43] = gl.fog_mode;
    w[44] = bits(gl.fog_density);
    w[45] = bits(gl.fog_start);
    w[46] = bits(gl.fog_end);
    memcpy(w + 47, gl.fog_color, 12);
    int plain = only_texture();
    w[50] = bits(plain ? 1.0f : gl.cur_r);
    w[51] = bits(plain ? 1.0f : gl.cur_g);
    w[52] = bits(plain ? 1.0f : gl.cur_b);
    w[53] = bits(plain && t && t->alpha ? 1.0f : gl.cur_a);
    memcpy(w + 54, mvp.m, 64);
    for (int i = 0; i < 4; i++) w[70 + i] = bits(mv->m[2 + i * 4]);
    w[74] = bits(tm->m[0]); w[75] = bits(tm->m[4]); w[76] = bits(tm->m[12]);
    w[77] = bits(tm->m[1]); w[78] = bits(tm->m[5]); w[79] = bits(tm->m[13]);
    if (now.more) host_more(w, mode);
    gl.host_drawn = 1;
    return 1;
}

/* ---- Functions by name ---- */

void *delta_gl_get_proc(const char *name) {
    #define P(function) { #function, (void (*)(void))function },
    static const struct { const char *name; void (*function)(void); } all[] = {
    P(glAlphaFunc) P(glBindBuffer) P(glBindTexture) P(glBlendFunc) P(glBlendFuncSeparateOES)
    P(glBufferData) P(glBufferSubData) P(glClear) P(glClearColor) P(glClearDepthf) P(glColor4f)
    P(glColor4ub) P(glColorMask) P(glColorPointer) P(glCullFace) P(glDeleteBuffers)
    P(glDeleteTextures) P(glDepthFunc) P(glDepthMask) P(glDepthRange) P(glDepthRangef) P(glDisable)
    P(glDisableClientState) P(glDrawArrays) P(glDrawElements) P(glEnable) P(glEnableClientState)
    P(glFinish) P(glFlush) P(glFogf) P(glFogfv) P(glFogi) P(glFogx) P(glFrontFace) P(glFrustum)
    P(glFrustumf) P(glGenBuffers) P(glGenTextures) P(glGetError) P(glGetFloatv) P(glGetIntegerv)
    P(glGetString) P(glHint) P(glIsEnabled) P(glLightModelf) P(glLightModelfv) P(glLightfv)
    P(glLineWidth) P(glLoadIdentity) P(glLoadMatrixf) P(glMatrixMode) P(glMultMatrixf) P(glNormal3f)
    P(glNormalPointer) P(glOrtho) P(glOrthof) P(glPixelStorei) P(glPointSize) P(glPolygonOffset)
    P(glPopMatrix) P(glPushMatrix) P(glReadPixels) P(glRotatef) P(glScalef) P(glScissor)
    P(glShadeModel) P(glStencilFunc) P(glStencilMask) P(glStencilOp) P(glTexCoordPointer)
    P(glTexEnvf) P(glTexEnvi) P(glTexImage2D) P(glTexParameterf) P(glTexParameterfv)
    P(glTexParameteri) P(glTexParameteriv) P(glTexSubImage2D) P(glTranslatef) P(glVertexPointer)
    P(glViewport) P(glActiveTexture) P(glClearStencil) P(glClientActiveTexture) P(glClipPlanef)
    P(glGetLightfv) P(glGetMaterialfv) P(glIsBuffer) P(glIsTexture) P(glLightf) P(glMaterialf)
    P(glMaterialfv) P(glMultiTexCoord4f) P(glPointParameterf) P(glPointParameterfv) P(glTexEnvfv)
    };
    #undef P
    for (size_t i = 0; i < sizeof all / sizeof all[0]; i++) {
        if (strcmp(all[i].name, name) == 0) return (void *)(uintptr_t)all[i].function;
    }
    return NULL;
}
