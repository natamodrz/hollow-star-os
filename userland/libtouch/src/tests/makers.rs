//! Touchpads of all makers, from the first question to what a mouse would report.

use super::devices::{Device, Kind};
use super::*;

const NONE: [u8; 3] = [0; 3];
/// 2048 wide and 1024 high.
const SIZE: [u8; 3] = [0x48, 0, 0];

fn elantech(firmware: u32, abilities: [u8; 3]) -> (Touchpad, Device) {
    let mut device = Device::new(Kind::Elantech(firmware, [SIZE, abilities, NONE, NONE]));
    let pad = Touchpad::start(&mut device).expect("an Elantech touchpad");
    assert!(device.enabled && device.resets == 0);
    (pad, device)
}

fn alps(code: [u8; 3]) -> (Touchpad, Device) {
    let mut device = Device::new(Kind::Alps(code));
    let pad = Touchpad::start(&mut device).expect("an ALPS touchpad");
    assert!(device.enabled && device.resets == 0);
    (pad, device)
}

/// A line with 30 places, to the right and up.
fn path(from: (i32, i32), step: (i32, i32)) -> Vec<(i32, i32)> {
    (0..30)
        .map(|i| (from.0 + i * step.0, from.1 + i * step.1))
        .collect()
}

/// The fingers of versions 2 and 3 with their pressure. `third` has the fixed bits.
fn exact(fingers: u8, (x, y): (i32, i32), fixed: (u8, u8)) -> [u8; 6] {
    [
        fingers << 6 | fixed.0,
        0x30 | (x >> 8) as u8,
        x as u8,
        fixed.1,
        0x20 | (y >> 8) as u8,
        y as u8,
    ]
}

/// Two fingers of version 2, around a place.
fn corners((x, y): (i32, i32), fixed: (u8, u8)) -> [u8; 6] {
    let part = |x: i32, y: i32| {
        let (x, y) = (x / 4, y / 4);
        ((x >> 4 & 0x10 | y >> 3 & 0x20) as u8, x as u8, y as u8)
    };
    let (a, b) = (part(x - 200, y - 100), part(x + 200, y + 100));
    [0x80 | fixed.0 | a.0, a.1, a.2, fixed.1 | b.0, b.1, b.2]
}

/// Version 1. The first byte says whether the others have an even number of ones.
fn first(old: bool, fingers: u8, (x, y): (i32, i32)) -> [u8; 4] {
    let mut p = [0, (x >> 6 & 0x0C | y >> 8 & 3) as u8, x as u8, y as u8];
    if old {
        p[1] |= fingers.min(3) << 4;
    } else {
        p[0] |= fingers << 6;
    }
    let bits = if old { [5, 4, 2] } else { [4, 5, 2] };
    for (i, bit) in bits.iter().enumerate() {
        p[0] |= u8::from(p[i + 1].count_ones() % 2 == 0) << bit;
    }
    p
}

/// Moves with one finger, scrolls with two, taps, and presses a button of its own.
fn check<P: AsRef<[u8]>>(pad: &mut Touchpad, packet: impl Fn(u8, (i32, i32)) -> Vec<P>, size: i32) {
    let play = |pad: &mut Touchpad, start, fingers, places: &[(i32, i32)]| {
        let packets: Vec<P> = places.iter().flat_map(|p| packet(fingers, *p)).collect();
        feed(pad, start, &packets)
    };
    let middle = (size / 2, size / 4);
    let step = size / 100;
    let up = play(pad, 0, 1, &path(middle, (step, step)));
    let (x, y, wheel) = sum(&up);
    assert!(x > 30 && y < -30 && wheel == 0, "{x} {y} {wheel}");
    assert!(play(pad, 2000, 0, &[middle]).is_empty());

    let (x, y, wheel) = sum(&play(pad, 3000, 2, &path(middle, (0, step))));
    assert!((x, y) == (0, 0) && wheel < -2, "{x} {y} {wheel}");
    assert!(play(pad, 5000, 0, &[middle]).is_empty());

    for (start, fingers, button) in [(6000, 1, LEFT), (8000, 2, RIGHT)] {
        play(pad, start, fingers, &[middle; 3]);
        let tap = play(pad, start + 80, 0, &[middle]);
        assert_eq!(tap.last().map(|r| r.buttons), Some(button));
        let mut end = Vec::new();
        pad.tick(start + 1000, &mut |report| end.push(report));
        assert_eq!(end, [Report::default()]);
    }

    let edge = (size * 97 / 100, size / 4);
    let (x, y, wheel) = sum(&play(pad, 10_000, 1, &path(edge, (0, step))));
    assert!((x, y) == (0, 0) && wheel > 2, "edge {x} {y} {wheel}");
    play(pad, 12_000, 0, &[middle]);
}

#[test]
fn a_mouse_is_no_touchpad() {
    let mut mouse = Device::new(Kind::Mouse);
    assert_eq!(Touchpad::start(&mut mouse).err(), Some(Fault::Absent));
}

#[test]
fn synaptics_still_starts() {
    let mut device = Device::new(Kind::Synaptics);
    let pad = Touchpad::start(&mut device).expect("a touchpad");
    assert_eq!(pad.maker, Maker::Synaptics);
    // Without a second finger, only the mode is set.
    let mode = [0xE6, 0xE8, 3, 0xE8, 0, 0xE8, 0, 0xE8, 1, 0xF3, 0x14, 0xF4];
    assert!(device.log.ends_with(&mode));
}

#[test]
fn elantech_1() {
    for (firmware, old) in [(0x01_0000, true), (0x02_0010, false)] {
        let (mut pad, device) = elantech(firmware, NONE);
        assert_eq!(device.registers, [(0x10, 0x16), (0x11, 0x8F)].into());
        check(&mut pad, |n, p| vec![first(old, n, p)], 540);
        // One wrong bit.
        let mut packet = first(old, 1, (300, 200));
        packet[2] ^= 1;
        packet.iter().for_each(|b| pad.byte(*b, 0, &mut |_| {}));
        assert!(pad.wrong > 0);
    }
}

#[test]
fn elantech_1_starts_wrong() {
    let (mut pad, _) = elantech(0x02_0600, NONE);
    let wrong = [(10, 10), (500, 300), (200, 200), (200, 200)].map(|p| first(false, 1, p));
    assert_eq!(feed(&mut pad, 0, &wrong), []);
    let contact = pad.hand.contact.expect("a finger");
    assert_eq!(contact.moved, 0);
}

#[test]
fn elantech_2() {
    // Of the abilities, the number of wires gives the size: (34 - 2) * 64 = 2048.
    let (mut pad, device) = elantech(0x04_0300, [0, 34, 18]);
    assert_eq!(device.registers, [(0x10, 0xC4), (0x11, 0x8A)].into());
    let packet = |n, p| {
        vec![match n {
            2 => corners(p, (4, 2)),
            _ => exact(n, p, (4, 2)),
        }]
    };
    check(&mut pad, packet, 2048);
    let unsure = [[0x84, 0xFF, 0xFF, 0x02, 0xFF, 0xFF]];
    assert_eq!(feed(&mut pad, 20_000, &unsure), []);
    let left = [[0x05, 0, 0, 2, 0, 0], [0x04, 0, 0, 2, 0, 0]];
    let buttons: Vec<u8> = feed(&mut pad, 21_000, &left)
        .iter()
        .map(|r| r.buttons)
        .collect();
    assert_eq!(buttons, [LEFT, 0]);
}

#[test]
fn elantech_2_without_pressure() {
    let (mut pad, device) = elantech(0x02_0030, NONE);
    assert_eq!(device.registers[&0x10], 0x54);
    let packet = |n, p| {
        let mut packet = match n {
            2 => return vec![corners(p, (0x0C, 0x08))],
            _ => exact(n, p, (0x3C, 0x38)),
        };
        packet[1] &= 0x0F;
        packet[4] &= 0x0F;
        vec![packet]
    };
    check(&mut pad, packet, 1152);
}

#[test]
fn elantech_3() {
    for (firmware, one, two) in [
        (0x15_0600, (4, 2), (0x0C, 0x0C)),
        (0x15_4600, (0, 8), (0, 9)),
    ] {
        let (mut pad, device) = elantech(firmware, NONE);
        assert_eq!(device.registers, [(0x10, 0x0B)].into());
        let packet = |n, (x, y)| match n {
            2 => vec![exact(2, (x - 300, y), one), exact(2, (x + 300, y), two)],
            _ => vec![exact(n, (x, y), one)],
        };
        check(&mut pad, packet, 2048);
    }
}

/// Version 4 tells first which fingers there are, then where the new ones are.
fn fourth(fingers: u8, p: (i32, i32), down: &std::cell::Cell<u8>) -> Vec<[u8; 6]> {
    let head = |id: u8, x: i32| exact(0, (x, p.1), (4, id << 5 | 0x11));
    let changed = down.replace(fingers) != fingers;
    let mut packets = Vec::new();
    if changed {
        packets.push([4, (1 << fingers) - 1, 0, 0x10, 0, 0]);
    }
    packets.extend((1..=fingers).map(|id| head(id, p.0 + 400 * (i32::from(id) - 1))));
    packets
}

#[test]
fn elantech_4() {
    let (mut pad, device) = elantech(0x46_0600, [0, 34, 18]);
    assert_eq!(device.registers, [(0x07, 0x01)].into());
    let down = std::cell::Cell::new(0);
    check(&mut pad, |n, p| fourth(n, p, &down), 2048);

    // After that, both fingers move at once, in steps or in fives of them.
    let start = fourth(2, (900, 300), &down);
    assert_eq!(feed(&mut pad, 20_000, &start), []);
    for (first, step) in [(0x24, 20), (0x34, 4)] {
        let motion = [[first, 0, step, 0x52, 0, step]; 10];
        let (x, y, wheel) = sum(&feed(&mut pad, 21_000, &motion));
        assert!((x, y) == (0, 0) && wheel < -1, "{x} {y} {wheel}");
    }
}

#[test]
fn clickpads_have_a_right_corner() {
    let (mut pad, _) = elantech(0x46_1600, [0, 34, 18]);
    for (place, button) in [
        ((1800, 100), RIGHT),
        ((300, 100), LEFT),
        ((1800, 800), LEFT),
    ] {
        let down = std::cell::Cell::new(0);
        let mut packets = fourth(1, place, &down);
        let mut pressed = *packets.last().expect("a place");
        pressed[0] |= 1;
        packets.push(pressed);
        let reports = feed(&mut pad, 0, &packets);
        assert_eq!(reports.last().map(|r| r.buttons), Some(button), "{place:?}");
        let end = feed(&mut pad, 1000, &fourth(0, place, &down));
        assert_eq!(end.last(), Some(&Report::default()));
    }
}

#[test]
fn elantech_with_a_stick() {
    for firmware in [0x15_0600, 0x46_0600, 0x46_4600] {
        let (mut pad, _) = elantech(firmware, [0x80, 34, 18]);
        // 5 to the right and 3 up, with the left button. Then 5 to the left.
        let packets = [
            [0x01, 0x80, 0x80, 0x36, 5, 3],
            [0x10, 0x00, 0x80, 0x26, 251, 0],
        ];
        let reports = feed(&mut pad, 0, &packets);
        let report = |x, y, buttons| Report {
            x,
            y,
            wheel: 0,
            buttons,
        };
        assert_eq!(reports, [report(5, -3, LEFT), report(-5, 0, 0)]);
    }
}

/// The y axis of ALPS goes down.
fn glide(first: u8, pressure: u8, (x, y): (i32, i32), buttons: u8) -> [u8; 6] {
    let y = 767 - y;
    [
        first,
        x as u8 & 0x7F,
        (x >> 4 & 0x78) as u8,
        (y >> 3 & 0x70) as u8 | 8 | buttons,
        y as u8 & 0x7F,
        pressure,
    ]
}

#[test]
fn alps_with_one_finger() {
    let (mut pad, device) = alps([0x63, 0x02, 0x0A]);
    assert!(
        device
            .log
            .ends_with(&[0xF5, 0xF5, 0xF3, 10, 0xF5, 0xF5, 0xF5, 0xF5, 0xF4, 0xF4])
    );
    let play = |pad: &mut Touchpad, start, places: &[(i32, i32)], pressure| {
        let packets: Vec<_> = places
            .iter()
            .map(|p| glide(0xF8, pressure, *p, 0))
            .collect();
        feed(pad, start, &packets)
    };
    let (x, y, wheel) = sum(&play(&mut pad, 0, &path((300, 300), (6, 3)), 60));
    assert!(x > 60 && y < -30 && wheel == 0, "{x} {y} {wheel}");
    assert_eq!(play(&mut pad, 1000, &[(300, 300)], 0), []);
    let (x, y, wheel) = sum(&play(&mut pad, 2000, &path((880, 300), (0, 6)), 60));
    assert!((x, y) == (0, 0) && wheel > 2, "{x} {y} {wheel}");
    play(&mut pad, 3000, &[(300, 300)], 0);
    play(&mut pad, 4000, &[(300, 300)], 60);
    let tap = play(&mut pad, 4050, &[(300, 300)], 0);
    assert_eq!(tap.last().map(|r| r.buttons), Some(LEFT));
    pad.tick(5000, &mut |_| {});
    let right = feed(&mut pad, 6000, &[glide(0xF8, 0, (0, 0), RIGHT)]);
    assert_eq!(right.last().map(|r| r.buttons), Some(RIGHT));
}

#[test]
fn alps_with_a_stick() {
    // 0x6222: 0x62, 2, and 20 for the last 2.
    let (mut pad, device) = alps([0x62, 0x02, 20]);
    assert!(device.log.ends_with(&[0xE6, 0xE6, 0xE6, 0xF5, 0xF4]));
    // 4 to the left and 2 up, with the left button. Then the pad's packets go on.
    let mouse = [0x08 | 0x10 | 1, 252, 2];
    let reports = feed(&mut pad, 0, &[mouse]);
    let moved = Report {
        x: -4,
        y: -2,
        wheel: 0,
        buttons: LEFT,
    };
    assert_eq!(reports, [moved]);

    // The stick in the middle of a packet: its button stays.
    let touch = glide(0xCF, 60, (300, 300), 0);
    let mut mixed = touch[..3].to_vec();
    mixed.extend([0x0F | 0x10, 252, 2]);
    mixed.extend(&touch[3..]);
    assert_eq!(feed(&mut pad, 20, &[mixed]), [moved]);
    assert!(pad.hand.contact.is_some());
    assert_eq!(pad.received, 0);

    // The stick in a packet of the pad: x - 768 and y - 512 if they are negative.
    let (x, y): (i32, i32) = (768 - 4, 3);
    let own = [
        0xCF,
        x as u8 & 0x7F,
        (x >> 4 & 0x78) as u8,
        (y >> 3 & 0x70) as u8 | 8,
        y as u8,
        127,
    ];
    let reports = feed(&mut pad, 40, &[own]);
    assert_eq!(
        (reports[0].x, reports[0].y, reports[0].buttons),
        (-4, -3, 0)
    );
}

#[test]
fn alps_lets_the_stick_through() {
    // 0x2221. Its packets come only between those of the pad.
    let (mut pad, device) = alps([0x22, 0x02, 0]);
    let text: Vec<u8> = device.log;
    assert!(text.windows(4).any(|w| w == [0xE7, 0xE7, 0xE7, 0xF5]));
    let packets = [vec![0x08, 1, 0], glide(0xF8, 60, (300, 300), 0).to_vec()];
    assert_eq!(feed(&mut pad, 0, &packets).len(), 1);
    assert!(pad.hand.contact.is_some());
}

#[test]
fn unknown_touchpads_say_what_they_are() {
    let mut new = Device::new(Kind::Alps([0x73, 0x03, 0x50]));
    let fault = Fault::Unknown("ALPS", 0x73_0350);
    assert_eq!(Touchpad::start(&mut new).err(), Some(fault));
    let mut odd = Device::new(Kind::Elantech(0x03_0000, [NONE; 4]));
    let fault = Fault::Unknown("Elantech", 0x03_0000);
    assert_eq!(Touchpad::start(&mut odd).err(), Some(fault));
}

#[test]
fn a_touchpad_that_fails_becomes_a_mouse() {
    let mut device = Device::new(Kind::Elantech(0x15_0600, [NONE; 4]));
    device.refuses = Some(0xF8);
    assert_eq!(Touchpad::start(&mut device).err(), Some(Fault::Failed));
    reset(&mut device);
    assert_eq!(device.resets, 1);
    assert_eq!(device.receive(), None);
}

#[test]
fn packets_are_found_again() {
    for (mut pad, packet) in [
        (elantech(0x15_0600, NONE).0, exact(1, (900, 500), (4, 2))),
        (elantech(0x46_0600, NONE).0, [4, 1, 0, 0x10, 0, 0]),
        (alps([0x63, 0x02, 0x0A]).0, glide(0xF8, 60, (300, 300), 0)),
    ] {
        // Two bytes were lost.
        let bytes = packet[2..]
            .iter()
            .chain(core::iter::repeat_n(&packet, 20).flatten());
        for byte in bytes {
            pad.byte(*byte, 0, &mut |_| {});
        }
        assert!(pad.wrong == 0 && !pad.is_confused(), "{pad}");
        assert_eq!((pad.received, pad.packet), (0, packet), "{pad}");
        // It sends movements of a mouse, or nothing that makes sense.
        (0..300).for_each(|_| pad.byte(0x88, 0, &mut |_| {}));
        assert!(pad.is_confused() || pad.packet == [0x88; 6], "{pad}");
    }
}
