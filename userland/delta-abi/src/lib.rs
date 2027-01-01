#![cfg_attr(not(test), no_std)]

//! Shared Delta Kernel <-> Ring-3 Userspace ABI definitions.
//!
//! Kept binary-compatible with `hollow-star-os-deck/userland/delta-abi/src/lib.rs`
//! so both native x86/x86_64 `.hsapp` binaries and ARM64 (`EM_AARCH64`) binaries
//! running inside `compat-arm64` share identical syscall IDs, service names,
//! 128-byte `IpcMessage`, `Shm` semantics, and packet structs.

pub mod dns;
pub mod gpu;
pub mod hid;
mod layout;
pub mod power;
pub mod scancode;
pub mod sd;

/// Service name registered by the userspace serial/UART server (`drv-serial`).
pub const SVC_UART: &str = "svc.uart";
/// Service name registered by the userspace block storage driver (`drv-sd` / `drv-ata` / `drv-ahci`).
pub const SVC_SD: &str = "svc.sd";
/// Generic block service alias for PC storage servers (`svc.blk`).
pub const SVC_BLK: &str = "svc.blk";
/// Service name registered by the userspace VFS server (`vfsd`).
pub const SVC_VFS: &str = "svc.vfs";
/// Service name registered by the userspace Framebuffer display server (`drv-fb`).
pub const SVC_FB: &str = "svc.fb";
/// Service name registered by the userspace Real-Time audio server (`drv-audio`).
pub const SVC_AUDIO: &str = "svc.audio";
/// Service name registered by the userspace keyboard/input server (`drv-ps2` / `drv-kbd`).
pub const SVC_KBD: &str = "svc.kbd";
/// Service name registered by the modular Ring-3 Desktop Window Compositor (`compositor`).
pub const SVC_DESKTOP: &str = "svc.desktop";
/// Service name registered by the UPS / battery fuel-gauge server (`drv-power`).
pub const SVC_POWER: &str = "svc.power";
/// Link to the computer that runs this virtual machine (`drv-host`, Standard edition).
pub const SVC_HOST: &str = "svc.host";
/// Service name registered by the VideoCore IV GPU server (`drv-v3d`).
pub const SVC_GPU: &str = "svc.gpu";
/// Date and time (Standard edition).
pub const SVC_CLOCK: &str = "svc.clock";
/// Sounds of the desktop (Standard edition).
pub const SVC_SOUNDS: &str = "svc.sounds";

/// IPC message tag asking `drv-uart` / `drv-serial` to write payload bytes.
pub const MSG_UART_WRITE: u64 = 1;
/// IPC reply tag acknowledging bytes written by the serial driver.
pub const MSG_UART_ACK: u64 = 2;
/// IPC tag asking the serial driver to read available input byte(s) without blocking.
pub const MSG_UART_READ: u64 = 3;
/// `flags` value for [`MSG_UART_READ`]: answer only when there is input (Standard edition; Deck
/// ignores it and answers at once).
pub const UART_READ_WAIT: u32 = 1;
/// IPC tag asking `drv-serial` for its last output (Standard edition): `data[0..8]` is the offset
/// as `u64`. The answer has up to [`IPC_MAX_DATA`] bytes, none at the end.
pub const MSG_UART_LOG: u64 = 4;
/// IPC tag asking a terminal for its size (Standard edition). The answer has
/// [`UART_ANSWER_EDITED`] in `flags` and `data[0..4]` = columns and rows as `u16`; a service
/// without this answers with empty `flags`.
pub const MSG_UART_SIZE: u64 = 5;
/// IPC tag that sets (`flags` = 1, `data[0..8]` = group as `i64`) or asks for (`flags` = 0) the
/// process group in the foreground of a terminal, which gets the signals of Ctrl+C and Ctrl+Z
/// (`tcsetpgrp`, Standard edition). The answer carries the group in `data[0..8]` and
/// [`UART_ANSWER_EDITED`] in `flags`.
pub const MSG_UART_FOREGROUND: u64 = 6;
/// IPC tag (Standard edition): the terminal settings of a program changed (`tcsetattr`).
/// `flags` as for [`MSG_UART_READ`] without [`UART_READ_WAIT`]; nothing is read. The terminal
/// learns at once whether Ctrl+C makes a signal (`ISIG`), not only at the next read: BusyBox ash
/// turns `ISIG` off while it edits a line and on again before it runs the command.
pub const MSG_UART_MODE: u64 = 7;
/// `flags` value for [`MSG_UART_READ`]: the terminal edits a whole line (Backspace, Ctrl+U, Ctrl+W)
/// and answers when it ends (Enter) or at Ctrl+D (`ICANON`, Standard edition).
pub const UART_READ_LINE: u32 = 2;
/// `flags` value for [`MSG_UART_READ`]: the terminal shows the typed characters (`ECHO`).
pub const UART_READ_ECHO: u32 = 4;
/// `flags` value for [`MSG_UART_READ`]: the reader understands keys as escape sequences (an arrow
/// up is `ESC [ A`). Without it they are left out, for the built-in shell.
pub const UART_READ_KEYS: u32 = 8;
/// `flags` value for [`MSG_UART_READ`]: Ctrl+C, Ctrl+Z and Ctrl+\ are characters, not signals
/// (`ISIG` off).
pub const UART_READ_NO_SIGNALS: u32 = 16;
/// `flags` value for [`MSG_UART_READ`]: a new line in the output only goes down (`OPOST` or `ONLCR`
/// off). Only pseudoterminals look at it.
pub const UART_READ_RAW_OUTPUT: u32 = 32;
/// `flags` of an answer to [`MSG_UART_READ`]: the terminal did what `UART_READ_LINE` and
/// `UART_READ_ECHO` asked. Services that do not know them answer without it.
pub const UART_ANSWER_EDITED: u32 = 1;
/// `flags` of an answer to [`MSG_UART_READ`]: the input ended (Ctrl+D on an empty line).
pub const UART_ANSWER_END: u32 = 2;
/// `flags` of an answer to [`MSG_UART_READ`]: a signal stopped the read (`EINTR`).
pub const UART_ANSWER_INTERRUPTED: u32 = 4;

/// Kernel-injected IRQ forwarding notification delivered to a bound driver port.
pub const MSG_IRQ_NOTIFY: u64 = 0x100;

/// Block driver IPC opcodes (`svc.sd` / `svc.blk`).
pub const MSG_SD_INFO: u64 = 0x200;
pub const MSG_SD_READ: u64 = 0x201;
pub const MSG_SD_WRITE: u64 = 0x202;
/// Writes cached data to the disk itself (Standard edition).
pub const MSG_SD_FLUSH: u64 = 0x203;
/// Opens the drive whose number is in `status` (Standard only).
pub const MSG_SD_EJECT: u64 = 0x280;
pub const MSG_SD_ACK: u64 = 0x2FF;

/// VFS server IPC opcodes (`svc.vfs`).
pub const MSG_VFS_READ_FILE: u64 = 0x301;
pub const MSG_VFS_WRITE_FILE: u64 = 0x302;
pub const MSG_VFS_READDIR: u64 = 0x303;
/// The reply has `size` and `is_dir`, and for `/proc/<pid>` the user number of the program in
/// `offset`. Of a file of 4 GiB or more `size` is `u32::MAX`; the Standard edition has the size of
/// all files in `shm_id` too.
pub const MSG_VFS_STAT: u64 = 0x304;
pub const MSG_VFS_MKDIR: u64 = 0x305;
pub const MSG_VFS_REMOVE: u64 = 0x306;
pub const MSG_VFS_STATFS: u64 = 0x307;
pub const MSG_VFS_EXPAND_USER: u64 = 0x308;
/// `/user` growth query. Reply: `offset` = SD card size in sectors, `shm_id` = end LBA
/// (exclusive) of the `/user` partition (`0` if not mounted).
pub const MSG_VFS_USER_GROW_INFO: u64 = 0x309;
/// Whole-card layout for diagnostics: request is a [`VfsPacket`], reply an [`SdLayoutPacket`].
pub const MSG_VFS_SD_LAYOUT: u64 = 0x30A;
/// Renames or moves `path` inside its partition. The new path is in the `Shm` (`size` bytes).
/// Standard edition.
pub const MSG_VFS_RENAME: u64 = 0x380;
/// Saves everything and lets go of the removable disk with `path`, so that it can be unplugged, or
/// unmounts a disc and opens its CD/DVD drive. Passing `/dev/cd` (or `/dev/cd/<n>`) opens the tray
/// of the first (or n-th) CD/DVD drive even when no disc is in it. Standard edition.
pub const MSG_VFS_EJECT: u64 = 0x381;
/// Creates or replaces the file `path` with `offset` bytes, filled later with
/// [`MSG_VFS_WRITE_AT`]. Standard edition.
pub const MSG_VFS_CREATE: u64 = 0x382;
/// Writes the `Shm` (`size` bytes) inside the file `path` from byte `offset` on, a multiple of
/// 64 KiB. The file keeps its size. Standard edition.
pub const MSG_VFS_WRITE_AT: u64 = 0x383;
/// Writes the `Shm` (`size` bytes) into the file `path` from any byte `offset` on, which is at most
/// the size of the file. The file grows if the data ends behind it, and may take more room than it
/// needs until [`MSG_VFS_SHORTEN`], which also makes sure that a removable disk has everything.
/// `EOPNOTSUPP` from servers of network drives that cannot do it. Standard edition.
pub const MSG_VFS_MODIFY: u64 = 0x38D;
/// Cuts the file `path` off behind `offset` bytes. A shorter one keeps its size. Standard edition.
pub const MSG_VFS_SHORTEN: u64 = 0x38E;
/// Makes an empty file system on the partition `path` (not `/system`, `/user` or `/boot`):
/// `offset` is `PARTITION_FAT32` (`0x0C`) or `PARTITION_DELTAFS` (`0xDF`). With
/// [`FORMAT_MBR`] or [`FORMAT_GPT`] added, the whole removable disk of the partition gets a new
/// table with one partition. `path` may also be `/dev/<server>/<number>`, a removable disk of a
/// driver without a partition that can be read; the `Shm` may have a name (`size` bytes).
/// Standard edition.
pub const MSG_VFS_FORMAT: u64 = 0x384;
/// See [`MSG_VFS_FORMAT`].
pub const FORMAT_MBR: u64 = 1 << 8;
/// See [`MSG_VFS_FORMAT`].
pub const FORMAT_GPT: u64 = 2 << 8;
/// Logs in to the account `path` with the password in the `Shm` (`size` bytes, none without a
/// password). Then `/user` is the folder of the account. `EACCES` for a wrong password. With an
/// empty `path`, `offset` is one of `LOGIN_*`. Standard edition.
pub const MSG_VFS_LOGIN: u64 = 0x385;
/// Logs out.
pub const LOGIN_OUT: u64 = 0;
/// Nobody uses the computer until the next login, but the account stays logged in with its
/// programs. Logging in to it goes back to them.
pub const LOGIN_LOCK: u64 = 1;
/// Logs out all accounts.
pub const LOGIN_ALL_OUT: u64 = 2;
/// Only checks the password of the account `path`, for programs of the system. Nobody is logged in.
pub const LOGIN_CHECK: u64 = 3;
/// Changes the account `path` for the account that is logged in: `offset` has the change in its
/// low byte (1 add, 2 remove, 3 password, 4 kind) and bit 8 for an administrator; the `Shm` has
/// the password, or the old and the new one separated by a zero byte. `EPERM` when only an
/// administrator may do it, `EACCES` for a wrong old password, `EBUSY` for the last administrator
/// or the own account. Standard edition.
pub const MSG_VFS_ACCOUNT: u64 = 0x386;
/// Gives the partition in `path` the name in the shared memory (`size` bytes of UTF-8, may be empty).
/// Administrators only. Standard edition.
pub const MSG_VFS_LABEL: u64 = 0x387;
/// Asks for the next change of a file inside the folder `path` by another process, from change
/// number `offset` on (`u64::MAX`: only later ones). Reply: its path, empty if there is none yet, or
/// the folder itself if there were too many to remember, and in `offset` the number to ask for next.
/// Only for drivers and other programs of the system. Standard edition.
pub const MSG_VFS_CHANGES: u64 = 0x388;
/// Lets the calling program use [`SyscallId::KernelConsole`]: `path` is the name of the first
/// account (the head administrator), the `Shm` has its password (`size` bytes). `EACCES` for a wrong
/// name or password, `EAGAIN` too soon after wrong ones (`offset` in the reply: ms to wait), `EPERM`
/// if that account has no password. An empty `path` only works for programs of the system while
/// there are no accounts, else `ENOENT`. Standard edition.
pub const MSG_VFS_CONSOLE: u64 = 0x389;
/// Many small changes at once, on the partition of `path`: the `Shm` (`offset` bytes of it) has for each
/// step its kind (`BATCH_*`), the length of its path and that of its data, as `u32`, then the path
/// from `/` on and the data. After an error, some of them may be done. Standard edition.
pub const MSG_VFS_BATCH: u64 = 0x38A;
/// Returns when all changes made so far survive a power failure (Standard edition). Without it that
/// takes about a second. The path is empty.
pub const MSG_VFS_SYNC: u64 = 0x38B;
/// [`FOREIGN_SWITCH`] for administrators: programs made for Linux may run (`offset` = 1) or not (0)
/// until the computer is restarted. `EBUSY` while one of them runs, `EPERM` for other accounts. The
/// path is empty. Standard edition.
pub const MSG_VFS_LINUX: u64 = 0x38C;
/// Changes of files for `inotify` (Standard edition). `offset` has the place of a counter of
/// [`COUNTER_NOTIFY`] in its lowest 8 bits, one of `WATCH_OPEN` to `WATCH_END` in the next 8, and in
/// its upper half a value. The path is empty except for `WATCH_ADD`.
pub const MSG_VFS_WATCH: u64 = 0x38F;
/// The counter is new. The value is its serial number.
pub const WATCH_OPEN: u64 = 0;
/// Watches the path; the value has the events and other bits of `inotify_add_watch`. Reply: `offset` =
/// number of the watch.
pub const WATCH_ADD: u64 = 1;
/// Ends the watch whose number is the value.
pub const WATCH_REMOVE: u64 = 2;
/// Reads events (`struct inotify_event`) to the `Shm`, which has room for `size` bytes. Reply: `size` =
/// bytes, 0 if there are no events.
pub const WATCH_READ: u64 = 3;
/// Reply: `size` = how many bytes could be read.
pub const WATCH_SIZE: u64 = 4;
/// Nobody has the counter any more.
pub const WATCH_END: u64 = 5;
/// As [`WATCH_ADD`], for a path on a network drive that the program has found there. The value has
/// [`WATCH_IS_DIR`] too if it is a folder.
pub const WATCH_ADD_FAR: u64 = 6;
/// The value has what the program did with the file: [`WATCH_OPENED`], [`WATCH_ACCESS`],
/// [`WATCH_CLOSE_READ`], [`WATCH_CLOSE_WRITE`], and [`WATCH_IS_DIR`]. Programs in C say this for files
/// whose replies had [`VFS_WATCHED`]. `svc.netfs` says all changes this way, with paths that start
/// with [`WATCH_FAR`].
pub const WATCH_HAPPENED: u64 = 7;
/// Only for `svc.netfs`: the path is now the one in the `Shm` (`size` bytes). The value has 1 for a
/// folder and 2 if there was another file before.
pub const WATCH_MOVED: u64 = 8;
/// Only for `svc.netfs`. Reply: `offset` = what somebody wants to know about the path, 0 for nothing.
pub const WATCH_LOOK: u64 = 9;
/// Paths of network drives between `svc.netfs` and `svc.vfs`: `net:<user>/<drive>/<path>`, as every
/// account has drives of its own.
pub const WATCH_FAR: &str = "net:";
/// Events and other bits, as those of `inotify` on Linux.
pub const WATCH_ACCESS: u32 = 0x1;
pub const WATCH_MODIFY: u32 = 0x2;
pub const WATCH_CLOSE_WRITE: u32 = 0x8;
/// `IN_CLOSE_NOWRITE`.
pub const WATCH_CLOSE_READ: u32 = 0x10;
/// `IN_OPEN`.
pub const WATCH_OPENED: u32 = 0x20;
pub const WATCH_MOVED_FROM: u32 = 0x40;
pub const WATCH_MOVED_TO: u32 = 0x80;
pub const WATCH_CREATE: u32 = 0x100;
pub const WATCH_DELETE: u32 = 0x200;
pub const WATCH_DELETE_SELF: u32 = 0x400;
pub const WATCH_MOVE_SELF: u32 = 0x800;
/// All that a program can ask for. `IN_ATTRIB` (4) never comes.
pub const WATCH_EVENTS: u32 = 0xFFF;
pub const WATCH_OVERFLOW: u32 = 0x4000;
pub const WATCH_IGNORED: u32 = 0x8000;
pub const WATCH_ONLY_DIR: u32 = 0x0100_0000;
pub const WATCH_MASK_CREATE: u32 = 0x1000_0000;
pub const WATCH_MASK_ADD: u32 = 0x2000_0000;
pub const WATCH_IS_DIR: u32 = 0x4000_0000;
pub const WATCH_ONE_SHOT: u32 = 0x8000_0000;
/// Creates or replaces a file with the data.
pub const BATCH_WRITE: u32 = 1;
/// Creates a folder unless it exists.
pub const BATCH_MAKE_DIR: u32 = 2;
/// Removes a file or an empty folder, if it is there.
pub const BATCH_REMOVE: u32 = 3;
/// Bytes in front of each path.
pub const BATCH_HEAD: usize = 12;
pub const MSG_VFS_ACK: u64 = 0x3FF;

/// Display server IPC opcodes (`svc.fb`).
pub const MSG_FB_GET_INFO: u64 = 0x401;
pub const MSG_FB_PRESENT: u64 = 0x402;
/// Changes the size of the screen to `width` x `height` if [`ScreenInfo::mode_ports`] says that the
/// adapter can (virtual machines). Only for the desktop. Reply: the new size, as `MSG_FB_GET_INFO`.
pub const MSG_FB_SET_MODE: u64 = 0x403;
/// Powers the V3D GPU block on through the firmware mailbox (`drv-v3d` -> `drv-fb`). Reply:
/// `status` `0` = powered, negative = not available; `width` = V3D clock in MHz (`0` = unknown).
pub const MSG_FB_V3D_POWER: u64 = 0x404;
/// Allocates and locks contiguous VideoCore memory for the GPU (`drv-v3d` -> `drv-fb`, firmware
/// tags `MEM_ALLOC 0x3000C` + `MEM_LOCK 0x3000D`). Request: `shm_bytes` = size, `pitch` =
/// alignment. Reply: `status` `0` = ok, `shm_id` = firmware handle, `width` = bus address
/// (`0xC000_0000` uncached alias; physical = `bus & 0x3FFF_FFFF`), `shm_bytes` = size (TBA-2.2).
pub const MSG_FB_GPU_MEM_ALLOC: u64 = 0x405;
/// Where the GPU must draw to be on screen (`drv-v3d` -> `drv-fb`). Reply: `status` `0` = ok,
/// `width` / `height` / `pitch`, `shm_id` = framebuffer bus address, `shm_bytes` = offset that
/// turns an ARM physical address into a VideoCore bus address (TBA-2.3b).
pub const MSG_FB_GPU_TARGET: u64 = 0x406;
/// Largest region `SyscallId::MapGpuMem` maps (4 MiB).
pub const GPU_MEM_MAP_MAX: usize = 4 * 1024 * 1024;
/// Moves the picture on the screen (Standard edition only): `dirty[0]` pixels to the right and
/// `dirty[1]` down, both as `i16`. The rest of the screen is black.
pub const MSG_FB_SET_POSITION: u64 = 0x410;
/// Uploads a 64×64 ARGB32 hardware cursor bitmap from `shm_id` (Standard edition only).
/// Returns `status = 0` when a hardware cursor plane is active, or `-ENODEV` for software fallback.
pub const MSG_FB_CURSOR_IMAGE: u64 = 0x411;
/// Moves or hides the hardware cursor (`dirty = [x as u16, y as u16, visible as u16, 0]`,
/// Standard edition only).
pub const MSG_FB_CURSOR_MOVE: u64 = 0x412;
/// Queries or runs a `PIPE_CONTROL` fence self-test on the Haswell 3D Render Command Streamer
/// (`RCS0`, Standard edition only). Returns `status = 0` when 3D GPU is active, `-ENODEV` otherwise.
pub const MSG_FB_GPU_3D_PING: u64 = 0x413;
/// Submits a 3D triangle batch in `shm_id` (`[Gpu3dHeader | Vertex[N] | output pixels]`) to the
/// Haswell 3D `RCS0` engine (Standard edition only). Returns `status = 0` on GPU render, `-ENODEV`
/// when no 3D hardware is active so callers fall back to CPU rasterization.
pub const MSG_FB_GPU_3D_DRAW: u64 = 0x414;
pub const MSG_FB_ACK: u64 = 0x4FF;
/// `hw_active` values of `drv-fb` on the Standard edition: the CPU draws, or the blitter copies. The
/// others tell why it does not.
pub const FB_CPU: u8 = 1;
pub const FB_BLITTER: u8 = 2;
pub const FB_BAD_MEMORY: u8 = 3;
pub const FB_BAD_START: u8 = 4;
pub const FB_BAD_COPY: u8 = 5;
pub const FB_BAD_WAIT: u8 = 6;
/// It worked at first.
pub const FB_STOPPED: u8 = 7;
/// The adapter shows two pictures in turn.
pub const FB_FLIP: u8 = 8;
/// The same, and its blitter copies from one to the other.
pub const FB_FLIP_COPY: u8 = 9;
/// The same, plus the Haswell 3D Render Command Streamer (`RCS0`) is active and verified.
pub const FB_FLIP_3D: u8 = 10;
/// `drv-fb` is forwarding display presentation to an external `svc.gpu` driver (Standard edition).
pub const FB_EXTERNAL_GPU: u8 = 11;
/// Bit 0 of `FbPacket::_pad[0]` in `MSG_FB_PRESENT` (Standard edition only): more areas of the same
/// picture follow.
pub const FB_MORE: u8 = 1;

/// Audio server IPC opcodes (`svc.audio`).
pub const MSG_AUDIO_PLAY_TONE: u64 = 0x501;
pub const MSG_AUDIO_SET_VOL: u64 = 0x502;
pub const MSG_AUDIO_SET_ROUTE: u64 = 0x503;
pub const MSG_AUDIO_STOP: u64 = 0x504;
/// Standard edition: the answer also has the HD Audio codec in `sample_count` (0: AC'97) and the
/// number of outputs in `duration_ms`.
pub const MSG_AUDIO_STATUS: u64 = 0x505;
pub const MSG_AUDIO_PLAY_PCM_SHM: u64 = 0x506;
/// `flags` value for [`MSG_AUDIO_PLAY_PCM_SHM`]: samples for left and right alternate. The sample
/// rate is in `freq_hz`, 0 means 48000 (Standard edition).
pub const AUDIO_STEREO: u32 = 1;
/// Starts when the sounds that the program has sent before have ended (Standard edition).
pub const AUDIO_QUEUE: u32 = 2;
/// Asks a part of the HD Audio codec for its state, for tests (Standard edition). `shm_id` has the
/// node and the command as in the HD Audio specification, the answer comes in `frames_mixed`, and
/// `sample_count` tells which byte of its memory the controller plays. Only commands that read,
/// change the volume or beep are allowed.
pub const MSG_AUDIO_CODEC: u64 = 0x580;
pub const MSG_AUDIO_ACK: u64 = 0x5FF;

/// Keyboard server IPC opcodes (`svc.kbd`).
pub const MSG_KBD_READ: u64 = 0x601;
/// Reads one accumulated USB HID pointer (mouse / tablet) report from `svc.kbd` (reply: [`PointerPacket`]).
pub const MSG_KBD_POINTER: u64 = 0x602;
/// Reads one line of the `drv-kbd` USB enumeration log (request/reply: [`KbdDiagPacket`]).
pub const MSG_KBD_DIAG: u64 = 0x603;
/// The USB driver of the Standard edition answers [`MSG_KBD_DIAG`] here, one line per controller
/// (`controller UHCI 2`, with its ports) and device (`device 046d:c077 3 low`, with its class).
pub const SVC_USB: &str = "svc.usb";
/// Wired network (Standard edition, `drv-net`).
pub const SVC_NET: &str = "svc.net";
/// Network drives (`fs/netfs`): takes the requests of `svc.vfs` for paths below [`NET_FOLDER`].
/// Standard edition.
pub const SVC_NETFS: &str = "svc.netfs";
/// Folder with the network drives of an account, such as `/net/Music`. [`MSG_VFS_EJECT`] disconnects
/// one, [`MSG_VFS_STATFS`] with its path gives one [`VfsPartitionStat`] (without `mount`), and the
/// `size` that [`MSG_VFS_STAT`] gives for the folder itself grows with every change that is made in
/// one of the drives through this computer.
pub const NET_FOLDER: &str = "/net";
/// Connects a drive to a server (request and reply: [`VfsPacket`]). `path` is the name it should get,
/// `offset` one of `NETFS_*`, and the `Shm` has the address (`host[:port]/folder`; for SMB the share
/// comes first), the user and the password, separated by zero bytes; the server clears it. Reply:
/// `path` = its folder.
pub const MSG_NETFS_CONNECT: u64 = 0x7D0;
pub const NETFS_FTP: u64 = 0;
/// SMB 2 of Windows, Samba and macOS.
pub const NETFS_SMB: u64 = 1;
/// Longest name of a network drive in bytes.
pub const NETFS_NAME: usize = 16;
/// Guardian (`userland/guardian`): asks the person at the computer before a program gets the rights
/// of the system. Only a process of the system can offer it, and always for everybody. Standard
/// edition.
pub const SVC_GUARDIAN: &str = "svc.guardian";
/// Runs one command with the rights of the system, after an administrator agreed (request:
/// [`GuardianRequest`], reply: `GUARDIAN_*` in `flags`). The `Shm` has the arguments and variables of
/// the command as at [`START_INFO`]; `PWD` is its folder. Guardian reads all of it, and the program,
/// before it asks, and starts exactly that. The program becomes a child of the caller. Reply:
/// `data` = its process number (`u32`).
pub const MSG_GUARDIAN_RUN: u64 = 0x7E0;
/// Checks a password as Guardian does, for the login screen and the screen lock: only for programs of
/// the system. Reply as for [`MSG_GUARDIAN_RUN`], without `data`.
pub const MSG_GUARDIAN_CONFIRM: u64 = 0x7E1;
/// The network server asks whether the application of process `flags` may use the network. There is
/// no reply: Guardian asks the person at the computer and sends [`MSG_NET_RULE`].
pub const MSG_GUARDIAN_NETWORK: u64 = 0x7E2;
pub const GUARDIAN_OK: u32 = 0;
/// The window was closed.
pub const GUARDIAN_CANCELLED: u32 = 1;
pub const GUARDIAN_WRONG: u32 = 2;
/// Only administrators may ask.
pub const GUARDIAN_NOT_ADMIN: u32 = 3;
/// There is no desktop that could ask: send the request again with the password of the account in
/// `data`, and its name.
pub const GUARDIAN_ASK: u32 = 4;
/// Too many wrong passwords or closed windows. `data` = milliseconds to wait (`u32`).
pub const GUARDIAN_WAIT: u32 = 5;
/// Guardian asks something else now.
pub const GUARDIAN_BUSY: u32 = 6;
/// The screen is locked, or somebody else uses the computer now.
pub const GUARDIAN_AWAY: u32 = 7;
pub const GUARDIAN_NOT_FOUND: u32 = 8;
/// One of the first three descriptors is a file that the account may not open, or something else
/// that is not passed on.
pub const GUARDIAN_FILES: u32 = 9;
/// Another error. `data` = its number (`i32`).
pub const GUARDIAN_FAILED: u32 = 10;

/// Request of [`MSG_GUARDIAN_RUN`] and [`MSG_GUARDIAN_CONFIRM`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GuardianRequest<'a> {
    pub shm: u32,
    /// Bytes in the `Shm`.
    pub len: u32,
    /// The account to which the password belongs.
    pub name: &'a str,
    pub password: &'a str,
}

impl<'a> GuardianRequest<'a> {
    const HEAD: usize = 10;

    /// `None` if the name and the password are too long.
    pub fn write(&self) -> Option<[u8; IPC_MAX_DATA]> {
        let mut data = [0; IPC_MAX_DATA];
        let (name, password) = (self.name.as_bytes(), self.password.as_bytes());
        let middle = Self::HEAD + name.len();
        data[..4].copy_from_slice(&self.shm.to_le_bytes());
        data[4..8].copy_from_slice(&self.len.to_le_bytes());
        data.get_mut(Self::HEAD..middle)?.copy_from_slice(name);
        data.get_mut(middle..middle + password.len())?
            .copy_from_slice(password);
        (data[8], data[9]) = (name.len() as u8, password.len() as u8);
        Some(data)
    }

    pub fn read(data: &'a [u8; IPC_MAX_DATA]) -> Option<Self> {
        let word =
            |at: usize| u32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]]);
        let middle = Self::HEAD + usize::from(data[8]);
        let text = |range| core::str::from_utf8(data.get(range)?).ok();
        Some(Self {
            shm: word(0),
            len: word(4),
            name: text(Self::HEAD..middle)?,
            password: text(middle..middle + usize::from(data[9]))?,
        })
    }
}

/// Pipes between programs in C (`userland/pipes`). Standard edition.
pub const SVC_PIPE: &str = "svc.pipe";
/// New pipe with one reader and one writer. Reply: `flags` = its number, or a negative error.
/// Requests below name the pipe in `flags`; replies give a count or a negative error in `flags`.
/// With `data[0]` = [`PIPE_PACKETS`] everything written at once is one message, which is also read
/// alone; what the reader has no room for is lost (`EMSGSIZE` if it is longer than the pipe).
pub const MSG_PIPE_CREATE: u64 = 0x7A0;
/// Writes the `len` bytes of `data`. Waits while the pipe is full; `-32` (EPIPE) without readers.
pub const MSG_PIPE_WRITE: u64 = 0x7A1;
/// Reads at most `IPC_MAX_DATA` bytes (or `data[0]`, if `len` is 1) into the reply. Waits while it is empty and has writers;
/// 0 bytes mean the end.
pub const MSG_PIPE_READ: u64 = 0x7A2;
/// Gives up one end: `data[0]` is 0 for reading, 1 for writing.
pub const MSG_PIPE_CLOSE: u64 = 0x7A3;
/// Adds one end, for another program or descriptor: `data[0]` as in [`MSG_PIPE_CLOSE`].
pub const MSG_PIPE_SHARE: u64 = 0x7A4;
/// Sockets of `AF_UNIX` in `svc.pipe` (Standard edition). A connection is two pipes, one for each
/// direction. A socket that listens has a number with this bit; `MSG_PIPE_SHARE` and
/// `MSG_PIPE_CLOSE` count its users too.
pub const PIPE_LISTENER: u32 = 0x8000;
/// New socket that can listen, with the name in shared memory ([`PipeBlock`], `len` bytes). Names
/// belong to an account; one that starts with 0 has no file. Reply: `flags` = its number.
/// `EADDRINUSE` if the name is taken, unless `mode` has [`PIPE_REPLACE`].
pub const MSG_PIPE_BIND: u64 = 0x7A5;
/// Starts to listen, with `data[0]` connections waiting at most.
pub const MSG_PIPE_LISTEN: u64 = 0x7A6;
/// Connects to the name in shared memory ([`PipeBlock`]). Reply: `data` = the pipe to read and
/// the pipe to write (`u32` each).
pub const MSG_PIPE_CONNECT: u64 = 0x7A7;
/// Takes a connection of the listening socket `flags`; `data[0]` = `mode`. Reply as for
/// [`MSG_PIPE_CONNECT`].
pub const MSG_PIPE_ACCEPT: u64 = 0x7A8;
/// Writes what fits of the `len` bytes in shared memory ([`PipeBlock`]), at least one, and passes
/// on the descriptors that the `extra` bytes after them describe. The pipe then has their uses.
/// With `shm` = 0 the bytes follow the block in `data`, at most [`PIPE_INLINE`], without descriptors.
/// Up to [`PIPE_WHOLE`] bytes are written in one piece: they wait until there is room for all.
pub const MSG_PIPE_SEND: u64 = 0x7A9;
/// Reads at most `len` bytes into shared memory ([`PipeBlock`]), and after them (at `len`) at most
/// `extra` bytes about descriptors. Reply: `data` = length of that text (`u32`). With `shm` = 0 the
/// bytes follow the length in `data`. If there are more than [`PIPE_INLINE`], or descriptors, nothing
/// is read and the answer is `EMSGSIZE`: the reader asks again with memory.
pub const MSG_PIPE_RECEIVE: u64 = 0x7AA;
/// Waits until one of several pipes is ready. `data` = milliseconds (`u32`, at most
/// [`PIPE_POLL_MS`] count), then for each [`PIPE_POLL_ENTRY`] bytes: the pipe to read or a
/// listening socket, the pipe to write (`u16` each, `0xFFFF` = none) and the events of `poll`.
/// Reply: `flags` = how many are ready, `data` = [`PIPE_POLL_ENTRY`] bytes for each: the events
/// and a number (`u32`) that changes whenever something new arrives.
pub const MSG_PIPE_POLL: u64 = 0x7AB;
/// Ends the pipe `flags` for all its users: the rest can be read, and nothing more written.
pub const MSG_PIPE_END: u64 = 0x7AC;
/// Who writes to the pipe `flags`: `data` = process and user number (`u32` each) from the time
/// when it was connected, and [`PIPE_PACKETS`] in one byte if it keeps messages apart.
pub const MSG_PIPE_PEER: u64 = 0x7AD;
/// Most bytes in [`MSG_PIPE_SEND`] and [`MSG_PIPE_RECEIVE`] without shared memory.
pub const PIPE_INLINE: usize = IPC_MAX_DATA - PipeBlock::SIZE;
/// So many bytes, or fewer, never mix with those of other writers (`PIPE_BUF`). A pipe is ready for
/// writing when it has room for them.
pub const PIPE_WHOLE: usize = 4096;
/// What a pipe holds, and so the most bytes that one request can move.
pub const PIPE_SIZE: usize = 64 * 1024;
/// The last bytes of shared memory that its program uses for many requests: this, and the number of
/// the process (`u32`). `svc.pipe` keeps it mapped for a while, and only for that process.
pub const PIPE_KEPT: [u8; 12] = *b"\x9Dkept\xE3pipe\x7A\x01";
pub const PIPE_POLL_ENTRY: usize = 5;
pub const PIPE_POLL_MOST: usize = (IPC_MAX_DATA - 4) / PIPE_POLL_ENTRY;
pub const PIPE_POLL_MS: u32 = 1000;
/// Longest text about descriptors in bytes.
pub const PIPE_PASS_MAX: usize = 1024;
/// `mode`: return `EAGAIN` instead of waiting.
pub const PIPE_NOW: u32 = 1;
/// `mode` of [`MSG_PIPE_RECEIVE`]: leave the bytes in the pipe.
pub const PIPE_PEEK: u32 = 2;
/// `mode` of [`MSG_PIPE_BIND`]: another socket with this name loses it.
pub const PIPE_REPLACE: u32 = 4;
/// The sender or reader had no memory for the whole message, so it wants none of one with borders
/// (`ENOMEM`).
pub const PIPE_PART: u32 = 8;
/// For [`MSG_PIPE_CREATE`]: `SOCK_SEQPACKET` and `SOCK_DGRAM`.
pub const PIPE_PACKETS: u8 = 1;

/// Memory that programs share (`memfd_create`, `shm_open`): numbers with this bit.
/// `MSG_PIPE_SHARE`, `MSG_PIPE_CLOSE`, `MSG_PIPE_SEND` and `MSG_PIPE_RECEIVE` work on it too, the
/// last two at the common place in it.
pub const PIPE_MEMORY: u32 = 0x4000;
/// `eventfd` and `timerfd`: numbers with this bit.
pub const PIPE_COUNTER: u32 = 0x2000;
/// In the number of a counter of [`COUNTER_NOTIFY`].
pub const PIPE_NOTIFY: u32 = 0x1000;
/// New memory without bytes, or that with a name: `data` = [`MEMORY_CREATE`] and the others
/// (`u32`), then the name, which belongs to an account. Reply: `flags` = its number.
pub const MSG_MEMORY_OPEN: u64 = 0x7AE;
/// Takes the name in `data` from its memory.
pub const MSG_MEMORY_UNLINK: u64 = 0x7AF;
/// Lets the sender map the memory `flags`, until [`MSG_MEMORY_UNMAP`] or its end. Reply: `data` =
/// number of the `Shm` (`u32`), size in bytes (`u64`) and how many pages it has (`u32`).
pub const MSG_MEMORY_MAP: u64 = 0x7B0;
pub const MSG_MEMORY_UNMAP: u64 = 0x7B1;
/// Size of the memory `flags`, after changing it to the `u64` in `data` if there is one. Reply:
/// `data` = size (`u64`) and how often it is mapped (`u32`).
pub const MSG_MEMORY_SIZE: u64 = 0x7B2;
/// Moves the place in the memory as `lseek`: `data` = whence (`u32`), offset (`i64`). Reply:
/// `data` = place (`u64`).
pub const MSG_MEMORY_SEEK: u64 = 0x7B3;
/// Adds the seals in `data` (`u32`, `F_SEAL_*`). Reply: `data` = all seals.
pub const MSG_MEMORY_SEAL: u64 = 0x7B4;
/// New counter: `data` = kind (`u32`, `COUNTER_*`) and value, or the clock of a timer (`u64`). Reply: `flags` = its number.
pub const MSG_COUNTER_NEW: u64 = 0x7B5;
/// Sets the timer `flags`: `data` = when it ends in milliseconds since the start of the system, 0 =
/// never, and the time between later ends, 0 = only once (`u64` each). Without `data` it only
/// asks. Reply: `data` = both as they were, and the clock (`u8`).
pub const MSG_COUNTER_TIMER: u64 = 0x7B6;
/// Takes the value of the counter `flags`, or 1 from [`COUNTER_SEMAPHORE`]; waits while it is 0
/// unless `data[0]` has [`PIPE_NOW`]. Reply: `data` = `u64`.
pub const MSG_COUNTER_TAKE: u64 = 0x7B7;
/// Adds to a counter: `data` = `u64`, then `mode` as above for when it is full.
pub const MSG_COUNTER_ADD: u64 = 0x7B8;
/// The file server has events for the counter `flags` of [`COUNTER_NOTIFY`] with the serial number in
/// `data` (`u32`). There is no reply.
pub const MSG_COUNTER_TELL: u64 = 0x7BB;
/// The process `data[1..5]` (`u32`) has one end of the caller from now on: `flags` and `data[0]` as
/// in [`MSG_PIPE_CLOSE`]. After starting a program with it, so that its ends close when it is
/// killed.
pub const MSG_PIPE_GIVE: u64 = 0x7B9;
/// The pipe `flags` carries what is typed in a pseudoterminal, and has its size and the process group
/// in the foreground. `data` = `PTY_*`, columns and rows (`u16` each), group (`i64`). Reply: `data` =
/// columns, rows and group, or `ENOTTY` for other pipes.
pub const MSG_PIPE_PTY: u64 = 0x7BA;
/// `data[0]` of [`MSG_PIPE_PTY`]: only asks.
pub const PTY_ASK: u8 = 0;
/// Makes the pipe one of a pseudoterminal.
pub const PTY_NEW: u8 = 1;
pub const PTY_SIZE: u8 = 2;
pub const PTY_GROUP: u8 = 3;
/// [`MSG_MEMORY_OPEN`]: make the memory if the name is new.
pub const MEMORY_CREATE: u32 = 1;
/// [`MSG_MEMORY_OPEN`]: `EEXIST` if the name is there.
pub const MEMORY_NEW: u32 = 2;
/// [`MSG_MEMORY_OPEN`]: without the bytes it had.
pub const MEMORY_EMPTY: u32 = 4;
/// [`MSG_MEMORY_OPEN`]: may be sealed later.
pub const MEMORY_SEALABLE: u32 = 8;
pub const COUNTER_EVENT: u32 = 0;
pub const COUNTER_SEMAPHORE: u32 = 1;
pub const COUNTER_TIMER: u32 = 2;
/// Of `inotify`: only [`MSG_COUNTER_TELL`] sets it. Its number has [`PIPE_NOTIFY`] too, and the reply to
/// [`MSG_COUNTER_NEW`] has its serial number in `data` (`u32`).
pub const COUNTER_NOTIFY: u32 = 3;

/// Semaphores and message queues of System V in `svc.pipe` (Standard edition). Errors are in `flags` of
/// all replies. Finds or makes one: `data` = [`SYSV_SEMAPHORES`] or [`SYSV_QUEUE`], key, how many
/// semaphores, flags and mode as for `semget`, and seconds since 1970 (`u32` each). Reply: `flags` =
/// its number.
pub const MSG_SYSV_GET: u64 = 0x7BC;
/// `semop` on the set `flags`: `data` = when to stop waiting (ms since the start of the system, `u64`,
/// `u64::MAX`: never), seconds since 1970, a number for [`MSG_SYSV_CANCEL`] (`u32` each), how many steps
/// (`u8`), then for each `struct sembuf` ([`SYSV_ENTRY`] bytes).
pub const MSG_SYSV_OPERATE: u64 = 0x7BD;
/// `semctl` or `msgctl` on `flags`: `data` = kind and command (`u8` each), the semaphore or a mode
/// (`u16`), a value, seconds since 1970 (`u32` each), then up to [`SYSV_VALUES`] values (`u16`).
pub const MSG_SYSV_CONTROL: u64 = 0x7BE;
/// `msgsnd` to the queue `flags`: `data` = [`PipeBlock`] (`mode` = flags), type (`i64`), a number for
/// [`MSG_SYSV_CANCEL`], seconds since 1970 (`u32` each), then the message if there is no `Shm`.
pub const MSG_SYSV_SEND: u64 = 0x7BF;
/// `msgrcv`, with the same `data`. Reply: `flags` = length, `data` = type (`i64`), then the message
/// if there is no `Shm`; `EMSGSIZE` if it is too long for that.
pub const MSG_SYSV_RECEIVE: u64 = 0x7C8;
/// The program no longer waits for its request with the number in `data` (`u32`).
pub const MSG_SYSV_CANCEL: u64 = 0x7C9;
pub const SYSV_SEMAPHORES: u32 = 0;
pub const SYSV_QUEUE: u32 = 1;
pub const SYSV_ENTRY: usize = 6;
/// Most steps of one `semop`.
pub const SYSV_OPERATIONS: usize = (IPC_MAX_DATA - 17) / SYSV_ENTRY;
pub const SYSV_VALUES: usize = (IPC_MAX_DATA - 12) / 2;
/// Where a short message begins in `data`.
pub const SYSV_DATA: usize = 36;

/// The start of `data` in requests of `svc.pipe` with shared memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PipeBlock {
    pub shm: u64,
    pub len: u32,
    pub extra: u32,
    pub mode: u32,
}

impl PipeBlock {
    pub const SIZE: usize = 20;

    pub fn write(&self, data: &mut [u8; IPC_MAX_DATA]) {
        data[..8].copy_from_slice(&self.shm.to_le_bytes());
        data[8..12].copy_from_slice(&self.len.to_le_bytes());
        data[12..16].copy_from_slice(&self.extra.to_le_bytes());
        data[16..20].copy_from_slice(&self.mode.to_le_bytes());
    }

    pub fn read(data: &[u8; IPC_MAX_DATA]) -> Self {
        let word =
            |at: usize| u32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]]);
        Self {
            shm: u64::from(word(0)) | (u64::from(word(4)) << 32),
            len: word(8),
            extra: word(12),
            mode: word(16),
        }
    }
}
/// Asks `svc.net` about the network: the answer has [`NetStatus`].
pub const MSG_NET_STATUS: u64 = 0x5A0;
/// Was: downloads a file over HTTP (0.7.15–0.7.43). Since 0.7.44 programs download over sockets
/// with `libdelta::net::download`, and `svc.net` answers `ENOSYS` in `flags`.
pub const MSG_NET_FETCH: u64 = 0x5A1;

// Sockets of `svc.net` (Standard edition, not in Deck). Requests carry a [`NetRequest`], answers
// a [`NetReply`] whose `result` is a count, a socket or a negative error. Requests that cannot be
// answered yet wait in the server (unless `NET_NONBLOCK`), at most `timeout_ms` (0 = no limit),
// then end with `EAGAIN`. Data over [`NET_INLINE`] bytes travels in shared memory (`shm`, allowed
// for the server's port), less in `inline`.
/// A new socket: `len` = [`NET_TCP`], [`NET_UDP`] or [`NET_ICMP`] (echo messages).
pub const MSG_NET_SOCKET: u64 = 0x5A2;
/// Gives `socket` the local `address` and `port` (0 = any).
pub const MSG_NET_BIND: u64 = 0x5A3;
/// Connects to `address`:`port`; TCP waits until the connection is open.
pub const MSG_NET_CONNECT: u64 = 0x5A4;
/// Waits for connections, `len` = how many may wait.
pub const MSG_NET_LISTEN: u64 = 0x5A5;
/// Takes a connection: `result` = the new socket, `address`/`port` = the other side.
pub const MSG_NET_ACCEPT: u64 = 0x5A6;
/// Sends `len` bytes (`address`/`port` for datagrams; 0 = the connected peer). `result` = bytes
/// taken, perhaps fewer.
pub const MSG_NET_SEND: u64 = 0x5A7;
/// Receives at most `len` bytes; `result` = count (0 = end of the TCP stream), `address`/`port` =
/// sender. Datagrams longer than `len` are cut.
pub const MSG_NET_RECV: u64 = 0x5A8;
pub const MSG_NET_CLOSE: u64 = 0x5A9;
/// `len`: 0 = stop receiving, 1 = stop sending (FIN), 2 = both.
pub const MSG_NET_SHUTDOWN: u64 = 0x5AA;
/// Waits until one of `len` (at most [`NET_POLL_MOST`]) sockets is ready. `inline` holds
/// `(socket: u32, events: u16, 0: u16)` for each; the answer's `inline` holds `revents: u16` for
/// each, `result` = how many are ready. Events have the values of `poll.h`.
pub const MSG_NET_POLL: u64 = 0x5AB;
/// The socket's own `address`/`port`; `inline[0..6]` = the other side's (port little-endian);
/// `result` = its pending error as a positive number (`SO_ERROR`, taken with `flags` = 1).
pub const MSG_NET_NAME: u64 = 0x5AC;
/// Another program or descriptor uses the socket too (after `fork`): it needs one more
/// [`MSG_NET_CLOSE`].
pub const MSG_NET_SHARE: u64 = 0x5AD;
/// Reads [`NET_CONFIG`] again and uses it. Anyone may ask: only administrators may write the
/// file (Standard edition).
pub const MSG_NET_RELOAD: u64 = 0x5AE;
/// What the firewall does with an application (Standard edition). To the network server, only from the
/// system: `flags` = `1` to let the one in `data` use the network, `0` to stop it, until the rules are
/// read again. An empty one: the file with the rules has changed.
pub const MSG_NET_RULE: u64 = 0x5AF;
/// Application number `flags` that has used the network since the start (Standard edition). Reply:
/// its text, and `1` in `flags` if it may, `0` if not, [`NET_NO_APP`] if there is none.
pub const MSG_NET_APPS: u64 = 0x5B0;
/// Shares the ring of Ethernet frames with the USB driver (Standard + ARM): payload is
/// `(shm_id: u64, fallback_mac: [u8; 6])`. Reply has the same tag and `flags = 0` on success.
pub const MSG_USB_FRAMES: u64 = 0x5B1;
/// Wakes `svc.usb` or `svc.net` when new Ethernet frames or adapter state changes are queued.
pub const MSG_USB_WAKE: u64 = 0x5B2;
pub const NET_NO_APP: u32 = u32::MAX;
/// Settings of the network for the whole computer: lines `mode=auto|manual|off`, and for
/// `manual` also `address=`, `mask=`, `gateway=` and `dns=` (`a.b.c.d`).
pub const NET_CONFIG: &str = "/system/config/network.cfg";
/// [`NetStatus::mode`]: address from DHCP.
pub const NET_AUTO: u8 = 0;
/// [`NetStatus::mode`]: address written in [`NET_CONFIG`].
pub const NET_MANUAL: u8 = 1;
/// [`NetStatus::mode`]: the network is off.
pub const NET_OFF: u8 = 2;
pub const NET_TCP: u32 = 1;
pub const NET_UDP: u32 = 2;
pub const NET_ICMP: u32 = 3;
/// `flags` of a request: answer at once, with `EAGAIN` if it would wait.
pub const NET_NONBLOCK: u32 = 1;
/// `flags` of [`MSG_NET_RECV`]: leave the data for the next read.
pub const NET_PEEK: u32 = 2;
pub const NET_INLINE: usize = 64;
pub const NET_REPLY_INLINE: usize = 80;
pub const NET_POLL_MOST: usize = 8;

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NetRequest {
    pub socket: u32,
    pub flags: u32,
    pub address: [u8; 4],
    pub port: u16,
    pub _pad: u16,
    /// Shared memory with the data, or 0 for `inline`.
    pub shm: u64,
    pub len: u32,
    pub timeout_ms: u32,
    pub inline: [u8; NET_INLINE],
}

impl Default for NetRequest {
    fn default() -> Self {
        Self {
            socket: 0,
            flags: 0,
            address: [0; 4],
            port: 0,
            _pad: 0,
            shm: 0,
            len: 0,
            timeout_ms: 0,
            inline: [0; NET_INLINE],
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NetReply {
    pub result: i64,
    pub address: [u8; 4],
    pub port: u16,
    pub _pad: u16,
    pub inline: [u8; NET_REPLY_INLINE],
}

impl Default for NetReply {
    fn default() -> Self {
        Self {
            result: 0,
            address: [0; 4],
            port: 0,
            _pad: 0,
            inline: [0; NET_REPLY_INLINE],
        }
    }
}

const _: () = assert!(core::mem::size_of::<NetRequest>() == IPC_MAX_DATA);
const _: () = assert!(core::mem::size_of::<NetReply>() == IPC_MAX_DATA);

/// The answer to [`MSG_NET_STATUS`].
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NetStatus {
    pub mac: [u8; 6],
    /// Whether a cable is connected.
    pub link: u8,
    /// [`NET_E1000`] and the others.
    pub card: u8,
    /// Address from DHCP, 0.0.0.0 while there is none.
    pub address: [u8; 4],
    pub gateway: [u8; 4],
    pub dns: [u8; 4],
    pub mask: [u8; 4],
    /// [`NET_AUTO`], [`NET_MANUAL`] or [`NET_OFF`].
    pub mode: u8,
    pub _pad: [u8; 3],
    /// Frames received and sent since the start.
    pub received: u32,
    pub sent: u32,
}
/// A key of a USB keyboard (Standard edition): PS/2 code with bit 7 for extended keys, then whether
/// it is pressed. Only accepted from the USB driver.
pub const MSG_KBD_USB_KEY: u64 = 0x680;
/// Movement of a USB mouse (Standard edition, [`PointerPacket`]). Only accepted from the USB driver.
pub const MSG_KBD_USB_POINTER: u64 = 0x681;
pub const MSG_KBD_ACK: u64 = 0x6FF;

/// Desktop Compositor IPC opcodes (`svc.desktop`).
pub const MSG_DESKTOP_CONNECT: u64 = 0x701;
pub const MSG_DESKTOP_PRESENT: u64 = 0x702;
pub const MSG_DESKTOP_POLL_KEY: u64 = 0x703;
pub const MSG_DESKTOP_LAUNCH: u64 = 0x704;
pub const MSG_DESKTOP_EXIT_TO_SHELL: u64 = 0x705;
pub const MSG_DESKTOP_REFRESH_CFG: u64 = 0x706;
/// Standard edition: `svc.host` asks for a screen of `width` x `height` pixels, because the window on
/// the computer of this virtual machine has this size. That computer draws the pointer from then on.
/// Reply: `shm_id` has [`HOST_POINTER_WORDS`] 32-bit words with the look of the pointer. Only for
/// programs of the system.
pub const MSG_DESKTOP_SET_MODE: u64 = 0x707;
/// Words of the memory from [`MSG_DESKTOP_SET_MODE`]: a number that is odd while the rest changes and
/// grows with each change, the kind ([`HOST_POINTER_HIDDEN`] and so on), the place in the picture
/// that clicks (x, y), and 64x64 pixels `0xAARRGGBB`, multiplied by their alpha.
pub const HOST_POINTER_WORDS: usize = 4 + 64 * 64;
pub const HOST_POINTER_HIDDEN: u32 = 0;
pub const HOST_POINTER_IMAGE: u32 = 1;
/// A program only uses the movements of the mouse.
pub const HOST_POINTER_LOCKED: u32 = 2;
/// Standard edition: the desktop tells `svc.host` which memory ([`HostMemory`]) the computer of this
/// virtual machine may use to show and draw pictures. Sent without waiting for an answer.
pub const MSG_HOST_MEMORY: u64 = 0x7C0;
/// Standard edition: a program offers one piece of memory (the first of [`HostMemory`]) for drawing
/// in 3D with the graphics processor of the computer of this virtual machine ([`host_3d`]). Sent
/// without waiting for an answer.
pub const MSG_HOST_3D: u64 = 0x7C1;
/// Standard edition: Update offers the kernel in [`HOST_KERNEL_FILE`] to the app that starts this
/// virtual machine with a kernel of its own ([`HostKernel`]). The reply has the state.
pub const MSG_HOST_KERNEL: u64 = 0x7C2;
/// Where the new kernel for [`MSG_HOST_KERNEL`] is.
pub const HOST_KERNEL_FILE: &str = "/user/update/kernel";
/// [`HostKernel::state`]: only asks. In a reply: this system does not start like that.
pub const HOST_KERNEL_NONE: u32 = 0;
/// The app can take a new kernel.
pub const HOST_KERNEL_READY: u32 = 1;
/// Take the file. In a reply: the app is still at it.
pub const HOST_KERNEL_TAKE: u32 = 2;
/// The next start is with the new kernel.
pub const HOST_KERNEL_TAKEN: u32 = 3;
pub const HOST_KERNEL_FAILED: u32 = 4;
/// Standard edition: 1st Setup asks `svc.host` what the app that runs this virtual machine has told
/// about its computer. The reply is [`HostAbout`] with the same tag.
pub const MSG_HOST_ABOUT: u64 = 0x7C3;
pub const MSG_DESKTOP_POWER: u64 = 0x708;
pub const MSG_DESKTOP_SET_MENU: u64 = 0x709;
pub const MSG_DESKTOP_OPEN_MENU: u64 = 0x70A;
/// Writes one chunk of the system clipboard (`arg` = byte offset, `width` = total length,
/// `text[..text_len]` = chunk). Offset `0` starts a new clip.
pub const MSG_DESKTOP_CLIP_SET: u64 = 0x70B;
/// Reads one chunk of the system clipboard (`arg` = byte offset). Reply: `width` = total length,
/// `text[..text_len]` = chunk at `arg`.
pub const MSG_DESKTOP_CLIP_GET: u64 = 0x70C;
/// Maximum clipboard size held by the compositor of Deck. The Standard edition allows
/// [`CLIPBOARD_SIZE`].
pub const CLIPBOARD_MAX: usize = 1024;
pub const CLIPBOARD_SIZE: usize = 16 * 1024;
/// Flag of the two above for the paths that are being dragged, one per line (Standard edition).
pub const CLIP_DRAGGED: u32 = 1;
/// Starts dragging the file `text` from the active window while a button is held. `arg` is a
/// `LAUNCH_*` value for its icon, or 0. The window where it is dropped gets [`KeyCode::Drop`].
/// Standard edition.
pub const MSG_DESKTOP_DRAG: u64 = 0x780;
/// The start of the system has reached step `arg` (Standard edition). Only accepted until the first
/// [`MSG_DESKTOP_REFRESH_CFG`].
pub const MSG_DESKTOP_START_STEP: u64 = 0x781;
/// The active window follows the pointer until the button is released, as if its title bar was held
/// (Standard edition). With `DESKTOP_HOLD_*` bits in `flags` these edges follow it instead.
pub const MSG_DESKTOP_MOVE: u64 = 0x782;
pub const DESKTOP_HOLD_LEFT: u32 = 1;
pub const DESKTOP_HOLD_RIGHT: u32 = 2;
pub const DESKTOP_HOLD_BOTTOM: u32 = 4;
/// Registers or updates the calling process's tray applet in the top bar (Standard edition).
/// `DesktopPacket`: `arg` = sort order (smaller = further right), `text` = label, `width`/`height`
/// = optional ARGB32 icon pixels (`<= 64x22`), `flags` low 16 bits = byte length of `\n`-separated
/// menu items at offset 0 of `shm_id` (pixels follow at 4-byte aligned offset).
pub const MSG_DESKTOP_TRAY_SET: u64 = 0x783;
/// Waits for an event on the calling process's tray applet (Standard edition): `flags` may set
/// [`DESKTOP_POLL_WAIT`] with `arg` = timeout in ms. Reply: `width` = [`KeyCode`], `height` = char/arg,
/// `arg` = menu item index.
pub const MSG_DESKTOP_TRAY_POLL: u64 = 0x784;
/// Removes (hides) the calling process's tray applet from the top bar (Standard edition).
pub const MSG_DESKTOP_TRAY_REMOVE: u64 = 0x785;
/// Queries whether Game Mode is currently active (Standard edition).
/// Reply `arg`: bit 0 = active, bit 1 = active due to a game window, bit 2 = active via settings.
/// Reply `text`: title of the active game window, if any.
pub const MSG_DESKTOP_GAME_STATE: u64 = 0x786;
/// Shows a system toast notification in the top-right corner of the desktop (Standard edition).
/// `shm_id` holds UTF-8 `"title\nbody"` (`w` bytes), `arg` = duration in ms (`0` = default 4500),
/// `flags` = kind (`NOTIFY_INFO = 0`, `NOTIFY_OK = 1`, `NOTIFY_WARN = 2`). It stays in the panel
/// under the bell of the top bar. `height` = number of buttons (up to [`NOTIFY_MAX_ACTIONS`]), whose
/// names follow as the last lines; the sender hears of a press as a [`KeyCode::MenuAction`] with
/// `ch` = [`NOTIFY_ACTION`] and `arg` = number of the button from [`MSG_DESKTOP_TRAY_POLL`]. A
/// notification with buttons takes the place of an earlier one of the same program.
pub const MSG_DESKTOP_NOTIFY: u64 = 0x787;
/// Who draws the desktop (Standard edition). Reply `arg`: [`DESKTOP_GRAPHICS_HOST`] when the graphics
/// processor of the computer that runs this one as a virtual machine does, else 0.
pub const MSG_DESKTOP_GRAPHICS: u64 = 0x788;
pub const DESKTOP_GRAPHICS_HOST: u64 = 1;
/// How the pointer looks over a numbered window (Standard edition): `arg` is a `POINTER_LOOK_*`
/// value, `key_ch` the number of the window. For [`POINTER_LOOK_IMAGE`], `shm_id` has 64x64 pixels
/// `0xAARRGGBB`, multiplied by their alpha, and `width`, `height` is the place that clicks.
pub const MSG_DESKTOP_POINTER: u64 = 0x789;
/// The icon of a program (Standard edition). `width` is its side length, at most [`ICON_SIZE`], and
/// `shm_id` has that many rows of pixels `0xAARRGGBB`, which are not multiplied by their alpha.
/// `arg` is an `ICON_OF_*` value.
pub const MSG_DESKTOP_ICON: u64 = 0x78A;
/// Minimizes window `key_ch` of the caller (Standard edition).
pub const MSG_DESKTOP_MINIMIZE: u64 = 0x78B;
/// Of the window `key_ch`. `text` is the name of its program, such as the `app_id` of Wayland, with
/// another one in a second line if there is one. Without `shm_id` the desktop looks for an icon by
/// the name.
pub const ICON_OF_WINDOW: u64 = 0;
/// Of an installed program: `app:<name>` for a bundle, or `linux:<name>` for a `.desktop` file, with
/// the class of its windows in a second line if it has another name. Only accepted from the program
/// that the desktop has started for that.
pub const ICON_OF_PROGRAM: u64 = 1;
pub const ICON_SIZE: usize = 64;
/// Smaller ones would look coarse.
pub const ICON_LEAST: usize = 24;
pub const POINTER_LOOK_ARROW: u64 = 0;
pub const POINTER_LOOK_TEXT: u64 = 1;
pub const POINTER_LOOK_HAND: u64 = 2;
pub const POINTER_LOOK_HIDDEN: u64 = 3;
pub const POINTER_LOOK_IMAGE: u64 = 4;
pub const POINTER_LOOK_MOVE: u64 = 5;
/// Edges that can be moved: left or right, bottom, and the lower corners.
pub const POINTER_LOOK_ACROSS: u64 = 6;
pub const POINTER_LOOK_DOWN: u64 = 7;
pub const POINTER_LOOK_FALLING: u64 = 8;
pub const POINTER_LOOK_RISING: u64 = 9;
/// Width and height of a picture for [`POINTER_LOOK_IMAGE`].
pub const POINTER_IMAGE_SIZE: usize = 64;
pub const NOTIFY_INFO: u32 = 0;
pub const NOTIFY_OK: u32 = 1;
pub const NOTIFY_WARN: u32 = 2;
/// See [`MSG_DESKTOP_NOTIFY`].
pub const NOTIFY_MAX_ACTIONS: usize = 2;
pub const NOTIFY_ACTION: u32 = 1;
/// Longest text of [`MSG_DESKTOP_NOTIFY`] in bytes.
pub const NOTIFY_MAX_TEXT: usize = 384;
pub const MSG_DESKTOP_ACK: u64 = 0x7FF;
/// `flags` value for [`MSG_DESKTOP_POLL_KEY`]: answer when there is an event, or after `arg`
/// milliseconds (Standard edition; Deck ignores it and answers at once).
pub const DESKTOP_POLL_WAIT: u32 = 1;
/// `flags` value for [`MSG_DESKTOP_POLL_KEY`]: also report movements without a button, as
/// [`KeyCode::PointerDrag`] with `ch` 0 (Standard edition).
pub const DESKTOP_POLL_HOVER: u32 = 2;
/// `flags` value for [`MSG_DESKTOP_POLL_KEY`]: the pointer is over text (Standard edition).
pub const DESKTOP_POLL_TEXT: u32 = 4;
/// `flags` value for [`MSG_DESKTOP_POLL_KEY`]: the pointer is over something that can be clicked
/// (Standard edition).
pub const DESKTOP_POLL_HAND: u32 = 8;
/// `flags` value for [`MSG_DESKTOP_POLL_KEY`]: lock the pointer to the center of the focused
/// window, hide the cursor, and deliver raw relative `(dx, dy)` deltas via `KeyCode::PointerDrag`
/// until released or `Esc` is pressed (Standard edition, e.g. for 3D games / crosshair).
pub const DESKTOP_POLL_LOCK: u32 = 16;
/// `flags` value for [`MSG_DESKTOP_POLL_KEY`]: also deliver [`KeyCode::KeyDown`] and
/// [`KeyCode::KeyUp`] for every key, as games need (Standard edition).
pub const DESKTOP_POLL_RAW: u32 = 32;
/// `flags` value for [`MSG_DESKTOP_POLL_KEY`]: events of all numbered windows of the program (see
/// [`DESKTOP_ASKS_CLOSE`]), with the number of the window in `width` (Standard edition). A number in
/// `height` is a window whose picture from [`DESKTOP_PRESENT_LATER`] is on the screen now; it may come
/// with an event, or alone ([`KeyCode::None`]).
pub const DESKTOP_POLL_ALL: u32 = 64;
/// `flags` value for [`MSG_DESKTOP_POLL_KEY`]: deliver [`KeyCode::Media`], also in the background
/// (Standard edition).
pub const DESKTOP_POLL_MEDIA: u32 = 128;
/// `flags` value for [`MSG_DESKTOP_PRESENT`]: answer at once. [`DESKTOP_POLL_ALL`] tells when the
/// picture is on the screen (Standard edition).
pub const DESKTOP_PRESENT_LATER: u32 = 1;
/// `flags` value for [`MSG_DESKTOP_CONNECT`]: the picture behind all windows (Standard edition).
pub const DESKTOP_BACKGROUND: u32 = 1;
/// `flags` value for [`MSG_DESKTOP_CONNECT`]: the program understands [`KeyCode::Resize`]
/// (Standard edition).
pub const DESKTOP_RESIZABLE: u32 = 2;
/// `flags` value for [`MSG_DESKTOP_CONNECT`]: the window stays above the others (Standard edition).
pub const DESKTOP_ON_TOP: u32 = 4;
/// `flags` value for [`MSG_DESKTOP_CONNECT`]: no title bar and no border (Standard edition).
pub const DESKTOP_BORDERLESS: u32 = 8;
/// `flags` value for [`MSG_DESKTOP_CONNECT`]: automatically activate Game Mode while this window
/// is open (disables blur/wallpaper motion and shows the monochrome controller icon in the tray).
pub const DESKTOP_GAME_MODE: u32 = 16;
/// `flags` value for [`MSG_DESKTOP_CONNECT`]: the close button does not end the program, which gets
/// [`KeyCode::CloseWindow`] instead (Standard edition).
///
/// A program can have several windows: `key_ch` of the [`DesktopPacket`] in its requests is the
/// number of the window that it means, from 1 on; 0 is the only window of other programs.
/// [`MSG_DESKTOP_EXIT_TO_SHELL`] with a number closes one window. Numbered windows also get
/// movements without a button, [`KeyCode::KeyDown`], [`KeyCode::KeyUp`], [`KeyCode::Focus`] and
/// [`KeyCode::PointerLeave`], and connecting again with `shm_id` 0 changes their title.
pub const DESKTOP_ASKS_CLOSE: u32 = 32;
/// `flags` value for [`MSG_DESKTOP_CONNECT`]: a menu or a hint that belongs to window `reserved` of
/// the same program (Standard edition). It has no frame, never gets the keyboard and is not in the
/// dock. `arg` is its place from the upper left corner of the picture of that window, as from
/// [`DesktopPacket::set_pointer_xy`]. With `shm_id` 0 the reply has the size of the room for menus
/// on the screen, and in `arg` where that window is in it. It gets [`KeyCode::CloseWindow`] when the
/// user clicks somewhere else on the desktop.
pub const DESKTOP_POPUP: u32 = 64;
/// [`MSG_DESKTOP_CONNECT`] flag (Standard edition): a window of a program made for Linux. Its icon
/// gets a small penguin.
pub const DESKTOP_LINUX: u32 = 128;
/// [`MSG_DESKTOP_CONNECT`] flag (Standard edition): the question of Guardian ([`SVC_GUARDIAN`]), which
/// no other program may open. Everything else gets dark, and only this window gets keys and clicks
/// until it closes. `arg` = user number of the account that shall answer; `EACCES` if it does not use
/// the computer now or has locked it.
pub const DESKTOP_GUARDIAN: u32 = 256;
/// [`MSG_DESKTOP_CONNECT`] flag (Standard edition): pixels are premultiplied `0xAARRGGBB` and
/// alpha-blended onto the desktop behind the window. Borderless alpha windows draw their own
/// shadow instead of the compositor's rectangular drop shadow.
pub const DESKTOP_ALPHA: u32 = 512;
/// Bits of `flags` for [`MSG_DESKTOP_CONNECT`] from here on: the width in pixels of a panel at the
/// left edge of the window that the desktop may show as glass in a theme of glass, where its
/// pixels have the color of panels (Standard edition).
pub const DESKTOP_SIDE_SHIFT: u32 = 16;
/// `arg` values for [`MSG_DESKTOP_LAUNCH`] when `text` is a path instead of a program (Standard
/// edition). The started program gets the path as `text` in the reply to
/// [`MSG_DESKTOP_CONNECT`].
pub const LAUNCH_FOLDER: u64 = 1;
pub const LAUNCH_TEXT: u64 = 2;
pub const LAUNCH_PROGRAM: u64 = 3;
pub const LAUNCH_SOUND: u64 = 4;
pub const LAUNCH_PICTURE: u64 = 5;
/// Shows what is known about a file or folder.
pub const LAUNCH_INFO: u64 = 6;
/// Asks whether a file or folder shall be deleted, or everything in the Trash.
pub const LAUNCH_DELETE: u64 = 7;
/// `text` is a message. For an error, it can also be a path, with the positive error number in the
/// upper 32 bits of `arg`. The started program gets `arg` in the reply, too.
pub const LAUNCH_ERROR: u64 = 8;
pub const LAUNCH_WARNING: u64 = 9;
pub const LAUNCH_NOTICE: u64 = 10;
/// Shows a TrueType font (Standard edition).
pub const LAUNCH_FONT: u64 = 11;
/// Copies files in a window that shows how far it got. The text is the path of a file whose first
/// line is the target folder and the others what goes there (Standard edition).
pub const LAUNCH_COPY: u64 = 12;
/// Shows a package (`.hspkg`) and offers to install it (Standard edition).
pub const LAUNCH_PACKAGE: u64 = 13;
/// Uses a picture as the wallpaper (Standard edition).
pub const LAUNCH_WALLPAPER: u64 = 14;
/// Makes the picture of the account of a file. Standard edition only.
pub const LAUNCH_FACE: u64 = 15;

/// Plays a sound of the desktop, whose number is in the first byte. If the second byte is 1, it is played
/// even if the user has turned it off (Standard edition). No reply.
pub const MSG_SOUND_PLAY: u64 = 0xB01;
/// The settings of [`SVC_SOUNDS`] have changed. No reply.
pub const MSG_SOUND_SETTINGS: u64 = 0xB02;

/// Any request to [`SVC_CLOCK`]. The reply is a [`ClockPacket`], or empty without a clock. Its
/// `flags` are the milliseconds since that second began, as far as they are known, else 0 (Standard
/// edition): the time in all programs then moves on evenly.
pub const MSG_CLOCK_READ: u64 = 0xA01;
/// Sets the clock to the [`ClockPacket`] in the message (Standard edition). If bit 0 of `flags` is
/// set, the time comes from NTP and the driver remembers when it was synchronized.
pub const MSG_CLOCK_SET: u64 = 0xA02;
/// Asks when the clock was last synchronized with NTP (Standard edition). The reply is a
/// [`ClockPacket`], or empty if it has not been synchronized since the start.
pub const MSG_CLOCK_SYNC_INFO: u64 = 0xA03;
pub const MSG_CLOCK_ACK: u64 = 0xAFF;

/// Power management sub-commands passed to [`SyscallId::PowerControl`] and [`MSG_DESKTOP_POWER`].
pub const POWER_CMD_REBOOT: usize = 1;
pub const POWER_CMD_SHUTDOWN: usize = 2;
/// Returns whether the power button was pressed since the last call. Only for the system
/// (Standard only).
pub const POWER_CMD_BUTTON: usize = 0x80;

/// Maximum inline payload size inside [`IpcMessage`].
pub const IPC_MAX_DATA: usize = 96;

/// Read-only page of every program with what [`SyscallId::SpawnElfWith`] passed (zeros
/// otherwise): `b"ARGS"`, a `u32` length, then the bytes. Standard edition.
pub const START_INFO: usize = 0x7FFF_F000;
/// Most bytes after the magic and the length.
pub const START_INFO_MAX: usize = 4096 - 8;

/// Request of [`SyscallId::SpawnElfWith`]: name, program and start information, as addresses and
/// lengths in the caller's memory.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpawnRequest {
    pub name: usize,
    pub name_len: usize,
    pub elf: usize,
    pub elf_len: usize,
    pub info: usize,
    pub info_len: usize,
}

/// Maximum VFS path bytes carried inside [`VfsPacket`].
pub const VFS_MAX_PATH: usize = 64;
/// Longest path in [`VFS_PATH_IN_MEMORY`] requests (Standard edition).
pub const VFS_LONG_PATH: usize = 256;
/// Bit of `VfsPacket::flags` in `MSG_VFS_WRITE_AT` (Standard edition): the answer comes before the
/// data is safe from a power failure, which is faster.
pub const VFS_WRITE_SOON: u8 = 1;
/// Bit of `VfsPacket::flags` in replies about a file (Standard edition): somebody wants to know when
/// it is opened, read or closed ([`WATCH_HAPPENED`]).
pub const VFS_WATCHED: u8 = 4;
/// Bit of `VfsPacket::flags` (Standard edition): the path has more than [`VFS_MAX_PATH`] bytes and
/// is in shared memory. `VfsPacket::path` starts with the number of that memory (`u64`).
pub const VFS_PATH_IN_MEMORY: u8 = 2;

/// ELF `e_machine` constants used to dispatch native vs ARM64 `.hsapp` binaries.
pub mod elf_machine {
    pub const EM_386: u16 = 0x03;
    pub const EM_X86_64: u16 = 0x3E;
    pub const EM_AARCH64: u16 = 0xB7;
}

/// Where the kernel puts an ARM64 program for `arm64-runner` (Standard edition): its length as a
/// `u64` in the first page, its bytes from the next page on. Read-only.
pub const ARM64_PROGRAM: usize = 0x7000_0000;
/// The largest ARM64 program that the kernel accepts.
pub const ARM64_PROGRAM_MAX: usize = 8 * 1024 * 1024;

/// Software interrupt for system calls on `x86` and `x86_64` (Standard edition).
pub const SYSCALL_VECTOR: u8 = 0x80;

/// The addresses where a program can have shared memory.
pub const SHM_AREA: core::ops::Range<usize> = 0x2000_0000..0x5000_0000;

/// System call numbers shared identically with `hollow-star-os-deck`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum SyscallId {
    Exit = 0,
    Yield = 1,
    GetPid = 2,
    SpawnElf = 3,
    WaitPid = 4,
    GetSysCaps = 5,
    PowerControl = 6,
    /// Like [`Self::SpawnElf`], with arguments for the new program: `a` points to a
    /// [`SpawnRequest`]. Standard edition.
    SpawnElfWith = 7,
    /// Copies the calling program: the copy gets `0`, the caller the new process id. Shared memory
    /// and devices stay with the caller. Standard edition.
    Fork = 8,
    /// Replaces the calling program by another one and keeps its process id: `a` points to a
    /// [`SpawnRequest`]. Returns only on errors. Standard edition.
    Exec = 9,
    PortCreate = 10,
    /// Waits for room at the port, unless the third argument is [`PORT_NO_WAIT`] (Standard edition).
    PortSend = 11,
    PortRecv = 12,
    PortCall = 13,
    /// Answers a call. `EPIPE` (Standard edition) when the caller no longer waits: a signal or
    /// its end let go of the call, and the answer goes nowhere.
    PortReply = 14,
    ServiceRegister = 20,
    ServiceLookup = 21,
    GetUartMmioInfo = 30,
    GetSdMmioInfo = 31,
    IrqBind = 32,
    IrqAck = 33,
    GetFbMmioInfo = 34,
    MapFbPhys = 35,
    AllocDmaPage = 36,
    GetAudioMmioInfo = 37,
    GetUsbMmioInfo = 38,
    GetI2cMmioInfo = 39,
    ShmCreate = 40,
    ShmAllowPort = 41,
    ShmMap = 42,
    ShmUnmap = 43,
    GetV3dMmioInfo = 44,
    /// Maps firmware-allocated VideoCore memory (`MSG_FB_GPU_MEM_ALLOC`) into `drv-v3d`:
    /// `x0 = phys_addr, x1 = size_bytes`; returns the user VA. Bounded to the VideoCore RAM
    /// window, at most `GPU_MEM_MAP_MAX` bytes, once per process (TBA-2.2).
    MapGpuMem = 45,
    /// Physical base of a shared surface for the GPU: `x0 = shm_id, x1 = bytes needed`. Only
    /// for `drv-v3d`, only for regions it was authorised on, only when physically contiguous
    /// (TBA-2.3b).
    GpuShmPhys = 46,
    /// Mach-like dynamic virtual page allocator (`mach_vm_allocate`): `arg0 = num_pages`.
    VmAllocate = 50,
    /// Mach-like W^X page protection updater (`mach_vm_protect`): `arg0 = va, arg1 = pages, arg2 = vm_prot`.
    VmProtect = 51,
    /// Copies text about the hardware (Standard edition): `arg0 = buffer, arg1 = length,
    /// arg2 = offset in the text`. Returns the number of bytes, 0 at the end.
    GetHardwareText = 96,
    /// Maps memory of the BIOS (Standard edition): `arg0 = physical address, arg1 = bytes`. Only
    /// for drivers that run ACPI code.
    MapFirmware = 97,
    /// Running programs (Standard edition): `arg0 = buffer of [`ProcessInfo`], arg1 = how many
    /// fit`. Returns how many were written.
    ProcessList = 98,
    /// Ends a program (Standard edition): `arg0 = pid`. `EPERM` for parts of the system.
    ProcessKill = 99,
    /// Copies the last messages of the kernel (Standard edition), like [`Self::GetHardwareText`].
    KernelLog = 100,
    /// PCI devices without a built-in driver (Standard edition): `arg0 = buffer of
    /// [`PciDeviceInfo`], arg1 = how many fit`. Returns how many were written.
    PciDevices = 101,
    /// Starts a driver from disk with one of the [`Self::PciDevices`] (Standard edition):
    /// `arg0` points to a [`SpawnRequest`], `arg1` is the index of the device. Only `init` may
    /// call it, and only for a device that no running driver has. The driver finds the device
    /// with `GetUsbMmioInfo` index 0, kind [`PCI_DEVICE`].
    SpawnDriver = 102,
    /// Signals (Standard edition): `arg0` = code that runs handlers, `arg1` = mask of caught
    /// signals, `arg2` = mask of ignored ones (bit `n` = signal `n`, see [`signal`]). The kernel
    /// starts `arg0` with the signal number and a [`signal::Frame`] address (`rdi`, `rsi` on
    /// `x86_64`; `eax`, `edx` on `x86`), on the program's stack, with the signal blocked.
    SignalSetup = 103,
    /// Sends signal `arg1` (Standard edition) to process `arg0`, or to process group `-arg0`.
    /// Signal 0 only checks. Allowed to the process itself, its descendants and its ancestors.
    SignalSend = 104,
    /// Returns from a signal handler (Standard edition): `arg0` = its [`signal::Frame`].
    SignalReturn = 105,
    /// Moves process `arg0` (`0` = the caller, or one of its children) into group `arg1`
    /// (`0` = its own pid) (Standard edition).
    SetProcessGroup = 106,
    /// Process group of `arg0` (`0` = the caller) (Standard edition).
    GetProcessGroup = 107,
    /// Changes the blocked signals (Standard edition): `arg0` = [`signal::BLOCK`],
    /// [`signal::UNBLOCK`] or [`signal::SET_MASK`], `arg1` = mask. Returns the previous mask.
    SignalMask = 108,
    /// Blocks signals `arg0` until one of the others comes, then restores the mask after its
    /// handler (Standard edition, `sigsuspend`). Returns `EINTR`.
    SignalWait = 109,
    /// Timer of `SIGALRM` (Standard edition, `alarm`, `setitimer`): the signal comes after
    /// `arg0` ms and then every `arg1` ms (`0` = once); `arg0 = 0` stops it. With `arg2 = 1` only
    /// asks. Returns the ms that were left of the previous timer. 10 ms steps.
    SignalAlarm = 110,
    /// User number of process `arg0` (`0` = the caller), which the kernel keeps for servers that
    /// must not trust what clients say about themselves (Standard edition). `0` is the system.
    ProcessUser = 111,
    /// User number that programs started by the caller get from now on (Standard edition). Only
    /// processes of the system (user `0`) may call it; others get `EPERM`. Copies made by `Fork`
    /// keep the user of their parent.
    SetChildUser = 112,
    /// Timer ticks in which each processor ran something else than its idle thread, since the
    /// start (Standard edition): writes `[u64; 8]` to `arg0` and returns the number of
    /// processors. If `arg1` is not 0, writes `[u32; 4]` there: how many threads wanted a processor
    /// on average in the last 1, 5 and 15 minutes, times [`LOAD_ONE`], and how many want one now.
    CpuTimes = 113,
    /// Starts a new OS thread in the caller's address space (`args = [entry, stack_top, arg, 0]`,
    /// Standard edition). Returns the new thread ID (`tid > 0`).
    ThreadCreate = 114,
    /// Exits only the calling thread (`args = [retval, 0, 0, 0]`, Standard edition). If it is the
    /// last live thread of the process, exits the process with code `0`.
    ThreadExit = 115,
    /// Waits for thread `tid` of the same process to finish (`args = [tid, out_retval_ptr, 0, 0]`,
    /// Standard edition).
    ThreadJoin = 116,
    /// Returns the calling thread's unique ID (`tid > 0`, Standard edition).
    GetTid = 117,
    /// Sleeps the calling thread for `ms` milliseconds (`args = [ms, 0, 0, 0]`, Standard edition).
    ThreadSleep = 118,
    /// Physical page numbers of shared memory (Standard edition): `arg0 = shm_id, arg1 = buffer of
    /// u32, arg2 = first page, arg3 = how many fit`. Returns how many were written. Only for
    /// drivers of PCI devices, which can reach all memory anyway.
    ShmPages = 119,
    /// Work close to the hardware for the kernel console `star>` (Standard edition): `arg0` points
    /// to a [`KernelRequest`]. Only for processes that the file server has let in after checking
    /// the password (`MSG_VFS_CONSOLE`), else `EPERM`.
    KernelConsole = 120,
    /// Lets a process map shared memory of the caller (Standard edition): `arg0 = shm_id,
    /// arg1 = process`. For servers that know the process from its request.
    ShmAllowProcess = 121,
    /// Makes shared memory of the caller larger (Standard edition): `arg0 = shm_id, arg1 = bytes`.
    /// What is mapped already stays as it is; who maps it again gets all of it.
    ShmGrow = 122,
    /// Maps shared memory at a wanted place (Standard edition): `arg0 = shm_id, arg1 = address or
    /// 0, arg2 = pages or 0 for all`. Returns the address.
    ShmMapAt = 123,
    /// Takes back one mapping at `arg1` of shared memory `arg0` (Standard edition).
    ShmUnmapAt = 124,
    /// More about process `arg0` (Standard edition): writes a [`ProcessStatus`] to `arg1` unless it
    /// is 0, and what the program found at [`START_INFO`] (arguments and variables) to `arg2`, at
    /// most `arg3` bytes. Returns the length of that. The arguments and variables are only for the
    /// system and programs of the same user, others get `EPERM` when `arg3` is not 0.
    ProcessStatus = 125,
    /// The swap file (Standard edition). `arg0` = [`SWAP_INFO`]: writes `[u32; 4]` to `arg1`: pages
    /// in the file, how many of them are free, pages read and written so far. All zero without a swap
    /// file. The others are for the program that has the file open, a part of the system:
    /// [`SWAP_START`] with the size in pages in `arg1`, once, and then [`SWAP_NEXT`] again and again.
    /// That one says in `arg2` how the last job went (`0` = good), waits, and writes the next job to
    /// `arg3` as `[u32; 4]`: [`SWAP_READ`] or [`SWAP_WRITE`], first page in the file, number of pages
    /// and `0`. The pages are at `arg1`, which has room for [`SWAP_PAGES`].
    ///
    /// With `0` pages in [`SWAP_START`] there is no file, and the program only waits. With
    /// [`SWAP_CHANGE`] the system user has all pages brought back to memory. `SWAP_NEXT` then fails
    /// with `EAGAIN`, and the program shall start again with the size that is wanted now; the caller
    /// waits for that. `ENOMEM` and no change if there is not enough memory.
    Swap = 126,
    /// For a program that runs code made for another system, such as Linux (Standard edition).
    /// `arg0` = [`FOREIGN_HANDLER`]: system calls from outside the addresses `arg2..arg3` start the
    /// code at `arg1` (inside them, `0` = none), with the address of a [`signal::Frame`] as the first
    /// argument (`edx` on `x86`). `SignalReturn` goes back to the foreign code with the registers in
    /// it. [`FOREIGN_THREAD_POINTER`]: base of `fs`, or of `gs` with `arg2` = `1`, of the calling thread
    /// (`x86_64`).
    /// [`FOREIGN_MAP`]: zeroed, writable memory at address `arg1`, `arg2` pages, where nothing is.
    /// On `x86_64` that may also be from 4 GiB to the end of the user half, for as many pages as wished.
    /// [`FOREIGN_UNMAP`]: gives such memory back, also that of `VmAllocate`.
    /// With `arg3` = `1` only what is in it: the pages are zeroed and keep their rights.
    /// [`FOREIGN_WAIT`]: sleeps if the `u32` at `arg1` is `arg2`, until a thread of the process wakes
    /// it or for `arg3` milliseconds (`usize::MAX` = no limit). `EAGAIN` for another value, `ETIMEDOUT`.
    /// [`FOREIGN_WAKE`]: wakes at most `arg2` threads that wait at `arg1` and returns how many.
    /// [`FOREIGN_SWITCH`]: `arg1` = `1` allows [`FOREIGN_HANDLER`], which is `EPERM` when the computer
    /// starts, `0` forbids it (`EBUSY` while a program uses it). Only the system may do that, but any
    /// program may ask with another number. Returns `1` if it is allowed.
    /// [`FOREIGN_AREA`]: the next memory of the program from address `arg1` on: writes its start, its
    /// end and its rights ([`vm_prot`]) as three `u64` to `arg2`. Returns `0` if there is none.
    /// [`FOREIGN_CLOCK`]: writes the address of the uptime in milliseconds (`u64`) to `arg1`. The kernel
    /// changes it with every tick, and all programs can read it, on `x86_64` only (else `ENOSYS`).
    /// [`FOREIGN_NAME`]: the name of the process is [`FOREIGN_PREFIX`] and the `arg2` bytes at `arg1`
    /// from now on, as far as they fit. `EPERM` for a thread without a handler.
    /// [`FOREIGN_STACK`]: the memory `arg1..arg2` is the stack for the handler of the calling thread
    /// (`0, 0` = the handler uses the stack of the foreign code). A call from code that is on that
    /// stack already goes on below it.
    Foreign = 127,
    /// Starts a program with the rights of the system as a child of another process (Standard
    /// edition): `arg0` points to a [`SpawnRequest`], `arg1` = the parent. Only for the process that
    /// offers [`SVC_GUARDIAN`], else `EPERM`.
    SpawnFor = 128,
    /// Which application process `arg0` belongs to (Standard edition): writes the text of
    /// [`Self::SetChildApp`] to `arg1` (at most [`APP_NAME`] bytes) and returns its length, `0` if the
    /// system started it without one. `EPERM` for processes of other users, unless the system asks.
    ProcessApp = 129,
    /// Text at `arg0` with `arg1` bytes (at most [`APP_NAME`]) that programs started by the caller get
    /// from now on (Standard edition). They pass it on to all of theirs. Only processes of the
    /// system (user `0`) may call it; others get `EPERM`.
    SetChildApp = 130,
    /// PCI device control for Ring-3 `.dkex` drivers (Standard edition): `arg0 = ptr to PciRequest`.
    /// Supports querying 32/64-bit BARs, mapping MMIO/VRAM with UC or PAT Write-Combining, safe
    /// config-space access, and enabling PCI MSI interrupts for the caller's own assigned device.
    PciControl = 131,
}

impl SyscallId {
    /// Converts a raw syscall number into [`SyscallId`].
    pub const fn from_raw(raw: usize) -> Option<Self> {
        match raw {
            0 => Some(Self::Exit),
            1 => Some(Self::Yield),
            2 => Some(Self::GetPid),
            3 => Some(Self::SpawnElf),
            4 => Some(Self::WaitPid),
            5 => Some(Self::GetSysCaps),
            6 => Some(Self::PowerControl),
            7 => Some(Self::SpawnElfWith),
            8 => Some(Self::Fork),
            9 => Some(Self::Exec),
            10 => Some(Self::PortCreate),
            11 => Some(Self::PortSend),
            12 => Some(Self::PortRecv),
            13 => Some(Self::PortCall),
            14 => Some(Self::PortReply),
            20 => Some(Self::ServiceRegister),
            21 => Some(Self::ServiceLookup),
            30 => Some(Self::GetUartMmioInfo),
            31 => Some(Self::GetSdMmioInfo),
            32 => Some(Self::IrqBind),
            33 => Some(Self::IrqAck),
            34 => Some(Self::GetFbMmioInfo),
            35 => Some(Self::MapFbPhys),
            36 => Some(Self::AllocDmaPage),
            37 => Some(Self::GetAudioMmioInfo),
            38 => Some(Self::GetUsbMmioInfo),
            39 => Some(Self::GetI2cMmioInfo),
            44 => Some(Self::GetV3dMmioInfo),
            45 => Some(Self::MapGpuMem),
            46 => Some(Self::GpuShmPhys),
            40 => Some(Self::ShmCreate),
            41 => Some(Self::ShmAllowPort),
            42 => Some(Self::ShmMap),
            43 => Some(Self::ShmUnmap),
            50 => Some(Self::VmAllocate),
            51 => Some(Self::VmProtect),
            96 => Some(Self::GetHardwareText),
            97 => Some(Self::MapFirmware),
            98 => Some(Self::ProcessList),
            99 => Some(Self::ProcessKill),
            100 => Some(Self::KernelLog),
            101 => Some(Self::PciDevices),
            102 => Some(Self::SpawnDriver),
            103 => Some(Self::SignalSetup),
            104 => Some(Self::SignalSend),
            105 => Some(Self::SignalReturn),
            106 => Some(Self::SetProcessGroup),
            107 => Some(Self::GetProcessGroup),
            108 => Some(Self::SignalMask),
            109 => Some(Self::SignalWait),
            110 => Some(Self::SignalAlarm),
            111 => Some(Self::ProcessUser),
            112 => Some(Self::SetChildUser),
            113 => Some(Self::CpuTimes),
            114 => Some(Self::ThreadCreate),
            115 => Some(Self::ThreadExit),
            116 => Some(Self::ThreadJoin),
            117 => Some(Self::GetTid),
            118 => Some(Self::ThreadSleep),
            119 => Some(Self::ShmPages),
            120 => Some(Self::KernelConsole),
            121 => Some(Self::ShmAllowProcess),
            122 => Some(Self::ShmGrow),
            123 => Some(Self::ShmMapAt),
            124 => Some(Self::ShmUnmapAt),
            125 => Some(Self::ProcessStatus),
            126 => Some(Self::Swap),
            127 => Some(Self::Foreign),
            128 => Some(Self::SpawnFor),
            129 => Some(Self::ProcessApp),
            130 => Some(Self::SetChildApp),
            131 => Some(Self::PciControl),
            _ => None,
        }
    }
}

pub const SWAP_INFO: usize = 0;
pub const SWAP_START: usize = 1;
pub const SWAP_NEXT: usize = 2;
pub const SWAP_CHANGE: usize = 3;
/// Jobs of [`SyscallId::Swap`]: read one page from the file, or write pages to it.
pub const SWAP_READ: u32 = 1;
pub const SWAP_WRITE: u32 = 2;
/// Most pages in one job.
pub const SWAP_PAGES: usize = 16;

pub const FOREIGN_HANDLER: usize = 0;
pub const FOREIGN_THREAD_POINTER: usize = 1;
pub const FOREIGN_MAP: usize = 2;
pub const FOREIGN_UNMAP: usize = 3;
pub const FOREIGN_WAIT: usize = 4;
pub const FOREIGN_WAKE: usize = 5;
pub const FOREIGN_SWITCH: usize = 6;
pub const FOREIGN_AREA: usize = 7;
pub const FOREIGN_CLOCK: usize = 8;
pub const FOREIGN_NAME: usize = 9;
pub const FOREIGN_STACK: usize = 10;
/// Names of processes with foreign programs begin with it, so they cannot look like ours.
pub const FOREIGN_PREFIX: &str = "linux-";

/// Page protection bitflags for [`SyscallId::VmProtect`] (W^X enforced: WRITE | EXEC is invalid).
pub mod vm_prot {
    pub const READ: usize = 1 << 0;
    pub const WRITE: usize = 1 << 1;
    pub const EXEC: usize = 1 << 2;
    pub const RO: usize = READ;
    pub const RW: usize = READ | WRITE;
    pub const RX: usize = READ | EXEC;
    /// Only for foreign programs ([`super::SyscallId::Foreign`]): the pages are writable until they are
    /// executed, and executable until they are written, but never both at the same time.
    pub const RWX: usize = RW | EXEC;
}

/// Negative POSIX-aligned error codes returned by syscalls.
pub mod errno {
    pub const EPERM: isize = -1;
    pub const ENOENT: isize = -2;
    pub const EIO: isize = -5;
    pub const EAGAIN: isize = -11;
    pub const ENOMEM: isize = -12;
    /// Wrong password (Standard edition).
    pub const EACCES: isize = -13;
    pub const EFAULT: isize = -14;
    /// Resource already in use (e.g. a one-shot mapping was already made).
    pub const EBUSY: isize = -16;
    /// No such device (e.g. GPU block not powered / not emulated).
    pub const ENODEV: isize = -19;
    pub const EINVAL: isize = -22;
    /// Resource deadlock avoided (Standard edition).
    pub const EDEADLK: isize = -35;
    pub const ENOSYS: isize = -38;
    /// The program was ended, or a signal came, while it waited.
    pub const EINTR: isize = -4;
    /// No such process or process group (Standard edition).
    pub const ESRCH: isize = -3;
    /// No child to wait for (Standard edition).
    pub const ECHILD: isize = -10;
    // Sockets of `svc.net` (Standard edition), with the numbers of Linux.
    pub const EBADF: isize = -9;
    pub const EPIPE: isize = -32;
    pub const ENOTSOCK: isize = -88;
    pub const EMSGSIZE: isize = -90;
    pub const EPROTONOSUPPORT: isize = -93;
    pub const EOPNOTSUPP: isize = -95;
    pub const EAFNOSUPPORT: isize = -97;
    pub const EADDRINUSE: isize = -98;
    pub const EADDRNOTAVAIL: isize = -99;
    pub const ENETUNREACH: isize = -101;
    pub const ECONNRESET: isize = -104;
    pub const ENOBUFS: isize = -105;
    pub const EISCONN: isize = -106;
    pub const ENOTCONN: isize = -107;
    pub const ETIMEDOUT: isize = -110;
    pub const ECONNREFUSED: isize = -111;
    pub const EHOSTUNREACH: isize = -113;
    pub const EALREADY: isize = -114;
    pub const EINPROGRESS: isize = -115;
}

/// One running program, for the task manager (Standard edition).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct ProcessInfo {
    pub pid: u32,
    pub parent: u32,
    /// Timer ticks (1/100 s) in which it ran.
    pub ticks: u64,
    pub name: [u8; PROCESS_NAME],
    pub name_len: u8,
    /// Part of the system: it cannot be ended.
    pub system: u8,
    /// User number of the account it works for, or 0.
    pub user: u16,
    /// Its own memory and the shared memory that it has made, in KiB.
    pub memory_kib: u32,
}

pub const PROCESS_NAME: usize = 24;
/// [`SyscallId::PortSend`] returns `EAGAIN` instead of waiting.
pub const PORT_NO_WAIT: usize = 1;
/// Longest text of [`SyscallId::SetChildApp`].
pub const APP_NAME: usize = 96;

/// More about one running program (Standard edition), see [`SyscallId::ProcessStatus`].
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ProcessStatus {
    /// Timer ticks (1/100 s) in which it ran.
    pub ticks: u64,
    /// Timer ticks from the start of the system to its own.
    pub started: u64,
    pub parent: u32,
    pub group: u32,
    pub user: u32,
    pub threads: u32,
    /// From 1 to 120, see `docs/architecture.md`.
    pub priority: u32,
    /// The processor it ran on last.
    pub cpu: u32,
    /// Its own memory and the shared memory that it has made, in KiB.
    pub memory_kib: u32,
    /// `R` runs or wants to, `S` waits, `T` is stopped by a signal.
    pub state: u8,
    pub name_len: u8,
    pub _pad: [u8; 2],
    pub name: [u8; PROCESS_NAME],
}

const _: () = assert!(core::mem::size_of::<ProcessStatus>() == 72);

/// One thread in the load averages of [`SyscallId::CpuTimes`].
pub const LOAD_ONE: u32 = 1 << 11;

/// A PCI device without a built-in driver (Standard edition), see [`SyscallId::PciDevices`].
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PciDeviceInfo {
    pub vendor: u16,
    pub product: u16,
    /// Class, subclass and programming interface.
    pub class: u32,
    /// Process of the driver that has it, 0 if none.
    pub owner: u64,
    /// Physical address and size of its first memory BAR (0 if none).
    pub memory: u64,
    pub memory_bytes: u64,
    /// First port of its first port BAR (0 if none), and its number of ports.
    pub port: u16,
    pub port_count: u16,
    pub irq: u8,
    pub _pad: [u8; 3],
}

/// Operations for [`SyscallId::PciControl`] (Standard edition).
pub const PCI_OP_BAR_INFO: u32 = 1;
pub const PCI_OP_MAP_BAR: u32 = 2;
pub const PCI_OP_CFG_READ: u32 = 3;
pub const PCI_OP_CFG_WRITE: u32 = 4;
pub const PCI_OP_ENABLE_MSI: u32 = 5;

/// Flags returned in [`PciRequest::flags`] by [`PCI_OP_BAR_INFO`].
pub const PCI_BAR_IO: u32 = 1;
pub const PCI_BAR_64: u32 = 2;
pub const PCI_BAR_PREFETCH: u32 = 4;

/// Flags passed in [`PciRequest::flags`] to [`PCI_OP_MAP_BAR`].
/// Maps the BAR region with PAT Write-Combining (`Access::Screen`) for fast VRAM writes.
pub const PCI_MAP_WC: u32 = 1;

/// Request/reply packet for [`SyscallId::PciControl`] (Standard edition).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PciRequest {
    /// One of `PCI_OP_*`.
    pub op: u32,
    /// Index among the caller's assigned PCI devices (usually `0`).
    pub device_index: u32,
    /// BAR index (`0..=5`) for `BAR_INFO`/`MAP_BAR`, or 4-byte aligned config offset for `CFG_*`.
    pub bar_or_offset: u32,
    /// `PCI_MAP_*` on input for `MAP_BAR`, `PCI_BAR_*` on output for `BAR_INFO`.
    pub flags: u32,
    /// Input/output argument 0:
    /// - `BAR_INFO`: out = physical base address
    /// - `MAP_BAR`: in = byte offset within BAR, out = mapped virtual address
    /// - `CFG_READ`: out = 32-bit value; `CFG_WRITE`: in = 32-bit value
    /// - `ENABLE_MSI`: in = target IPC port id, out = allocated MSI IRQ number (`16..24`)
    pub arg0: u64,
    /// Input/output argument 1:
    /// - `BAR_INFO`: out = BAR size in bytes
    /// - `MAP_BAR`: in = bytes to map (`0` = full BAR up to kernel limit)
    pub arg1: u64,
}

/// Request of [`SyscallId::KernelConsole`]. What is read comes back in `value`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct KernelRequest {
    /// One of [`kernel_console`].
    pub what: u32,
    /// Bytes to read or write: 1, 2 or 4.
    pub size: u32,
    pub place: u64,
    pub value: u64,
}

/// What a [`KernelRequest`] asks for.
pub mod kernel_console {
    /// Lets process `place` in. Only the file server may ask for it. The programs that the process
    /// starts do not get the right, and it loses it when it becomes another program.
    pub const ALLOW: u32 = 1;
    /// Reads or writes physical memory or registers of devices at `place`.
    pub const READ_MEMORY: u32 = 2;
    pub const WRITE_MEMORY: u32 = 3;
    /// Port `place`.
    pub const READ_PORT: u32 = 4;
    pub const WRITE_PORT: u32 = 5;
    /// 32 bits of the settings of a PCI device: `place` is `bus << 16 | device << 11 |
    /// function << 8 | offset`.
    pub const READ_PCI: u32 = 6;
    pub const WRITE_PCI: u32 = 7;
    /// Model-specific register `place` of the processor that happens to run the request. `EFAULT`
    /// if it has none with this number.
    pub const READ_MSR: u32 = 8;
    pub const WRITE_MSR: u32 = 9;
    /// Control register `place` (0, 2, 3 or 4).
    pub const READ_CONTROL: u32 = 10;
    /// Ends any process but `init`, also parts of the system.
    pub const END_PROCESS: u32 = 11;
    /// Stops the system with the crash screen.
    pub const CRASH: u32 = 12;
    /// Whether process `place` was let in (`value` 1) or not (0). Any program of the system may ask,
    /// for example a driver that others ask for sectors of a disk.
    pub const IS_ALLOWED: u32 = 13;
}

/// Exit code of a process ended with [`SyscallId::ProcessKill`].
pub const KILLED_EXIT_CODE: usize = 137;

impl ProcessInfo {
    pub fn name(&self) -> &str {
        let len = usize::from(self.name_len).min(PROCESS_NAME);
        core::str::from_utf8(&self.name[..len]).unwrap_or("?")
    }
}

/// Capability rights bitmask for IPC ports.
pub mod rights {
    pub const SEND: u32 = 1 << 0;
    pub const RECEIVE: u32 = 1 << 1;
    pub const MANAGE: u32 = 1 << 2;
    pub const ALL: u32 = SEND | RECEIVE | MANAGE;
}

/// Fixed 128-byte IPC message passed between Ring-3 ports.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct IpcMessage {
    /// User-defined operation code (`MSG_*`).
    pub tag: u64,
    /// Stamped by kernel on delivery with the sender's process ID (`0` for kernel IRQ notify).
    pub sender_pid: u64,
    /// Kernel-supplied one-shot reply port handle for synchronous `port_call`.
    pub reply_port: u64,
    /// Valid byte count inside `data` (`0..=96`).
    pub len: u32,
    /// Optional status / flags field.
    pub flags: u32,
    /// Inline message payload.
    pub data: [u8; IPC_MAX_DATA],
}

const _: () = assert!(core::mem::size_of::<IpcMessage>() == 128);

impl IpcMessage {
    /// Creates an empty zeroed [`IpcMessage`] with `tag`.
    pub const fn new(tag: u64) -> Self {
        Self {
            tag,
            sender_pid: 0,
            reply_port: 0,
            len: 0,
            flags: 0,
            data: [0; IPC_MAX_DATA],
        }
    }

    /// Creates an [`IpcMessage`] containing up to [`IPC_MAX_DATA`] bytes from `bytes`.
    pub fn from_bytes(tag: u64, bytes: &[u8]) -> Self {
        let mut msg = Self::new(tag);
        let copy_len = bytes.len().min(IPC_MAX_DATA);
        msg.data[..copy_len].copy_from_slice(&bytes[..copy_len]);
        msg.len = copy_len as u32;
        msg
    }

    /// Returns the valid payload slice.
    pub fn payload(&self) -> &[u8] {
        let len = (self.len as usize).min(IPC_MAX_DATA);
        &self.data[..len]
    }
}

/// UART controller variant exposed to the userspace serial driver.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum UartKind {
    Pl011 = 0,
    MiniUart = 1,
    Ns16550IoPort = 2,
}

/// Device MMIO / I/O capability metadata returned to the userspace serial driver.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct UartMmioInfo {
    /// Mapped virtual base address or I/O port base of the UART.
    pub virt_base: usize,
    /// Controller type (`0` = PL011, `1` = Mini-UART, `2` = PC 16550 I/O port).
    pub kind: u32,
    /// IRQ to bind (Standard edition; padding on Deck).
    pub irq_num: u32,
}

/// Device MMIO + IRQ metadata returned to the userspace block/SD driver.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SdMmioInfo {
    /// Address of the registers. For [`DISK_IDE`]: command port, and control port in the upper
    /// 16 bits. For [`DISK_RAM`]: address of the data.
    pub virt_base: usize,
    /// For [`DISK_RAM`]: number of sectors.
    pub irq_num: u32,
    /// Controller type on the Standard edition (padding on Deck).
    pub kind: u32,
}

/// [`SdMmioInfo::kind`]: one IDE channel. The upper 16 bits are the first port of its registers for
/// bus master DMA, or 0 without them.
pub const DISK_IDE: u32 = 1;
/// [`SdMmioInfo::kind`]: AHCI controller.
pub const DISK_AHCI: u32 = 2;
/// [`SdMmioInfo::kind`]: disk image in memory.
pub const DISK_RAM: u32 = 3;
/// [`SdMmioInfo::kind`]: NVM Express PCIe SSD controller (`drv-ata`, Standard edition).
pub const DISK_NVME: u32 = 4;
pub use sd::{SD_INFO_CARD, SD_INFO_DISC};

/// System hardware, memory, and wireless capability snapshot (`GetSysCaps`).
#[repr(C, align(8))]
#[derive(Clone, Copy)]
pub struct SysCaps {
    pub ram_total_bytes: u64,
    pub ram_free_bytes: u64,
    pub uptime_ms: u64,
    pub cpu_count: u8,
    pub has_wifi: u8,
    pub has_bluetooth: u8,
    pub board_name_len: u8,
    pub board_name: [u8; 32],
    /// Explicit padding, so that the kernel copies only initialized bytes.
    pub _pad: [u8; 4],
}

const _: () = assert!(core::mem::size_of::<SysCaps>() <= 64);

impl SysCaps {
    pub const fn empty() -> Self {
        Self {
            ram_total_bytes: 0,
            ram_free_bytes: 0,
            uptime_ms: 0,
            cpu_count: 0,
            has_wifi: 0,
            has_bluetooth: 0,
            board_name_len: 0,
            board_name: [0; 32],
            _pad: [0; 4],
        }
    }

    pub fn board_name_str(&self) -> &str {
        let len = (self.board_name_len as usize).min(32);
        core::str::from_utf8(&self.board_name[..len]).unwrap_or("Hollow Star PC")
    }
}

/// Display MMIO capability returned to `drv-fb`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct FbMmioInfo {
    pub mbox_virt_base: usize,
    pub vc_bus_offset: usize,
}

/// Pixel memory that `GetFbMmioInfo` returns to `drv-fb` on the Standard edition.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ScreenInfo {
    pub virt_base: usize,
    pub width: u32,
    pub height: u32,
    /// Bytes per row.
    pub pitch: u32,
    pub bpp: u32,
    /// Lowest bit and number of bits of red, green and blue.
    pub colors: [[u8; 2]; 3],
    /// First of the ports (index and data) that change the size, as in the adapter of QEMU and
    /// Bochs. 0 = the size is fixed.
    pub mode_ports: u16,
    pub blitter: BlitterInfo,
    /// Size of the memory at `virt_base`.
    pub bytes: usize,
}

/// Part of the graphics adapter that copies pictures or shows two of them in turn.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct BlitterInfo {
    /// 0 = there is none.
    pub registers: usize,
    /// Memory of the adapter that is not on the screen, and its size.
    pub memory: usize,
    pub bytes: usize,
    /// Where the adapter itself sees this memory and the screen.
    pub place: u32,
    pub screen: u32,
    /// Output that shows the screen. If `flips` is not 0: a bit for each plane that shows it.
    pub pipe: u32,
    /// 1 = the adapter can show `memory` instead of the screen.
    pub flips: u32,
    /// Registers of the blitter next to `flips` (Haswell), or 0: those of its ring, those that
    /// wake it, and those that tell whether it is awake. A page each. The last 128 KiB of `memory`
    /// are for commands (`0..64 KiB` BCS + HW cursor, `64..128 KiB` RCS0 3D engine).
    pub engine: [usize; 3],
    /// Registers of the 3D Render Command Streamer (`RCS0` at BAR0 + `0x02000`, Haswell), or 0.
    pub rcs: usize,
}

/// Magic identifier (`"PGD3"`) for [`Gpu3dHeader`] shared-memory draw packets (`MSG_FB_GPU_3D_DRAW`).
pub const GPU3D_MAGIC: u32 = 0x3344_4750;
pub const GPU3D_FLAG_ALPHA_BLEND: u32 = 1 << 0;
pub const GPU3D_FLAG_VIEWPORT_NDC: u32 = 1 << 1;
pub const GPU3D_FLAG_CLEAR: u32 = 1 << 2;
/// Byte offset of the interleaved `Vertex[vertex_count]` array inside a `MSG_FB_GPU_3D_DRAW` Shm.
pub const GPU3D_VERTEX_OFFSET: usize = 64;

/// Header at offset 0 of the `Shm` buffer passed to [`MSG_FB_GPU_3D_DRAW`] (Standard edition).
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Gpu3dHeader {
    pub magic: u32,
    pub width: u32,
    pub height: u32,
    pub vertex_count: u32,
    /// `libgma::rcs::Topology` value (e.g. `4` = `TriList`, `5` = `TriStrip`, `6` = `TriFan`).
    pub topology: u32,
    pub flags: u32,
    /// `0x00RRGGBB` clear color when [`GPU3D_FLAG_CLEAR`] is set.
    pub clear_color: u32,
    /// Solid RGBA color `[r, g, b, a]` in `0.0..=1.0` for the Gen7.5 EU pixel shader.
    pub solid_rgba: [f32; 4],
}

/// Non-cacheable DMA buffer descriptor returned by [`SyscallId::AllocDmaPage`].
#[repr(C)]
#[derive(Clone, Copy)]
pub struct DmaPageInfo {
    pub phys_addr: usize,
    pub user_va: usize,
}

/// Controller of a driver: the answer to [`SyscallId::GetAudioMmioInfo`] and
/// [`SyscallId::GetUsbMmioInfo`] on the Standard edition.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ControllerInfo {
    /// Address of the registers. For [`AUDIO_AC97`]: first mixer port, and first controller port
    /// in the upper 16 bits. For [`USB_UHCI`]: first port.
    pub virt_base: usize,
    pub kind: u32,
    pub irq_num: u32,
}

/// [`ControllerInfo::kind`] values.
pub const AUDIO_AC97: u32 = 1;
pub const AUDIO_HDA: u32 = 2;
pub const USB_UHCI: u32 = 3;
pub const USB_OHCI: u32 = 4;
pub const USB_EHCI: u32 = 5;
pub const USB_XHCI: u32 = 6;
/// Table with ACPI code.
pub const FIRMWARE_TABLE: u32 = 7;
/// Network cards (Standard edition): Intel PRO/1000, Realtek RTL8139 (`virt_base` is the first
/// port) and Realtek RTL8101E/8168.
pub const NET_E1000: u32 = 8;
pub const NET_RTL8139: u32 = 9;
pub const NET_RTL8169: u32 = 10;
/// A PCI device for a driver from disk (Standard edition): `virt_base` is its first memory BAR,
/// mapped, or its first port if it has no memory.
pub const PCI_DEVICE: u32 = 11;
/// More network cards (Standard edition): Intel 82575, 82576, I210 and I350, Intel PRO/100,
/// Atheros AR8131 and AR8132.
pub const NET_IGB: u32 = 12;
pub const NET_E100: u32 = 13;
pub const NET_ATHEROS: u32 = 14;
pub const NET_ATHEROS_FAST: u32 = 15;
/// Readers for memory cards (Standard edition): those of the SD Association's standard, and
/// Realtek RTS5227.
pub const SD_STANDARD: u32 = 16;
pub const SD_REALTEK: u32 = 17;
/// USB network adapter / Android & iOS USB tethering via `svc.usb` (`MSG_USB_FRAMES`).
pub const NET_USB: u32 = 20;
/// Intel LPSS Synopsys DesignWare I2C controller (`drv-usb` I2C-HID, Standard edition).
pub const I2C_DW: u32 = 24;

/// Audio controller MMIO capability returned to `drv-audio`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct AudioMmioInfo {
    pub virt_base: usize,
}

/// USB Host MMIO + IRQ capability returned to `drv-usb` / `drv-kbd`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct UsbMmioInfo {
    pub virt_base: usize,
    pub irq_num: u32,
    pub _pad: u32,
}

/// VideoCore IV V3D register page returned to `drv-v3d`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct V3dMmioInfo {
    pub virt_base: usize,
}

/// HAT I2C controller + GPIO block capability returned to `drv-power`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct I2cMmioInfo {
    pub bsc_virt_base: usize,
    pub gpio_virt_base: usize,
}

/// Normalized keyboard event code used across input drivers, `compositor`, and `.hsapp` clients.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum KeyCode {
    None = 0,
    Char = 1,
    Enter = 2,
    Backspace = 3,
    Tab = 4,
    Esc = 5,
    Up = 6,
    Down = 7,
    Left = 8,
    Right = 9,
    F1 = 10,
    F2 = 11,
    CtrlS = 12,
    CtrlQ = 13,
    CtrlC = 14,
    CtrlN = 15,
    CtrlF = 16,
    AltTab = 17,
    /// Action dispatched from a Topbar contextual app menu item (`ch = action_id`).
    MenuAction = 18,
    /// Pointer button press inside the app surface (`ch` = [`pointer_btn`] mask,
    /// screen coordinates packed in [`DesktopPacket::arg`], see [`DesktopPacket::pointer_xy`]).
    PointerClick = 19,
    /// Mouse wheel step (`ch` = signed `i8` delta as `u8`; positive = scroll up / away from user).
    Scroll = 20,
    /// Paste from clipboard.
    CtrlV = 21,
    /// Cut to clipboard.
    CtrlX = 22,
    /// Select all.
    CtrlA = 23,
    /// Pointer moved while a button pressed inside the app is held (`ch` = held [`pointer_btn`]
    /// bits, coordinates in [`DesktopPacket::arg`]). Only sent between `PointerClick` and
    /// `PointerRelease` of the same press.
    PointerDrag = 24,
    /// Button released after a `PointerClick` delivered to the app (`ch` = released bits).
    PointerRelease = 25,
    /// Compositor -> app: the session is over (system menu "Return to Desktop", Setup wizard,
    /// ...). The app must exit; `libdelta-ui` exits the process inside `poll_event`.
    SessionEnd = 26,
    /// The SUPER (Windows / GUI) key was pressed and released on its own: open Start.
    Super = 27,
    /// A file was dropped on the window (`text` = path, position in [`DesktopPacket::arg`]).
    /// Standard edition.
    Drop = 64,
    /// The settings have changed, for example the language. Standard edition.
    Settings = 65,
    /// The window shall get the size in [`DesktopPacket::arg`]. The program connects again with a
    /// picture of that size. Standard edition.
    Resize = 66,
    /// Undo. Standard edition.
    CtrlZ = 67,
    /// Redo. Standard edition.
    CtrlY = 68,
    /// Ctrl with a letter that has no code of its own (`ch` = the letter, `b'a'..=b'z'`, or a
    /// large one with Shift) or with Tab (`b'\t'`), for terminals. Standard edition.
    Ctrl = 69,
    /// Standard edition.
    Home = 70,
    /// Standard edition.
    End = 71,
    /// The Delete key. Standard edition.
    Delete = 72,
    /// Standard edition.
    PageUp = 73,
    /// Standard edition.
    PageDown = 74,
    /// F3 to F12 (`ch` = 3..=12; F1 and F2 keep their own codes). Standard edition.
    Function = 75,
    /// A volume key of the keyboard (`ch` = [`VOLUME_MUTE`], [`VOLUME_DOWN`] or [`VOLUME_UP`]).
    /// The desktop changes the volume and does not pass it on. Standard edition.
    Volume = 76,
    /// A letter pressed while SUPER is held (`ch` = the small letter). The desktop uses some of
    /// them, like Super+E to take out a disc. Standard edition.
    SuperLetter = 77,
    /// A key went down (`ch` = its USB HID usage, see [`scancode`]; the same numbers as SDL
    /// scancodes). Only for windows that poll with [`DESKTOP_POLL_RAW`]; they still get the usual
    /// codes, such as [`KeyCode::Char`], for typing. A held key repeats. Standard edition.
    KeyDown = 78,
    /// A key went up (`ch` = its USB HID usage). `ch` 0: the window lost the keyboard, so every key
    /// counts as up. Only with [`DESKTOP_POLL_RAW`]. Standard edition.
    KeyUp = 79,
    /// The user wants to close a window with [`DESKTOP_ASKS_CLOSE`]. Standard edition.
    CloseWindow = 80,
    /// A numbered window has got the keyboard (`ch` = 1) or lost it (0). Standard edition.
    Focus = 81,
    /// The pointer is no longer over the content of a numbered window. Standard edition.
    PointerLeave = 82,
    /// The picture from [`DESKTOP_PRESENT_LATER`] is on the screen ([`DESKTOP_POLL_ALL`] tells it in
    /// another way since 0.7.161). Standard edition.
    Presented = 83,
    /// Ctrl+Alt+Del. The desktop keeps it and shows a menu. Standard edition.
    CtrlAltDel = 84,
    /// A key for the brightness of the screen. From `svc.kbd`: `ch` =
    /// [`power::BRIGHTNESS_DOWN`] or [`power::BRIGHTNESS_UP`]. Programs in the system tray get it
    /// after every change, with the new brightness in percent. Standard edition.
    Brightness = 85,
    /// A key to control music (`ch` = [`MEDIA_PLAY`], [`MEDIA_STOP`], [`MEDIA_NEXT`] or
    /// [`MEDIA_PREVIOUS`]). Only for a window that polls with [`DESKTOP_POLL_MEDIA`], also if
    /// another one has the keyboard. Standard edition.
    Media = 86,
}

/// `ch` of [`KeyCode::Volume`]. Standard edition.
pub const VOLUME_MUTE: u8 = 0;
/// `ch` of [`KeyCode::Volume`]. Standard edition.
pub const VOLUME_DOWN: u8 = 1;
/// `ch` of [`KeyCode::Volume`]. Standard edition.
pub const VOLUME_UP: u8 = 2;

/// `ch` of [`KeyCode::Media`]: plays or pauses. Standard edition.
pub const MEDIA_PLAY: u8 = 0;
/// `ch` of [`KeyCode::Media`]. Standard edition.
pub const MEDIA_STOP: u8 = 1;
/// `ch` of [`KeyCode::Media`]. Standard edition.
pub const MEDIA_NEXT: u8 = 2;
/// `ch` of [`KeyCode::Media`]. Standard edition.
pub const MEDIA_PREVIOUS: u8 = 3;

/// [`DesktopPacket::arg`] in the answer to `MSG_DESKTOP_PRESENT` if a window hides the changed part
/// of the desktop. Standard edition.
pub const DESKTOP_HIDDEN: u64 = 1;

/// Character of the arrow keys while Shift is held. Standard edition.
pub const ARROW_SHIFT: u8 = 1;

impl KeyCode {
    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Char,
            2 => Self::Enter,
            3 => Self::Backspace,
            4 => Self::Tab,
            5 => Self::Esc,
            6 => Self::Up,
            7 => Self::Down,
            8 => Self::Left,
            9 => Self::Right,
            10 => Self::F1,
            11 => Self::F2,
            12 => Self::CtrlS,
            13 => Self::CtrlQ,
            14 => Self::CtrlC,
            15 => Self::CtrlN,
            16 => Self::CtrlF,
            17 => Self::AltTab,
            18 => Self::MenuAction,
            19 => Self::PointerClick,
            20 => Self::Scroll,
            21 => Self::CtrlV,
            22 => Self::CtrlX,
            23 => Self::CtrlA,
            24 => Self::PointerDrag,
            25 => Self::PointerRelease,
            26 => Self::SessionEnd,
            27 => Self::Super,
            64 => Self::Drop,
            65 => Self::Settings,
            66 => Self::Resize,
            67 => Self::CtrlZ,
            68 => Self::CtrlY,
            69 => Self::Ctrl,
            70 => Self::Home,
            71 => Self::End,
            72 => Self::Delete,
            73 => Self::PageUp,
            74 => Self::PageDown,
            75 => Self::Function,
            76 => Self::Volume,
            77 => Self::SuperLetter,
            78 => Self::KeyDown,
            79 => Self::KeyUp,
            80 => Self::CloseWindow,
            81 => Self::Focus,
            82 => Self::PointerLeave,
            83 => Self::Presented,
            84 => Self::CtrlAltDel,
            85 => Self::Brightness,
            86 => Self::Media,
            _ => Self::None,
        }
    }
}

/// Single keyboard event packet returned by `svc.kbd` (`MSG_KBD_READ`).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct KbdPacket {
    pub kind: u8,
    /// Character of [`KeyCode::Char`]: ASCII, a Polish letter in ISO 8859-2, or one of
    /// [`SPECIAL_KEY_CHARS`] (Standard edition).
    pub ch: u8,
    pub _pad: [u8; 2],
}

const _: () = assert!(core::mem::size_of::<KbdPacket>() <= IPC_MAX_DATA);

/// Extra typographic and symbol characters carried in the single-byte `ch` field of [`KbdPacket`]
/// and [`DesktopPacket::key_ch`] without changing packet sizes (Standard edition).
pub const SPECIAL_KEY_CHARS: [(u8, char); 89] = [
    (0x80, '€'),
    (0x81, '£'),
    (0x82, '¥'),
    (0x83, '¢'),
    (0x84, '©'),
    (0x85, '®'),
    (0x86, '™'),
    (0x87, '°'),
    (0x88, '±'),
    (0x89, '×'),
    (0x8A, '÷'),
    (0x8B, '≠'),
    (0x8C, '≤'),
    (0x8D, '≥'),
    (0x8E, '½'),
    (0x8F, '¼'),
    (0x90, '¾'),
    (0x91, '²'),
    (0x92, '³'),
    (0x93, 'µ'),
    (0x94, '§'),
    (0x95, '¶'),
    (0x96, '•'),
    (0x97, '…'),
    (0x98, '–'),
    (0x99, '—'),
    (0x9A, '„'),
    (0x9B, '”'),
    (0x9C, '“'),
    (0x9D, '‘'),
    (0x9E, '’'),
    (0x9F, '«'),
    (0xA0, '»'),
    (0xB0, '‹'),
    (0xB2, '›'),
    (0xB4, '←'),
    (0xB5, '→'),
    (0xB7, '↑'),
    (0xB8, '↓'),
    (0xB9, '✓'),
    (0xBA, '¿'),
    (0xBB, '¡'),
    (0xBD, 'ß'),
    // Additional math, typographic, and music symbols
    (0xA2, '≈'),
    (0xA4, '∞'),
    (0xA5, '√'),
    (0xA7, 'π'),
    (0xA8, 'Ω'),
    (0xA9, 'Δ'),
    (0xAA, '∑'),
    (0xAB, '‰'),
    (0xAD, '¹'),
    (0xAE, '⁰'),
    (0xBE, '·'),
    (0xC0, '¬'),
    (0xC1, '†'),
    (0xC2, '‡'),
    (0xC3, '№'),
    (0xC4, '♪'),
    // Common European diacritics (German, French, Spanish, Czech, Slovak, Nordic)
    (0xC5, 'ä'),
    (0xC7, 'ö'),
    (0xC8, 'ü'),
    (0xC9, 'Ä'),
    (0xCB, 'Ö'),
    (0xCC, 'Ü'),
    (0xCD, 'é'),
    (0xCE, 'è'),
    (0xCF, 'ê'),
    (0xD0, 'ë'),
    (0xD2, 'á'),
    (0xD4, 'à'),
    (0xD5, 'â'),
    (0xD6, 'ç'),
    (0xD7, 'í'),
    (0xD8, 'î'),
    (0xD9, 'ï'),
    (0xDA, 'ñ'),
    (0xDB, 'ô'),
    (0xDC, 'ú'),
    (0xDD, 'ù'),
    (0xDE, 'û'),
    (0xDF, 'ý'),
    (0xE0, 'č'),
    (0xE1, 'š'),
    (0xE2, 'ž'),
    (0xE3, 'ř'),
    (0xE4, 'ě'),
    (0xE5, 'ů'),
    (0xE7, 'ø'),
];

const POLISH_KEY_CHARS: [(u8, char); 18] = [
    (0xA1, 'Ą'),
    (0xA3, 'Ł'),
    (0xA6, 'Ś'),
    (0xAC, 'Ź'),
    (0xAF, 'Ż'),
    (0xB1, 'ą'),
    (0xB3, 'ł'),
    (0xB6, 'ś'),
    (0xBC, 'ź'),
    (0xBF, 'ż'),
    (0xC6, 'Ć'),
    (0xCA, 'Ę'),
    (0xD1, 'Ń'),
    (0xD3, 'Ó'),
    (0xE6, 'ć'),
    (0xEA, 'ę'),
    (0xF1, 'ń'),
    (0xF3, 'ó'),
];

/// Decodes a `KeyCode::Char` byte (`ch`) into a Unicode scalar (Standard edition).
pub fn decode_key_char(code: u8) -> char {
    if code < 128 {
        return code as char;
    }
    for &(byte, ch) in &POLISH_KEY_CHARS {
        if byte == code {
            return ch;
        }
    }
    for &(byte, ch) in &SPECIAL_KEY_CHARS {
        if byte == code {
            return ch;
        }
    }
    '\0'
}

/// Encodes an ASCII, Polish, or special character into a `KeyCode::Char` byte (Standard edition).
pub fn encode_key_char(ch: char) -> Option<u8> {
    if (ch as u32) < 128 {
        return Some(ch as u8);
    }
    for &(byte, letter) in &POLISH_KEY_CHARS {
        if letter == ch {
            return Some(byte);
        }
    }
    for &(byte, symbol) in &SPECIAL_KEY_CHARS {
        if symbol == ch {
            return Some(byte);
        }
    }
    None
}

/// [`KbdDiagPacket::flags`]: a HID keyboard is bound.
pub const KBD_DIAG_KEYBOARD: u8 = 1 << 0;
/// [`KbdDiagPacket::flags`]: a HID pointing device is bound.
pub const KBD_DIAG_POINTER: u8 = 1 << 1;
/// [`KbdDiagPacket::flags`]: at least one enumeration pass has completed.
pub const KBD_DIAG_PROBED: u8 = 1 << 2;

/// One line of the USB enumeration diagnostic log (`MSG_KBD_DIAG`): the request sets `line`,
/// the reply carries `count` total lines, binding `flags` and the text of line `line`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct KbdDiagPacket {
    pub line: u8,
    pub count: u8,
    pub len: u8,
    pub flags: u8,
    pub text: [u8; 80],
}

impl KbdDiagPacket {
    pub const fn empty() -> Self {
        Self {
            line: 0,
            count: 0,
            len: 0,
            flags: 0,
            text: [0; 80],
        }
    }

    pub fn text_str(&self) -> &str {
        core::str::from_utf8(&self.text[..usize::from(self.len).min(80)]).unwrap_or("")
    }
}

const _: () = assert!(core::mem::size_of::<KbdDiagPacket>() <= IPC_MAX_DATA);

/// Role of an MBR slot reported in [`SdPartEntry::role`].
pub mod sd_role {
    pub const UNUSED: u8 = 0;
    pub const BOOT: u8 = 1;
    pub const SYSTEM: u8 = 2;
    pub const USER: u8 = 3;
    pub const EXT2: u8 = 4;
    /// A partition the VFS did not mount.
    pub const OTHER: u8 = 5;
}

/// One primary MBR slot (`sectors == 0` = empty slot).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SdPartEntry {
    pub start_lba: u32,
    pub sectors: u32,
    pub part_type: u8,
    pub role: u8,
    pub _pad: [u8; 2],
}

/// Reply to `MSG_VFS_SD_LAYOUT`: card size, `MSG_SD_INFO` flags (`sd::SD_INFO_*`) and MBR slots.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SdLayoutPacket {
    pub card_sectors: u64,
    pub card_flags: u32,
    pub status: i32,
    pub parts: [SdPartEntry; 4],
}

const _: () = assert!(core::mem::size_of::<SdLayoutPacket>() <= IPC_MAX_DATA);

/// Pointer button bits used by [`PointerPacket::buttons`] and [`KeyCode::PointerClick`].
pub mod pointer_btn {
    pub const LEFT: u8 = 1 << 0;
    pub const RIGHT: u8 = 1 << 1;
    pub const MIDDLE: u8 = 1 << 2;
}

/// [`PointerPacket::flags`]: a pointing device is enumerated and bound.
pub const POINTER_FLAG_PRESENT: u8 = 1 << 0;
/// [`PointerPacket::flags`]: `x`/`y` are absolute (`0..=POINTER_ABS_MAX`, e.g. QEMU `usb-tablet`).
pub const POINTER_FLAG_ABSOLUTE: u8 = 1 << 1;
/// [`PointerPacket::flags`]: this packet carries a fresh HID report (otherwise it is an idle status reply).
pub const POINTER_FLAG_REPORT: u8 = 1 << 2;
/// [`PointerPacket::flags`]: the movement comes from a touchpad (Standard only).
pub const POINTER_FLAG_TOUCHPAD: u8 = 1 << 3;
/// Normalized absolute coordinate range delivered by `svc.kbd` for absolute pointing devices.
pub const POINTER_ABS_MAX: i32 = 0x7FFF;

/// One USB HID pointer report returned by `svc.kbd` (`MSG_KBD_POINTER`).
///
/// Relative devices (HID Boot Mouse) report deltas in `x`/`y`; absolute devices
/// (tablets / touch) report positions normalized to `0..=POINTER_ABS_MAX`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PointerPacket {
    pub x: i16,
    pub y: i16,
    /// Vertical wheel delta (positive = away from the user / scroll up).
    pub wheel: i8,
    /// Currently held [`pointer_btn`] bits.
    pub buttons: u8,
    /// `POINTER_FLAG_*` bits.
    pub flags: u8,
    pub _pad: u8,
}

const _: () = assert!(core::mem::size_of::<PointerPacket>() <= IPC_MAX_DATA);

/// Date and time as set in the PC's firmware (Standard edition).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClockPacket {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    pub _pad: u8,
}

/// Desktop Compositor IPC request/reply payload (`svc.desktop`).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct DesktopPacket {
    pub shm_id: u64,
    pub arg: u64,
    pub width: u32,
    pub height: u32,
    pub key_kind: u8,
    pub key_ch: u8,
    pub text_len: u8,
    pub reserved: u8,
    pub status: i32,
    pub text: [u8; 64],
}

const _: () = assert!(core::mem::size_of::<DesktopPacket>() <= IPC_MAX_DATA);

impl DesktopPacket {
    pub fn empty() -> Self {
        Self {
            shm_id: 0,
            arg: 0,
            width: 0,
            height: 0,
            key_kind: 0,
            key_ch: 0,
            text_len: 0,
            reserved: 0,
            status: 0,
            text: [0; 64],
        }
    }

    pub fn with_text(s: &[u8]) -> Self {
        let mut p = Self::empty();
        let n = s.len().min(64);
        p.text[..n].copy_from_slice(&s[..n]);
        p.text_len = n as u8;
        p
    }

    pub fn text_str(&self) -> &str {
        let n = (self.text_len as usize).min(64);
        core::str::from_utf8(&self.text[..n]).unwrap_or("")
    }

    /// Packs pointer screen coordinates into `arg` (`x` in bits `0..32`, `y` in bits `32..64`).
    pub fn set_pointer_xy(&mut self, x: u32, y: u32) {
        self.arg = u64::from(x) | (u64::from(y) << 32);
    }

    /// Unpacks pointer screen coordinates packed by [`Self::set_pointer_xy`].
    pub fn pointer_xy(&self) -> (u32, u32) {
        (self.arg as u32, (self.arg >> 32) as u32)
    }

    /// `MSG_DESKTOP_PRESENT` damage rectangle: origin in `arg` (as [`Self::set_pointer_xy`]),
    /// size in `width` / `height`. A zero size (legacy `present()`) means the whole frame.
    pub fn set_damage(&mut self, x: u32, y: u32, w: u32, h: u32) {
        self.set_pointer_xy(x, y);
        self.width = w;
        self.height = h;
    }

    /// Damage rectangle `(x, y, w, h)` set by [`Self::set_damage`], if any.
    pub fn damage(&self) -> Option<(u32, u32, u32, u32)> {
        let (x, y) = self.pointer_xy();
        (self.width > 0 && self.height > 0).then_some((x, y, self.width, self.height))
    }
}

/// Display status/present payload packed into [`IpcMessage::data`] for `svc.fb`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct FbPacket {
    pub shm_id: u64,
    pub width: u32,
    pub height: u32,
    pub pitch: u32,
    pub bpp: u32,
    pub shm_bytes: u32,
    pub soc_temp_mc: i32,
    pub brightness: u8,
    pub hw_active: u8,
    pub _pad: [u8; 2],
    pub status: i32,
    /// `MSG_FB_PRESENT` damage rectangle `[x, y, w, h]` in pixels; `w == 0 || h == 0` presents
    /// the whole frame. Appended in `v0.7.10-rc.3`: `drv-fb` zero-fills it for shorter (older) packets.
    pub dirty: [u16; 4],
}

const _: () = assert!(core::mem::size_of::<FbPacket>() <= IPC_MAX_DATA);

impl FbPacket {
    /// All-zero packet (`dirty` = whole frame).
    pub const fn empty() -> Self {
        Self {
            shm_id: 0,
            width: 0,
            height: 0,
            pitch: 0,
            bpp: 0,
            shm_bytes: 0,
            soc_temp_mc: 0,
            brightness: 100,
            hw_active: 0,
            _pad: [0; 2],
            status: 0,
            dirty: [0; 4],
        }
    }
}

/// Real-time audio command/status payload packed into [`IpcMessage::data`] for `svc.audio`.
#[repr(C, align(8))]
#[derive(Clone, Copy)]
pub struct AudioPacket {
    pub shm_id: u64,
    pub frames_mixed: u64,
    pub sample_count: u32,
    pub freq_hz: u16,
    pub duration_ms: u16,
    pub volume: u8,
    pub route: u8,
    pub playing: u8,
    pub jack_plugged: u8,
    pub rt_priority: u8,
    pub _pad: [u8; 3],
    pub status: i32,
}

impl AudioPacket {
    pub const EMPTY: Self = Self {
        shm_id: 0,
        frames_mixed: 0,
        sample_count: 0,
        freq_hz: 0,
        duration_ms: 0,
        volume: 0,
        route: 0,
        playing: 0,
        jack_plugged: 0,
        rt_priority: 0,
        _pad: [0; 3],
        status: 0,
    };
}

const _: () = assert!(core::mem::size_of::<AudioPacket>() <= IPC_MAX_DATA);

/// Mounted filesystem statistics returned inside `Shm` or IPC by `MSG_VFS_STATFS`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VfsPartitionStat {
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub mount_len: u8,
    pub fs_len: u8,
    pub writable: u8,
    pub expandable: u8,
    pub mount: [u8; 16],
    pub fs_type: [u8; 12],
}

const _: () = assert!(core::mem::size_of::<VfsPartitionStat>() <= 64);

/// Block I/O request payload packed into [`IpcMessage::data`] for `svc.sd` / `svc.blk`.
///
/// Requests on the Standard edition carry the disk number in `status`; `0` is the first disk.
/// `svc.usb` gives each plugged in disk a new number. `MSG_SD_INFO` with the status `-1` asks for
/// the number of its first disk, `-2` for the second one; the answer has it in `count`. `svc.sd`
/// does the same with memory cards.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SdIoPacket {
    pub lba: u64,
    pub shm_id: u64,
    pub count: u32,
    pub status: i32,
}

const _: () = assert!(core::mem::size_of::<SdIoPacket>() <= IPC_MAX_DATA);

/// [`SyscallId::ServiceRegister`] flag (fourth argument, Standard edition): only programs that the
/// caller starts find the service, instead of a public one with the same name.
pub const SERVICE_FOR_CHILDREN: usize = 1;

/// [`SyscallId::WaitPid`] flag (second argument, Standard edition): returns `EAGAIN` instead of
/// waiting for a running child, and `EPERM` for another running process.
pub const WAIT_NO_HANG: usize = 1;
/// [`SyscallId::WaitPid`] flag (Standard edition): also tells about a child that a signal has
/// stopped, with exit code [`signal::STOPPED`]` | signal`, once per stop.
pub const WAIT_UNTRACED: usize = 2;
/// [`SyscallId::WaitPid`] with process `0` (Standard edition) waits for any child and writes its
/// pid to the address in the third argument.
pub const WAIT_ANY: usize = 0;

/// Signals between programs (Standard edition), numbered as on Linux.
pub mod signal {
    pub const HUP: u32 = 1;
    pub const INT: u32 = 2;
    pub const QUIT: u32 = 3;
    pub const KILL: u32 = 9;
    pub const SEGV: u32 = 11;
    pub const PIPE: u32 = 13;
    pub const ALRM: u32 = 14;
    pub const TERM: u32 = 15;
    pub const CHLD: u32 = 17;
    pub const CONT: u32 = 18;
    pub const STOP: u32 = 19;
    pub const TSTP: u32 = 20;
    pub const TTIN: u32 = 21;
    pub const TTOU: u32 = 22;
    pub const URG: u32 = 23;
    pub const WINCH: u32 = 28;
    /// Signals are `1..COUNT`.
    pub const COUNT: u32 = 32;

    /// `SignalMask` operations, as `SIG_BLOCK`, `SIG_UNBLOCK` and `SIG_SETMASK`.
    pub const BLOCK: usize = 0;
    pub const UNBLOCK: usize = 1;
    pub const SET_MASK: usize = 2;

    /// Exit code of a process that signal `n` ended: `SIGNALED | n`.
    pub const SIGNALED: usize = 0x4000_0000;
    /// Exit code that `WaitPid` with `WAIT_UNTRACED` gives for a stopped child: `STOPPED | n`.
    pub const STOPPED: usize = 0x2000_0000;

    /// Mask bit of signal `n`.
    pub const fn bit(n: u32) -> u32 {
        1 << n
    }

    /// Registers of the program when a signal came, which `SignalReturn` restores. On `x86_64`
    /// the general registers, `rip`, `cs`, `rflags`, `rsp` and `ss` in the order of the kernel's
    /// trap frame; on `x86` `ds`, the `pusha` registers, vector, error code, `eip`, `cs`,
    /// `eflags`, `esp`, `ss`. Programs only pass its address back.
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Frame {
        #[cfg(target_arch = "x86_64")]
        pub registers: [u64; 22],
        #[cfg(not(target_arch = "x86_64"))]
        pub registers: [u32; 16],
        /// Blocked signals before the handler.
        pub mask: u32,
        pub _pad: u32,
    }
}

/// VFS request/reply payload packed into [`IpcMessage::data`] for `svc.vfs`.
#[repr(C, align(8))]
#[derive(Clone, Copy)]
pub struct VfsPacket {
    pub shm_id: u64,
    pub offset: u64,
    pub size: u32,
    pub path_len: u16,
    pub is_dir: u8,
    /// [`VFS_WRITE_SOON`] and [`VFS_PATH_IN_MEMORY`].
    pub flags: u8,
    pub status: i32,
    pub path: [u8; VFS_MAX_PATH],
}

const _: () = assert!(core::mem::size_of::<VfsPacket>() <= IPC_MAX_DATA);

impl VfsPacket {
    /// Creates an empty [`VfsPacket`] for `path`.
    pub fn for_path(path_bytes: &[u8]) -> Self {
        let mut pkt = Self {
            shm_id: 0,
            offset: 0,
            size: 0,
            path_len: 0,
            is_dir: 0,
            flags: 0,
            status: 0,
            path: [0; VFS_MAX_PATH],
        };
        let n = path_bytes.len().min(VFS_MAX_PATH);
        pkt.path[..n].copy_from_slice(&path_bytes[..n]);
        pkt.path_len = n as u16;
        pkt
    }

    /// Returns the path slice.
    pub fn path_bytes(&self) -> &[u8] {
        let n = (self.path_len as usize).min(VFS_MAX_PATH);
        &self.path[..n]
    }
}

/// Request and reply of [`MSG_HOST_KERNEL`].
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostKernel {
    pub state: u32,
    /// SHA-256 of the file.
    pub sum: [u8; 32],
}

/// Reply of [`MSG_HOST_ABOUT`]: the computer that runs this virtual machine.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostAbout {
    /// 0 as long as the app has told nothing.
    pub known: u32,
    /// Minutes that its clock is ahead of UTC now.
    pub utc_offset: i32,
    /// Its language, such as `pl`.
    pub language: [u8; 2],
    pub zone_len: u16,
    /// The name of its time zone, such as `Europe/Warsaw`.
    pub zone: [u8; 40],
}

impl HostAbout {
    pub const fn empty() -> Self {
        Self {
            known: 0,
            utc_offset: 0,
            language: [0; 2],
            zone_len: 0,
            zone: [0; 40],
        }
    }

    pub fn zone(&self) -> &str {
        let zone = &self.zone[..usize::from(self.zone_len).min(self.zone.len())];
        core::str::from_utf8(zone).unwrap_or("")
    }
}

/// Memory for [`MSG_HOST_MEMORY`]. The first one has at least [`host_gpu::WORDS`] 32-bit words for
/// commands, and the others have pictures.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostMemory {
    /// `shm_id` of each, or 0.
    pub ids: [u32; host_gpu::MEMORIES],
}

/// Work that a virtual machine gives to the graphics processor of the computer that runs it
/// (Standard edition). One command at a time is in the shared words: the desktop writes it, and then
/// the new number to [`SUBMITTED`](host_gpu::SUBMITTED). The other side does it and writes the same
/// number to [`DONE`](host_gpu::DONE).
pub mod host_gpu {
    /// Pieces of memory that the other side knows: the commands, then pictures.
    pub const MEMORIES: usize = 8;
    /// Words 0 and 1.
    pub const MAGIC: [u32; 2] = [0x4753_4248, 0x9E1D_5A37];
    /// The other side has written 1 here: it takes commands.
    pub const READY: usize = 2;
    pub const SUBMITTED: usize = 3;
    pub const DONE: usize = 4;
    /// 0, or the last command could not be done.
    pub const STATUS: usize = 5;
    /// The desktop has written 1 here: it got no answer and draws by itself.
    pub const GIVEN_UP: usize = 6;
    /// The command and what it needs.
    pub const COMMAND: usize = 8;
    pub const WORDS: usize = 40;

    /// Shows areas of a picture as large as the screen: number of the memory, width, height,
    /// count, and `x, y, w, h` of up to 4 areas.
    pub const SHOW: u32 = 1;
    /// Blurs an area and covers it with a color: number of the memory, first word and words per row
    /// of the source; number and first word of the target, which has no space between rows; width,
    /// height, color, how much of it (of 255), radius.
    pub const FROST: u32 = 2;
    /// Draws a leaning window (`libdelta_ui::flight`): number, first word and words per row of the
    /// target; number and first word of the picture; then `x, y, w, h` of what may be changed, of
    /// the whole window, of the part that the picture has, and of where it is drawn; radius of the
    /// corners, tilt (bits of an `f32`), alpha (of 255).
    pub const POSE: u32 = 3;
}

/// Drawing in 3D for one program by the graphics processor of the computer that runs this virtual
/// machine (Standard edition).
///
/// The memory has a page with the words below, two halves of [`HALF`](host_3d::HALF) bytes for
/// commands, and room for the finished picture. A program fills one half while the other side may
/// still read the other one, then writes where the commands are and the new number to
/// [`SUBMITTED`](host_3d::SUBMITTED). When [`DONE`](host_3d::DONE) has the same number, the half is
/// free again and the pictures of its `READ` commands are there.
///
/// A command begins with a word `words << 8 | kind`, where `words` counts those behind it. Numbers of
/// textures and buffers are chosen by the program, below [`NAMES`](host_3d::NAMES). Functions,
/// factors and modes have the numbers of OpenGL. Pictures are `0xAARRGGBB`, the upper row first.
pub mod host_3d {
    pub const MAGIC: [u32; 2] = [0x4433_5348, 0x51C7_0E92];
    /// The other side has written 1 here: it takes commands.
    pub const READY: usize = 2;
    pub const SUBMITTED: usize = 3;
    pub const DONE: usize = 4;
    /// 0, or a command could not be done.
    pub const STATUS: usize = 5;
    /// The program has written 1 here: it does not use the memory any more.
    pub const ENDED: usize = 6;
    /// Which half the commands are in, and how many words they have.
    pub const PLACE: usize = 7;
    pub const LENGTH: usize = 8;
    /// What the other side can do, written before [`READY`]. Older ones leave 0 there.
    pub const FEATURES: usize = 9;
    /// It knows [`DRAW_MORE`], the stencil of [`CLEAR`], and smaller pictures of textures.
    pub const MORE: u32 = 1;
    /// It knows [`PROGRAM`] and all that follow, for OpenGL ES 2.0.
    pub const SHADERS: u32 = 2;
    /// It knows [`COMPUTE_MEMORY`] and all that follow, for OpenCL.
    pub const COMPUTES: u32 = 4;
    /// It knows the highest bit in [`PROGRAM`]: of the temporary for a varying (all of a shape has the
    /// value of its first corner), and of the number of temporaries of the fragment shader (it leaves a
    /// depth in the temporary 4). It also knows [`SURFACE_COPY`].
    pub const FLAT: u32 = 8;
    /// It is a server of virgl too, for Mesa: it knows [`VIRGL_SAY`] and what follows. Mesa then has
    /// OpenGL 3.3 and OpenGL ES 3.0.
    pub const VIRGL: u32 = 16;
    /// It knows [`VULKAN_SAY`] and what follows, for Vulkan 1.3.
    pub const VULKAN: u32 = 32;
    /// What kernels did wrong, written by [`COMPUTE_READ`]: 1 one used memory that is not there, 2 one
    /// ran too long, 4 one could not run at all. The bits from 8 on count how often it was written.
    pub const FAULTS: usize = 10;
    /// Bytes that [`COMPUTE_MEMORY`] can have at most.
    pub const MEMORY_MOST: usize = 11;
    /// 16 words with the name of the graphics processor (UTF-8, then 0).
    pub const NAME: usize = 16;

    pub const COMMANDS: usize = 4096;
    pub const HALF: usize = 2 << 20;
    /// Where the room for pictures begins.
    pub const PICTURE: usize = COMMANDS + 2 * HALF;
    pub const NAMES: u32 = 8192;

    /// Size of the picture, which is empty after that: width, height.
    pub const TARGET: u32 = 1;
    /// What to clear (1 color, 2 depth, 4 stencil), color, depth (`f32`), and `x, y, w, h` from the
    /// upper left. Then the number for the stencil, if it is cleared.
    pub const CLEAR: u32 = 2;
    /// Makes a texture, or makes it new: number, width, height. With 1 behind them, the other side
    /// makes smaller pictures of it for when it is far away.
    pub const TEXTURE: u32 = 3;
    /// Whole rows of a texture: number, first row, count, pixels.
    pub const TEXELS: u32 = 4;
    pub const DELETE_TEXTURE: u32 = 5;
    /// Makes a buffer, or makes it new: number, bytes.
    pub const BUFFER: u32 = 6;
    /// Number, first byte, bytes, data.
    pub const BUFFER_DATA: u32 = 7;
    pub const DELETE_BUFFER: u32 = 8;
    /// Copies the picture to this byte of the memory. After this, as after [`TARGET`], drawings go
    /// into it again and not into what [`ATTACH`] has named.
    pub const READ: u32 = 9;
    /// The [`draw`] words, then data that they use.
    pub const DRAW: u32 = 10;
    /// The [`draw`] words, the [`more`] words, then data that they use.
    pub const DRAW_MORE: u32 = 11;

    /// A program of shaders: number, numbers of all uniforms, textures, which of them are cubes
    /// (bits), numbers of all varyings; then for the vertex shader temporaries, inputs, constants and
    /// lines of code, and for the fragment shader temporaries, constants and lines of code. Behind
    /// these 12 words: for each input of the vertex shader its attribute * 4 + part, for each varying
    /// the temporary of the vertex shader that has it, then constants and code of the vertex shader,
    /// and those of the fragment shader. A line has 5 words: operation, result, three operands. They
    /// are explained in `userland/libdelta-posix/src/gles2/glsl.h`.
    pub const PROGRAM: u32 = 12;
    pub const DELETE_PROGRAM: u32 = 13;
    /// Makes a texture that can be drawn into, or makes it new: number (not 0), kind (0 flat, 1 cube,
    /// 2 depth and stencil), width, height, and 0 if it has all smaller pictures. The first row is
    /// the lowest one for OpenGL.
    pub const SURFACE: u32 = 14;
    /// Whole rows: number, side of the cube, which of the smaller pictures, first row, count, pixels
    /// (or depths as `f32`).
    pub const SURFACE_TEXELS: u32 = 15;
    /// Computes the smaller pictures: number.
    pub const SURFACE_MIPS: u32 = 16;
    pub const DELETE_SURFACE: u32 = 17;
    /// Where the following commands draw: a surface with colors, its side and smaller picture, and a
    /// surface with depths. `u32::MAX` means none, and four times 0 the picture of [`TARGET`].
    pub const ATTACH: u32 = 18;
    /// What to clear (as [`CLEAR`]), four colors (`f32`), depth (`f32`), stencil, `x, y, w, h` in rows
    /// of the target, colors to write (bits), bits of the stencil to write.
    pub const CLEAR_MORE: u32 = 19;
    /// The [`program`] words, all uniforms, then data that they use.
    pub const DRAW_PROGRAM: u32 = 20;
    /// Copies a part of the target: `x, y, w, h`, and to which byte of the memory.
    pub const READ_PART: u32 = 21;

    /// Makes the memory for all buffers of OpenCL, or makes it larger: bytes. What was there stays, and
    /// the rest is 0.
    pub const COMPUTE_MEMORY: u32 = 22;
    /// First byte, bytes, data.
    pub const COMPUTE_WRITE: u32 = 23;
    /// Finishes everything, copies a part of that memory (first byte, bytes, which may be 0) to this
    /// byte of the shared one, and writes [`FAULTS`].
    pub const COMPUTE_READ: u32 = 24;
    /// First byte, bytes, bytes of the pattern (at most 128), pattern.
    pub const COMPUTE_FILL: u32 = 25;
    /// From which byte, to which byte, bytes.
    pub const COMPUTE_COPY: u32 = 26;
    /// A kernel: number (1 to 4095), temporaries, uniforms, bytes of private memory, 1 if it may be less
    /// exact, constants, lines of code; then the constants, and the code with 5 words for each line:
    /// operation, result, three operands. They are explained in
    /// `userland/libdelta-posix/src/cl/clc.h`.
    pub const KERNEL: u32 = 27;
    pub const DELETE_KERNEL: u32 = 28;
    /// Runs a kernel: number, groups in three directions, items of a group in three directions, first
    /// item in three directions, bytes of local memory, uniforms.
    pub const COMPUTE: u32 = 29;
    /// A part of a surface into another one, but not into the same picture: number, side and smaller
    /// picture of the first one, the same of the second one, there `x, y, w, h`, and in the first one
    /// the edges left, first row, right, last row (`f32`), 1 if colors between pixels are mixed, 2 if
    /// the alpha there stays. Surfaces with depths only in the same size.
    pub const SURFACE_COPY: u32 = 30;

    /// The next bytes that a program writes into a link to a server of virgl (`vtest_protocol.h` of
    /// virglrenderer): number of the link, bytes, data. A new number begins a link; there can be 16.
    pub const VIRGL_SAY: u32 = 31;
    /// Gets the next bytes that the server answers: number of the link, to which byte of the memory,
    /// how many. So many must be there.
    pub const VIRGL_HEAR: u32 = 32;
    /// The program has closed the link: its number.
    pub const VIRGL_END: u32 = 33;

    /// Messages with calls of Vulkan (`lin-compat/libs/vulkan/pack.h`): bytes, bytes of the answer, 1 if
    /// the last message is complete, data. With an answer, which only the last message can have, it waits
    /// and puts it where pictures begin.
    pub const VULKAN_SAY: u32 = 34;
    /// Makes memory that both the graphics processor and [`VULKAN_COPY`] can use, or takes it away: number
    /// (1 to 65535), bytes (two words), which are 0 to take it away.
    pub const VULKAN_MEMORY: u32 = 35;
    /// Copies what has changed since the last copy: 0 into that memory, 1 back to the program, and 2 more
    /// for all; its number, from which byte (two words); then the four words of the name of a
    /// [`SHARED_MAGIC`] memory, from which byte there, and how many bytes.
    pub const VULKAN_COPY: u32 = 36;
    /// The first two words of the last page of other memory that a program offers in the same way. The
    /// other side writes 1 to [`READY`]. From [`NAME`] on the program has written four words that no other
    /// program can guess.
    pub const SHARED_MAGIC: [u32; 2] = [0x4D33_5348, 0x2B6E_D719];

    /// Places of the words of [`DRAW_PROGRAM`]. The first 6 are those of [`draw`].
    pub mod program {
        pub const PROGRAM: usize = 6;
        /// 1 depth test, 2 writes depths, 4 leaves out a side, 8 mixes, 16 cuts, 32 stencil, 64 offset.
        pub const FLAGS: usize = 7;
        pub const DEPTH_FUNCTION: usize = 8;
        pub const CULL: usize = 9;
        pub const FRONT: usize = 10;
        /// Factors for the new color, the old color, the new alpha and the old alpha, and both
        /// equations.
        pub const BLEND: usize = 11;
        pub const BLEND_COLOR: usize = 17;
        pub const MASK: usize = 21;
        /// `x, y, w, h` in rows of the target.
        pub const VIEW: usize = 22;
        pub const DEPTHS: usize = 26;
        pub const SCISSOR: usize = 28;
        /// For both sides: function, number, bits to compare, bits to write, and what happens.
        pub const STENCIL: usize = 32;
        pub const OFFSET: usize = 46;
        pub const UNIFORMS: usize = 48;
        /// 16 with 5 words each, as [`draw::PLACES`](super::draw::PLACES). The last word has 256 too
        /// if whole numbers become parts of 1.
        pub const ATTRIBUTES: usize = 52;
        /// What the attributes are without an array, 4 numbers each.
        pub const CONSTANTS: usize = 132;
        /// 16 with a surface, how it goes on in both directions, and bits: 1 smooth when larger, 2
        /// smaller pictures, 4 smooth when smaller, 8 one goes over into the next.
        pub const TEXTURES: usize = 196;
        pub const WORDS: usize = 260;
    }

    /// What takes the commands.
    pub trait Painter {
        /// Makes ready for pictures with so many pixels. `None` if it cannot draw, and true if
        /// textures and buffers must be made again.
        fn room(&mut self, pixels: usize) -> Option<bool>;
        /// Room for the words of a command, which must be filled at once.
        fn command(&mut self, kind: u32, words: usize) -> Option<&mut [u32]>;
        /// Finishes everything and gives the picture.
        fn picture(&mut self, pixels: usize) -> Option<&[u32]>;
    }

    /// Places of the words of [`DRAW`].
    pub mod draw {
        pub const MODE: usize = 0;
        pub const COUNT: usize = 1;
        /// 0 without indices, otherwise bytes of each (2 or 4).
        pub const INDEX_SIZE: usize = 2;
        /// [`INLINE`] or the number of a buffer, and the first byte there.
        pub const INDEX_FROM: usize = 3;
        pub const INDEX_AT: usize = 4;
        /// First vertex, or what is added to each index.
        pub const FIRST: usize = 5;
        /// Place, coordinates in the texture and color, each with 5 words: where from ([`NONE`],
        /// [`INLINE`] or the number of a buffer), the byte of vertex 0 (modulo 2^32), bytes between
        /// two, type, and how many numbers.
        pub const PLACES: usize = 6;
        pub const FLAGS: usize = 21;
        pub const DEPTH_FUNCTION: usize = 22;
        pub const CULL: usize = 23;
        pub const FRONT: usize = 24;
        pub const BLEND: usize = 25;
        pub const ALPHA_FUNCTION: usize = 27;
        pub const ALPHA_LIMIT: usize = 28;
        pub const TEXTURE: usize = 29;
        /// How both directions go on at the edges, and bits: 1 for smooth pixels, 2 for smaller
        /// pictures, 4 if those are smooth, and 8 if one goes over into the next.
        pub const WRAP: usize = 30;
        pub const SMOOTH: usize = 32;
        /// `x, y, w, h` from the upper left, and the depths of both ends.
        pub const VIEW: usize = 33;
        pub const DEPTHS: usize = 37;
        pub const SCISSOR: usize = 39;
        /// Mode, density, start, end, and color.
        pub const FOG: usize = 43;
        pub const COLOR: usize = 50;
        /// Columns of the matrix from places to the picture.
        pub const MATRIX: usize = 54;
        /// Row of the matrix that gives the distance from the eye.
        pub const DISTANCE: usize = 70;
        /// Two rows of the matrix of the texture, without the third column.
        pub const TEXTURE_MATRIX: usize = 74;
        pub const WORDS: usize = 80;

        pub const NONE: u32 = u32::MAX;
        /// Behind the words of the command. Bytes count from its first one.
        pub const INLINE: u32 = u32::MAX - 1;

        pub const DEPTH_TEST: u32 = 1;
        pub const DEPTH_WRITE: u32 = 1 << 1;
        pub const CULLS: u32 = 1 << 2;
        pub const BLENDS: u32 = 1 << 3;
        pub const ALPHA_TEST: u32 = 1 << 4;
        pub const TEXTURED: u32 = 1 << 5;
        pub const FOGGY: u32 = 1 << 6;
        pub const CUTS: u32 = 1 << 7;
        /// Which colors are written.
        pub const RED: u32 = 1 << 8;
        pub const GREEN: u32 = 1 << 9;
        pub const BLUE: u32 = 1 << 10;
    }

    /// Places of the words that [`DRAW_MORE`] has besides [`draw`]: light, more textures at once, a
    /// stencil, planes that cut, and points that are pictures. Its textures are only those in
    /// [`UNITS`](more::UNITS). Places are seen from the eye.
    pub mod more {
        /// Directions of the surface and the coordinates for the second and the third texture, as
        /// [`draw::PLACES`](super::draw::PLACES).
        pub const NORMAL: usize = 80;
        pub const SWITCHES: usize = 95;
        /// Columns of the matrix from places to what the eye sees.
        pub const VIEWED: usize = 96;
        /// Three rows of the matrix for directions.
        pub const NORMALS: usize = 112;
        /// Ambient, diffuse, specular and emission, 4 words each, and the shininess.
        pub const MATERIAL: usize = 121;
        /// Light that is everywhere.
        pub const SCENE: usize = 138;
        /// The direction of all vertices without an array.
        pub const NORMAL_NOW: usize = 142;
        /// 6 planes with 4 words each.
        pub const CLIPS: usize = 145;
        /// Function, number, bits to compare, bits to write, and what happens to the number when
        /// the test fails, when the depth test fails, and otherwise.
        pub const STENCIL: usize = 169;
        /// Factor for the slope, and units.
        pub const OFFSET: usize = 176;
        /// Size, least, most, and three numbers for how it shrinks with the distance.
        pub const POINT: usize = 178;
        /// 3 textures with [`UNIT`] words each: bits (1 used, 2 whole over each point), number,
        /// both edges and smoothness as in [`draw`](super::draw), two rows of the matrix, how the
        /// color and the transparency are mixed, a color, two factors for the result, and the
        /// coordinates without an array.
        ///
        /// Mixing has a function in the lowest 4 bits (0 the first number, 1 product, 2 sum,
        /// 3 sum - 0.5, 4 between the first two by the third, 5 difference, 6 and 7 the dot
        /// products of `GL_DOT3_RGB` and `GL_DOT3_RGBA`), then for each of three numbers 2 bits for
        /// where from (texture, the color here, the color of the vertices, the result before) and
        /// 2 for what of it (color, 1 - color, transparency, 1 - transparency).
        pub const UNITS: usize = 184;
        pub const UNIT: usize = 21;
        pub const LIGHT_COUNT: usize = 247;
        /// 8 lights with [`LIGHT`] words each: place (4), ambient, diffuse and specular color (4
        /// each), direction (3), exponent, cosine of the largest angle (-1 for all), and three
        /// numbers for how it fades with the distance.
        pub const LIGHTS: usize = 248;
        pub const LIGHT: usize = 24;
        pub const WORDS: usize = 440;

        pub const LIT: u32 = 1;
        /// The material has the color of the vertices.
        pub const COLORED: u32 = 1 << 1;
        pub const NORMALIZED: u32 = 1 << 2;
        /// The back of a surface is lit too.
        pub const TWO_SIDES: u32 = 1 << 3;
        pub const STENCILED: u32 = 1 << 4;
        pub const SHIFTED: u32 = 1 << 5;
        /// The first of 6 bits for the planes.
        pub const CLIPPED: u32 = 1 << 8;
    }
}

/// Encodes a `Copy` packet struct into an [`IpcMessage`].
pub fn pack_msg<T: Copy>(tag: u64, pkt: &T) -> IpcMessage {
    let mut msg = IpcMessage::new(tag);
    let sz = core::mem::size_of::<T>().min(IPC_MAX_DATA);
    // SAFETY: `pkt` is a valid `T` value and `sz <= IPC_MAX_DATA`.
    let src = unsafe { core::slice::from_raw_parts((pkt as *const T).cast::<u8>(), sz) };
    msg.data[..sz].copy_from_slice(src);
    msg.len = sz as u32;
    msg
}

/// Decodes a `Copy` packet struct from an [`IpcMessage`].
pub fn unpack_msg<T: Copy>(msg: &IpcMessage) -> Option<T> {
    let sz = core::mem::size_of::<T>();
    if (msg.len as usize) < sz || sz > IPC_MAX_DATA {
        return None;
    }
    // SAFETY: `msg.data` holds at least `sz` initialized bytes; `read_unaligned` handles alignment.
    Some(unsafe { core::ptr::read_unaligned(msg.data.as_ptr().cast::<T>()) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ipc_message_is_128_bytes() {
        assert_eq!(core::mem::size_of::<IpcMessage>(), 128);
    }

    #[test]
    fn syscall_ids_round_trip() {
        for raw in [
            0, 1, 2, 3, 4, 5, 6, 10, 11, 12, 13, 14, 20, 21, 30, 31, 32, 33, 34, 35, 36, 37, 38,
            39, 40, 41, 42, 43, 44, 45, 46, 50, 51, 127, 128,
        ] {
            let id = SyscallId::from_raw(raw).expect("valid syscall id");
            assert_eq!(id as usize, raw);
        }
        assert!(SyscallId::from_raw(999).is_none());
    }

    #[test]
    fn guardian_requests_round_trip() {
        let longest = GuardianRequest {
            shm: 7,
            len: 4088,
            name: "sixteen-letters-",
            password: &"hasło".repeat(10),
        };
        for request in [longest, GuardianRequest::default()] {
            let data = request.write().expect("fits");
            assert_eq!(GuardianRequest::read(&data), Some(request));
        }
        let password = &"x".repeat(100);
        let too_long = GuardianRequest {
            password,
            ..longest
        };
        assert_eq!(too_long.write(), None);
        // Lengths that point outside, and text that is none.
        let mut data = [0xFF; IPC_MAX_DATA];
        assert_eq!(GuardianRequest::read(&data), None);
        (data[8], data[9]) = (4, 4);
        assert_eq!(GuardianRequest::read(&data), None);
    }

    #[test]
    fn key_codes_round_trip() {
        for raw in 1..=27 {
            assert_eq!(KeyCode::from_u8(raw) as u8, raw);
        }
        assert_eq!(KeyCode::from_u8(28), KeyCode::None);
        for raw in 64..=86 {
            assert_eq!(KeyCode::from_u8(raw) as u8, raw);
        }
        assert_eq!(KeyCode::from_u8(87), KeyCode::None);
    }

    #[test]
    fn vfs_and_desktop_packets_pack_round_trip() {
        let vp = VfsPacket::for_path(b"/system/apps/Hello.hsapp/exec");
        let msg = pack_msg(MSG_VFS_READ_FILE, &vp);
        let decoded: VfsPacket = unpack_msg(&msg).expect("unpack VfsPacket");
        assert_eq!(decoded.path_bytes(), b"/system/apps/Hello.hsapp/exec");

        let dp = DesktopPacket::with_text(b"Terminal.hsapp");
        let dmsg = pack_msg(MSG_DESKTOP_LAUNCH, &dp);
        let ddec: DesktopPacket = unpack_msg(&dmsg).expect("unpack DesktopPacket");
        assert_eq!(ddec.text_str(), "Terminal.hsapp");

        let mut adapter = gpu::GpuAdapterPacket {
            vendor_id: 0x10DE,
            device_id: 0x1C03,
            vram_mib: 6144,
            caps: gpu::GPU_CAP_MODES | gpu::GPU_CAP_VSYNC | gpu::GPU_CAP_TELEMETRY,
            ..Default::default()
        };
        adapter.set_driver("nouveau");
        adapter.set_name("NVIDIA GeForce GTX 1060");
        let amsg = pack_msg(gpu::MSG_GPU_ADAPTER, &adapter);
        let adec: gpu::GpuAdapterPacket = unpack_msg(&amsg).expect("unpack GpuAdapterPacket");
        assert_eq!(adec.driver_str(), "nouveau");
        assert_eq!(adec.name_str(), "NVIDIA GeForce GTX 1060");
        assert_eq!(adec.vram_mib, 6144);

        let telem = gpu::GpuTelemetryPacket {
            gpu_busy_permille: 425,
            temp_c: 62,
            vram_used_mib: 512,
            vram_total_mib: 6144,
            core_mhz: 1506,
            mem_mhz: 4004,
            fan_rpm: 1200,
            fan_percent: 35,
            power_profile: gpu::GPU_POWER_BALANCED,
            power_mw: 45_000,
            flags: gpu::GPU_TELEM_VRAM | gpu::GPU_TELEM_TEMP | gpu::GPU_TELEM_CLOCKS,
            status: 0,
        };
        let tmsg = pack_msg(gpu::MSG_GPU_TELEMETRY, &telem);
        let tdec: gpu::GpuTelemetryPacket = unpack_msg(&tmsg).expect("unpack GpuTelemetryPacket");
        assert_eq!(tdec, telem);

        let ctx = gpu::GpuContextPacket {
            ctx_id: 7,
            shm_id: 42,
            flags: gpu::GPU_CTX_HOST3D | gpu::GPU_CTX_COMPUTE,
            features: host_3d::SHADERS | host_3d::COMPUTE,
            status: 0,
        };
        let cmsg = pack_msg(gpu::MSG_GPU_CTX_CREATE, &ctx);
        let cdec: gpu::GpuContextPacket = unpack_msg(&cmsg).expect("unpack GpuContextPacket");
        assert_eq!(cdec, ctx);

        let sub = gpu::GpuSubmitPacket {
            ctx_id: 7,
            cmd_shm_id: 99,
            cmd_offset: 64,
            cmd_bytes: 512,
            target_shm_id: 100,
            flags: gpu::GPU_SUBMIT_SYNC,
            fence_id: 1234,
            status: 0,
        };
        let smsg = pack_msg(gpu::MSG_GPU_SUBMIT, &sub);
        let sdec: gpu::GpuSubmitPacket = unpack_msg(&smsg).expect("unpack GpuSubmitPacket");
        assert_eq!(sdec, sub);

        let bo = gpu::GpuBoPacket {
            op: gpu::GPU_BO_IMPORT_SHM,
            usage: gpu::GPU_BO_VERTEX | gpu::GPU_BO_COMPUTE,
            _pad: 0,
            ctx_id: 7,
            handle: 3,
            shm_id: 99,
            size: 65536,
            status: 0,
        };
        let bmsg = pack_msg(gpu::MSG_GPU_BO, &bo);
        let bdec: gpu::GpuBoPacket = unpack_msg(&bmsg).expect("unpack GpuBoPacket");
        assert_eq!(bdec, bo);
    }

    #[test]
    fn key_chars_round_trip_without_collisions() {
        for b in 0..128u8 {
            assert_eq!(encode_key_char(decode_key_char(b)), Some(b));
        }
        let mut seen = [false; 256];
        for &(byte, ch) in POLISH_KEY_CHARS.iter().chain(SPECIAL_KEY_CHARS.iter()) {
            assert!(byte >= 128);
            assert!(!seen[usize::from(byte)], "duplicate byte {byte:#x}");
            seen[usize::from(byte)] = true;
            assert_eq!(decode_key_char(byte), ch);
            assert_eq!(encode_key_char(ch), Some(byte));
        }
    }
}
