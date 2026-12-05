//! File descriptors: 0 is the keyboard of the terminal, 1 and 2 its screen. Files are read
//! whole when they are opened and written when they are closed.

use core::ffi::{CStr, c_char, c_int, c_void};
use core::ptr::null_mut;
use core::slice;

use libdelta::delta_abi::errno as code;
use libdelta::{Shm, fs};

use crate::memory::{free, realloc};
use crate::{Global, fail};

const MOST: usize = 16;
const PATH: usize = 256;

const O_ACCMODE: c_int = 3;
const O_RDONLY: c_int = 0;
const O_CREAT: c_int = 0o100;
const O_TRUNC: c_int = 0o1000;
const O_APPEND: c_int = 0o2000;
const O_DIRECTORY: c_int = 0o200000;

const SEEK_SET: c_int = 0;
const SEEK_CUR: c_int = 1;
const SEEK_END: c_int = 2;

enum Content {
    Read(Shm),
    /// Bytes from `malloc`, and how many are used.
    Write(*mut u8, usize),
}

struct File {
    path: [u8; PATH],
    path_len: usize,
    content: Content,
    place: usize,
}

static FILES: Global<[Option<File>; MOST]> = Global::new([const { None }; MOST]);

/// Waiting for the end of the line.
struct Out {
    bytes: [u8; 256],
    len: usize,
}

static OUT: Global<Out> = Global::new(Out {
    bytes: [0; 256],
    len: 0,
});

fn files() -> &'static mut [Option<File>; MOST] {
    // SAFETY: programs have one thread, and no caller keeps the reference across another call.
    unsafe { FILES.get() }
}

fn show(bytes: &[u8]) {
    for chunk in bytes.utf8_chunks() {
        libdelta::print(format_args!("{}", chunk.valid()));
        if !chunk.invalid().is_empty() {
            libdelta::print(format_args!("?"));
        }
    }
}

fn flush_out() {
    // SAFETY: see `files`.
    let out = unsafe { OUT.get() };
    show(&out.bytes[..out.len]);
    out.len = 0;
}

fn to_screen(bytes: &[u8]) {
    for byte in bytes {
        // SAFETY: see `files`; the reference ends before `flush_out` takes another.
        if unsafe { OUT.get() }.len == 256 {
            flush_out();
        }
        // SAFETY: as above.
        let out = unsafe { OUT.get() };
        out.bytes[out.len] = *byte;
        out.len += 1;
        if *byte == b'\n' {
            flush_out();
        }
    }
}

/// Shows what waits and writes the files that are still open.
pub fn flush_all() {
    flush_out();
    for fd in 3..MOST {
        close(fd as c_int);
    }
}

fn path<'a>(name: *const c_char) -> Option<&'a str> {
    if name.is_null() {
        return None;
    }
    // SAFETY: C passes a string that ends with zero.
    unsafe { CStr::from_ptr(name) }.to_str().ok()
}

#[unsafe(no_mangle)]
pub extern "C" fn open(name: *const c_char, flags: c_int, _mode: c_int) -> c_int {
    let Some(name) = path(name) else {
        return fail(code::EINVAL);
    };
    if name.len() > PATH {
        return fail(code::EINVAL);
    }
    let Some(fd) = (3..MOST).find(|fd| files()[*fd].is_none()) else {
        return fail(-24);
    };
    let stat = fs::stat(name);
    if stat.as_ref().is_ok_and(|s| s.is_dir) || flags & O_DIRECTORY != 0 {
        return fail(-21);
    }
    let content = if flags & O_ACCMODE == O_RDONLY {
        match fs::read(name) {
            Ok(data) => Content::Read(data),
            Err(error) => return fail(error),
        }
    } else {
        if stat.is_err() && flags & O_CREAT == 0 {
            return fail(code::ENOENT);
        }
        let mut written = Content::Write(null_mut(), 0);
        if stat.is_ok() && flags & O_TRUNC == 0 {
            let Ok(old) = fs::read(name) else {
                return fail(code::EIO);
            };
            if put(&mut written, 0, &old).is_none() {
                return fail(code::ENOMEM);
            }
        }
        written
    };
    let mut file = File {
        path: [0; PATH],
        path_len: name.len(),
        content,
        place: 0,
    };
    file.path[..name.len()].copy_from_slice(name.as_bytes());
    if flags & O_APPEND != 0
        && let Content::Write(_, len) = file.content
    {
        file.place = len;
    }
    files()[fd] = Some(file);
    fd as c_int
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

#[unsafe(no_mangle)]
pub extern "C" fn write(fd: c_int, data: *const c_void, count: usize) -> isize {
    if data.is_null() && count > 0 {
        return fail(code::EINVAL) as isize;
    }
    // SAFETY: the caller passes `count` readable bytes.
    let data = unsafe { slice::from_raw_parts(data.cast::<u8>(), count) };
    if matches!(fd, 1 | 2) {
        to_screen(data);
        return count as isize;
    }
    let file = usize::try_from(fd)
        .ok()
        .and_then(|fd| files().get_mut(fd)?.as_mut());
    let Some(file) = file else {
        return fail(-9) as isize;
    };
    if put(&mut file.content, file.place, data).is_none() {
        return fail(-9) as isize;
    }
    file.place += count;
    count as isize
}

#[unsafe(no_mangle)]
pub extern "C" fn read(fd: c_int, out: *mut c_void, count: usize) -> isize {
    if out.is_null() && count > 0 {
        return fail(code::EINVAL) as isize;
    }
    // SAFETY: the caller passes room for `count` bytes.
    let out = unsafe { slice::from_raw_parts_mut(out.cast::<u8>(), count) };
    if fd == 0 {
        // A line at most, as a terminal gives it.
        flush_out();
        let mut len = 0;
        while len < count {
            let Ok(byte) = libdelta::read_char() else {
                break;
            };
            let byte = if byte == b'\r' { b'\n' } else { byte };
            out[len] = byte;
            len += 1;
            if byte == b'\n' {
                break;
            }
        }
        return len as isize;
    }
    let file = usize::try_from(fd)
        .ok()
        .and_then(|fd| files().get_mut(fd)?.as_mut());
    let Some(file) = file else {
        return fail(-9) as isize;
    };
    let data: &[u8] = match &file.content {
        Content::Read(data) => data,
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

#[unsafe(no_mangle)]
pub extern "C" fn lseek(fd: c_int, offset: i64, whence: c_int) -> i64 {
    let file = usize::try_from(fd)
        .ok()
        .and_then(|fd| files().get_mut(fd)?.as_mut());
    let Some(file) = file else {
        return fail(-29).into();
    };
    let size = match &file.content {
        Content::Read(data) => data.len(),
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

#[unsafe(no_mangle)]
pub extern "C" fn close(fd: c_int) -> c_int {
    if (0..3).contains(&fd) {
        return 0;
    }
    let file = usize::try_from(fd)
        .ok()
        .and_then(|fd| files().get_mut(fd)?.take());
    let Some(file) = file else {
        return fail(-9);
    };
    let Content::Write(bytes, len) = file.content else {
        return 0;
    };
    let path = core::str::from_utf8(&file.path[..file.path_len]).unwrap_or("");
    let data = if bytes.is_null() {
        &[][..]
    } else {
        // SAFETY: the first `len` bytes are written.
        unsafe { slice::from_raw_parts(bytes, len) }
    };
    let result = fs::write(path, data);
    free(bytes.cast());
    match result {
        Ok(()) => 0,
        Err(error) => fail(error),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn unlink(name: *const c_char) -> c_int {
    match path(name).map(fs::remove) {
        Some(Ok(())) => 0,
        Some(Err(error)) => fail(error),
        None => fail(code::EINVAL),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn mkdir(name: *const c_char, _mode: c_int) -> c_int {
    match path(name).map(fs::make_dir) {
        Some(Ok(())) => 0,
        Some(Err(error)) => fail(error),
        None => fail(code::EINVAL),
    }
}

/// Whether the program talks to a terminal: only the first three do.
#[unsafe(no_mangle)]
pub extern "C" fn isatty(fd: c_int) -> c_int {
    (0..3).contains(&fd).into()
}
