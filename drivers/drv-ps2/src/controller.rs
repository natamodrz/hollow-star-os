//! The i8042 controller that connects both devices.

use core::arch::asm;

use libdelta::{println, sleep_ms};
use libtouch::{Fault, Line, Touchpad, reset};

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
const ACKNOWLEDGED: u8 = 0xFA;

/// About 50 ms: each access to a port takes at least half a microsecond.
const SPINS: usize = 50_000;

pub struct Controller;

/// What sends movements, with the size of its reports.
pub enum Device {
    Mouse(usize),
    Touchpad(Touchpad),
}

impl Line for Controller {
    fn send(&mut self, byte: u8) -> bool {
        self.pointer(byte)
    }

    fn receive(&mut self) -> Option<u8> {
        self.wait_input()
    }

    fn wait(&mut self, ms: u64) {
        sleep_ms(ms as usize);
    }
}

impl Controller {
    /// Enables both devices and returns the pointer, if there is one.
    pub fn start(&mut self) -> Option<Device> {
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
            device = Some(match Touchpad::start(self) {
                Ok(pad) => Device::Touchpad(pad),
                Err(fault) => {
                    if let Fault::Unknown(maker, model) = fault {
                        println!("[input]  Unknown {maker} touchpad: {model:06x}");
                    }
                    self.start_mouse(fault != Fault::Absent)
                }
            });
        }
        self.command(ENABLE_KEYBOARD);
        self.write(ENABLE);
        let _ = self.wait_input();
        self.discard_input();
        device
    }

    /// `was_touchpad`: some touchpads only forget that after a reset.
    pub fn start_mouse(&mut self, was_touchpad: bool) -> Device {
        if was_touchpad {
            reset(self);
        }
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
