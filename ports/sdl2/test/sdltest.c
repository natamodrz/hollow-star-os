/*
  SdlTest: checks the Hollow Star OS port of SDL 2 (ports/sdl2).
  Copyright (C) 2026 Hollow Star OS authors. zlib license, like SDL (see ports/sdl2/README.md).

    SdlTest              a window: keys light up while held (A-Z, digits, arrows, Space, Shift,
                         Ctrl, Alt), the mouse draws, the wheel changes the color, Space plays a
                         sound, R locks the pointer (relative mode), Esc closes the window.
    SdlTest --selftest   no window: timers, threads, mutexes, semaphores, the software renderer,
                         paths and sound; prints "SDL OK" when everything works.
    SdlTest --demo N     the window for N seconds with a sound at the start, then "SDL window OK".

  Events are also printed on the standard output (the serial log), for tests.
*/
#include <SDL.h>
#include <stdio.h>
#include <string.h>

#define WIDTH 640
#define HEIGHT 400

/* ---------- sound: a sine tone made in the audio callback ---------- */

static SDL_atomic_t tone_left; /* samples of tone still to play */
static float tone_phase;
static float tone_step;

static void SDLCALL audio_callback(void *user, Uint8 *stream, int len)
{
    Sint16 *out = (Sint16 *)stream;
    const int frames = len / 4;
    int i;
    (void)user;
    for (i = 0; i < frames; i++) {
        Sint16 value = 0;
        if (SDL_AtomicGet(&tone_left) > 0) {
            const int left = SDL_AtomicAdd(&tone_left, -1);
            const float fade = left < 2000 ? left / 2000.0f : 1.0f;
            value = (Sint16)(SDL_sinf(tone_phase) * 9000.0f * fade);
            tone_phase += tone_step;
            if (tone_phase > 6.2831853f) {
                tone_phase -= 6.2831853f;
            }
        }
        out[2 * i] = value;
        out[2 * i + 1] = value;
    }
}

static SDL_AudioDeviceID audio;
static int audio_freq = 44100;

static int open_audio(void)
{
    SDL_AudioSpec want, have;
    SDL_zero(want);
    want.freq = 44100;
    want.format = AUDIO_S16LSB;
    want.channels = 2;
    want.samples = 1024;
    want.callback = audio_callback;
    audio = SDL_OpenAudioDevice(NULL, 0, &want, &have, 0);
    if (!audio) {
        printf("SDL audio: %s\n", SDL_GetError());
        return -1;
    }
    audio_freq = have.freq;
    printf("SDL audio: %s, %d Hz, %d channels, %d frames per block\n",
           SDL_GetCurrentAudioDriver(), have.freq, have.channels, have.samples);
    SDL_PauseAudioDevice(audio, 0);
    return 0;
}

static void play_tone(float hz, int ms)
{
    if (!audio) {
        return;
    }
    SDL_LockAudioDevice(audio);
    tone_step = 6.2831853f * hz / (float)audio_freq;
    SDL_AtomicSet(&tone_left, audio_freq * ms / 1000);
    SDL_UnlockAudioDevice(audio);
}

/* ---------- self test ---------- */

static SDL_atomic_t counter;
static SDL_atomic_t timer_fired;

static int SDLCALL worker(void *data)
{
    SDL_mutex *lock = (SDL_mutex *)data;
    int i;
    for (i = 0; i < 1000; i++) {
        SDL_LockMutex(lock);
        SDL_AtomicIncRef(&counter);
        SDL_UnlockMutex(lock);
    }
    return 7;
}

static Uint32 SDLCALL on_timer(Uint32 interval, void *data)
{
    (void)data;
    SDL_AtomicIncRef(&timer_fired);
    return SDL_AtomicGet(&timer_fired) < 3 ? interval : 0;
}

static int check(int ok, const char *what)
{
    printf("SDL %s: %s\n", what, ok ? "ok" : "FAILED");
    return ok;
}

static int selftest(void)
{
    SDL_version linked;
    SDL_Thread *threads[4];
    SDL_mutex *lock;
    SDL_sem *sem;
    SDL_Surface *surface;
    SDL_Renderer *renderer;
    Uint32 start, pixel;
    char *pref;
    int i, status, ok = 1;

    SDL_GetVersion(&linked);
    printf("SDL %d.%d.%d on %s\n", linked.major, linked.minor, linked.patch, SDL_GetPlatform());
    if (SDL_Init(SDL_INIT_TIMER | SDL_INIT_EVENTS | SDL_INIT_JOYSTICK | SDL_INIT_HAPTIC |
                 SDL_INIT_GAMECONTROLLER | SDL_INIT_SENSOR) != 0) {
        printf("SDL_Init: %s\n", SDL_GetError());
        return 1;
    }
    printf("SDL CPUs: %d, SSE2: %d, RAM: %d MiB\n", SDL_GetCPUCount(), SDL_HasSSE2(),
           SDL_GetSystemRAM());

    /* Threads and a mutex. */
    lock = SDL_CreateMutex();
    for (i = 0; i < 4; i++) {
        threads[i] = SDL_CreateThread(worker, "worker", lock);
    }
    for (i = 0; i < 4; i++) {
        status = 0;
        SDL_WaitThread(threads[i], &status);
        ok &= status == 7;
    }
    ok &= check(SDL_AtomicGet(&counter) == 4000, "threads");
    SDL_DestroyMutex(lock);

    /* A semaphore with a time limit, and the clock. */
    sem = SDL_CreateSemaphore(1);
    start = SDL_GetTicks();
    ok &= check(SDL_SemWaitTimeout(sem, 10) == 0 && SDL_SemWaitTimeout(sem, 50) == SDL_MUTEX_TIMEDOUT &&
                SDL_GetTicks() - start >= 40, "semaphore");
    SDL_DestroySemaphore(sem);

    /* Timers run on their own thread. */
    SDL_AddTimer(10, on_timer, NULL);
    start = SDL_GetTicks();
    while (SDL_AtomicGet(&timer_fired) < 3 && SDL_GetTicks() - start < 2000) {
        SDL_Delay(5);
    }
    ok &= check(SDL_AtomicGet(&timer_fired) == 3, "timer");

    /* The software renderer draws into a surface. */
    surface = SDL_CreateRGBSurfaceWithFormat(0, 64, 64, 32, SDL_PIXELFORMAT_RGB888);
    renderer = surface ? SDL_CreateSoftwareRenderer(surface) : NULL;
    if (renderer) {
        SDL_Rect box = { 8, 8, 16, 16 };
        SDL_SetRenderDrawColor(renderer, 0x13, 0x19, 0x26, 255);
        SDL_RenderClear(renderer);
        SDL_SetRenderDrawColor(renderer, 0xF4, 0xB4, 0x1A, 255);
        SDL_RenderFillRect(renderer, &box);
        SDL_RenderPresent(renderer);
        pixel = ((Uint32 *)surface->pixels)[12 * 64 + 12] & 0xFFFFFF;
        ok &= check(pixel == 0xF4B41A && (((Uint32 *)surface->pixels)[0] & 0xFFFFFF) == 0x131926,
                    "renderer");
        SDL_DestroyRenderer(renderer);
    } else {
        ok &= check(0, "renderer");
    }
    SDL_FreeSurface(surface);

    /* Floating point through SDL's math. */
    ok &= check(SDL_fabs(SDL_sin(3.14159265358979) ) < 1e-6 && SDL_sqrtf(2.25f) == 1.5f, "math");

    pref = SDL_GetPrefPath("HollowStar", "SdlTest");
    printf("SDL paths: base %s, settings %s\n", SDL_GetBasePath(), pref ? pref : SDL_GetError());

    /* Sound is optional: a computer may have no sound card. */
    if (SDL_InitSubSystem(SDL_INIT_AUDIO) == 0 && open_audio() == 0) {
        play_tone(660.0f, 120);
        SDL_Delay(200);
        SDL_CloseAudioDevice(audio);
        audio = 0;
    } else {
        printf("SDL audio: not available (%s)\n", SDL_GetError());
    }

    SDL_Quit();
    printf(ok ? "SDL OK\n" : "SDL FAILED\n");
    return ok ? 0 : 1;
}

/* ---------- the window ---------- */

typedef struct {
    SDL_Scancode code;
    const char *name;
} Key;

static void key_box(SDL_Renderer *r, int x, int y, int w, int lit)
{
    SDL_Rect box = { x, y, w, 26 };
    if (lit) {
        SDL_SetRenderDrawColor(r, 0xF4, 0xB4, 0x1A, 255);
    } else {
        SDL_SetRenderDrawColor(r, 0x22, 0x2C, 0x42, 255);
    }
    SDL_RenderFillRect(r, &box);
    SDL_SetRenderDrawColor(r, 0x38, 0x47, 0x66, 255);
    SDL_RenderDrawRect(r, &box);
}

static void draw(SDL_Renderer *r, Uint32 now, int mx, int my, Uint32 buttons, int hue,
                 SDL_Point *trail, int trail_len, int lock_x, int lock_y)
{
    const Uint8 *keys = SDL_GetKeyboardState(NULL);
    static const char rows[3][11] = { "QWERTYUIOP", "ASDFGHJKL", "ZXCVBNM" };
    const int t = (int)(now / 8 % 600);
    SDL_Rect box;
    int i, row;

    /* Background bands and a bouncing square: animation and filled rectangles. */
    for (i = 0; i < HEIGHT; i += 8) {
        box.x = 0; box.y = i; box.w = WIDTH; box.h = 8;
        SDL_SetRenderDrawColor(r, 0x13, (Uint8)(0x19 + i / 40), (Uint8)(0x26 + i / 20), 255);
        SDL_RenderFillRect(r, &box);
    }
    box.x = t < 300 ? 20 + t : 620 - t; box.y = 20; box.w = 40; box.h = 40;
    SDL_SetRenderDrawColor(r, (Uint8)(hue * 37), (Uint8)(0xB4 + hue * 11), 0x66, 255);
    SDL_RenderFillRect(r, &box);

    /* The keyboard: each key is lit while it is held. */
    for (row = 0; row < 3; row++) {
        for (i = 0; rows[row][i]; i++) {
            const SDL_Scancode code = (SDL_Scancode)(SDL_SCANCODE_A + (rows[row][i] - 'A'));
            key_box(r, 40 + row * 14 + i * 30, 90 + row * 32, 26, keys[code]);
        }
    }
    for (i = 0; i < 10; i++) {
        key_box(r, 40 + i * 30, 186, 26, keys[SDL_SCANCODE_1 + i]);
    }
    key_box(r, 100, 218, 180, keys[SDL_SCANCODE_SPACE]);
    key_box(r, 40, 218, 56, keys[SDL_SCANCODE_LSHIFT] || keys[SDL_SCANCODE_RSHIFT]);
    key_box(r, 284, 218, 40, keys[SDL_SCANCODE_LCTRL] || keys[SDL_SCANCODE_RCTRL]);
    key_box(r, 328, 218, 40, keys[SDL_SCANCODE_LALT] || keys[SDL_SCANCODE_RALT]);
    key_box(r, 420, 186, 26, keys[SDL_SCANCODE_UP]);
    key_box(r, 390, 218, 26, keys[SDL_SCANCODE_LEFT]);
    key_box(r, 420, 218, 26, keys[SDL_SCANCODE_DOWN]);
    key_box(r, 450, 218, 26, keys[SDL_SCANCODE_RIGHT]);

    /* Mouse buttons, the drawing, the pointer and the locked-pointer marker. */
    key_box(r, 500, 90, 40, (buttons & SDL_BUTTON_LMASK) != 0);
    key_box(r, 544, 90, 30, (buttons & SDL_BUTTON_MMASK) != 0);
    key_box(r, 578, 90, 40, (buttons & SDL_BUTTON_RMASK) != 0);
    SDL_SetRenderDrawColor(r, 0xFF, 0xD1, 0x66, 255);
    for (i = 0; i < trail_len; i++) {
        box.x = trail[i].x - 2; box.y = trail[i].y - 2; box.w = 5; box.h = 5;
        SDL_RenderFillRect(r, &box);
    }
    SDL_SetRenderDrawColor(r, 0xED, 0xF2, 0xFA, 255);
    SDL_RenderDrawLine(r, mx - 8, my, mx + 8, my);
    SDL_RenderDrawLine(r, mx, my - 8, mx, my + 8);
    if (SDL_GetRelativeMouseMode()) {
        SDL_SetRenderDrawColor(r, 0x5C, 0xE1, 0xE6, 255);
        box.x = 500 + (lock_x % 120 + 120) % 120; box.y = 140 + (lock_y % 100 + 100) % 100;
        box.w = 8; box.h = 8;
        SDL_RenderFillRect(r, &box);
    }
    SDL_RenderPresent(r);
}

static int window_test(int seconds)
{
    SDL_Window *window;
    SDL_Renderer *renderer;
    SDL_Point trail[256];
    int trail_len = 0, mx = WIDTH / 2, my = HEIGHT / 2, hue = 0, lock_x = 0, lock_y = 0;
    Uint32 started, frames = 0;
    int running = 1;

    if (SDL_Init(SDL_INIT_VIDEO | SDL_INIT_TIMER | SDL_INIT_EVENTS) != 0) {
        printf("SDL_Init: %s\n", SDL_GetError());
        return 1;
    }
    if (SDL_InitSubSystem(SDL_INIT_AUDIO) == 0) {
        open_audio();
    }
    window = SDL_CreateWindow("SDL Test - Space: sound, R: pointer lock, Esc: close",
                              SDL_WINDOWPOS_CENTERED, SDL_WINDOWPOS_CENTERED, WIDTH, HEIGHT, 0);
    if (!window) {
        printf("SDL_CreateWindow: %s\n", SDL_GetError());
        return 1;
    }
    renderer = SDL_CreateRenderer(window, -1, SDL_RENDERER_SOFTWARE);
    if (!renderer) {
        printf("SDL_CreateRenderer: %s\n", SDL_GetError());
        return 1;
    }
    printf("SDL window: video driver %s, renderer software\n", SDL_GetCurrentVideoDriver());
    play_tone(523.25f, 150);
    started = SDL_GetTicks();

    while (running) {
        SDL_Event ev;
        while (SDL_PollEvent(&ev)) {
            switch (ev.type) {
            case SDL_QUIT:
                running = 0;
                break;
            case SDL_KEYDOWN:
                if (!ev.key.repeat) {
                    printf("SDL key down %s\n", SDL_GetScancodeName(ev.key.keysym.scancode));
                }
                if (ev.key.keysym.sym == SDLK_ESCAPE && !ev.key.repeat) {
                    if (SDL_GetRelativeMouseMode()) {
                        SDL_SetRelativeMouseMode(SDL_FALSE);
                    } else {
                        running = 0;
                    }
                } else if (ev.key.keysym.sym == SDLK_SPACE && !ev.key.repeat) {
                    play_tone(440.0f + 110.0f * hue, 250);
                } else if (ev.key.keysym.sym == SDLK_r && !ev.key.repeat) {
                    SDL_SetRelativeMouseMode(!SDL_GetRelativeMouseMode());
                    printf("SDL relative mouse %s\n", SDL_GetRelativeMouseMode() ? "on" : "off");
                }
                break;
            case SDL_KEYUP:
                printf("SDL key up %s\n", SDL_GetScancodeName(ev.key.keysym.scancode));
                break;
            case SDL_TEXTINPUT:
                printf("SDL text %s\n", ev.text.text);
                break;
            case SDL_MOUSEMOTION:
                if (SDL_GetRelativeMouseMode()) {
                    lock_x += ev.motion.xrel;
                    lock_y += ev.motion.yrel;
                } else {
                    mx = ev.motion.x;
                    my = ev.motion.y;
                    if ((ev.motion.state & SDL_BUTTON_LMASK) && trail_len < 256) {
                        trail[trail_len].x = mx;
                        trail[trail_len++].y = my;
                    }
                }
                break;
            case SDL_MOUSEBUTTONDOWN:
                printf("SDL mouse button %d down at %d,%d\n", ev.button.button, ev.button.x, ev.button.y);
                if (ev.button.button == SDL_BUTTON_RIGHT) {
                    trail_len = 0;
                }
                break;
            case SDL_MOUSEWHEEL:
                hue = (hue + (ev.wheel.y > 0 ? 1 : 6)) % 7;
                printf("SDL wheel %d\n", ev.wheel.y);
                break;
            default:
                break;
            }
        }
        draw(renderer, SDL_GetTicks(), mx, my, SDL_GetMouseState(NULL, NULL), hue, trail, trail_len,
             lock_x, lock_y);
        frames++;
        if (seconds > 0 && SDL_GetTicks() - started >= (Uint32)seconds * 1000) {
            running = 0;
        }
        SDL_Delay(15);
    }
    printf("SDL window OK: %u frames in %u ms\n", frames, SDL_GetTicks() - started);
    SDL_DestroyRenderer(renderer);
    SDL_DestroyWindow(window);
    if (audio) {
        SDL_CloseAudioDevice(audio);
    }
    SDL_Quit();
    return 0;
}

int main(int argc, char **argv)
{
    if (argc > 1 && strcmp(argv[1], "--selftest") == 0) {
        return selftest();
    }
    if (argc > 2 && strcmp(argv[1], "--demo") == 0) {
        return window_test(SDL_atoi(argv[2]));
    }
    return window_test(0);
}
