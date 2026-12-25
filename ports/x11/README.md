# X11 for Hollow Star OS

`ports/x11/build.sh [x86_64|x86]` builds the X libraries, Xwayland, `xkbcomp`, `xeyes`, `xclock` and
`xterm` with `tools/delta-cc`. The sources in `sources.txt` are downloaded once to `target/ports/downloads`
and checked with SHA-256. The computer needs `pkg-config` and `python3`.

- `install.txt` lists what goes to the system disk: Xwayland, `xkbcomp`, `xeyes`, the keyboard files, a font and
  the settings of `xterm` and `xclock`.
- `xterm` and `xclock` are packages: `target/ports/XTerm-<arch>.hspkg` and `XClock-<arch>.hspkg`. They go to
  `/user/apps` and appear in Start.
- `xterm.ad` and `xclock.ad` are added to the original app-defaults: colors, font, UTF-8, Ctrl+Shift+C and V.
- Smooth fonts: FreeType, expat, fontconfig and libXft. `fonts.conf` goes to `/system/share/fontconfig`; programs
  find the fonts in `/system/share/fonts/truetype` and in `Fonts` of the account. `gperf.py` stands for gperf, and
  `fontconfig-compat.h` has what our C library lacks.
- The console font of the system becomes `Hollow Star Mono` in TrueType, regular and bold, of any size
  (`userland/libdelta-ui/examples/ttf.rs`), and an 8x17 font of the server for menus (`examples/bdf.rs`).
  `xterm -fa <family> -fs <points>` takes another font.
- `KEEP=1` keeps everything that is built, and only does what is missing in `target/ports/x11-<arch>/done`.
- `server/` has the configuration of Xwayland that Meson would make. 3D (GLX, glamor, DRI) is off.
- `xterm-login_tty.patch`: pseudoterminals have no names here, so xterm uses `openpty` and `login_tty`.

The Wayland server starts Xwayland when a program connects to `:0`, and is its window manager
(`userland/wayland/src/x11.rs`).

Missing: 3D (GLX), pictures in the clipboard, and dragging between programs. Menus of xterm use the fonts of the
server, which are not smooth.

Licenses: like MIT, and the FreeType License; the texts are in `/system/share/licenses/x11`.
