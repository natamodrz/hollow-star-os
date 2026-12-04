//! The i8042 controller that connects both devices.

use core::arch::asm;

const DATA: u16 = 0x60;
const STATUS: u16 = 0x64;
const COMMAND: u16 = 0x64;

const OUTPUT_READY: u8 = 1 << 0;
const INPUT_FULL: u8 = 1 << 1;
const FROM_POINTER: u8 = 1 << 5;
/// Reading a port without a device gives all ones.
const NO_DEVICE: u8 = 0xFF;

const READ_CONFIG: u8 = 0x20;
const WRITE_CONFIG: u8 = 0x60;
const DISABLE_POINTER: u8 = 0xA7;
const ENABLE_POINTER: u8 = 0xA8;
const DISABLE_KEYBOARD: u8 = 0xAD;
const ENABLE_KEYBOARD: u8 = 0xAE;
const TO_POINTER: u8 = 0xD4;

const CONFIG_IRQS: u8 = 0b11;
const CONFIG_CLOCKS_OFF: u8 = 0b11 << 4;
/// Old scan codes, which every controller can produce.
const CONFIG_TRANSLATE: u8 = 1 << 6;

const ENABLE: u8 = 0xF4;
const DEFAULTS: u8 = 0xF6;
const SET_RATE: u8 = 0xF3;
const GET_ID: u8 = 0xF2;
const GET_STATUS: u8 = 0xE9;
const SET_RESOLUTION: u8 = 0xE8;
const SET_SCALE: u8 = 0xE6;
const ACKNOWLEDGED: u8 = 0xFA;

/// Questions for Synaptics touchpads.
const IDENTIFY: u8 = 0x00;
const ABILITIES: u8 = 0x02;
const MORE_ABILITIES: u8 = 0x0C;
/// Second byte of all answers to the first two questions.
const SYNAPTICS: u8 = 0x47;
/// They report a finger's width, and answer more questions.
const HAS_WIDTH: u8 = 1 << 7;
const QUESTIONS: u8 = 0b111 << 4;
/// Reports of two fingers must be asked for.
const SECOND_FINGER: u8 = 1 << 3;
/// Places of fingers instead of movements, 80 times in a second, with their width.
const PLACES: u8 = 0xC1;

/// About 50 ms: each access to a port takes at least half a microsecond.
const SPINS: usize = 50_000;

pub struct Controller;

/// What sends movements, with the size of its reports.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Device {
    Mouse(usize),
    Touchpad,
}

impl Controller {
    /// Enables both devices and returns the pointer, if there is one.
    pub fn start(&self) -> Option<Device> {
        if read(STATUS) == NO_DEVICE {
            return None;
        }
        self.command(DISABLE_KEYBOARD);
        self.command(DISABLE_POINTER);
        self.discard_input();
        self.command(READ_CONFIG);
        let config = self.wait_input().unwrap_or(0);
        self.command(WRITE_CONFIG);
        self.write((config | CONFIG_IRQS | CONFIG_TRANSLATE) & !CONFIG_CLOCKS_OFF);
        self.command(ENABLE_POINTER);
        let mut device = None;
        if self.pointer(DEFAULTS) {
            device = Some(match self.start_touchpad() {
                Some(()) => Device::Touchpad,
                None => self.start_mouse(),
            });
        }
        self.command(ENABLE_KEYBOARD);
        self.write(ENABLE);
        let _ = self.wait_input();
        self.discard_input();
        device
    }

    pub fn start_mouse(&self) -> Device {
        self.pointer(DEFAULTS);
        // This sequence makes a mouse report its wheel, and then its ID is 3.
        for rate in [200, 100, 80] {
            self.pointer(SET_RATE);
            self.pointer(rate);
        }
        self.pointer(GET_ID);
        let has_wheel = self.wait_input() == Some(3);
        self.pointer(ENABLE);
        Device::Mouse(if has_wheel { 4 } else { 3 })
    }

    /// Lets a Synaptics touchpad report where fingers are, if that is one.
    fn start_touchpad(&self) -> Option<()> {
        let known = |answer: &[u8; 3]| answer[1] == SYNAPTICS;
        self.ask(IDENTIFY).filter(known)?;
        let [abilities, ..] = self.ask(ABILITIES).filter(known)?;
        if abilities & HAS_WIDTH == 0 {
            return None;
        }
        if abilities & QUESTIONS >= 4 << 4 && self.ask(MORE_ABILITIES)?[0] & SECOND_FINGER != 0 {
            self.hide(0x03)?;
            self.accepts(&[SET_RATE, 0xC8])?;
        }
        self.hide(PLACES)?;
        self.accepts(&[SET_RATE, 0x14, ENABLE])
    }

    fn accepts(&self, bytes: &[u8]) -> Option<()> {
        bytes.iter().all(|byte| self.pointer(*byte)).then_some(())
    }

    /// Sends a byte that a mouse takes for four resolutions.
    fn hide(&self, byte: u8) -> Option<()> {
        self.accepts(&[SET_SCALE])?;
        [6, 4, 2, 0]
            .iter()
            .try_for_each(|shift| self.accepts(&[SET_RESOLUTION, byte >> shift & 3]))
    }

    fn ask(&self, question: u8) -> Option<[u8; 3]> {
        self.hide(question)?;
        self.accepts(&[GET_STATUS])?;
        Some([self.wait_input()?, self.wait_input()?, self.wait_input()?])
    }

    /// Next received byte, and whether it comes from the pointer.
    pub fn input(&self) -> Option<(u8, bool)> {
        let status = read(STATUS);
        (status != NO_DEVICE && status & OUTPUT_READY != 0)
            .then(|| (read(DATA), status & FROM_POINTER != 0))
    }

    fn wait_input(&self) -> Option<u8> {
        (0..SPINS).find_map(|_| self.input()).map(|(byte, _)| byte)
    }

    fn discard_input(&self) {
        for _ in 0..SPINS {
            if self.input().is_none() {
                break;
            }
        }
    }

    /// Sends a byte to the pointer and tells whether it was accepted.
    fn pointer(&self, byte: u8) -> bool {
        self.command(TO_POINTER);
        self.write(byte);
        self.wait_input() == Some(ACKNOWLEDGED)
    }

    fn command(&self, byte: u8) {
        self.wait_writable();
        write(COMMAND, byte);
    }

    fn write(&self, byte: u8) {
        self.wait_writable();
        write(DATA, byte);
    }

    fn wait_writable(&self) {
        for _ in 0..SPINS {
            if read(STATUS) & INPUT_FULL == 0 {
                break;
            }
        }
    }
}

fn read(port: u16) -> u8 {
    let value;
    // SAFETY: the kernel granted these ports; reading them cannot affect memory.
    unsafe { asm!("in al, dx", in("dx") port, out("al") value, options(nostack)) };
    value
}

fn write(port: u16, value: u8) {
    // SAFETY: as in `read`.
    unsafe { asm!("out dx, al", in("dx") port, in("al") value, options(nostack)) };
}
