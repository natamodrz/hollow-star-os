//! Graphics mode of the emulated adapter in QEMU and Bochs, for boots without GRUB.

use hal_core::FramebufferInfo;

use crate::pci;
use crate::port::outw;

const INDEX: u16 = 0x1CE;
const DATA: u16 = 0x1CF;

const X_RESOLUTION: u16 = 1;
const Y_RESOLUTION: u16 = 2;
const BITS_PER_PIXEL: u16 = 3;
const ENABLE: u16 = 4;
const ENABLE_WITH_LINEAR_MEMORY: u16 = 0x41;

/// Size of a typical netbook screen.
const WIDTH: u16 = 1024;
const HEIGHT: u16 = 600;

pub fn set_mode() -> Option<FramebufferInfo> {
    let addr = pci::bochs_screen()?;
    let settings = [
        (ENABLE, 0),
        (X_RESOLUTION, WIDTH),
        (Y_RESOLUTION, HEIGHT),
        (BITS_PER_PIXEL, 32),
        (ENABLE, ENABLE_WITH_LINEAR_MEMORY),
    ];
    for (index, value) in settings {
        // SAFETY: `bochs_screen` found the adapter that owns these ports.
        unsafe {
            outw(INDEX, index);
            outw(DATA, value);
        }
    }
    Some(FramebufferInfo {
        addr,
        pitch: u32::from(WIDTH) * 4,
        width: WIDTH.into(),
        height: HEIGHT.into(),
        bpp: 32,
        colors: [(16, 8), (8, 8), (0, 8)],
    })
}
