//! Keeps the last messages of the kernel, so that programs can save them (the automatic tests
//! write them to the USB stick on computers without a serial port).

use delta_abi::errno;
use hal_core::SerialConsole;

use crate::proc::{Current, user};
use crate::sync::IrqSpinLock;

const SIZE: usize = 16 * 1024;

struct Ring {
    bytes: [u8; SIZE],
    /// All bytes ever written; the newest is at `(written - 1) % SIZE`.
    written: usize,
}

static LOG: IrqSpinLock<Ring> = IrqSpinLock::new(Ring {
    bytes: [0; SIZE],
    written: 0,
});

/// Writes to a console and keeps a copy.
pub struct Tee<'a>(pub &'a mut dyn SerialConsole);

impl SerialConsole for Tee<'_> {
    fn write_byte(&mut self, byte: u8) {
        self.0.write_byte(byte);
        let mut log = LOG.lock();
        let at = log.written % SIZE;
        log.bytes[at] = byte;
        log.written += 1;
    }
}

/// Copies a part of the kept messages, oldest first, to a program.
pub fn read(me: Current, to: usize, len: usize, offset: usize) -> Result<usize, isize> {
    let mut part = [0; 256];
    let count = {
        let log = LOG.lock();
        let kept = log.written.min(SIZE);
        let first = log.written - kept;
        if offset > kept {
            return Err(errno::EINVAL);
        }
        let count = (kept - offset).min(len).min(part.len());
        for (i, byte) in part[..count].iter_mut().enumerate() {
            *byte = log.bytes[(first + offset + i) % SIZE];
        }
        count
    };
    user::write(me.space, to, &part[..count])?;
    Ok(count)
}

/// Gives the last `lines` lines to `show`, byte by byte. For the panic handler.
pub fn last_lines(lines: usize, mut show: impl FnMut(u8)) {
    let Some(log) = LOG.try_lock() else {
        return;
    };
    let first = log.written - log.written.min(SIZE);
    let byte = |at: usize| log.bytes[at % SIZE];
    let mut start = log.written;
    let mut left = lines;
    while start > first {
        if byte(start - 1) == b'\n' && start < log.written {
            left -= 1;
            if left == 0 {
                break;
            }
        }
        start -= 1;
    }
    (start..log.written).for_each(|at| show(byte(at)));
}
