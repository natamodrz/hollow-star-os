#![no_std]
#![no_main]

//! System tray monochrome game controller indicator for Game Mode (`MSG_DESKTOP_GAME_STATE`).

use core::fmt::Write as _;

use libdelta::delta_abi::{
    DesktopPacket, IpcMessage, MSG_DESKTOP_GAME_STATE, SVC_DESKTOP, unpack_msg,
};
use libdelta::{port_call, service_lookup};
use libdelta_ui::client::{self, TrayEvent, TrayIcon, icon_to_argb};
use libdelta_ui::i18n::tr;
use libdelta_ui::icons;
use libdelta_ui::{Text, settings};

const ORDER: u64 = 45;
const ICON: usize = 18;

fn query_game_mode() -> Option<(u64, Text<64>)> {
    let port = service_lookup(SVC_DESKTOP).ok()?;
    let reply = port_call(port, &IpcMessage::new(MSG_DESKTOP_GAME_STATE)).ok()?;
    let pkt = unpack_msg::<DesktopPacket>(&reply)?;
    Some((pkt.arg, Text::from(pkt.text_str())))
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    let Ok(mut tray) = TrayIcon::new(ORDER) else {
        return 1;
    };
    let _ = settings::load();
    let mut pixels = [0u32; ICON * ICON];
    icon_to_argb(&icons::TRAY_GAMEPAD, ICON, &mut pixels);

    let mut last: Option<(u64, Text<64>)> = None;
    let mut force = true;

    loop {
        let state = query_game_mode();
        if force || state != last {
            last = state;
            force = false;
            match state {
                Some((flags, title)) if flags & 1 != 0 => {
                    let mut line = Text::<64>::default();
                    if !title.is_empty() {
                        let _ = write!(
                            line,
                            "{} ({})",
                            tr("Game mode: On", "Tryb gry: Włączony"),
                            &*title
                        );
                    } else {
                        line.push_str(tr("Game mode: On", "Tryb gry: Włączony"));
                    }
                    let cfg = tr("General settings", "Ustawienia ogólne");
                    let _ =
                        tray.update(Some((&pixels, ICON as u32, ICON as u32)), "", &[&line, cfg]);
                }
                _ => {
                    let _ = tray.hide();
                }
            }
        }
        match tray.event(1000) {
            Some(TrayEvent::SessionEnd) => return 0,
            Some(TrayEvent::Settings) => {
                let _ = settings::load();
                force = true;
            }
            Some(TrayEvent::Menu(1)) => {
                let _ = client::open_path(0, "Settings:General");
            }
            _ => {}
        }
    }
}
