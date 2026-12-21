/*
  SdlTest: checks the Hollow Star OS port of SDL 2 (ports/sdl2).
  Copyright (C) 2026 Hollow Star OS authors. zlib license, like SDL (see ports/sdl2/README.md).

    SdlTest              a window: keys light up while held (A-Z, digits, arrows, Space, Shift,
                         Ctrl, Alt), the mouse draws, the wheel changes the color, Space plays a
                         sound, R locks the pointer (relative mode), Esc closes the window.
    SdlTest --selftest   no window: timers, threads, mutexes, semaphores, the software renderer,
                         paths and sound; prints "SDL OK" when everything works.
    SdlTest --opengl N   the same pictures with OpenGL ES and with SDL_Renderer over it, drawn by the
                         processor and (in a virtual machine) by the other computer, compared;
                         then a turning cube for N seconds, then "SDL GL OK".
    SdlTest --demo N     the window for N seconds with a sound at the start, then "SDL window OK".

  Events are also printed on the standard output (the serial log), for tests.
*/
#include <SDL.h>
#include <SDL_opengles.h>
#include <stdio.h>
#include <stdlib.h>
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

/* ---------- OpenGL ES ---------- */

#define PICTURE (WIDTH * HEIGHT * 4)

static const GLfloat CUBE[24][3] = {
    { -1, -1,  1 }, {  1, -1,  1 }, {  1,  1,  1 }, { -1,  1,  1 },
    {  1, -1, -1 }, { -1, -1, -1 }, { -1,  1, -1 }, {  1,  1, -1 },
    {  1, -1,  1 }, {  1, -1, -1 }, {  1,  1, -1 }, {  1,  1,  1 },
    { -1, -1, -1 }, { -1, -1,  1 }, { -1,  1,  1 }, { -1,  1, -1 },
    { -1,  1,  1 }, {  1,  1,  1 }, {  1,  1, -1 }, { -1,  1, -1 },
    { -1, -1, -1 }, {  1, -1, -1 }, {  1, -1,  1 }, { -1, -1,  1 },
};

static void draw_cube(float angle)
{
    static const GLfloat corners[4][2] = { { 0, 1 }, { 1, 1 }, { 1, 0 }, { 0, 0 } };
    static const GLubyte sides[6][4] = {
        { 255, 209, 102, 255 }, { 92, 225, 230, 255 }, { 244, 180, 26, 255 },
        { 120, 200, 120, 255 }, { 237, 242, 250, 255 }, { 200, 100, 120, 255 },
    };
    GLfloat places[24][2];
    GLubyte colors[24][4];
    GLushort order[36];
    int i, k;
    for (i = 0; i < 6; i++) {
        static const int parts[6] = { 0, 1, 2, 0, 2, 3 };
        for (k = 0; k < 4; k++) {
            SDL_memcpy(places[i * 4 + k], corners[k], sizeof corners[k]);
            SDL_memcpy(colors[i * 4 + k], sides[i], 4);
        }
        for (k = 0; k < 6; k++) {
            order[i * 6 + k] = (GLushort)(i * 4 + parts[k]);
        }
    }
    glMatrixMode(GL_PROJECTION);
    glLoadIdentity();
    glFrustumf(-0.8f, 0.8f, -0.5f, 0.5f, 1.0f, 20.0f);
    glMatrixMode(GL_MODELVIEW);
    glLoadIdentity();
    glTranslatef(0, 0, -5);
    glRotatef(angle, 0.3f, 1, 0.1f);
    glEnable(GL_DEPTH_TEST);
    glEnable(GL_CULL_FACE);
    glEnable(GL_TEXTURE_2D);
    glClearColor(0x13 / 255.0f, 0x19 / 255.0f, 0x26 / 255.0f, 1);
    glClear(GL_COLOR_BUFFER_BIT | GL_DEPTH_BUFFER_BIT);
    glEnableClientState(GL_VERTEX_ARRAY);
    glEnableClientState(GL_TEXTURE_COORD_ARRAY);
    glEnableClientState(GL_COLOR_ARRAY);
    glVertexPointer(3, GL_FLOAT, 0, CUBE);
    glTexCoordPointer(2, GL_FLOAT, 0, places);
    glColorPointer(4, GL_UNSIGNED_BYTE, 0, colors);
    glDrawElements(GL_TRIANGLES, 36, GL_UNSIGNED_SHORT, order);
    glDisableClientState(GL_COLOR_ARRAY);
}

/* A picture of 3 x 2 pixels without transparency: its rows are 12 bytes long, not 9. */
static void small_texture(GLenum mode)
{
    static const GLubyte texels[24] = {
        255, 255, 255, 120, 120, 120, 255, 255, 255, 0, 0, 0,
        120, 120, 120, 255, 255, 255, 120, 120, 120, 0, 0, 0,
    };
    GLuint name;
    glGenTextures(1, &name);
    glBindTexture(GL_TEXTURE_2D, name);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_NEAREST);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_NEAREST);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
    glTexImage2D(GL_TEXTURE_2D, 0, GL_RGB, 3, 2, 0, GL_RGB, GL_UNSIGNED_BYTE, texels);
    glTexEnvi(GL_TEXTURE_ENV, GL_TEXTURE_ENV_MODE, (GLint)mode);
}

static Uint32 pixel_at(const Uint8 *picture, int x, int y)
{
    const Uint8 *p = picture + (y * WIDTH + x) * 4;
    return ((Uint32)p[0] << 16) | ((Uint32)p[1] << 8) | p[2];
}

static SDL_Window *gl_window(void)
{
    return SDL_CreateWindow("SDL Test - OpenGL ES", SDL_WINDOWPOS_CENTERED, SDL_WINDOWPOS_CENTERED,
                            WIDTH, HEIGHT, SDL_WINDOW_OPENGL);
}

/* Draws with OpenGL itself. */
static int gl_picture(Uint8 *out, const char *who)
{
    static const GLfloat line[4] = { 10.0f, 10.5f, 41.0f, 10.5f };
    static const GLfloat dot[2] = { 600.5f, 20.5f };
    static const GLfloat square[8] = { 20, 300, 20, 330, 50, 300, 50, 330 };
    static const GLfloat corners[8] = { 0, 0, 0, 1, 1, 0, 1, 1 };
    SDL_Window *window = gl_window();
    SDL_GLContext context = window ? SDL_GL_CreateContext(window) : NULL;
    int ok, depth = 0;
    if (!context) {
        printf("SDL GL: %s\n", SDL_GetError());
        SDL_DestroyWindow(window);
        return 0;
    }
    printf("SDL GL %s: %s\n", who, (const char *)glGetString(GL_RENDERER));
    ok = check(SDL_GL_GetProcAddress("glDrawArrays") != NULL && !SDL_GL_GetProcAddress("glUseProgram"),
               "GL functions by name");
    ok &= check(SDL_GL_GetAttribute(SDL_GL_DEPTH_SIZE, &depth) == 0 && depth >= 16, "GL depth");
    ok &= check(!SDL_GL_CreateContext(window), "GL second context refused");
    SDL_ClearError();
    small_texture(GL_MODULATE);
    draw_cube(35.0f);

    /* A line, a point and a picture without the color, in pixels. */
    glMatrixMode(GL_PROJECTION);
    glLoadIdentity();
    glOrthof(0, WIDTH, HEIGHT, 0, 0, 1);
    glMatrixMode(GL_MODELVIEW);
    glLoadIdentity();
    glDisable(GL_DEPTH_TEST);
    glDisable(GL_CULL_FACE);
    glDisable(GL_TEXTURE_2D);
    glColor4f(1, 0, 0, 1);
    glVertexPointer(2, GL_FLOAT, 0, line);
    glDrawArrays(GL_LINES, 0, 2);
    glVertexPointer(2, GL_FLOAT, 0, dot);
    glDrawArrays(GL_POINTS, 0, 1);
    small_texture(GL_REPLACE);
    glEnable(GL_TEXTURE_2D);
    glVertexPointer(2, GL_FLOAT, 0, square);
    glTexCoordPointer(2, GL_FLOAT, 0, corners);
    glDrawArrays(GL_TRIANGLE_STRIP, 0, 4);
    glReadPixels(0, 0, WIDTH, HEIGHT, GL_RGBA, GL_UNSIGNED_BYTE, out);
    /* The first row is the lowest one. */
    ok &= check(pixel_at(out, 10, HEIGHT - 11) == 0xFF0000 && pixel_at(out, 40, HEIGHT - 11) == 0xFF0000 &&
                pixel_at(out, 9, HEIGHT - 11) == 0x131926 && pixel_at(out, 41, HEIGHT - 11) == 0x131926 &&
                pixel_at(out, 25, HEIGHT - 10) == 0x131926 && pixel_at(out, 25, HEIGHT - 12) == 0x131926,
                "GL line");
    ok &= check(pixel_at(out, 600, HEIGHT - 21) == 0xFF0000 && pixel_at(out, 601, HEIGHT - 21) == 0x131926,
                "GL point");
    ok &= check(pixel_at(out, 25, HEIGHT - 306) == 0xFFFFFF && pixel_at(out, 35, HEIGHT - 306) == 0x787878 &&
                pixel_at(out, 25, HEIGHT - 326) == 0x787878 && pixel_at(out, 45, HEIGHT - 326) == 0x787878,
                "GL picture");
    SDL_GL_SwapWindow(window);
    ok &= check(glGetError() == GL_NO_ERROR && !*SDL_GetError(), "GL errors and swap");
    SDL_GL_DeleteContext(context);
    SDL_DestroyWindow(window);
    return ok;
}

#define ROUND_PARTS 24

/* A ball at the place where the matrix is, with directions of its surface and texture coordinates. */
static void draw_ball(void)
{
    static GLfloat corners[(ROUND_PARTS + 1) * 2 * 5];
    int i, k, n;
    glEnableClientState(GL_VERTEX_ARRAY);
    glEnableClientState(GL_NORMAL_ARRAY);
    glEnableClientState(GL_TEXTURE_COORD_ARRAY);
    glVertexPointer(3, GL_FLOAT, 20, corners);
    glNormalPointer(GL_FLOAT, 20, corners);
    glTexCoordPointer(2, GL_FLOAT, 20, corners + 3);
    for (i = 0; i < ROUND_PARTS / 2; i++) {
        GLfloat *to = corners;
        for (k = 0; k <= ROUND_PARTS; k++) {
            for (n = 0; n < 2; n++) {
                float down = (float)(i + n) * 2 / ROUND_PARTS, around = (float)k / ROUND_PARTS;
                *to++ = SDL_sinf(down * 3.14159265f) * SDL_cosf(around * 6.2831853f);
                *to++ = SDL_cosf(down * 3.14159265f);
                *to++ = -SDL_sinf(down * 3.14159265f) * SDL_sinf(around * 6.2831853f);
                *to++ = around;
                *to++ = down;
            }
        }
        glDrawArrays(GL_TRIANGLE_STRIP, 0, (ROUND_PARTS + 1) * 2);
    }
    glDisableClientState(GL_NORMAL_ARRAY);
    glDisableClientState(GL_TEXTURE_COORD_ARRAY);
}

/* A square from -1 to 1 with whole textures for the first `units` of them. */
static void draw_square(int units)
{
    static const GLfloat corners[8] = { -1, -1, 1, -1, -1, 1, 1, 1 }, whole[8] = { 0, 0, 1, 0, 0, 1, 1, 1 };
    int i;
    glEnableClientState(GL_VERTEX_ARRAY);
    glVertexPointer(2, GL_FLOAT, 0, corners);
    for (i = 0; i < units; i++) {
        glClientActiveTexture(GL_TEXTURE0 + i);
        glEnableClientState(GL_TEXTURE_COORD_ARRAY);
        glTexCoordPointer(2, GL_FLOAT, 0, whole);
    }
    glDrawArrays(GL_TRIANGLE_STRIP, 0, 4);
    for (i = 0; i < units; i++) {
        glClientActiveTexture(GL_TEXTURE0 + i);
        glDisableClientState(GL_TEXTURE_COORD_ARRAY);
    }
    glClientActiveTexture(GL_TEXTURE0);
}

static void place(float x, float y, float size)
{
    glLoadIdentity();
    glTranslatef(x, y, -5);
    glScalef(size, size, size);
}

/* Four pixels with these colors, as a texture of the active unit. */
static void four_pixels(const GLubyte *rgba)
{
    GLuint name;
    glGenTextures(1, &name);
    glBindTexture(GL_TEXTURE_2D, name);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_NEAREST);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_NEAREST);
    glTexImage2D(GL_TEXTURE_2D, 0, GL_RGBA, 2, 2, 0, GL_RGBA, GL_UNSIGNED_BYTE, rgba);
}

/* Light, a stencil, planes that cut, several textures at once, shifted depths and points. One unit
 * of this picture is 50 pixels, and 0, 0 is its middle. */
static int scene_picture(Uint8 *out)
{
    static const GLushort same[4] = { 0, 0, 0, 0 };
    GLuint indices;
    static const GLfloat sun[4] = { 1, 1, 1, 0 }, down[3] = { 0, -1, -1 };
    static const GLfloat warm[4] = { 0.8f, 0.6f, 0.3f, 1 }, cold[4] = { 0.1f, 0.3f, 0.9f, 1 };
    static const GLfloat white[4] = { 1, 1, 1, 1 }, dark[4] = { 0, 0, 0, 1 }, glow[4] = { 0.1f, 0, 0, 1 };
    static const GLfloat cut[4] = { -1, 0, 0, 0.25f }, fade[3] = { 0, 0, 0.04f }, mix[4] = { 0, 0, 1, 1 };
    static const GLfloat dots[6] = { 0, 0, 0, 1.5f, 0, 0 };
    static const GLubyte colors[16] = { 255, 0, 0, 255, 0, 255, 0, 255, 255, 255, 255, 255, 60, 60, 60, 255 };
    static const GLubyte clear[16] = { 0, 0, 0, 0, 0, 0, 0, 255, 0, 0, 0, 128, 0, 0, 0, 255 };
    SDL_Window *window;
    SDL_GLContext context;
    GLfloat w = WIDTH / 100.0f, h = HEIGHT / 100.0f;
    int ok = 1, units = 0, stencil = 0, i;
    GLfloat value[4];

    SDL_GL_SetAttribute(SDL_GL_STENCIL_SIZE, 8);
    window = gl_window();
    context = window ? SDL_GL_CreateContext(window) : NULL;
    if (!context) {
        printf("SDL GL scene: %s\n", SDL_GetError());
        SDL_DestroyWindow(window);
        return 0;
    }
    glGetIntegerv(GL_MAX_TEXTURE_UNITS, &units);
    ok &= check(SDL_GL_GetAttribute(SDL_GL_STENCIL_SIZE, &stencil) == 0 && stencil == 8 && units >= 3,
                "GL stencil and textures");
    glViewport(0, 0, WIDTH, HEIGHT);
    glClearColor(0, 0, 0, 1);
    glClearStencil(0);
    glClear(GL_COLOR_BUFFER_BIT | GL_DEPTH_BUFFER_BIT | GL_STENCIL_BUFFER_BIT);
    glMatrixMode(GL_PROJECTION);
    glLoadIdentity();
    glOrthof(-w, w, -h, h, 1, 10);
    glMatrixMode(GL_MODELVIEW);
    glLoadIdentity();
    glEnable(GL_DEPTH_TEST);
    glDepthFunc(GL_LEQUAL);
    glEnable(GL_CULL_FACE);

    /* Balls in the light of the sun, of a lamp, and cut open so that the back is seen. */
    glEnable(GL_LIGHTING);
    glEnable(GL_NORMALIZE);
    glEnable(GL_LIGHT1);
    glLightfv(GL_LIGHT1, GL_POSITION, sun);
    glLightfv(GL_LIGHT1, GL_DIFFUSE, warm);
    glLightfv(GL_LIGHT1, GL_SPECULAR, white);
    glMaterialfv(GL_FRONT_AND_BACK, GL_SPECULAR, white);
    glMaterialfv(GL_FRONT_AND_BACK, GL_EMISSION, glow);
    glMaterialf(GL_FRONT_AND_BACK, GL_SHININESS, 20);
    place(-4.5f, 2.5f, 1);
    draw_ball();
    glLightfv(GL_LIGHT1, GL_SPECULAR, dark);
    place(-2, 2.5f, 1);
    glClipPlanef(GL_CLIP_PLANE1, cut);
    glEnable(GL_CLIP_PLANE1);
    glDisable(GL_CULL_FACE);
    glLightModelf(GL_LIGHT_MODEL_TWO_SIDE, 1);
    glRotatef(30, 0, 1, 0);
    draw_ball();
    glDisable(GL_CLIP_PLANE1);
    glEnable(GL_CULL_FACE);
    glLightModelf(GL_LIGHT_MODEL_TWO_SIDE, 0);
    glDisable(GL_LIGHT1);
    glLoadIdentity();
    glEnable(GL_LIGHT2);
    glLightfv(GL_LIGHT2, GL_POSITION, (const GLfloat[4]){ 0.5f, 4, -2, 1 });
    glLightfv(GL_LIGHT2, GL_DIFFUSE, cold);
    glLightfv(GL_LIGHT2, GL_SPOT_DIRECTION, down);
    glLightf(GL_LIGHT2, GL_SPOT_CUTOFF, 25);
    glLightf(GL_LIGHT2, GL_SPOT_EXPONENT, 3);
    glLightf(GL_LIGHT2, GL_LINEAR_ATTENUATION, 0.1f);
    glColor4f(1, 1, 0.5f, 1);
    glEnable(GL_COLOR_MATERIAL);
    glGetMaterialfv(GL_FRONT, GL_DIFFUSE, value);
    ok &= check(value[1] == 1.0f && value[2] == 0.5f, "GL color material");
    place(0.5f, 2.5f, 1);
    draw_ball();
    glDisable(GL_COLOR_MATERIAL);
    glDisable(GL_LIGHT2);
    glDisable(GL_LIGHTING);

    /* Only inside of a ball: the stencil. */
    glEnable(GL_STENCIL_TEST);
    glStencilFunc(GL_ALWAYS, 1, 0xFF);
    glStencilOp(GL_KEEP, GL_KEEP, GL_REPLACE);
    glColorMask(GL_FALSE, GL_FALSE, GL_FALSE, GL_FALSE);
    glDepthMask(GL_FALSE);
    place(3, 2.5f, 0.8f);
    draw_ball();
    glColorMask(GL_TRUE, GL_TRUE, GL_TRUE, GL_TRUE);
    glDepthMask(GL_TRUE);
    glStencilFunc(GL_EQUAL, 1, 0xFF);
    glStencilOp(GL_KEEP, GL_KEEP, GL_KEEP);
    glColor4f(0, 0.5f, 1, 1);
    place(3, 2.5f, 1);
    draw_square(0);
    glDisable(GL_STENCIL_TEST);

    /* Colors, then the second texture darkens them, and the third chooses between that and white. */
    glColor4f(1, 1, 1, 1);
    glEnable(GL_TEXTURE_2D);
    four_pixels(colors);
    glActiveTexture(GL_TEXTURE1);
    glEnable(GL_TEXTURE_2D);
    four_pixels(clear);
    glTexEnvi(GL_TEXTURE_ENV, GL_TEXTURE_ENV_MODE, GL_COMBINE);
    glTexEnvi(GL_TEXTURE_ENV, GL_COMBINE_RGB, GL_MODULATE);
    glTexEnvi(GL_TEXTURE_ENV, GL_SRC0_RGB, GL_PREVIOUS);
    glTexEnvi(GL_TEXTURE_ENV, GL_SRC1_RGB, GL_TEXTURE);
    glTexEnvi(GL_TEXTURE_ENV, GL_OPERAND1_RGB, GL_ONE_MINUS_SRC_ALPHA);
    glTexEnvi(GL_TEXTURE_ENV, GL_COMBINE_ALPHA, GL_REPLACE);
    glTexEnvi(GL_TEXTURE_ENV, GL_SRC0_ALPHA, GL_PREVIOUS);
    glMatrixMode(GL_TEXTURE);
    glScalef(2, 2, 1);
    glMatrixMode(GL_MODELVIEW);
    place(-4.5f, 0, 1);
    draw_square(2);
    glActiveTexture(GL_TEXTURE2);
    glEnable(GL_TEXTURE_2D);
    four_pixels(clear);
    glTexEnvfv(GL_TEXTURE_ENV, GL_TEXTURE_ENV_COLOR, mix);
    glTexEnvi(GL_TEXTURE_ENV, GL_TEXTURE_ENV_MODE, GL_COMBINE);
    glTexEnvi(GL_TEXTURE_ENV, GL_COMBINE_RGB, GL_INTERPOLATE);
    glTexEnvi(GL_TEXTURE_ENV, GL_SRC0_RGB, GL_PREVIOUS);
    glTexEnvi(GL_TEXTURE_ENV, GL_SRC1_RGB, GL_CONSTANT);
    glTexEnvi(GL_TEXTURE_ENV, GL_SRC2_RGB, GL_TEXTURE);
    place(-2, 0, 1);
    draw_square(3);
    glDisable(GL_TEXTURE_2D);
    glActiveTexture(GL_TEXTURE1);
    glDisable(GL_TEXTURE_2D);
    glActiveTexture(GL_TEXTURE0);
    /* The other ways to use a texture. */
    for (i = 0; i < 4; i++) {
        static const GLenum modes[4] = { GL_REPLACE, GL_DECAL, GL_BLEND, GL_ADD };
        static const GLubyte half[16] = { 255, 0, 0, 128, 0, 255, 0, 255, 90, 90, 90, 64, 0, 0, 255, 0 };
        four_pixels(half);
        glTexEnvfv(GL_TEXTURE_ENV, GL_TEXTURE_ENV_COLOR, mix);
        glTexEnvi(GL_TEXTURE_ENV, GL_TEXTURE_ENV_MODE, (GLint)modes[i]);
        glColor4f(0.5f, 0.25f, 0, 1);
        place(0 + i % 2 * 1.0f, 0.5f - i / 2 * 1.0f, 0.45f);
        draw_square(1);
    }
    glTexEnvi(GL_TEXTURE_ENV, GL_TEXTURE_ENV_MODE, GL_MODULATE);

    /* Points that are pictures and become smaller with the distance, which is 5: 60 pixels. */
    four_pixels(colors);
    glColor4f(1, 1, 1, 1);
    glEnable(GL_POINT_SPRITE_OES);
    glTexEnvi(GL_POINT_SPRITE_OES, GL_COORD_REPLACE_OES, GL_TRUE);
    glPointParameterfv(GL_POINT_DISTANCE_ATTENUATION, fade);
    glPointSize(60);
    place(3, 0, 1);
    glVertexPointer(3, GL_FLOAT, 0, dots);
    glDrawArrays(GL_POINTS, 0, 2);
    glDisable(GL_POINT_SPRITE_OES);
    glDisable(GL_TEXTURE_2D);

    /* The second square is as far away as the first one, but drawn first it would win. */
    place(-4.5f, -2.5f, 1);
    glRotatef(50, 0, 1, 0);
    glColor4f(1, 0, 0, 1);
    glEnable(GL_POLYGON_OFFSET_FILL);
    glPolygonOffset(-1, -2);
    /* glDrawArrays does not look at the buffer with indices. */
    glGenBuffers(1, &indices);
    glBindBuffer(GL_ELEMENT_ARRAY_BUFFER, indices);
    glBufferData(GL_ELEMENT_ARRAY_BUFFER, sizeof same, same, GL_STATIC_DRAW);
    draw_square(0);
    glDeleteBuffers(1, &indices);
    glDisable(GL_POLYGON_OFFSET_FILL);
    glColor4f(0, 1, 0, 1);
    glScalef(1.4f, 0.5f, 1);
    draw_square(0);

    glReadPixels(0, 0, WIDTH, HEIGHT, GL_RGBA, GL_UNSIGNED_BYTE, out);
#define AT(x, y) pixel_at(out, (int)(WIDTH / 2 + (x) * 50), (int)(HEIGHT / 2 + (y) * 50))
    ok &= check((AT(-4.2f, 2.8f) >> 16) > 200 && (AT(-5.1f, 1.9f) >> 16) < 100 && AT(-3.4f, 3.4f) == 0, "GL light");
    ok &= check(AT(-2.4f, 2.5f) != 0 && AT(-1.5f, 2.5f) == 0, "GL clip plane");
    ok &= check(AT(3, 2.5f) == 0x0080FF && AT(3.9f, 3.4f) == 0, "GL stencil");
    ok &= check(AT(-5.4f, -0.9f) == 0xFF0000 && AT(-4.9f, -0.9f) == 0, "GL two textures");
    ok &= check(AT(2.7f, 0.3f) == 0xFF0000 && AT(3.3f, 0.3f) == 0x00FF00 && AT(3.7f, 0) == 0 &&
                AT(4.2f, -0.3f) == 0xFFFFFF, "GL point sprites");
    ok &= check(AT(-4.5f, -2.5f) == 0xFF0000, "GL shifted depth");
#undef AT
    SDL_GL_SwapWindow(window);
    ok &= check(glGetError() == GL_NO_ERROR, "GL errors in the scene");
    SDL_GL_DeleteContext(context);
    SDL_DestroyWindow(window);
    SDL_GL_SetAttribute(SDL_GL_STENCIL_SIZE, 0);
    return ok;
}

/* Draws with SDL_Renderer, over OpenGL or in software. */
static int renderer_picture(Uint8 *out, Uint32 flags)
{
    static const Uint32 texels[4] = { 0xFFF4B41A, 0x80FFFFFF, 0xFF5CE1E6, 0xFF303030 };
    SDL_Window *window = SDL_CreateWindow("SDL Test - renderer", 0, 0, WIDTH, HEIGHT, 0);
    SDL_Renderer *r = window ? SDL_CreateRenderer(window, -1, flags) : NULL;
    SDL_RendererInfo info;
    SDL_Surface *surface;
    SDL_Texture *texture;
    SDL_Rect box = { 40, 40, 100, 60 }, clip = { 300, 0, 50, HEIGHT }, whole = { 200, 200, 200, 200 };
    int i, ok;
    if (!r) {
        printf("SDL renderer: %s\n", SDL_GetError());
        SDL_DestroyWindow(window);
        return 0;
    }
    SDL_GetRendererInfo(r, &info);
    printf("SDL renderer %s\n", info.name);
    ok = check(SDL_strcmp(info.name, flags == SDL_RENDERER_ACCELERATED ? "opengles" : "software") == 0,
               "renderer chosen");
    SDL_SetRenderDrawColor(r, 0x13, 0x19, 0x26, 255);
    SDL_RenderClear(r);
    SDL_SetRenderDrawColor(r, 0xF4, 0xB4, 0x1A, 255);
    SDL_RenderFillRect(r, &box);
    SDL_SetRenderDrawBlendMode(r, SDL_BLENDMODE_BLEND);
    SDL_SetRenderDrawColor(r, 255, 255, 255, 128);
    box.x += 50;
    box.y += 30;
    SDL_RenderFillRect(r, &box);
    SDL_SetRenderDrawColor(r, 0xED, 0xF2, 0xFA, 255);
    SDL_RenderDrawRect(r, &box);
    SDL_RenderDrawLine(r, 20, 380, 180, 380);
    SDL_RenderDrawLine(r, 10, 380, 10, 200);
    for (i = 0; i < 50; i++) {
        SDL_RenderDrawPoint(r, 400 + i * 2, 20 + i);
    }
    surface = SDL_CreateRGBSurfaceWithFormatFrom((void *)texels, 2, 2, 32, 8, SDL_PIXELFORMAT_ARGB8888);
    texture = SDL_CreateTextureFromSurface(r, surface);
    SDL_FreeSurface(surface);
    SDL_RenderSetClipRect(r, &clip);
    SDL_RenderCopy(r, texture, NULL, &whole);
    SDL_RenderSetClipRect(r, NULL);
    whole.x = 450;
    whole.w = whole.h = 64;
    SDL_RenderCopyEx(r, texture, NULL, &whole, 0, NULL, SDL_FLIP_HORIZONTAL);
    ok &= check(SDL_RenderReadPixels(r, NULL, SDL_PIXELFORMAT_RGBA32, out, WIDTH * 4) == 0, "renderer read");
    SDL_RenderPresent(r);
    SDL_DestroyTexture(texture);
    SDL_DestroyRenderer(r);
    SDL_DestroyWindow(window);
    return ok;
}

/* How many pixels differ by more than rounding. */
static int different(const Uint8 *a, const Uint8 *b)
{
    int i, k, count = 0, first = -1;
    for (i = 0; i < WIDTH * HEIGHT; i++) {
        for (k = 0; k < 3; k++) {
            if (SDL_abs(a[i * 4 + k] - b[i * 4 + k]) > 3) {
                count++;
                if (first < 0) {
                    first = i;
                }
                break;
            }
        }
    }
    if (count) {
        printf("SDL pixels that differ: %d, the first at %d,%d: %06x %06x\n", count, first % WIDTH,
               first / WIDTH, pixel_at(a, first % WIDTH, first / WIDTH),
               pixel_at(b, first % WIDTH, first / WIDTH));
    }
    return count;
}

static int opengl_test(int seconds)
{
    Uint8 *pictures[7];
    SDL_Window *window;
    SDL_GLContext context;
    Uint32 started, frames = 0;
    int i, ok = 1, running = 1;

    if (SDL_Init(SDL_INIT_VIDEO | SDL_INIT_TIMER) != 0) {
        printf("SDL_Init: %s\n", SDL_GetError());
        return 1;
    }
    for (i = 0; i < 7; i++) {
        pictures[i] = (Uint8 *)SDL_calloc(1, PICTURE);
    }
    setenv("LIBGL_ALWAYS_SOFTWARE", "1", 1);
    ok &= gl_picture(pictures[0], "drawn by the processor");
    ok &= renderer_picture(pictures[2], SDL_RENDERER_ACCELERATED);
    ok &= scene_picture(pictures[5]);
    unsetenv("LIBGL_ALWAYS_SOFTWARE");
    ok &= gl_picture(pictures[1], "as the computer can");
    ok &= renderer_picture(pictures[3], SDL_RENDERER_ACCELERATED);
    ok &= renderer_picture(pictures[4], 0);
    ok &= scene_picture(pictures[6]);
    /* Edges of a turned shape may fall on either side of a pixel. */
    ok &= check(different(pictures[0], pictures[1]) < 600, "GL pictures alike");
    ok &= check(different(pictures[5], pictures[6]) < 1200, "GL scenes alike");
    ok &= check(different(pictures[4], pictures[2]) < 40, "renderer pictures alike (processor)");
    ok &= check(different(pictures[4], pictures[3]) < 40, "renderer pictures alike (as the computer can)");
    for (i = 0; i < 7; i++) {
        SDL_free(pictures[i]);
    }

    window = gl_window();
    context = window ? SDL_GL_CreateContext(window) : NULL;
    if (!context) {
        printf("SDL GL: %s\n", SDL_GetError());
        return 1;
    }
    ok &= check(SDL_GL_SetSwapInterval(1) == 0 && SDL_GL_GetSwapInterval() == 1, "GL swap interval");
    small_texture(GL_MODULATE);
    started = SDL_GetTicks();
    while (running) {
        SDL_Event ev;
        while (SDL_PollEvent(&ev)) {
            if (ev.type == SDL_QUIT || (ev.type == SDL_KEYDOWN && ev.key.keysym.sym == SDLK_ESCAPE)) {
                running = 0;
            }
        }
        draw_cube((SDL_GetTicks() - started) * 0.06f);
        SDL_GL_SwapWindow(window);
        frames++;
        if (seconds > 0 && SDL_GetTicks() - started >= (Uint32)seconds * 1000) {
            running = 0;
        }
    }
    printf("SDL GL %s: %u frames in %u ms\n", ok ? "OK" : "FAILED", frames, SDL_GetTicks() - started);
    SDL_GL_DeleteContext(context);
    SDL_DestroyWindow(window);
    SDL_Quit();
    return ok ? 0 : 1;
}

int main(int argc, char **argv)
{
    if (argc > 2 && strcmp(argv[1], "--opengl") == 0) {
        return opengl_test(SDL_atoi(argv[2]));
    }
    if (argc > 1 && strcmp(argv[1], "--selftest") == 0) {
        return selftest();
    }
    if (argc > 2 && strcmp(argv[1], "--demo") == 0) {
        return window_test(SDL_atoi(argv[2]));
    }
    return window_test(0);
}
