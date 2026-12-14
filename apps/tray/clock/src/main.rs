#![no_std]
#![no_main]

//! System tray clock and automatic SNTP synchronization daemon.

use core::fmt::Write as _;

use libdelta::delta_abi::{NET_OFF, errno};
use libdelta::{clock, fs, spawn_elf_with, try_wait_pid, uptime_ms};
use libdelta_ui::client::{self, TrayEvent, TrayIcon};
use libdelta_ui::i18n::tr;
use libdelta_ui::{Text, settings};

const ORDER: u64 = 10;
const NTP_INTERVAL_MS: u64 = 4 * 3600 * 1000;
const NTP_RETRY_MS: u64 = 10 * 60 * 1000;
const NET_POLL_MS: u64 = 3000;

struct State {
    tz: Text<32>,
    ntp_auto: bool,
    ntp_server: Text<64>,
    ntp_pid: Option<usize>,
    ntp_next_ms: u64,
    ntp_had_ip: bool,
    last_net_ms: u64,
    shown: Option<(u16, u8, u8, u8, u8)>,
    force_draw: bool,
}

impl State {
    fn new() -> Self {
        let mut s = Self {
            tz: Text::from("UTC"),
            ntp_auto: true,
            ntp_server: Text::from(settings::DEFAULT_NTP_SERVER),
            ntp_pid: None,
            ntp_next_ms: 0,
            ntp_had_ip: false,
            last_net_ms: 0,
            shown: None,
            force_draw: true,
        };
        s.reload_settings();
        s
    }

    fn reload_settings(&mut self) {
        let cfg = settings::load();
        let was_ntp = self.ntp_auto;
        self.ntp_auto = settings::get(&cfg, "ntp") != Some("0");
        let new_server = Text::from(settings::ntp_server(&cfg));
        if (!was_ntp && self.ntp_auto) || (self.ntp_auto && new_server != self.ntp_server) {
            self.ntp_next_ms = 0;
        }
        self.ntp_server = new_server;
        self.tz = Text::from(settings::timezone(&cfg));
        self.force_draw = true;
    }

    fn sync_ui(&mut self, tray: &mut TrayIcon) {
        let time = clock().map(|t| settings::local_time(t, &self.tz));
        let key = time.map(|t| (t.year, t.month, t.day, t.hour, t.minute));
        if !self.force_draw && key == self.shown {
            return;
        }
        self.shown = key;
        self.force_draw = false;
        let Some(t) = time else {
            let _ = tray.hide();
            return;
        };
        let mut label = Text::<24>::default();
        let _ = write!(
            label,
            "{:02}:{:02}   {:02}.{:02}",
            t.hour, t.minute, t.day, t.month
        );
        let mut date = Text::<24>::default();
        let _ = write!(date, "{:02}.{:02}.{}", t.day, t.month, t.year);
        let open_cfg = tr("Clock settings", "Ustawienia zegara");
        let _ = tray.update(None, &label, &[&date, open_cfg]);
    }

    fn check_ntp(&mut self, now: u64) {
        let Some(pid) = self.ntp_pid else { return };
        match try_wait_pid(pid) {
            Err(errno::EAGAIN | errno::EPERM) => {}
            Ok(0) => {
                self.ntp_pid = None;
                self.ntp_next_ms = now + NTP_INTERVAL_MS;
                self.force_draw = true;
            }
            _ => {
                self.ntp_pid = None;
                self.ntp_next_ms = now + NTP_RETRY_MS;
            }
        }
    }

    fn maybe_start_ntp(&mut self, now: u64) {
        if now < self.last_net_ms + NET_POLL_MS {
            return;
        }
        self.last_net_ms = now;
        let network = libdelta::net::status().ok();
        let has_ip = network.is_some_and(|n| n.address != [0; 4] && n.mode != NET_OFF);
        if !has_ip {
            self.ntp_had_ip = false;
            return;
        }
        if self.ntp_auto && self.ntp_pid.is_none() && (!self.ntp_had_ip || now >= self.ntp_next_ms)
        {
            let Ok(elf) = fs::read("/system/bin/nettools") else {
                self.ntp_next_ms = now + NTP_RETRY_MS;
                self.ntp_had_ip = true;
                return;
            };
            let mut args = [0u8; 96];
            let prefix = b"nettools\0ntp\0--quiet\0";
            let srv = self.ntp_server.as_bytes();
            let len = prefix.len() + srv.len().min(args.len() - prefix.len() - 3);
            args[..prefix.len()].copy_from_slice(prefix);
            args[prefix.len()..len].copy_from_slice(&srv[..len - prefix.len()]);
            match spawn_elf_with("ntp", &elf, &args[..len + 3]) {
                Ok(pid) => {
                    self.ntp_pid = Some(pid);
                    self.ntp_next_ms = now + NTP_INTERVAL_MS;
                }
                Err(_) => self.ntp_next_ms = now + NTP_RETRY_MS,
            }
        }
        self.ntp_had_ip = true;
    }
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    let Ok(mut tray) = TrayIcon::new(ORDER) else {
        return 1;
    };
    let mut state = State::new();
    loop {
        let now = uptime_ms();
        state.check_ntp(now);
        state.maybe_start_ntp(now);
        state.sync_ui(&mut tray);
        match tray.event(1000) {
            Some(TrayEvent::SessionEnd) => return 0,
            Some(TrayEvent::Settings) => state.reload_settings(),
            Some(TrayEvent::Menu(1)) => {
                let _ = client::open_path(0, "Settings:Clock");
            }
            _ => {}
        }
    }
}
