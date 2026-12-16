/* Desktop window, partial present, Game Mode & Pointer Lock API (libdelta-posix, LGPL-2.1-or-later). */
#ifndef _DELTA_WINDOW_H
#define _DELTA_WINDOW_H

#include <stdint.h>

#define DELTA_WIN_RESIZABLE  2u
#define DELTA_WIN_ON_TOP     4u
#define DELTA_WIN_BORDERLESS 8u
#define DELTA_WIN_GAME_MODE  16u

typedef struct {
    uint8_t kind;   /* KeyCode (0=None, 1=Char, 2=Enter, 3=Backspace, 4=Tab, 5=Esc, 19=Click, 20=Scroll, 24=Drag, 25=Release, 26=SessionEnd, 66=Resize, 75=Function) */
    uint8_t ch;     /* char byte, mouse button bitmask, or signed wheel delta */
    int32_t x;      /* window-relative x, or relative dx when pointer is locked */
    int32_t y;      /* window-relative y, or relative dy when pointer is locked */
} delta_event_t;

/* Opens a window on svc.desktop (use DELTA_WIN_GAME_MODE for games). Returns handle >= 0 or -1. */
int delta_window_open(const char *title, uint32_t width, uint32_t height, uint32_t flags);

/* Returns writable 0x00RRGGBB pixel buffer (width * height uint32_t values) and actual dimensions. */
uint32_t *delta_window_pixels(int handle, uint32_t *width, uint32_t *height);

/* Presents full window (w == 0 || h == 0) or partial damage rectangle (x, y, w, h). */
int delta_window_present(int handle, uint32_t x, uint32_t y, uint32_t w, uint32_t h);

/* Locks cursor to center of focused window (hiding it and delivering relative dx/dy deltas).
 * Automatically unlocked when Esc is pressed. */
int delta_window_set_pointer_lock(int handle, int locked);

/* Polls for the next event, waiting up to timeout_ms.
 * Returns 1 if an event was written to *out, 0 on timeout, -1 on close/error. */
int delta_window_poll(int handle, uint32_t timeout_ms, delta_event_t *out);

void delta_window_close(int handle);

#endif
