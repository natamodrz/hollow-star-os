# Neverball for Hollow Star OS

[Neverball](https://neverball.org) 1.6.0 (GPL-2.0-or-later): tilt the floor to roll a ball through
253 levels. It draws in 3D with the OpenGL ES 1.1 of SDL 2, so it needs a fast computer, or Hollow
Star VM on a Mac, whose graphics processor then draws it.

```bash
ports/neverball/build.sh x86_64 --pack    # target/ports/Neverball-x86_64.hspkg (54 MB)
```

The first run downloads the game, SDL_ttf (with FreeType), libpng, libjpeg, zlib, libogg and
libvorbis (about 60 MB, checked with SHA-256) and makes the levels with a native `mapc`, which takes
a few minutes. Open the package in Files to install it. It needs 110 MB in `/user` during that, more
than a live system has. The port is not part of the system image.

## How it differs

- The game has more than 1000 small files, and a package may have 64. `pack.py` puts them into one
  `data.pack`, and `fs_hollowstar.c` is the file layer of the game that reads it. Files in the folder
  of the user come first.
- Player names, scores, replays and settings are in `.neverball` in the home folder, or next to the
  program (`/user/apps/Neverball.hsapp/.neverball`) if `HOME` is not set, as from the start menu.
- English only, because the translations need gettext. Without Neverputt, VR and tilt sensors.
- *Fullscreen* only makes the window larger: the desktop has no full screen for programs yet.

Keys: arrows or the mouse tilt the floor, Esc pauses, 1 to 3 change the camera (S and D turn it), F9 shows the frame rate.
