//! A small C library, so that programs written in C run as `.hsapp`. The parts that talk to the
//! system are here; text, numbers, `printf`, the environment and `posix_spawn` are C in `src/c`,
//! which `build_support::compile_c` compiles together with the program.
//!
//! `delta_main` reads the arguments and the environment that the kernel put at
//! [`START_INFO`], takes the descriptors in `DELTA_FDS` and the folder in `PWD`, and calls the
//! program's `main(argc, argv, envp)`.

#![no_std]

mod audio;
mod events;
mod files;
mod gpu;
mod info;
mod large;
mod local;
mod memory;
mod notify;
mod path;
mod pipe;
mod process;
mod pthread;
mod random;
mod semaphores;
mod signal;
mod socket;
mod sysv;
mod terminal;
mod window;

use core::ffi::{c_char, c_int};
use core::ptr::null_mut;

use libdelta::delta_abi::START_INFO;

pub use files::flush_all;

/// The environment, for `getenv` and the others in `src/c/environ.c`.
#[unsafe(no_mangle)]
pub static mut environ: *mut *mut c_char = null_mut();

unsafe extern "C" {
    fn main(argc: c_int, argv: *mut *mut c_char, envp: *mut *mut c_char) -> c_int;
}

/// The user the program works for, as the kernel keeps it: `0` is the system, accounts that
/// logged in get numbers from 1000 on.
#[cfg(target_os = "none")]
#[unsafe(no_mangle)]
pub extern "C" fn getuid() -> u32 {
    libdelta::process_user(0).unwrap_or(0)
}

#[cfg(target_os = "none")]
#[unsafe(no_mangle)]
pub extern "C" fn geteuid() -> u32 {
    getuid()
}

/// `argv[0]` of the program, for [`delta_program_path`].
static PROGRAM: Global<*const c_char> = Global::new(NAME.as_ptr().cast());

/// The path the program was started with (`argv[0]`), such as
/// `/system/apps/Name.hsapp/exec` or `/system/apps/Name.hsapp`. Never null.
#[unsafe(no_mangle)]
pub extern "C" fn delta_program_path() -> *const c_char {
    // SAFETY: written once in `delta_main` before `main` runs.
    unsafe { *PROGRAM.get() }
}

/// Name of programs started without arguments.
static NAME: [u8; 8] = *b"program\0";

/// What the kernel put at [`START_INFO`]: arguments, a zero, variables, a zero.
#[cfg(target_os = "none")]
fn start_info() -> &'static [u8] {
    // SAFETY: the kernel maps this read-only page in every program.
    let page = unsafe { core::slice::from_raw_parts(START_INFO as *const u8, 4096) };
    let len = u32::from_le_bytes([page[4], page[5], page[6], page[7]]) as usize;
    if &page[..4] != b"ARGS" || len > 4096 - 8 {
        return &[];
    }
    // C programs may change their arguments (POSIX), so they get a writable copy.
    let copy = memory::malloc(len.max(1)).cast::<u8>();
    if copy.is_null() {
        return &page[8..8 + len];
    }
    // SAFETY: `copy` has `len` bytes that nothing else uses and that are never freed.
    unsafe {
        core::ptr::copy_nonoverlapping(page.as_ptr().add(8), copy, len);
        core::slice::from_raw_parts(copy, len)
    }
}

/// The zero-terminated strings in `text` before an empty one, and what follows that.
fn split(text: &'static [u8]) -> (&'static [u8], &'static [u8]) {
    let ends = |place: &usize| text[*place] == 0 && (*place == 0 || text[*place - 1] == 0);
    let end = (0..text.len()).find(ends).unwrap_or(text.len());
    (&text[..end], text.get(end + 1..).unwrap_or(&[]))
}

/// A null-terminated array of the zero-terminated strings in `text`, with empty ones at the places
/// in `empty`, which are in order, and their number.
fn array(text: &'static [u8], empty: &str) -> Option<(*mut *mut c_char, usize)> {
    let mut empty = empty.split(',').map_while(|place| place.parse().ok());
    let count = text.iter().filter(|b| **b == 0).count() + empty.clone().count();
    let list = memory::malloc((count + 1) * size_of::<*mut c_char>()).cast::<*mut c_char>();
    if list.is_null() {
        return None;
    }
    let mut texts = text.split_inclusive(|b| *b == 0);
    let mut next = empty.next();
    for i in 0..count {
        let item = if next == Some(i) {
            next = empty.next();
            c"".as_ptr()
        } else {
            texts
                .next()
                .map_or(c"".as_ptr(), |text| text.as_ptr().cast())
        };
        // SAFETY: `list` has room for `count + 1` pointers.
        unsafe { list.add(i).write(item.cast_mut()) };
    }
    // SAFETY: as above.
    unsafe { list.add(count).write(null_mut()) };
    Some((list, count))
}

/// The value of the variable that starts with `key`, which ends with `=`.
fn variable(variables: &'static [u8], key: &str) -> Option<&'static str> {
    let mut all = variables.split(|b| *b == 0);
    let value = all.find_map(|text| text.strip_prefix(key.as_bytes()))?;
    core::str::from_utf8(value).ok()
}

#[cfg(target_os = "none")]
#[unsafe(no_mangle)]
fn delta_main() -> usize {
    let (mut arguments, mut variables) = split(start_info());
    // Long ones are in shared memory.
    let more = variable(variables, process::MORE).and_then(|id| id.parse().ok());
    if let Some(all) = more.and_then(memory::taken) {
        (arguments, variables) = split(all);
    }
    let (variables, _) = split(variables);
    let empty = variable(variables, process::EMPTY).unwrap_or("");
    let (mut argv, mut argc) = array(arguments, empty).unwrap_or((null_mut(), 0));
    let mut name = [NAME.as_ptr().cast_mut().cast::<c_char>(), null_mut()];
    if argc == 0 {
        (argv, argc) = (name.as_mut_ptr(), 1);
    }
    // SAFETY: set once, before the program runs; `argv[0]` lives until the program ends.
    unsafe { *PROGRAM.get() = *argv };
    let (envp, _) = array(variables, "").unwrap_or((null_mut(), 0));
    // SAFETY: set once, before the program runs.
    unsafe { environ = envp };
    // Where programs look for the Wayland server and for X11.
    for (name, value) in [
        (c"XDG_RUNTIME_DIR", c"/run/user"),
        (c"WAYLAND_DISPLAY", c"wayland-0"),
        (c"DISPLAY", c":0"),
    ] {
        // SAFETY: both are C strings; this program has one thread now.
        unsafe { setenv(name.as_ptr(), value.as_ptr(), 0) };
    }
    if let Some(fds) = variable(variables, "DELTA_FDS=") {
        files::take_inherited(fds);
    }
    if let Some(folder) = variable(variables, "PWD=").and_then(|p| path::Path::ROOT.join(p)) {
        path::set_current(folder);
    }
    // SAFETY: runs static constructors from `.init_array` before `main`.
    unsafe { __delta_run_init_array() };
    // SAFETY: C programs define `main`; the arrays end with null and live until it returns.
    let code = unsafe { main(argc as c_int, argv, envp) };
    finish(code)
}

unsafe extern "C" {
    /// `src/c/environ.c`.
    fn setenv(name: *const c_char, value: *const c_char, replace: c_int) -> c_int;
    /// `src/c/cxxabi.c`: runs static constructors in `.init_array`.
    fn __delta_run_init_array();
    /// `src/c/cxxabi.c`: runs C++ static destructors registered via `__cxa_atexit`.
    fn __cxa_finalize(dso: *mut core::ffi::c_void);
    /// `src/c/unix.c`: runs what `atexit` registered.
    fn __delta_run_atexit();
    /// `src/c/stdio.c`: writes what waits in the buffers of all files.
    fn __delta_end_streams();
}

fn finish(code: c_int) -> usize {
    // SAFETY: runs registered C++ static destructors and `atexit` handlers before exit, and then
    // what they have written goes out.
    unsafe {
        __cxa_finalize(null_mut());
        __delta_run_atexit();
        __delta_end_streams();
    }
    files::flush_all();
    files::close_pipes();
    code as u8 as usize
}

/// `exit`: writes what is waiting and ends the program.
#[unsafe(no_mangle)]
pub extern "C" fn exit(code: c_int) -> ! {
    libdelta::exit(finish(code))
}

#[unsafe(no_mangle)]
pub extern "C" fn _exit(code: c_int) -> ! {
    // `write` keeps the end of a line for the console, which is not a buffer of the program.
    files::flush_out();
    files::close_files();
    files::close_pipes();
    libdelta::exit(code as u8 as usize)
}

#[unsafe(no_mangle)]
pub extern "C" fn abort() -> ! {
    files::flush_out();
    files::close_files();
    files::close_pipes();
    libdelta::exit(134)
}

#[unsafe(no_mangle)]
pub extern "C" fn getpid() -> c_int {
    libdelta::getpid() as c_int
}

/// The program that started this one, or 1 when that has ended.
#[unsafe(no_mangle)]
pub extern "C" fn getppid() -> c_int {
    let mut list = [libdelta::delta_abi::ProcessInfo::default(); 64];
    let count = libdelta::processes(&mut list).unwrap_or(0);
    let me = libdelta::getpid();
    let mine = list[..count].iter().find(|p| p.pid as usize == me);
    mine.map_or(1, |p| (p.parent as c_int).max(1))
}

/// Error of the last call that failed.
#[unsafe(no_mangle)]
pub static mut errno: c_int = 0;

/// Memory of the program that its single thread changes.
struct Global<T>(core::cell::UnsafeCell<T>);

// SAFETY: programs in C have one thread, so nothing is shared.
unsafe impl<T> Sync for Global<T> {}

impl<T> Global<T> {
    const fn new(value: T) -> Self {
        Self(core::cell::UnsafeCell::new(value))
    }

    /// # Safety
    /// No other reference to the value may be alive.
    #[allow(clippy::mut_from_ref)]
    unsafe fn get(&self) -> &mut T {
        // SAFETY: the caller promises that this is the only reference.
        unsafe { &mut *self.0.get() }
    }
}

fn fail(code: isize) -> c_int {
    // SAFETY: programs have one thread.
    unsafe { errno = (-code) as c_int };
    -1
}
