//! Memory for a second picture on Intel HD Graphics of the second to the fourth generation of
//! Intel Core (Sandy Bridge, Ivy Bridge, Haswell) and of the ninth (Skylake to Comet Lake).
//! `drv-fb` draws to the one that is hidden, see `userland/libgma/src/flip.rs`.
//!
//! The adapter sees its memory through a table with one entry for each page. The BIOS may have
//! filled it only for the picture on the screen, so the entries for the second one are written here.

use core::ptr::{read_volatile, write_volatile};

use hal_core::{BLITTER_EXTRA, BlitterInfo, Device, DeviceKind, FramebufferInfo, PortRange};

use crate::gma::Report;
use crate::pci::{self, IntelHd};

/// Registers of the planes. Each has a page.
const PLANES: u32 = 0x70000;
const SECOND: u32 = 0x1000;
const CONTROL: u32 = 0x70180;
/// Where the picture starts inside its memory: the second one is for Haswell.
const OFFSETS: [u32; 2] = [0x70184, 0x701A4];
const PITCH: u32 = 0x70188;
const SURFACE: u32 = 0x7019C;
const ENABLED: u32 = 1 << 31;
const TILED: u32 = 1 << 10;
/// The ninth generation: format in bits 24 to 27 (4 for 32 bits), tiling in bits 10 to 12, and
/// the pitch in units of 64 bytes.
const GEN9_FORMAT: u32 = 4;
const GEN9_TILING: u32 = 7 << 10;
const GEN9_PITCH_UNIT: u32 = 64;

/// Keeps a small copy of the picture, which would be too old.
const COMPRESSION: u32 = 0x43208;
/// The panel shows its own copy of the picture.
const SELF_REFRESH: u32 = 0x64800;
const GEN9_SELF_REFRESH: u32 = 0x6F800;

/// The table, in the second half of the registers.
const TABLE: u32 = 2 << 20;
/// From the eighth generation on: entries of 64 bits, in the second half of 16 MiB.
const GEN9_TABLE: u32 = 8 << 20;
const PAGE: u32 = 4096;
const VALID: u32 = 1;
/// Upper bits of addresses above 4 GiB.
const HIGH: u32 = 0x7F0;
/// Tells the adapter that the table has changed.
const TABLE_CHANGED: u32 = 0x10_1008;

/// The adapter may need this for pictures if the chipset protects memory from devices.
const ALIGNMENT: u32 = 256 << 10;
/// All adapters show at least this much of their memory to the CPU.
const WINDOW: u32 = 128 << 20;

fn entry(hd: &IntelHd, place: u32) -> u32 {
    match hd.gen9 {
        // Addresses below 4 GiB, so the upper half stays zero.
        true => GEN9_TABLE + place / PAGE * 8,
        false => TABLE + place / PAGE * 4,
    }
}

/// Whether a plane shows a plain picture of 32 bits with `pitch` bytes per line.
fn plain(read: &impl Fn(u32) -> u32, at: u32, pitch: u32, hd: &IntelHd) -> bool {
    let base = hd.display_base;
    let state = read(base + CONTROL + at);
    match hd.gen9 {
        true => {
            state & GEN9_TILING == 0
                && state >> 24 & 0xF == GEN9_FORMAT
                && (read(base + PITCH + at) & 0x3FF) * GEN9_PITCH_UNIT == pitch
        }
        false => {
            state & TILED == 0
                && matches!(state >> 26 & 0xF, 6 | 7)
                && read(base + PITCH + at) == pitch
        }
    }
}

/// Finds a place for the second picture. Also returns the first entry for it.
fn find(
    read: impl Fn(u32) -> u32,
    screen: &FramebufferInfo,
    hd: &IntelHd,
) -> Result<(BlitterInfo, u32), &'static str> {
    let base = hd.display_base;
    let start = u32::try_from(screen.addr).ok();
    let start = start.and_then(|addr| addr.checked_sub(hd.memory));
    let start = start.filter(|start| *start < WINDOW && start.is_multiple_of(PAGE));
    let start = start.ok_or("other memory")?;
    if screen.bpp != 32 {
        return Err("other colors");
    }
    if read(base + COMPRESSION) & ENABLED != 0 {
        return Err("compressed");
    }
    let self_refresh = if hd.gen9 {
        GEN9_SELF_REFRESH
    } else {
        SELF_REFRESH
    };
    if hd.planes == 3 && read(base + self_refresh) & ENABLED != 0 {
        return Err("self refresh");
    }
    let mut planes = 0;
    for plane in 0..hd.planes {
        let at = plane * SECOND;
        let state = read(base + CONTROL + at);
        if state & ENABLED == 0 {
            continue;
        }
        let simple = plain(&read, at, screen.pitch, hd)
            && OFFSETS.iter().all(|offset| read(base + offset + at) == 0)
            && read(base + SURFACE + at) & !(PAGE - 1) == start;
        if !simple {
            return Err("other plane");
        }
        planes |= 1 << plane;
    }
    if planes == 0 {
        return Err("no plane");
    }

    let bytes = (screen.bytes() as u32).next_multiple_of(PAGE);
    let first = read(entry(hd, start));
    let last = read(entry(hd, start + bytes - PAGE));
    let memory = first & !(PAGE - 1);
    let connected = last == first.wrapping_add(bytes - PAGE);
    let high = match hd.gen9 {
        true => read(entry(hd, start) + 4) != 0,
        false => first & HIGH != 0,
    };
    if first & VALID == 0 || high || !connected || !hd.reserved.contains(&memory) {
        return Err("other table");
    }
    let place = (start + bytes).next_multiple_of(ALIGNMENT);
    // The memory for commands comes after the picture.
    let extra = if hd.haswell { BLITTER_EXTRA as u32 } else { 0 };
    let end = place + bytes + extra;
    if end > WINDOW || memory + (end - start) > hd.reserved.end {
        return Err("too little memory");
    }
    let info = BlitterInfo {
        addr: u64::from(hd.memory + place),
        bytes: (bytes + extra) as usize,
        place,
        screen: start,
        pipe: planes,
        flips: true,
        engine: if hd.haswell { hd.registers.into() } else { 0 },
    };
    Ok((info, first + (place - start)))
}

/// Prepares memory for a second picture. Returns `None` on computers with other graphics.
///
/// # Safety
///
/// Physical memory below 4 GiB must be accessible at its physical address, and `screen` must be
/// the current mode.
pub unsafe fn second_picture(screen: &FramebufferInfo) -> Option<(Report, Option<Device>)> {
    let hd = pci::intel_hd()?;
    // SAFETY: the register is inside the 4 MiB of the adapter, which the caller made accessible.
    let read = |register: u32| unsafe { read_volatile((hd.registers + register) as *const u32) };
    // SAFETY: as above. Only used for entries of the table that describe unused memory.
    let write = |register: u32, value: u32| unsafe {
        write_volatile((hd.registers + register) as *mut u32, value);
    };
    let base = hd.display_base;
    let third = if hd.planes == 3 { 2 * SECOND } else { 0 };
    let state = [
        read(base + CONTROL),
        read(base + CONTROL + SECOND),
        read(base + CONTROL + third),
        read(base + SURFACE),
        read(base + SURFACE + SECOND),
        read(base + PITCH),
        read(base + OFFSETS[0]) | read(base + OFFSETS[1]),
        read(base + COMPRESSION),
        read(entry(
            &hd,
            (screen.addr as u32).wrapping_sub(hd.memory) % WINDOW,
        )),
        hd.reserved.start,
        hd.control,
    ];
    let report = |result| Report {
        name: "igfx",
        result,
        state,
    };
    let (info, first) = match find(read, screen, &hd) {
        Ok(found) => found,
        Err(problem) => return Some((report(problem), None)),
    };
    let pages = || (0..info.bytes as u32).step_by(PAGE as usize);
    for offset in pages() {
        let (entry, value) = (entry(&hd, info.place + offset), first + offset);
        if hd.gen9 && read(entry + 4) != 0 {
            write(entry + 4, 0);
        }
        if read(entry) != value {
            write(entry, value);
        }
    }
    write(TABLE_CHANGED, 1);
    read(TABLE_CHANGED);
    if !pages().all(|offset| read(entry(&hd, info.place + offset)) == first + offset) {
        return Some((report("table stays"), None));
    }
    let device = Device {
        kind: DeviceKind::Blitter(info),
        ports: [PortRange::NONE; Device::PORTS],
        memory: Some((
            (hd.registers + hd.display_base + PLANES).into(),
            (hd.planes * SECOND) as usize,
        )),
        irq: 0,
    };
    Some((report("two pictures"), Some(device)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: FramebufferInfo = FramebufferInfo {
        addr: 0xE000_0000,
        pitch: 7680,
        width: 1920,
        height: 1080,
        bpp: 32,
        colors: [(16, 8), (8, 8), (0, 8)],
    };
    const HD: IntelHd = IntelHd {
        registers: 0xF000_0000,
        memory: 0xE000_0000,
        planes: 3,
        reserved: 0xDD00_0000..0xDEE0_0000,
        control: 1 << 3,
        haswell: false,
        gen9: false,
        display_base: 0,
    };
    const BYTES: u32 = (7680u32 * 1080).next_multiple_of(PAGE);

    /// The second plane shows the picture, and the table only knows that one.
    fn read(register: u32) -> u32 {
        match register {
            0x71180 => ENABLED | 6 << 26,
            0x71188 => 7680,
            TABLE.. if register < entry(&HD, BYTES) => {
                0xDD00_0000 + (register - TABLE) / 4 * PAGE | VALID
            }
            _ => 0,
        }
    }

    #[test]
    fn finds_a_place() {
        let (info, first) = find(read, &SCREEN, &HD).unwrap();
        assert_eq!(info.place, 8 << 20);
        assert_eq!((info.screen, info.pipe, info.flips), (0, 2, true));
        assert_eq!(info.addr, 0xE080_0000);
        assert_eq!(info.bytes, BYTES as usize);
        assert_eq!(first, 0xDD80_0000 | VALID);
    }

    #[test]
    fn has_room_for_commands() {
        let hd = IntelHd {
            haswell: true,
            ..HD
        };
        let (info, _) = find(read, &SCREEN, &hd).unwrap();
        assert_eq!(info.bytes, BYTES as usize + BLITTER_EXTRA);
        assert_eq!(info.engine, 0xF000_0000);
    }

    #[test]
    fn refuses_what_it_does_not_know() {
        let with = |register, value| {
            let read = move |other| {
                if other == register {
                    value
                } else {
                    read(other)
                }
            };
            find(read, &SCREEN, &HD).unwrap_err()
        };
        assert_eq!(with(COMPRESSION, ENABLED), "compressed");
        assert_eq!(with(SELF_REFRESH, ENABLED), "self refresh");
        assert_eq!(with(0x71180, 0), "no plane");
        assert_eq!(with(0x70180, ENABLED | 6 << 26), "other plane");
        assert_eq!(with(0x7119C, PAGE), "other plane");
        assert_eq!(with(0x711A4, 64), "other plane");
        assert_eq!(with(TABLE, 0), "other table");
        assert_eq!(with(entry(&HD, BYTES - PAGE), 0xDD00_0001), "other table");
        let small = IntelHd {
            reserved: 0xDD00_0000..0xDDF0_0000,
            ..HD
        };
        assert_eq!(
            find(read, &SCREEN, &small).unwrap_err(),
            "too little memory"
        );
        let elsewhere = FramebufferInfo {
            addr: 0xD000_0000,
            ..SCREEN
        };
        assert_eq!(find(read, &elsewhere, &HD).unwrap_err(), "other memory");
    }

    #[test]
    fn knows_skylake() {
        let hd = IntelHd { gen9: true, ..HD };
        // The first plane of the second pipe, linear, 32 bits, 7680 bytes in units of 64.
        let read = |register: u32| match register {
            0x71180 => ENABLED | GEN9_FORMAT << 24,
            0x71188 => 7680 / GEN9_PITCH_UNIT,
            GEN9_TABLE.. if register < entry(&hd, BYTES) => {
                let place = (register - GEN9_TABLE) / 8;
                match register % 8 {
                    0 => 0xDD00_0000 + place * PAGE | VALID,
                    _ => 0,
                }
            }
            _ => 0,
        };
        let (info, first) = find(read, &SCREEN, &hd).unwrap();
        assert_eq!((info.place, info.pipe, info.engine), (8 << 20, 2, 0));
        assert_eq!(first, 0xDD80_0000 | VALID);
        // Formats and entries of the older generations are refused.
        let old = |register: u32| match register {
            0x71180 => ENABLED | 6 << 26,
            0x71188 => 7680,
            _ => read(register),
        };
        assert_eq!(find(old, &SCREEN, &hd).unwrap_err(), "other plane");
        let high = |register: u32| match register {
            _ if register == entry(&hd, 0) + 4 => 1,
            _ => read(register),
        };
        assert_eq!(find(high, &SCREEN, &hd).unwrap_err(), "other table");
    }

    #[test]
    fn reads_the_size_of_skylake_memory() {
        use crate::pci::{gen9_reserved, is_gen9};
        assert!(is_gen9(0x1912) && is_gen9(0x5916) && is_gen9(0x3E92) && is_gen9(0x9BC4));
        assert!(!is_gen9(0x0416) && !is_gen9(0x0166));
        assert_eq!(gen9_reserved(0x01 << 8), 32 << 20);
        assert_eq!(gen9_reserved(0x02 << 8), 64 << 20);
        assert_eq!(gen9_reserved(0xF0 << 8), 4 << 20);
        assert_eq!(gen9_reserved(0xFE << 8), 60 << 20);
    }

    #[test]
    fn knows_valleyview() {
        const VLV: u32 = 0x18_0000;
        let hd = IntelHd {
            planes: 2,
            display_base: VLV,
            ..HD
        };
        let read = |register: u32| match register {
            r if r == VLV + CONTROL => ENABLED | 6 << 26,
            r if r == VLV + PITCH => 7680,
            TABLE.. if register < entry(&hd, BYTES) => {
                let place = (register - TABLE) / 4;
                0xDD00_0000 + place * PAGE | VALID
            }
            _ => 0,
        };
        let (info, first) = find(read, &SCREEN, &hd).unwrap();
        assert_eq!((info.place, info.pipe, info.engine), (8 << 20, 1, 0));
        assert_eq!(first, 0xDD80_0000 | VALID);
    }
}
