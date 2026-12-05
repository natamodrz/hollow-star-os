//! A small C library, so that programs written in C run as `.hsapp`. The parts that talk to the
//! system are here; text, numbers and `printf` are C in `src/c`, which [`build_support`] compiles
//! together with the program.
//!
//! The program's `main(argc, argv)` is called from `delta_main`. Output goes to the terminal,
//! files are read whole and written when they are closed.
//!
//! [`build_support`]: ../../build_support.rs

#![no_std]

mod files;
mod memory;

use core::ffi::{c_char, c_int};

pub use files::flush_all;

/// Name of the program, for `argv[0]`.
static NAME: [u8; 8] = *b"program\0";

unsafe extern "C" {
    fn main(argc: c_int, argv: *const *const c_char) -> c_int;
}

#[cfg(target_os = "none")]
#[unsafe(no_mangle)]
fn delta_main() -> usize {
    let name = (&raw const NAME).cast::<c_char>();
    let argv = [name, core::ptr::null()];
    // SAFETY: C programs define `main`; `argv` ends with null and lives until it returns.
    let code = unsafe { main(1, argv.as_ptr()) };
    finish(code)
}

fn finish(code: c_int) -> usize {
    files::flush_all();
    code as u8 as usize
}

/// `exit`: writes what is waiting and ends the program.
#[unsafe(no_mangle)]
pub extern "C" fn exit(code: c_int) -> ! {
    libdelta::exit(finish(code))
}

#[unsafe(no_mangle)]
pub extern "C" fn _exit(code: c_int) -> ! {
    libdelta::exit(code as u8 as usize)
}

#[unsafe(no_mangle)]
pub extern "C" fn abort() -> ! {
    libdelta::exit(134)
}

#[unsafe(no_mangle)]
pub extern "C" fn getpid() -> c_int {
    libdelta::getpid() as c_int
}

/// Seconds since the computer started; there is no clock of the day here yet.
#[unsafe(no_mangle)]
/// # Safety
/// `out` is null or has room for one number.
pub unsafe extern "C" fn time(out: *mut i64) -> i64 {
    let now = (libdelta::uptime_ms() / 1000) as i64;
    if !out.is_null() {
        // SAFETY: the caller passes room for one number or null.
        unsafe { out.write(now) };
    }
    now
}

/// No variables yet.
#[unsafe(no_mangle)]
pub extern "C" fn getenv(_name: *const c_char) -> *mut c_char {
    core::ptr::null_mut()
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
