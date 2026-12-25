//! The Linux layer is C, because it talks to `libdelta-posix` and to C structures of Linux.
#![no_std]
#![no_main]

extern crate libdelta_posix;

/// The name server of the network as `a.b.c.d` from the lowest byte on, or 0.
#[unsafe(no_mangle)]
extern "C" fn linux_name_server() -> u32 {
    libdelta::net::status().map_or(0, |status| u32::from_le_bytes(status.dns))
}

/// Writes the name of the account that runs the program to `out` and returns its length, 0 if it is
/// not known.
///
/// # Safety
/// `out` has room for `size` bytes.
#[unsafe(no_mangle)]
unsafe extern "C" fn linux_user_name(out: *mut u8, size: usize) -> usize {
    let Some(session) = libdelta::fs::session() else {
        return 0;
    };
    let name = session.name().as_bytes();
    let len = name.len().min(size);
    // SAFETY: the caller has room for `size` bytes, and `len` is not more.
    unsafe { core::ptr::copy_nonoverlapping(name.as_ptr(), out, len) };
    len
}
