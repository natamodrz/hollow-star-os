/* Uses libffi, libwayland, libxkbcommon and pixman as programs from Linux do.
 *
 *   exec          a window with a picture of pixman; typed text appears on the terminal
 *   exec check    checks the libraries and the server, then prints "LIBRARIES OK" */
#include <errno.h>
#include <ffi.h>
#include <pixman.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>
#include <wayland-client.h>
#include <wayland-cursor.h>
#include <xkbcommon/xkbcommon.h>

#include "xdg-shell-client-protocol.h"

static struct wl_compositor *compositor;
static struct wl_shm *shm;
static struct wl_seat *seat;
static struct xdg_wm_base *base;
static struct wl_surface *surface;
static struct xkb_context *context;
static struct xkb_keymap *keymap;
static struct xkb_state *keys;
static int width = 420, height = 260, configured, closed, frames, entered, failures, step;

static void check(int ok, const char *what) {
    printf("%s %s\n", ok ? "ok  " : "FAIL", what);
    failures += !ok;
}

/* libffi */

static double mixed(int a, double b, const char *c, long long d, float e, short f, void *g, int h, double i) {
    return a + b + c[0] + (double)d + e + f + (g == NULL) + h + i;
}

static void check_ffi(void) {
    int a = 1, h = -7;
    double b = 0.5, i = 2.25, result = 0;
    const char *c = "A";
    long long d = 1LL << 40;
    float e = 0.25f;
    short f = -3;
    void *g = NULL;
    ffi_type *types[] = {&ffi_type_sint, &ffi_type_double, &ffi_type_pointer, &ffi_type_sint64, &ffi_type_float,
                         &ffi_type_sshort, &ffi_type_pointer, &ffi_type_sint, &ffi_type_double};
    void *values[] = {&a, &b, &c, &d, &e, &f, &g, &h, &i};
    ffi_cif cif;
    check(ffi_prep_cif(&cif, FFI_DEFAULT_ABI, 9, &ffi_type_double, types) == FFI_OK, "ffi_prep_cif");
    ffi_call(&cif, FFI_FN(mixed), &result, values);
    check(result == mixed(a, b, c, d, e, f, g, h, i), "ffi_call with nine different values");
}

/* pixman */

static void draw(uint32_t *pixels, int w, int h, int moved) {
    pixman_image_t *out = pixman_image_create_bits(PIXMAN_x8r8g8b8, w, h, pixels, w * 4);
    pixman_point_fixed_t from = {0, 0}, to = {pixman_int_to_fixed(w), pixman_int_to_fixed(h)};
    pixman_gradient_stop_t stops[] = {{0, {0x1300, 0x1900, 0x2600, 0xffff}},
                                      {pixman_fixed_1, {0xF400, 0xB400, 0x1A00, 0xffff}}};
    pixman_image_t *sky = pixman_image_create_linear_gradient(&from, &to, stops, 2);
    pixman_image_composite32(PIXMAN_OP_SRC, sky, NULL, out, 0, 0, 0, 0, 0, 0, w, h);
    pixman_color_t glass = {0x4000, 0x6000, 0x8000, 0x8000};
    pixman_image_t *fill = pixman_image_create_solid_fill(&glass);
    pixman_image_composite32(PIXMAN_OP_OVER, fill, NULL, out, 0, 0, 0, 0, moved % (w - 80), h / 3, 80, h / 3);
    pixman_image_unref(fill);
    pixman_image_unref(sky);
    pixman_image_unref(out);
}

static void check_pixman(void) {
    uint32_t pixels[64 * 8];
    memset(pixels, 0, sizeof pixels);
    pixman_image_t *out = pixman_image_create_bits(PIXMAN_x8r8g8b8, 64, 8, pixels, 64 * 4);
    pixman_color_t red = {0xffff, 0, 0, 0xffff}, half = {0, 0, 0x8000, 0x8000};
    pixman_image_t *first = pixman_image_create_solid_fill(&red), *second = pixman_image_create_solid_fill(&half);
    pixman_image_composite32(PIXMAN_OP_SRC, first, NULL, out, 0, 0, 0, 0, 0, 0, 64, 8);
    pixman_image_composite32(PIXMAN_OP_OVER, second, NULL, out, 0, 0, 0, 0, 32, 0, 32, 8);
    uint32_t mix = pixels[40] & 0xffffff;
    check((pixels[3] & 0xffffff) == 0xff0000, "pixman fills");
    check(mix == 0x7f0080 || mix == 0x800080, "pixman mixes colors");
    pixman_region32_t a, b;
    pixman_region32_init_rect(&a, 0, 0, 10, 10);
    pixman_region32_init_rect(&b, 5, 5, 10, 10);
    pixman_region32_subtract(&a, &a, &b);
    check(pixman_region32_n_rects(&a) == 2, "regions of pixman");
    pixman_region32_fini(&a);
    pixman_region32_fini(&b);
    pixman_image_unref(first);
    pixman_image_unref(second);
    pixman_image_unref(out);
}

/* Keyboard */

static void key_map(void *data, struct wl_keyboard *keyboard, uint32_t format, int32_t fd, uint32_t size) {
    (void)data, (void)keyboard;
    char *text = mmap(NULL, size, PROT_READ, MAP_PRIVATE, fd, 0);
    close(fd);
    if (format != WL_KEYBOARD_KEYMAP_FORMAT_XKB_V1 || text == MAP_FAILED) return;
    keymap = xkb_keymap_new_from_string(context, text, XKB_KEYMAP_FORMAT_TEXT_V1, 0);
    munmap(text, size);
    if (keymap) keys = xkb_state_new(keymap);
}

static void key_enter(void *data, struct wl_keyboard *k, uint32_t serial, struct wl_surface *s, struct wl_array *a) {
    (void)data, (void)k, (void)serial, (void)a;
    entered += s == surface;
}

static void key_leave(void *data, struct wl_keyboard *k, uint32_t serial, struct wl_surface *s) {
    (void)data, (void)k, (void)serial, (void)s;
}

static void key_pressed(void *data, struct wl_keyboard *k, uint32_t serial, uint32_t time, uint32_t key, uint32_t state) {
    (void)data, (void)k, (void)serial, (void)time;
    char text[16] = "", name[64] = "";
    if (state != WL_KEYBOARD_KEY_STATE_PRESSED || !keys) return;
    xkb_state_key_get_utf8(keys, key + 8, text, sizeof text);
    xkb_keysym_get_name(xkb_state_key_get_one_sym(keys, key + 8), name, sizeof name);
    printf("typed \"%s\" (%s)\n", (unsigned char)text[0] < ' ' ? "" : text, name);
}

static void key_modifiers(void *data, struct wl_keyboard *k, uint32_t serial, uint32_t down, uint32_t latched,
                          uint32_t locked, uint32_t group) {
    (void)data, (void)k, (void)serial;
    if (keys) xkb_state_update_mask(keys, down, latched, locked, 0, 0, group);
}

static void key_repeat(void *data, struct wl_keyboard *k, int32_t rate, int32_t delay) {
    (void)data, (void)k, (void)rate, (void)delay;
}

static const struct wl_keyboard_listener key_events = {key_map,     key_enter,     key_leave,
                                                       key_pressed, key_modifiers, key_repeat};

static void check_keys(void) {
    const int A = 30 + 8, SHIFT = 42 + 8, ALT_GR = 100 + 8;
    char text[16] = "";
    check(keymap != NULL, "xkbcommon reads the keyboard map of the server");
    if (!keymap) return;
    struct xkb_state *state = xkb_state_new(keymap);
    xkb_state_key_get_utf8(state, A, text, sizeof text);
    check(!strcmp(text, "a"), "the key A is a");
    xkb_state_update_key(state, SHIFT, XKB_KEY_DOWN);
    xkb_state_key_get_utf8(state, A, text, sizeof text);
    check(!strcmp(text, "A"), "with Shift it is A");
    xkb_state_update_key(state, SHIFT, XKB_KEY_UP);
    xkb_state_update_key(state, ALT_GR, XKB_KEY_DOWN);
    xkb_state_key_get_utf8(state, A, text, sizeof text);
    check(!strcmp(text, "ą"), "with the right Alt it is ą");
    xkb_state_unref(state);
}

/* Window */

static void found(void *data, struct wl_registry *registry, uint32_t name, const char *interface, uint32_t version) {
    (void)data;
#define WANT(place, type, most) \
    if (!strcmp(interface, type.name)) place = wl_registry_bind(registry, name, &type, version < most ? version : most)
    WANT(compositor, wl_compositor_interface, 4);
    WANT(shm, wl_shm_interface, 1);
    WANT(seat, wl_seat_interface, 5);
    WANT(base, xdg_wm_base_interface, 2);
}

static void lost(void *data, struct wl_registry *registry, uint32_t name) {
    (void)data, (void)registry, (void)name;
}

static const struct wl_registry_listener globals = {found, lost};

static void ping(void *data, struct xdg_wm_base *b, uint32_t serial) {
    (void)data;
    xdg_wm_base_pong(b, serial);
}

static const struct xdg_wm_base_listener base_events = {ping};

static void size_now(void *data, struct xdg_surface *s, uint32_t serial) {
    (void)data;
    xdg_surface_ack_configure(s, serial);
    configured = 1;
}

static const struct xdg_surface_listener surface_events = {size_now};

static void size_wanted(void *data, struct xdg_toplevel *t, int32_t w, int32_t h, struct wl_array *states) {
    (void)data, (void)t, (void)states;
    if (w > 0 && h > 0) width = w, height = h;
}

static void close_wanted(void *data, struct xdg_toplevel *t) {
    (void)data, (void)t;
    closed = 1;
}

/* The two that only newer servers send. */
static void most_size(void *data, struct xdg_toplevel *t, int32_t w, int32_t h) {
    (void)data, (void)t, (void)w, (void)h;
}
static void abilities(void *data, struct xdg_toplevel *t, struct wl_array *a) {
    (void)data, (void)t, (void)a;
}

static const struct xdg_toplevel_listener toplevel_events = {size_wanted, close_wanted, most_size, abilities};

static void show(void);

static void shown(void *data, struct wl_callback *callback, uint32_t time) {
    (void)data, (void)time;
    wl_callback_destroy(callback);
    frames++;
    show();
}

static const struct wl_callback_listener frame_events = {shown};

static void released(void *data, struct wl_buffer *buffer) {
    (void)data;
    wl_buffer_destroy(buffer);
}

static const struct wl_buffer_listener buffer_events = {released};

static void show(void) {
    size_t bytes = (size_t)width * height * 4;
    int fd = memfd_create("picture", MFD_CLOEXEC);
    if (fd < 0 || ftruncate(fd, bytes)) {
        perror("memory for a picture");
        exit(1);
    }
    uint32_t *pixels = mmap(NULL, bytes, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    draw(pixels, width, height, step += 3);
    munmap(pixels, bytes);
    struct wl_shm_pool *pool = wl_shm_create_pool(shm, fd, bytes);
    struct wl_buffer *buffer = wl_shm_pool_create_buffer(pool, 0, width, height, width * 4, WL_SHM_FORMAT_XRGB8888);
    wl_shm_pool_destroy(pool);
    close(fd);
    wl_buffer_add_listener(buffer, &buffer_events, NULL);
    wl_callback_add_listener(wl_surface_frame(surface), &frame_events, NULL);
    wl_surface_attach(surface, buffer, 0, 0);
    wl_surface_damage_buffer(surface, 0, 0, width, height);
    wl_surface_commit(surface);
}

int main(int argc, char **argv) {
    int checking = argc > 1 && !strcmp(argv[1], "check");
    setvbuf(stdout, NULL, _IOLBF, 0);
    if (checking) {
        check_ffi();
        check_pixman();
    }
    struct wl_display *display = wl_display_connect(NULL);
    if (!display) {
        printf("FAIL no Wayland server: %s\n", strerror(errno));
        return 1;
    }
    context = xkb_context_new(XKB_CONTEXT_NO_FLAGS);
    if (!context) {
        puts("FAIL xkb_context_new");
        return 1;
    }
    wl_registry_add_listener(wl_display_get_registry(display), &globals, NULL);
    wl_display_roundtrip(display);
    if (!compositor || !shm || !seat || !base) {
        puts("FAIL the server has not everything");
        return 1;
    }
    struct wl_keyboard *keyboard = wl_seat_get_keyboard(seat);
    wl_keyboard_add_listener(keyboard, &key_events, NULL);
    xdg_wm_base_add_listener(base, &base_events, NULL);
    surface = wl_compositor_create_surface(compositor);
    struct xdg_surface *role = xdg_wm_base_get_xdg_surface(base, surface);
    struct xdg_toplevel *window = xdg_surface_get_toplevel(role);
    xdg_surface_add_listener(role, &surface_events, NULL);
    xdg_toplevel_add_listener(window, &toplevel_events, NULL);
    xdg_toplevel_set_title(window, "libwayland");
    wl_surface_commit(surface);
    while (!configured && wl_display_dispatch(display) >= 0) {}
    show();
    while (!closed && !(checking && frames >= 30 && entered) && wl_display_dispatch(display) >= 0) {}
    if (checking) {
        check_keys();
        check(frames >= 30, "libwayland shows pictures");
        check(entered, "the window gets the keyboard");
        struct wl_cursor_theme *theme = wl_cursor_theme_load(NULL, 24, shm);
        check(theme && wl_cursor_theme_get_cursor(theme, "left_ptr"), "libwayland-cursor");
        if (theme) wl_cursor_theme_destroy(theme);
        check(wl_display_roundtrip(display) >= 0, "the server agrees with everything");
    }
    xdg_toplevel_destroy(window);
    xdg_surface_destroy(role);
    wl_surface_destroy(surface);
    wl_display_disconnect(display);
    if (checking) printf(failures ? "LIBRARIES FAILED: %d\n" : "LIBRARIES OK\n", failures);
    return failures != 0;
}
