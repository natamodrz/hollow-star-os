/* Desktop window, partial present, Game Mode & Pointer Lock API (libdelta-posix, LGPL-2.1-or-later). */
#ifndef _DELTA_WINDOW_H
#define _DELTA_WINDOW_H

#include <stdint.h>

#define DELTA_WIN_RESIZABLE  2u
#define DELTA_WIN_ON_TOP     4u
#define DELTA_WIN_BORDERLESS 8u
#define DELTA_WIN_GAME_MODE  16u

/* Values of delta_event_t.kind (delta-abi KeyCode). */
#define DELTA_KEY_CHAR       1   /* ch = ASCII, ISO 8859-2 Polish letter or special character */
#define DELTA_KEY_ENTER      2
#define DELTA_KEY_BACKSPACE  3
#define DELTA_KEY_TAB        4
#define DELTA_KEY_ESC        5
#define DELTA_KEY_UP         6
#define DELTA_KEY_DOWN       7
#define DELTA_KEY_LEFT       8
#define DELTA_KEY_RIGHT      9
#define DELTA_KEY_F1         10
#define DELTA_KEY_F2         11
#define DELTA_KEY_CLICK      19  /* ch = buttons (1 left, 2 right, 4 middle) */
#define DELTA_KEY_SCROLL     20  /* ch = signed wheel steps, positive = up */
#define DELTA_KEY_DRAG       24  /* pointer moved (ch = held buttons, 0 = hover) */
#define DELTA_KEY_RELEASE    25  /* ch = released buttons */
#define DELTA_KEY_SESSION_END 26
#define DELTA_KEY_SETTINGS   65
#define DELTA_KEY_RESIZE     66
#define DELTA_KEY_FUNCTION   75  /* ch = 3..12 for F3..F12 */
#define DELTA_KEY_DOWN_RAW   78  /* ch = USB HID usage (= SDL scancode), after delta_window_set_raw_keys */
#define DELTA_KEY_UP_RAW     79  /* ch = USB HID usage; 0 = all keys are up (focus lost) */

typedef struct {
    uint8_t kind;   /* one of DELTA_KEY_* */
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

/* Also delivers DELTA_KEY_DOWN_RAW / DELTA_KEY_UP_RAW for every key (games need key releases). */
int delta_window_set_raw_keys(int handle, int on);

/* Polls for the next event, waiting up to timeout_ms.
 * Returns 1 if an event was written to *out, 0 on timeout, -1 on close/error. */
int delta_window_poll(int handle, uint32_t timeout_ms, delta_event_t *out);

void delta_window_close(int handle);

/* UTF-8 of the character in a DELTA_KEY_CHAR event, with a closing NUL; out has room for 5 bytes.
 * Returns the length in bytes (0 = no character). */
int delta_key_char_utf8(uint8_t ch, char *out);

#endif
