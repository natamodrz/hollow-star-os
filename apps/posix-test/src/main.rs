//! The program is `posix-test.c`; `libdelta-posix` starts its `main`.

#![no_std]
#![no_main]

extern crate libdelta_posix;

use libdelta::delta_abi::{errno, kernel_console};

/// Whether the kernel refuses to work as the kernel console for this program. The console `star>`,
/// which starts it in the smoke test, has that right, but must not pass it on.
#[unsafe(no_mangle)]
extern "C" fn console_refused() -> i32 {
    let refused = |what| libdelta::kernel_console(what, 1, 0x80, 0) == Err(errno::EPERM);
    (kernel_console::ALLOW..=kernel_console::CRASH)
        .all(refused)
        .into()
}
