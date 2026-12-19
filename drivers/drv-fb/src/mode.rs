//! Changes the size of the screen on the adapter that QEMU and Bochs emulate.

use core::arch::asm;

use libdelta::delta_abi::{ScreenInfo, errno};
use libdelta::{Result, println};

const WIDTH: u16 = 1;
const HEIGHT: u16 = 2;
const BITS: u16 = 3;
const ENABLE: u16 = 4;
const ON: u16 = 1 | 0x40;

/// Its registers, behind a port for the number and one for the value.
struct Registers(u16);

impl Registers {
    fn write(&self, index: u16, value: u16) {
        for (port, value) in [(self.0, index), (self.0 + 1, value)] {
            // SAFETY: the kernel granted these ports. They only change what the screen shows.
            unsafe {
                asm!("out dx, ax", in("dx") port, in("ax") value, options(nomem, nostack));
            }
        }
    }

    fn read(&self, index: u16) -> u16 {
        let value;
        // SAFETY: as above.
        unsafe {
            asm!("out dx, ax", in("dx") self.0, in("ax") index, options(nomem, nostack));
            asm!("in ax, dx", in("dx") self.0 + 1, out("ax") value, options(nomem, nostack));
        }
        value
    }

    fn set(&self, width: u32, height: u32, bits: u32) {
        self.write(ENABLE, 0);
        self.write(WIDTH, width as u16);
        self.write(HEIGHT, height as u16);
        self.write(BITS, bits as u16);
        self.write(ENABLE, ON);
    }
}

/// Changes the size. If that fails, the screen stays as it was.
pub fn set(info: &mut ScreenInfo, width: u32, height: u32) -> Result<()> {
    if info.mode_ports == 0 {
        return Err(errno::ENODEV);
    }
    // The adapter takes widths in steps of 8 pixels.
    let width = width & !7;
    let fits = (640..=4096).contains(&width) && (400..=4096).contains(&height);
    if !fits || (width * height * 4) as usize > info.bytes {
        return Err(errno::EINVAL);
    }
    let registers = Registers(info.mode_ports);
    registers.set(width, height, 32);
    if [WIDTH, HEIGHT].map(|index| u32::from(registers.read(index))) != [width, height] {
        registers.set(info.width, info.height, info.bpp);
        return Err(errno::EINVAL);
    }
    (info.width, info.height, info.pitch, info.bpp) = (width, height, width * 4, 32);
    info.colors = [[16, 8], [8, 8], [0, 8]];
    println!("[fb]     The screen has {width}x{height} pixels now");
    Ok(())
}
