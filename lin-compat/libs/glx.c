/* libGLX.so.0 for programs made for Linux, written from the GLX 1.4 specification. Debian's libGL.so.1
 * has the functions of OpenGL itself and asks this library for those of GLX. Our X server has no
 * GLX, so everything is done with the EGL of Mesa, which draws with the processor and gives the
 * pictures to the X server as any program does.
 *
 * TODO(TBA-15): more than one display, single buffered windows, glXUseXFont. */
#include <stddef.h>
#include <stdint.h>

typedef void function(void);
typedef unsigned long XID;
/* `XVisualInfo` of Xlib. */
struct visual {
    void *visual;
    unsigned long id;
    int screen, depth, class;
    unsigned long masks[3];
    int colormap_size, bits_per_rgb;
};

/* Of the C library that the program has. */
void *malloc(size_t size);
void free(void *memory);
void *dlopen(const char *name, int how);
void *dlsym(void *library, const char *name);
enum { RTLD_LAZY = 1, RTLD_GLOBAL = 256 };

enum { EGL_NONE = 0x3038, EGL_OPENGL = 0x30A2, EGL_OPENGL_ES = 0x30A0, EGL_PLATFORM_X11 = 0x31D5 };

static struct egl {
    void *(*get_display)(unsigned, void *, const intptr_t *);
    unsigned (*initialize)(void *, int *, int *);
    unsigned (*choose_config)(void *, const int *, void **, int, int *);
    unsigned (*config_attribute)(void *, void *, int, int *);
    unsigned (*bind_api)(unsigned);
    void *(*create_context)(void *, void *, void *, const int *);
    unsigned (*destroy_context)(void *, void *);
    void *(*create_window)(void *, void *, XID, const int *);
    void *(*create_pixmap)(void *, void *, XID, const int *);
    void *(*create_pbuffer)(void *, void *, const int *);
    unsigned (*destroy_surface)(void *, void *);
    unsigned (*query_surface)(void *, void *, int, int *);
    unsigned (*make_current)(void *, void *, void *, void *);
    unsigned (*swap_buffers)(void *, void *);
    unsigned (*swap_interval)(void *, int);
    unsigned (*wait_client)(void);
    function *(*get_address)(const char *);
} egl;
static const char *const egl_names[] = {
    "eglGetPlatformDisplay", "eglInitialize",          "eglChooseConfig",
    "eglGetConfigAttrib",    "eglBindAPI",             "eglCreateContext",
    "eglDestroyContext",     "eglCreateWindowSurface", "eglCreatePixmapSurface",
    "eglCreatePbufferSurface", "eglDestroySurface",    "eglQuerySurface",
    "eglMakeCurrent",        "eglSwapBuffers",         "eglSwapInterval",
    "eglWaitClient",         "eglGetProcAddress",
};
_Static_assert(sizeof egl_names / sizeof *egl_names == sizeof egl / sizeof(void *), "a name for each");

static struct visual *(*get_visuals)(void *, long, struct visual *, int *);
static int (*get_geometry)(void *, XID, XID *, int *, int *, unsigned *, unsigned *, unsigned *,
                           unsigned *);
static int (*free_memory)(void *);

/* `GLXFBConfig`. */
enum value { ID, BUFFER, RED, GREEN, BLUE, ALPHA, DEPTH, STENCIL, SAMPLE_BUFFERS, SAMPLES, VISUAL, SURFACES, VALUES };
static const int value_names[VALUES] = {0x3028, 0x3020, 0x3024, 0x3023, 0x3022, 0x3021,
                                        0x3025, 0x3026, 0x3032, 0x3031, 0x302E, 0x3033};
struct config {
    void *config;
    int values[VALUES];
};
#define MOST_CONFIGS 256
static struct config configs[MOST_CONFIGS];
static int config_count;
static void *display, *egl_display;

struct context {
    void *context;
    struct config *config;
    unsigned api;
    int current, dropped;
};

/* What the program draws to, by its number in X. */
#define MOST_DRAWABLES 64
static struct drawable {
    XID id;
    void *surface;
    struct config *config;
    int current;
} drawables[MOST_DRAWABLES];

static __thread struct {
    struct context *context;
    void *display;
    XID draw, read;
} now;
static int interval = 1;

static int same(const char *a, const char *b) {
    while (*a && *a == *b) a++, b++;
    return *a == *b;
}

/* ---- Beginning ---- */

static int load(void) {
    static int state;
    if (state) return state > 0;
    state = -1;
    void *x = dlopen("libX11.so.6", RTLD_LAZY | RTLD_GLOBAL);
    /* With its place, as ours has the same name (Debian/Ubuntu, Arch/Alpine, Fedora). */
    void *mesa = dlopen("/usr/lib/x86_64-linux-gnu/libEGL.so.1", RTLD_LAZY);
    if (!mesa) mesa = dlopen("/usr/lib/libEGL.so.1", RTLD_LAZY);
    if (!mesa) mesa = dlopen("/usr/lib64/libEGL.so.1", RTLD_LAZY);
    if (!x || !mesa) return 0;
    void **places = (void **)&egl;
    for (size_t i = 0; i < sizeof egl_names / sizeof *egl_names; i++)
        if (!(places[i] = dlsym(mesa, egl_names[i]))) return 0;
    *(void **)&get_visuals = dlsym(x, "XGetVisualInfo");
    *(void **)&get_geometry = dlsym(x, "XGetGeometry");
    *(void **)&free_memory = dlsym(x, "XFree");
    if (!get_visuals || !get_geometry || !free_memory) return 0;
    state = 1;
    return 1;
}

/* The best ones come first: without several samples for each point, without transparency, then with
 * the most bits. */
static int is_before(const struct config *a, const struct config *b) {
    static const struct {
        int value, sign;
    } order[] = {{SAMPLES, -1}, {BUFFER, 1}, {ALPHA, -1}, {DEPTH, 1}, {STENCIL, 1}};
    for (size_t i = 0; i < sizeof order / sizeof *order; i++) {
        int more = a->values[order[i].value] - b->values[order[i].value];
        if (more) return more * order[i].sign > 0;
    }
    return 0;
}

static int prepare(void *x) {
    if (egl_display) return x == display || !x;
    if (!x || !load()) return 0;
    void *found = egl.get_display(EGL_PLATFORM_X11, x, 0);
    if (!found || !egl.initialize(found, 0, 0)) return 0;
    static const int wanted[] = {0x3040, 8, 0x3033, 0, EGL_NONE}; /* for OpenGL, any surface */
    static void *all[MOST_CONFIGS];
    int count = 0;
    egl.choose_config(found, wanted, all, MOST_CONFIGS, &count);
    for (int i = 0; i < count; i++) {
        struct config next = {.config = all[i]};
        for (int v = 0; v < VALUES; v++)
            egl.config_attribute(found, all[i], value_names[v], &next.values[v]);
        int at = config_count++;
        for (; at > 0 && is_before(&next, &configs[at - 1]); at--) configs[at] = configs[at - 1];
        configs[at] = next;
    }
    display = x;
    egl_display = found;
    return 1;
}

/* ---- Configurations ---- */

enum {
    USE_GL = 1, BUFFER_SIZE, LEVEL, RGBA, DOUBLEBUFFER, STEREO, AUX_BUFFERS, RED_SIZE, GREEN_SIZE,
    BLUE_SIZE, ALPHA_SIZE, DEPTH_SIZE, STENCIL_SIZE, ACCUM_RED, ACCUM_GREEN, ACCUM_BLUE, ACCUM_ALPHA,
    CONFIG_CAVEAT = 0x20, X_VISUAL_TYPE = 0x22, TRANSPARENT_TYPE = 0x23,
    GLX_NONE = 0x8000, TRUE_COLOR = 0x8002, VISUAL_ID = 0x800B, SCREEN = 0x800C,
    DRAWABLE_TYPE = 0x8010, RENDER_TYPE, X_RENDERABLE, FBCONFIG_ID, RGBA_TYPE,
    MAX_WIDTH = 0x8016, MAX_HEIGHT, MAX_PIXELS, WIDTH = 0x801D, HEIGHT, EVENT_MASK = 0x801F,
    PBUFFER_HEIGHT = 0x8040, PBUFFER_WIDTH, SAMPLE_BUFFERS_ARB = 100000, SAMPLES_ARB,
    WINDOW_BIT = 1, PIXMAP_BIT = 2, PBUFFER_BIT = 4, SIDE = 8192,
    BAD_ATTRIBUTE = 2, NO_EXTENSION = 3, BAD_VISUAL = 4, BAD_VALUE = 6, DONT_CARE = -1,
};

static int attribute(const struct config *config, int name, int *out) {
    const int *values = config->values;
    switch (name) {
    case USE_GL:
    case RGBA:
    case DOUBLEBUFFER:
    case X_RENDERABLE:
    case RENDER_TYPE: *out = 1; return 0;
    case BUFFER_SIZE: *out = values[BUFFER]; return 0;
    case RED_SIZE: *out = values[RED]; return 0;
    case GREEN_SIZE: *out = values[GREEN]; return 0;
    case BLUE_SIZE: *out = values[BLUE]; return 0;
    case ALPHA_SIZE: *out = values[ALPHA]; return 0;
    case DEPTH_SIZE: *out = values[DEPTH]; return 0;
    case STENCIL_SIZE: *out = values[STENCIL]; return 0;
    case SAMPLE_BUFFERS_ARB: *out = values[SAMPLE_BUFFERS]; return 0;
    case SAMPLES_ARB: *out = values[SAMPLES]; return 0;
    case VISUAL_ID: *out = values[VISUAL]; return 0;
    case FBCONFIG_ID: *out = values[ID]; return 0;
    case X_VISUAL_TYPE: *out = values[VISUAL] ? TRUE_COLOR : GLX_NONE; return 0;
    case CONFIG_CAVEAT:
    case TRANSPARENT_TYPE: *out = GLX_NONE; return 0;
    case DRAWABLE_TYPE:
        /* The bits of EGL: 1 pbuffer, 2 pixmap, 4 window. */
        *out = (values[SURFACES] & 4 ? WINDOW_BIT : 0) | (values[SURFACES] & 2 ? PIXMAP_BIT : 0) |
               (values[SURFACES] & 1 ? PBUFFER_BIT : 0);
        return 0;
    case MAX_WIDTH:
    case MAX_HEIGHT: *out = SIDE; return 0;
    case MAX_PIXELS: *out = SIDE * SIDE; return 0;
    case LEVEL:
    case STEREO:
    case AUX_BUFFERS:
    case ACCUM_RED:
    case ACCUM_GREEN:
    case ACCUM_BLUE:
    case ACCUM_ALPHA:
    case SCREEN: *out = 0; return 0;
    }
    *out = 0;
    /* The colors of transparent points, binding to textures, sRGB and so on: 0 is the answer. */
    return name >= 0x20 && name < 0x8000 ? 0 : name >= 0x20B0 && name < 0x20E0 ? 0 : BAD_ATTRIBUTE;
}

/* Whether `config` has what the pairs in `list` want. */
static int fits(const struct config *config, const int *list) {
    for (; list && *list; list += 2) {
        int wanted = list[1], has;
        if (wanted == DONT_CARE || attribute(config, list[0], &has)) continue;
        switch (list[0]) {
        case BUFFER_SIZE:
        case AUX_BUFFERS:
        case RED_SIZE:
        case GREEN_SIZE:
        case BLUE_SIZE:
        case ALPHA_SIZE:
        case DEPTH_SIZE:
        case STENCIL_SIZE:
        case SAMPLE_BUFFERS_ARB:
        case SAMPLES_ARB:
        case MAX_WIDTH:
        case MAX_HEIGHT:
        case MAX_PIXELS:
            if (has < wanted) return 0;
            break;
        case DRAWABLE_TYPE:
        case RENDER_TYPE:
            if ((has & wanted) != wanted) return 0;
            break;
        case STEREO:
        case LEVEL:
        case VISUAL_ID:
        case FBCONFIG_ID:
        case X_VISUAL_TYPE:
        case CONFIG_CAVEAT:
            if (has != wanted) return 0;
            break;
        /* Buffers for sums: Mesa has none any more, and programs ask for them without need.
         * DOUBLEBUFFER: all have two. */
        }
    }
    return 1;
}

static struct config **some_configs(void *x, const int *list, int *count) {
    *count = 0;
    if (!prepare(x)) return 0;
    struct config **found = malloc(MOST_CONFIGS * sizeof *found);
    for (int i = 0; found && i < config_count; i++)
        if (fits(&configs[i], list)) found[(*count)++] = &configs[i];
    if (found && !*count) {
        free(found);
        found = 0;
    }
    return found;
}

struct config **glXChooseFBConfig(void *x, int screen, const int *list, int *count) {
    (void)screen;
    return some_configs(x, list, count);
}

struct config **glXGetFBConfigs(void *x, int screen, int *count) {
    (void)screen;
    return some_configs(x, 0, count);
}

int glXGetFBConfigAttrib(void *x, struct config *config, int name, int *value) {
    (void)x;
    return config ? attribute(config, name, value) : BAD_ATTRIBUTE;
}

struct visual *glXGetVisualFromFBConfig(void *x, struct config *config) {
    if (!prepare(x) || !config || !config->values[VISUAL]) return 0;
    struct visual wanted = {.id = config->values[VISUAL]};
    int count = 0;
    return get_visuals(x, 1, &wanted, &count);
}

struct visual *glXChooseVisual(void *x, int screen, int *list) {
    (void)screen;
    int pairs[64], count = 0;
    /* Some of these stand alone in this older function. */
    while (list && *list && count < 62) {
        int name = *list++;
        if (name == USE_GL || name == RGBA || name == DOUBLEBUFFER) continue;
        pairs[count++] = name;
        pairs[count++] = name == STEREO ? 1 : *list++;
    }
    pairs[count] = 0;
    if (!prepare(x)) return 0;
    for (int i = 0; i < config_count; i++) {
        if (!(configs[i].values[SURFACES] & 4) || !fits(&configs[i], pairs)) continue;
        struct visual *found = glXGetVisualFromFBConfig(x, &configs[i]);
        if (found) return found;
    }
    return 0;
}

static struct config *config_of_visual(unsigned long id) {
    for (int i = 0; i < config_count; i++)
        if ((unsigned long)configs[i].values[VISUAL] == id) return &configs[i];
    return 0;
}

int glXGetConfig(void *x, struct visual *visual, int name, int *value) {
    if (!prepare(x)) return NO_EXTENSION;
    struct config *config = visual ? config_of_visual(visual->id) : 0;
    if (config) return attribute(config, name, value);
    *value = 0;
    return name == USE_GL ? 0 : BAD_VISUAL;
}

/* ---- Contexts ---- */

static struct context *new_context(void *x, struct config *config, struct context *share,
                                   const int *list, unsigned api) {
    if (!prepare(x)) return 0;
    struct context *context = malloc(sizeof *context);
    if (!context) return 0;
    *context = (struct context){.config = config, .api = api};
    egl.bind_api(api);
    /* Without a configuration (EGL_KHR_no_config_context), as in GLX only the colors must be alike. */
    context->context = egl.create_context(egl_display, 0, share ? share->context : 0, list);
    if (context->context) return context;
    free(context);
    return 0;
}

struct context *glXCreateContextAttribsARB(void *x, struct config *config, struct context *share,
                                           int direct, const int *list) {
    (void)direct;
    static const int names[][2] = {
        {0x2091, 0x3098}, {0x2092, 0x30FB}, {0x2094, 0x30FC}, {0x9126, 0x30FD}, {0x8256, 0x31BD}};
    int ours[32], count = 0;
    unsigned api = EGL_OPENGL;
    for (; list && *list && count < 28; list += 2)
        for (size_t i = 0; i < sizeof names / sizeof *names; i++) {
            if (list[0] != names[i][0]) continue;
            if (list[0] == 0x9126 && list[1] & 4) {
                api = EGL_OPENGL_ES;
                continue;
            }
            ours[count++] = names[i][1];
            ours[count++] = list[1];
        }
    ours[count] = EGL_NONE;
    return new_context(x, config, share, ours, api);
}

struct context *glXCreateNewContext(void *x, struct config *config, int type, struct context *share,
                                    int direct) {
    (void)type, (void)direct;
    return config ? new_context(x, config, share, 0, EGL_OPENGL) : 0;
}

struct context *glXCreateContext(void *x, struct visual *visual, struct context *share, int direct) {
    (void)direct;
    if (!visual || !prepare(x)) return 0;
    struct config *config = config_of_visual(visual->id);
    return config ? new_context(x, config, share, 0, EGL_OPENGL) : 0;
}

static void drop(struct context *context) {
    egl.destroy_context(egl_display, context->context);
    free(context);
}

void glXDestroyContext(void *x, struct context *context) {
    (void)x;
    if (!context) return;
    if (context->current) context->dropped = 1;
    else drop(context);
}

int glXIsDirect(void *x, struct context *context) {
    (void)x;
    return context != 0;
}

void glXCopyContext(void *x, struct context *from, struct context *to, unsigned long mask) {
    (void)x, (void)from, (void)to, (void)mask;
}

int glXQueryContext(void *x, struct context *context, int name, int *value) {
    (void)x;
    if (!context) return BAD_ATTRIBUTE;
    *value = name == FBCONFIG_ID   ? context->config ? context->config->values[ID] : 0
             : name == RENDER_TYPE ? RGBA_TYPE
                                   : 0;
    return name == FBCONFIG_ID || name == RENDER_TYPE || name == SCREEN ? 0 : BAD_ATTRIBUTE;
}

/* ---- Windows, pixmaps and buffers ---- */

static struct drawable *find_drawable(XID id) {
    for (int i = 0; id && i < MOST_DRAWABLES; i++)
        if (drawables[i].id == id) return &drawables[i];
    return 0;
}

static void forget(struct drawable *drawable) {
    if (!drawable || drawable->current) return;
    if (drawable->surface) egl.destroy_surface(egl_display, drawable->surface);
    *drawable = (struct drawable){0};
}

static struct drawable *new_drawable(XID id, struct config *config) {
    static int next;
    forget(find_drawable(id));
    for (int i = 0; i < MOST_DRAWABLES; i++)
        if (!drawables[i].id) {
            drawables[i] = (struct drawable){.id = id, .config = config};
            return &drawables[i];
        }
    /* The program has destroyed most of its windows long ago, without a word to us. */
    for (int i = 0; i < MOST_DRAWABLES; i++) {
        struct drawable *old = &drawables[next++ % MOST_DRAWABLES];
        if (old->current) continue;
        forget(old);
        *old = (struct drawable){.id = id, .config = config};
        return old;
    }
    return 0;
}

/* The surface of a window or pixmap, made when it is drawn to for the first time. */
static struct drawable *surface_of(void *x, XID id, struct config *config) {
    struct drawable *drawable = find_drawable(id);
    if (drawable && drawable->surface) return drawable;
    if (drawable && drawable->config) config = drawable->config;
    if (!drawable) drawable = new_drawable(id, config);
    if (!drawable) return 0;
    XID root;
    int at[2];
    unsigned size[2], border, depth = 0;
    get_geometry(x, id, &root, &at[0], &at[1], &size[0], &size[1], &border, &depth);
    for (int i = -1; i < config_count; i++) {
        struct config *next = i < 0 ? config : &configs[i];
        if (!next || (unsigned)next->values[BUFFER] != depth) continue;
        drawable->surface = egl.create_window(egl_display, next->config, id, 0);
        if (!drawable->surface) drawable->surface = egl.create_pixmap(egl_display, next->config, id, 0);
        if (!drawable->surface) continue;
        drawable->config = next;
        return drawable;
    }
    forget(drawable);
    return 0;
}

int glXMakeContextCurrent(void *x, XID draw, XID read, struct context *context) {
    struct context *old = now.context;
    struct drawable *to = 0, *from = 0;
    if (!context) {
        if (!old) return 1;
        egl.bind_api(old->api);
        if (!egl.make_current(egl_display, 0, 0, 0)) return 0;
    } else {
        if (!prepare(x)) return 0;
        if (draw && !(to = surface_of(x, draw, context->config))) return 0;
        if (read && !(from = read == draw ? to : surface_of(x, read, context->config))) return 0;
        if (old && old->api != context->api) {
            egl.bind_api(old->api);
            egl.make_current(egl_display, 0, 0, 0);
        }
        egl.bind_api(context->api);
        if (!egl.make_current(egl_display, to ? to->surface : 0, from ? from->surface : 0,
                              context->context))
            return 0;
        egl.swap_interval(egl_display, interval);
    }
    struct drawable *before[] = {find_drawable(now.draw), find_drawable(now.read)};
    if (to) to->current++;
    if (from) from->current++;
    if (context) context->current++;
    for (int i = 0; old && i < 2; i++)
        if (before[i] && before[i]->current) before[i]->current--;
    if (old && !--old->current && old->dropped) drop(old);
    now.context = context;
    now.display = context ? x : 0;
    now.draw = context ? draw : 0;
    now.read = context ? read : 0;
    return 1;
}

int glXMakeCurrent(void *x, XID drawable, struct context *context) {
    return glXMakeContextCurrent(x, drawable, drawable, context);
}

void glXSwapBuffers(void *x, XID id) {
    (void)x;
    struct drawable *drawable = find_drawable(id);
    if (drawable && drawable->surface) egl.swap_buffers(egl_display, drawable->surface);
}

struct context *glXGetCurrentContext(void) { return now.context; }
void *glXGetCurrentDisplay(void) { return now.display; }
XID glXGetCurrentDrawable(void) { return now.draw; }
XID glXGetCurrentReadDrawable(void) { return now.read; }

XID glXCreateWindow(void *x, struct config *config, XID window, const int *list) {
    (void)list;
    return prepare(x) && new_drawable(window, config) ? window : 0;
}

XID glXCreatePixmap(void *x, struct config *config, XID pixmap, const int *list) {
    return glXCreateWindow(x, config, pixmap, list);
}

XID glXCreateGLXPixmap(void *x, struct visual *visual, XID pixmap) {
    if (!visual || !prepare(x)) return 0;
    return glXCreateWindow(x, config_of_visual(visual->id), pixmap, 0);
}

XID glXCreatePbuffer(void *x, struct config *config, const int *list) {
    /* Numbers that the X server never gives. */
    static XID next = 0xE0000000;
    int ours[] = {0x3057, 0, 0x3056, 0, EGL_NONE};
    if (!config || !prepare(x)) return 0;
    for (; list && *list; list += 2) {
        if (*list == PBUFFER_WIDTH) ours[1] = list[1];
        if (*list == PBUFFER_HEIGHT) ours[3] = list[1];
    }
    void *surface = egl.create_pbuffer(egl_display, config->config, ours);
    struct drawable *drawable = surface ? new_drawable(next, config) : 0;
    if (!drawable) return 0;
    drawable->surface = surface;
    return next++;
}

static void destroy(XID id) {
    if (egl_display) forget(find_drawable(id));
}

void glXDestroyWindow(void *x, XID id) { (void)x, destroy(id); }
void glXDestroyPixmap(void *x, XID id) { (void)x, destroy(id); }
void glXDestroyGLXPixmap(void *x, XID id) { (void)x, destroy(id); }
void glXDestroyPbuffer(void *x, XID id) { (void)x, destroy(id); }

void glXQueryDrawable(void *x, XID id, int name, unsigned *value) {
    (void)x;
    struct drawable *drawable = find_drawable(id);
    int found = 0;
    if (name == 0x20F1) found = interval;
    if (name == FBCONFIG_ID && drawable && drawable->config) found = drawable->config->values[ID];
    if ((name == WIDTH || name == HEIGHT) && drawable && drawable->surface)
        egl.query_surface(egl_display, drawable->surface, name == WIDTH ? 0x3057 : 0x3056, &found);
    *value = found;
}

/* ---- The rest ---- */

int glXQueryExtension(void *x, int *error, int *event) {
    if (error) *error = 0;
    if (event) *event = 0;
    return prepare(x);
}

int glXQueryVersion(void *x, int *major, int *minor) {
    if (major) *major = 1;
    if (minor) *minor = 4;
    return prepare(x);
}

#define EXTENSIONS                                                                                 \
    "GLX_ARB_create_context GLX_ARB_create_context_no_error GLX_ARB_create_context_profile "       \
    "GLX_ARB_get_proc_address GLX_ARB_multisample GLX_EXT_create_context_es2_profile "             \
    "GLX_EXT_create_context_es_profile GLX_EXT_swap_control GLX_EXT_visual_info "                  \
    "GLX_EXT_visual_rating GLX_MESA_swap_control GLX_SGI_swap_control GLX_SGIX_fbconfig "          \
    "GLX_SGIX_pbuffer"

const char *glXQueryExtensionsString(void *x, int screen) {
    (void)screen;
    return prepare(x) ? EXTENSIONS : 0;
}

const char *glXGetClientString(void *x, int name) {
    (void)x;
    return name == 1 ? "Hollow Star OS" : name == 2 ? "1.4" : name == 3 ? EXTENSIONS : 0;
}

const char *glXQueryServerString(void *x, int screen, int name) {
    (void)screen;
    return glXGetClientString(x, name);
}

void glXSelectEvent(void *x, XID id, unsigned long mask) { (void)x, (void)id, (void)mask; }
void glXGetSelectedEvent(void *x, XID id, unsigned long *mask) {
    (void)x, (void)id;
    *mask = 0;
}
void glXUseXFont(XID font, int first, int count, int list) {
    (void)font, (void)first, (void)count, (void)list;
}
void glXWaitGL(void) {
    if (now.context) egl.wait_client();
}
void glXWaitX(void) {}

static int set_interval(int new) {
    if (new < 0) return BAD_VALUE;
    interval = new;
    if (now.context) egl.swap_interval(egl_display, new);
    return 0;
}

static void swap_interval_ext(void *x, XID id, int new) { (void)x, (void)id, set_interval(new); }
static int swap_interval(int new) { return set_interval(new); }
static int get_interval(void) { return interval; }

function *glXGetProcAddress(const unsigned char *name);
function *glXGetProcAddressARB(const unsigned char *name) { return glXGetProcAddress(name); }

/* The first ones are in the order in which libGL.so.1 has them. */
#define CORE 39
static const char *const names[] = {
    "glXChooseFBConfig", "glXChooseVisual", "glXCopyContext", "glXCreateContext", "glXCreateGLXPixmap",
    "glXCreateNewContext", "glXCreatePbuffer", "glXCreatePixmap", "glXCreateWindow",
    "glXDestroyContext", "glXDestroyGLXPixmap", "glXDestroyPbuffer", "glXDestroyPixmap",
    "glXDestroyWindow", "glXGetClientString", "glXGetConfig", "glXGetCurrentContext",
    "glXGetCurrentDrawable", "glXGetCurrentReadDrawable", "glXGetFBConfigAttrib", "glXGetFBConfigs",
    "glXGetProcAddress", "glXGetProcAddressARB", "glXGetSelectedEvent", "glXGetVisualFromFBConfig",
    "glXIsDirect", "glXMakeContextCurrent", "glXMakeCurrent", "glXQueryContext", "glXQueryDrawable",
    "glXQueryExtension", "glXQueryExtensionsString", "glXQueryServerString", "glXQueryVersion",
    "glXSelectEvent", "glXSwapBuffers", "glXUseXFont", "glXWaitGL", "glXWaitX",
    "glXGetCurrentDisplay", "glXGetCurrentDisplayEXT", "glXCreateContextAttribsARB",
    "glXSwapIntervalEXT", "glXSwapIntervalMESA", "glXSwapIntervalSGI", "glXGetSwapIntervalMESA",
    "glXChooseFBConfigSGIX", "glXGetFBConfigAttribSGIX", "glXGetVisualFromFBConfigSGIX",
    "glXCreateContextWithConfigSGIX",
};
#define F(name) (function *)name
__attribute__((visibility("default"))) function *const __GLXGL_CORE_FUNCTIONS[CORE] = {
    F(glXChooseFBConfig), F(glXChooseVisual), F(glXCopyContext), F(glXCreateContext),
    F(glXCreateGLXPixmap), F(glXCreateNewContext), F(glXCreatePbuffer), F(glXCreatePixmap),
    F(glXCreateWindow), F(glXDestroyContext), F(glXDestroyGLXPixmap), F(glXDestroyPbuffer),
    F(glXDestroyPixmap), F(glXDestroyWindow), F(glXGetClientString), F(glXGetConfig),
    F(glXGetCurrentContext), F(glXGetCurrentDrawable), F(glXGetCurrentReadDrawable),
    F(glXGetFBConfigAttrib), F(glXGetFBConfigs), F(glXGetProcAddress), F(glXGetProcAddressARB),
    F(glXGetSelectedEvent), F(glXGetVisualFromFBConfig), F(glXIsDirect), F(glXMakeContextCurrent),
    F(glXMakeCurrent), F(glXQueryContext), F(glXQueryDrawable), F(glXQueryExtension),
    F(glXQueryExtensionsString), F(glXQueryServerString), F(glXQueryVersion), F(glXSelectEvent),
    F(glXSwapBuffers), F(glXUseXFont), F(glXWaitGL), F(glXWaitX),
};
static function *const others[] = {
    F(glXGetCurrentDisplay), F(glXGetCurrentDisplay), F(glXCreateContextAttribsARB),
    F(swap_interval_ext), F(swap_interval), F(swap_interval), F(get_interval), F(glXChooseFBConfig),
    F(glXGetFBConfigAttrib), F(glXGetVisualFromFBConfig), F(glXCreateNewContext),
};
_Static_assert(sizeof names / sizeof *names == CORE + sizeof others / sizeof *others, "one for each");

function *glXGetProcAddress(const unsigned char *text) {
    const char *name = (const char *)text;
    for (size_t i = 0; i < sizeof names / sizeof *names; i++)
        if (same(names[i], name)) return i < CORE ? __GLXGL_CORE_FUNCTIONS[i] : others[i - CORE];
    if (name[0] == 'g' && name[1] == 'l' && name[2] == 'X') return 0;
    return load() ? egl.get_address(name) : 0;
}

/* libGL.so.1 looks up the functions of extensions with this. `mutex` guards `place`, but every thread
 * writes the same value there. */
function *__glXGLLoadGLXFunction(const char *name, function **place, void *mutex) {
    (void)mutex;
    if (!*place) *place = glXGetProcAddress((const unsigned char *)name);
    return *place;
}
