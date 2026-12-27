/* A small Wayland client without libwayland, to check the server (`userland/wayland`).
 *
 *   WaylandTest          a window with moving colors; it shows the pointer and prints keys
 *   WaylandTest two      two windows
 *   WaylandTest check    checks the server alone and prints "WAYLAND OK"
 *
 * A message is the number of an object, its length and the number of the request or event, and
 * the arguments in words of 4 bytes. */
#include <errno.h>
#include <poll.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

enum { COMPOSITOR = 0, SHM, SEAT, OUTPUT, WM_BASE, DECORATIONS, SUBCOMPOSITOR, GLOBALS };
static const char *const names[GLOBALS] = {"wl_compositor", "wl_shm",      "wl_seat",
                                           "wl_output",     "xdg_wm_base", "zxdg_decoration_manager_v1",
                                           "wl_subcompositor"};
static const uint32_t versions[GLOBALS] = {4, 1, 5, 3, 2, 1, 1};

struct window {
    uint32_t surface, xdg, toplevel, decoration, buffer, frame;
    int width, height;   /* of the picture */
    int wanted_w, wanted_h; /* from the server */
    int configured, closed, frames, active;
    int x, y, inside; /* pointer */
};

static int server = -1;
static uint32_t last = 1, objects[GLOBALS], registry, keyboard, pointer, pool;
static uint32_t free_ids[256];
static int free_count;
static struct window windows[2];
static int window_count;
static uint8_t input[65536];
static size_t input_len;
static int input_fds[8], input_fd_count;
static uint32_t *pixels;
static int memory = -1;
static size_t memory_size;
static int releases, server_error, ended, keymap_ok, entered, left_mouse, typed, callbacks;
static uint32_t sync_id;
static int synced;
static int failures;

static void check(int ok, const char *what) {
    printf("%s %s\n", ok ? "ok  " : "FAIL", what);
    if (!ok) failures++;
}

static uint32_t new_id(void) { return free_count ? free_ids[--free_count] : ++last; }

/* Sends a request with `count` words, `text` as a string after the first of them if it is not
 * null, and a descriptor if it is not negative. */
static void ask(uint32_t object, int code, const uint32_t *words, int count, const char *text, int fd) {
    uint32_t message[64] = {object};
    size_t at = 2;
    int first = text && count ? 1 : 0;
    for (int i = 0; i < first; i++) message[at++] = words[i];
    if (text) {
        size_t len = strlen(text) + 1;
        message[at++] = len;
        memcpy(&message[at], text, len);
        at += (len + 3) / 4;
    }
    for (int i = first; i < count; i++) message[at++] = words[i];
    message[1] = at * 4 << 16 | code;

    struct iovec part = {message, at * 4};
    char control[CMSG_SPACE(sizeof(int))] = {0};
    struct msghdr whole = {0};
    whole.msg_iov = &part;
    whole.msg_iovlen = 1;
    if (fd >= 0) {
        whole.msg_control = control;
        whole.msg_controllen = sizeof control;
        struct cmsghdr *cmsg = CMSG_FIRSTHDR(&whole);
        cmsg->cmsg_level = SOL_SOCKET;
        cmsg->cmsg_type = SCM_RIGHTS;
        cmsg->cmsg_len = CMSG_LEN(sizeof(int));
        memcpy(CMSG_DATA(cmsg), &fd, sizeof(int));
    }
    if (sendmsg(server, &whole, MSG_NOSIGNAL) < 0) ended = 1;
}

#define WORDS(...) (const uint32_t[]){__VA_ARGS__}, sizeof((uint32_t[]){__VA_ARGS__}) / 4
#define ASK(object, code, ...) ask(object, code, WORDS(__VA_ARGS__), NULL, -1)
#define ASK_ONLY(object, code) ask(object, code, NULL, 0, NULL, -1)

static struct window *window_of(uint32_t id) {
    for (int i = 0; i < window_count; i++)
        if (id && (windows[i].surface == id || windows[i].xdg == id || windows[i].toplevel == id ||
                   windows[i].frame == id || windows[i].buffer == id))
            return &windows[i];
    return NULL;
}

static void keymap(uint32_t format, uint32_t size) {
    if (!input_fd_count) return;
    int fd = input_fds[0];
    input_fd_count--;
    memmove(input_fds, input_fds + 1, input_fd_count * sizeof(int));
    char *text = mmap(NULL, size, PROT_READ, MAP_PRIVATE, fd, 0);
    keymap_ok = format == 1 && text != MAP_FAILED && !strncmp(text, "xkb_keymap {", 12) &&
                text[size - 1] == 0 && strstr(text, "aogonek");
    if (text != MAP_FAILED) munmap(text, size);
    close(fd);
}

static struct window *with_pointer(void) {
    for (int i = 0; i < window_count; i++)
        if (windows[i].inside) return &windows[i];
    return NULL;
}

static void event(uint32_t object, int code, const uint32_t *args) {
    struct window *window = window_of(object);
    if (object == 1 && code == 0) {
        server_error++;
        printf("The server refuses object %u: %s\n", args[0], (const char *)&args[3]);
    } else if (object == 1 && code == 1) {
        if (free_count < 256) free_ids[free_count++] = args[0];
    } else if (object == sync_id && object) {
        synced = 1;
        sync_id = 0;
    } else if (object == registry && code == 0) {
        for (int i = 0; i < GLOBALS; i++) {
            if (strcmp((const char *)&args[2], names[i])) continue;
            uint32_t version = args[2 + (args[1] + 3) / 4];
            if (version < versions[i]) continue;
            objects[i] = new_id();
            /* The name goes between the number and the version with the new object. */
            ask(registry, 0, WORDS(args[0], versions[i], objects[i]), names[i], -1);
        }
    } else if (object == objects[WM_BASE] && code == 0) {
        ASK(object, 3, args[0]);
    } else if (object == keyboard && keyboard) {
        if (code == 0) keymap(args[0], args[1]);
        if (code == 1 || code == 2) {
            struct window *it = window_of(args[1]);
            if (it) it->active = code == 1;
            entered += code == 1;
        }
        if (code == 3) {
            printf("key %u %s\n", args[2], args[3] ? "down" : "up");
            typed++;
        }
        if (code == 4) printf("modifiers %u, locked %u\n", args[1], args[3]);
    } else if (object == pointer && pointer) {
        struct window *it = with_pointer();
        if (code == 0 && (it = window_of(args[1]))) {
            it->inside = 1;
            it->x = (int)args[2] / 256, it->y = (int)args[3] / 256;
            printf("pointer enters window %d\n", (int)(it - windows) + 1);
        } else if (code == 1 && (it = window_of(args[1]))) {
            it->inside = 0;
            printf("pointer leaves window %d\n", (int)(it - windows) + 1);
        } else if (code == 2 && it) {
            it->x = (int)args[1] / 256, it->y = (int)args[2] / 256;
        } else if (code == 3 && it) {
            printf("button %u %s at %d,%d\n", args[2], args[3] ? "down" : "up", it->x, it->y);
            left_mouse++;
        } else if (code == 4) {
            printf("wheel %d\n", (int)args[2] / 256);
        }
    } else if (window && object == window->toplevel) {
        if (code == 0) window->wanted_w = args[0], window->wanted_h = args[1];
        if (code == 1) window->closed = 1;
    } else if (window && object == window->xdg) {
        ASK(object, 4, args[0]);
        window->configured++;
    } else if (window && object == window->frame) {
        window->frame = 0;
        callbacks++;
    } else if (window && object == window->buffer) {
        releases++;
    }
}

/* Reads and handles events; waits at most `ms` for the first. */
static void events(int ms) {
    struct pollfd wait = {.fd = server, .events = POLLIN};
    if (ended || poll(&wait, 1, ms) <= 0) return;
    char control[CMSG_SPACE(4 * sizeof(int))];
    struct iovec part = {input + input_len, sizeof input - input_len};
    struct msghdr whole = {0};
    whole.msg_iov = &part;
    whole.msg_iovlen = 1;
    whole.msg_control = control;
    whole.msg_controllen = sizeof control;
    ssize_t got = recvmsg(server, &whole, 0);
    if (got <= 0) {
        ended = 1;
        return;
    }
    for (struct cmsghdr *c = CMSG_FIRSTHDR(&whole); c; c = CMSG_NXTHDR(&whole, c)) {
        int count = (c->cmsg_len - CMSG_LEN(0)) / sizeof(int);
        for (int i = 0; i < count && input_fd_count < 8; i++)
            memcpy(&input_fds[input_fd_count++], CMSG_DATA(c) + i * sizeof(int), sizeof(int));
    }
    input_len += got;
    size_t at = 0;
    while (input_len - at >= 8) {
        uint32_t head[2];
        memcpy(head, input + at, 8);
        size_t len = head[1] >> 16;
        if (len < 8 || input_len - at < len) break;
        static uint32_t args[16384];
        memcpy(args, input + at + 8, len - 8);
        event(head[0], head[1] & 0xFFFF, args);
        at += len;
    }
    memmove(input, input + at, input_len - at);
    input_len -= at;
}

static long now_ms(void) {
    struct timespec now;
    clock_gettime(CLOCK_MONOTONIC, &now);
    return now.tv_sec * 1000 + now.tv_nsec / 1000000;
}

/* Handles events until `*what` is at least `value`, or 3 seconds have passed. */
static int until(const int *what, int value) {
    long end = now_ms() + 3000;
    while (*what < value && !ended && now_ms() < end) events(100);
    return *what >= value;
}

/* Waits until the server has done everything so far. */
static int round_trip(void) {
    synced = 0;
    sync_id = new_id();
    ASK(1, 0, sync_id);
    return until(&synced, 1);
}

static int connect_server(void) {
    struct sockaddr_un address = {.sun_family = AF_UNIX};
    const char *folder = getenv("XDG_RUNTIME_DIR"), *name = getenv("WAYLAND_DISPLAY");
    if (!folder || !name) return -1;
    snprintf(address.sun_path, sizeof address.sun_path, "%s/%s", folder, name);
    int fd = socket(AF_UNIX, SOCK_STREAM, 0);
    if (connect(fd, (struct sockaddr *)&address, sizeof address)) {
        close(fd);
        return -1;
    }
    return fd;
}

static int start(void) {
    server = connect_server();
    if (server < 0) return -1;
    registry = new_id();
    ASK(1, 1, registry);
    round_trip();
    for (int i = 0; i < GLOBALS; i++)
        if (!objects[i]) return -1;
    pointer = new_id();
    ASK(objects[SEAT], 0, pointer);
    keyboard = new_id();
    ASK(objects[SEAT], 1, keyboard);
    return 0;
}

static struct window *open_window(const char *title, int width, int height) {
    struct window *window = &windows[window_count++];
    memset(window, 0, sizeof *window);
    window->width = width, window->height = height;
    window->surface = new_id();
    ASK(objects[COMPOSITOR], 0, window->surface);
    window->xdg = new_id();
    ASK(objects[WM_BASE], 2, window->xdg, window->surface);
    window->toplevel = new_id();
    ASK(window->xdg, 1, window->toplevel);
    ask(window->toplevel, 2, NULL, 0, title, -1);
    ask(window->toplevel, 3, NULL, 0, "org.hollowstar.WaylandTest", -1);
    ASK(window->toplevel, 8, 120, 80);
    window->decoration = new_id();
    ASK(objects[DECORATIONS], 1, window->decoration, window->toplevel);
    ASK_ONLY(window->surface, 6);
    return window;
}

/* Memory for two pictures of this size, one after the other. */
static int need(size_t bytes) {
    size_t size = 2 * bytes;
    if (size <= memory_size) return 0;
    if (memory < 0) memory = memfd_create("pictures", MFD_CLOEXEC);
    if (ftruncate(memory, size)) return -1;
    if (pixels) munmap(pixels, memory_size);
    pixels = mmap(NULL, size, PROT_READ | PROT_WRITE, MAP_SHARED, memory, 0);
    if (pixels == MAP_FAILED) return -1;
    memory_size = size;
    if (pool) {
        ASK(pool, 2, size);
    } else {
        pool = new_id();
        ask(objects[SHM], 0, WORDS(pool, size), NULL, memory);
    }
    return 0;
}

static size_t largest(void) {
    size_t most = 0;
    for (int i = 0; i < window_count; i++) {
        size_t bytes = (size_t)windows[i].width * windows[i].height * 4;
        if (bytes > most) most = bytes;
    }
    return most;
}

static void paint(struct window *window) {
    int w = window->width, h = window->height, step = window->frames * 2;
    size_t offset = window == &windows[1] ? memory_size / 2 : 0;
    uint32_t *out = pixels + offset / 4;
    for (int y = 0; y < h; y++)
        for (int x = 0; x < w; x++) {
            int dx = x - window->x, dy = y - window->y;
            uint32_t color = (uint32_t)((x + step) & 255) << 16 | (uint32_t)(y * 255 / h) << 8 | 0x60;
            if (window->inside && dx * dx + dy * dy < 100) color = 0xF4B41A;
            if (x < 4 || y < 4 || x >= w - 4 || y >= h - 4)
                color = window->active ? 0xFFFFFF : 0x808080;
            out[y * w + x] = 0xFF000000 | color;
        }
    if (window->buffer) ASK_ONLY(window->buffer, 0);
    window->buffer = new_id();
    ASK(pool, 0, window->buffer, offset, w, h, w * 4, 1);
    ASK(window->surface, 1, window->buffer, 0, 0);
    ASK(window->surface, 9, 0, 0, w, h);
    window->frame = new_id();
    ASK(window->surface, 3, window->frame);
    ASK_ONLY(window->surface, 6);
    window->frames++;
}

static void close_window(struct window *window) {
    if (window->buffer) ASK_ONLY(window->buffer, 0);
    ASK_ONLY(window->decoration, 0);
    ASK_ONLY(window->toplevel, 0);
    ASK_ONLY(window->xdg, 0);
    ASK_ONLY(window->surface, 0);
    memset(window, 0, sizeof *window);
}

/* A picture inside a window: it appears with the next one of the window, or at once. */
static void check_layers(struct window *window) {
    uint32_t surface = new_id(), layer, region, picture;
    ASK(objects[COMPOSITOR], 0, surface);
    layer = new_id();
    ASK(objects[SUBCOMPOSITOR], 1, layer, surface, window->surface);
    ASK(layer, 1, 20, 30);
    ASK(layer, 3, window->surface);
    ASK(layer, 2, window->surface);
    region = new_id();
    ASK(objects[COMPOSITOR], 1, region);
    ASK(surface, 5, region);
    ASK_ONLY(region, 0);
    picture = new_id();
    ASK(pool, 0, picture, 0, 64, 48, 256, 0);
    ASK(surface, 1, picture, 0, 0);
    ASK(surface, 2, 0, 0, 64, 48);
    window->frame = new_id();
    int before = callbacks;
    ASK(surface, 3, window->frame);
    ASK_ONLY(surface, 6);
    round_trip();
    events(100);
    check(callbacks == before, "a wl_subsurface waits for its window");
    ASK_ONLY(window->surface, 6);
    check(until(&callbacks, before + 1), "and appears with it");
    ASK_ONLY(layer, 5);
    ASK(surface, 1, picture, 0, 0);
    ASK(surface, 2, 0, 0, 64, 48);
    window->frame = new_id();
    ASK(surface, 3, window->frame);
    ASK_ONLY(surface, 6);
    check(until(&callbacks, before + 2), "or without it");
    paint(window);
    check(until(&callbacks, before + 3) && !server_error, "the window under it changes as well");
    ASK_ONLY(layer, 0);
    ASK_ONLY(surface, 0);
    ASK_ONLY(picture, 0);
    callbacks = before;
    check(round_trip() && !server_error, "wl_subsurface.destroy");
}

static void checks(void) {
    check(round_trip() && !server_error, "wl_display.sync");
    struct window *one = open_window("Wayland 1", 320, 200);
    check(until(&one->configured, 1) && !releases, "xdg_surface.configure before the first picture");
    check(!need(largest()), "memory for pictures");
    paint(one);
    check(until(&callbacks, 1), "wl_surface.frame when the picture is on the screen");
    check(until(&releases, 1), "wl_buffer.release");
    check(until(&keymap_ok, 1), "a keyboard map of xkb");
    check(until(&entered, 1) && one->active, "the new window gets the keyboard");

    long begin = now_ms();
    for (int i = 0; i < 30 && !ended; i++) {
        int before = callbacks;
        paint(one);
        until(&callbacks, before + 1);
    }
    long passed = now_ms() - begin;
    printf("30 pictures in %ld ms\n", passed);
    check(callbacks == 31 && passed >= 400, "pictures follow the screen");

    check_layers(one);

    one->width = 400, one->height = 300;
    check(!need(largest()), "wl_shm_pool.resize");
    paint(one);
    check(until(&callbacks, 32) && !server_error, "a window of another size");

    struct window *two = open_window("Wayland 2", 200, 150);
    until(&two->configured, 1);
    paint(two);
    check(until(&callbacks, 33) && until(&two->active, 1) && !one->active, "a second window");
    ask(two->toplevel, 2, NULL, 0, "Zażółć gęślą jaźń", -1);
    int before = two->configured;
    ASK_ONLY(two->toplevel, 9);
    check(until(&two->configured, before + 1) && two->wanted_w > 400, "xdg_toplevel.set_maximized");
    before = two->configured;
    ASK_ONLY(two->toplevel, 10);
    check(until(&two->configured, before + 1) && two->wanted_w == 200 && two->wanted_h == 150,
          "back to the size before");
    close_window(two);
    check(until(&one->active, 1) && round_trip(), "the first window goes on alone");
    paint(one);
    check(until(&callbacks, 34) && !server_error && !ended, "and shows pictures");

    /* Somebody else makes a mistake. */
    int mine = server;
    server = connect_server();
    ASK(77, 0, 1);
    char answer[256];
    ssize_t len = recv(server, answer, sizeof answer, 0);
    uint32_t head[2] = {0};
    if (len >= 8) memcpy(head, answer, 8);
    check(head[0] == 1 && (head[1] & 0xFFFF) == 0, "an error for a wrong request");
    check(recv(server, answer, sizeof answer, 0) == 0, "which ends that connection");
    close(server);
    server = mine;
    check(round_trip() && !server_error, "but not the others");
    close_window(one);
    check(round_trip(), "everything closes");
}

int main(int argc, char **argv) {
    const char *mode = argc > 1 ? argv[1] : "";
    setvbuf(stdout, NULL, _IOLBF, 0);
    if (start()) {
        printf("FAIL no Wayland server: %s\n", strerror(errno));
        return 1;
    }
    if (!strcmp(mode, "check")) {
        checks();
        printf(failures ? "WAYLAND FAILED: %d\n" : "WAYLAND OK\n", failures);
        return failures != 0;
    }
    open_window("Wayland", 480, 320);
    if (!strcmp(mode, "two")) open_window("Wayland 2", 300, 200);
    int open = window_count;
    while (open && !ended) {
        for (int i = 0; i < window_count; i++) {
            struct window *window = &windows[i];
            if (!window->surface) continue;
            if (window->closed) {
                close_window(window);
                open--;
                continue;
            }
            if (!window->configured || window->frame) continue;
            if (window->wanted_w > 0) window->width = window->wanted_w;
            if (window->wanted_h > 0) window->height = window->wanted_h;
            if (need(largest())) return 1;
            paint(window);
        }
        events(1000);
    }
    puts(ended ? "The server is gone" : "All windows are closed");
    return 0;
}
