#![no_std]
#![no_main]

//! Looks for a newer Hollow Star OS every 1, 2 or 4 hours (`update_check` in the settings), and tells
//! an administrator with a notification that has the buttons Install and Remind me later. It only
//! asks for the version; Update downloads, checks and installs.

use core::fmt::Write;

#[path = "../../../utilities/nettools/src/https.rs"]
#[allow(dead_code, reason = "shared with wget, which uses all of it")]
mod https;
#[path = "../../../utilities/update/src/source.rs"]
#[allow(dead_code, reason = "shared with Update, which uses all of it")]
mod source;

use libdelta::delta_abi::{NOTIFY_OK, errno};
use libdelta::{Shm, fs, net, println, uptime_ms};
use libdelta_ui::client::{self, TrayEvent, TrayIcon};
use libdelta_ui::i18n::tr;
use libdelta_ui::{Text, settings};
use vfs_core::releases::{self, Schedule, Version};

/// Largest answer. The list of ten releases has about 200 KB.
const LARGEST: usize = 1 << 20;
const SHOWN_MS: u64 = 15_000;

struct Memory {
    data: Shm,
    len: usize,
}

impl https::Sink for Memory {
    fn begin(&mut self, _length: Option<usize>) -> Result<(), isize> {
        self.len = 0;
        Ok(())
    }

    fn save(&mut self, part: &[u8]) -> Result<(), isize> {
        let place = self.data.get_mut(self.len..self.len + part.len());
        place.ok_or(errno::ENOMEM)?.copy_from_slice(part);
        self.len += part.len();
        Ok(())
    }
}

fn fetch(url: &str) -> Result<Memory, https::Failure> {
    let data = Shm::new(LARGEST).map_err(https::Failure::Code)?;
    let mut sink = Memory { data, len: 0 };
    if url.starts_with("https://") {
        let options = https::Options {
            check: true,
            roots: https::ROOTS,
        };
        https::fetch(url, options, &mut sink, &mut |_, _| {})?;
    } else {
        net::http_get(url, |_, part| https::Sink::save(&mut sink, part))?;
    }
    Ok(sink)
}

/// The newest version on the network.
fn newest() -> Option<Version> {
    let mut url = Text::<200>::from(source::RELEASES);
    let own = source::address();
    if let Some(own) = &own {
        url = Text::from(own.trim_end_matches('/'));
        url.push_str("/version");
    }
    let answer = fetch(&url)
        .inspect_err(|failure| println!("[tray-update] {}: {failure:?}", &*url))
        .ok()?;
    let text = core::str::from_utf8(&answer.data[..answer.len]).ok()?;
    match own {
        Some(_) => Version::find(text),
        None => releases::newest(text, source::wants_tests()).map(|found| found.0),
    }
}

fn tell(version: Version, current: Version, is_incomplete: bool) {
    let mut body = Text::<160>::default();
    let _ = write!(
        body,
        "Hollow Star OS {} ({} {})",
        &*source::version_text(version),
        tr("you have", "masz"),
        &*source::version_text(current)
    );
    let title = if is_incomplete {
        tr("Files of the system are missing", "Brakuje plików systemu")
    } else {
        tr("An update is available", "Dostępna aktualizacja")
    };
    let actions = [
        tr("Install", "Zainstaluj"),
        tr("Remind me later", "Przypomnij później"),
    ];
    println!("[tray-update] {} is newer", &*source::version_text(version));
    if let Err(code) = client::notify_ask(title, &body, NOTIFY_OK, SHOWN_MS, &actions) {
        println!("[tray-update] no notification: error {code}");
    }
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    // Only administrators may install updates.
    if !fs::session().is_some_and(|session| session.admin) {
        return 0;
    }
    let Ok(mut tray) = TrayIcon::new(60) else {
        return 1;
    };
    let current = source::current();
    let is_incomplete = source::is_incomplete();
    let newer_than = source::newer_than(current, is_incomplete);
    let mut plan = Schedule::new(uptime_ms());
    plan.set(settings::get(&settings::load(), "update_check"));
    loop {
        let wait = plan.wait(uptime_ms());
        match tray.event(wait.unwrap_or(u64::MAX).clamp(1, 60_000)) {
            Some(TrayEvent::SessionEnd) => return 0,
            Some(TrayEvent::Settings) => {
                plan.set(settings::get(&settings::load(), "update_check"));
            }
            Some(TrayEvent::Notice(0)) => {
                if let Err(code) = client::open_path(0, "Update:install") {
                    println!("[tray-update] Update did not start: error {code}");
                }
            }
            Some(TrayEvent::Notice(_)) => plan.later(uptime_ms()),
            _ => {}
        }
        if plan.wait(uptime_ms()) != Some(0) {
            continue;
        }
        // A live system has nothing to update.
        let offered = match source::is_installed() || source::is_vm() {
            true if net::status().is_ok_and(|n| n.link != 0) => newest(),
            true => None,
            false => return 0,
        };
        match offered {
            Some(version) if plan.found(uptime_ms(), version, newer_than) => {
                tell(version, current, is_incomplete);
            }
            Some(_) => {}
            None => plan.failed(uptime_ms()),
        }
    }
}
