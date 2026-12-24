/* Hollow Star OS port of SDL2, zlib license like SDL. Copyright (C) 2026 Hollow Star OS authors.
 *
 * The functions of libwayland-egl that the Wayland driver names. Windows with OpenGL need EGL, which this
 * system does not have, so none of them is ever called (they are in SDL_hsframebuffer.c). */
#ifndef HS_NO_WAYLAND_EGL_H
#define HS_NO_WAYLAND_EGL_H
struct wl_surface;
struct wl_egl_window;
struct wl_egl_window *wl_egl_window_create(struct wl_surface *surface, int width, int height);
void wl_egl_window_destroy(struct wl_egl_window *window);
void wl_egl_window_resize(struct wl_egl_window *window, int width, int height, int dx, int dy);
void wl_egl_window_get_attached_size(struct wl_egl_window *window, int *width, int *height);
#endif
