use super::*;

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

/// Sends a packet every 12 ms and returns the reports.
fn play(pad: &mut Touchpad, start: u64, packets: &[(i32, i32, u8)]) -> Vec<Report> {
    let mut reports = Vec::new();
    for (time, (x, y, width)) in (start..).step_by(12).zip(packets) {
        let packet = finger(*x, *y, *width);
        assert!(packet.iter().enumerate().all(|(i, byte)| fits(*byte, i)));
        pad.packet(packet, time, &mut |report| reports.push(report));
    }
    reports
}

fn line(from: (i32, i32), step: (i32, i32), width: u8) -> Vec<(i32, i32, u8)> {
    (0..30)
        .map(|i| (from.0 + i * step.0, from.1 + i * step.1, width))
        .collect()
}

#[test]
fn one_finger_moves_the_pointer() {
    let reports = play(
        &mut Touchpad::default(),
        0,
        &line((2000, 4000), (40, -20), 5),
    );
    let x: i32 = reports.iter().map(|r| i32::from(r.x)).sum();
    let y: i32 = reports.iter().map(|r| i32::from(r.y)).sum();
    assert!((100..300).contains(&x) && (50..150).contains(&y), "{x} {y}");
    assert!(reports.iter().all(|r| r.wheel == 0 && r.buttons == 0));
}

#[test]
fn two_fingers_and_the_edge_scroll() {
    // Fingers go up, so the page does too, and shows what is below.
    let two = play(&mut Touchpad::default(), 0, &line((3000, 2000), (0, 60), 0));
    let edge = play(&mut Touchpad::default(), 0, &line((5300, 2000), (0, 60), 5));
    assert!(two.iter().all(|r| r.wheel < 0 && (r.x, r.y) == (0, 0)) && two.len() > 5);
    assert!(edge.iter().all(|r| r.wheel > 0 && (r.x, r.y) == (0, 0)) && edge.len() > 5);
}

#[test]
fn the_last_finger_does_not_move_the_pointer() {
    let mut pad = Touchpad::default();
    play(&mut pad, 0, &line((3000, 2000), (0, 30), 0));
    assert!(play(&mut pad, 400, &line((2500, 2500), (40, 0), 5)).is_empty());
}

#[test]
fn taps_click() {
    for (width, button) in [(5, LEFT), (0, RIGHT)] {
        let mut pad = Touchpad::default();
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
    let mut pad = Touchpad::default();
    play(&mut pad, 0, &[(3000, 3000, 5), UP]);
    let reports = play(&mut pad, 100, &line((3000, 3000), (40, 0), 5));
    assert!(!reports.is_empty() && reports.iter().all(|r| r.buttons == LEFT));
    let end = play(&mut pad, 1000, &[UP]);
    assert_eq!(end, [Report::default()]);
}

#[test]
fn double_taps_click_twice() {
    let mut pad = Touchpad::default();
    let mut reports = play(&mut pad, 0, &[(3000, 3000, 5), UP]);
    reports.extend(play(&mut pad, 100, &[(3000, 3000, 5), UP]));
    pad.tick(1000, &mut |report| reports.push(report));
    let buttons: Vec<u8> = reports.iter().map(|r| r.buttons).collect();
    assert_eq!(buttons, [LEFT, 0, LEFT, 0]);
}
