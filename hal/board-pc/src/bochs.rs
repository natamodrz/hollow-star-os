//! Graphics mode of the emulated adapter in QEMU and Bochs, for boots without GRUB and for screens
//! that change their size.

use core::sync::atomic::{AtomicBool, Ordering};

use hal_core::{FramebufferInfo, PortRange};

use crate::pci;
use crate::port::{inw, outw};

const INDEX: u16 = 0x1CE;
const DATA: u16 = 0x1CF;

const ID: u16 = 0;
const X_RESOLUTION: u16 = 1;
const Y_RESOLUTION: u16 = 2;
const BITS_PER_PIXEL: u16 = 3;
const ENABLE: u16 = 4;
/// Size of the memory in units of 64 KiB.
const MEMORY: u16 = 10;
const ENABLE_WITH_LINEAR_MEMORY: u16 = 0x41;

/// Size of a typical netbook screen.
const WIDTH: u16 = 1024;
const HEIGHT: u16 = 600;

/// No screen needs more memory than 3840x2160 pixels.
const MOST: usize = 3840 * 2160 * 4;

/// The display driver may change the size.
static CHANGES: AtomicBool = AtomicBool::new(false);

fn write(index: u16, value: u16) {
    // SAFETY: only called after `bochs_screen` has found the adapter that owns these ports.
    unsafe {
        outw(INDEX, index);
        outw(DATA, value);
    }
}

fn read(index: u16) -> u16 {
    // SAFETY: as above.
    unsafe {
        outw(INDEX, index);
        inw(DATA)
    }
}

fn set(width: u16, height: u16, bits: u16) {
    write(ENABLE, 0);
    write(X_RESOLUTION, width);
    write(Y_RESOLUTION, height);
    write(BITS_PER_PIXEL, bits);
    write(ENABLE, ENABLE_WITH_LINEAR_MEMORY);
}

pub fn set_mode() -> Option<FramebufferInfo> {
    let addr = pci::bochs_screen()?;
    set(WIDTH, HEIGHT, 32);
    Some(FramebufferInfo {
        addr,
        pitch: u32::from(WIDTH) * 4,
        width: WIDTH.into(),
        height: HEIGHT.into(),
        bpp: 32,
        colors: [(16, 8), (8, 8), (0, 8)],
    })
}

/// Ports that change the size of this screen and the size of its memory, if it is on this adapter.
pub fn changeable(screen: &FramebufferInfo) -> Option<(PortRange, usize)> {
    if pci::bochs_screen() != Some(screen.addr) || read(ID) & 0xFFF0 != 0xB0C0 {
        return None;
    }
    let bytes = (usize::from(read(MEMORY)) << 16).min(MOST);
    if bytes < screen.bytes() {
        return None;
    }
    CHANGES.store(true, Ordering::Relaxed);
    // Both ports have 16 bits, so the second one reaches one further.
    Some((PortRange::new(INDEX, 3), bytes))
}

/// Goes back to the size at the start, for the last message of the kernel.
pub fn restore(screen: &FramebufferInfo) {
    if CHANGES.load(Ordering::Relaxed) {
        set(screen.width as u16, screen.height as u16, screen.bpp.into());
    }
}
