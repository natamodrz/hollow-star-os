# SDL 2 for Hollow Star OS

A port of [SDL 2.32.10](https://www.libsdl.org/) (Simple DirectMedia Layer, zlib license) for
programs built with `tools/delta-cc`, on `x86` and `x86_64`.

```bash
ports/sdl2/build.sh x86_64          # or x86; --pack also makes target/ports/SdlTest-<arch>.hspkg
```

`./delta.sh` builds it for every disk (`SYSTEM_PORTS`), and the smoke test runs
`SdlTest --selftest`, which has to print `SDL OK`, `Shaders --selftest` (`GLES2 OK`) and `Compute --selftest` (`OPENCL OK`).

## What is here

| File | What it is |
|------|------------|
| `build.sh` | Downloads SDL (checked with SHA-256), patches it, builds `libSDL2.a` and `SdlTest` |
| `sdl2.patch` | Registers the drivers below in SDL and turns off the dynamic API (programs are static), and tries the software renderer first |
| `SDL_config.h` | What the C library has, and which drivers SDL uses |
| `src/video/hollowstar` | Windows of the desktop, drawing, OpenGL ES, keys, mouse, pointer lock |
| `src/video/wayland` | Added to the Wayland driver of SDL: pictures without EGL, for `build.sh <arch> --wayland` |
| `src/audio/hollowstar` | Sound through the audio server |
| `src/thread/hollowstar` | Threads (pthreads of `libdelta-posix`) |
| `src/filesystem/hollowstar` | `SDL_GetBasePath` and `SDL_GetPrefPath` |
| `test/sdltest.c` | The test program `/system/apps/SdlTest.hsapp` |
| `test/compute.c`, `test/compute_tests.inc` | Ray tracing, path tracing, particles and a reaction with OpenCL, and tests of its language: `/system/apps/Compute.hsapp` |
| `test/shaders.c` | Water, shadows, motion blur, a mirror and a landscape with shaders, and their tests: `/system/apps/Shaders.hsapp` |

SDL's own sources are never committed: they are downloaded to `target/ports/`.

## How it works

- **Video:** every SDL window is a window of the desktop (`<delta/window.h>`), opened in Game
  Mode (the hint `SDL_HOLLOWSTAR_GAME_MODE=0` turns that off). SDL draws into the window's shared
  picture (`SDL_PIXELFORMAT_RGB888`) and presents the changed rectangle. `SDL_Renderer` works
  through the software renderer, or through OpenGL ES. Windows cannot be resized yet; the desktop may make a window
  smaller than asked, and SDL then gets `SDL_WINDOWEVENT_RESIZED`.
- **Wayland:** `ports/sdl2/build.sh <arch> --wayland` builds another SDL in `target/ports/sdl2-wayland-<arch>`
  with the driver that SDL uses on Linux, over `ports/wayland`. Pictures go to the server in shared memory;
  there is no OpenGL. `SDL_VIDEODRIVER=hollowstar` chooses the driver of this system again.
- **Keys:** the desktop sends windows that ask for it (`delta_window_set_raw_keys`) a key-down and
  a key-up event for every key, with the USB HID usage, which is the number of `SDL_Scancode`.
  Typed characters (with Polish letters) come as `SDL_TEXTINPUT`. A window that loses the
  keyboard hears that every key is up.
- **Mouse:** movement, buttons and the wheel. `SDL_SetRelativeMouseMode` is the pointer lock of the
  desktop: the cursor is hidden and the window gets relative movement. The desktop lets go of the
  pointer by itself on `Esc`; SDL then leaves relative mode too.
- **Sound:** 16-bit blocks queued on `svc.audio` (`<delta/audio.h>`), mono or stereo, any rate up
  to 65535 Hz (the server resamples). SDL's audio thread keeps about two blocks ahead.
- **Threads, timers, paths:** pthreads of the Delta Kernel; `SDL_GetBasePath` is the program's
  bundle (`/system/apps/Name.hsapp/`), `SDL_GetPrefPath` is `/user/config/<org>/<app>/`.
- **Not yet:** game pads (the dummy driver lets `SDL_Init(SDL_INIT_EVERYTHING)` succeed), Vulkan, resizing, message boxes, the clipboard, custom cursors.

## Building a program with SDL

```bash
cc="tools/delta-cc"
cflags="$(target/ports/sdl2-x86_64/prefix/bin/sdl2-config --cflags)"
libs="$(target/ports/sdl2-x86_64/prefix/bin/sdl2-config --libs)"
$cc -O2 $cflags -o target/mygame mygame.c $libs
```

For `x86`, use `DELTA_ARCH=x86` and `target/ports/sdl2-x86/`. The program goes into a bundle as
`Name.hsapp/exec`.

## OpenGL

`SDL_GL_CreateContext` gives the OpenGL ES 1.1 of `libdelta-posix` (`libGLESv1_CM.a`), which draws
with the processor, or with the graphics processor of the Mac in Hollow Star VM. `sdl2-config
--libs` links it; the header is `<SDL_opengles.h>`.

- Ask for nothing, or for `SDL_GL_CONTEXT_PROFILE_ES` 1.1. Version 3 or newer and the core profile
  give an error.
- For shaders ask for version 2.0 and link with `sdl2-config --gles2-libs` (it adds `-lGLESv2`); the
  header is `<SDL_opengles2.h>`. Without the library such a context gives an error. A program that
  links it has only version 2.0, because both versions have functions with the same names.
- Shaders are GLSL ES 1.00, with `GL_OES_standard_derivatives` and depth textures. The processor
  runs them too, but slowly: keep pictures small there.
- One context at a time. Deleting it gives back its textures and buffers, and a new one can follow.
- `SDL_GL_SetSwapInterval` knows `0` and `1` (at most 60 pictures per second).
- `SDL_Renderer` uses OpenGL when the program asks for `SDL_RENDERER_ACCELERATED`. With version 1.1
  it has no textures as targets; version 2.0 and the software renderer, which is the default, have them.
- `LIBGL_ALWAYS_SOFTWARE=1` makes the processor draw, also in the virtual machine.
- `SdlTest --opengl 5` compares pictures that were drawn in each way and prints `SDL GL OK`;
  `Shaders --opengl 10` does the same with shaders and prints `SDL GLES2 OK`,
  and `Compute --opencl 10` with OpenCL (`SDL OPENCL OK`).

There are lights and materials, 3 texture units with `GL_COMBINE`, stencil, clip planes, point sprites
and polygon offset. Smaller versions of textures (mipmaps) are only used by the Mac. Programs for
desktop OpenGL 1.x would also need a thin layer to GLES 1.1 for `glBegin`/`glEnd`, display lists
and the like.

## License

SDL is under the zlib license; its notice is in the downloaded `LICENSE.txt` and is installed to
`prefix/share/licenses/SDL2/`. The files in this folder are under the same zlib license, so they
can go back to SDL. They are not part of the LGPL C library.
