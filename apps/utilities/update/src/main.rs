#![no_std]
#![no_main]

//! Update: puts a newer system from a USB stick or over the network on the installed disk.
//!
//! A stick made by `./delta.sh usb` (or `./delta.sh update-folder` on a web server) has
//! `version`, `sums` (SHA-256 digests), `grub.cfg`, `kernel-<arch>.elf`, and `system-<arch>.hspkg`
//! (updated `/system/tray/*`, `/system/bin/*` and `/system/etc/*`) and `apps-<arch>.hspkg` (the
//! programs, settings and extensions) and `share-<arch>.hspkg` (`/system/share`, since 0.7.157).
//! Each release on GitHub has the same files. Without an address of its own,
//! Update asks GitHub for the list of releases and takes the newest that has them.
//!
//! Every large read, write and hash runs in 256 KiB chunks with `yield_now()` and event pumping so
//! `vfsd` and the desktop stay responsive during an update. The new kernel is written to
//! `kernel-<arch>.new.elf`, read back and verified against `sums` before swapping atomically; the
//! previous kernel remains as `kernel-<arch>.old.elf` ("Previous version" in the boot menu).
//!
//! `sums` ends with a signature of Hollow Star OS (`tools/sign.py`), or of a key of the owner in
//! developer mode. Without one nothing is installed: whoever controls the server, the network or the
//! stick could put anything into the system. It has the digest of `version` too, so that nobody can
//! offer an old system with known faults as a new one.
//!
//! In Hollow Star VM the app starts the kernel from a file of its own. It gets the new one with
//! `MSG_HOST_KERNEL`, and keeps the old one too.

use core::fmt::Write;

#[allow(dead_code, reason = "shared with the command `update`")]
mod engine;
#[path = "../../nettools/src/https.rs"]
#[allow(dead_code, reason = "shared with wget, which uses all of it")]
mod https;
mod source;

use engine::{DOWNLOADS, Part, Screen, State, Update};
use libdelta::delta_abi::{KeyCode, POWER_CMD_REBOOT};
use libdelta::{Result, fs, net, println, reboot, uptime_ms};
use libdelta_ui::client::{self, Event, Window};
use libdelta_ui::i18n::tr;
use libdelta_ui::sound::{self, Sound};
use libdelta_ui::theme::{OK_GREEN, WARN_RED};
use libdelta_ui::{ACCENT, ACCENT_AMBER, Align, BG, MUTED, PANEL_ALT, Rect, TEXT, Text, font};
use source::{TESTS_FILE, address, version_text};

const WIDTH: i32 = 520;
const HEIGHT: i32 = 300;
const MARGIN: i32 = 20;
/// How often the progress is drawn.
const DRAW_MS: u64 = 120;

/// The window, with the bar under the message.
struct Picture<'w> {
    window: &'w mut Window,
    drawn: u64,
}

impl<'w> Picture<'w> {
    fn new(window: &'w mut Window) -> Self {
        Self { window, drawn: 0 }
    }
}

impl Screen for Picture<'_> {
    fn rest(&mut self) {
        // The desktop stays responsive while the update goes on.
        while self.window.event(0).is_some() {}
    }

    fn show(&mut self, line: &str, whole: usize, part: Part) {
        let now = uptime_ms();
        if self.drawn != 0 && now < self.drawn + DRAW_MS && part == Part::GoesOn {
            return;
        }
        self.drawn = now.max(1);
        let canvas = &mut self.window.canvas();
        let area = Rect::new(MARGIN, 172, WIDTH - 2 * MARGIN, 64);
        // Letters can reach a little above their line.
        canvas.fill(Rect::new(area.x, area.y - 6, area.w, area.h + 6), BG);
        canvas.text(&font::TEXT, area.x, area.y, line, TEXT);
        let bar = Rect::new(area.x, area.y + 28, area.w, 12);
        canvas.rounded(bar, 6, PANEL_ALT, 255);
        let filled = (bar.w as usize * whole / 1000) as i32;
        if filled > 0 {
            canvas.rounded(
                Rect::new(bar.x, bar.y, filled.max(12), bar.h),
                6,
                ACCENT,
                255,
            );
        }
        self.window.present();
    }
}

fn button() -> Rect {
    Rect::new(WIDTH - MARGIN - 170, HEIGHT - MARGIN - 36, 170, 36)
}

/// The box and the text for test versions.
fn tests_area() -> Rect {
    Rect::new(MARGIN, HEIGHT - MARGIN - 36, 270, 36)
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    match run() {
        Ok(()) => 0,
        Err(code) => {
            println!("Update ended: error {code}");
            1
        }
    }
}

fn run() -> Result<()> {
    let mut window = Window::open(
        tr("Update", "Aktualizacja"),
        WIDTH as usize,
        HEIGHT as usize,
    )?;
    let mut update = Update::new();
    // `Install` in the notification of `tray-update`: from the network, without more questions.
    let mut at_once = Window::argument().is_ok_and(|argument| &*argument == "install")
        && update.state != State::Live
        && net::status().is_ok_and(|n| n.link != 0);
    if at_once {
        update.state = State::Online;
    }
    loop {
        draw(&mut window, &update);
        at_once &= matches!(update.state, State::Online | State::Ready);
        let can_choose = update.state == State::Online && address().is_none();
        let wait = if at_once { 0 } else { 2000 };
        let pressed = match window.event(wait) {
            _ if at_once => true,
            Some(Event::Click { x, y, .. }) if can_choose && tests_area().contains(x, y) => {
                update.tests = !update.tests;
                let _ = fs::make_dir("/user/config");
                let _ = fs::write(TESTS_FILE, if update.tests { b"1" } else { b"0" });
                false
            }
            Some(Event::Key(KeyCode::Esc, _)) => return Ok(()),
            Some(Event::Key(KeyCode::Enter, _)) => true,
            Some(Event::Click { x, y, .. }) => button().contains(x, y),
            None if matches!(update.state, State::NoStick) => {
                // Waits for a stick.
                update.look();
                false
            }
            _ => false,
        };
        if !pressed {
            continue;
        }
        match update.state {
            State::Online => {
                draw_busy(&mut window);
                update.state = match update.download(&mut Picture::new(&mut window)) {
                    Ok(true) => State::Ready,
                    Ok(false) => State::Current,
                    Err(why) => State::Failed(why),
                };
            }
            State::Ready => {
                draw_busy(&mut window);
                update.state = match update.run(&mut Picture::new(&mut window)) {
                    Ok(()) => State::Done,
                    Err(why) => State::Failed(why),
                };
                sound::play(match update.state {
                    State::Done => Sound::Notice,
                    _ => Sound::Exclamation,
                });
            }
            State::Done => {
                // Logs out first. Without the desktop it restarts at once.
                if client::power(POWER_CMD_REBOOT).is_err() {
                    let _ = reboot();
                }
            }
            State::Failed(_) => update.look(),
            _ => return Ok(()),
        }
    }
}

fn draw_busy(window: &mut Window) {
    let canvas = &mut window.canvas();
    let area = button();
    canvas.rounded(area, 8, PANEL_ALT, 255);
    let text = tr("Updating...", "Aktualizowanie...");
    canvas.text_centered(&font::BOLD, area, text, MUTED);
    window.present();
}

fn draw(window: &mut Window, update: &Update) {
    let canvas = &mut window.canvas();
    canvas.fill(canvas.clip(), BG);
    let title = tr("System update", "Aktualizacja systemu");
    canvas.text(&font::BOLD, MARGIN, 18, title, ACCENT_AMBER);
    let mut line: Text<96> = Text::default();
    let _ = write!(
        line,
        "{}: {}",
        tr("This system", "Ten system"),
        &*version_text(update.current)
    );
    canvas.text(&font::TEXT, MARGIN, 52, &line, TEXT);
    let (message, color, action) = match update.state {
        State::Live => (
            tr(
                "Updates are for installed systems. To update this stick, write the new image to it.",
                "Aktualizacje są dla zainstalowanych systemów. Aby zaktualizować pendrive, nagraj nowy obraz.",
            ),
            MUTED,
            tr("Close", "Zamknij"),
        ),
        State::NoStick => (
            tr(
                "Plug in a USB stick with a newer Hollow Star OS.",
                "Włóż pendrive z nowszym Hollow Star OS.",
            ),
            MUTED,
            tr("Close", "Zamknij"),
        ),
        State::Online if update.is_incomplete => (
            tr(
                "Some files of the system are missing. An update from the network adds them.",
                "Brakuje części plików systemu. Aktualizacja z sieci je doda.",
            ),
            WARN_RED,
            tr("Check online", "Sprawdź w sieci"),
        ),
        State::Ready if update.is_incomplete && update.offered == update.current => (
            tr(
                "This version will be installed again, with the files that are missing.",
                "Ta wersja zostanie zainstalowana ponownie, razem z brakującymi plikami.",
            ),
            OK_GREEN,
            tr("Install", "Zainstaluj"),
        ),
        State::Online => (
            tr(
                "Look for a newer Hollow Star OS on GitHub, or plug in a USB stick with one.",
                "Poszukaj nowszego Hollow Star OS na GitHubie albo włóż pendrive z nowszym.",
            ),
            MUTED,
            tr("Check online", "Sprawdź w sieci"),
        ),
        State::Current => (
            tr(
                "This system is up to date: the network offers no newer one.",
                "System jest aktualny: w sieci nie ma nowszego.",
            ),
            OK_GREEN,
            tr("Close", "Zamknij"),
        ),
        State::Ready if update.offered > update.current && update.source.starts_with(DOWNLOADS) => {
            (
                tr(
                    "A newer system was downloaded. Your files stay as they are.",
                    "Pobrano nowszy system. Twoje pliki zostaną.",
                ),
                OK_GREEN,
                tr("Update", "Aktualizuj"),
            )
        }
        State::Ready if update.offered > update.current => (
            tr(
                "A newer system is on the stick. Your files stay as they are.",
                "Na pendrivie jest nowszy system. Twoje pliki zostaną.",
            ),
            OK_GREEN,
            tr("Update", "Aktualizuj"),
        ),
        State::Ready => (
            tr(
                "The stick has the same or an older system.",
                "Na pendrivie jest ten sam lub starszy system.",
            ),
            MUTED,
            tr("Install anyway", "Zainstaluj mimo to"),
        ),
        State::Done if update.is_vm => (
            tr(
                "Done. The old system stays in the menu Machine of Hollow Star VM.",
                "Gotowe. Stary system zostaje w menu Maszyna aplikacji Hollow Star VM.",
            ),
            OK_GREEN,
            tr("Restart", "Uruchom ponownie"),
        ),
        State::Done => (
            tr(
                "Done. The old system stays in the boot menu as \"Previous version\".",
                "Gotowe. Stary system zostaje w menu startowym jako \"Poprzednia wersja\".",
            ),
            OK_GREEN,
            tr("Restart", "Uruchom ponownie"),
        ),
        State::Failed(why) => (why, WARN_RED, tr("Try again", "Spróbuj ponownie")),
    };
    if matches!(update.state, State::Ready | State::Done) {
        line = Text::default();
        let _ = write!(
            line,
            "{} ({}): {}{}",
            if update.source.starts_with(DOWNLOADS) {
                tr("Downloaded", "Pobrano")
            } else {
                tr("On the stick", "Na pendrivie")
            },
            &*update.source,
            &*version_text(update.offered),
            if update.is_test {
                tr(" (test version)", " (wersja testowa)")
            } else {
                ""
            }
        );
        canvas.text_wrapped(
            &font::TEXT,
            Rect::new(MARGIN, 74, WIDTH - 2 * MARGIN, 34),
            &line,
            TEXT,
            Align::Left,
        );
    }
    canvas.text_wrapped(
        &font::TEXT,
        Rect::new(MARGIN, 112, WIDTH - 2 * MARGIN, HEIGHT - 172),
        message,
        color,
        Align::Left,
    );
    if update.state == State::Online && address().is_none() {
        let area = tests_area();
        let mark = Rect::new(area.x, area.y + 9, 18, 18);
        canvas.rounded(mark, 5, if update.tests { ACCENT } else { PANEL_ALT }, 255);
        if update.tests {
            for (x, y) in [
                (4, 8),
                (5, 9),
                (6, 10),
                (7, 11),
                (8, 10),
                (9, 9),
                (10, 8),
                (11, 7),
                (12, 6),
                (13, 5),
            ] {
                canvas.fill(Rect::new(mark.x + x, mark.y + y, 2, 3), BG);
            }
        }
        let text = tr("Also test versions", "Także wersje testowe");
        canvas.text(&font::TEXT, mark.x + 28, area.y + 9, text, TEXT);
    }
    let area = button();
    canvas.rounded(area, 8, ACCENT, 255);
    canvas.text_centered(&font::BOLD, area, action, BG);
    window.present();
}
