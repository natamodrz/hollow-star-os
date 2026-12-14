#![no_std]
#![no_main]

//! System tray battery status and low-battery warning daemon.

use core::fmt::Write as _;

use libdelta::delta_abi::power::{
    MSG_POWER_STATUS, POWER_FLAG_CHARGING, POWER_FLAG_EXTERNAL, PowerStatusPacket,
};
use libdelta::delta_abi::{IpcMessage, LAUNCH_WARNING, SVC_POWER, unpack_msg};
use libdelta::{port_call, service_lookup};
use libdelta_ui::client::{self, TrayEvent, TrayIcon};
use libdelta_ui::i18n::tr;
use libdelta_ui::icons;
use libdelta_ui::{OK_GREEN, TEXT, Text, WARN_RED, settings};

const ORDER: u64 = 20;
const ICON_W: usize = 29;
const ICON_H: usize = 16;

fn poll_battery() -> Option<PowerStatusPacket> {
    let port = service_lookup(SVC_POWER).ok()?;
    let reply = port_call(port, &IpcMessage::new(MSG_POWER_STATUS)).ok()?;
    unpack_msg::<PowerStatusPacket>(&reply).filter(|b| b.present != 0)
}

fn put_px(buf: &mut [u32], x: i32, y: i32, argb: u32) {
    if x < 0 || y < 0 || x >= ICON_W as i32 || y >= ICON_H as i32 {
        return;
    }
    let idx = y as usize * ICON_W + x as usize;
    let a = argb >> 24;
    if a == 255 {
        buf[idx] = argb;
    } else if a > 0 {
        let dst = buf[idx];
        let da = dst >> 24;
        if da == 0 {
            buf[idx] = argb;
        } else {
            let inv = 255 - a;
            let r = (((argb >> 16) & 0xFF) * a + ((dst >> 16) & 0xFF) * inv) / 255;
            let g = (((argb >> 8) & 0xFF) * a + ((dst >> 8) & 0xFF) * inv) / 255;
            let b = ((argb & 0xFF) * a + (dst & 0xFF) * inv) / 255;
            let oa = (a + da * inv / 255).min(255);
            buf[idx] = (oa << 24) | (r << 16) | (g << 8) | b;
        }
    }
}

fn fill_rect(buf: &mut [u32], x: i32, y: i32, w: i32, h: i32, rgb: u32) {
    let argb = 0xFF00_0000 | (rgb & 0x00FF_FFFF);
    for py in y..y + h {
        for px in x..x + w {
            put_px(buf, px, py, argb);
        }
    }
}

fn render_battery(battery: &PowerStatusPacket, buf: &mut [u32; ICON_W * ICON_H]) {
    buf.fill(0);
    const LOW: u8 = 15;
    let connected = battery.flags & (POWER_FLAG_EXTERNAL | POWER_FLAG_CHARGING) != 0;
    let color = match battery.percent {
        _ if connected => OK_GREEN,
        0..=LOW => WARN_RED,
        _ => TEXT,
    };
    let border = 0xFF00_0000 | (TEXT & 0x00FF_FFFF);
    // 25x13 rounded outline at (0, 2)
    let (cx, cy, cw, ch) = (0, 2, 25, 13);
    for px in cx + 2..cx + cw - 2 {
        put_px(buf, px, cy, border);
        put_px(buf, px, cy + ch - 1, border);
    }
    for py in cy + 2..cy + ch - 2 {
        put_px(buf, cx, py, border);
        put_px(buf, cx + cw - 1, py, border);
    }
    for (dx, dy) in [(1, 1), (cw - 2, 1), (1, ch - 2), (cw - 2, ch - 2)] {
        put_px(buf, cx + dx, cy + dy, border);
    }
    // Nub 2x5 at (26, 6)
    fill_rect(buf, cx + cw + 1, cy + 4, 2, 5, TEXT);
    // Charge bar
    let fill_w = ((cw - 6) * i32::from(battery.percent) / 100).max(2);
    fill_rect(buf, cx + 3, cy + 3, fill_w, ch - 6, color);
    // Charging bolt (15px) centered if charging
    if battery.flags & POWER_FLAG_CHARGING != 0 {
        const SIZE: i32 = 15;
        let ox = cx + (cw - SIZE) / 2;
        let oy = 1;
        let pixels = icons::CHARGING.pixels(SIZE);
        for (i, &[r, g, b, a]) in pixels.iter().enumerate() {
            if a > 0 {
                let px = ox + (i as i32 % SIZE);
                let py = oy + (i as i32 / SIZE);
                put_px(buf, px, py, u32::from_be_bytes([a, r, g, b]));
            }
        }
    }
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    let Ok(mut tray) = TrayIcon::new(ORDER) else {
        return 1;
    };
    let _ = settings::load();
    let mut icon = [0u32; ICON_W * ICON_H];
    let mut last: Option<(u8, u8)> = None;
    let mut warned = false;
    let mut force = true;

    loop {
        let battery = poll_battery();
        let key = battery.map(|b| (b.percent, b.flags));
        if force || key != last {
            last = key;
            force = false;
            match battery {
                Some(b) => {
                    render_battery(&b, &mut icon);
                    let mut label = Text::<8>::default();
                    let _ = write!(label, "{}%", b.percent);
                    let state = if b.flags & POWER_FLAG_CHARGING != 0 {
                        tr("charging", "ładuje się")
                    } else if b.flags & POWER_FLAG_EXTERNAL != 0 {
                        tr("plugged in", "podłączona")
                    } else {
                        tr("in use", "w użyciu")
                    };
                    let mut line = Text::<40>::default();
                    let _ = write!(line, "{} {}%, {state}", tr("Battery", "Bateria"), b.percent);
                    let cfg = tr("Power settings", "Ustawienia zasilania");
                    let _ = tray.update(
                        Some((&icon, ICON_W as u32, ICON_H as u32)),
                        &label,
                        &[&line, cfg],
                    );

                    const LOW: u8 = 10;
                    let powered = b.flags & (POWER_FLAG_CHARGING | POWER_FLAG_EXTERNAL) != 0;
                    if b.percent > LOW || powered {
                        warned = false;
                    } else if !warned {
                        let text = tr(
                            "The battery is almost empty. Plug in the charger.",
                            "Bateria jest prawie pusta. Podłącz ładowarkę.",
                        );
                        warned = client::open_path(LAUNCH_WARNING, text).is_ok();
                    }
                }
                None => {
                    warned = false;
                    let _ = tray.hide();
                }
            }
        }
        match tray.event(2000) {
            Some(TrayEvent::SessionEnd) => return 0,
            Some(TrayEvent::Settings) => {
                let _ = settings::load();
                force = true;
            }
            Some(TrayEvent::Menu(1)) => {
                let _ = client::open_path(0, "Settings:Power");
            }
            _ => {}
        }
    }
}
