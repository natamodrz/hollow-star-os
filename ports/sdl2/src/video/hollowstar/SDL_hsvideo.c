/*
  Hollow Star OS port of Simple DirectMedia Layer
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
#include "../../SDL_internal.h"

#ifdef SDL_VIDEO_DRIVER_HOLLOWSTAR

/* Video for Hollow Star OS: every SDL window is a window of the desktop (svc.desktop) through
 * <delta/window.h>. SDL draws into the window's shared picture (0x00RRGGBB, SDL_PIXELFORMAT_RGB888)
 * and presents the changed rectangle. Keys come as key-down / key-up events with USB HID usages,
 * which are the numbers of SDL_Scancode; typed characters come separately for text input. The
 * relative mouse mode is the pointer lock of the desktop. Windows open in Game Mode, unless the
 * hint SDL_HOLLOWSTAR_GAME_MODE is "0". OpenGL is the ES 1.1 of libGLESv1_CM, or the ES 2.0 of
 * libGLESv2 if the program links it. They draw into the same picture: one context at a time, because
 * a library has one set of textures and settings. */

#include <delta/window.h>
#include <GLES/gl.h>

#include "SDL_hints.h"
#include "SDL_timer.h"
#include "SDL_video.h"
#include "SDL_mouse.h"
#include "SDL_keyboard.h"
#include "../SDL_sysvideo.h"
#include "../../events/SDL_events_c.h"
#include "../../events/SDL_keyboard_c.h"
#include "../../events/SDL_mouse_c.h"
#include "../../events/SDL_windowevents_c.h"

#include "SDL_hsvideo.h"

#define HOLLOWSTAR_DRIVER_NAME "hollowstar"
/* Events read from one window in one call of SDL_PumpEvents. */
#define EVENTS_PER_PUMP 256

/* libGLESv2 is there only if the program links it. */
extern void delta_gl2_set_framebuffer(uint32_t *pixels, int w, int h) __attribute__((weak));
extern void delta_gl2_reset(void) __attribute__((weak));
extern void *delta_gl2_get_proc(const char *name) __attribute__((weak));

static SDL_VideoDevice *current_device;

/* The one OpenGL context: its address is its handle. */
static struct
{
    SDL_bool exists;
    SDL_bool shaders;    /* OpenGL ES 2.0 */
    SDL_Window *window;  /* where it draws, or NULL */
    int interval;
} context;

/* Whether the program has OpenGL ES 2.0. The renderer "opengles2" asks too. */
SDL_bool HOLLOWSTAR_HasShaders(void)
{
    return delta_gl2_get_proc ? SDL_TRUE : SDL_FALSE;
}

static void HOLLOWSTAR_DrawInto(uint32_t *picture, int w, int h)
{
    if (context.shaders) {
        delta_gl2_set_framebuffer(picture, w, h);
    } else {
        delta_gl_set_framebuffer(picture, w, h);
    }
}

/* Opens the desktop window the first time it is needed, when the title is known. */
static int HOLLOWSTAR_Open(SDL_Window *window)
{
    SDL_WindowData *data = (SDL_WindowData *)window->driverdata;
    const char *game = SDL_GetHint("SDL_HOLLOWSTAR_GAME_MODE");
    uint32_t flags = 0, w = 0, h = 0;

    if (data->handle >= 0) {
        return 0;
    }
    if (data->closed) {
        return SDL_SetError("The window was closed");
    }
    if (!game || SDL_strcmp(game, "0") != 0) {
        flags |= DELTA_WIN_GAME_MODE;
    }
    if (window->flags & SDL_WINDOW_RESIZABLE) {
        flags |= DELTA_WIN_RESIZABLE;
    }
    if (window->flags & (SDL_WINDOW_BORDERLESS | SDL_WINDOW_FULLSCREEN)) {
        flags |= DELTA_WIN_BORDERLESS;
    }
    if (window->flags & SDL_WINDOW_ALWAYS_ON_TOP) {
        flags |= DELTA_WIN_ON_TOP;
    }
    data->handle = delta_window_open(window->title ? window->title : "SDL", (uint32_t)window->w,
                                     (uint32_t)window->h, flags);
    if (data->handle < 0) {
        return SDL_SetError("Couldn't open a window on the desktop (svc.desktop)");
    }
    delta_window_set_raw_keys(data->handle, 1);
    if (!delta_window_pixels(data->handle, &w, &h)) {
        return SDL_SetError("The window has no picture");
    }
    data->w = (int)w;
    data->h = (int)h;
    if (data->w != window->w || data->h != window->h) {
        SDL_SendWindowEvent(window, SDL_WINDOWEVENT_RESIZED, data->w, data->h);
    }
    SDL_SetMouseFocus(window);
    SDL_SetKeyboardFocus(window);
    if (data->relative) {
        delta_window_set_pointer_lock(data->handle, 1);
    }
    return 0;
}

static int HOLLOWSTAR_CreateWindow(_THIS, SDL_Window *window)
{
    SDL_WindowData *data = (SDL_WindowData *)SDL_calloc(1, sizeof(*data));
    (void)_this;
    if (!data) {
        return SDL_OutOfMemory();
    }
    data->handle = -1;
    window->driverdata = data;
    return 0;
}

static void HOLLOWSTAR_ShowWindow(_THIS, SDL_Window *window)
{
    (void)_this;
    HOLLOWSTAR_Open(window);
}

static void HOLLOWSTAR_DestroyWindow(_THIS, SDL_Window *window)
{
    SDL_WindowData *data = (SDL_WindowData *)window->driverdata;
    (void)_this;
    if (!data) {
        return;
    }
    if (context.window == window) {
        context.window = NULL;
        HOLLOWSTAR_DrawInto(NULL, 0, 0);
    }
    if (data->handle >= 0) {
        delta_window_close(data->handle);
    }
    SDL_free(data);
    window->driverdata = NULL;
}

static int HOLLOWSTAR_CreateWindowFramebuffer(_THIS, SDL_Window *window, Uint32 *format,
                                              void **pixels, int *pitch)
{
    SDL_WindowData *data;
    uint32_t w = 0, h = 0;
    uint32_t *picture;
    (void)_this;

    if (HOLLOWSTAR_Open(window) < 0) {
        return -1;
    }
    data = (SDL_WindowData *)window->driverdata;
    picture = delta_window_pixels(data->handle, &w, &h);
    if (!picture) {
        return SDL_SetError("The window has no picture");
    }
    *format = SDL_PIXELFORMAT_RGB888;
    *pixels = picture;
    *pitch = (int)w * 4;
    return 0;
}

static int HOLLOWSTAR_UpdateWindowFramebuffer(_THIS, SDL_Window *window, const SDL_Rect *rects,
                                              int numrects)
{
    SDL_WindowData *data = (SDL_WindowData *)window->driverdata;
    int left, top, right = 0, bottom = 0, i;
    (void)_this;

    if (!data || data->handle < 0) {
        return SDL_SetError("The window is not open");
    }
    left = data->w;
    top = data->h;
    for (i = 0; i < numrects; i++) {
        left = SDL_min(left, rects[i].x);
        top = SDL_min(top, rects[i].y);
        right = SDL_max(right, rects[i].x + rects[i].w);
        bottom = SDL_max(bottom, rects[i].y + rects[i].h);
    }
    left = SDL_max(left, 0);
    top = SDL_max(top, 0);
    right = SDL_min(right, data->w);
    bottom = SDL_min(bottom, data->h);
    if (numrects <= 0 || right <= left || bottom <= top) {
        return delta_window_present(data->handle, 0, 0, 0, 0) < 0 ? SDL_SetError("Present failed") : 0;
    }
    if (delta_window_present(data->handle, (uint32_t)left, (uint32_t)top, (uint32_t)(right - left),
                             (uint32_t)(bottom - top)) < 0) {
        return SDL_SetError("Present failed");
    }
    return 0;
}

static void HOLLOWSTAR_DestroyWindowFramebuffer(_THIS, SDL_Window *window)
{
    (void)_this;
    (void)window;
}

static int HOLLOWSTAR_GL_LoadLibrary(_THIS, const char *path)
{
    (void)_this;
    (void)path; /* It is a part of the program. */
    return 0;
}

static void *HOLLOWSTAR_GL_GetProcAddress(_THIS, const char *name)
{
    /* Before there is a context, the version that the program has asked for counts. */
    const SDL_bool shaders = context.exists ? context.shaders
                           : (_this->gl_config.major_version == 2 && HOLLOWSTAR_HasShaders());
    void *function = shaders ? delta_gl2_get_proc(name) : delta_gl_get_proc(name);
    if (!function) {
        SDL_SetError("OpenGL ES %s has no %s here", shaders ? "2.0" : "1.1", name);
    }
    return function;
}

static void HOLLOWSTAR_GL_UnloadLibrary(_THIS)
{
    (void)_this;
}

static void HOLLOWSTAR_GL_DefaultProfileConfig(_THIS, int *mask, int *major, int *minor)
{
    (void)_this;
    *mask = SDL_GL_CONTEXT_PROFILE_ES;
    *major = 1;
    *minor = 1;
}

static int HOLLOWSTAR_GL_MakeCurrent(_THIS, SDL_Window *window, SDL_GLContext wanted)
{
    SDL_WindowData *data;
    uint32_t w = 0, h = 0;
    uint32_t *picture;
    (void)_this;

    if (!window || !wanted) {
        context.window = NULL;
        HOLLOWSTAR_DrawInto(NULL, 0, 0);
        return 0;
    }
    if (wanted != (SDL_GLContext)&context || !context.exists) {
        return SDL_SetError("There is no such OpenGL context");
    }
    if (HOLLOWSTAR_Open(window) < 0) {
        return -1;
    }
    data = (SDL_WindowData *)window->driverdata;
    picture = delta_window_pixels(data->handle, &w, &h);
    if (!picture) {
        return SDL_SetError("The window has no picture");
    }
    HOLLOWSTAR_DrawInto(picture, (int)w, (int)h);
    context.window = window;
    return 0;
}

static SDL_GLContext HOLLOWSTAR_GL_CreateContext(_THIS, SDL_Window *window)
{
    const int profile = _this->gl_config.profile_mask, major = _this->gl_config.major_version;

    if (context.exists) {
        SDL_SetError("Only one OpenGL context at a time");
        return NULL;
    }
    /* Programs for desktop OpenGL 1.x and 2.x may work too, newer ones cannot. */
    if (profile == SDL_GL_CONTEXT_PROFILE_CORE || major > 2) {
        SDL_SetError("Only OpenGL ES 1.1 and 2.0, not version %d.%d", major, _this->gl_config.minor_version);
        return NULL;
    }
    if (major == 2 && !HOLLOWSTAR_HasShaders()) {
        SDL_SetError("This program was built without OpenGL ES 2.0 (-lGLESv2)");
        return NULL;
    }
    context.exists = SDL_TRUE;
    context.shaders = major == 2 ? SDL_TRUE : SDL_FALSE;
    context.interval = 0;
    if (HOLLOWSTAR_GL_MakeCurrent(_this, window, (SDL_GLContext)&context) < 0) {
        context.exists = SDL_FALSE;
        return NULL;
    }
    return (SDL_GLContext)&context;
}

static void HOLLOWSTAR_GL_DeleteContext(_THIS, SDL_GLContext old)
{
    (void)_this;
    if (old == (SDL_GLContext)&context && context.exists) {
        if (context.shaders) {
            delta_gl2_reset();
        } else {
            delta_gl_reset();
        }
        context.exists = SDL_FALSE;
        context.window = NULL;
    }
}

static int HOLLOWSTAR_GL_SetSwapInterval(_THIS, int interval)
{
    (void)_this;
    if (interval != 0 && interval != 1) {
        return SDL_Unsupported();
    }
    context.interval = interval;
    return 0;
}

static int HOLLOWSTAR_GL_GetSwapInterval(_THIS)
{
    (void)_this;
    return context.interval;
}

static int HOLLOWSTAR_GL_SwapWindow(_THIS, SDL_Window *window)
{
    SDL_WindowData *data = (SDL_WindowData *)window->driverdata;
    (void)_this;

    if (!data || data->handle < 0) {
        return SDL_SetError("The window is not open");
    }
    /* Copies what OpenGL has drawn to the window too. */
    if (delta_window_present(data->handle, 0, 0, 0, 0) < 0) {
        return SDL_SetError("Present failed");
    }
    if (context.interval) {
        /* Nobody sees more than 60 pictures per second. */
        const Uint32 took = SDL_GetTicks() - data->swapped;
        if (took < 16) {
            SDL_Delay(16 - took);
        }
        data->swapped = SDL_GetTicks();
    }
    return 0;
}

/* The pointer lock of the focused window. The desktop lets go of it by itself on Esc. */
static int HOLLOWSTAR_SetRelativeMouseMode(SDL_bool enabled)
{
    SDL_Window *window = SDL_GetMouseFocus();
    SDL_Window *w;

    if (!current_device) {
        return SDL_Unsupported();
    }
    for (w = current_device->windows; w; w = w->next) {
        SDL_WindowData *data = (SDL_WindowData *)w->driverdata;
        if (!data) {
            continue;
        }
        data->relative = enabled && (w == window || !window);
        if (data->handle >= 0) {
            delta_window_set_pointer_lock(data->handle, data->relative);
        }
    }
    return 0;
}

static const Uint8 BUTTONS[3][2] = {
    { 1, SDL_BUTTON_LEFT },
    { 2, SDL_BUTTON_RIGHT },
    { 4, SDL_BUTTON_MIDDLE },
};

static void HOLLOWSTAR_SetButtons(SDL_Window *window, SDL_WindowData *data, Uint8 held)
{
    int i;
    for (i = 0; i < 3; i++) {
        const Uint8 bit = BUTTONS[i][0];
        if ((held & bit) != (data->buttons & bit)) {
            SDL_SendMouseButton(window, 0, (held & bit) ? SDL_PRESSED : SDL_RELEASED, BUTTONS[i][1]);
        }
    }
    data->buttons = held;
}

/* Keys of the usual (typing) events, for a desktop that sends no key-down / key-up events. */
static SDL_Scancode HOLLOWSTAR_TypedScancode(Uint8 kind, Uint8 ch)
{
    switch (kind) {
    case DELTA_KEY_ENTER: return SDL_SCANCODE_RETURN;
    case DELTA_KEY_BACKSPACE: return SDL_SCANCODE_BACKSPACE;
    case DELTA_KEY_TAB: return SDL_SCANCODE_TAB;
    case DELTA_KEY_ESC: return SDL_SCANCODE_ESCAPE;
    case DELTA_KEY_UP: return SDL_SCANCODE_UP;
    case DELTA_KEY_DOWN: return SDL_SCANCODE_DOWN;
    case DELTA_KEY_LEFT: return SDL_SCANCODE_LEFT;
    case DELTA_KEY_RIGHT: return SDL_SCANCODE_RIGHT;
    case DELTA_KEY_F1: return SDL_SCANCODE_F1;
    case DELTA_KEY_F2: return SDL_SCANCODE_F2;
    case DELTA_KEY_FUNCTION:
        return (ch >= 3 && ch <= 12) ? (SDL_Scancode)(SDL_SCANCODE_F3 + ch - 3) : SDL_SCANCODE_UNKNOWN;
    case DELTA_KEY_CHAR:
        if (ch >= 'a' && ch <= 'z') {
            return (SDL_Scancode)(SDL_SCANCODE_A + ch - 'a');
        }
        if (ch >= 'A' && ch <= 'Z') {
            return (SDL_Scancode)(SDL_SCANCODE_A + ch - 'A');
        }
        if (ch >= '1' && ch <= '9') {
            return (SDL_Scancode)(SDL_SCANCODE_1 + ch - '1');
        }
        if (ch == '0') {
            return SDL_SCANCODE_0;
        }
        if (ch == ' ') {
            return SDL_SCANCODE_SPACE;
        }
        return SDL_SCANCODE_UNKNOWN;
    default:
        return SDL_SCANCODE_UNKNOWN;
    }
}

static void HOLLOWSTAR_Event(SDL_Window *window, SDL_WindowData *data, const delta_event_t *ev)
{
    switch (ev->kind) {
    case DELTA_KEY_DOWN_RAW:
        data->raw_keys_seen = SDL_TRUE;
        if (ev->ch) {
            SDL_SendKeyboardKey(SDL_PRESSED, (SDL_Scancode)ev->ch);
        }
        return;
    case DELTA_KEY_UP_RAW:
        data->raw_keys_seen = SDL_TRUE;
        if (ev->ch) {
            SDL_SendKeyboardKey(SDL_RELEASED, (SDL_Scancode)ev->ch);
        } else {
            SDL_ResetKeyboard();
        }
        return;
    case DELTA_KEY_CLICK:
        if (!data->relative) {
            SDL_SendMouseMotion(window, 0, 0, ev->x, ev->y);
        }
        HOLLOWSTAR_SetButtons(window, data, data->buttons | ev->ch);
        return;
    case DELTA_KEY_RELEASE:
        if (!data->relative) {
            SDL_SendMouseMotion(window, 0, 0, ev->x, ev->y);
        }
        HOLLOWSTAR_SetButtons(window, data, data->buttons & ~ev->ch);
        return;
    case DELTA_KEY_DRAG:
        if (data->relative) {
            if (ev->x || ev->y) {
                SDL_SendMouseMotion(window, 0, 1, ev->x, ev->y);
            }
        } else {
            SDL_SendMouseMotion(window, 0, 0, ev->x, ev->y);
        }
        return;
    case DELTA_KEY_SCROLL:
        SDL_SendMouseWheel(window, 0, 0.0f, (float)(Sint8)ev->ch, SDL_MOUSEWHEEL_NORMAL);
        return;
    case DELTA_KEY_CHAR: {
        char text[5];
        if (delta_key_char_utf8(ev->ch, text) > 0 && (Uint8)text[0] >= ' ') {
            SDL_SendKeyboardText(text);
        }
        break;
    }
    case DELTA_KEY_RESIZE: {
        uint32_t nw = 0, nh = 0;
        uint32_t *pic = delta_window_pixels(data->handle, &nw, &nh);
        if (pic && nw > 0 && nh > 0) {
            data->w = (int)nw;
            data->h = (int)nh;
            if (context.window == window) {
                HOLLOWSTAR_DrawInto(pic, (int)nw, (int)nh);
            }
            SDL_SendWindowEvent(window, SDL_WINDOWEVENT_RESIZED, data->w, data->h);
        }
        return;
    }
    case DELTA_KEY_SESSION_END:
        return;
    default:
        break;
    }
    if (ev->kind == DELTA_KEY_ESC && data->relative) {
        /* The desktop let go of the pointer. SDL hears it at the next pump, so the program still
         * sees its Esc key while the mouse is relative (a game opens its pause menu). */
        data->relative = SDL_FALSE;
        data->lock_lost = SDL_TRUE;
    }
    if (!data->raw_keys_seen) {
        const SDL_Scancode code = HOLLOWSTAR_TypedScancode(ev->kind, ev->ch);
        if (code != SDL_SCANCODE_UNKNOWN) {
            SDL_SendKeyboardKeyAutoRelease(code);
        }
    }
}

static void HOLLOWSTAR_PumpEvents(_THIS)
{
    SDL_Window *window;

    for (window = _this->windows; window; window = window->next) {
        SDL_WindowData *data = (SDL_WindowData *)window->driverdata;
        delta_event_t ev;
        int i;
        if (!data || data->handle < 0) {
            continue;
        }
        if (data->lock_lost) {
            data->lock_lost = SDL_FALSE;
            if (SDL_GetRelativeMouseMode()) {
                SDL_SetRelativeMouseMode(SDL_FALSE);
            }
        }
        for (i = 0; i < EVENTS_PER_PUMP; i++) {
            const int got = delta_window_poll(data->handle, 0, &ev);
            if (got == 0) {
                break;
            }
            if (got < 0) {
                /* Closed by the desktop (the close button, Alt+F4, logging out). */
                data->closed = SDL_TRUE;
                SDL_SendWindowEvent(window, SDL_WINDOWEVENT_CLOSE, 0, 0);
                break;
            }
            HOLLOWSTAR_Event(window, data, &ev);
        }
    }
}

static int HOLLOWSTAR_VideoInit(_THIS)
{
    SDL_DisplayMode mode;
    SDL_Mouse *mouse = SDL_GetMouse();

    SDL_zero(mode);
    mode.format = SDL_PIXELFORMAT_RGB888;
    mode.w = 1024;
    mode.h = 768;
    mode.refresh_rate = 60;
    if (SDL_AddBasicVideoDisplay(&mode) < 0) {
        return -1;
    }
    SDL_AddDisplayMode(&_this->displays[0], &mode);
    mouse->SetRelativeMouseMode = HOLLOWSTAR_SetRelativeMouseMode;
    current_device = _this;
    return 0;
}

static void HOLLOWSTAR_VideoQuit(_THIS)
{
    (void)_this;
    current_device = NULL;
}

static void HOLLOWSTAR_DeleteDevice(SDL_VideoDevice *device)
{
    SDL_free(device);
}

static SDL_VideoDevice *HOLLOWSTAR_CreateDevice(void)
{
    SDL_VideoDevice *device = (SDL_VideoDevice *)SDL_calloc(1, sizeof(SDL_VideoDevice));
    if (!device) {
        SDL_OutOfMemory();
        return NULL;
    }
    device->VideoInit = HOLLOWSTAR_VideoInit;
    device->VideoQuit = HOLLOWSTAR_VideoQuit;
    device->PumpEvents = HOLLOWSTAR_PumpEvents;
    device->CreateSDLWindow = HOLLOWSTAR_CreateWindow;
    device->ShowWindow = HOLLOWSTAR_ShowWindow;
    device->DestroyWindow = HOLLOWSTAR_DestroyWindow;
    device->CreateWindowFramebuffer = HOLLOWSTAR_CreateWindowFramebuffer;
    device->UpdateWindowFramebuffer = HOLLOWSTAR_UpdateWindowFramebuffer;
    device->DestroyWindowFramebuffer = HOLLOWSTAR_DestroyWindowFramebuffer;
    device->GL_LoadLibrary = HOLLOWSTAR_GL_LoadLibrary;
    device->GL_GetProcAddress = HOLLOWSTAR_GL_GetProcAddress;
    device->GL_UnloadLibrary = HOLLOWSTAR_GL_UnloadLibrary;
    device->GL_CreateContext = HOLLOWSTAR_GL_CreateContext;
    device->GL_MakeCurrent = HOLLOWSTAR_GL_MakeCurrent;
    device->GL_SetSwapInterval = HOLLOWSTAR_GL_SetSwapInterval;
    device->GL_GetSwapInterval = HOLLOWSTAR_GL_GetSwapInterval;
    device->GL_SwapWindow = HOLLOWSTAR_GL_SwapWindow;
    device->GL_DeleteContext = HOLLOWSTAR_GL_DeleteContext;
    device->GL_DefaultProfileConfig = HOLLOWSTAR_GL_DefaultProfileConfig;
    device->free = HOLLOWSTAR_DeleteDevice;
    return device;
}

VideoBootStrap HOLLOWSTAR_bootstrap = {
    HOLLOWSTAR_DRIVER_NAME, "Hollow Star OS desktop",
    HOLLOWSTAR_CreateDevice,
    NULL /* no ShowMessageBox implementation */
};

#endif /* SDL_VIDEO_DRIVER_HOLLOWSTAR */
