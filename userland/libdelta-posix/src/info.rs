//! `stat`, folders and the current folder.

use core::ffi::{c_char, c_int, c_long};
use core::ptr::null_mut;

use libdelta::delta_abi::{
    WATCH_ACCESS, WATCH_CLOSE_READ, WATCH_IS_DIR, WATCH_OPENED, errno as code,
};
use libdelta::{Shm, fs};

use crate::files::{self, Fd};
use crate::path::{self, Path};
use crate::{Global, fail};

const S_IFIFO: u32 = 0o010000;
const S_IFSOCK: u32 = 0o140000;
const S_IFCHR: u32 = 0o020000;
const S_IFDIR: u32 = 0o040000;
const S_IFREG: u32 = 0o100000;

#[repr(C)]
pub struct Timespec {
    pub tv_sec: i64,
    pub tv_nsec: c_long,
}

/// As `struct stat` in `include/sys/stat.h`.
#[repr(C)]
pub struct Stat {
    st_dev: i64,
    st_ino: i64,
    st_mode: u32,
    st_nlink: u32,
    st_uid: u32,
    st_gid: u32,
    st_rdev: i64,
    st_size: i64,
    st_blksize: i64,
    st_blocks: i64,
    st_atim: Timespec,
    st_mtim: Timespec,
    st_ctim: Timespec,
}

/// Number of a file, from its path: file systems have none here, but programs such as `tar` and `cp`
/// see by it whether two names are the same file.
fn number(path: &str) -> i64 {
    // FNV-1a.
    let hash = path.bytes().fold(0xCBF2_9CE4_8422_2325u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01B3)
    });
    (hash >> 1) as i64 | 1
}

fn fill(out: *mut Stat, mode: u32, size: usize, number: i64, owner: u32) -> c_int {
    if out.is_null() {
        return fail(code::EINVAL);
    }
    let zero = || Timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    let stat = Stat {
        st_dev: 1,
        st_ino: number,
        // Everybody may read and write; only programs in `/proc` have owners yet.
        st_mode: mode | if mode == S_IFDIR { 0o755 } else { 0o644 },
        st_nlink: 1,
        st_uid: owner,
        st_gid: 0,
        st_rdev: 0,
        st_size: size as i64,
        st_blksize: 4096,
        st_blocks: size.div_ceil(512) as i64,
        st_atim: zero(),
        st_mtim: zero(),
        st_ctim: zero(),
    };
    // SAFETY: the caller passes room for one `struct stat`.
    unsafe { out.write(stat) };
    0
}

/// # Safety
/// `name` ends with zero; `out` has room for a `struct stat`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn stat(name: *const c_char, out: *mut Stat) -> c_int {
    let Some(path) = path::from_c(name) else {
        return fail(code::ENOENT);
    };
    if let Some(fd) = files::named_descriptor(path.as_str()) {
        // SAFETY: the same promise.
        return unsafe { fstat(fd, out) };
    }
    if files::device(path.as_str()).is_some() {
        return fill(out, S_IFCHR, 0, number(path.as_str()), 0);
    }
    match fs::stat(path.as_str()) {
        Ok(found) if found.is_dir => fill(out, S_IFDIR, 0, number(path.as_str()), found.owner),
        Ok(found) => fill(out, S_IFREG, found.size, number(path.as_str()), found.owner),
        Err(error) => fail(error),
    }
}

/// # Safety
/// As [`stat`]; there are no links.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lstat(name: *const c_char, out: *mut Stat) -> c_int {
    // SAFETY: the same promise.
    unsafe { stat(name, out) }
}

/// # Safety
/// `out` has room for a `struct stat`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fstat(fd: c_int, out: *mut Stat) -> c_int {
    // Things without a name have the number of their descriptor.
    let other = i64::from(fd) + 2;
    match files::get(fd) {
        Some(Fd::Terminal) => fill(out, S_IFCHR, 0, other, 0),
        // As `stat` gives them: `install` and `cp` look whether a file was replaced meanwhile.
        Some(Fd::Null) => fill(out, S_IFCHR, 0, number("/dev/null"), 0),
        Some(Fd::Zero) => fill(out, S_IFCHR, 0, number("/dev/zero"), 0),
        Some(Fd::Random) => fill(out, S_IFCHR, 0, number("/dev/urandom"), 0),
        Some(Fd::Pipe { .. }) => fill(out, S_IFIFO, 0, other, 0),
        Some(Fd::Socket { .. } | Fd::Pair { .. } | Fd::Local { .. } | Fd::Listener { .. }) => {
            fill(out, S_IFSOCK, 0, other, 0)
        }
        Some(Fd::Counter { .. } | Fd::Epoll(_)) => fill(out, 0, 0, other, 0),
        Some(Fd::File(_) | Fd::Memory { .. }) => {
            let number = files::path_of(fd).map_or(other, |path| number(path.as_str()));
            fill(out, S_IFREG, files::size(fd), number, 0)
        }
        None => fail(files::EBADF),
    }
}

/// 0 if `name` exists. Everything may be read, written and run.
#[unsafe(no_mangle)]
pub extern "C" fn access(name: *const c_char, _mode: c_int) -> c_int {
    let path = path::from_c(name);
    if path.is_some_and(|p| files::device(p.as_str()).is_some()) {
        return 0;
    }
    if let Some(fd) = path.and_then(|p| files::named_descriptor(p.as_str())) {
        return if files::get(fd).is_some() {
            0
        } else {
            fail(code::ENOENT)
        };
    }
    match path.map(|p| fs::stat(p.as_str())) {
        Some(Ok(_)) => 0,
        Some(Err(error)) => fail(error),
        None => fail(code::ENOENT),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn chdir(name: *const c_char) -> c_int {
    let Some(path) = path::from_c(name) else {
        return fail(code::ENOENT);
    };
    match fs::stat(path.as_str()) {
        Ok(found) if found.is_dir => {
            path::set_current(path);
            0
        }
        Ok(_) => fail(-20),
        Err(error) => fail(error),
    }
}

/// With a null `out` the text goes into new memory from `malloc` (as in glibc), of `size` bytes
/// or as many as needed when `size` is 0.
///
/// # Safety
/// `out` is null or has room for `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn getcwd(mut out: *mut c_char, size: usize) -> *mut c_char {
    let current = path::current();
    let bytes = current.bytes_with_zero();
    let size = if out.is_null() && size == 0 {
        bytes.len()
    } else {
        size
    };
    if out.is_null() && size >= bytes.len() {
        out = crate::memory::malloc(size).cast();
        if out.is_null() {
            fail(-12);
            return null_mut();
        }
    }
    if out.is_null() || size < bytes.len() {
        fail(-34);
        return null_mut();
    }
    // SAFETY: `out` has room for `size` bytes (the caller's or just allocated), which is enough.
    unsafe { out.copy_from(bytes.as_ptr().cast(), bytes.len()) };
    out
}

/// As `struct dirent` in `include/dirent.h`.
#[repr(C)]
pub struct Dirent {
    d_ino: u64,
    d_type: u8,
    d_name: [u8; 256],
}

struct Dir {
    list: Shm,
    place: usize,
    entry: Dirent,
}

const DIRS: usize = 8;
static OPEN: Global<[Option<Dir>; DIRS]> = Global::new([const { None }; DIRS]);

fn dirs() -> &'static mut [Option<Dir>; DIRS] {
    // SAFETY: one thread; no caller keeps the reference across another call.
    unsafe { OPEN.get() }
}

/// `DIR *` is the number of the folder, plus one.
#[unsafe(no_mangle)]
pub extern "C" fn opendir(name: *const c_char) -> *mut core::ffi::c_void {
    let Some(path) = path::from_c(name) else {
        fail(code::ENOENT);
        return null_mut();
    };
    let Some(slot) = dirs().iter().position(Option::is_none) else {
        fail(-24);
        return null_mut();
    };
    fs::take_watched();
    match fs::list(path.as_str()) {
        Ok(list) => {
            // All of it was read, and the server has nothing open.
            if fs::take_watched() {
                let all = WATCH_OPENED | WATCH_ACCESS | WATCH_CLOSE_READ | WATCH_IS_DIR;
                fs::happened(path.as_str(), all);
            }
            dirs()[slot] = Some(Dir {
                list,
                place: 0,
                entry: Dirent {
                    d_ino: 0,
                    d_type: 0,
                    d_name: [0; 256],
                },
            });
            (slot + 1) as *mut _
        }
        Err(error) => {
            fail(if fs::stat(path.as_str()).is_ok() {
                -20
            } else {
                error
            });
            null_mut()
        }
    }
}

fn dir(handle: *mut core::ffi::c_void) -> Option<&'static mut Dir> {
    dirs().get_mut((handle as usize).checked_sub(1)?)?.as_mut()
}

/// The next name: lines are `[DIR]  name/` or `[FILE] name (size)`.
#[unsafe(no_mangle)]
pub extern "C" fn readdir(handle: *mut core::ffi::c_void) -> *mut Dirent {
    let Some(dir) = dir(handle) else {
        fail(files::EBADF);
        return null_mut();
    };
    let text = core::str::from_utf8(&dir.list).unwrap_or("");
    let text = text.trim_end_matches('\0');
    let Some(line) = text.get(dir.place..).and_then(|rest| rest.lines().next()) else {
        return null_mut();
    };
    dir.place += line.len() + 1;
    let Some((tag, name)) = line.split_once(']') else {
        return null_mut();
    };
    let name = name.trim_start();
    let (name, kind) = match tag {
        "[DIR" => (name.trim_end_matches('/'), 4),
        _ => (name.rsplit_once(" (").map_or(name, |n| n.0), 8),
    };
    let len = name.len().min(255);
    dir.entry.d_ino += 1;
    dir.entry.d_type = kind;
    dir.entry.d_name = [0; 256];
    dir.entry.d_name[..len].copy_from_slice(&name.as_bytes()[..len]);
    &raw mut dir.entry
}

#[unsafe(no_mangle)]
pub extern "C" fn closedir(handle: *mut core::ffi::c_void) -> c_int {
    match (handle as usize).checked_sub(1).filter(|i| *i < DIRS) {
        Some(slot) if dirs()[slot].take().is_some() => 0,
        _ => fail(files::EBADF),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rewinddir(handle: *mut core::ffi::c_void) {
    if let Some(dir) = dir(handle) {
        dir.place = 0;
    }
}

/// The path of the current folder, for `PWD` of new programs.
pub fn current() -> Path {
    path::current()
}

/// Size and free space in bytes of the file system that holds `name` (for `statfs`, `statvfs`).
/// Returns 0, or -1 with `errno`.
///
/// # Safety
/// `name` is a NUL-terminated C string; `total` and `free` are writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __delta_space(
    name: *const c_char,
    total: *mut u64,
    free: *mut u64,
) -> c_int {
    let Some(path) = path::from_c(name) else {
        return fail(code::ENOENT);
    };
    let wanted = path.as_str();
    let mut best: Option<(usize, u64, u64)> = None;
    let within = |mount: &str| {
        wanted == mount
            || mount == "/"
            || (wanted.starts_with(mount) && wanted.as_bytes().get(mount.len()) == Some(&b'/'))
    };
    let _ = fs::partitions(|part| {
        if within(part.path) && best.is_none_or(|(len, _, _)| part.path.len() > len) {
            best = Some((part.path.len(), part.total_bytes, part.free_bytes));
        }
    });
    let (_, all, left) = best.unwrap_or((0, 0, 0));
    // SAFETY: the caller passes writable `u64` values.
    unsafe {
        total.write(all);
        free.write(left);
    }
    0
}

/// Number of processors (`sysconf(_SC_NPROCESSORS_ONLN)`, `std::thread::hardware_concurrency`).
#[unsafe(no_mangle)]
pub extern "C" fn __delta_cpu_count() -> c_long {
    libdelta::cpu_times().map_or(1, |(_, count)| count.max(1) as c_long)
}

/// Memory of the computer in pages (`sysconf(_SC_PHYS_PAGES)`).
#[unsafe(no_mangle)]
pub extern "C" fn __delta_memory_pages() -> c_long {
    libdelta::sys_caps().map_or(-1, |caps| (caps.ram_total_bytes / 4096) as c_long)
}
