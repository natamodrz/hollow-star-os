mod devices;
mod makers;

use super::*;

fn synaptics() -> Touchpad {
    Touchpad::new(Maker::Synaptics)
}

/// Sends packets, one every 12 ms, and returns the reports.
fn feed<P: AsRef<[u8]>>(pad: &mut Touchpad, start: u64, packets: &[P]) -> Vec<Report> {
    let mut reports = Vec::new();
    for (time, packet) in (start..).step_by(12).zip(packets) {
        for byte in packet.as_ref() {
            pad.byte(*byte, time, &mut |report| reports.push(report));
        }
        assert_eq!(pad.wrong, 0, "{packet:02x?}", packet = packet.as_ref());
    }
    reports
}

fn sum(reports: &[Report]) -> (i32, i32, i32) {
    reports.iter().fold((0, 0, 0), |sum, r| {
        (
            sum.0 + i32::from(r.x),
            sum.1 + i32::from(r.y),
            sum.2 + i32::from(r.wheel),
        )
    })
}

/// Packet for a finger. `width` is 4 to 15, or 0 for two fingers.
fn finger(x: i32, y: i32, width: u8) -> [u8; LENGTH] {
    let pressure = if width == 99 { 0 } else { 60 };
    let width = if width == 99 { 4 } else { width };
    let first = 0x80 | (width & 0b1100) << 2 | (width & 0b10) << 1;
    let fourth = 0xC0 | (width & 1) << 2 | (x >> 8 & 0x10) as u8 | (y >> 7 & 0x20) as u8;
    let high = (x >> 8 & 0x0F) as u8 | (y >> 4 & 0xF0) as u8;
    [first, high, pressure, fourth, x as u8, y as u8]
}

const UP: (i32, i32, u8) = (0, 0, 99);

fn play(pad: &mut Touchpad, start: u64, packets: &[(i32, i32, u8)]) -> Vec<Report> {
    let packets: Vec<_> = packets.iter().map(|(x, y, w)| finger(*x, *y, *w)).collect();
    feed(pad, start, &packets)
}

fn line(from: (i32, i32), step: (i32, i32), width: u8) -> Vec<(i32, i32, u8)> {
    (0..30)
        .map(|i| (from.0 + i * step.0, from.1 + i * step.1, width))
        .collect()
}

#[test]
fn one_finger_moves_the_pointer() {
    let reports = play(&mut synaptics(), 0, &line((2000, 4000), (40, -20), 5));
    let x: i32 = reports.iter().map(|r| i32::from(r.x)).sum();
    let y: i32 = reports.iter().map(|r| i32::from(r.y)).sum();
    assert!((100..300).contains(&x) && (50..150).contains(&y), "{x} {y}");
    assert!(reports.iter().all(|r| r.wheel == 0 && r.buttons == 0));
}

#[test]
fn two_fingers_and_the_edge_scroll() {
    // Fingers go up, so the page does too, and shows what is below.
    let two = play(&mut synaptics(), 0, &line((3000, 2000), (0, 60), 0));
    let edge = play(&mut synaptics(), 0, &line((5300, 2000), (0, 60), 5));
    assert!(two.iter().all(|r| r.wheel < 0 && (r.x, r.y) == (0, 0)) && two.len() > 5);
    assert!(edge.iter().all(|r| r.wheel > 0 && (r.x, r.y) == (0, 0)) && edge.len() > 5);
}

#[test]
fn the_last_finger_does_not_move_the_pointer() {
    let mut pad = synaptics();
    play(&mut pad, 0, &line((3000, 2000), (0, 30), 0));
    assert!(play(&mut pad, 400, &line((2500, 2500), (40, 0), 5)).is_empty());
}

#[test]
fn taps_click() {
    for (width, button) in [(5, LEFT), (0, RIGHT)] {
        let mut pad = synaptics();
        let mut reports = play(&mut pad, 0, &[(3000, 3000, width), (3000, 3000, width), UP]);
        assert!(pad.waits());
        pad.tick(1000, &mut |report| reports.push(report));
        let buttons: Vec<u8> = reports.iter().map(|r| r.buttons).collect();
        assert_eq!(buttons, [button, 0]);
        assert!(!pad.waits());
    }
}

#[test]
fn a_tap_and_a_touch_drag() {
    let mut pad = synaptics();
    play(&mut pad, 0, &[(3000, 3000, 5), UP]);
    let reports = play(&mut pad, 100, &line((3000, 3000), (40, 0), 5));
    assert!(!reports.is_empty() && reports.iter().all(|r| r.buttons == LEFT));
    let end = play(&mut pad, 1000, &[UP]);
    assert_eq!(end, [Report::default()]);
}

#[test]
fn double_taps_click_twice() {
    let mut pad = synaptics();
    let mut reports = play(&mut pad, 0, &[(3000, 3000, 5), UP]);
    reports.extend(play(&mut pad, 100, &[(3000, 3000, 5), UP]));
    pad.tick(1000, &mut |report| reports.push(report));
    let buttons: Vec<u8> = reports.iter().map(|r| r.buttons).collect();
    assert_eq!(buttons, [LEFT, 0, LEFT, 0]);
}
