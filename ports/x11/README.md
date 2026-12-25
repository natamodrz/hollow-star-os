# X11 for Hollow Star OS

`ports/x11/build.sh [x86_64|x86]` builds the X libraries, Xwayland, `xkbcomp`, `xeyes`, `xclock` and
`xterm` with `tools/delta-cc`. The sources in `sources.txt` are downloaded once to `target/ports/downloads`
and checked with SHA-256. The computer needs `pkg-config` and `python3`.

- `install.txt` lists what goes to the system disk: Xwayland, `xkbcomp`, `xeyes` and the keyboard files.
  `xterm` and `xclock` are in `target/ports/x11-<arch>/programs`, without a package so far.
- `KEEP=1` keeps everything that is built, and only does what is missing in `target/ports/x11-<arch>/done`.
- `server/` has the configuration of Xwayland that Meson would make. 3D (GLX, glamor, DRI) is off.
- `xterm-login_tty.patch`: pseudoterminals have no names here, so xterm uses `openpty` and `login_tty`.

The Wayland server starts Xwayland when a program connects to `:0`, and is its window manager
(`userland/wayland/src/x11.rs`).

Missing: menus (windows with override-redirect stay hidden), clipboard, steps of the size (whole characters), and fonts
other than the built-in `fixed`, which has no Polish letters.

Licenses: like MIT; the texts are in `/system/share/licenses/x11`.
