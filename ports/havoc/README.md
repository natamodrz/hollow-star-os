# havoc for Hollow Star OS

[havoc](https://github.com/ii8/havoc) is a small terminal for Wayland (public domain or MIT). It is the first
ordinary program from Linux here: no code for Hollow Star OS, only another shell and `TERMCAP`.

```bash
ports/havoc/build.sh x86_64          # or x86; --pack also makes target/ports/Havoc-<arch>.hspkg
```

The program goes to `/user/apps/Havoc.hsapp`. It is not on the disks of the system: install the package.

- It runs `/system/bin/bash`, or the command in its arguments, in a pseudoterminal (`userland/pty`).
- Settings are read from `$HOME/.config/havoc/havoc.cfg`; `havoc.cfg` in the sources is an example.
- The font is the one inside havoc. `path=` in `[font]` takes a TrueType file.
- The middle button pastes the selected text. Copying with keys needs lines in the settings, as on Linux:
  `[bind]`, `C-S-c=copy`, `C-S-v=paste`. That clipboard is the one of the desktop.
