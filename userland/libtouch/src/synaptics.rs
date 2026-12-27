//! Touchpads of Synaptics.

use crate::line::{ENABLE, Line, SET_RATE, ask, hide, send};
use crate::{Event, Fault, Frame, LEFT, LENGTH, RIGHT};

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

/// Lighter touches do not count.
const PRESSURE: u8 = 28;
/// Touches that start behind this place scroll. The pad ends at about 5500.
pub const EDGE: i32 = 5150;

/// Lets the touchpad report where fingers are.
pub fn start(line: &mut dyn Line) -> Result<(), Fault> {
    let known = |answer: &[u8; 3]| answer[1] == SYNAPTICS;
    ask(line, IDENTIFY).filter(known).ok_or(Fault::Absent)?;
    let [abilities, ..] = ask(line, ABILITIES).filter(known).ok_or(Fault::Failed)?;
    if abilities & HAS_WIDTH == 0 {
        return Err(Fault::Failed);
    }
    enable(line, abilities).ok_or(Fault::Failed)
}

fn enable(line: &mut dyn Line, abilities: u8) -> Option<()> {
    if abilities & QUESTIONS >= 4 << 4 && ask(line, MORE_ABILITIES)?[0] & SECOND_FINGER != 0 {
        hide(line, 0x03)?;
        send(line, &[SET_RATE, 0xC8])?;
    }
    hide(line, PLACES)?;
    send(line, &[SET_RATE, 0x14, ENABLE])
}

/// Whether a byte can be at this place of a packet.
pub const fn fits(byte: u8, place: usize) -> bool {
    match place {
        0 => byte & 0xC8 == 0x80,
        3 => byte & 0xC8 == 0xC0,
        _ => true,
    }
}

pub fn packet(p: &[u8; LENGTH]) -> Event {
    let width = (p[0] & 0x30) >> 2 | (p[0] & 0x04) >> 1 | (p[3] & 0x04) >> 2;
    // The second finger, or another device.
    if matches!(width, 2 | 3) {
        return Event::Nothing;
    }
    let part = |byte: u8, mask: u8, shift: u32| i32::from(byte & mask) << shift;
    let x = part(p[3], 0x10, 8) | part(p[1], 0x0F, 8) | i32::from(p[4]);
    let y = part(p[3], 0x20, 7) | part(p[1], 0xF0, 4) | i32::from(p[5]);
    Event::Touch(Frame {
        fingers: match width {
            _ if p[2] < PRESSURE => 0,
            0 => 2,
            1 => 3,
            _ => 1,
        },
        place: (x, y),
        palm: width >= 12,
        buttons: p[0] & (LEFT | RIGHT),
    })
}
