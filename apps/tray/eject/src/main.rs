#![no_std]
#![no_main]

//! System tray removable media and CD/DVD eject daemon.

use core::fmt::Write as _;

use libdelta::delta_abi::{
    LAUNCH_NOTICE, MSG_SD_INFO, SD_INFO_DISC, SVC_BLK, SdIoPacket, pack_msg, unpack_msg,
};
use libdelta::{fs, port_call, println, service_lookup};
use libdelta_ui::client::{self, TrayEvent, TrayIcon, icon_to_argb};
use libdelta_ui::i18n::tr;
use libdelta_ui::icons;
use libdelta_ui::{Text, settings};

const ORDER: u64 = 50;
const ICON: usize = 18;
const MOST_REMOVABLE: usize = 6;

struct State {
    removable: ([(Text<16>, Text<40>); MOST_REMOVABLE], usize),
    has_cd: Option<bool>,
}

impl State {
    fn new() -> Self {
        Self {
            removable: ([(Text::default(), Text::default()); MOST_REMOVABLE], 0),
            has_cd: None,
        }
    }

    fn find_removable(&mut self) {
        let mut found = ([(Text::default(), Text::default()); MOST_REMOVABLE], 0);
        let _ = fs::disks(|disk| {
            if fs::can_eject(disk.path)
                && let Some(place) = found.0.get_mut(found.1)
            {
                let name = match disk.name {
                    "" if fs::is_disc(disk.path) => tr("Disc", "Płyta"),
                    "" => tr("USB disk", "Dysk USB"),
                    name => name,
                };
                *place = (Text::from(disk.path), Text::from(name));
                found.1 += 1;
            }
        });
        self.removable = found;
    }

    fn has_cd_drive(&mut self) -> bool {
        if let Some(has) = self.has_cd {
            return has;
        }
        let Ok(blk) = service_lookup(SVC_BLK) else {
            return false;
        };
        let mut found = false;
        for number in 0..8 {
            let packet = SdIoPacket {
                lba: 0,
                shm_id: 0,
                count: 0,
                status: number,
            };
            let Ok(reply) = port_call(blk, &pack_msg(MSG_SD_INFO, &packet)) else {
                break;
            };
            let Some(info) = unpack_msg::<SdIoPacket>(&reply) else {
                break;
            };
            if info.status != 0 {
                break;
            }
            if info.shm_id & SD_INFO_DISC != 0 {
                found = true;
                break;
            }
        }
        self.has_cd = Some(found);
        found
    }

    fn open_tray(&mut self) {
        self.find_removable();
        let (list, count) = self.removable;
        let path = list[..count]
            .iter()
            .find(|(path, _)| fs::is_disc(path))
            .map_or("/dev/cd", |(path, _)| &**path);
        if let Err(code) = fs::eject(path) {
            println!("[tray-eject] {path} tray did not open: error {code}");
        }
        self.find_removable();
    }

    fn eject(&mut self, index: Option<usize>) {
        if index.is_none() && self.has_cd_drive() {
            return self.open_tray();
        }
        self.find_removable();
        let (list, count) = self.removable;
        let list = &list[..count];
        let disc = list.iter().position(|(path, _)| fs::is_disc(path));
        let Some((path, name)) = index
            .or(disc)
            .or((count > 0).then_some(0))
            .and_then(|i| list.get(i))
        else {
            return;
        };
        match fs::eject(path) {
            Ok(()) if !fs::is_disc(path) => {
                let mut text = Text::<96>::default();
                let _ = write!(
                    text,
                    "{} {}",
                    tr("You can unplug now:", "Możesz już odłączyć:"),
                    &**name
                );
                let _ = client::open_path(LAUNCH_NOTICE, &text);
            }
            Ok(()) => {}
            Err(code) => println!("[tray-eject] {} was not taken out: error {code}", &**path),
        }
        self.find_removable();
    }

    fn sync_ui(&mut self, tray: &mut TrayIcon, pixels: &[u32]) {
        let has_cd = self.has_cd_drive();
        let count = self.removable.1;
        if !has_cd && count == 0 {
            let _ = tray.hide();
            return;
        }
        let mut lines: [Text<48>; MOST_REMOVABLE + 2] = [Text::default(); MOST_REMOVABLE + 2];
        let mut n = 0usize;
        for (i, (_, name)) in self.removable.0[..count].iter().enumerate() {
            let _ = write!(lines[n], "{} {}", tr("Eject", "Wysuń"), &**name);
            if !has_cd && i == 0 {
                let _ = write!(lines[n], "\tSuper+E");
            }
            n += 1;
        }
        if has_cd {
            lines[n] = Text::from(tr(
                "Open the drive tray\tSuper+E",
                "Otwórz tacę napędu\tSuper+E",
            ));
            n += 1;
        }
        lines[n] = Text::from(tr("Disks", "Dyski"));
        n += 1;
        let mut refs = [""; MOST_REMOVABLE + 2];
        for i in 0..n {
            refs[i] = &lines[i];
        }
        let _ = tray.update(Some((pixels, ICON as u32, ICON as u32)), "", &refs[..n]);
    }
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    let Ok(mut tray) = TrayIcon::new(ORDER) else {
        return 1;
    };
    let _ = settings::load();
    let mut pixels = [0u32; ICON * ICON];
    icon_to_argb(&icons::TRAY_EJECT, ICON, &mut pixels);
    let mut state = State::new();
    let mut last_sig: Option<(bool, usize)> = None;
    let mut force = true;

    loop {
        let has_cd = state.has_cd_drive();
        state.find_removable();
        let sig = (has_cd, state.removable.1);
        if force || Some(sig) != last_sig {
            last_sig = Some(sig);
            force = false;
            state.sync_ui(&mut tray, &pixels);
        }
        match tray.event(3000) {
            Some(TrayEvent::SessionEnd) => return 0,
            Some(TrayEvent::Settings) => {
                let _ = settings::load();
                force = true;
            }
            Some(TrayEvent::SuperLetter('e')) => {
                state.eject(None);
                force = true;
            }
            Some(TrayEvent::Menu(i)) => {
                let count = state.removable.1;
                if i < count {
                    state.eject(Some(i));
                    force = true;
                } else if state.has_cd_drive() && i == count {
                    state.open_tray();
                    force = true;
                } else {
                    let _ = client::open_path(0, "Disks");
                }
            }
            _ => {}
        }
    }
}
