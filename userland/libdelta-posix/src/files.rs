//! File descriptors. Each is the terminal (keyboard and screen), an open file, one end of a
//! pipe or a network socket (`socket.rs`). Small files are read whole when they are opened and
//! written when the last descriptor closes. Those of more than 1 MiB stay on the disk (`large.rs`):
//! they are read in windows and written in parts, so they do not have to fit in memory.
//! Programs that are started get their descriptors in `DELTA_FDS`.
//!
//! An open file that two programs have (after `fork`, or passed on by `posix_spawn`) is on the disk
//! before the other one starts. From then on both use one note, `File::note`, with the place in the
//! file and a number that changes with every write, so each sees what the other did and goes on
//! after it.

use core::ffi::{c_char, c_int, c_void};
use core::fmt::{self, Write};
use core::ptr::null_mut;
use core::slice;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use libdelta::delta_abi::{
    IPC_MAX_DATA, WATCH_ACCESS, WATCH_CLOSE_READ, WATCH_CLOSE_WRITE, WATCH_OPENED, errno as code,
};
use libdelta::{Shm, fs};

use crate::large::{FROM as LARGE, Large, Windows};
use crate::memory::{free, realloc};
use crate::path::{self, Path};
use crate::socket::{POLLIN, POLLOUT};
use crate::{Global, events, fail, memory, notify, pipe, signal, socket};

///
/// Browsers for Linux keep a descriptor for every picture of a film until it was shown.
pub const MOST: usize = if cfg!(target_pointer_width = "64") {
    1024
} else {
    512
};
/// Open files come in blocks of so many, and there is a place for each descriptor.
const BLOCK: usize = 32;
const BLOCKS: usize = MOST / BLOCK;

/// There is no place for another open file.
const ENFILE: isize = -23;

const O_ACCMODE: c_int = 3;
const O_RDONLY: c_int = 0;
pub const O_CREAT: c_int = 0o100;
pub const O_EXCL: c_int = 0o200;
pub const O_TRUNC: c_int = 0o1000;
const O_APPEND: c_int = 0o2000;
const O_DIRECTORY: c_int = 0o200000;
const O_CLOEXEC: c_int = 0o2000000;
const F_GETFD: c_int = 1;
const F_SETFD: c_int = 2;
const F_GETFL: c_int = 3;
const F_SETFL: c_int = 4;
const F_ADD_SEALS: c_int = 1033;
const F_GET_SEALS: c_int = 1034;
const O_RDWR: c_int = 2;
const O_NONBLOCK: c_int = 0o4000;
const FD_CLOEXEC: c_int = 1;

const SEEK_SET: c_int = 0;
const SEEK_CUR: c_int = 1;
const SEEK_END: c_int = 2;

pub const EBADF: isize = -9;

enum Content {
    Read(Shm),
    /// A large file opened for reading: its size, and what was read last.
    Lazy(usize, Windows),
    /// A large file opened for writing.
    Large(Large),
    /// Bytes from `malloc`, and how many are used.
    Write(*mut u8, usize),
    /// Not read yet, or changed by another program since.
    Unread,
}

impl Content {
    const EMPTY: Self = Self::Write(null_mut(), 0);

    fn len(&self) -> usize {
        match self {
            Self::Read(data) => data.len(),
            Self::Lazy(size, _) => *size,
            Self::Large(file) => file.size(),
            Self::Write(_, len) => *len,
            Self::Unread => 0,
        }
    }

    /// The bytes in memory; none of a large file.
    fn bytes(&self) -> &[u8] {
        match self {
            Self::Read(data) => data,
            // SAFETY: the first `len` bytes are written.
            Self::Write(bytes, len) if !bytes.is_null() => unsafe {
                slice::from_raw_parts(*bytes, *len)
            },
            _ => &[],
        }
    }

    /// Gives memory from `malloc` back.
    fn release(&mut self) {
        if let Self::Write(bytes, _) = *self {
            free(bytes.cast());
        }
        *self = Self::Unread;
    }
}

struct File {
    path: Path,
    content: Content,
    place: usize,
    /// Descriptors that use it.
    users: u32,
    /// How it was opened: `O_ACCMODE` and `O_APPEND`.
    flags: c_int,
    /// `content` is newer than the file on the disk.
    dirty: bool,
    /// For a file that other programs have open too: a pipe that holds one note of [`NOTE`]
    /// bytes. Who takes the note out may use the file, and puts it back afterwards.
    note: Option<u32>,
    /// The number of `content` in the note.
    version: u32,
    /// Written to a shared file, but not at its place yet.
    waiting: Content,
    /// When it was written to the disk last (`uptime_ms`).
    saved: u64,
    /// It is on a network drive that can only replace files, so all of it must stay in memory.
    whole: bool,
    /// It has no name any more, only a place in `/tmp` until the last descriptor closes.
    removed: bool,
    /// Somebody wants to know what programs do with it (`inotify`).
    watched: bool,
    /// The file server got something to write, so it tells them about the end itself.
    written: bool,
}

/// Version (4 bytes) and place (8 bytes) of a shared file.
const NOTE: usize = 12;
/// A shared file is written to the disk at most this often while a program writes, unless more
/// than [`WAITING`] bytes or a quarter of the file wait.
const SAVE_MS: u64 = 100;
const WAITING: usize = 256 * 1024;

impl File {
    fn new(path: Path, content: Content, flags: c_int) -> Self {
        Self {
            path,
            content,
            place: 0,
            users: 1,
            flags: flags & (O_ACCMODE | O_APPEND),
            dirty: false,
            note: None,
            version: 0,
            waiting: Content::EMPTY,
            saved: 0,
            whole: false,
            removed: false,
            watched: false,
            written: false,
        }
    }

    fn load(&mut self) -> Result<(), isize> {
        if matches!(self.content, Content::Unread) {
            self.content = match self.whole {
                true => self.read_whole()?,
                false => read_content(self.path.as_str(), self.flags & O_ACCMODE != O_RDONLY)?,
            };
        }
        Ok(())
    }

    /// Writes `data` at the place, or at the end with `O_APPEND`.
    fn write(&mut self, data: &[u8]) -> Result<(), isize> {
        self.load()?;
        let place = match self.flags & O_APPEND {
            0 => self.place,
            _ => self.content.len(),
        };
        self.change(place, data)?;
        self.dirty = true;
        self.place = place + data.len();
        Ok(())
    }

    /// Puts `data` at `place`, without the disk as long as the file is small.
    fn change(&mut self, place: usize, data: &[u8]) -> Result<(), isize> {
        let end = place.checked_add(data.len()).ok_or(-27isize)?;
        if end > LARGE && !self.whole && matches!(self.content, Content::Write(..)) {
            self.leave_memory()?;
        }
        if let Content::Large(file) = &mut self.content {
            match file.write(self.path.as_str(), place, data) {
                Err(code::EOPNOTSUPP) => self.back_to_memory()?,
                result => return result,
            }
        }
        put(&mut self.content, place, data).ok_or(code::ENOMEM)
    }

    /// The file is getting large, so from now on only its end is in memory.
    fn leave_memory(&mut self) -> Result<(), isize> {
        let (path, bytes) = (self.path.as_str(), self.content.bytes());
        let file = if !self.dirty && fs::stat(path).is_ok_and(|stat| stat.size == bytes.len()) {
            Large::new(bytes.len())
        } else if fs::is_network(path) {
            // One transfer from the start to the end, as FTP needs it.
            fs::create(path, 0)?;
            let mut file = Large::new(0);
            if file.write(path, 0, bytes).is_err() {
                self.whole = true;
                return Ok(());
            }
            file
        } else {
            fs::write(path, bytes)?;
            Large::new(bytes.len())
        };
        self.content.release();
        self.content = Content::Large(file);
        Ok(())
    }

    /// The server cannot change the file: reads all of it, and writes it again at the end.
    fn back_to_memory(&mut self) -> Result<(), isize> {
        // Lets the server finish what it has.
        fs::shorten(self.path.as_str(), u64::MAX)?;
        let mut content = self.read_whole()?;
        if let Content::Large(file) = &self.content {
            let (place, bytes) = file.waiting();
            put(&mut content, place, bytes).ok_or(code::ENOMEM)?;
        }
        self.content.release();
        self.content = content;
        (self.whole, self.dirty) = (true, true);
        Ok(())
    }

    fn read_whole(&self) -> Result<Content, isize> {
        let path = self.path.as_str();
        let size = fs::stat(path)?.size;
        let mut content = Content::EMPTY;
        while content.len() < size {
            let place = content.len();
            let part = fs::read_part(path, place as u64, fs::PART.min(size - place));
            let added = part.and_then(|part| match part.len() {
                0 => Err(code::EIO),
                _ => put(&mut content, place, &part).ok_or(code::ENOMEM),
            });
            if let Err(error) = added {
                content.release();
                return Err(error);
            }
        }
        Ok(content)
    }

    /// Makes the file shorter, or longer with zeros.
    fn resize(&mut self, length: usize) -> Result<(), isize> {
        self.load()?;
        let old = self.content.len();
        if length > old {
            self.change(length - 1, &[0])?;
        }
        self.dirty |= length != old;
        if length >= old {
            return Ok(());
        }
        if let Content::Large(file) = &mut self.content {
            match file.resize(self.path.as_str(), length) {
                Err(code::EOPNOTSUPP) => self.back_to_memory()?,
                result => return result,
            }
        }
        if let Content::Write(_, len) = &mut self.content {
            *len = length;
        }
        Ok(())
    }

    fn save(&mut self) -> Result<(), isize> {
        if self.dirty {
            self.written = true;
            if let Content::Large(file) = &mut self.content {
                match file.flush(self.path.as_str()) {
                    Err(code::EOPNOTSUPP) => self.back_to_memory()?,
                    result => {
                        // What did not fit on the disk is lost, so there is no second try.
                        self.dirty = false;
                        result?;
                    }
                }
            }
            if !matches!(self.content, Content::Large(_)) {
                fs::write(self.path.as_str(), self.content.bytes())?;
            }
            self.dirty = false;
            self.version = self.version.wrapping_add(1);
        }
        self.saved = libdelta::uptime_ms();
        Ok(())
    }

    /// Runs `what` while no other program uses the file, after taking over what they changed.
    fn alone<T>(&mut self, what: impl FnOnce(&mut Self) -> T) -> T {
        let Some(id) = self.note else {
            return what(self);
        };
        // A program that ended here would keep the note for ever.
        let mask = signal::block_all();
        let mut note = [0; NOTE];
        let taken = loop {
            match pipe::read(id, &mut note) {
                // Too many wait for it.
                Err(code::EAGAIN) => libdelta::sleep_ms(1),
                result => break result == Ok(NOTE),
            }
        };
        if taken {
            let [a, b, c, d, place @ ..] = note;
            let version = u32::from_le_bytes([a, b, c, d]);
            if version != self.version {
                self.content.release();
                self.version = version;
            }
            self.place = u64::from_le_bytes(place) as usize;
        }
        let result = what(self);
        if taken {
            self.leave_note(id);
        }
        signal::unblock(mask);
        result
    }

    fn leave_note(&self, id: u32) {
        let mut note = [0; NOTE];
        note[..4].copy_from_slice(&self.version.to_le_bytes());
        note[4..].copy_from_slice(&(self.place as u64).to_le_bytes());
        let _ = pipe::write(id, &note);
    }

    /// Brings what was written to the disk.
    fn settle(&mut self) -> Result<(), isize> {
        if self.waiting.len() == 0 {
            return self.save();
        }
        let mut waiting = core::mem::replace(&mut self.waiting, Content::EMPTY);
        let result = self.alone(|file| {
            let place = file.place;
            let result = file.write(waiting.bytes()).and_then(|()| file.save());
            if result.is_err() {
                // The other programs only know what is on the disk.
                file.content.release();
                file.dirty = false;
                file.place = place;
            }
            result
        });
        waiting.release();
        result
    }

    /// Makes the note for another program that gets this file too. Without one (all pipes are in
    /// use) that program goes on from here, but this one does not see what it does.
    fn share(&mut self) {
        if self.settle().is_err() || self.note.is_some() {
            return;
        }
        if let Ok(id) = pipe::create() {
            self.leave_note(id);
            self.note = Some(id);
        }
    }

    /// Before a question that does not read: other programs have to know everything, and small
    /// files go to the disk.
    fn catch_up(&mut self) -> Result<(), isize> {
        match self.content {
            Content::Large(_) if self.note.is_none() => Ok(()),
            _ => self.settle(),
        }
    }

    /// Size, with what other programs wrote.
    fn size(&mut self) -> Result<usize, isize> {
        self.catch_up()?;
        self.alone(|file| file.load().map(|()| file.content.len()))
    }

    /// The last descriptor is gone.
    fn finish(mut self) -> Result<(), isize> {
        let path = self.path;
        let result = if self.removed && self.note.is_none() {
            Ok(())
        } else {
            self.settle().and_then(|()| match &self.content {
                // The disk gave it room for more.
                Content::Large(file) if file.is_changed() => {
                    self.alone(|_| match fs::shorten(path.as_str(), u64::MAX) {
                        Err(code::ENOENT) => Ok(()),
                        result => result,
                    })
                }
                _ => Ok(()),
            })
        };
        if self.watched && !self.written && !self.removed {
            let end = match self.flags & O_ACCMODE {
                O_RDONLY => WATCH_CLOSE_READ,
                _ => WATCH_CLOSE_WRITE,
            };
            fs::happened(path.as_str(), end);
        }
        if self.removed && !open_files().any(|other| other.path.as_str() == path.as_str()) {
            let _ = fs::remove(path.as_str());
        }
        self.content.release();
        self.waiting.release();
        if let Some(id) = self.note {
            pipe::close(id, false);
            pipe::close(id, true);
        }
        result
    }
}

/// The content of a file on the disk. One opened for writing may be gone meanwhile.
fn read_content(name: &str, writable: bool) -> Result<Content, isize> {
    let stat = fs::stat(name);
    match stat {
        // Only a computer with 32 bits cannot count so far.
        Ok(stat) if stat.size == usize::MAX => return Err(-75),
        Ok(stat) if stat.size > LARGE && writable => {
            return Ok(Content::Large(Large::new(stat.size)));
        }
        Ok(stat) if stat.size > LARGE => return Ok(Content::Lazy(stat.size, Windows::EMPTY)),
        _ if !writable => return Ok(Content::Read(fs::read(name)?)),
        _ => {}
    }
    let mut content = Content::EMPTY;
    match stat {
        Ok(_) => put(&mut content, 0, &fs::read(name)?).ok_or(code::ENOMEM)?,
        Err(code::ENOENT) => {}
        Err(error) => return Err(error),
    }
    Ok(content)
}

fn open_files() -> impl Iterator<Item = &'static mut File> {
    table().files.iter_mut().map(|(_, file)| file)
}

/// Brings everything that was written to the disk, before another program starts.
pub fn settle_all() {
    open_files().for_each(|file| {
        let _ = file.settle();
    });
}

/// The path of the open file `fd` with a zero behind it, for `/proc/self/fd` in programs made for
/// Linux (`lin-compat`): its length, or -1 if it has none or needs more than `size` bytes. What was
/// written to the file is on the disk then, so that it can be opened a second time.
#[unsafe(no_mangle)]
pub extern "C" fn __delta_file_name(fd: c_int, out: *mut u8, size: usize) -> c_int {
    let Some(file) = file(fd).filter(|file| !file.removed) else {
        return -1;
    };
    let _ = file.settle();
    let name = file.path.as_str().as_bytes();
    if out.is_null() || name.len() >= size {
        return -1;
    }
    // SAFETY: the caller has `size` bytes at `out`, and the name and the zero fit into them.
    unsafe {
        out.copy_from_nonoverlapping(name.as_ptr(), name.len());
        out.add(name.len()).write(0);
    }
    name.len() as c_int
}

/// `ftruncate` for files (`src/c/files_at.c`): 1 if `fd` is something else.
#[unsafe(no_mangle)]
pub extern "C" fn __delta_resize_file(fd: c_int, length: i64) -> c_int {
    let Some(file) = file(fd) else {
        return if get(fd).is_some() { 1 } else { fail(EBADF) };
    };
    if file.flags & O_ACCMODE == O_RDONLY {
        return fail(code::EINVAL);
    }
    let result = usize::try_from(length)
        .map_err(|_| code::EINVAL)
        .and_then(|length| {
            file.settle()?;
            file.alone(|file| {
                file.resize(length)?;
                match file.note {
                    // The others only see what is on the disk.
                    Some(_) => file.save(),
                    None => Ok(()),
                }
            })
        });
    match result {
        Ok(()) => 0,
        Err(error) => fail(error),
    }
}

/// Brings what was written to the disk.
#[unsafe(no_mangle)]
pub extern "C" fn fsync(fd: c_int) -> c_int {
    match (file(fd), get(fd)) {
        (Some(file), _) => match file.settle().and_then(|()| fs::sync()) {
            Ok(()) => 0,
            Err(error) => fail(error),
        },
        // As on Linux, there is nothing to bring from pipes and terminals.
        (None, Some(_)) => fail(code::EINVAL),
        (None, None) => fail(EBADF),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn fdatasync(fd: c_int) -> c_int {
    fsync(fd)
}

#[unsafe(no_mangle)]
pub extern "C" fn sync() {
    settle_all();
    let _ = fs::sync();
}

/// The same for files that other programs have too, before waiting for them.
pub fn settle_shared() {
    open_files()
        .filter(|file| file.note.is_some())
        .for_each(|file| {
            let _ = file.settle();
        });
}

/// Before `fork`: the copy uses all open files too.
pub fn share_all() {
    open_files().for_each(File::share);
}

/// In the copy after `fork`, which does not have the shared memory of the original.
pub fn forked() {
    // The other threads of the original are not here to finish.
    SHOWING.store(0, Ordering::Relaxed);
    OUT_BUSY.store(false, Ordering::Relaxed);
    for file in open_files() {
        if matches!(
            file.content,
            Content::Read(_) | Content::Lazy(..) | Content::Large(_)
        ) {
            core::mem::forget(core::mem::replace(&mut file.content, Content::Unread));
        }
        // What the original could not write is its own business, and so is what it removes.
        (file.dirty, file.removed) = (false, false);
        // The original tells them.
        file.watched = false;
    }
}

/// Closes the files, for ends without `exit`.
pub fn close_files() {
    for fd in 0..MOST as c_int {
        if let Some(Fd::File(_)) = get(fd) {
            close(fd);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Fd {
    Terminal,
    File(usize),
    Pipe {
        id: u32,
        write: bool,
        nonblock: bool,
    },
    /// A socket of `svc.net`, and whether calls on it return at once (`O_NONBLOCK`).
    Socket {
        id: u32,
        nonblock: bool,
    },
    /// A connected socket of `AF_UNIX`: two pipes of `svc.pipe` (`local.rs`).
    Pair {
        read: u32,
        write: u32,
        nonblock: bool,
    },
    /// A socket of `AF_UNIX` without a name or a connection.
    Local {
        nonblock: bool,
    },
    /// A socket of `AF_UNIX` with a name.
    Listener {
        id: u32,
        nonblock: bool,
    },
    /// Memory of `svc.pipe` that programs share (`memory.rs`).
    Memory {
        id: u32,
    },
    /// `eventfd` or `timerfd` (`events.rs`).
    Counter {
        id: u32,
        nonblock: bool,
    },
    /// A list of descriptors to wait for (`events.rs`).
    Epoll(usize),
    /// `/dev/urandom` and `/dev/random` backed by `libdelta::entropy`.
    Random,
    /// `/dev/null`: empty to read, and what is written is gone.
    Null,
    /// `/dev/zero`: zeros without end, and what is written is gone.
    Zero,
}

/// The devices that this library has itself.
pub fn device(name: &str) -> Option<Fd> {
    match name {
        "/dev/urandom" | "/dev/random" => Some(Fd::Random),
        "/dev/null" => Some(Fd::Null),
        "/dev/zero" => Some(Fd::Zero),
        "/dev/tty" | "/dev/terminal" => Some(Fd::Terminal),
        _ => None,
    }
}

/// The descriptor that has a name, as `<(command)` of Bash gives one to a program.
pub fn named_descriptor(name: &str) -> Option<c_int> {
    match name {
        "/dev/stdin" => Some(0),
        "/dev/stdout" => Some(1),
        "/dev/stderr" => Some(2),
        _ => {
            let number = name.strip_prefix("/dev/fd/");
            let number = number.or_else(|| name.strip_prefix("/proc/self/fd/"))?;
            number.parse().ok().filter(|fd| *fd >= 0)
        }
    }
}

struct Table {
    fds: [Option<Fd>; MOST],
    /// Descriptors that new programs do not get.
    private: [bool; MOST],
    files: Files,
}

/// The open files. Most programs have few, so the memory comes when they need it.
struct Files([*mut [Option<File>; BLOCK]; BLOCKS]);

impl Files {
    fn blocks(&mut self) -> impl Iterator<Item = &mut [Option<File>; BLOCK]> {
        // SAFETY: a block that is not null came from `add` and stays.
        self.0.iter().map_while(|block| unsafe { block.as_mut() })
    }

    /// Every open file, with its number.
    fn iter_mut(&mut self) -> impl Iterator<Item = (usize, &mut File)> {
        let places = self.blocks().flatten().enumerate();
        places.filter_map(|(slot, file)| Some((slot, file.as_mut()?)))
    }

    /// The place of the open file `slot`, which [`Self::add`] gave.
    fn at(&mut self, slot: usize) -> Option<&mut Option<File>> {
        self.blocks().nth(slot / BLOCK)?.get_mut(slot % BLOCK)
    }

    fn get(&mut self, slot: usize) -> Option<&mut File> {
        self.at(slot)?.as_mut()
    }

    fn take(&mut self, slot: usize) -> Option<File> {
        self.at(slot)?.take()
    }

    fn add(&mut self, file: File) -> Result<usize, isize> {
        let mut places = self.blocks().flatten().enumerate();
        if let Some((slot, place)) = places.find(|(_, place)| place.is_none()) {
            *place = Some(file);
            return Ok(slot);
        }
        drop(places);
        let next = self.0.iter().position(|block| block.is_null());
        let next = next.ok_or(ENFILE)?;
        let block = memory::malloc(size_of::<[Option<File>; BLOCK]>());
        let block = block.cast::<[Option<File>; BLOCK]>();
        if block.is_null() {
            return Err(code::ENOMEM);
        }
        // SAFETY: the memory is new and has the size; `malloc` aligns for everything in a `File`.
        unsafe {
            for place in 0..BLOCK {
                block.cast::<Option<File>>().add(place).write(None);
            }
            (*block)[0] = Some(file);
        }
        self.0[next] = block;
        Ok(next * BLOCK)
    }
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
    files: Files([null_mut(); BLOCKS]),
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

/// The thread that is showing text it took out of `OUT`, plus one. The next one takes its text only
/// afterwards, so that the text of several threads keeps its order.
static SHOWING: AtomicUsize = AtomicUsize::new(0);

pub fn flush_out() {
    // Threads that sleep often come here for nothing.
    if SHOWING.load(Ordering::Acquire) == 0 && with_out(|out| out.len) == 0 {
        return;
    }
    let me = libdelta::gettid() + 1;
    let mut rounds = 0;
    let mine = loop {
        match SHOWING.compare_exchange(0, me, Ordering::Acquire, Ordering::Relaxed) {
            Ok(_) => break true,
            // A signal handler on top of the thread that shows text, or one that never comes back.
            Err(other) if other == me || rounds == 3000 => break false,
            Err(_) if rounds < 1000 => libdelta::yield_now(),
            Err(_) => libdelta::sleep_ms(1),
        }
        rounds += 1;
    };
    let (bytes, len) = with_out(Out::take);
    libdelta::print_bytes(&bytes[..len]);
    if mine {
        SHOWING.store(0, Ordering::Release);
    }
}

/// For `fflush` (`src/c/stdio.c`): what was written to the terminal goes on the screen now.
/// Programs such as readline write a line in parts and then wait for keys in `select`.
#[unsafe(no_mangle)]
pub extern "C" fn __delta_flush_terminal() {
    flush_out();
}

/// How `stdio.c` writes to a descriptor unless the program asks for something else: `_IOFBF` (0)
/// when a buffer is full, `_IOLBF` (1) after each line, or `_IONBF` (2) at once. The terminal has a
/// buffer of its own (`OUT`), and at the other end of a connection somebody may wait for a line.
#[unsafe(no_mangle)]
pub extern "C" fn __delta_buffering(fd: c_int) -> c_int {
    match get(fd) {
        Some(Fd::Terminal) => 2,
        Some(Fd::Pair { .. }) => 1,
        _ => 0,
    }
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
            (count, ends)
        });
        // Other threads can go on writing until it is on the screen.
        if full {
            flush_out();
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

/// As [`add`], for a function of C: closes `what` if there is no room.
pub fn add_or_close(what: Fd, private: bool) -> c_int {
    match add(what) {
        Ok(fd) => {
            set_private(fd, private);
            fd as c_int
        }
        Err(error) => {
            let_go(what);
            fail(error)
        }
    }
}

/// Whether new programs do not get the descriptor (`FD_CLOEXEC`).
pub fn set_private(fd: usize, private: bool) {
    table().private[fd] = private;
}

/// Opens a file for a descriptor. Errors as negative numbers.
fn open_file(path: Path, flags: c_int) -> Result<Fd, isize> {
    let name = path.as_str();
    if let Some(device) = device(name) {
        return Ok(device);
    }
    fs::take_watched();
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
    let writable = flags & O_ACCMODE != O_RDONLY;
    let empty = writable && flags & O_TRUNC != 0;
    if writable && stat.is_err() {
        if flags & O_CREAT == 0 {
            return Err(code::ENOENT);
        }
        // A new file appears at once, as on Unix, and a place where it may not be made gives
        // its error here instead of only when the file is closed.
        fs::write(name, &[])?;
    }
    let content = match empty {
        true => Content::EMPTY,
        false => read_content(name, writable)?,
    };
    let mut file = File::new(path, content, flags);
    file.dirty = empty && stat.is_ok_and(|stat| stat.size > 0);
    if flags & O_APPEND != 0 {
        file.place = file.content.len();
    }
    file.watched = fs::take_watched();
    if file.watched {
        fs::happened(name, WATCH_OPENED);
    }
    add_file(file)
}

fn add_file(file: File) -> Result<Fd, isize> {
    table().files.add(file).map(Fd::File)
}

/// Puts `what` at descriptor `fd`, which must be free.
pub fn install(fd: usize, what: Fd) {
    table().fds[fd] = Some(what);
    table().private[fd] = false;
}

/// Opens `path` with `flags` straight into descriptor `fd` (for `DELTA_FDS`).
pub fn open_into(fd: usize, path: &str, flags: c_int) {
    if let Some(path) = path_from(path)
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
    if let Some(fd) = named_descriptor(path.as_str()) {
        let new = dup(fd);
        if new >= 0 {
            table().private[new as usize] = flags & O_CLOEXEC != 0;
        }
        return new;
    }
    if free_fd(0).is_none() {
        return fail(-24);
    }
    // Another thread may have taken that descriptor in the meantime.
    match open_file(path, flags) {
        Ok(what) => add_or_close(what, flags & O_CLOEXEC != 0),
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
        Fd::File(slot) => table().files.get(slot),
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn write(fd: c_int, data: *const c_void, count: usize) -> isize {
    events::touched(fd, POLLOUT);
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
        Some(Fd::Null | Fd::Zero) => count as isize,
        Some(
            Fd::Pipe {
                id,
                write: true,
                nonblock,
            }
            | Fd::Pair {
                write: id,
                nonblock,
                ..
            },
        ) => {
            let result = match nonblock {
                true => pipe::send_all(id, data, &[], true),
                false => pipe::write(id, data),
            };
            match result {
                Ok(count) => count as isize,
                Err(error) => {
                    if error == code::EPIPE {
                        signal::nobody_reads();
                    }
                    fail(error) as isize
                }
            }
        }
        Some(Fd::Socket { .. }) => socket::send_bytes(fd, data, 0, None),
        Some(Fd::Memory { id }) => match pipe::write_memory(id, data) {
            Ok(count) => count as isize,
            Err(error) => fail(error) as isize,
        },
        Some(Fd::Counter { id, nonblock }) => match events::add(id, nonblock, data) {
            Ok(count) => count as isize,
            Err(error) => fail(error) as isize,
        },
        Some(Fd::Epoll(_)) => fail(code::EINVAL) as isize,
        Some(Fd::File(_)) => {
            let Some(file) = file(fd) else {
                return fail(EBADF) as isize;
            };
            if file.flags & O_ACCMODE == O_RDONLY {
                return fail(EBADF) as isize;
            }
            if count == 0 {
                return 0;
            }
            let result = if file.note.is_none() {
                file.write(data)
            } else {
                let len = file.waiting.len();
                let much = WAITING.max(file.content.len() / 4).min(LARGE);
                match put(&mut file.waiting, len, data) {
                    None => Err(code::ENOMEM),
                    Some(())
                        if len + count >= much
                            || libdelta::uptime_ms().saturating_sub(file.saved) >= SAVE_MS =>
                    {
                        file.settle()
                    }
                    Some(()) => Ok(()),
                }
            };
            match result {
                Ok(()) => count as isize,
                Err(error) => fail(error) as isize,
            }
        }
        _ => fail(EBADF) as isize,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn read(fd: c_int, out: *mut c_void, count: usize) -> isize {
    events::touched(fd, POLLIN);
    if out.is_null() && count > 0 {
        return fail(code::EINVAL) as isize;
    }
    // SAFETY: the caller passes room for `count` bytes.
    let out = unsafe { slice::from_raw_parts_mut(out.cast::<u8>(), count) };
    match get(fd) {
        Some(Fd::Terminal) => crate::terminal::read(out),
        Some(Fd::Null) => 0,
        Some(Fd::Zero) => {
            out.fill(0);
            out.len() as isize
        }
        Some(Fd::Random) => {
            crate::random::fill_entropy(out);
            out.len() as isize
        }
        Some(
            Fd::Pipe {
                id,
                write: false,
                nonblock,
            }
            | Fd::Pair {
                read: id, nonblock, ..
            },
        ) if count > 0 => {
            let result = match nonblock || count > IPC_MAX_DATA {
                true => pipe::receive(id, out, nonblock, false).map(|got| {
                    // Plain reading gives no descriptors.
                    let passed = got.about().split(';').filter(|text| !text.is_empty());
                    passed.filter_map(take_one).for_each(drop_taken);
                    got.len
                }),
                false => pipe::read(id, out),
            };
            match result {
                Ok(len) => len as isize,
                Err(error) => fail(error) as isize,
            }
        }
        Some(Fd::Pipe { write: false, .. }) | Some(Fd::Pair { .. }) => 0,
        Some(Fd::Memory { id }) => match pipe::read_memory(id, out) {
            Ok(len) => len as isize,
            Err(error) => fail(error) as isize,
        },
        Some(Fd::Counter { id, nonblock }) if notify::is_one(id) => {
            match notify::read(id, nonblock, out) {
                Ok(len) => len as isize,
                Err(error) => fail(error) as isize,
            }
        }
        Some(Fd::Counter { id, nonblock }) => match events::take(id, nonblock, out) {
            Ok(len) => len as isize,
            Err(error) => fail(error) as isize,
        },
        Some(Fd::Epoll(_)) => fail(code::EINVAL) as isize,
        Some(Fd::Socket { .. }) => match socket::receive_bytes(fd, out, 0) {
            Ok((len, ..)) => len as isize,
            Err(error) => fail(error) as isize,
        },
        Some(Fd::File(_)) => {
            let Some(file) = file(fd) else {
                return fail(EBADF) as isize;
            };
            let (start, end) = (file.place, file.place.saturating_add(count));
            let ready = match &file.content {
                Content::Large(large) if file.note.is_none() && !large.is_waiting(start, end) => {
                    Ok(())
                }
                _ => file.settle(),
            };
            let result = ready.and_then(|()| {
                file.alone(|file| {
                    file.load()?;
                    let (path, place) = (file.path.as_str(), file.place);
                    let len = match &mut file.content {
                        Content::Lazy(size, windows) => windows.read(path, *size, place, out)?,
                        Content::Large(file) => file.read(path, place, out)?,
                        content => {
                            let rest = content.bytes().get(place..).unwrap_or(&[]);
                            let len = rest.len().min(count);
                            out[..len].copy_from_slice(&rest[..len]);
                            len
                        }
                    };
                    file.place += len;
                    if file.watched && len > 0 {
                        fs::happened(file.path.as_str(), WATCH_ACCESS);
                    }
                    Ok(len)
                })
            });
            match result {
                Ok(len) => len as isize,
                Err(error) => fail(error) as isize,
            }
        }
        _ => fail(EBADF) as isize,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn lseek(fd: c_int, offset: i64, whence: c_int) -> i64 {
    if matches!(get(fd), Some(Fd::Null | Fd::Zero)) {
        return 0;
    }
    if let Some(Fd::Memory { id }) = get(fd) {
        return match memory::seek(id, offset, whence) {
            Ok(place) => place,
            Err(error) => fail(error).into(),
        };
    }
    let Some(file) = file(fd) else {
        return fail(if get(fd).is_some() { -29 } else { EBADF }).into();
    };
    let result = file.catch_up().and_then(|()| {
        file.alone(|file| {
            let base = match whence {
                SEEK_SET => 0,
                SEEK_CUR => file.place as i64,
                SEEK_END => {
                    file.load()?;
                    file.content.len() as i64
                }
                _ => return Err(code::EINVAL),
            };
            let place = base.checked_add(offset).ok_or(code::EINVAL)?;
            file.place = usize::try_from(place).map_err(|_| code::EINVAL)?;
            Ok(place)
        })
    });
    match result {
        Ok(place) => place,
        Err(error) => fail(error).into(),
    }
}

/// Path of an open file.
pub fn path_of(fd: c_int) -> Option<Path> {
    file(fd).map(|file| file.path)
}

/// Brings what was written to the disk, where other programs see it.
pub fn settle(fd: c_int) -> Result<(), isize> {
    file(fd).map_or(Ok(()), File::settle)
}

/// Size, for `fstat`.
pub fn size(fd: c_int) -> usize {
    if let Some(Fd::Memory { id }) = get(fd) {
        return memory::size(id, None).unwrap_or(0) as usize;
    }
    file(fd).map_or(0, |file| file.size().unwrap_or(0))
}

/// Whether the descriptor is an open file, so that using it may take as long as the disk needs.
#[unsafe(no_mangle)]
pub extern "C" fn delta_is_file(fd: c_int) -> c_int {
    matches!(get(fd), Some(Fd::File(_))).into()
}

#[unsafe(no_mangle)]
pub extern "C" fn close(fd: c_int) -> c_int {
    let Some(what) = get(fd) else {
        return fail(EBADF);
    };
    table().fds[fd as usize] = None;
    events::forget(fd);
    match what {
        Fd::Terminal | Fd::Random | Fd::Null | Fd::Zero | Fd::Local { .. } => 0,
        Fd::Pipe { id, write, .. } => {
            if write {
                flush_out();
            }
            pipe::close(id, write);
            0
        }
        Fd::Listener { id, .. } | Fd::Memory { id } | Fd::Counter { id, .. } => {
            pipe::close(id, false);
            if matches!(what, Fd::Counter { .. }) && notify::is_one(id) {
                notify::closed(id);
            }
            0
        }
        Fd::Epoll(slot) => {
            events::close(slot);
            0
        }
        Fd::Pair { read, write, .. } => {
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
            let Some(file) = files.get(slot) else {
                return 0;
            };
            file.users -= 1;
            if file.users > 0 {
                return 0;
            }
            let Some(file) = files.take(slot) else {
                return 0;
            };
            match file.finish() {
                Ok(()) => 0,
                Err(error) => fail(error),
            }
        }
    }
}

/// The first three descriptors are the terminal.
pub fn use_terminal() {
    for fd in 0..3 {
        if get(fd).is_some() {
            close(fd);
        }
        install(fd as usize, Fd::Terminal);
    }
}

/// Another descriptor for the same thing.
fn share(what: Fd) {
    match what {
        Fd::Terminal | Fd::Random | Fd::Null | Fd::Zero | Fd::Local { .. } => {}
        Fd::Pipe { id, write, .. } => pipe::share(id, write),
        Fd::Listener { id, .. } | Fd::Memory { id } | Fd::Counter { id, .. } => {
            pipe::share(id, false)
        }
        Fd::Epoll(slot) => events::share(slot),
        Fd::Pair { read, write, .. } => {
            pipe::share(read, false);
            pipe::share(write, true);
        }
        Fd::Socket { id, .. } => {
            let _ = libdelta::net::share(id);
        }
        Fd::File(slot) => {
            if let Some(file) = table().files.get(slot) {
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
        F_ADD_SEALS | F_GET_SEALS => {
            let more = if command == F_ADD_SEALS { arg } else { 0 };
            match what {
                Fd::Memory { id } => match memory::seal(id, more as u32) {
                    Ok(_) if command == F_ADD_SEALS => 0,
                    Ok(seals) => seals as c_int,
                    Err(error) => fail(error),
                },
                _ => fail(code::EINVAL),
            }
        }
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
            Fd::Socket { nonblock: true, .. }
            | Fd::Pipe { nonblock: true, .. }
            | Fd::Pair { nonblock: true, .. }
            | Fd::Listener { nonblock: true, .. }
            | Fd::Counter { nonblock: true, .. }
            | Fd::Local { nonblock: true } => O_RDWR | O_NONBLOCK,
            Fd::Terminal if crate::terminal::nonblocking(None) => O_RDWR | O_NONBLOCK,
            _ => O_RDWR,
        },
        F_SETFL => {
            if let Fd::Terminal = what {
                crate::terminal::nonblocking(Some(arg & O_NONBLOCK != 0));
            }
            if let Some(new) = with_nonblock(what, arg & O_NONBLOCK != 0) {
                table().fds[fd as usize] = Some(new);
                // Every descriptor of the same thing, as they share the open file.
                for place in table().fds.iter_mut().flatten() {
                    if !matches!(what, Fd::Local { .. }) && *place == what {
                        *place = new;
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
    let nonblock = flags & O_NONBLOCK != 0;
    for (fd, write) in [(read_end, false), (write_end, true)] {
        install(
            fd,
            Fd::Pipe {
                id,
                write,
                nonblock,
            },
        );
    }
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
    nonblock: bool,
) -> Result<(c_int, c_int), isize> {
    let first = free_fd(0).ok_or(code::ENOMEM)?;
    install(
        first,
        Fd::Pair {
            read: r0,
            write: w0,
            nonblock,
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
            nonblock,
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
            Some(Fd::Pipe { id, write, .. }) => {
                pipe::close(id, write);
                *place = None;
            }
            Some(Fd::Listener { id, .. } | Fd::Memory { id } | Fd::Counter { id, .. }) => {
                pipe::close(id, false);
                *place = None;
            }
            Some(Fd::Pair { read, write, .. }) => {
                pipe::close(read, false);
                pipe::close(write, true);
                *place = None;
            }
            _ => {}
        }
    }
}

/// The ends of pipes in the descriptor table, one per descriptor, and those of the notes of files.
pub fn pipe_ends() -> impl Iterator<Item = (u32, bool)> {
    ends_of(table().fds)
}

/// The ends of pipes that a program with these descriptors has.
pub fn ends_of(fds: [Option<Fd>; MOST]) -> impl Iterator<Item = (u32, bool)> {
    let notes = table().files.iter_mut().filter_map(move |(slot, file)| {
        let used = fds.contains(&Some(Fd::File(slot)));
        file.note.filter(|_| used)
    });
    fds.into_iter()
        .flat_map(|what| match what {
            Some(Fd::Pipe { id, write, .. }) => [Some((id, write)), None],
            Some(Fd::Listener { id, .. } | Fd::Memory { id } | Fd::Counter { id, .. }) => {
                [Some((id, false)), None]
            }
            Some(Fd::Pair { read, write, .. }) => [Some((read, false)), Some((write, true))],
            _ => [None, None],
        })
        .flatten()
        .chain(notes.flat_map(|id| [(id, false), (id, true)]))
}

/// The sockets in the descriptor table, one per descriptor.
pub fn sockets() -> impl Iterator<Item = u32> {
    table().fds.into_iter().filter_map(|what| match what {
        Some(Fd::Socket { id, .. }) => Some(id),
        _ => None,
    })
}

/// Makes the notes for the files that a new program gets while this one keeps them.
pub fn share_files(plan: &[Option<Fd>; MOST]) {
    for (slot, file) in table().files.iter_mut() {
        if plan.contains(&Some(Fd::File(slot))) {
            file.share();
        }
    }
}

/// A path in `DELTA_FDS`, where `;` ends an entry.
pub struct Name<'a>(pub &'a str);

impl fmt::Display for Name<'_> {
    fn fmt(&self, out: &mut fmt::Formatter) -> fmt::Result {
        self.0.chars().try_for_each(|c| match c {
            '%' => out.write_str("%25"),
            ';' => out.write_str("%3B"),
            _ => out.write_char(c),
        })
    }
}

/// The path that [`Name`] wrote.
fn path_from(name: &str) -> Option<Path> {
    let mut bytes = [0; path::MOST];
    let mut len = 0;
    let mut rest = name.as_bytes();
    while let [first, ..] = rest {
        let (byte, used) = match rest {
            [b'%', b'2', b'5', ..] => (b'%', 3),
            [b'%', b'3', b'B', ..] => (b';', 3),
            _ => (*first, 1),
        };
        *bytes.get_mut(len)? = byte;
        len += 1;
        rest = &rest[used..];
    }
    path::current().join(core::str::from_utf8(&bytes[..len]).ok()?)
}

/// What a new program gets, as `DELTA_FDS`: `0=t;1=p3w;...`. `d<descriptor>` is the same file
/// again; see [`describe_one`] for the others.
pub fn describe(plan: &[Option<Fd>; MOST], out: &mut impl Write) {
    for (fd, what) in plan.iter().enumerate() {
        let Some(what) = *what else {
            continue;
        };
        // The new program does not have its list.
        if matches!(what, Fd::Epoll(_)) {
            continue;
        }
        let first = plan.iter().position(|other| *other == Some(what));
        let _ = match first {
            Some(first) if first < fd && matches!(what, Fd::File(_)) => {
                write!(out, "{fd}=d{first};")
            }
            _ => write!(out, "{fd}=").and_then(|()| describe_one(what, out)),
        };
    }
}

/// One descriptor and `;`. A file is `f<flags>,<place>,<note or ->:<path>`. An `n` after the
/// numbers of a pipe or socket means that it does not wait.
pub fn describe_one(what: Fd, out: &mut impl Write) -> fmt::Result {
    let end = |nonblock: bool| if nonblock { "n;" } else { ";" };
    match what {
        Fd::Terminal => out.write_str("t;"),
        Fd::Null => out.write_str("n;"),
        Fd::Zero => out.write_str("z;"),
        Fd::Random => out.write_str("r;"),
        Fd::Local { nonblock } => write!(out, "x{}", end(nonblock)),
        Fd::Pipe {
            id,
            write,
            nonblock,
        } => write!(
            out,
            "p{id}{}{}",
            if write { 'w' } else { 'r' },
            end(nonblock)
        ),
        Fd::Socket { id, nonblock } => write!(out, "s{id}{}", end(nonblock)),
        Fd::Listener { id, nonblock } => write!(out, "l{id}{}", end(nonblock)),
        Fd::Memory { id } => write!(out, "m{id};"),
        Fd::Counter { id, nonblock } => write!(out, "e{id}{}", end(nonblock)),
        Fd::Epoll(_) => Err(fmt::Error),
        Fd::Pair {
            read,
            write,
            nonblock,
        } => write!(out, "u{read},{write}{}", end(nonblock)),
        Fd::File(slot) => {
            let Some(file) = table().files.get(slot) else {
                return Ok(());
            };
            write!(out, "f{},{},", file.flags, file.place)?;
            match file.note {
                Some(id) => write!(out, "{id}")?,
                None => out.write_str("-")?,
            }
            if file.watched {
                out.write_str(",w")?;
            }
            write!(out, ":{};", Name(file.path.as_str()))
        }
    }
}

/// The descriptor that [`describe_one`] wrote, without the `;`. The uses that belong to the text
/// are those of the new descriptor.
pub fn take_one(text: &str) -> Option<Fd> {
    let mut chars = text.chars();
    let kind = chars.next()?;
    let rest = chars.as_str();
    let numbers = rest.trim_end_matches('n');
    let nonblock = numbers.len() < rest.len();
    match kind {
        't' => Some(Fd::Terminal),
        'n' => Some(Fd::Null),
        'z' => Some(Fd::Zero),
        'r' => Some(Fd::Random),
        'x' => Some(Fd::Local { nonblock }),
        'p' => Some(Fd::Pipe {
            id: numbers.trim_end_matches(['r', 'w']).parse().ok()?,
            write: numbers.ends_with('w'),
            nonblock,
        }),
        's' => Some(Fd::Socket {
            id: numbers.parse().ok()?,
            nonblock,
        }),
        'l' => Some(Fd::Listener {
            id: numbers.parse().ok()?,
            nonblock,
        }),
        'm' => Some(Fd::Memory {
            id: numbers.parse().ok()?,
        }),
        'e' => Some(Fd::Counter {
            id: numbers.parse().ok()?,
            nonblock,
        }),
        'u' => {
            let (read, write) = numbers.split_once(',')?;
            Some(Fd::Pair {
                read: read.parse().ok()?,
                write: write.parse().ok()?,
                nonblock,
            })
        }
        'f' => inherited_file(rest),
        _ => None,
    }
}

/// Makes a use of `what` for a message to another program.
pub fn share_with_others(what: Fd) {
    let Fd::File(slot) = what else {
        return share(what);
    };
    if let Some(file) = table().files.get(slot) {
        file.share();
        if let Some(note) = file.note {
            pipe::share(note, false);
            pipe::share(note, true);
        }
    }
}

/// Closes what [`take_one`] got and no descriptor has.
pub fn drop_taken(what: Fd) {
    match what {
        Fd::File(slot) => {
            if let Some(file) = table().files.take(slot) {
                let _ = file.finish();
            }
        }
        _ => let_go(what),
    }
}

/// Gives back what [`share_with_others`] made.
pub fn let_go(what: Fd) {
    match what {
        Fd::Terminal | Fd::Random | Fd::Null | Fd::Zero | Fd::Local { .. } => {}
        Fd::Pipe { id, write, .. } => pipe::close(id, write),
        Fd::Listener { id, .. } | Fd::Memory { id } | Fd::Counter { id, .. } => {
            pipe::close(id, false)
        }
        Fd::Epoll(slot) => events::close(slot),
        Fd::Pair { read, write, .. } => {
            pipe::close(read, false);
            pipe::close(write, true);
        }
        Fd::Socket { id, .. } => {
            let _ = libdelta::net::close(id);
        }
        Fd::File(slot) => {
            if let Some(note) = table().files.get(slot).and_then(|file| file.note) {
                pipe::close(note, false);
                pipe::close(note, true);
            }
        }
    }
}

/// The same with or without `O_NONBLOCK`, for what knows it.
fn with_nonblock(what: Fd, nonblock: bool) -> Option<Fd> {
    Some(match what {
        Fd::Pipe { id, write, .. } => Fd::Pipe {
            id,
            write,
            nonblock,
        },
        Fd::Pair { read, write, .. } => Fd::Pair {
            read,
            write,
            nonblock,
        },
        Fd::Socket { id, .. } => Fd::Socket { id, nonblock },
        Fd::Listener { id, .. } => Fd::Listener { id, nonblock },
        Fd::Counter { id, .. } => Fd::Counter { id, nonblock },
        Fd::Local { .. } => Fd::Local { nonblock },
        _ => return None,
    })
}

/// Makes something else of an open descriptor.
pub fn replace(fd: c_int, what: Fd) {
    table().fds[fd as usize] = Some(what);
}

/// The descriptors that a new program could get, and which of them are private.
pub fn current_plan() -> ([Option<Fd>; MOST], [bool; MOST]) {
    (table().fds, table().private)
}

/// A file of the program before, from `<flags>,<place>,<note or ->:<path>`.
fn inherited_file(text: &str) -> Option<Fd> {
    let (numbers, name) = text.split_once(':')?;
    let mut numbers = numbers.split(',');
    let flags = numbers.next()?.parse().ok()?;
    let mut file = File::new(path_from(name)?, Content::Unread, flags);
    file.place = numbers.next()?.parse().ok()?;
    file.note = numbers.next()?.parse().ok();
    file.watched = numbers.next().is_some();
    add_file(file).ok()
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
            Some('d') => {
                if let Some(what) = chars.as_str().parse().ok().and_then(get) {
                    share(what);
                    install(fd, what);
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
            _ => {
                if let Some(what) = take_one(what) {
                    install(fd, what);
                }
            }
        }
    }
}

/// Removes a file. One that is still open here gets a place in `/tmp`, where it can be read and
/// written until the last descriptor closes.
fn remove(path: Path) -> Result<(), isize> {
    let same = |file: &&mut File| file.path.as_str() == path.as_str();
    let in_memory = |file: &File| matches!(file.content, Content::Read(_));
    if path.as_str().starts_with("/user/")
        && open_files().filter(same).any(|file| !in_memory(file))
        && let Some(place) = path::hidden()
        && fs::rename(path.as_str(), place.as_str()).is_ok()
    {
        for file in open_files().filter(same) {
            (file.path, file.removed) = (place, true);
        }
        return Ok(());
    }
    fs::remove(path.as_str())
}

#[unsafe(no_mangle)]
pub extern "C" fn unlink(name: *const c_char) -> c_int {
    match path::from_c(name).map(remove) {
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
    let Some(path) = path::from_c(name) else {
        return fail(code::ENOENT);
    };
    match fs::make_dir(path.as_str()) {
        Ok(()) => 0,
        // `mkdir -p` goes on when a folder is there, also one in which the program may not write.
        Err(_) if fs::stat(path.as_str()).is_ok() => fail(crate::sysv::EEXIST),
        Err(error) => fail(error),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rename(from: *const c_char, to: *const c_char) -> c_int {
    let (Some(from), Some(to)) = (path::from_c(from), path::from_c(to)) else {
        return fail(code::ENOENT);
    };
    let new = to;
    let (from, to) = (from.as_str(), to.as_str());
    // What was written under the old name belongs to the file.
    for file in open_files().filter(|file| file.path.as_str() == from) {
        if let Err(error) = file.settle() {
            return fail(error);
        }
    }
    let result = match fs::stat(to) {
        Ok(_) if from == to => Ok(()),
        Ok(old) => rename_over(from, to, old.is_dir),
        Err(_) => fs::rename(from, to),
    };
    match result {
        Ok(()) => {
            // The descriptors go with the file.
            for file in open_files().filter(|file| file.path.as_str() == from) {
                file.path = new;
            }
            0
        }
        Err(error) => fail(error),
    }
}

/// `rename` over a file that is there. The old file gets another name first and comes back if
/// something fails, so there is always a whole one.
fn rename_over(from: &str, to: &str, folder: bool) -> Result<(), isize> {
    match fs::stat(from)?.is_dir {
        // Only an empty folder gives way to another one.
        true if folder => {
            fs::remove(to)?;
            return fs::rename(from, to);
        }
        true => return Err(-20),
        false if folder => return Err(-21),
        false => {}
    }
    // In the same folder, and short, as paths have a limit.
    let mut name = [0; path::MOST];
    let start = to.rfind('/').map_or(0, |slash| slash + 1);
    name[..start].copy_from_slice(&to.as_bytes()[..start]);
    name[start..][..8].copy_from_slice(b".000000~");
    let mut number = libdelta::getpid();
    for digit in name[start + 1..start + 7].iter_mut().rev() {
        *digit = b'0' + (number % 10) as u8;
        number /= 10;
    }
    let aside = core::str::from_utf8(&name[..start + 8]).map_err(|_| code::EINVAL)?;
    fs::rename(to, aside)?;
    if let Err(error) = fs::rename(from, to) {
        let _ = fs::rename(aside, to);
        return Err(error);
    }
    fs::remove(aside)
}
