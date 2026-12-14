/* PCM audio streaming API over svc.audio (libdelta-posix, LGPL-2.1-or-later). */
#ifndef _DELTA_AUDIO_H
#define _DELTA_AUDIO_H

#include <stddef.h>
#include <stdint.h>

#define DELTA_AUDIO_STEREO 1u
#define DELTA_AUDIO_QUEUE  2u

/* Plays signed 16-bit PCM samples via svc.audio (MSG_AUDIO_PLAY_PCM_SHM).
 * sample_count is the total number of int16_t values (L/R interleaved if DELTA_AUDIO_STEREO).
 * freq_hz == 0 defaults to 48000 Hz. Returns 0 on success or -1 (errno set). */
int delta_audio_play_pcm(const int16_t *samples, size_t sample_count,
                         uint16_t freq_hz, uint32_t flags);

int delta_audio_stop(void);
int delta_audio_set_volume(uint8_t percent);

/* Returns 1 if playing, 0 if idle, -1 on error (e.g. no audio driver).
 * If frames_mixed is non-NULL, stores the driver's mixed frame counter. */
int delta_audio_status(uint64_t *frames_mixed);

#endif
