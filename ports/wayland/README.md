# Wayland libraries for Hollow Star OS

`ports/wayland/build.sh x86_64` (or `x86`) downloads four libraries (checked with SHA-256) and builds them
as static libraries in `target/ports/wayland-<arch>/prefix`. Their sources are never committed.

| Library | Version | License | What for |
|---------|---------|---------|----------|
| [libffi](https://sourceware.org/libffi/) | 3.4.6 | MIT | Calls of functions known only at run time; `libwayland` needs it |
| [libwayland](https://wayland.freedesktop.org/) | 1.23.1 | MIT | `wayland-client` and `wayland-cursor`; the server is our own (`userland/wayland`) |
| [libxkbcommon](https://xkbcommon.org/) | 0.8.4 | MIT | Reads the keyboard map that the server sends |
| [pixman](https://pixman.org/) | 0.44.2 | MIT | Drawing with the processor, with SSE2 when it has it |

libxkbcommon is the last version with a ready parser, so nothing has to be installed for it.

```bash
export DELTA_ARCH=x86_64 PKG_CONFIG=$PWD/target/ports/wayland-x86_64/prefix/bin/pkg-config
tools/delta-cc $($PKG_CONFIG --cflags wayland-client) -o program program.c $($PKG_CONFIG --libs wayland-client)
```

- `tools/wayland-scanner.py` stands in for `wayland-scanner`: the same arguments, Python only.
- libffi has no closures (`ffi_closure_alloc` returns `NULL`): memory here is never writable and executable
  at once. Calls work.
- There are no keyboard maps by name (`xkb_keymap_new_from_names`) and no Compose file. Programs get the map
  from the server.
- `test/libs.c` becomes `target/ports/wayland-<arch>/libs`: a window that uses all four, and with `check`
  their tests (`LIBRARIES OK`). It is not on the disks of the system.
- `protocols/` has the XML files of the protocols that ports use (all with licenses like MIT).
