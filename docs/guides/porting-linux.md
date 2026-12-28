# Porting programs from Linux

`userland/libdelta-posix` is a small C library over the Delta Kernel: enough of POSIX for command
line programs. This guide builds a C program with it and lists what is still missing.

## For people

### 1. How a C program is built

There is no separate compiler driver yet. A C program is a small Rust crate whose `build.rs`
compiles the C files with clang:

```text
apps/hello-c/
├── Cargo.toml     depends on libdelta-posix
├── build.rs       build_support::compile_c(&["hello.c"])
├── hello.c        an ordinary int main(int argc, char **argv)
└── src/main.rs    #![no_std] #![no_main] extern crate libdelta_posix;
```

`compile_c` (in `userland/build_support.rs`) compiles the given files and the C parts of the
library (`userland/libdelta-posix/src/c/*.c`) with
`-ffreestanding -nostdlibinc -fPIE -mgeneral-regs-only -I userland/libdelta-posix/include`, for
`x86_64-unknown-none-elf` or `i686-unknown-none-elf`, and links the objects into the program.
`DELTA_CC` chooses another clang.

`libdelta-posix` starts `main` with `argc`, `argv` and `envp` taken from the start page of the
program, sets up `stdin`, `stdout`, `stderr` and the current folder, and calls `exit` with the
result.

### 1b. Outside Cargo: `tools/delta-cc`

Makefiles and configure scripts call `cc`. Give them `tools/delta-cc` instead:

```bash
tools/delta-cc -O2 -o target/hello ports/cc-hello/hello.c            # x86_64
DELTA_ARCH=x86 tools/delta-cc -O2 -o target/hello32 ports/cc-hello/hello.c
make CC="$PWD/tools/delta-cc" AR="$(rustc --print sysroot)/lib/rustlib/*/bin/llvm-ar"
```

It compiles like `cc` (`-c`, `-S`, `-E`) and links a static program with `libc.a` from
`tools/delta-sysroot.sh` (the Rust and C parts of `libdelta-posix`), which it builds on first use
into `target/delta-sysroot/<arch>/`. `-lm`, `-lpthread`, `-lrt`, `-lcrypt`, `-lutil` and `-ldl` find
empty libraries. `ports/cc-hello` is built this way by `./delta.sh build` and runs in the smoke
test. Ports of larger programs keep their recipe and patches in `ports/<name>/` and their sources
in `target/ports/`.

### 2. Start

```bash
tools/new-app.sh WordCount --c
```

Then put the sources of the program into `apps/word-count/` and list every `.c` file in
`build.rs`. Build with `./delta.sh build` and run it in the Terminal:
`run /system/apps/WordCount.hsapp some arguments`.

### 3. What works

| Area | Functions |
|------|-----------|
| Memory | `malloc`, `calloc`, `realloc`, `free` |
| Text | `string.h`, `ctype.h`, `strto*`, `qsort`, `rand`, `printf` family, `FILE` streams with buffers (`setvbuf`; since 0.7.173 text for files and pipes waits until `fflush`, `fclose` or `exit`, as on Linux), `open_memstream` |
| Files | `open`, `read`, `write`, `lseek`, `close`, `dup`, `dup2`, `fcntl`, `pipe`, `pipe2` (64 KiB, up to 4096 bytes in one piece), `unlink`, `mkdir`, `rmdir`, `rename`, `stat`, `fstat`, `access`, `opendir`/`readdir` |
| Folders | `chdir`, `getcwd`, relative paths |
| Programs | `fork`, `vfork` (a full copy), `execve`, `execv`, `execvp`, `execl`, `execlp`, `execle`, `posix_spawn`, `posix_spawnp` (with file actions), `waitpid`, `wait`, `getpid`, `exit`, `_exit`, `abort` |
| Files of other programs | Open files, pipes and sockets reach programs started with `fork`, `exec*` and `posix_spawn` (0.7.141), with a common place in the file, so `(echo a; cat b) > c` and `2>&1` work in a shell. |
| Devices | `/dev/null` (0.7.142), `/dev/urandom`, `/dev/random` |
| Environment | `getenv`, `setenv`, `unsetenv`, `putenv`, `environ` |
| Time | `time`, `clock_gettime`, `gettimeofday`, `sleep`, `usleep`, `nanosleep`, `gmtime`, `localtime`, `mktime`, `strftime` |
| Signals | `signal`, `sigaction` (`SA_RESTART`, `SA_RESETHAND`, `SA_NODEFER`, `sa_mask`), `sigprocmask`, `pthread_sigmask`, `sigsuspend`, `pause`, `raise`, `kill`, `killpg` between programs; default actions end, stop or ignore as on Linux; `SIGCHLD` when a child ends or stops |
| Process groups and jobs | `setpgid`, `getpgid`, `getpgrp`, `setsid` (no separate sessions), `tcsetpgrp`, `waitpid` with `WUNTRACED`, `WIFSIGNALED`, `WIFSTOPPED`; Ctrl+C, Ctrl+Z and Ctrl+\\ in the Terminal send `SIGINT`, `SIGTSTP`, `SIGQUIT` to the foreground group |
| Network (`svc.net`, IPv4) | `socket` (`AF_INET`: `SOCK_STREAM`, `SOCK_DGRAM`, `SOCK_DGRAM` + `IPPROTO_ICMP` for ping), `bind`, `connect` (also non-blocking: `EINPROGRESS`, then `poll` for `POLLOUT` and `getsockopt(SO_ERROR)`), `listen`, `accept`, `accept4`, `send`/`recv`, `sendto`/`recvfrom`, `sendmsg`/`recvmsg`, `read`/`write`/`close` on sockets, `shutdown`, `getsockname`, `getpeername`, `SOCK_NONBLOCK`, `fcntl(F_SETFL, O_NONBLOCK)`, `MSG_DONTWAIT`, `MSG_PEEK`, `poll` and `select` (sockets wait in the server; files, pipes and the terminal count as ready), `getaddrinfo`/`freeaddrinfo`/`gai_strerror`, `getnameinfo` (numbers), `gethostbyname`, `getservbyname`, `inet_addr`, `inet_aton`, `inet_ntoa`, `inet_pton`, `inet_ntop`. Sockets survive `fork`, `exec` and `posix_spawn`. `apps/net-test/net-test.c` shows them |
| Unix sockets (0.7.146) | `AF_UNIX` with `SOCK_STREAM`: `socket`, `socketpair`, `bind` (makes an empty file; remove it with `unlink`), names that start with 0, `listen` (up to 8 waiting), `accept`, `connect`, `sendmsg`/`recvmsg` with `SCM_RIGHTS` (up to 28 descriptors in a message), `SO_PEERCRED`, `shutdown`, `O_NONBLOCK`. Only programs of one account see each other. `poll` and `select` really wait for pipes and these sockets; `readv`, `writev`. |
| Shared memory (0.7.147) | `memfd_create` (with `F_ADD_SEALS`), `shm_open`, `ftruncate`, `posix_fallocate`, `mmap(MAP_SHARED)` and `mremap`: really the same memory in all programs, also after `fork` and for `MAP_ANONYMOUS`; at most 128 MiB each. The map of a file is a copy that `msync` and `munmap` write back. Shared maps are always readable and writable. |
| Waiting (0.7.147) | `epoll` (also `EPOLLET` and `EPOLLONESHOT`; at most 8 lists in a program, and a program started with `exec` does not get them), `eventfd`, `timerfd` (whole milliseconds). Pipes, Unix sockets, `eventfd` and `timerfd` wait in one request for up to 18 of them; more of them, or a mix with network sockets, the terminal or a list inside a list, is looked at every 10 ms. A program can have 512 descriptors, all of them open files if it wants (0.7.205). |
| Changes of files (0.7.183) | `inotify`, also on network drives and for opened and read files (0.7.185). `IN_ATTRIB` never comes, and changes by other computers on a network drive are not heard of. 512 events wait for all programs together, then `IN_Q_OVERFLOW`. |
| System V (0.7.183) | `shmget` and, since 0.7.184, `semget` and `msgget` with all their calls. 64 pieces of memory, 32 sets of 64 semaphores (13 steps in one `semop`), 16 queues of 16 KiB. They belong to an account, whatever the mode says. |
| Pseudoterminals (0.7.152) | `<pty.h>`: `openpty`, `login_tty`, `forkpty`, with `TIOCSWINSZ`, `SIGWINCH`, `SIGHUP`, line editing and raw mode. The slave becomes a terminal only with `login_tty` or `forkpty`; before that it is a plain socket. It has no name (`/dev/pts`, `ptsname`, `posix_openpt` do not exist), and the settings given to `openpty` are ignored. |
| Wayland (0.7.148) | A server at `$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY`, both set for every program in C; it starts with the first `connect`. `wl_compositor`, `wl_shm`, `wl_seat` (keyboard and pointer), `wl_output`, `xdg_wm_base`, `zxdg_decoration_manager_v1` (title bars are ours). `ports/wayland/build.sh <arch>` builds `libwayland-client`, `libwayland-cursor`, `libxkbcommon`, `pixman` and `libffi` (0.7.150) with a `pkg-config` for them; `apps/wayland-test` shows the protocol without libraries. Since 0.7.156 also `xdg_popup`, the clipboard (`wl_data_device_manager`, text only, the one of the desktop), `zwp_primary_selection_device_manager_v1`, pointers of programs (`wl_pointer.set_cursor` up to 64x64, `wp_cursor_shape_manager_v1`), and `move` and `resize` of windows. Since 0.7.190 `wl_subcompositor`. Not there yet: buffer scales, dragging between programs, minimizing from the program. |
| X11 (0.7.155) | `DISPLAY=:0` is set for every program in C, and Xwayland starts with the first connection. `ports/x11/build.sh <arch>` builds `libX11`, `libxcb`, `libXext`, `libXrender`, `libXi`, `libXt`, `libXaw` and others with files for `pkg-config`. Each window of the program is a window of the desktop. Since 0.7.156 also menus (override-redirect), the clipboard (text), steps of the size, and the font `-hollowstar-mono-medium-r-normal--17-*-iso10646-1` with Polish letters in `/system/share/fonts/X11/misc`; settings of programs go to `/system/share/X11/app-defaults`. Since 0.7.157 `ports/x11` also builds FreeType, expat, fontconfig and `libXft` (`pkg-config` knows them): the family `Hollow Star Mono` (also `monospace`) and TrueType files in `Fonts` of the account, set in `/system/share/fontconfig/fonts.conf`. Not there yet: 3D (GLX), pictures in the clipboard. The pointer is known only above windows of X11. |
| Paths of Linux (0.7.155) | `/tmp` is a private folder of the account, emptied at its first login after a start (0.7.156); `/bin/sh` and `/bin/bash` are `/system/bin/bash`. With the name `sh` Bash does not read its settings, so it has no commands of BusyBox (`ls`); `system` and `popen` have them. |
| Commands (0.7.153) | `system`, `popen` and `pclose` run `/system/bin/bash -c`. `wait3`, `wait4` (the usage is zero), `scandir`, `strptime`, `strftime`, `fsync`, `/dev/zero`, `/dev/tty`. |
| Terminal | `isatty`, `tcgetattr`/`tcsetattr` (`ICANON`, `ECHO`, `ISIG`, `ICRNL` work in the Terminal window), `ioctl(TIOCGWINSZ)` (window size), `tcgetpgrp`/`tcsetpgrp`, VT100 keys (arrows, Home, End, Delete) and since 0.7.153 `TERM=xterm-256color`: 256 colors, second screen, scroll regions, line drawing, bracketed paste. Since 0.7.154 also mouse reports (`?1000`, `?1002`, `?1003`, `?1006`). |
| `/proc` (0.7.154) | Laid out as on Linux: `/proc/<pid>/stat`, `statm`, `status`, `cmdline`, `comm`, `environ`, `/proc/self`, and `stat`, `cpuinfo`, `meminfo`, `loadavg`, `uptime`, `sys/kernel/*`. Missing: `fd`, `maps`, `io`, other threads than the first in `task`, `exe` (except `readlink("/proc/self/exe")`), `net`. Folders have the user number of the program as `st_uid`. |
| `scanf`, `<search.h>`, `wcwidth` (0.7.154) | `fscanf` puts back one character, as the standard allows. |
| UTF-8: `mbrtowc`, `wcstombs`, `fgetwc`, `iswalpha`, `towupper` ... (0.7.154) | Text is UTF-8 in every locale (`MB_CUR_MAX` is 4); `setlocale(LC_ALL, "")` gives `C.UTF-8`. Case of Latin, Greek and Cyrillic letters only. |

`posix_spawnp` looks in `PATH`, by default `/system/apps:/system/bin:/user/apps`, and also tries
`<name>.hsapp`.

### 4. What is missing, and what to do instead

| Missing | Do this |
|---------|---------|
| IPv6, `SOCK_RAW`, `SOCK_DGRAM` and `SOCK_SEQPACKET` of `AF_UNIX`, socket options | `AF_INET6` fails with `EAFNOSUPPORT`, the two kinds of `AF_UNIX` with `EPROTONOSUPPORT`, `SOCK_RAW` with `EPERM` (ping programs then use `SOCK_DGRAM` + `IPPROTO_ICMP`); `setsockopt` is accepted and ignored. |
| Reverse DNS (`gethostbyaddr`, names in `getnameinfo`) | Returns no name; show the numbers. |
| `siginfo_t`, `SA_SIGINFO`, `ITIMER_VIRTUAL`/`ITIMER_PROF` | Not available yet (`alarm` and `setitimer(ITIMER_REAL)` work). |
| `waitpid` for one group (`0`, `-group`) | Waits for any child. |
| Whole disks (`/dev/sda`) | Programs in C cannot open them, so `dd` copies only files. |
| Users and permissions | `getuid` and friends return 0. |

### 4b. Example: BusyBox

`ports/busybox/build.sh x86_64 --pack` downloads BusyBox 1.37.0 (checked by SHA-256), turns on
the applets in `ports/busybox/applets.txt` and builds `target/ports/BusyBox-x86_64.hspkg`, which
installs `/system/bin/busybox`. Every disk of the system has it, and Bash runs its applets as
commands (`ls`, `grep`, ...); `busybox sh` is ash. The applets `ps`,
`top`, `free` and `df` are off: `apps/utilities/systools` has its own.

### 4b1. C++ programs: `tools/delta-cxx`

`tools/delta-cxx` is the `c++` of the system. `tools/delta-cxx-sysroot.sh <arch>` builds its
library once: libc++ (containers, streams, threads, `std::filesystem`), libc++abi and libunwind of
LLVM 18.1.3, from a sparse clone with `libcxx`, `libcxxabi` and `libunwind` in
`~/hollow-star-lab/llvm-libcxx` (`DELTA_LLVM_CXX`). Programs are built with `-fno-exceptions
-fno-rtti` unless they pass `-fexceptions -frtti`; with them, `throw`, `try`/`catch`,
`dynamic_cast` and `typeid` work (the program keeps its unwinding tables through
`userland/user-eh.ld`). `thread_local` works in C and C++ through `-femulated-tls`, because the
kernel has no thread pointer for programs. `std::filesystem` works for the current folder and
absolute paths; folders have no descriptors, so `openat` and friends take `AT_FDCWD` or an
absolute path only. `ports/cxx-test` checks all of this in the smoke test (`C++ OK`).

### 4b2. Example: SDL 2 (a library for games)

`ports/sdl2/build.sh x86_64` downloads SDL 2.32.10 and builds `libSDL2.a` with drivers for this
system (desktop windows, keys with key-up events, mouse and pointer lock, sound, threads) and the
test program `/system/apps/SdlTest.hsapp`. A game links it with
`$(target/ports/sdl2-x86_64/prefix/bin/sdl2-config --cflags --libs)`. It draws with
`SDL_Renderer`, a window surface, or OpenGL ES 1.1 or, with shaders, 2.0 (`SDL_GL_CreateContext`). See
`ports/sdl2/README.md`. `ports/neverball` is a whole game made this way, with its libraries and with
more than 1000 data files in one.

OpenCL 1.2 programs link with `-lOpenCL` and include `<CL/cl.h>`. Kernels run on all processors, and in
Hollow Star VM on the graphics processor of the Mac. There are no images, no `double`, and no `printf`
or `#include` in kernels; `clBuildProgram` says so in its log. `ports/sdl2/test/compute.c` is an example.

### 4b3. Example: a Wayland program

`ports/wayland/build.sh x86_64` builds the libraries. `target/ports/wayland-x86_64/prefix/bin/pkg-config`
answers for them (`PKG_CONFIG=` for `configure` and `make`), and `tools/wayland-scanner.py` makes the C files
of a protocol with the arguments of `wayland-scanner`. `ports/wayland/test/libs.c` is a whole example, and
`ports/wayland/README.md` says what the libraries cannot do here.

`ports/sdl2/build.sh x86_64 --wayland` builds SDL 2 with its own Wayland driver, the one that Linux uses.
Take the usual build for games: it has 3D and talks to the desktop directly.

`ports/havoc/build.sh x86_64` builds the terminal havoc, an ordinary Wayland program: its sources are
as on Linux except for the shell and `TERMCAP` (`ports/havoc/havoc.patch`).

### 4b4. Example: an X11 program

`ports/x11/build.sh x86_64` builds the libraries; with
`PKG_CONFIG_LIBDIR=<prefix>/lib/pkgconfig:<prefix>/share/pkgconfig`, where the prefix is
`target/ports/x11-x86_64/prefix`, `pkg-config --static` answers for them. The function `package` in that script shows `configure` for `xeyes`, `xclock` and `xterm`, and the end of the script how they become `.hspkg` packages.
A program that opens a pseudoterminal needs a small change like `ports/x11/xterm-login_tty.patch`, because
terminals have no names here.

### 4b5. Example: htop (a program with ncurses)

`ports/ncurses/build.sh x86_64` builds ncurses 6.6 into `target/ports/ncurses-x86_64/prefix`: compile
with `-I<prefix>/include -I<prefix>/include/ncursesw` and link with `-L<prefix>/lib -lncursesw`. It
needs no terminfo files, because `xterm-256color`, `xterm`, `linux` and `vt100` are in the library
(add others to `TERMINALS` in the script).

`ports/htop/build.sh x86_64` uses it. htop is configured for Linux and reads our `/proc`; two headers
in `ports/htop/include` stand for those of Linux and answer `ENOSYS`. The sources are not changed.
`openat` and relatives are off (`ac_cv_func_openat=no`), because folders have no descriptors here.

### 4c. Example: Bash (a program with `configure`)

`ports/bash/build.sh x86_64 --pack` shows how to port a program that uses autoconf: run
`./configure --host=x86_64-pc-elf` (or `i686-pc-elf`) with `CC=tools/delta-cc`, `RANLIB=true`
and `CC_FOR_BUILD=clang` for helper programs that run on the Mac. Checks that need to run a
program cannot work when cross-compiling; give their answers as `bash_cv_...=` or `ac_cv_...=`
variables before `configure`. Small source changes go into a `.patch` in `ports/<name>/`.
Bash is the shell of every Terminal window (`/system/bin/bash`), with readline (arrows, history,
Tab) and `/system/etc/bash.bashrc`, which sets `PATH=/system/bin:/user/bin` and makes the
BusyBox applets commands. The kernel console `star>` is on the serial port, and
in the Terminal as the command `star`, for the head administrator only.

`./delta.sh` puts Bash and BusyBox (`SYSTEM_PORTS`) on every disk it makes, and builds them again
when their recipe or the C library changed. More ports go on the disks with
`PORTS="<name> ..." ./delta.sh usb`. A program for the command line belongs in `/system/bin`
(its settings in `/system/etc`): that is where `.hspkg` packages may install it.

### 5. Typical errors

- **`unknown type name` / missing header:** the header is not in `libdelta-posix/include`. Add the
  declaration there (and the function in `src/c/` or in Rust), or remove the use.
- **`undefined symbol` at link time:** a function is declared but not written. `grep -rn name
  userland/libdelta-posix` shows whether it exists.
- **The program prints nothing:** it may have crashed; the serial log (`target/qemu-smoke-*.log`)
  shows `CPU exception` with the address.
- **Large static arrays:** fine, but the stack is small; move big local arrays to `static` or
  `malloc`.

## For AI agents

**Goal:** a C program `<Name>` from existing sources, running in QEMU on both architectures.

1. Read `AGENTS.md` and this file. Check the license of the sources. The C library (`libc.a`) is
   LGPL-2.1-or-later, so a ported program may have any free license, GPL-2.0-only (BusyBox)
   included, and keeps its own license and notices. Its sources and patches never go into the
   system crates; they stay a port (recipe in `ports/<name>/`, sources in `target/ports/`).
   Large third-party sources (more than a few files) are not committed: download them into
   `target/ports/<name>/` and commit only a recipe (`ports/<name>/build.sh`) and patches.
2. `tools/new-app.sh <Name> --c`. List all `.c` files in `apps/<name>/build.rs`.
3. Build x86_64 first:
   `RUSTC_BOOTSTRAP=1 cargo build --release --target x86_64-unknown-none -Z build-std=core -Z build-std-features=compiler-builtins-mem -p <name>`.
   Fix errors in this order: missing headers, missing functions (add them to `libdelta-posix` only
   if they are general; with a host test when written in Rust), then program changes (replace
   floating point with integers).
4. Then build both architectures with `./delta.sh build`.
5. Prove it runs: add a line to the smoke test only for programs that print a stable result
   (`delta.sh`, look for `PosixTest`). Otherwise test by hand in QEMU through the user.
6. `cargo fmt --all`, update `folder_structure.txt` and `docs/architecture.md` (if
   `libdelta-posix` grew), raise `PATCH`, then `tools/agent-check.sh --full`.

**Forbidden:** `#include` of host headers (`/usr/include`), linking host
libraries, committing downloaded sources.

**Done when:** `./delta.sh ci` passes and the program gives the same output as on Linux for the
same input.
