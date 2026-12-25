/* libEGL.so.1 for programs made for Linux, written from the EGL 1.5 specification. OpenGL ES 2.0 is
 * drawn by `linux` in the same process, into memory. The picture of a window goes to the X server
 * over the connection of the program, with its own libX11.
 *
 * TODO(TBA-15): windows of Wayland, and more than one context at a time. */
#include <stddef.h>
#include <stdint.h>

typedef int EGLint;
typedef unsigned EGLBoolean, EGLenum;
typedef intptr_t EGLAttrib;
typedef void *EGLDisplay, *EGLConfig, *EGLSurface, *EGLContext;
typedef void function(void);

enum {
    SUCCESS = 0x3000, NOT_INITIALIZED, BAD_ACCESS, BAD_ALLOC, BAD_ATTRIBUTE, BAD_CONFIG, BAD_CONTEXT,
    BAD_CURRENT_SURFACE, BAD_DISPLAY, BAD_MATCH, BAD_NATIVE_PIXMAP, BAD_NATIVE_WINDOW, BAD_PARAMETER,
    BAD_SURFACE,
    BUFFER_SIZE = 0x3020, ALPHA_SIZE, BLUE_SIZE, GREEN_SIZE, RED_SIZE, DEPTH_SIZE, STENCIL_SIZE,
    CONFIG_CAVEAT, CONFIG_ID, LEVEL, MAX_PBUFFER_HEIGHT, MAX_PBUFFER_PIXELS, MAX_PBUFFER_WIDTH,
    NATIVE_RENDERABLE, NATIVE_VISUAL_ID, NATIVE_VISUAL_TYPE,
    SAMPLES = 0x3031, SAMPLE_BUFFERS, SURFACE_TYPE, TRANSPARENT_TYPE, TRANSPARENT_BLUE,
    TRANSPARENT_GREEN, TRANSPARENT_RED, NONE, BIND_TO_TEXTURE_RGB, BIND_TO_TEXTURE_RGBA,
    MIN_SWAP_INTERVAL, MAX_SWAP_INTERVAL, LUMINANCE_SIZE, ALPHA_MASK_SIZE, COLOR_BUFFER_TYPE,
    RENDERABLE_TYPE, MATCH_NATIVE_PIXMAP, CONFORMANT,
    VENDOR = 0x3053, VERSION, EXTENSIONS, HEIGHT, WIDTH, LARGEST_PBUFFER,
    DRAW = 0x3059, READ, CORE_NATIVE_ENGINE,
    BACK_BUFFER = 0x3084, RENDER_BUFFER = 0x3086, CLIENT_APIS = 0x308D, RGB_BUFFER, SWAP_BEHAVIOR = 0x3093,
    BUFFER_DESTROYED = 0x3095, CONTEXT_CLIENT_TYPE = 0x3097, CONTEXT_CLIENT_VERSION,
    CONTEXT_MINOR_VERSION = 0x30FB, OPENGL_ES_API = 0x30A0,
    PLATFORM_X11 = 0x31D5, PLATFORM_SURFACELESS = 0x31DD,
};
enum { PBUFFER_BIT = 1, WINDOW_BIT = 4, OPENGL_ES2_BIT = 4, DONT_CARE = -1, MOST_SIDE = 8192 };

/* egl_calls.c */
void delta_gl2_set_framebuffer(uint32_t *pixels, int width, int height);
void delta_gl2_finish(void);
void delta_gl2_reset(void);

/* Of the C library that the program has. */
void *malloc(size_t size);
void free(void *memory);
void *dlopen(const char *name, int how);
void *dlsym(void *library, const char *name);
enum { RTLD_LAZY = 1, RTLD_GLOBAL = 256 };

struct x11 {
    void *(*open_display)(const char *);
    int (*default_screen)(void *);
    void *(*default_visual)(void *, int);
    unsigned long (*visual_id)(void *);
    int (*geometry)(void *, unsigned long, unsigned long *, int *, int *, unsigned *, unsigned *,
                    unsigned *, unsigned *);
    void *(*create_gc)(void *, unsigned long, unsigned long, void *);
    int (*free_gc)(void *, void *);
    void *(*create_image)(void *, void *, unsigned, int, int, char *, unsigned, unsigned, int, int);
    int (*put_image)(void *, unsigned long, void *, void *, int, int, int, int, unsigned, unsigned);
    int (*free_memory)(void *);
    int (*flush)(void *);
};

static struct display {
    int used, ready;
    void *x; /* `Display *`, or NULL without windows */
    struct x11 call;
} display;

struct surface {
    int kind; /* PBUFFER_BIT, WINDOW_BIT, or 0 = free */
    int width, height, config;
    uint32_t *pixels;
    unsigned long window;
    void *gc;
    unsigned depth;
    int dropped; /* destroyed while it is current */
};
#define MOST_SURFACES 16
static struct surface surfaces[MOST_SURFACES], *drawing;
static struct context {
    int used, dropped, config;
} context;
static int is_current;
/* TODO(TBA-15): one for each thread. */
static int last_error = SUCCESS;

#define FAIL(error, value)                                                                         \
    do {                                                                                           \
        last_error = error;                                                                        \
        return value;                                                                              \
    } while (0)
#define NEED_DISPLAY(d, value)                                                                     \
    do {                                                                                           \
        if ((d) != &display || !display.used) FAIL(BAD_DISPLAY, value);                            \
        if (!display.ready) FAIL(NOT_INITIALIZED, value);                                          \
        last_error = SUCCESS;                                                                      \
    } while (0)

EGLint eglGetError(void) {
    EGLint error = last_error;
    last_error = SUCCESS;
    return error;
}

/* ---- Displays ---- */

static int load_x11(struct x11 *x) {
    static const char *const names[] = {
        "XOpenDisplay", "XDefaultScreen", "XDefaultVisual", "XVisualIDFromVisual", "XGetGeometry",
        "XCreateGC",    "XFreeGC",        "XCreateImage",   "XPutImage",           "XFree",
        "XFlush",
    };
    _Static_assert(sizeof names / sizeof *names == sizeof *x / sizeof(void *), "one name for each");
    void *library = dlopen("libX11.so.6", RTLD_LAZY | RTLD_GLOBAL), **places = (void **)x;
    if (!library) return 0;
    for (size_t i = 0; i < sizeof names / sizeof *names; i++)
        if (!(places[i] = dlsym(library, names[i]))) return 0;
    return 1;
}

static EGLDisplay get_display(void *native, int with_windows) {
    last_error = SUCCESS;
    if (display.used && (!native || native == display.x)) return &display;
    /* TODO(TBA-15): a second display. */
    if (display.ready) return 0;
    display = (struct display){.used = 1};
    if (with_windows && load_x11(&display.call))
        display.x = native ? native : display.call.open_display(0);
    return &display;
}

EGLDisplay eglGetDisplay(void *native) {
    return get_display(native, 1);
}

EGLDisplay eglGetPlatformDisplay(EGLenum platform, void *native, const EGLAttrib *list) {
    (void)list;
    if (platform != PLATFORM_X11 && platform != PLATFORM_SURFACELESS) FAIL(BAD_PARAMETER, 0);
    return get_display(native, platform == PLATFORM_X11);
}

EGLDisplay eglGetPlatformDisplayEXT(EGLenum platform, void *native, const EGLint *list) {
    (void)list;
    return eglGetPlatformDisplay(platform, native, 0);
}

EGLBoolean eglInitialize(EGLDisplay d, EGLint *major, EGLint *minor) {
    if (d != &display || !display.used) FAIL(BAD_DISPLAY, 0);
    display.ready = 1;
    if (major) *major = 1;
    if (minor) *minor = 5;
    last_error = SUCCESS;
    return 1;
}

const char *eglQueryString(EGLDisplay d, EGLint name) {
    /* Without a display: what this library can do. */
    if (!d && name == EXTENSIONS)
        return "EGL_EXT_client_extensions EGL_EXT_platform_base EGL_EXT_platform_x11 "
               "EGL_KHR_platform_x11 EGL_MESA_platform_surfaceless";
    if (!d && name == VERSION) return "1.5";
    NEED_DISPLAY(d, 0);
    switch (name) {
    case VENDOR: return "Hollow Star OS";
    case VERSION: return "1.5 Hollow Star OS";
    case CLIENT_APIS: return "OpenGL_ES";
    case EXTENSIONS:
        return "EGL_KHR_surfaceless_context EGL_KHR_get_all_proc_addresses EGL_KHR_create_context";
    }
    FAIL(BAD_PARAMETER, 0);
}

/* ---- Kinds of pictures ---- */

/* Number, bits of alpha, of depth and of the stencil. Pictures always have all of them in memory. */
static const struct config {
    int id, alpha, depth, stencil;
} configs[] = {{1, 0, 24, 8}, {2, 8, 24, 8}, {3, 0, 0, 0}, {4, 8, 0, 0}};
#define CONFIGS (int)(sizeof configs / sizeof *configs)

static const struct config *get_config(EGLConfig c) {
    for (int i = 0; i < CONFIGS; i++)
        if (c == &configs[i]) return &configs[i];
    return 0;
}

static void *usual_visual(void) {
    return display.call.default_visual(display.x, display.call.default_screen(display.x));
}

static int config_value(const struct config *c, EGLint what, EGLint *value) {
    enum { TRUE_COLOR = 4 };
    switch (what) {
    case BUFFER_SIZE: *value = 24 + c->alpha; break;
    case RED_SIZE:
    case GREEN_SIZE:
    case BLUE_SIZE: *value = 8; break;
    case ALPHA_SIZE: *value = c->alpha; break;
    case DEPTH_SIZE: *value = c->depth; break;
    case STENCIL_SIZE: *value = c->stencil; break;
    case CONFIG_ID: *value = c->id; break;
    case CONFIG_CAVEAT:
    case TRANSPARENT_TYPE: *value = NONE; break;
    case MAX_PBUFFER_WIDTH:
    case MAX_PBUFFER_HEIGHT: *value = MOST_SIDE; break;
    case MAX_PBUFFER_PIXELS: *value = MOST_SIDE * MOST_SIDE; break;
    case SURFACE_TYPE: *value = PBUFFER_BIT | (display.x ? WINDOW_BIT : 0); break;
    case RENDERABLE_TYPE:
    case CONFORMANT: *value = OPENGL_ES2_BIT; break;
    case COLOR_BUFFER_TYPE: *value = RGB_BUFFER; break;
    case MAX_SWAP_INTERVAL: *value = 1; break;
    case NATIVE_VISUAL_TYPE: *value = display.x ? TRUE_COLOR : NONE; break;
    case NATIVE_VISUAL_ID: *value = display.x ? display.call.visual_id(usual_visual()) : 0; break;
    case LEVEL:
    case NATIVE_RENDERABLE:
    case SAMPLES:
    case SAMPLE_BUFFERS:
    case TRANSPARENT_RED:
    case TRANSPARENT_GREEN:
    case TRANSPARENT_BLUE:
    case BIND_TO_TEXTURE_RGB:
    case BIND_TO_TEXTURE_RGBA:
    case MIN_SWAP_INTERVAL:
    case LUMINANCE_SIZE:
    case ALPHA_MASK_SIZE: *value = 0; break;
    default: return 0;
    }
    return 1;
}

EGLBoolean eglGetConfigAttrib(EGLDisplay d, EGLConfig c, EGLint what, EGLint *value) {
    NEED_DISPLAY(d, 0);
    if (!get_config(c)) FAIL(BAD_CONFIG, 0);
    if (!value) FAIL(BAD_PARAMETER, 0);
    if (!config_value(c, what, value)) FAIL(BAD_ATTRIBUTE, 0);
    return 1;
}

/* 1 if `c` has what the list asks for, 0 if not, -1 if the list is wrong. */
static int matches(const struct config *c, const EGLint *list) {
    EGLint surface = WINDOW_BIT, has;
    for (; list && list[0] != NONE; list += 2) {
        EGLint what = list[0], wanted = list[1];
        if (what == MATCH_NATIVE_PIXMAP) continue;
        if (what == SURFACE_TYPE) {
            surface = wanted;
            continue;
        }
        if (!config_value(c, what, &has)) return -1;
        if (wanted == DONT_CARE) continue;
        switch (what) {
        case RENDERABLE_TYPE:
        case CONFORMANT:
            if (wanted & ~has) return 0;
            break;
        case CONFIG_ID:
        case LEVEL:
        case NATIVE_VISUAL_TYPE:
        case NATIVE_RENDERABLE:
        case CONFIG_CAVEAT:
        case TRANSPARENT_TYPE:
        case COLOR_BUFFER_TYPE:
        case MIN_SWAP_INTERVAL:
        case MAX_SWAP_INTERVAL:
            if (wanted != has) return 0;
            break;
        case MAX_PBUFFER_WIDTH:
        case MAX_PBUFFER_HEIGHT:
        case MAX_PBUFFER_PIXELS:
        case NATIVE_VISUAL_ID: break; /* not used to choose */
        default:
            if (has < wanted) return 0;
        }
    }
    config_value(c, SURFACE_TYPE, &has);
    return surface == DONT_CARE || !(surface & ~has);
}

EGLBoolean eglChooseConfig(EGLDisplay d, const EGLint *list, EGLConfig *out, EGLint room,
                           EGLint *count) {
    NEED_DISPLAY(d, 0);
    if (!count) FAIL(BAD_PARAMETER, 0);
    int found = 0;
    for (int i = 0; i < CONFIGS; i++) {
        int good = matches(&configs[i], list);
        if (good < 0) FAIL(BAD_ATTRIBUTE, 0);
        if (!good || (out && found >= room)) continue;
        if (out) out[found] = (EGLConfig)&configs[i];
        found++;
    }
    *count = found;
    return 1;
}

EGLBoolean eglGetConfigs(EGLDisplay d, EGLConfig *out, EGLint room, EGLint *count) {
    static const EGLint any[] = {SURFACE_TYPE, DONT_CARE, NONE};
    return eglChooseConfig(d, any, out, room, count);
}

/* ---- Surfaces ---- */

static struct surface *get_surface(EGLSurface s) {
    for (int i = 0; i < MOST_SURFACES; i++)
        if (s == &surfaces[i] && surfaces[i].kind && !surfaces[i].dropped) return &surfaces[i];
    return 0;
}

static void free_surface(struct surface *s) {
    if (s->gc) display.call.free_gc(display.x, s->gc);
    free(s->pixels);
    *s = (struct surface){0};
}

/* A new, black picture. */
static int give_size(struct surface *s, int width, int height) {
    if (width < 1) width = 1;
    if (height < 1) height = 1;
    if (width > MOST_SIDE || height > MOST_SIDE) return 0;
    size_t count = (size_t)width * (size_t)height;
    uint32_t *pixels = malloc(count * sizeof *pixels), *old = s->pixels;
    if (!pixels) return 0;
    for (size_t i = 0; i < count; i++) pixels[i] = 0;
    s->pixels = pixels, s->width = width, s->height = height;
    if (is_current && drawing == s) delta_gl2_set_framebuffer(pixels, width, height);
    free(old);
    return 1;
}

static struct surface *new_surface(int kind, EGLConfig config) {
    for (int i = 0; i < MOST_SURFACES; i++)
        if (!surfaces[i].kind) {
            surfaces[i] = (struct surface){.kind = kind, .config = get_config(config)->id};
            return &surfaces[i];
        }
    return 0;
}

static int window_size(struct surface *s, unsigned *width, unsigned *height) {
    unsigned long root;
    int x, y;
    unsigned border;
    return display.call.geometry(display.x, s->window, &root, &x, &y, width, height, &border, &s->depth);
}

static EGLSurface window_surface(EGLDisplay d, EGLConfig c, unsigned long window) {
    unsigned width, height;
    NEED_DISPLAY(d, 0);
    if (!get_config(c)) FAIL(BAD_CONFIG, 0);
    if (!display.x) FAIL(BAD_MATCH, 0);
    struct surface *s = new_surface(WINDOW_BIT, c);
    if (!s) FAIL(BAD_ALLOC, 0);
    s->window = window;
    if (!window_size(s, &width, &height)) {
        free_surface(s);
        FAIL(BAD_NATIVE_WINDOW, 0);
    }
    s->gc = display.call.create_gc(display.x, window, 0, 0);
    if (!s->gc || !give_size(s, width, height)) {
        free_surface(s);
        FAIL(BAD_ALLOC, 0);
    }
    return s;
}

EGLSurface eglCreateWindowSurface(EGLDisplay d, EGLConfig c, unsigned long window, const EGLint *list) {
    (void)list;
    return window_surface(d, c, window);
}

/* For X11 this one gets the address of the window's number. */
EGLSurface eglCreatePlatformWindowSurface(EGLDisplay d, EGLConfig c, void *window,
                                          const EGLAttrib *list) {
    (void)list;
    if (!window) FAIL(BAD_NATIVE_WINDOW, 0);
    return window_surface(d, c, *(unsigned long *)window);
}

EGLSurface eglCreatePlatformWindowSurfaceEXT(EGLDisplay d, EGLConfig c, void *window,
                                             const EGLint *list) {
    (void)list;
    return eglCreatePlatformWindowSurface(d, c, window, 0);
}

EGLSurface eglCreatePbufferSurface(EGLDisplay d, EGLConfig c, const EGLint *list) {
    int width = 0, height = 0;
    NEED_DISPLAY(d, 0);
    if (!get_config(c)) FAIL(BAD_CONFIG, 0);
    for (; list && list[0] != NONE; list += 2) {
        if (list[0] == WIDTH) width = list[1];
        if (list[0] == HEIGHT) height = list[1];
    }
    if (width < 0 || height < 0) FAIL(BAD_PARAMETER, 0);
    struct surface *s = new_surface(PBUFFER_BIT, c);
    if (!s) FAIL(BAD_ALLOC, 0);
    if (!give_size(s, width, height)) {
        free_surface(s);
        FAIL(BAD_ALLOC, 0);
    }
    return s;
}

EGLSurface eglCreatePixmapSurface(EGLDisplay d, EGLConfig c, unsigned long pixmap, const EGLint *list) {
    (void)d, (void)c, (void)pixmap, (void)list;
    FAIL(BAD_MATCH, 0);
}

EGLSurface eglCreatePlatformPixmapSurface(EGLDisplay d, EGLConfig c, void *pixmap,
                                          const EGLAttrib *list) {
    (void)d, (void)c, (void)pixmap, (void)list;
    FAIL(BAD_MATCH, 0);
}

EGLSurface eglCreatePbufferFromClientBuffer(EGLDisplay d, EGLenum type, void *buffer, EGLConfig c,
                                            const EGLint *list) {
    (void)d, (void)type, (void)buffer, (void)c, (void)list;
    FAIL(BAD_PARAMETER, 0);
}

EGLBoolean eglDestroySurface(EGLDisplay d, EGLSurface surface) {
    NEED_DISPLAY(d, 0);
    struct surface *s = get_surface(surface);
    if (!s) FAIL(BAD_SURFACE, 0);
    if (is_current && drawing == s) s->dropped = 1;
    else free_surface(s);
    return 1;
}

EGLBoolean eglQuerySurface(EGLDisplay d, EGLSurface surface, EGLint what, EGLint *value) {
    unsigned width, height;
    NEED_DISPLAY(d, 0);
    struct surface *s = get_surface(surface);
    if (!s) FAIL(BAD_SURFACE, 0);
    if (!value) FAIL(BAD_PARAMETER, 0);
    switch (what) {
    case WIDTH:
    case HEIGHT:
        /* Of a window: what the next picture will have. */
        if (s->kind != WINDOW_BIT || !window_size(s, &width, &height)) width = s->width, height = s->height;
        *value = what == WIDTH ? width : height;
        return 1;
    case CONFIG_ID: *value = s->config; return 1;
    case RENDER_BUFFER: *value = BACK_BUFFER; return 1;
    case SWAP_BEHAVIOR: *value = BUFFER_DESTROYED; return 1;
    case LARGEST_PBUFFER: *value = 0; return 1;
    }
    FAIL(BAD_ATTRIBUTE, 0);
}

EGLBoolean eglSurfaceAttrib(EGLDisplay d, EGLSurface s, EGLint what, EGLint value) {
    NEED_DISPLAY(d, 0);
    (void)what, (void)value;
    if (!get_surface(s)) FAIL(BAD_SURFACE, 0);
    return 1;
}

EGLBoolean eglBindTexImage(EGLDisplay d, EGLSurface s, EGLint buffer) {
    (void)d, (void)s, (void)buffer;
    FAIL(BAD_MATCH, 0);
}

EGLBoolean eglReleaseTexImage(EGLDisplay d, EGLSurface s, EGLint buffer) {
    (void)d, (void)s, (void)buffer;
    FAIL(BAD_MATCH, 0);
}

EGLBoolean eglSwapInterval(EGLDisplay d, EGLint interval) {
    NEED_DISPLAY(d, 0);
    (void)interval;
    return 1;
}

EGLBoolean eglSwapBuffers(EGLDisplay d, EGLSurface surface) {
    unsigned width, height;
    NEED_DISPLAY(d, 0);
    struct surface *s = get_surface(surface);
    if (!s || !is_current || drawing != s) FAIL(BAD_SURFACE, 0);
    delta_gl2_finish();
    if (s->kind != WINDOW_BIT) return 1;
    const struct x11 *x = &display.call;
    /* The answer comes when the X server has the picture before, so programs do not run ahead. */
    if (!window_size(s, &width, &height)) FAIL(BAD_NATIVE_WINDOW, 0);
    enum { PIXMAP = 2 };
    void *image = x->create_image(display.x, usual_visual(), s->depth, PIXMAP, 0, (char *)s->pixels,
                                  s->width, s->height, 32, s->width * 4);
    if (!image) FAIL(BAD_ALLOC, 0);
    x->put_image(display.x, s->window, s->gc, image, 0, 0, 0, 0, s->width, s->height);
    x->flush(display.x);
    /* Not XDestroyImage: the pixels are ours. */
    x->free_memory(image);
    if (((int)width != s->width || (int)height != s->height) && !give_size(s, width, height))
        FAIL(BAD_ALLOC, 0);
    return 1;
}

EGLBoolean eglCopyBuffers(EGLDisplay d, EGLSurface s, unsigned long pixmap) {
    (void)d, (void)s, (void)pixmap;
    FAIL(BAD_NATIVE_PIXMAP, 0);
}

/* ---- Contexts ---- */

EGLBoolean eglBindAPI(EGLenum api) {
    if (api != OPENGL_ES_API) FAIL(BAD_PARAMETER, 0);
    last_error = SUCCESS;
    return 1;
}

EGLenum eglQueryAPI(void) {
    return OPENGL_ES_API;
}

EGLContext eglCreateContext(EGLDisplay d, EGLConfig c, EGLContext shared, const EGLint *list) {
    int major = 1, minor = 0;
    NEED_DISPLAY(d, 0);
    for (; list && list[0] != NONE; list += 2) {
        if (list[0] == CONTEXT_CLIENT_VERSION) major = list[1];
        if (list[0] == CONTEXT_MINOR_VERSION) minor = list[1];
    }
    if (c && !get_config(c)) FAIL(BAD_CONFIG, 0);
    if (shared && (shared != &context || !context.used)) FAIL(BAD_CONTEXT, 0);
    if (major != 2 || minor) FAIL(BAD_MATCH, 0);
    if (context.used) FAIL(BAD_ALLOC, 0);
    context = (struct context){.used = 1, .config = c ? get_config(c)->id : 0};
    return &context;
}

static void end_context(void) {
    delta_gl2_reset();
    context = (struct context){0};
}

EGLBoolean eglDestroyContext(EGLDisplay d, EGLContext c) {
    NEED_DISPLAY(d, 0);
    if (c != &context || !context.used || context.dropped) FAIL(BAD_CONTEXT, 0);
    if (is_current) context.dropped = 1;
    else end_context();
    return 1;
}

EGLBoolean eglMakeCurrent(EGLDisplay d, EGLSurface draw, EGLSurface read, EGLContext c) {
    /* Letting go works after eglTerminate too. */
    if (c || draw || read) NEED_DISPLAY(d, 0);
    last_error = SUCCESS;
    struct surface *next = draw ? get_surface(draw) : 0, *old = drawing;
    if (draw != read || (!c && draw)) FAIL(BAD_MATCH, 0);
    if (draw && !next) FAIL(BAD_SURFACE, 0);
    if (c && (c != &context || !context.used)) FAIL(BAD_CONTEXT, 0);
    if (is_current) delta_gl2_finish();
    if (next) delta_gl2_set_framebuffer(next->pixels, next->width, next->height);
    else if (c || is_current) delta_gl2_set_framebuffer(0, 0, 0);
    drawing = next;
    is_current = c != 0;
    if (old && old != next && old->dropped) free_surface(old);
    if (!c && context.dropped) end_context();
    return 1;
}

EGLContext eglGetCurrentContext(void) {
    return is_current ? &context : 0;
}

EGLSurface eglGetCurrentSurface(EGLint which) {
    if (which != DRAW && which != READ) FAIL(BAD_PARAMETER, 0);
    return drawing;
}

EGLDisplay eglGetCurrentDisplay(void) {
    return is_current ? &display : 0;
}

EGLBoolean eglQueryContext(EGLDisplay d, EGLContext c, EGLint what, EGLint *value) {
    NEED_DISPLAY(d, 0);
    if (c != &context || !context.used) FAIL(BAD_CONTEXT, 0);
    if (!value) FAIL(BAD_PARAMETER, 0);
    switch (what) {
    case CONFIG_ID: *value = context.config; return 1;
    case CONTEXT_CLIENT_TYPE: *value = OPENGL_ES_API; return 1;
    case CONTEXT_CLIENT_VERSION: *value = 2; return 1;
    case RENDER_BUFFER: *value = drawing ? BACK_BUFFER : NONE; return 1;
    }
    FAIL(BAD_ATTRIBUTE, 0);
}

EGLBoolean eglReleaseThread(void) {
    return eglMakeCurrent(&display, 0, 0, 0);
}

EGLBoolean eglTerminate(EGLDisplay d) {
    if (d != &display || !display.used) FAIL(BAD_DISPLAY, 0);
    /* What is current stays until it no longer is. */
    if (display.ready) {
        for (int i = 0; i < MOST_SURFACES; i++) eglDestroySurface(d, &surfaces[i]);
        eglDestroyContext(d, &context);
    }
    last_error = SUCCESS;
    display.ready = 0;
    return 1;
}

EGLBoolean eglWaitClient(void) {
    if (is_current) delta_gl2_finish();
    return 1;
}

EGLBoolean eglWaitGL(void) {
    return eglWaitClient();
}

EGLBoolean eglWaitNative(EGLint engine) {
    if (engine != CORE_NATIVE_ENGINE) FAIL(BAD_PARAMETER, 0);
    return 1;
}

function *eglGetProcAddress(const char *name) {
    if (!name || (name[0] != 'e' && name[0] != 'g')) return 0;
    void *library = dlopen(name[0] == 'e' ? "libEGL.so.1" : "libGLESv2.so.2", RTLD_LAZY);
    return library ? (function *)dlsym(library, name) : 0;
}
