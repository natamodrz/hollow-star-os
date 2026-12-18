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

#ifdef SDL_AUDIO_DRIVER_HOLLOWSTAR

/* Sound on Hollow Star OS: 16-bit PCM blocks queued on the audio server (svc.audio, a real-time
 * process of drv-audio) through <delta/audio.h>. The server reads each block from shared memory
 * while it plays it and resamples to the rate of the sound card itself, so any rate up to 65535 Hz
 * works. SDL's audio thread is paced by the clock: it keeps about two blocks queued ahead. */

#include <delta/audio.h>

#include "SDL_audio.h"
#include "SDL_timer.h"
#include "../SDL_audio_c.h"
#include "SDL_hsaudio.h"

/* Blocks queued ahead of what is playing. The server keeps at most 8 sounds of one program. */
#define BLOCKS_AHEAD 2

static int HOLLOWSTAR_OpenDevice(_THIS, const char *devname)
{
    struct SDL_PrivateAudioData *hidden;
    (void)devname;

    if (delta_audio_status(NULL) < 0) {
        return SDL_SetError("No audio server (svc.audio)");
    }
    hidden = (struct SDL_PrivateAudioData *)SDL_calloc(1, sizeof(*hidden));
    if (!hidden) {
        return SDL_OutOfMemory();
    }
    _this->hidden = hidden;

    _this->spec.format = AUDIO_S16LSB;
    if (_this->spec.channels > 2) {
        _this->spec.channels = 2;
    }
    if (_this->spec.channels < 1) {
        _this->spec.channels = 1;
    }
    if (_this->spec.freq <= 0 || _this->spec.freq > 65535) {
        _this->spec.freq = 48000;
    }
    SDL_CalculateAudioSpec(&_this->spec);

    hidden->mixbuf = (Uint8 *)SDL_malloc(_this->spec.size);
    if (!hidden->mixbuf) {
        return SDL_OutOfMemory();
    }
    SDL_memset(hidden->mixbuf, _this->spec.silence, _this->spec.size);
    hidden->frames_per_block = _this->spec.samples;
    return 0;
}

static void HOLLOWSTAR_WaitDevice(_THIS)
{
    struct SDL_PrivateAudioData *hidden = _this->hidden;
    const Uint64 freq = (Uint64)_this->spec.freq;

    if (hidden->start_ms == 0) {
        return;
    }
    for (;;) {
        const Uint64 elapsed = SDL_GetTicks64() - hidden->start_ms;
        const Uint64 played = elapsed * freq / 1000;
        const Uint64 ahead = hidden->frames_sent > played ? hidden->frames_sent - played : 0;
        Uint64 wait_ms;
        if (ahead <= (Uint64)hidden->frames_per_block * BLOCKS_AHEAD) {
            return;
        }
        wait_ms = (ahead - (Uint64)hidden->frames_per_block * BLOCKS_AHEAD) * 1000 / freq;
        SDL_Delay(wait_ms > 0 ? (Uint32)wait_ms : 1);
    }
}

static void HOLLOWSTAR_PlayDevice(_THIS)
{
    struct SDL_PrivateAudioData *hidden = _this->hidden;
    const int channels = _this->spec.channels;
    const Uint64 now = SDL_GetTicks64();
    uint32_t flags = DELTA_AUDIO_QUEUE;

    if (channels == 2) {
        flags |= DELTA_AUDIO_STEREO;
    }
    /* Start the clock again after a gap (the program paused, or the server fell behind). */
    if (hidden->start_ms == 0 ||
        (now - hidden->start_ms) * (Uint64)_this->spec.freq / 1000 > hidden->frames_sent) {
        hidden->start_ms = now;
        hidden->frames_sent = 0;
    }
    if (delta_audio_play_pcm((const int16_t *)hidden->mixbuf, _this->spec.size / 2,
                             (uint16_t)_this->spec.freq, flags) == 0) {
        hidden->frames_sent += hidden->frames_per_block;
    }
}

static Uint8 *HOLLOWSTAR_GetDeviceBuf(_THIS)
{
    return _this->hidden->mixbuf;
}

static void HOLLOWSTAR_CloseDevice(_THIS)
{
    if (_this->hidden) {
        delta_audio_stop();
        SDL_free(_this->hidden->mixbuf);
        SDL_free(_this->hidden);
        _this->hidden = NULL;
    }
}

static SDL_bool HOLLOWSTAR_Init(SDL_AudioDriverImpl *impl)
{
    impl->OpenDevice = HOLLOWSTAR_OpenDevice;
    impl->WaitDevice = HOLLOWSTAR_WaitDevice;
    impl->PlayDevice = HOLLOWSTAR_PlayDevice;
    impl->GetDeviceBuf = HOLLOWSTAR_GetDeviceBuf;
    impl->CloseDevice = HOLLOWSTAR_CloseDevice;
    impl->OnlyHasDefaultOutputDevice = SDL_TRUE;
    return SDL_TRUE;
}

AudioBootStrap HOLLOWSTARAUDIO_bootstrap = {
    "hollowstar", "Hollow Star OS audio server", HOLLOWSTAR_Init, SDL_FALSE
};

#endif /* SDL_AUDIO_DRIVER_HOLLOWSTAR */
