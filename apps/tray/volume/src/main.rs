#![no_std]
#![no_main]

//! System tray audio volume control daemon.

use core::fmt::Write as _;

use libdelta::delta_abi::{
    AudioPacket, IpcMessage, MSG_AUDIO_SET_VOL, MSG_SOUND_SETTINGS, SVC_AUDIO, SVC_SOUNDS,
    VOLUME_DOWN, VOLUME_MUTE, VOLUME_UP, pack_msg,
};
use libdelta::{port_call, port_send, service_lookup};
use libdelta_ui::client::{self, TrayEvent, TrayIcon, icon_to_argb};
use libdelta_ui::i18n::tr;
use libdelta_ui::icons;
use libdelta_ui::{Text, settings};

const ORDER: u64 = 40;
const ICON: usize = 18;

fn saved_volume() -> u8 {
    let cfg = settings::load();
    settings::get(&cfg, "vol")
        .and_then(|v| v.parse::<u8>().ok())
        .unwrap_or(50)
        .min(100)
}

fn apply_volume(which: u8, unmuted: &mut i32) -> u8 {
    let old = settings::load();
    let volume = settings::get(&old, "vol")
        .and_then(|v| v.parse::<i32>().ok())
        .unwrap_or(50)
        .clamp(0, 100);
    let new = match which {
        VOLUME_MUTE if volume > 0 => {
            *unmuted = volume;
            0
        }
        VOLUME_MUTE => *unmuted,
        VOLUME_DOWN => (volume - 5).max(0),
        VOLUME_UP => (volume + 5).min(100),
        _ => volume,
    };
    let mut request = AudioPacket::EMPTY;
    request.volume = new as u8;
    if let Ok(audio) = service_lookup(SVC_AUDIO) {
        let _ = port_call(audio, &pack_msg(MSG_AUDIO_SET_VOL, &request));
    }
    let mut num = Text::<8>::default();
    let _ = write!(num, "{new}");
    let _ = settings::save(&settings::set(&old, "vol", &num));
    if let Ok(port) = service_lookup(SVC_SOUNDS) {
        let _ = port_send(port, &IpcMessage::new(MSG_SOUND_SETTINGS));
    }
    let _ = client::settings_changed();
    new as u8
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    let Ok(mut tray) = TrayIcon::new(ORDER) else {
        return 1;
    };
    let _ = settings::load();
    let mut pixels = [0u32; ICON * ICON];
    let mut unmuted = 50i32;
    let mut last: Option<u8> = None;
    let mut force = true;

    loop {
        let volume = service_lookup(SVC_AUDIO).ok().map(|_| saved_volume());
        if force || volume != last {
            last = volume;
            force = false;
            match volume {
                Some(vol) => {
                    let icon = if vol == 0 {
                        &icons::TRAY_MUTE
                    } else {
                        &icons::TRAY_SOUND
                    };
                    icon_to_argb(icon, ICON, &mut pixels);
                    let mut label = Text::<8>::default();
                    let _ = write!(label, "{vol}%");
                    let mut line = Text::<40>::default();
                    let _ = write!(line, "{} {vol}%", tr("Volume", "Głośność"));
                    let louder = tr("Louder\t+5%", "Głośniej\t+5%");
                    let quieter = tr("Quieter\t−5%", "Ciszej\t−5%");
                    let mute = if vol == 0 {
                        tr("Sound on", "Włącz dźwięk")
                    } else {
                        tr("Mute", "Wycisz")
                    };
                    let cfg = tr("Sound settings", "Ustawienia dźwięku");
                    let _ = tray.update(
                        Some((&pixels, ICON as u32, ICON as u32)),
                        &label,
                        &[&line, louder, quieter, mute, cfg],
                    );
                }
                None => {
                    let _ = tray.hide();
                }
            }
        }
        match tray.event(3000) {
            Some(TrayEvent::SessionEnd) => return 0,
            Some(TrayEvent::Settings) => {
                let _ = settings::load();
                force = true;
            }
            Some(TrayEvent::Volume(which)) => {
                let vol = apply_volume(which, &mut unmuted);
                last = Some(vol);
                force = true;
            }
            Some(TrayEvent::Menu(1)) => {
                let vol = apply_volume(VOLUME_UP, &mut unmuted);
                last = Some(vol);
                force = true;
            }
            Some(TrayEvent::Menu(2)) => {
                let vol = apply_volume(VOLUME_DOWN, &mut unmuted);
                last = Some(vol);
                force = true;
            }
            Some(TrayEvent::Menu(3)) => {
                let vol = apply_volume(VOLUME_MUTE, &mut unmuted);
                last = Some(vol);
                force = true;
            }
            Some(TrayEvent::Menu(4)) => {
                let _ = client::open_path(0, "Settings:Sounds");
            }
            _ => {}
        }
    }
}
