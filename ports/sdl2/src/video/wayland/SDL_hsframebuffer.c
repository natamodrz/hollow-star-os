/*
  Pictures that the processor has drawn, for the Wayland driver of SDL 2.
  Part of the Hollow Star OS port of SDL2 (ports/sdl2), zlib license like SDL.

  Copyright (C) 2026 Hollow Star OS authors

  This software is provided 'as-is', without any express or implied
  warranty.  In no event will the authors be held liable for any damages
  arising from the use of this software.

  Permission is granted to anyone to use this software for any purpose,
  including commercial applications, and to alter it and redistribute it
  freely, subject to the following restrictions:

  1. The origin of this software must not be misrepresented; you must not
     claim that you wrote the original software. If you use this software
     in a product, an acknowledgment in the product documentation would be
     appreciated but is not required.
  2. Altered source versions must be plainly marked as such, and must not be
     misrepresented as being the original software.
  3. This notice may not be removed or altered from any source distribution.
*/
/* The driver of SDL 2 shows pictures only with EGL. This system has no EGL, so the pixels go to the
 * server in shared memory (wl_shm). */
#include "../../SDL_internal.h"

#ifdef SDL_VIDEO_DRIVER_WAYLAND

#include <sys/mman.h>
#include <unistd.h>

#include "../../core/unix/SDL_poll.h"
#include "../SDL_sysvideo.h"
#include "SDL_timer.h"
#include "SDL_waylandvideo.h"
#include "SDL_waylandwindow.h"

#define FRAMEBUFFER "_SDL_WaylandFramebuffer"
/* A window that nobody sees gets no answers, and the program goes on anyway. */
#define MOST_WAIT 50

typedef struct
{
    struct wl_buffer *buffer;
    Uint8 *pixels;
    SDL_bool busy;
} Picture;

typedef struct
{
    int w, h, pitch;
    Uint8 *drawn;    /* What the program draws. */
    Uint8 *shared;   /* Both pictures, one after the other. */
    Picture pictures[2];
    struct wl_event_queue *queue;
    struct wl_surface *surface; /* The one of the window, with the queue above. */
    struct wl_callback *frame;
} Framebuffer;

static void Released(void *data, struct wl_buffer *buffer)
{
    ((Picture *)data)->busy = SDL_FALSE;
}

static const struct wl_buffer_listener buffer_listener = { Released };

static void Shown(void *data, struct wl_callback *callback, uint32_t time)
{
    Framebuffer *fb = (Framebuffer *)data;
    wl_callback_destroy(callback);
    fb->frame = NULL;
}

static const struct wl_callback_listener frame_listener = { Shown };

static void Free(struct wl_display *display, Framebuffer *fb)
{
    int i;
    if (!fb) {
        return;
    }
    if (fb->frame) {
        wl_callback_destroy(fb->frame);
    }
    for (i = 0; i < 2; ++i) {
        if (fb->pictures[i].buffer) {
            wl_buffer_destroy(fb->pictures[i].buffer);
        }
    }
    if (fb->surface) {
        WAYLAND_wl_proxy_wrapper_destroy(fb->surface);
    }
    if (fb->queue) {
        WAYLAND_wl_event_queue_destroy(fb->queue);
    }
    if (fb->shared) {
        munmap(fb->shared, (size_t)fb->pitch * fb->h * 2);
    }
    SDL_free(fb->drawn);
    SDL_free(fb);
    WAYLAND_wl_display_flush(display);
}

void Wayland_DestroyWindowFramebuffer(_THIS, SDL_Window *window)
{
    Free(((SDL_VideoData *)_this->driverdata)->display, (Framebuffer *)SDL_SetWindowData(window, FRAMEBUFFER, NULL));
}

int Wayland_CreateWindowFramebuffer(_THIS, SDL_Window *window, Uint32 *format, void **pixels, int *pitch)
{
    SDL_VideoData *video = (SDL_VideoData *)_this->driverdata;
    SDL_WindowData *data = (SDL_WindowData *)window->driverdata;
    Framebuffer *fb;
    struct wl_shm_pool *pool;
    size_t bytes;
    int fd, i;

    Wayland_DestroyWindowFramebuffer(_this, window);
    if (!video->shm || !data || !data->surface) {
        return SDL_SetError("The window has no surface");
    }
    fb = (Framebuffer *)SDL_calloc(1, sizeof(*fb));
    if (!fb) {
        return SDL_OutOfMemory();
    }
    SDL_GetWindowSizeInPixels(window, &fb->w, &fb->h);
    fb->pitch = fb->w * 4;
    bytes = (size_t)fb->pitch * fb->h;
    fb->drawn = (Uint8 *)SDL_calloc(1, bytes);
    fd = fb->drawn ? memfd_create("SDL", MFD_CLOEXEC) : -1;
    if (fd < 0 || ftruncate(fd, bytes * 2) < 0) {
        if (fd >= 0) {
            close(fd);
        }
        Free(video->display, fb);
        return SDL_SetError("No shared memory for the window");
    }
    fb->shared = (Uint8 *)mmap(NULL, bytes * 2, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    if (fb->shared == MAP_FAILED) {
        fb->shared = NULL;
        close(fd);
        Free(video->display, fb);
        return SDL_SetError("mmap() failed");
    }
    fb->queue = WAYLAND_wl_display_create_queue(video->display);
    fb->surface = (struct wl_surface *)WAYLAND_wl_proxy_create_wrapper(data->surface);
    WAYLAND_wl_proxy_set_queue((struct wl_proxy *)fb->surface, fb->queue);

    pool = wl_shm_create_pool(video->shm, fd, bytes * 2);
    close(fd);
    for (i = 0; i < 2; ++i) {
        Picture *picture = &fb->pictures[i];
        picture->pixels = fb->shared + bytes * i;
        picture->buffer = wl_shm_pool_create_buffer(pool, bytes * i, fb->w, fb->h, fb->pitch, WL_SHM_FORMAT_XRGB8888);
        WAYLAND_wl_proxy_set_queue((struct wl_proxy *)picture->buffer, fb->queue);
        wl_buffer_add_listener(picture->buffer, &buffer_listener, picture);
    }
    wl_shm_pool_destroy(pool);

    SDL_SetWindowData(window, FRAMEBUFFER, fb);
    *format = SDL_PIXELFORMAT_RGB888;
    *pixels = fb->drawn;
    *pitch = fb->pitch;
    return 0;
}

/* Waits until the last picture was shown and one is free. Returns it, or NULL after MOST_WAIT. */
static Picture *Next(struct wl_display *display, Framebuffer *fb)
{
    const Uint32 end = SDL_GetTicks() + MOST_WAIT;
    for (;;) {
        Picture *free = !fb->pictures[0].busy ? &fb->pictures[0] : !fb->pictures[1].busy ? &fb->pictures[1] : NULL;
        Uint32 now;
        if (free && !fb->frame) {
            return free;
        }
        WAYLAND_wl_display_flush(display);
        if (WAYLAND_wl_display_prepare_read_queue(display, fb->queue) != 0) {
            if (WAYLAND_wl_display_dispatch_queue_pending(display, fb->queue) < 0) {
                return NULL;
            }
            continue;
        }
        now = SDL_GetTicks();
        if (SDL_TICKS_PASSED(now, end) ||
            SDL_IOReady(WAYLAND_wl_display_get_fd(display), SDL_IOR_READ, end - now) <= 0) {
            WAYLAND_wl_display_cancel_read(display);
            return free;
        }
        if (WAYLAND_wl_display_read_events(display) < 0 ||
            WAYLAND_wl_display_dispatch_queue_pending(display, fb->queue) < 0) {
            return NULL;
        }
    }
}

int Wayland_UpdateWindowFramebuffer(_THIS, SDL_Window *window, const SDL_Rect *rects, int numrects)
{
    struct wl_display *display = ((SDL_VideoData *)_this->driverdata)->display;
    SDL_WindowData *data = (SDL_WindowData *)window->driverdata;
    Framebuffer *fb = (Framebuffer *)SDL_GetWindowData(window, FRAMEBUFFER);
    Picture *picture;
    int i;

    if (!fb) {
        return SDL_SetError("The window has no framebuffer");
    }
    if (window->flags & SDL_WINDOW_HIDDEN) {
        /* A picture would show it. */
        return 0;
    }
    picture = Next(display, fb);
    if (!picture) {
        return 0;
    }
    SDL_memcpy(picture->pixels, fb->drawn, (size_t)fb->pitch * fb->h);
    picture->busy = SDL_TRUE;
    if (!fb->frame) {
        fb->frame = wl_surface_frame(fb->surface);
        wl_callback_add_listener(fb->frame, &frame_listener, fb);
    }
    wl_surface_attach(data->surface, picture->buffer, 0, 0);
    for (i = 0; i < numrects; ++i) {
        if (wl_surface_get_version(data->surface) >= WL_SURFACE_DAMAGE_BUFFER_SINCE_VERSION) {
            wl_surface_damage_buffer(data->surface, rects[i].x, rects[i].y, rects[i].w, rects[i].h);
        } else {
            wl_surface_damage(data->surface, 0, 0, SDL_MAX_SINT32, SDL_MAX_SINT32);
        }
    }
    wl_surface_commit(data->surface);
    WAYLAND_wl_display_flush(display);
    return 0;
}

/* Without EGL (without-egl/wayland-egl.h). */
#undef wl_egl_window_create
#undef wl_egl_window_destroy
#undef wl_egl_window_resize
#undef wl_egl_window_get_attached_size
struct wl_egl_window *wl_egl_window_create(struct wl_surface *surface, int width, int height) { return NULL; }
void wl_egl_window_destroy(struct wl_egl_window *window) {}
void wl_egl_window_resize(struct wl_egl_window *window, int width, int height, int dx, int dy) {}
void wl_egl_window_get_attached_size(struct wl_egl_window *window, int *width, int *height) { *width = *height = 0; }

#endif /* SDL_VIDEO_DRIVER_WAYLAND */
