//! Text about the hardware, which programs can read. Every line starts with what it describes:
//!
//! ```text
//! boot autotest
//! cpu Intel(R) Atom(TM) CPU N270 @ 1.60GHz
//! screen 1024x600 32
//! acpi 1 PTLTD APIC HPET MCFG
//! pci 030000 8086:27ae
//! ```

use core::fmt;

use delta_abi::errno;
use hal_core::{Board, DeviceKind};

use crate::proc::{Current, user};
use crate::sync::IrqSpinLock;

static TEXT: IrqSpinLock<Text> = IrqSpinLock::new(Text {
    bytes: [0; 4096],
    len: 0,
});

struct Text {
    bytes: [u8; 4096],
    len: usize,
}

struct Writer;

impl fmt::Write for Writer {
    fn write_str(&mut self, part: &str) -> fmt::Result {
        let mut text = TEXT.lock();
        let (start, end) = (text.len, text.len + part.len());
        let room = text.bytes.get_mut(start..end).ok_or(fmt::Error)?;
        room.copy_from_slice(part.as_bytes());
        text.len = end;
        Ok(())
    }
}

/// Collects the text while the kernel starts. What does not fit is left out.
pub fn describe(board: &impl Board, screen: Option<DeviceKind>, options: &str) -> fmt::Result {
    use fmt::Write;
    // Options from the boot menu, such as `autotest`.
    if !options.trim().is_empty() {
        writeln!(Writer, "boot {}", options.trim())?;
    }
    writeln!(Writer, "cpu {}", board.info().cpu_brand_str())?;
    if let Some(DeviceKind::Screen(screen)) = screen {
        let (width, height, bits) = (screen.width, screen.height, screen.bpp);
        writeln!(Writer, "screen {width}x{height} {bits}")?;
    }
    board.describe(&mut Writer)
}

/// Copies a part of the text to a program.
pub fn read(me: Current, to: usize, len: usize, offset: usize) -> Result<usize, isize> {
    let mut part = [0; 256];
    let count = {
        let text = TEXT.lock();
        let rest = text.bytes[..text.len].get(offset..).ok_or(errno::EINVAL)?;
        let count = rest.len().min(len).min(part.len());
        part[..count].copy_from_slice(&rest[..count]);
        count
    };
    user::write(me.space, to, &part[..count])?;
    Ok(count)
}
