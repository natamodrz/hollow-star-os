//! File descriptors. Each is the terminal (keyboard and screen), an open file, one end of a
//! pipe or a network socket (`socket.rs`). Files are read whole when they are opened and written when the last descriptor closes;
//! large files opened only for reading are read in windows when they are read, so a game's data
//! pack of many megabytes does not have to fit in memory.
//! Programs started with `posix_spawn` get their descriptors in `DELTA_FDS`.

use core::ffi::{c_char, c_int, c_void};
use core::fmt::Write;
use core::ptr::null_mut;
use core::slice;
use core::sync::atomic::{AtomicBool, Ordering};

use libdelta::delta_abi::errno as code;
use libdelta::{Shm, fs};

use crate::memory::{free, realloc};
use crate::path::{self, Path};
use crate::{Global, fail, pipe, socket};

pub const MOST: usize = 32;
const FILES: usize = 16;

const O_ACCMODE: c_int = 3;
const O_RDONLY: c_int = 0;
const O_CREAT: c_int = 0o100;
const O_EXCL: c_int = 0o200;
const O_TRUNC: c_int = 0o1000;
const O_APPEND: c_int = 0o2000;
const O_DIRECTORY: c_int = 0o200000;
const O_CLOEXEC: c_int = 0o2000000;
const F_GETFD: c_int = 1;
const F_SETFD: c_int = 2;
const F_GETFL: c_int = 3;
const F_SETFL: c_int = 4;
const O_RDWR: c_int = 2;
const O_NONBLOCK: c_int = 0o4000;
const FD_CLOEXEC: c_int = 1;

const SEEK_SET: c_int = 0;
const SEEK_CUR: c_int = 1;
const SEEK_END: c_int = 2;

pub const EBADF: isize = -9;

enum Content {
    Read(Shm),
    /// A large file opened for reading: its size, and the windows of it read last (start, bytes),
    /// the newest first.
    Lazy(usize, [Option<(usize, Shm)>; WINDOWS]),
    /// Bytes from `malloc`, and how many are used.
    Write(*mut u8, usize),
}

struct File {
    path: Path,
    content: Content,
    place: usize,
    /// Descriptors that use it.
    users: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Fd {
    Terminal,
    File(usize),
    Pipe {
        id: u32,
        write: bool,
    },
    /// A socket of `svc.net`, and whether calls on it return at once (`O_NONBLOCK`).
    Socket {
        id: u32,
        nonblock: bool,
    },
    /// A bidirectional local `AF_UNIX` socket pair backed by two `svc.pipe` ends.
    Pair {
        read: u32,
        write: u32,
    },
    /// `/dev/urandom` and `/dev/random` backed by `libdelta::entropy`.
    Random,
}

struct Table {
    fds: [Option<Fd>; MOST],
    /// Descriptors that new programs do not get.
    private: [bool; MOST],
    files: [Option<File>; FILES],
}

static TABLE: Global<Table> = Global::new(Table {
    fds: {
        let mut fds = [None; MOST];
        fds[0] = Some(Fd::Terminal);
        fds[1] = Some(Fd::Terminal);
        fds[2] = Some(Fd::Terminal);
        fds
    },
    private: [false; MOST],
    files: [const { None }; FILES],
});

/// Waiting for the end of the line.
struct Out {
    bytes: [u8; 256],
    len: usize,
}

impl Out {
    /// Gives what waits and is empty then.
    fn take(&mut self) -> ([u8; 256], usize) {
        (self.bytes, core::mem::take(&mut self.len))
    }
}

static OUT: Global<Out> = Global::new(Out {
    bytes: [0; 256],
    len: 0,
});

/// Whether a thread is using `OUT`. Every sleep of every thread shows what waits there.
static OUT_BUSY: AtomicBool = AtomicBool::new(false);

/// Runs `what` with the text that waits, while no other thread changes it.
fn with_out<T>(what: impl FnOnce(&mut Out) -> T) -> T {
    // A signal handler may write while its own thread is in here, so this does not wait for ever.
    let mut rounds = 0;
    while OUT_BUSY.swap(true, Ordering::Acquire) && rounds < 1100 {
        if rounds < 1000 {
            libdelta::yield_now();
        } else {
            libdelta::sleep_ms(1);
        }
        rounds += 1;
    }
    // SAFETY: `OUT` is used only here, by the thread that has set `OUT_BUSY`, and `what` does not
    // come back here. The one that has waited in vain is a handler on top of the thread that is in
    // here, which goes on only after it; the length is always within the array.
    let result = what(unsafe { OUT.get() });
    OUT_BUSY.store(false, Ordering::Release);
    result
}

fn table() -> &'static mut Table {
    // SAFETY: programs have one thread, and no caller keeps the reference across another call.
    unsafe { TABLE.get() }
}

pub fn get(fd: c_int) -> Option<Fd> {
    *table().fds.get(usize::try_from(fd).ok()?)?
}

fn show(bytes: &[u8]) {
    for chunk in bytes.utf8_chunks() {
        libdelta::print(format_args!("{}", chunk.valid()));
        if !chunk.invalid().is_empty() {
            libdelta::print(format_args!("?"));
        }
    }
}

pub fn flush_out() {
    let (bytes, len) = with_out(Out::take);
    show(&bytes[..len]);
}

/// For `fflush` (`src/c/stdio.c`): what was written to the terminal goes on the screen now.
/// Programs such as readline write a line in parts and then wait for keys in `select`.
#[unsafe(no_mangle)]
pub extern "C" fn __delta_flush_terminal() {
    flush_out();
}

fn to_screen(mut bytes: &[u8]) {
    while !bytes.is_empty() {
        let line = bytes.iter().position(|byte| *byte == b'\n');
        let (taken, full) = with_out(|out| {
            let room = out.bytes.len() - out.len;
            let count = line.map_or(bytes.len(), |at| at + 1).min(room);
            out.bytes[out.len..out.len + count].copy_from_slice(&bytes[..count]);
            out.len += count;
            let ends = line.is_some_and(|at| at < count) || out.len == out.bytes.len();
            (count, ends.then(|| out.take()))
        });
        // The other threads need not wait until it is on the screen.
        if let Some((text, len)) = full {
            show(&text[..len]);
        }
        bytes = &bytes[taken..];
    }
}

/// Shows what waits, writes the files and gives up the pipes.
pub fn flush_all() {
    flush_out();
    for fd in 0..MOST {
        close(fd as c_int);
    }
}

/// The lowest free descriptor from `from` on.
fn free_fd(from: usize) -> Option<usize> {
    (from..MOST).find(|fd| table().fds[*fd].is_none())
}

/// Puts `what` at the lowest free descriptor.
pub fn add(what: Fd) -> Result<usize, isize> {
    let fd = free_fd(0).ok_or(-24isize)?;
    install(fd, what);
    Ok(fd)
}

/// Whether new programs do not get the descriptor (`FD_CLOEXEC`).
pub fn set_private(fd: usize, private: bool) {
    table().private[fd] = private;
}

/// Files larger than this are read in windows of [`WINDOW`] bytes when they are read.
const LAZY_FROM: usize = 1 << 20;
const WINDOW: usize = 64 * 1024;
/// So many windows are kept, for programs that read several parts of one file in turn.
const WINDOWS: usize = 4;

/// Reads from a large file at `place` into `out`; returns how many bytes.
fn read_lazy(file: &mut File, out: &mut [u8]) -> Result<usize, isize> {
    let Content::Lazy(size, windows) = &mut file.content else {
        return Ok(0);
    };
    let place = file.place;
    if place >= *size || out.is_empty() {
        return Ok(0);
    }
    let wanted = out.len().min(*size - place);
    // Large reads go straight to the caller.
    if wanted >= WINDOW {
        let data = fs::read_part(file.path.as_str(), place as u64, wanted)?;
        let len = data.len().min(wanted);
        out[..len].copy_from_slice(&data[..len]);
        return Ok(len);
    }
    let inside = |w: &Option<(usize, Shm)>| {
        w.as_ref()
            .is_some_and(|(start, data)| place >= *start && place < start + data.len())
    };
    match windows.iter().position(inside) {
        Some(found) => windows[..=found].rotate_right(1),
        None => {
            let start = place - place % WINDOW;
            let data = fs::read_part(file.path.as_str(), start as u64, WINDOW.min(*size - start))?;
            windows.rotate_right(1);
            windows[0] = Some((start, data));
        }
    }
    let Some((start, data)) = windows[0].as_ref() else {
        return Ok(0);
    };
    let rest = data.get(place - start..).unwrap_or(&[]);
    let len = rest.len().min(wanted);
    out[..len].copy_from_slice(&rest[..len]);
    Ok(len)
}

/// Opens a file for a descriptor. Errors as negative numbers.
fn open_file(path: Path, flags: c_int) -> Result<Fd, isize> {
    let name = path.as_str();
    if matches!(name, "/dev/urandom" | "/dev/random") {
        return Ok(Fd::Random);
    }
    let stat = fs::stat(name);
    if stat.as_ref().is_ok_and(|s| s.is_dir) {
        return Err(-21);
    }
    if flags & O_DIRECTORY != 0 {
        return Err(if stat.is_ok() { -20 } else { code::ENOENT });
    }
    if stat.is_ok() && flags & O_CREAT != 0 && flags & O_EXCL != 0 {
        return Err(-17);
    }
    let content = if flags & O_ACCMODE == O_RDONLY {
        match stat {
            Ok(stat) if stat.size > LAZY_FROM => {
                Content::Lazy(stat.size, [const { None }; WINDOWS])
            }
            _ => Content::Read(fs::read(name)?),
        }
    } else {
        if stat.is_err() && flags & O_CREAT == 0 {
            return Err(code::ENOENT);
        }
        // A new file appears at once, as on Unix, and a place where it may not be made gives
        // its error here instead of only when the file is closed.
        if stat.is_err() {
            fs::write(name, &[])?;
        }
        let mut written = Content::Write(null_mut(), 0);
        if stat.is_ok() && flags & O_TRUNC == 0 {
            let old = fs::read(name)?;
            put(&mut written, 0, &old).ok_or(code::ENOMEM)?;
        }
        written
    };
    let place = match (&content, flags & O_APPEND != 0) {
        (Content::Write(_, len), true) => *len,
        _ => 0,
    };
    let files = &mut table().files;
    let slot = files.iter().position(Option::is_none).ok_or(-23isize)?;
    files[slot] = Some(File {
        path,
        content,
        place,
        users: 1,
    });
    Ok(Fd::File(slot))
}

/// Puts `what` at descriptor `fd`, which must be free.
pub fn install(fd: usize, what: Fd) {
    table().fds[fd] = Some(what);
    table().private[fd] = false;
}

/// Opens `path` with `flags` straight into descriptor `fd` (for `DELTA_FDS`).
pub fn open_into(fd: usize, path: &str, flags: c_int) {
    if let Some(path) = path::current().join(path)
        && let Ok(what) = open_file(path, flags)
    {
        close(fd as c_int);
        install(fd, what);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn open(name: *const c_char, flags: c_int, _mode: c_int) -> c_int {
    let Some(path) = path::from_c(name) else {
        return fail(code::ENOENT);
    };
    let Some(fd) = free_fd(0) else {
        return fail(-24);
    };
    match open_file(path, flags) {
        Ok(what) => {
            install(fd, what);
            table().private[fd] = flags & O_CLOEXEC != 0;
            fd as c_int
        }
        Err(error) => fail(error),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn creat(name: *const c_char, mode: c_int) -> c_int {
    open(name, 1 | O_CREAT | O_TRUNC, mode)
}

/// Writes `data` at `place`, making room.
fn put(content: &mut Content, place: usize, data: &[u8]) -> Option<()> {
    let Content::Write(bytes, len) = content else {
        return None;
    };
    let end = place.checked_add(data.len())?;
    if end > *len {
        let grown = realloc((*bytes).cast(), end.next_power_of_two()).cast::<u8>();
        if grown.is_null() {
            return None;
        }
        // SAFETY: the new bytes between the old end and `place` are zeroed, as in a hole.
        unsafe { grown.add(*len).write_bytes(0, place.saturating_sub(*len)) };
        *bytes = grown;
        *len = end;
    }
    // SAFETY: the block has at least `end` bytes.
    unsafe { bytes.add(place).copy_from(data.as_ptr(), data.len()) };
    Some(())
}

fn file(fd: c_int) -> Option<&'static mut File> {
    match get(fd)? {
        Fd::File(slot) => table().files[slot].as_mut(),
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn write(fd: c_int, data: *const c_void, count: usize) -> isize {
    if data.is_null() && count > 0 {
        return fail(code::EINVAL) as isize;
    }
    // SAFETY: the caller passes `count` readable bytes.
    let data = unsafe { slice::from_raw_parts(data.cast::<u8>(), count) };
    match get(fd) {
        Some(Fd::Terminal) => {
            to_screen(data);
            count as isize
        }
        Some(Fd::Pipe { id, write: true }) | Some(Fd::Pair { write: id, .. }) => {
            match pipe::write(id, data) {
                Ok(count) => count as isize,
                Err(error) => fail(error) as isize,
            }
        }
        Some(Fd::Socket { .. }) => socket::send_bytes(fd, data, 0, None),
        Some(Fd::File(_)) => {
            let Some(file) = file(fd) else {
                return fail(EBADF) as isize;
            };
            if put(&mut file.content, file.place, data).is_none() {
                return fail(EBADF) as isize;
            }
            file.place += count;
            count as isize
        }
        _ => fail(EBADF) as isize,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn read(fd: c_int, out: *mut c_void, count: usize) -> isize {
    if out.is_null() && count > 0 {
        return fail(code::EINVAL) as isize;
    }
    // SAFETY: the caller passes room for `count` bytes.
    let out = unsafe { slice::from_raw_parts_mut(out.cast::<u8>(), count) };
    match get(fd) {
        Some(Fd::Terminal) => crate::terminal::read(out),
        Some(Fd::Random) => {
            crate::random::fill_entropy(out);
            out.len() as isize
        }
        Some(Fd::Pipe { id, write: false }) | Some(Fd::Pair { read: id, .. }) if count > 0 => {
            match pipe::read(id, out) {
                Ok(len) => len as isize,
                Err(error) => fail(error) as isize,
            }
        }
        Some(Fd::Pipe { write: false, .. }) | Some(Fd::Pair { .. }) => 0,
        Some(Fd::Socket { .. }) => match socket::receive_bytes(fd, out, 0) {
            Ok((len, ..)) => len as isize,
            Err(error) => fail(error) as isize,
        },
        Some(Fd::File(_)) => {
            let Some(file) = file(fd) else {
                return fail(EBADF) as isize;
            };
            if matches!(file.content, Content::Lazy(..)) {
                let len = count.min(out.len());
                return match read_lazy(file, &mut out[..len]) {
                    Ok(len) => {
                        file.place += len;
                        len as isize
                    }
                    Err(error) => fail(error) as isize,
                };
            }
            let data: &[u8] = match &file.content {
                Content::Read(data) => data,
                Content::Lazy(..) => &[],
                // SAFETY: the first `len` bytes are written.
                Content::Write(bytes, len) if !bytes.is_null() => unsafe {
                    slice::from_raw_parts(*bytes, *len)
                },
                Content::Write(..) => &[],
            };
            let rest = data.get(file.place..).unwrap_or(&[]);
            let len = rest.len().min(count);
            out[..len].copy_from_slice(&rest[..len]);
            file.place += len;
            len as isize
        }
        _ => fail(EBADF) as isize,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn lseek(fd: c_int, offset: i64, whence: c_int) -> i64 {
    let Some(file) = file(fd) else {
        return fail(if get(fd).is_some() { -29 } else { EBADF }).into();
    };
    let size = match &file.content {
        Content::Read(data) => data.len(),
        Content::Lazy(size, _) => *size,
        Content::Write(_, len) => *len,
    };
    let base = match whence {
        SEEK_SET => 0,
        SEEK_CUR => file.place as i64,
        SEEK_END => size as i64,
        _ => return fail(code::EINVAL).into(),
    };
    match usize::try_from(base + offset) {
        Ok(place) => {
            file.place = place;
            place as i64
        }
        Err(_) => fail(code::EINVAL).into(),
    }
}

/// Size, for `fstat`.
pub fn size(fd: c_int) -> usize {
    file(fd).map_or(0, |file| match &file.content {
        Content::Read(data) => data.len(),
        Content::Lazy(size, _) => *size,
        Content::Write(_, len) => *len,
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn close(fd: c_int) -> c_int {
    let Some(what) = get(fd) else {
        return fail(EBADF);
    };
    table().fds[fd as usize] = None;
    match what {
        Fd::Terminal | Fd::Random => 0,
        Fd::Pipe { id, write } => {
            if write {
                flush_out();
            }
            pipe::close(id, write);
            0
        }
        Fd::Pair { read, write } => {
            flush_out();
            pipe::close(read, false);
            pipe::close(write, true);
            0
        }
        Fd::Socket { id, .. } => {
            let _ = libdelta::net::close(id);
            0
        }
        Fd::File(slot) => {
            let files = &mut table().files;
            let Some(file) = files[slot].as_mut() else {
                return 0;
            };
            file.users -= 1;
            if file.users > 0 {
                return 0;
            }
            let Some(file) = files[slot].take() else {
                return 0;
            };
            let Content::Write(bytes, len) = file.content else {
                return 0;
            };
            let data = if bytes.is_null() {
                &[][..]
            } else {
                // SAFETY: the first `len` bytes are written.
                unsafe { slice::from_raw_parts(bytes, len) }
            };
            let result = fs::write(file.path.as_str(), data);
            free(bytes.cast());
            match result {
                Ok(()) => 0,
                Err(error) => fail(error),
            }
        }
    }
}

/// Another descriptor for the same thing.
fn share(what: Fd) {
    match what {
        Fd::Terminal | Fd::Random => {}
        Fd::Pipe { id, write } => pipe::share(id, write),
        Fd::Pair { read, write } => {
            pipe::share(read, false);
            pipe::share(write, true);
        }
        Fd::Socket { id, .. } => {
            let _ = libdelta::net::share(id);
        }
        Fd::File(slot) => {
            if let Some(file) = table().files[slot].as_mut() {
                file.users += 1;
            }
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn dup(fd: c_int) -> c_int {
    let Some(what) = get(fd) else {
        return fail(EBADF);
    };
    let Some(new) = free_fd(0) else {
        return fail(-24);
    };
    share(what);
    install(new, what);
    new as c_int
}

#[unsafe(no_mangle)]
pub extern "C" fn dup2(fd: c_int, new: c_int) -> c_int {
    let Some(what) = get(fd) else {
        return fail(EBADF);
    };
    if !(0..MOST as c_int).contains(&new) {
        return fail(EBADF);
    }
    if fd == new {
        return new;
    }
    if get(new).is_some() {
        close(new);
    }
    share(what);
    install(new as usize, what);
    new
}

/// `F_DUPFD` (0) gives the lowest free descriptor from `arg` on; the flags are not kept.
#[unsafe(no_mangle)]
pub extern "C" fn fcntl(fd: c_int, command: c_int, arg: c_int) -> c_int {
    let Some(what) = get(fd) else {
        return fail(EBADF);
    };
    match command {
        0 | 1030 => {
            let Some(new) = free_fd(arg.max(0) as usize) else {
                return fail(-24);
            };
            share(what);
            install(new, what);
            table().private[new] = command == 1030;
            new as c_int
        }
        F_GETFD => c_int::from(table().private[fd as usize]) * FD_CLOEXEC,
        F_SETFD => {
            table().private[fd as usize] = arg & FD_CLOEXEC != 0;
            0
        }
        F_GETFL => match what {
            Fd::Socket { nonblock: true, .. } => O_RDWR | O_NONBLOCK,
            Fd::Terminal if crate::terminal::nonblocking(None) => O_RDWR | O_NONBLOCK,
            _ => O_RDWR,
        },
        F_SETFL => {
            if let Fd::Terminal = what {
                crate::terminal::nonblocking(Some(arg & O_NONBLOCK != 0));
            }
            if let Fd::Socket { id, .. } = what {
                let nonblock = arg & O_NONBLOCK != 0;
                // Every descriptor of this socket, as they share the open file.
                for place in table().fds.iter_mut() {
                    if let Some(Fd::Socket { id: other, .. }) = place
                        && *other == id
                    {
                        *place = Some(Fd::Socket { id, nonblock });
                    }
                }
            }
            0
        }
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn pipe(fds: *mut c_int) -> c_int {
    pipe2(fds, 0)
}

/// `pipe` with `O_CLOEXEC` for both ends, if wanted.
#[unsafe(no_mangle)]
pub extern "C" fn pipe2(fds: *mut c_int, flags: c_int) -> c_int {
    if fds.is_null() {
        return fail(code::EINVAL);
    }
    let Some(read_end) = free_fd(0) else {
        return fail(-24);
    };
    let Some(write_end) = (read_end + 1..MOST).find(|fd| table().fds[*fd].is_none()) else {
        return fail(-24);
    };
    let id = match pipe::create() {
        Ok(id) => id,
        Err(error) => return fail(error),
    };
    install(read_end, Fd::Pipe { id, write: false });
    install(write_end, Fd::Pipe { id, write: true });
    let private = flags & O_CLOEXEC != 0;
    (table().private[read_end], table().private[write_end]) = (private, private);
    // SAFETY: the caller passes room for two descriptors.
    unsafe { fds.write(read_end as c_int) };
    // SAFETY: as above.
    unsafe { fds.add(1).write(write_end as c_int) };
    0
}

/// Whether the program talks to a terminal.
#[unsafe(no_mangle)]
pub extern "C" fn isatty(fd: c_int) -> c_int {
    if get(fd) == Some(Fd::Terminal) {
        1
    } else {
        fail(if get(fd).is_some() { -25 } else { EBADF });
        0
    }
}

/// Allocates two connected bidirectional local descriptors (`AF_UNIX` `socketpair`).
pub fn open_pair(
    r0: u32,
    w0: u32,
    r1: u32,
    w1: u32,
    private: bool,
) -> Result<(c_int, c_int), isize> {
    let first = free_fd(0).ok_or(code::ENOMEM)?;
    install(
        first,
        Fd::Pair {
            read: r0,
            write: w0,
        },
    );
    let Some(second) = free_fd(0) else {
        table().fds[first] = None;
        return Err(code::ENOMEM);
    };
    install(
        second,
        Fd::Pair {
            read: r1,
            write: w1,
        },
    );
    table().private[first] = private;
    table().private[second] = private;
    Ok((first as c_int, second as c_int))
}

/// Lets go of every end of a pipe, so that readers see the end and writers that nobody reads.
pub fn close_pipes() {
    for place in table().fds.iter_mut() {
        match *place {
            Some(Fd::Pipe { id, write }) => {
                pipe::close(id, write);
                *place = None;
            }
            Some(Fd::Pair { read, write }) => {
                pipe::close(read, false);
                pipe::close(write, true);
                *place = None;
            }
            _ => {}
        }
    }
}

/// The ends of pipes in the descriptor table, one per descriptor.
pub fn pipe_ends() -> impl Iterator<Item = (u32, bool)> {
    table()
        .fds
        .into_iter()
        .flat_map(|what| match what {
            Some(Fd::Pipe { id, write }) => [Some((id, write)), None],
            Some(Fd::Pair { read, write }) => [Some((read, false)), Some((write, true))],
            _ => [None, None],
        })
        .flatten()
}

/// The sockets in the descriptor table, one per descriptor.
pub fn sockets() -> impl Iterator<Item = u32> {
    table().fds.into_iter().filter_map(|what| match what {
        Some(Fd::Socket { id, .. }) => Some(id),
        _ => None,
    })
}

/// What a new program gets, as `DELTA_FDS`: `0=t;1=p3w;...`. Files stay here.
pub fn describe(plan: &[Option<Fd>; MOST], out: &mut impl Write) {
    for (fd, what) in plan.iter().enumerate() {
        let _ = match what {
            Some(Fd::Terminal) => write!(out, "{fd}=t;"),
            Some(Fd::Pipe { id, write }) => {
                write!(out, "{fd}=p{id}{};", if *write { 'w' } else { 'r' })
            }
            Some(Fd::Socket { id, nonblock }) => {
                write!(out, "{fd}=s{id}{};", if *nonblock { "n" } else { "" })
            }
            Some(Fd::Pair { read, write }) => write!(out, "{fd}=u{read},{write};"),
            Some(Fd::File(_)) | Some(Fd::Random) | None => Ok(()),
        };
    }
}

/// The descriptors that a new program could get (not files), and which of them are private.
pub fn current_plan() -> ([Option<Fd>; MOST], [bool; MOST]) {
    let mut plan = table().fds;
    for what in &mut plan {
        if matches!(what, Some(Fd::File(_))) {
            *what = None;
        }
    }
    (plan, table().private)
}

/// Takes the descriptors that `DELTA_FDS` describes. The others stay closed.
pub fn take_inherited(text: &str) {
    table().fds = [None; MOST];
    for item in text.split(';') {
        let Some((fd, what)) = item.split_once('=') else {
            continue;
        };
        let Some(fd) = fd.parse::<usize>().ok().filter(|fd| *fd < MOST) else {
            continue;
        };
        let mut chars = what.chars();
        match chars.next() {
            Some('t') => install(fd, Fd::Terminal),
            Some('p') => {
                let rest = chars.as_str();
                let write = rest.ends_with('w');
                if let Ok(id) = rest.trim_end_matches(['r', 'w']).parse() {
                    install(fd, Fd::Pipe { id, write });
                }
            }
            Some('s') => {
                let rest = chars.as_str();
                let nonblock = rest.ends_with('n');
                if let Ok(id) = rest.trim_end_matches('n').parse() {
                    install(fd, Fd::Socket { id, nonblock });
                }
            }
            Some('u') => {
                if let Some((r, w)) = chars.as_str().split_once(',')
                    && let (Ok(read), Ok(write)) = (r.parse(), w.parse())
                {
                    install(fd, Fd::Pair { read, write });
                }
            }
            Some('o') => {
                // `o<flags>:<path>`
                if let Some((flags, path)) = chars.as_str().split_once(':')
                    && let Ok(flags) = flags.parse()
                {
                    open_into(fd, path, flags);
                }
            }
            _ => {}
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn unlink(name: *const c_char) -> c_int {
    match path::from_c(name).map(|p| fs::remove(p.as_str())) {
        Some(Ok(())) => 0,
        Some(Err(error)) => fail(error),
        None => fail(code::ENOENT),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rmdir(name: *const c_char) -> c_int {
    unlink(name)
}

#[unsafe(no_mangle)]
pub extern "C" fn mkdir(name: *const c_char, _mode: c_int) -> c_int {
    match path::from_c(name).map(|p| fs::make_dir(p.as_str())) {
        Some(Ok(())) => 0,
        Some(Err(error)) => fail(error),
        None => fail(code::ENOENT),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rename(from: *const c_char, to: *const c_char) -> c_int {
    let (Some(from), Some(to)) = (path::from_c(from), path::from_c(to)) else {
        return fail(code::ENOENT);
    };
    match fs::rename(from.as_str(), to.as_str()) {
        Ok(()) => 0,
        Err(error) => fail(error),
    }
}
