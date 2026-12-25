//! Gives netbooks with Intel GMA 950 or 3150 the real size of their screen. Their BIOSes only know
//! modes like 800x600 and stretch them.

use core::fmt;
use core::ptr::{read_volatile, write_volatile};

use hal_core::{BlitterInfo, Device, DeviceKind, FramebufferInfo, PortRange};

use crate::pci;
use crate::port::io_wait;

const PANEL: u32 = 0x61180;
const PANEL_PIPE: u32 = 30;
const PANEL_24_BITS: u32 = 3 << 6;
const POWER_STATUS: u32 = 0x61200;
const POWER: u32 = 0x61204;
const POWER_ON: u32 = 1;
/// Lets us change everything that is protected while the panel is on.
const UNLOCK: u32 = 0xABCD << 16;
/// Stretches the picture.
const SCALER: u32 = 0x61230;
const DITHER: u32 = 1 << 3;

// Registers of the first pipe and of the first plane. The second ones are 0x1000 higher.
const COLUMNS: u32 = 0x60000;
const ROWS: u32 = 0x6000C;
const SOURCE: u32 = 0x6001C;
const PIPE: u32 = 0x70008;
const PLANE: u32 = 0x70180;
const PLANE_START: u32 = 0x70184;
const PLANE_PITCH: u32 = 0x70188;
const PLANE_PLACE: u32 = 0x7018C;
const PLANE_SIZE: u32 = 0x70190;
const SECOND: u32 = 0x1000;

const ENABLED: u32 = 1 << 31;

/// What decides about the new mode, in this order.
const STATE: [u32; 11] = [
    PANEL,
    POWER,
    SCALER,
    COLUMNS + SECOND,
    ROWS + SECOND,
    SOURCE + SECOND,
    PIPE + SECOND,
    PLANE,
    PLANE + SECOND,
    COLUMNS,
    ROWS,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Mode {
    /// What to add to the registers of the first pipe and plane.
    pipe: u32,
    plane: u32,
    width: u32,
    height: u32,
    pitch: u32,
}

impl Mode {
    /// Size of the panel, if the BIOS shows a picture of another size on it.
    fn find(
        read: impl Fn(u32) -> u32,
        screen: &FramebufferInfo,
        memory: u32,
    ) -> Result<Self, &'static str> {
        let panel = read(PANEL);
        if panel & ENABLED == 0 {
            return Err("panel off");
        }
        let pipe = (panel >> PANEL_PIPE & 1) * SECOND;
        if read(PIPE + pipe) & ENABLED == 0 {
            return Err("pipe off");
        }
        let shown = |plane: &u32| {
            let state = read(PLANE + plane);
            state & ENABLED != 0 && (state >> 24 & 3) * SECOND == pipe
        };
        let plane = [0, SECOND].into_iter().find(shown).ok_or("no plane")?;
        if screen.bpp != 32 || !matches!(read(PLANE + plane) >> 26 & 0xF, 6 | 7) {
            return Err("other colors");
        }
        let width = (read(COLUMNS + pipe) & 0xFFF) + 1;
        let height = (read(ROWS + pipe) & 0xFFF) + 1;
        if (width, height) == (screen.width, screen.height) {
            return Err("right size");
        }
        if !(800..=1600).contains(&width) || !(480..=1200).contains(&height) {
            return Err("strange size");
        }
        let pitch = (width * 4).next_multiple_of(64);
        if read(PLANE_START + plane).saturating_add(pitch * height) > memory {
            return Err("too little memory");
        }
        Ok(Self {
            pipe,
            plane,
            width,
            height,
            pitch,
        })
    }
}

/// Result for the user, to find problems on computers that we do not have.
#[derive(Clone, Copy)]
pub struct Report {
    pub name: &'static str,
    pub result: &'static str,
    pub state: [u32; STATE.len()],
}

impl Report {
    pub fn describe(&self, out: &mut dyn fmt::Write) -> fmt::Result {
        write!(out, "{} {}:", self.name, self.result)?;
        for value in self.state {
            write!(out, " {value:x}")?;
        }
        out.write_char('\n')
    }
}

fn pause(ms: u32) {
    for _ in 0..ms * 1000 {
        io_wait();
    }
}

/// Switches to the size of the panel. Returns `None` on computers with other graphics.
///
/// # Safety
///
/// Physical memory below 4 GiB must be accessible at its physical address, and `screen` must be
/// the current mode.
pub unsafe fn use_panel(screen: &mut FramebufferInfo) -> Option<Report> {
    let gma = pci::intel_graphics()?;
    // SAFETY: the register is inside the 512 KiB of the adapter, which the caller made accessible.
    let read = |register: u32| unsafe { read_volatile((gma.registers + register) as *const u32) };
    // SAFETY: as above. The values below only change what the adapter shows.
    let write = |register: u32, value: u32| unsafe {
        write_volatile((gma.registers + register) as *mut u32, value);
    };
    let state = STATE.map(read);
    let name = "gma";
    let inside = screen.addr.wrapping_sub(gma.memory.into()) < 256 << 20;
    let found = Mode::find(read, screen, gma.reserved);
    let mode = match found {
        Ok(mode) if inside => mode,
        Ok(_) => {
            let result = "other memory";
            return Some(Report {
                name,
                result,
                state,
            });
        }
        Err(result) => {
            return Some(Report {
                name,
                result,
                state,
            });
        }
    };

    // The scaler may only change while nothing is shown.
    let power = read(POWER) & 0xFFFF;
    write(POWER, UNLOCK | power & !POWER_ON);
    let _ = (0..1000).any(|_| {
        pause(1);
        read(POWER_STATUS) & ENABLED == 0
    });
    let panel = read(PANEL);
    write(PANEL, panel & !ENABLED);
    let start = read(PLANE_START + mode.plane);
    let plane = read(PLANE + mode.plane);
    write(PLANE + mode.plane, plane & !ENABLED);
    write(PLANE_START + mode.plane, start);
    pause(40);
    let pipe = read(PIPE + mode.pipe);
    write(PIPE + mode.pipe, pipe & !ENABLED);
    pause(60);

    let dither = panel & PANEL_24_BITS != PANEL_24_BITS;
    write(SCALER, if dither { DITHER } else { 0 });
    write(
        SOURCE + mode.pipe,
        (mode.width - 1) << 16 | (mode.height - 1),
    );
    write(PIPE + mode.pipe, pipe);
    let _ = read(PIPE + mode.pipe);
    pause(60);

    for offset in (0..mode.pitch * mode.height).step_by(4) {
        let pixel = (screen.addr as usize + offset as usize) as *mut u32;
        // SAFETY: `Mode::find` has checked that the memory of the adapter is large enough.
        unsafe { write_volatile(pixel, 0) };
    }
    write(PLANE_PITCH + mode.plane, mode.pitch);
    write(PLANE_PLACE + mode.plane, 0);
    write(
        PLANE_SIZE + mode.plane,
        (mode.height - 1) << 16 | (mode.width - 1),
    );
    write(PLANE + mode.plane, plane);
    write(PLANE_START + mode.plane, start);
    pause(40);
    write(PANEL, panel);
    write(POWER, UNLOCK | power | POWER_ON);

    screen.width = mode.width;
    screen.height = mode.height;
    screen.pitch = mode.pitch;
    let result = "changed";
    Some(Report {
        name,
        result,
        state,
    })
}

const TILED: u32 = 1 << 10;
/// The page with the registers that take commands, see `userland/libgma`.
const COMMANDS: u32 = 0x2000;
/// For commands and tests, after a copy of the screen.
const EXTRA: usize = 64 * 1024;

/// Finds the part of the adapter that copies pictures, if there is enough memory for it.
///
/// # Safety
///
/// As for [`use_panel`].
pub unsafe fn blitter(screen: &FramebufferInfo) -> Option<Device> {
    let gma = pci::intel_graphics()?;
    // SAFETY: the register is inside the 512 KiB of the adapter, which the caller made accessible.
    let read = |register: u32| unsafe { read_volatile((gma.registers + register) as *const u32) };
    let info = spare_memory(read, screen, gma.memory, gma.reserved)?;
    Some(Device {
        kind: DeviceKind::Blitter(info),
        ports: [PortRange::NONE; Device::PORTS],
        memory: Some(((gma.registers + COMMANDS).into(), 4096)),
        irq: 0,
    })
}

fn spare_memory(
    read: impl Fn(u32) -> u32,
    screen: &FramebufferInfo,
    memory: u32,
    reserved: u32,
) -> Option<BlitterInfo> {
    let start = u32::try_from(screen.addr).ok()?.checked_sub(memory)?;
    let shown = |plane: &u32| {
        let state = read(PLANE + plane);
        state & (ENABLED | TILED) == ENABLED
            && matches!(state >> 26 & 0xF, 6 | 7)
            && read(PLANE_START + plane) == start
            && read(PLANE_PITCH + plane) == screen.pitch
    };
    let plane = [0, SECOND].into_iter().find(shown)?;
    let place = (start + screen.bytes() as u32).next_multiple_of(4096);
    let bytes = screen.bytes().next_multiple_of(4096) + EXTRA;
    let fits = screen.bpp == 32 && place as usize + bytes <= reserved as usize;
    fits.then(|| BlitterInfo {
        addr: u64::from(memory + place),
        bytes,
        place,
        screen: start,
        pipe: read(PLANE + plane) >> 24 & 3,
        flips: false,
        engine: 0,
    })
    .filter(|info| info.pipe < 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: FramebufferInfo = FramebufferInfo {
        addr: 0x4000_0000,
        pitch: 3200,
        width: 800,
        height: 600,
        bpp: 32,
        colors: [(16, 8), (8, 8), (0, 8)],
    };

    /// A panel with 1024x600 pixels on the second pipe, and 800x600 pixels on the first plane.
    fn read(register: u32) -> u32 {
        match register {
            PANEL => ENABLED | 1 << 30,
            0x71008 => ENABLED,
            0x70180 => ENABLED | 6 << 26 | 1 << 24,
            0x61000 => 1343 << 16 | 1023,
            0x6100C => 624 << 16 | 599,
            _ => 0,
        }
    }

    #[test]
    fn finds_the_size_of_the_panel() {
        let mode = Mode {
            pipe: 0x1000,
            plane: 0,
            width: 1024,
            height: 600,
            pitch: 4096,
        };
        assert_eq!(Mode::find(read, &SCREEN, 8 << 20), Ok(mode));
        assert_eq!(Mode::find(read, &SCREEN, 1 << 20), Err("too little memory"));
        let right = FramebufferInfo {
            width: 1024,
            ..SCREEN
        };
        assert_eq!(Mode::find(read, &right, 8 << 20), Err("right size"));
        assert_eq!(Mode::find(|_| 0, &SCREEN, 8 << 20), Err("panel off"));
    }

    #[test]
    fn finds_memory_for_copies() {
        let screen = FramebufferInfo {
            pitch: 4096,
            width: 1024,
            ..SCREEN
        };
        let read = |register| match register {
            PLANE_PITCH => 4096,
            register => read(register),
        };
        let info = spare_memory(read, &screen, 0x4000_0000, 8 << 20).unwrap();
        assert_eq!((info.place, info.screen, info.pipe), (600 * 4096, 0, 1));
        assert_eq!(info.addr, 0x4000_0000 + 600 * 4096);
        assert_eq!(info.bytes, 616 * 4096);
        assert_eq!(spare_memory(read, &screen, 0x4000_0000, 4 << 20), None);
        assert_eq!(spare_memory(read, &screen, 0x4000_1000, 8 << 20), None);
    }
}
