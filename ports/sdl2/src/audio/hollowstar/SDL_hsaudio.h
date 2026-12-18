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

#ifndef SDL_hsaudio_h_
#define SDL_hsaudio_h_

#include "../SDL_sysaudio.h"

/* Hidden "this" pointer for the audio functions */
#define _THIS SDL_AudioDevice *_this

struct SDL_PrivateAudioData
{
    Uint8 *mixbuf;
    int frames_per_block;
    /* When the first block of the current run was sent, and frames sent since. */
    Uint64 start_ms;
    Uint64 frames_sent;
};

#endif /* SDL_hsaudio_h_ */
