# Creating programs

From an empty folder to a window on the desktop, a program on the system disk and a package
(`.hspkg`) that anyone can install.

## For people

### 1. What a program is

A program is an ELF file for `x86` (`i686`) or `x86_64` that runs in Ring 3. It has no standard
library (`#![no_std]`); instead it uses:

- `userland/libdelta`: system calls, messages between programs (ports), files (`libdelta::fs`),
  shared memory (`Shm`), `println!` to the serial log.
- `userland/libdelta-ui`: windows (`client::Window`), drawing (`Canvas`), fonts, icons, the colors
  of the theme, English and Polish text (`i18n::tr`).

The kernel starts the program at `delta_main`, and its return value is the exit code.

Programs live in two places:

- **Built into the kernel** (Files, Settings, Disks...): the desktop starts them by name. Only
  programs that belong to the system go there.
- **Files on a disk**, usually a bundle `Name.hsapp/` with the program as `exec`. Files and the
  Terminal (`run /system/apps/Name.hsapp`) start them. This is the right place for new programs.

### 2. The example: `apps/hello-window`

```rust
#[unsafe(no_mangle)]
fn delta_main() -> usize {
    match run() { Ok(()) => 0, Err(code) => { println!("... error {code}"); 1 } }
}

fn run() -> Result<()> {
    let mut window = Window::open(tr("Hello Window", "Okno powitalne"), 360, 180)?;
    loop {
        draw(&mut window, clicks);
        match window.event(60_000) {          // waits at most a minute
            Some(Event::Key(KeyCode::Esc, _)) => return Ok(()),
            Some(Event::Click { .. }) => clicks += 1,
            _ => {}
        }
    }
}
```

`draw` takes `window.canvas()`, fills it with `BG`, writes text with `canvas.text(&font::TITLE,
x, y, text, color)` and shows the picture with `window.present()`. Look at
`apps/utilities/packages` for buttons, lists and messages, and at `apps/calculator` for a
complete small program.

Good habits, which the desktop's own programs follow:

- Every text in English and Polish: `tr("Close", "Zamknij")`.
- Colors from the theme (`BG`, `PANEL`, `TEXT`, `MUTED`, `ACCENT`), rounded panels
  (`canvas.rounded`), no pixel fonts; the window should look like the rest of the system.
- `Esc` closes dialogs; `F1` belongs to the program.
- A program that would lose something opens its window with `Window::asking`: the × then sends
  `Event::Key(KeyCode::CloseWindow, _)`, and the program asks before it ends (see `apps/terminal/src/ask.rs`).
- A program that plays something sets `window.media_keys = true` and gets
  `Event::Key(KeyCode::Media, code)` for play, stop, next and previous, also in the background
  (see `apps/player`).
- Show the keys at the bottom: `[Up, Down] Choose`.
- `icon.png` beside `exec` in the bundle is the icon in Start and in the dock: a square PNG with 64 × 64
  pixels or more (at most 1024) and a transparent background, not interlaced. Without it the program gets
  a tile with its first letter. This is for `/user/apps`; programs in `/system/apps` have a drawing in
  `libdelta-ui/src/icons.txt` and a line in `icons::program`.

### 3. Make your own

```bash
tools/new-app.sh NoteBox          # Rust with a window
tools/new-app.sh CounterC --c     # C, see porting-linux.md
```

The script copies the example to `apps/note-box`, adds it to the workspace (`Cargo.toml`) and to
`apps/disk-apps.txt`, so `./delta.sh build` builds it for both architectures and every disk image
gets `/system/apps/NoteBox.hsapp/exec`.

### 4. Try it

```bash
./delta.sh build
./delta.sh smoke
```

The smoke test does not open your program. To see it, start the system in QEMU with a window
(`./delta.sh run`, only by hand, never from an agent), open Files > System > apps and double-click
`NoteBox.hsapp`, or type `run /system/apps/NoteBox.hsapp` in the Terminal.

### 5. Give it to others: a package

A package carries programs, sound themes (`.stheme`) and fonts (`.ttf`). Files may only go to
`/user/apps/`, `/user/sounds/` and `/user/Fonts/`, so a package never changes the system. It has at
most 64 files, and a path at most 64 bytes.

```text
# manifest.txt
name=note-box
version=1.0.0
author=You
arch=x86_64
description=Keeps short notes in a box
permissions=files
```

```bash
./delta.sh pack NoteBox.hspkg manifest.txt \
  target/x86_64-unknown-none/release/note-box=/user/apps/NoteBox.hsapp/exec
python3 tools/hspkg.py verify NoteBox.hspkg
```

Copy the `.hspkg` to the computer (USB stick, `./delta.sh put`) and double-click it in Files. The
Packages program shows the files and permissions, checks every SHA-256 digest and installs. It also
removes installed packages (Start > Utilities > Packages, or Settings > General > Packages). Use
`arch=any` only when the package has no programs; programs are built for one architecture, so make
one package per architecture.

**Signed packages.** If your computer has a private key (`python3 tools/sign.py keygen "Ann"`, see
[drivers.md](drivers.md), 3b), `pack` signs the package. Packages shows who signed it. Without a known
signature a program for `/user/apps` still installs, after a second click; a package that changes
`/system` needs the password of an administrator, and a driver does not install at all. In the terminal:

```bash
hspkg check NoteBox.hspkg
```

```bash
hspkg install NoteBox.hspkg --unsigned
```

Systems for programs made for Linux are no packages: `lin-compat install` takes an archive of their
files.

## For AI agents

**Goal:** a new program `<Name>` (package `<name>`, kebab case) on the system disk of both
architectures.

1. Read `AGENTS.md`, `docs/guides/README.md` and this file. Do not touch sibling repositories.
2. Run `tools/new-app.sh <Name>` (add `--c` for C). Do not create the files by hand.
3. Write the program in `apps/<name>/src/main.rs`. Copy patterns from `apps/hello-window`,
   `apps/utilities/packages` (buttons, lists) or `apps/calculator`. Rules:
   - `#![no_std]`, `#![no_main]`, entry `#[unsafe(no_mangle)] fn delta_main() -> usize`.
   - No `alloc`; use fixed arrays, `libdelta_ui::Text<N>` and `Shm` for large data.
   - All user-visible text through `tr(english, polish)`.
   - No `unsafe` unless needed; each block gets `// SAFETY:`.
   - No floating point (the targets are soft-float and the kernel does not save FPU state).
4. Do not add the program to `userland/desktop` (built-in programs) unless the user asks.
5. Update `folder_structure.txt` (one line under `apps/`). Raise `PATCH` in `Cargo.toml` and
   `tools/deltafs/Cargo.toml`.
6. Check: `cargo fmt --all`, then `tools/agent-check.sh --full`. It must end with
   `All checks passed.`
7. Optional package: write a manifest (see above) and run `./delta.sh pack` into `target/`, never
   into the repository.

**Forbidden:** `./delta.sh run`; committing images, packages or files from `target/`; paths in a
package outside `/user/apps/`, `/user/sounds/`, `/user/Fonts/`, `/user/tray/` (or `/system/tray/`).

**Tray applets:** Any program or background daemon can register a system-tray icon and popup menu
in the top bar via `libdelta_ui::client::TrayIcon` (`MSG_DESKTOP_TRAY_SET` / `POLL` / `REMOVE`).
ELFs placed in `/system/tray/` or `/user/tray/` are started automatically by `svc.desktop` on login
and receive `TrayEvent::SessionEnd` on logout. Use `order >= 100` for third-party applets
(built-in applets use `10..=60`).

**Notifications:** `client::notify(title, body)` shows a card, which also stays in the panel under the
bell. `client::notify_ask` adds up to two buttons; keep a `TrayIcon` (it need not be visible) and wait
for `TrayEvent::Notice(<button>)`. The question vanishes when the program ends.

**Rights of an administrator:** a program cannot take them for itself. It starts
`/system/bin/sudo <command> [arguments]`; Guardian then shows the whole command in its own window,
asks for the password and starts exactly this command. Never ask for a password in a window of your
own. Exit code `1` means that it was not allowed. Programs of accounts cannot offer services whose
name starts with `svc.`: use another prefix, or a private service.

**The network** can be blocked for each program (Settings → Guardian). Then making a socket fails with
`EACCES`, and it takes as long as the person needs if they are asked first. Say so in your window
("The firewall blocks this program") and go on without the network; do not try again and again.

**Done when:** `./delta.sh ci` passes and the image built by `./delta.sh build` contains
`/system/apps/<Name>.hsapp/exec` (`apps/disk-apps.txt` has the line that puts it there).
