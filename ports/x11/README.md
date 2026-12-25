# X11 for Hollow Star OS

`ports/x11/build.sh [x86_64|x86]` builds the X libraries, Xwayland, `xkbcomp`, `xeyes`, `xclock` and
`xterm` with `tools/delta-cc`. The sources in `sources.txt` are downloaded once to `target/ports/downloads`
and checked with SHA-256. The computer needs `pkg-config` and `python3`.

- `install.txt` lists what goes to the system disk: Xwayland, `xkbcomp`, `xeyes`, the keyboard files, a font and
  the settings of `xterm` and `xclock`.
- `xterm` and `xclock` are packages: `target/ports/XTerm-<arch>.hspkg` and `XClock-<arch>.hspkg`. They go to
  `/user/apps` and appear in Start.
- `xterm.ad` and `xclock.ad` are added to the original app-defaults: colors, font, UTF-8, Ctrl+Shift+C and V.
- The font (8x17, with Polish letters) is made from the console font of the system by
  `userland/libdelta-ui/examples/bdf.rs`.
- `KEEP=1` keeps everything that is built, and only does what is missing in `target/ports/x11-<arch>/done`.
- `server/` has the configuration of Xwayland that Meson would make. 3D (GLX, glamor, DRI) is off.
- `xterm-login_tty.patch`: pseudoterminals have no names here, so xterm uses `openpty` and `login_tty`.

The Wayland server starts Xwayland when a program connects to `:0`, and is its window manager
(`userland/wayland/src/x11.rs`).

Missing: 3D (GLX), pictures in the clipboard, dragging between programs, and smooth fonts in xterm (they need
FreeType and Xft).

Licenses: like MIT; the texts are in `/system/share/licenses/x11`.
