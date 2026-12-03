//! I/O ports of a driver's device.

use core::arch::asm;

/// Ports from this number on. The kernel stops programs that use ports of other devices.
#[derive(Clone, Copy)]
pub struct Ports(pub u16);

macro_rules! access {
    ($read:ident, $write:ident, $type:ty, $register:tt) => {
        pub fn $read(self, offset: u16) -> $type {
            let value;
            // SAFETY: reading a port cannot affect memory.
            unsafe {
                asm!(concat!("in ", $register, ", dx"), in("dx") self.0 + offset,
                    out($register) value, options(nostack));
            }
            value
        }

        /// Drivers give their devices only addresses of DMA pages.
        pub fn $write(self, offset: u16, value: $type) {
            // SAFETY: the device uses no other memory than its DMA pages.
            unsafe {
                asm!(concat!("out dx, ", $register), in("dx") self.0 + offset,
                    in($register) value, options(nostack));
            }
        }
    };
}

impl Ports {
    access!(read_8, write_8, u8, "al");
    access!(read_16, write_16, u16, "ax");
    access!(read_32, write_32, u32, "eax");
}
