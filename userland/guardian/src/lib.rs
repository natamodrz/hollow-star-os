#![cfg_attr(not(test), no_std)]

//! What Guardian decides, without the parts that need the system, so that it can be tested on any
//! computer. `server` is the process behind `svc.guardian`, and `sudo` the command that asks it.
//!
//! Guardian never gives rights to a program that asks. It reads the command and the program into
//! its own memory, shows them, and after the answer it starts exactly those itself. There is nothing
//! that could be changed, repeated or passed on.

pub mod access;
pub mod command;
pub mod files;
pub mod firewall;
pub mod limits;
pub mod method;
pub mod signed;

use core::fmt;

/// Text with a limit. Too much is an error: half a path or half an argument would mean something
/// else.
pub struct Buffer<const N: usize> {
    bytes: [u8; N],
    len: usize,
}

impl<const N: usize> Default for Buffer<N> {
    fn default() -> Self {
        Self {
            bytes: [0; N],
            len: 0,
        }
    }
}

impl<const N: usize> fmt::Write for Buffer<N> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let end = self.len + text.len();
        let place = self.bytes.get_mut(self.len..end).ok_or(fmt::Error)?;
        place.copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}

impl<const N: usize> Buffer<N> {
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }

    pub fn as_str(&self) -> &str {
        core::str::from_utf8(self.as_bytes()).unwrap_or("")
    }
}
