//! Serial / text console traits and `core::fmt::Write` wrapper.

use core::fmt;

/// Character output/input interface implemented by board console drivers.
pub trait SerialConsole {
    fn write_byte(&mut self, byte: u8);

    fn write_str_raw(&mut self, s: &str) {
        for &b in s.as_bytes() {
            self.write_byte(b);
        }
    }

    fn read_byte(&mut self) -> Option<u8> {
        None
    }

    fn writer(&mut self) -> ConsoleWriter<'_, Self>
    where
        Self: Sized,
    {
        ConsoleWriter { inner: self }
    }
}

/// Adapter implementing `core::fmt::Write` over any [`SerialConsole`].
pub struct ConsoleWriter<'a, C: SerialConsole> {
    inner: &'a mut C,
}

impl<C: SerialConsole> fmt::Write for ConsoleWriter<'_, C> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.inner.write_str_raw(s);
        Ok(())
    }
}
