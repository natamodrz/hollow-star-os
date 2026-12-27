#![no_std]
#![no_main]

//! Brightness of the built-in screen in the system tray. Every account has its own. The program
//! stays hidden on computers whose BIOS cannot change it.

use core::fmt::Write as _;

use libdelta::delta_abi::power::{
    BRIGHTNESS_ASK, BRIGHTNESS_DOWN, BRIGHTNESS_SET, BRIGHTNESS_UP, BrightnessPacket,
    MSG_POWER_BRIGHTNESS,
};
use libdelta::delta_abi::{SVC_POWER, pack_msg, unpack_msg};
use libdelta::{port_call, service_lookup};
use libdelta_ui::client::{TrayEvent, TrayIcon, icon_to_argb};
use libdelta_ui::i18n::tr;
use libdelta_ui::{Text, icons, settings};

const ORDER: u64 = 35;
const ICON: usize = 18;
/// Name of the setting.
const SAVED: &str = "bright";

/// Changes the brightness and returns the new one in percent, if this computer can do that.
fn brightness(change: u8, percent: u8) -> Option<u8> {
    let ask = BrightnessPacket {
        change,
        percent,
        ..BrightnessPacket::default()
    };
    let port = service_lookup(SVC_POWER).ok()?;
    let reply = port_call(port, &pack_msg(MSG_POWER_BRIGHTNESS, &ask)).ok()?;
    let now = unpack_msg::<BrightnessPacket>(&reply)?.percent;
    (now > 0).then_some(now)
}

fn saved() -> Option<u8> {
    let settings = settings::load();
    settings::get(&settings, SAVED).and_then(|percent| percent.parse().ok())
}

fn save(percent: u8) {
    if saved() != Some(percent) {
        let mut number = Text::<8>::default();
        let _ = write!(number, "{percent}");
        let _ = settings::save(&settings::set(&settings::load(), SAVED, &number));
    }
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    let Ok(mut tray) = TrayIcon::new(ORDER) else {
        return 1;
    };
    let mut wanted = saved();
    let mut pixels = [0u32; ICON * ICON];
    icon_to_argb(&icons::TRAY_SUN, ICON, &mut pixels);
    // What the tray shows.
    let mut shown = None;
    loop {
        let mut now = brightness(BRIGHTNESS_ASK, 0);
        // The driver starts late.
        if now.is_some()
            && let Some(percent) = wanted.take()
        {
            now = brightness(BRIGHTNESS_SET, percent);
        }
        if now != shown {
            shown = now;
            let _ = match now {
                Some(percent) => {
                    let mut label = Text::<8>::default();
                    let _ = write!(label, "{percent}%");
                    let mut line = Text::<40>::default();
                    let _ = write!(line, "{} {percent}%", tr("Brightness", "Jasność"));
                    let icon = Some((&pixels[..], ICON as u32, ICON as u32));
                    let brighter = tr("Brighter", "Jaśniej");
                    let darker = tr("Darker", "Ciemniej");
                    tray.update(icon, &label, &[&line, brighter, darker])
                }
                None => tray.hide(),
            };
        }
        match tray.event(3000) {
            Some(TrayEvent::SessionEnd) => return 0,
            Some(TrayEvent::Settings) => {
                settings::load();
                shown = None;
            }
            Some(TrayEvent::Brightness(percent)) => save(percent),
            Some(TrayEvent::Menu(1)) => drop(brightness(BRIGHTNESS_UP, 0)),
            Some(TrayEvent::Menu(2)) => drop(brightness(BRIGHTNESS_DOWN, 0)),
            _ => {}
        }
    }
}
