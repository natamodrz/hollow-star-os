//! Firmware blob loader for Ring-3 hardware drivers (`/system/firmware/<vendor>/<name>`).
//!
//! Licensed under LGPL-2.1-or-later as part of `libdelta`.

use delta_abi::errno;

use crate::{Result, Shm, fs};

/// Root directory for hardware firmware blobs.
pub const FIRMWARE_DIR: &str = "/system/firmware";

/// Loads `/system/firmware/<vendor>/<name>` into shared memory.
///
/// Rejects empty components, path separators inside `vendor`, leading slashes, and `..`
/// traversal components (`EINVAL`).
pub fn load(vendor: &str, name: &str) -> Result<Shm> {
    if !valid_component(vendor) || !valid_relpath(name) {
        return Err(errno::EINVAL);
    }
    let mut buf = [0u8; 256];
    let path = build_path(&mut buf, vendor, name).ok_or(errno::EINVAL)?;
    fs::read(path)
}

fn valid_component(s: &str) -> bool {
    !s.is_empty()
        && s != "."
        && s != ".."
        && !s.contains('/')
        && !s.contains('\\')
        && !s.contains('\0')
}

fn valid_relpath(s: &str) -> bool {
    if s.is_empty()
        || s.starts_with('/')
        || s.ends_with('/')
        || s.contains('\\')
        || s.contains('\0')
    {
        return false;
    }
    s.split('/').all(valid_component)
}

fn build_path<'a>(buf: &'a mut [u8], vendor: &str, name: &str) -> Option<&'a str> {
    let total = FIRMWARE_DIR.len() + 1 + vendor.len() + 1 + name.len();
    if total > buf.len() {
        return None;
    }
    let mut at = 0;
    for part in [FIRMWARE_DIR, "/", vendor, "/", name] {
        buf[at..at + part.len()].copy_from_slice(part.as_bytes());
        at += part.len();
    }
    core::str::from_utf8(&buf[..at]).ok()
}
