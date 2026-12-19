# SDL 2 for Hollow Star OS

A port of [SDL 2.32.10](https://www.libsdl.org/) (Simple DirectMedia Layer, zlib license) for
programs built with `tools/delta-cc`, on `x86` and `x86_64`.

```bash
ports/sdl2/build.sh x86_64          # or x86; --pack also makes target/ports/SdlTest-<arch>.hspkg
```

`./delta.sh` builds it for every disk (`SYSTEM_PORTS`), and the smoke test runs
`SdlTest --selftest`, which has to print `SDL OK`.

## What is here

| File | What it is |
|------|------------|
| `build.sh` | Downloads SDL (checked with SHA-256), patches it, builds `libSDL2.a` and `SdlTest` |
| `sdl2.patch` | Registers the drivers below in SDL and turns off the dynamic API (programs are static) |
| `SDL_config.h` | What the C library has, and which drivers SDL uses |
| `src/video/hollowstar` | Windows of the desktop, drawing, keys, mouse, pointer lock |
| `src/audio/hollowstar` | Sound through the audio server |
| `src/thread/hollowstar` | Threads (pthreads of `libdelta-posix`) |
| `src/filesystem/hollowstar` | `SDL_GetBasePath` and `SDL_GetPrefPath` |
| `test/sdltest.c` | The test program `/system/apps/SdlTest.hsapp` |

SDL's own sources are never committed: they are downloaded to `target/ports/`.

## How it works

- **Video:** every SDL window is a window of the desktop (`<delta/window.h>`), opened in Game
  Mode (the hint `SDL_HOLLOWSTAR_GAME_MODE=0` turns that off). SDL draws into the window's shared
  picture (`SDL_PIXELFORMAT_RGB888`) and presents the changed rectangle. `SDL_Renderer` works
  through the software renderer. Windows cannot be resized yet; the desktop may make a window
  smaller than asked, and SDL then gets `SDL_WINDOWEVENT_RESIZED`.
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
- **Not yet:** game pads (the dummy driver lets `SDL_Init(SDL_INIT_EVERYTHING)` succeed), OpenGL
  contexts (`SDL_GL_*`), Vulkan, resizing, message boxes, the clipboard, custom cursors.

## Building a program with SDL

```bash
cc="tools/delta-cc"
cflags="$(target/ports/sdl2-x86_64/prefix/bin/sdl2-config --cflags)"
libs="$(target/ports/sdl2-x86_64/prefix/bin/sdl2-config --libs)"
$cc -O2 $cflags -o target/mygame mygame.c $libs
```

For `x86`, use `DELTA_ARCH=x86` and `target/ports/sdl2-x86/`. The program goes into a bundle as
`Name.hsapp/exec`.

## OpenGL: what it would need

`libdelta-posix` has an OpenGL ES 1.1 (`libGLESv1_CM.a`, drawn by the processor, or by the Mac in
Hollow Star VM) and a first Intel HD (Haswell) 3D path. For `SDL_GL_CreateContext` the video driver needs `GL_LoadLibrary`, `GL_CreateContext`,
`GL_MakeCurrent` and `GL_SwapWindow`, with the GLES library drawing into the window's picture
and `GL_SwapWindow` presenting it; then `SDL_VIDEO_OPENGL_ES` and the `opengles` renderer can be
turned on. Programs written for desktop OpenGL 1.x (fixed function) would also need a thin
layer from GL 1.x calls (`glBegin`/`glEnd`, `GL_QUADS`, display lists) to GLES 1.1.

## License

SDL is under the zlib license; its notice is in the downloaded `LICENSE.txt` and is installed to
`prefix/share/licenses/SDL2/`. The files in this folder are under the same zlib license, so they
can go back to SDL. They are not part of the LGPL C library.
