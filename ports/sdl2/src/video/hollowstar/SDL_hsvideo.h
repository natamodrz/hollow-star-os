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

#ifndef SDL_hsvideo_h_
#define SDL_hsvideo_h_

typedef struct SDL_WindowData
{
    int handle;          /* <delta/window.h> handle, -1 until the window opens */
    int w, h;            /* size of the window's picture */
    Uint8 buttons;       /* held mouse buttons (1 left, 2 right, 4 middle) */
    SDL_bool relative;   /* pointer lock wanted */
    SDL_bool raw_keys_seen;
    SDL_bool lock_lost;   /* the desktop let go of the pointer lock (Esc) */
    SDL_bool closed;
    Uint32 swapped;      /* SDL_GetTicks of the last SDL_GL_SwapWindow */
} SDL_WindowData;

#endif /* SDL_hsvideo_h_ */
