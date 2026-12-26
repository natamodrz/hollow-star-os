//! The current folder, and paths relative to it.

use core::ffi::{CStr, c_char};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use crate::Global;

pub const MOST: usize = 256;

/// A whole path, without `.` and `..`.
#[derive(Clone, Copy)]
pub struct Path {
    bytes: [u8; MOST],
    len: usize,
}

impl Path {
    pub const ROOT: Self = Self {
        bytes: {
            let mut bytes = [0; MOST];
            bytes[0] = b'/';
            bytes
        },
        len: 1,
    };

    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap_or("/")
    }

    /// With a zero after it, for C.
    pub fn bytes_with_zero(&self) -> &[u8] {
        &self.bytes[..=self.len.min(MOST - 1)]
    }

    fn push(&mut self, part: &str) -> Option<()> {
        match part {
            "" | "." => {}
            ".." => {
                let parent = self.as_str().rfind('/').unwrap_or(0);
                self.len = parent.max(1);
                self.bytes[self.len..].fill(0);
            }
            _ => {
                let slash = usize::from(self.len > 1);
                let end = self.len + slash + part.len();
                if end >= MOST {
                    return None;
                }
                if slash == 1 {
                    self.bytes[self.len] = b'/';
                }
                self.bytes[self.len + slash..end].copy_from_slice(part.as_bytes());
                self.len = end;
            }
        }
        Some(())
    }

    /// `path` from here, or from the root if it starts with `/`.
    pub fn join(&self, path: &str) -> Option<Self> {
        let mut result = if path.starts_with('/') {
            Self::ROOT
        } else {
            *self
        };
        for part in path.split('/') {
            result.push(part)?;
        }
        Some(result)
    }
}

static CURRENT: Global<Path> = Global::new(Path::ROOT);

pub fn current() -> Path {
    // SAFETY: one thread; the value is copied out.
    unsafe { *CURRENT.get() }
}

pub fn set_current(path: Path) {
    // SAFETY: one thread; nothing else holds a reference.
    unsafe { *CURRENT.get() = path };
}

/// A path from C, made whole.
pub fn from_c(name: *const c_char) -> Option<Path> {
    if name.is_null() {
        return None;
    }
    // SAFETY: C passes a string that ends with zero.
    let text = unsafe { CStr::from_ptr(name) }.to_str().ok()?;
    if text.is_empty() {
        return None;
    }
    let path = current().join(text)?;
    // Programs from Linux start the shell with this name.
    if matches!(path.as_str(), "/bin/sh" | "/bin/bash") {
        return Path::ROOT.join("/system/bin/bash");
    }
    match path.as_str().strip_prefix("/tmp") {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => temporary(rest),
        _ => Some(path),
    }
}

/// A new place for a file that was removed while it is open.
pub fn hidden() -> Option<Path> {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let mut name = [b'0'; 24];
    name[..9].copy_from_slice(b"/.removed");
    name[9] = b'-';
    name[17] = b'-';
    let numbers = [
        (10, libdelta::getpid()),
        (18, COUNT.fetch_add(1, Ordering::Relaxed) as usize),
    ];
    for (start, mut number) in numbers {
        let end = if start == 10 { 17 } else { 24 };
        for digit in name[start..end].iter_mut().rev() {
            *digit = b'0' + (number % 10) as u8;
            number /= 10;
        }
    }
    temporary(core::str::from_utf8(&name).ok()?)
}

/// A place below `/tmp`, which every account has for itself in its own folder.
#[cold]
fn temporary(rest: &str) -> Option<Path> {
    const FOLDER: &str = "/user/.tmp";
    static MADE: AtomicBool = AtomicBool::new(false);
    if !MADE.swap(true, Ordering::Relaxed) {
        // It is there already except for the first program of the account.
        let _ = libdelta::fs::make_dir(FOLDER);
    }
    Path::ROOT.join(FOLDER)?.join(rest.trim_start_matches('/'))
}
