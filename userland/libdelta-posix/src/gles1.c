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

/* Commands of `host_3d` in userland/delta-abi/src/lib.rs, and places of the words of a drawing. */
enum {
    HOST_TARGET = 1, HOST_CLEAR, HOST_TEXTURE, HOST_TEXELS, HOST_DELETE_TEXTURE, HOST_BUFFER,
    HOST_BUFFER_DATA, HOST_DELETE_BUFFER, HOST_READ, HOST_DRAW,
    HOST_HALF = 2 << 20,
    DRAW_WORDS = 80
};
#define HOST_NONE   0xFFFFFFFFu
#define HOST_INLINE 0xFFFFFFFEu

typedef struct { float m[16]; } Mat4;

typedef struct {
    int used;
    int width, height;
    int wrap_s, wrap_t;
    int smooth;
    int alpha; /* the format has transparency */
    uint32_t *pixels; /* 0xAARRGGBB */
    /* What the other computer of host3d has: whether it exists there, and rows that changed. */
    int known, dirty_from, dirty_to;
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

typedef struct {
    float x, y, z, w;
    float u, v;
    float r, g, b, a;
    float eye_z;
} ClipVert;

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
    int tex2d_on;
    int fog_on;
    GLenum fog_mode;
    float fog_start, fog_end, fog_density;
    float fog_color[4];
    int color_mask[4];
    int lighting_on;
    GLenum tex_mode; /* of glTexEnv */
    int unpack_alignment, unpack_row;
    GLenum error;

    float cur_r, cur_g, cur_b, cur_a;
    float cur_nx, cur_ny, cur_nz;

    GLenum matrix_mode;
    Mat4 mv[MAX_MV_STACK];
    int mv_top;
    Mat4 proj[MAX_PROJ_STACK];
    int proj_top;
    Mat4 tex[MAX_TEX_STACK];
    int tex_top;

    ArrayPtr va_pos, va_tex, va_col, va_nrm;
    GLuint bound_tex;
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
} gl;

extern int delta_host3d_open(uint32_t pixels);
extern void delta_host3d_close(void);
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
    gl.tex_mode = GL_MODULATE;
    gl.unpack_alignment = 4;
    mat_ident(&gl.mv[0]);
    mat_ident(&gl.proj[0]);
    mat_ident(&gl.tex[0]);
}

void delta_gl_set_framebuffer(uint32_t *pixels, int width, int height) {
    gl_ensure_init();
    /* What was drawn belongs to the old memory. */
    if (gl.fb != pixels || gl.fb_w != width || gl.fb_h != height) delta_gl_finish();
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
    memset(&gl, 0, sizeof gl);
}

/* Keeps the first error for glGetError. */
static void fault(GLenum error) {
    if (gl.error == GL_NO_ERROR) gl.error = error;
}

static Mat4 *cur_mat(void) {
    gl_ensure_init();
    if (gl.matrix_mode == GL_PROJECTION) return &gl.proj[gl.proj_top];
    if (gl.matrix_mode == GL_TEXTURE) return &gl.tex[gl.tex_top];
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
    switch (cap) {
        case GL_DEPTH_TEST:   return &gl.depth_test;
        case GL_CULL_FACE:    return &gl.cull_face;
        case GL_BLEND:        return &gl.blend_on;
        case GL_ALPHA_TEST:   return &gl.alpha_test;
        case GL_TEXTURE_2D:   return &gl.tex2d_on;
        case GL_FOG:          return &gl.fog_on;
        case GL_SCISSOR_TEST: return &gl.scissor_on;
        case GL_LIGHTING:     return &gl.lighting_on;
        default:              return NULL;
    }
}

void glEnable(GLenum cap) {
    int *on = switch_of(cap);
    if (on) *on = 1;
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
    else if (array == GL_TEXTURE_COORD_ARRAY) gl.va_tex.enabled = 1;
    else if (array == GL_COLOR_ARRAY) gl.va_col.enabled = 1;
    else if (array == GL_NORMAL_ARRAY) gl.va_nrm.enabled = 1;
}

void glDisableClientState(GLenum array) {
    gl_ensure_init();
    if (array == GL_VERTEX_ARRAY) gl.va_pos.enabled = 0;
    else if (array == GL_TEXTURE_COORD_ARRAY) gl.va_tex.enabled = 0;
    else if (array == GL_COLOR_ARRAY) gl.va_col.enabled = 0;
    else if (array == GL_NORMAL_ARRAY) gl.va_nrm.enabled = 0;
}

void glClearColor(GLclampf r, GLclampf g, GLclampf b, GLclampf a) {
    gl_ensure_init();
    gl.clear_r = r; gl.clear_g = g; gl.clear_b = b; gl.clear_a = a;
}

void glClearDepthf(GLclampf depth) { gl_ensure_init(); gl.clear_depth = depth; }

void glClear(GLbitfield mask) {
    gl_ensure_init();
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
void glPointSize(GLfloat size) { (void)size; }
void glPolygonOffset(GLfloat factor, GLfloat units) { (void)factor; (void)units; }
void glStencilFunc(GLenum f, GLint r, GLuint m) { (void)f; (void)r; (void)m; }
void glStencilMask(GLuint m) { (void)m; }
void glStencilOp(GLenum a, GLenum b, GLenum c) { (void)a; (void)b; (void)c; }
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
        case GL_EXTENSIONS: return (const GLubyte *)"GL_OES_blend_func_separate";
        default:            return (const GLubyte *)"";
    }
}

void glGetFloatv(GLenum pname, GLfloat *params) {
    gl_ensure_init();
    if (!params) return;
    if (pname == GL_MODELVIEW_MATRIX) memcpy(params, gl.mv[gl.mv_top].m, 16 * sizeof(float));
    else if (pname == GL_PROJECTION_MATRIX) memcpy(params, gl.proj[gl.proj_top].m, 16 * sizeof(float));
    else if (pname == GL_TEXTURE_MATRIX) memcpy(params, gl.tex[gl.tex_top].m, 16 * sizeof(float));
    else if (pname == GL_CURRENT_COLOR) {
        params[0] = gl.cur_r; params[1] = gl.cur_g; params[2] = gl.cur_b; params[3] = gl.cur_a;
    }
}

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
            case GL_TEXTURE_BINDING_2D: params[0] = (GLint)gl.bound_tex; break;
            case GL_MAX_TEXTURE_UNITS:  params[0] = 1; break;
            case GL_MAX_MODELVIEW_STACK_DEPTH:  params[0] = MAX_MV_STACK; break;
            case GL_MAX_PROJECTION_STACK_DEPTH: params[0] = MAX_PROJ_STACK; break;
            case GL_MAX_TEXTURE_STACK_DEPTH:    params[0] = MAX_TEX_STACK; break;
            default:                    params[0] = 0; break; /* no transparency, no stencil */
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
    } else if (gl.matrix_mode == GL_TEXTURE && gl.tex_top + 1 < MAX_TEX_STACK) {
        gl.tex[gl.tex_top + 1] = gl.tex[gl.tex_top];
        gl.tex_top++;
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
    else if (gl.matrix_mode == GL_TEXTURE && gl.tex_top > 0) gl.tex_top--;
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
}
void glColor4ub(GLubyte r, GLubyte g, GLubyte b, GLubyte a) {
    glColor4f(r / 255.0f, g / 255.0f, b / 255.0f, a / 255.0f);
}
void glNormal3f(GLfloat nx, GLfloat ny, GLfloat nz) {
    gl_ensure_init();
    gl.cur_nx = nx; gl.cur_ny = ny; gl.cur_nz = nz;
}
void glLightfv(GLenum light, GLenum pname, const GLfloat *params) { (void)light; (void)pname; (void)params; }
void glLightModelf(GLenum pname, GLfloat param) { (void)pname; (void)param; }
void glLightModelfv(GLenum pname, const GLfloat *params) { (void)pname; (void)params; }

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
            if (gl.bound_tex == id) gl.bound_tex = 0;
        }
    }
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
        gl.bound_tex = texture;
    }
}

void glTexParameteri(GLenum target, GLenum pname, GLint param) {
    (void)target;
    gl_ensure_init();
    GlTex *t = &gl.textures[gl.bound_tex];
    if (param == GL_CLAMP) param = GL_CLAMP_TO_EDGE;
    if (pname == GL_TEXTURE_WRAP_S) t->wrap_s = param;
    else if (pname == GL_TEXTURE_WRAP_T) t->wrap_t = param;
    /* Only the other computer has smooth pixels. */
    else if (pname == GL_TEXTURE_MAG_FILTER) t->smooth = param == GL_LINEAR;
}
void glTexParameterf(GLenum t, GLenum p, GLfloat v) { glTexParameteri(t, p, (GLint)v); }
void glTexParameteriv(GLenum t, GLenum p, const GLint *v) { if (v) glTexParameteri(t, p, v[0]); }
void glTexParameterfv(GLenum t, GLenum p, const GLfloat *v) { if (v) glTexParameterf(t, p, v[0]); }
void glTexEnvi(GLenum t, GLenum p, GLint v) {
    gl_ensure_init();
    if (t == GL_TEXTURE_ENV && p == GL_TEXTURE_ENV_MODE) gl.tex_mode = (GLenum)v;
}
void glTexEnvf(GLenum t, GLenum p, GLfloat v) { glTexEnvi(t, p, (GLint)v); }

/* GL_REPLACE: the picture without the color of the vertices. */
static int only_texture(void) {
    const GlTex *t = &gl.textures[gl.bound_tex];
    if (!gl.tex2d_on || gl.bound_tex == 0 || !t->pixels) return 0;
    return gl.tex_mode == GL_REPLACE || (gl.tex_mode == GL_DECAL && !t->alpha);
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
    GlTex *t = &gl.textures[gl.bound_tex];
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
    GlTex *t = &gl.textures[gl.bound_tex];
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
    gl.va_tex.size = size; gl.va_tex.type = type; gl.va_tex.stride = stride;
    gl.va_tex.ptr = ptr; gl.va_tex.vbo = gl.bound_vbo;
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
    if (gl.va_tex.enabled) {
        const uint8_t *tp = resolve_ptr(&gl.va_tex, idx, type_bytes(gl.va_tex.type));
        if (tp) {
            float tu = read_comp(tp, 0, gl.va_tex.type, 0);
            float tv = gl.va_tex.size >= 2 ? read_comp(tp, 1, gl.va_tex.type, 0) : 0.0f;
            const Mat4 *tm = &gl.tex[gl.tex_top];
            v.u = tm->m[0] * tu + tm->m[4] * tv + tm->m[12];
            v.v = tm->m[1] * tu + tm->m[5] * tv + tm->m[13];
        }
    }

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
        if (gl.textures[gl.bound_tex].alpha) v.a = 1.0f;
    }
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

/* Everything that happens to a pixel after the depth test. */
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
    if (gl.cull_face) {
        int is_ccw = (area < 0.0f);
        int is_front = (gl.front_face == GL_CCW) ? is_ccw : !is_ccw;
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

    float ua = a->u * inv_wa, ub = b->u * inv_wb, uc = c->u * inv_wc;
    float va = a->v * inv_wa, vb = b->v * inv_wb, vc = c->v * inv_wc;
    const GlTex *tex = (gl.tex2d_on && gl.bound_tex > 0) ? &gl.textures[gl.bound_tex] : NULL;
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
            if (gl.depth_test && zb_row && !depth_pass(z, zb_row[x])) continue;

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
    o.x = a->x + (b->x - a->x) * t;
    o.y = a->y + (b->y - a->y) * t;
    o.z = a->z + (b->z - a->z) * t;
    o.w = a->w + (b->w - a->w) * t;
    o.u = a->u + (b->u - a->u) * t;
    o.v = a->v + (b->v - a->v) * t;
    o.r = a->r + (b->r - a->r) * t;
    o.g = a->g + (b->g - a->g) * t;
    o.b = a->b + (b->b - a->b) * t;
    o.a = a->a + (b->a - a->a) * t;
    o.eye_z = a->eye_z + (b->eye_z - a->eye_z) * t;
    return o;
}

/* Clip triangle against near plane (z + w >= 0 and w > 1e-5) before perspective divide. */
static void submit_tri(const ClipVert *v0, const ClipVert *v1, const ClipVert *v2) {
    const ClipVert *in[3] = { v0, v1, v2 };
    ClipVert out[4];
    int n = 0;
    for (int i = 0; i < 3; i++) {
        const ClipVert *a = in[i];
        const ClipVert *b = in[(i + 1) % 3];
        float da = a->z + a->w;
        float db = b->z + b->w;
        int ina = (da >= 0.0f && a->w > 1e-5f);
        int inb = (db >= 0.0f && b->w > 1e-5f);
        if (ina) out[n++] = *a;
        if (ina != inb) {
            float t = da / (da - db);
            out[n++] = lerp_vert(a, b, t);
        }
    }
    if (n >= 3) raster_tri_clipped(&out[0], &out[1], &out[2]);
    if (n == 4) raster_tri_clipped(&out[0], &out[2], &out[3]);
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
    if (gl.depth_test && depth && !depth_pass(z, *depth)) return;
    const GlTex *tex = (gl.tex2d_on && gl.bound_tex > 0) ? &gl.textures[gl.bound_tex] : NULL;
    int write_color = gl.color_mask[0] | gl.color_mask[1] | gl.color_mask[2];
    shade(gl.fb + place, depth, tex, write_color, z, at->u, at->v, at->eye_z, at->r, at->g, at->b, at->a);
}

/* How far a vertex is inside of one of the six sides of the visible space. */
static inline float inside(const ClipVert *v, int side) {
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
    for (int side = 0; side < 6; side++) if (inside(v, side) < 0.0f) return;
    if (v->w > 1e-5f) submit_pixel((int)floorf(screen_x(v)), (int)floorf(screen_y(v)), v);
}

/* A line one pixel wide, without the pixel where it ends. */
static void submit_line(const ClipVert *from, const ClipVert *to) {
    ClipVert a = *from, b = *to;
    for (int side = 0; side < 6; side++) {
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
    if (indices || gl.bound_ebo > 0) {
        if (gl.bound_ebo > 0 && gl.bound_ebo < MAX_BUFFERS && gl.buffers[gl.bound_ebo].data) {
            ebuf = gl.buffers[gl.bound_ebo].data + (uintptr_t)indices;
        } else {
            ebuf = (const uint8_t *)indices;
        }
    }
    if (gl.host == 1 && host_draw(mode, count, base, ebuf, idx_type)) return;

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
    uint32_t *words = delta_host3d_command(HOST_CLEAR, 7);
    if (!words) { host_lost(); return; }
    words[0] = what;
    words[1] = 0xFF000000u | color;
    words[2] = bits(gl.clear_depth);
    words[3] = (uint32_t)x0;
    words[4] = (uint32_t)y0;
    words[5] = (uint32_t)(x1 - x0);
    words[6] = (uint32_t)(y1 - y0);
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

static int host_texture(GLuint id) {
    GlTex *t = &gl.textures[id];
    if (!t->known) {
        uint32_t *words = delta_host3d_command(HOST_TEXTURE, 3);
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

/* Returns 0 if the processor must draw this. */
static int host_draw(GLenum mode, GLsizei count, int base, const uint8_t *indices, GLenum type) {
    static uint16_t *wide;
    static int wide_room;
    if (gl.vp_w <= 0 || gl.vp_h <= 0) return 1;
    if (mode > GL_QUADS) return 1;
    if (mode >= GL_TRIANGLES && gl.cull_face && gl.cull_mode == GL_FRONT_AND_BACK) return 1;
    uint32_t index_size = !indices ? 0 : type == GL_UNSIGNED_INT ? 4 : 2;
    HostPart parts[4];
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

    const ArrayPtr *arrays[3] = { &gl.va_pos, &gl.va_tex, &gl.va_col };
    uint32_t places[3][5];
    int lowest = -1, highest = -1;
    for (int i = 0; i < 3; i++) {
        const ArrayPtr *a = arrays[i];
        uint32_t *place = places[i];
        place[0] = HOST_NONE;
        place[1] = place[2] = place[3] = place[4] = 0;
        if (!a->enabled || (a == &gl.va_col && only_texture())) continue;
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

    const GlTex *t = NULL;
    if (gl.tex2d_on && gl.bound_tex > 0 && gl.textures[gl.bound_tex].pixels) {
        t = &gl.textures[gl.bound_tex];
        if (!host_texture(gl.bound_tex)) { host_lost(); return 0; }
    }

    uint32_t words_needed = DRAW_WORDS;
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
    uint32_t *w = delta_host3d_command(HOST_DRAW, words_needed);
    if (!w) { host_lost(); return 0; }
    for (int i = 0; i < part_count; i++) {
        if (parts[i].from == HOST_INLINE) {
            memcpy((uint8_t *)w + parts[i].at, parts[i].data, parts[i].size);
        }
    }

    const Mat4 *mv = &gl.mv[gl.mv_top], *tm = &gl.tex[gl.tex_top];
    Mat4 mvp = mat_mul(&gl.proj[gl.proj_top], mv);
    w[0] = mode;
    w[1] = (uint32_t)count;
    w[2] = index_size;
    w[3] = index_from;
    w[4] = index_at;
    w[5] = indices ? 0 : (uint32_t)base;
    for (int i = 0; i < 3; i++) {
        if (places[i][0] != HOST_NONE && places[i][3] & 0x80000000u) {
            const HostPart *part = &parts[places[i][0]];
            places[i][0] = part->from;
            places[i][1] += part->at;
            places[i][3] &= 0x7FFFFFFFu;
        }
        memcpy(w + 6 + i * 5, places[i], sizeof places[i]);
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
    w[29] = t ? gl.bound_tex : 0;
    w[30] = t ? (uint32_t)t->wrap_s : 0;
    w[31] = t ? (uint32_t)t->wrap_t : 0;
    w[32] = t ? (uint32_t)t->smooth : 0;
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
    P(glViewport)
    };
    #undef P
    for (size_t i = 0; i < sizeof all / sizeof all[0]; i++) {
        if (strcmp(all[i].name, name) == 0) return (void *)(uintptr_t)all[i].function;
    }
    return NULL;
}
