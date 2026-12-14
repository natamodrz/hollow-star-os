//! Entropy (`getrandom`, `arc4random_buf`, and `/dev/urandom` backing, LGPL-2.1-or-later).

use core::ffi::{c_uint, c_void};
use core::slice;

use libdelta::delta_abi::errno as code;

use crate::fail;

/// Fills `dst` with entropy bytes from `libdelta::entropy` (`rdtsc` jitter + `RDRAND`).
pub fn fill_entropy(dst: &mut [u8]) {
    let mut words = [0u64; 8];
    let mut offset = 0usize;
    while offset < dst.len() {
        libdelta::entropy(&mut words);
        for w in words {
            let bytes = w.to_ne_bytes();
            let take = bytes.len().min(dst.len() - offset);
            dst[offset..offset + take].copy_from_slice(&bytes[..take]);
            offset += take;
            if offset >= dst.len() {
                break;
            }
        }
    }
}

/// # Safety
/// `buf` must be writable for `buflen` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn getrandom(buf: *mut c_void, buflen: usize, _flags: c_uint) -> isize {
    if buf.is_null() {
        return fail(code::EINVAL) as isize;
    }
    if buflen == 0 {
        return 0;
    }
    // SAFETY: caller provides `buflen` writable bytes at `buf`.
    let out = unsafe { slice::from_raw_parts_mut(buf.cast::<u8>(), buflen) };
    fill_entropy(out);
    buflen as isize
}

/// # Safety
/// `buf` must be writable for `nbytes` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arc4random_buf(buf: *mut c_void, nbytes: usize) {
    if buf.is_null() || nbytes == 0 {
        return;
    }
    // SAFETY: caller provides `nbytes` writable bytes at `buf`.
    let out = unsafe { slice::from_raw_parts_mut(buf.cast::<u8>(), nbytes) };
    fill_entropy(out);
}
