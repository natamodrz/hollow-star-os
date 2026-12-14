#![no_std]
#![no_main]

//! System tray network status daemon.

use core::fmt::Write as _;

use libdelta_ui::client::{self, TrayEvent, TrayIcon, icon_to_argb};
use libdelta_ui::i18n::tr;
use libdelta_ui::icons;
use libdelta_ui::{Text, settings};

const ORDER: u64 = 30;
const ICON: usize = 18;

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    let Ok(mut tray) = TrayIcon::new(ORDER) else {
        return 1;
    };
    let _ = settings::load();
    let mut pixels = [0u32; ICON * ICON];
    let mut last: Option<(u8, [u8; 4])> = None;
    let mut force = true;

    loop {
        let net = libdelta::net::status().ok();
        let key = net.map(|n| (n.link, n.address));
        if force || key != last {
            last = key;
            force = false;
            match net {
                Some(n) => {
                    let online = n.link != 0 && n.address != [0; 4];
                    let icon = if online {
                        &icons::TRAY_WIRED
                    } else {
                        &icons::TRAY_OFFLINE
                    };
                    icon_to_argb(icon, ICON, &mut pixels);
                    let mut line = Text::<40>::default();
                    if n.link == 0 {
                        line.push_str(tr("Cable not connected", "Kabel nie jest podłączony"));
                    } else if n.address == [0; 4] {
                        line.push_str(tr("Waiting for an address", "Czekam na adres"));
                    } else {
                        let [a, b, c, d] = n.address;
                        let _ = write!(line, "{} {a}.{b}.{c}.{d}", tr("Address", "Adres"));
                    }
                    let cfg = tr("Network settings", "Ustawienia sieci");
                    let tools = tr("Network tools", "Narzędzia sieciowe");
                    let _ = tray.update(
                        Some((&pixels, ICON as u32, ICON as u32)),
                        "",
                        &[&line, cfg, tools],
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
            Some(TrayEvent::Menu(1)) => {
                let _ = client::open_path(0, "Settings:Network");
            }
            Some(TrayEvent::Menu(2)) => {
                let _ = client::open_path(0, "Network");
            }
            _ => {}
        }
    }
}
