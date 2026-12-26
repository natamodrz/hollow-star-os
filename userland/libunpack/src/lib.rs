#![no_std]
#![forbid(unsafe_code)]

//! Unpacks archives of files: tar, alone or packed with gzip or xz.
//!
//! Everything is read in one pass and in small parts, so an archive may be larger than the memory.
//! Written from the public descriptions of the formats (RFC 1951 and 1952, "The .xz File Format",
//! the LZMA specification, POSIX ustar and pax).

#[cfg(test)]
extern crate std;

mod gzip;
mod input;
mod lzma;
pub mod tar;
#[cfg(test)]
mod tests;
mod window;
mod xz;

use core::ops::DerefMut;

use gzip::Gzip;
use input::Input;
use window::Window;
use xz::Xz;

/// Where the packed bytes come from.
pub trait Source {
    /// Fills the beginning of `out` with the next bytes and returns how many, 0 at the end. An error
    /// is a number of the system.
    fn read(&mut self, out: &mut [u8]) -> core::result::Result<usize, isize>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Something in the file is not as it should be, or it ends too soon.
    Damaged,
    /// Another format, or a rare variant of a known one.
    Unknown,
    /// There is not enough memory for the format.
    Memory,
    /// The error of the [`Source`].
    Source(isize),
}

pub type Result<T> = core::result::Result<T, Error>;

enum Format {
    Plain,
    Gzip,
    Xz,
}

/// The unpacked bytes of a file.
pub struct Reader<S, M> {
    input: Input<S>,
    format: Format,
    window: Window<M>,
    gzip: Gzip,
    xz: Xz,
}

impl<S: Source, M: DerefMut<Target = [u8]>> Reader<S, M> {
    /// Looks at the beginning of the file. `memory` gives so many bytes, for what was unpacked last.
    pub fn new(source: S, memory: impl FnOnce(usize) -> Option<M>) -> Result<Self> {
        let mut input = Input::new(source);
        let mut xz = Xz::new();
        let (format, history) = match input.start(6)? {
            [0x1F, 0x8B, ..] => (Format::Gzip, gzip::HISTORY),
            [0xFD, b'7', b'z', b'X', b'Z', 0] => (Format::Xz, xz.start(&mut input)?),
            // zstd, bzip2, and lz4.
            [0x28, 0xB5, 0x2F, 0xFD, ..] | [b'B', b'Z', b'h', ..] | [4, 0x22, 0x4D, 0x18, ..] => {
                return Err(Error::Unknown);
            }
            _ => (Format::Plain, 0),
        };
        let memory = memory(window::size(history)).ok_or(Error::Memory)?;
        Ok(Self {
            input,
            format,
            window: Window::new(memory, history),
            gzip: Gzip::new(),
            xz,
        })
    }

    /// Fills the beginning of `out` and returns how many bytes there are, 0 at the end.
    pub fn read(&mut self, out: &mut [u8]) -> Result<usize> {
        if self.window.waiting() == 0 && !out.is_empty() {
            match self.format {
                Format::Plain => return self.input.read(out),
                Format::Gzip => self.gzip.fill(&mut self.input, &mut self.window)?,
                Format::Xz => self.xz.fill(&mut self.input, &mut self.window)?,
            }
        }
        Ok(self.window.take(out))
    }

    /// Fills all of `out`.
    pub fn read_all(&mut self, mut out: &mut [u8]) -> Result<()> {
        while !out.is_empty() {
            match self.read(out)? {
                0 => return Err(Error::Damaged),
                len => out = &mut out[len..],
            }
        }
        Ok(())
    }

    /// Packed bytes that were read so far.
    pub fn place(&self) -> u64 {
        self.input.place()
    }
}
