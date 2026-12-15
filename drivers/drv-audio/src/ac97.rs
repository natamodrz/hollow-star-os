//! AC'97 controllers in Intel chipsets and compatible ones.

use libdelta::Result;
use libdelta::delta_abi::DmaPageInfo;
use libdelta::io::Ports;

use crate::{PAGE, PAGES, Pages, RING, wait};

// Mixer registers.
const RESET: u16 = 0x00;
const MASTER: u16 = 0x02;
const HEADPHONES: u16 = 0x04;
const PCM: u16 = 0x18;
const POWER: u16 = 0x26;
const EXTENDED: u16 = 0x2A;
const PCM_RATE: u16 = 0x2C;

/// Full volume, not muted.
const LOUD: u16 = 0;
/// The samples are neither louder nor quieter than they are.
const UNCHANGED: u16 = 0x0808;

// Controller registers. Those of the output start at 0x10.
const LIST: u16 = 0x10;
const CURRENT: u16 = 0x14;
const LAST: u16 = 0x15;
const STATUS: u16 = 0x16;
const LEFT: u16 = 0x18;
const CONTROL: u16 = 0x1B;
const GLOBAL_CONTROL: u16 = 0x2C;
const GLOBAL_STATUS: u16 = 0x30;

const RUN: u8 = 1 << 0;
const RESET_OUTPUT: u8 = 1 << 1;
const ENTRIES: u8 = 32;

pub struct Device {
    controller: Ports,
}

impl Device {
    /// `base` is the first mixer port, and the first controller port in the upper 16 bits.
    pub fn open(base: usize, pages: &Pages, control: DmaPageInfo) -> Result<Self> {
        let (mixer, controller) = (Ports(base as u16), Ports((base >> 16) as u16));
        // End a cold reset, then wait for the codec.
        controller.write_32(GLOBAL_CONTROL, 1 << 1);
        wait(1000, || controller.read_32(GLOBAL_STATUS) & 1 << 8 != 0)?;
        mixer.write_16(RESET, 0);
        // Also switches the amplifier on.
        mixer.write_16(POWER, 0);
        let _ = wait(1000, || mixer.read_16(POWER) & 0xF == 0xF);
        for (register, value) in [(MASTER, LOUD), (HEADPHONES, LOUD), (PCM, UNCHANGED)] {
            mixer.write_16(register, value);
        }
        if mixer.read_16(EXTENDED) & 1 != 0 {
            mixer.write_16(PCM_RATE, crate::RATE as u16);
        }

        controller.write_8(CONTROL, RESET_OUTPUT);
        wait(100, || controller.read_8(CONTROL) & RESET_OUTPUT == 0)?;
        for entry in 0..usize::from(ENTRIES) {
            let place = (control.user_va + entry * 8) as *mut u32;
            // SAFETY: inside the control page, which the device only reads.
            unsafe {
                place.write_volatile(pages[entry % PAGES].phys_addr as u32);
                place.add(1).write_volatile(PAGE as u32 / 2);
            }
        }
        controller.write_32(LIST, control.phys_addr as u32);
        controller.write_8(LAST, ENTRIES - 1);
        controller.write_8(CONTROL, RUN);
        Ok(Self { controller })
    }

    pub fn position(&mut self) -> usize {
        let controller = self.controller;
        // The entry may change between reading both registers; bound retries so an RT-priority
        // glitch on broken hardware can never wedge the CPU.
        let mut entry = controller.read_8(CURRENT);
        let mut left = controller.read_16(LEFT);
        for _ in 0..16 {
            if entry == controller.read_8(CURRENT) {
                break;
            }
            entry = controller.read_8(CURRENT);
            left = controller.read_16(LEFT);
        }
        // The device stops at the last entry, so that one always stays behind it.
        controller.write_8(LAST, (entry + ENTRIES - 1) % ENTRIES);
        controller.write_16(STATUS, 0x1C);
        let played = PAGE - (usize::from(left) * 2).min(PAGE);
        (usize::from(entry) * PAGE + played) % RING
    }
}
