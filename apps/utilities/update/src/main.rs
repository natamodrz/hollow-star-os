#![no_std]
#![no_main]

//! Update: puts a newer system from a USB stick on the installed disk.
//!
//! A stick made by `./delta.sh usb` has `/hollow-star/version`, the kernels of both architectures
//! and `sums` with their SHA-256 digests. The kernel holds the drivers and programs, so an update
//! replaces `/boot/hollow-star/kernel-<arch>.elf` and `grub.cfg`. The old kernel stays as
//! `kernel-<arch>.old.elf`, which the boot menu offers as "Previous version".

use core::fmt::Write;

#[path = "../../nettools/src/https.rs"]
#[allow(dead_code, reason = "shared with wget, which uses all of it")]
mod https;

use libdelta::delta_abi::{KeyCode, POWER_CMD_REBOOT, errno};
use libdelta::{Result, Shm, fs, net, println, reboot, uptime_ms};
use libdelta_ui::client::{self, Event, Window};
use libdelta_ui::i18n::tr;
use libdelta_ui::sound::{self, Sound};
use libdelta_ui::theme::{OK_GREEN, WARN_RED};
use libdelta_ui::{ACCENT, ACCENT_AMBER, BG, MUTED, PANEL_ALT, Rect, TEXT, Text, font};
use vfs_core::sha256;

const WIDTH: i32 = 520;
const HEIGHT: i32 = 300;
const MARGIN: i32 = 20;
const BOOT: &str = "/boot/hollow-star";
/// Downloads go here before they are checked.
const DOWNLOADS: &str = "/user/update";
/// One line such as `http://<computer>:8000` or `https://...`, a folder with the same files as
/// `/hollow-star` on a stick (`./delta.sh update-folder` makes them).
const ADDRESS_FILES: [&str; 2] = ["/user/config/update-url", "/boot/hollow-star/update-url"];
/// Without such a file: the files of the newest release on GitHub.
const RELEASES: &str = "https://github.com/natamodrz/hollow-star-os/releases/latest/download";
/// Largest file of an update whose length the server does not tell.
const LARGEST: usize = 24 << 20;
/// How often the progress is drawn.
const DRAW_MS: u64 = 120;

#[derive(Clone, Copy, PartialEq, PartialOrd, Default)]
struct Version(u32, u32, u32);

impl Version {
    /// Finds `0.7.13` in text such as `Hollow Star OS v0.7.13 (Delta Kernel)`.
    fn find(text: &str) -> Option<Self> {
        let word = text
            .split_whitespace()
            .find(|w| w.trim_start_matches('v').contains('.'))?;
        let mut parts = word.trim_start_matches('v').split('.');
        let mut next = || parts.next()?.parse().ok();
        Some(Self(next()?, next()?, next()?))
    }

    fn text(self) -> Text<16> {
        let mut text = Text::default();
        let _ = write!(text, "{}.{}.{}", self.0, self.1, self.2);
        text
    }
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    /// Running from the stick or the network, not from a disk.
    Live,
    NoStick,
    /// No stick, but a network and an update address.
    Online,
    /// The address offers no newer system.
    Current,
    Ready,
    Done,
    Failed(&'static str),
}

struct Update {
    state: State,
    current: Version,
    offered: Version,
    /// Where the new system is, such as `/usb1/hollow-star`.
    source: Text<32>,
    /// `x86` or `x86_64`: the kernel that is installed.
    arch: &'static str,
}

fn read_text(path: &str, out: &mut [u8]) -> Option<usize> {
    let data = fs::read(path).ok()?;
    let count = data.len().min(out.len());
    out[..count].copy_from_slice(&data[..count]);
    Some(count)
}

impl Update {
    fn look(&mut self) {
        let mut buffer = [0; 128];
        let len = read_text("/proc/version", &mut buffer).unwrap_or(0);
        let text = core::str::from_utf8(&buffer[..len]).unwrap_or("");
        self.current = Version::find(text).unwrap_or_default();
        let installed = fs::stat(&path(&[BOOT, "/installed"])).is_ok();
        self.arch = if fs::stat(&path(&[BOOT, "/kernel-x86_64.elf"])).is_ok() {
            "x86_64"
        } else {
            "x86"
        };
        if !installed {
            self.state = State::Live;
            return;
        }
        self.state = State::NoStick;
        let mut found = None;
        let _ = fs::partitions(|p| {
            if found.is_none() && fs::is_removable(p.path) {
                let folder = path(&[p.path, "/hollow-star"]);
                let mut buffer = [0; 64];
                let len = read_text(&path(&[&folder, "/version"]), &mut buffer).unwrap_or(0);
                let text = core::str::from_utf8(&buffer[..len]).unwrap_or("");
                if let Some(version) = Version::find(text) {
                    found = Some((Text::from(&*folder), version));
                }
            }
        });
        if let Some((source, version)) = found {
            self.source = source;
            self.offered = version;
            self.state = State::Ready;
        } else if net::status().is_ok_and(|n| n.link != 0) {
            self.state = State::Online;
        }
    }

    /// Looks at the version on the network first, and downloads the files of the update only
    /// if it is newer. Returns whether it is.
    fn download(&mut self, window: &mut Window) -> core::result::Result<bool, &'static str> {
        let failed = tr(
            "The update cannot be downloaded. Check the network and the address.",
            "Nie można pobrać aktualizacji. Sprawdź sieć i adres.",
        );
        let url = address();
        let _ = fs::make_dir(DOWNLOADS);
        let mut kernel: Text<32> = Text::default();
        let _ = write!(kernel, "kernel-{}.elf", self.arch);
        let files = [
            ("version", tr("Checking the version", "Sprawdzanie wersji")),
            (
                "sums",
                tr("Downloading the checksums", "Pobieranie sum kontrolnych"),
            ),
            (
                "grub.cfg",
                tr("Downloading the boot menu", "Pobieranie menu startowego"),
            ),
            (&*kernel, tr("Downloading the system", "Pobieranie systemu")),
        ];
        for (step, (name, what)) in files.into_iter().enumerate() {
            let mut from: Text<200> = Text::default();
            let _ = write!(from, "{}/{name}", url.trim_end_matches('/'));
            let mut progress = Progress::new(window, what, step, files.len());
            let data = fetch(&from, &mut progress).map_err(|failure| {
                println!("[update] {}: {failure:?}", &*from);
                match failure {
                    https::Failure::Status(404) if step == 0 => tr(
                        "No update has been published at the address yet.",
                        "Pod tym adresem nie opublikowano jeszcze aktualizacji.",
                    ),
                    https::Failure::Secure(_) | https::Failure::NoRoots => tr(
                        "The server of the update could not be trusted. Nothing was downloaded.",
                        "Serwer aktualizacji nie jest zaufany. Niczego nie pobrano.",
                    ),
                    _ => failed,
                }
            })?;
            fs::write(&path(&[DOWNLOADS, "/", name]), &data).map_err(|_| failed)?;
            if step == 0 {
                let text = core::str::from_utf8(&data).unwrap_or("");
                self.offered = Version::find(text).ok_or(failed)?;
                if self.offered <= self.current {
                    return Ok(false);
                }
            }
        }
        self.source = Text::from(DOWNLOADS);
        Ok(true)
    }

    /// Checks every file, then replaces the kernel and keeps the old one.
    fn run(&mut self, window: &mut Window) -> core::result::Result<(), &'static str> {
        let mut step = |part: usize, what: &'static str| {
            Progress::new(window, what, part, 4).show(1, 1);
        };
        step(0, tr("Checking the files", "Sprawdzanie plików"));
        let unreadable = tr(
            "The stick cannot be read.",
            "Nie można odczytać pendrive'a.",
        );
        let damaged = tr(
            "The files on the stick are damaged.",
            "Pliki na pendrivie są uszkodzone.",
        );
        let unwritable = tr(
            "The disk cannot be written. Nothing was changed.",
            "Nie można zapisać dysku. Nic nie zmieniono.",
        );
        let sums = fs::read(&path(&[&self.source, "/sums"])).map_err(|_| unreadable)?;
        let sums = core::str::from_utf8(&sums).map_err(|_| damaged)?;
        let mut kernel_name: Text<32> = Text::default();
        let _ = write!(kernel_name, "kernel-{}.elf", self.arch);
        let checked = |name: &str| -> core::result::Result<libdelta::Shm, &'static str> {
            let data = fs::read(&path(&[&self.source, "/", name])).map_err(|_| unreadable)?;
            let wanted = sha256::expected(sums, name).ok_or(damaged)?;
            if sha256::digest(&data) != wanted {
                println!("[update] {name}: wrong SHA-256");
                return Err(damaged);
            }
            Ok(data)
        };
        let kernel = checked(&kernel_name)?;
        let grub = checked("grub.cfg")?;
        step(
            1,
            tr("Writing the new system", "Zapisywanie nowego systemu"),
        );
        let installed = path(&[BOOT, "/", &kernel_name]);
        let mut old: Text<64> = Text::default();
        let _ = write!(old, "{BOOT}/kernel-{}.old.elf", self.arch);
        let mut new: Text<64> = Text::default();
        let _ = write!(new, "{BOOT}/kernel-{}.new.elf", self.arch);
        // The new kernel first, so a failure leaves the old system as it was.
        let _ = fs::remove(&new);
        fs::write(&new, &kernel).map_err(|_| unwritable)?;
        step(2, tr("Checking what was written", "Sprawdzanie zapisu"));
        if sha256::digest(&fs::read(&new).map_err(|_| unwritable)?) != sha256::digest(&kernel) {
            let _ = fs::remove(&new);
            return Err(unwritable);
        }
        step(
            3,
            tr("Keeping the old system", "Zachowywanie starego systemu"),
        );
        let _ = fs::remove(&old);
        fs::rename(&installed, &old).map_err(|_| unwritable)?;
        if fs::rename(&new, &installed).is_err() {
            let _ = fs::rename(&old, &installed);
            return Err(unwritable);
        }
        // An old menu still starts the new kernel, so this one may fail.
        let _ = fs::write(&path(&[BOOT, "/grub.cfg"]), &grub);
        let _ = fs::write(&path(&[BOOT, "/version"]), self.offered.text().as_bytes());
        println!(
            "[update] {} -> {}",
            &*self.current.text(),
            &*self.offered.text()
        );
        Ok(())
    }
}

/// The address of the update folder that the user has set, or the releases on GitHub.
fn address() -> Text<128> {
    let set = ADDRESS_FILES.iter().find_map(|file| {
        let mut buffer = [0; 128];
        let len = read_text(file, &mut buffer)?;
        let line = core::str::from_utf8(&buffer[..len])
            .ok()?
            .lines()
            .next()?
            .trim();
        let known = line.starts_with("http://") || line.starts_with("https://");
        known.then(|| Text::from(line))
    });
    set.unwrap_or(Text::from(RELEASES))
}

/// A file of the update in memory, over HTTP or HTTPS.
fn fetch(url: &str, progress: &mut Progress) -> core::result::Result<Shm, https::Failure> {
    let mut sink = Memory {
        data: None,
        len: 0,
        progress,
    };
    if url.starts_with("https://") {
        let options = https::Options {
            check: true,
            roots: https::ROOTS,
        };
        https::fetch(url, options, &mut sink, &mut |to, _| {
            println!("[update] moved to {to}");
        })?;
    } else {
        let mut started = false;
        net::http_get(url, |length, part| {
            if !core::mem::replace(&mut started, true) {
                https::Sink::begin(&mut sink, length)?;
            }
            https::Sink::save(&mut sink, part)
        })?;
    }
    let len = sink.len;
    let mut data = Shm::new(len.max(1)).map_err(https::Failure::Code)?;
    if let Some(all) = &sink.data {
        data[..len].copy_from_slice(&all[..len]);
    }
    Ok(data)
}

/// Collects a download and shows how far it is.
struct Memory<'a, 'w> {
    data: Option<Shm>,
    len: usize,
    progress: &'a mut Progress<'w>,
}

impl https::Sink for Memory<'_, '_> {
    fn begin(&mut self, length: Option<usize>) -> core::result::Result<(), isize> {
        let size = length.unwrap_or(LARGEST);
        if size > LARGEST {
            return Err(errno::ENOMEM);
        }
        self.data = Some(Shm::new(size.max(1))?);
        self.progress.total = length;
        Ok(())
    }

    fn save(&mut self, part: &[u8]) -> core::result::Result<(), isize> {
        let data = self.data.as_mut().ok_or(errno::EIO)?;
        let place = data
            .get_mut(self.len..self.len + part.len())
            .ok_or(errno::ENOMEM)?;
        place.copy_from_slice(part);
        self.len += part.len();
        let total = self.progress.total.unwrap_or(0);
        self.progress.show(self.len, total);
        Ok(())
    }
}

/// The bar under the message while the update downloads or installs: step `step` of `steps`.
struct Progress<'w> {
    window: &'w mut Window,
    what: &'static str,
    step: usize,
    steps: usize,
    total: Option<usize>,
    drawn: u64,
}

impl<'w> Progress<'w> {
    fn new(window: &'w mut Window, what: &'static str, step: usize, steps: usize) -> Self {
        let mut progress = Self {
            window,
            what,
            step,
            steps,
            total: None,
            drawn: 0,
        };
        progress.show(0, 0);
        progress
    }

    /// `done` of `total` bytes; the total may be unknown (0).
    fn show(&mut self, done: usize, total: usize) {
        let now = uptime_ms();
        if self.drawn != 0 && now < self.drawn + DRAW_MS && done < total {
            return;
        }
        self.drawn = now.max(1);
        let canvas = &mut self.window.canvas();
        let area = Rect::new(MARGIN, 172, WIDTH - 2 * MARGIN, 64);
        canvas.fill(area, BG);
        let mut line: Text<96> = Text::default();
        let _ = write!(line, "{}", self.what);
        if total > 100_000 {
            let mb = |bytes: usize| (bytes / 100_000) as u32;
            let (a, b) = (mb(done), mb(total));
            let _ = write!(line, ": {}.{} / {}.{} MB", a / 10, a % 10, b / 10, b % 10);
        } else if done > 100_000 {
            let _ = write!(line, ": {} KB", done / 1000);
        }
        canvas.text(&font::TEXT, area.x, area.y, &line, TEXT);
        // The steps before this one are full; this one moves with its bytes.
        let part = match total {
            0 => 0,
            total => (done.min(total) as u64 * 1000 / total as u64) as usize,
        };
        let whole = (self.step * 1000 + part) / self.steps.max(1);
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

fn path(parts: &[&str]) -> Text<96> {
    let mut text = Text::default();
    for part in parts {
        text.push_str(part);
    }
    text
}

fn button() -> Rect {
    Rect::new(WIDTH - MARGIN - 170, HEIGHT - MARGIN - 36, 170, 36)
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
    let mut update = Update {
        state: State::NoStick,
        current: Version::default(),
        offered: Version::default(),
        source: Text::default(),
        arch: "x86",
    };
    update.look();
    loop {
        draw(&mut window, &update);
        let pressed = match window.event(2000) {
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
                update.state = match update.download(&mut window) {
                    Ok(true) => State::Ready,
                    Ok(false) => State::Current,
                    Err(why) => State::Failed(why),
                };
            }
            State::Ready => {
                draw_busy(&mut window);
                update.state = match update.run(&mut window) {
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
        &*update.current.text()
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
        State::Online => (
            tr(
                "Plug in a USB stick with a newer Hollow Star OS, or look for one on the network.",
                "Włóż pendrive z nowszym Hollow Star OS albo poszukaj go w sieci.",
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
            "{} ({}): {}",
            if update.source.starts_with(DOWNLOADS) {
                tr("Downloaded", "Pobrano")
            } else {
                tr("On the stick", "Na pendrivie")
            },
            &*update.source,
            &*update.offered.text()
        );
        canvas.text(&font::TEXT, MARGIN, 76, &line, TEXT);
    }
    let mut y = 112;
    let mut rest = message;
    // Splits the message into lines that fit.
    while !rest.is_empty() {
        let mut end = rest.len();
        while font::TEXT.width(&rest[..end]) > WIDTH - 2 * MARGIN {
            end = rest[..end].rfind(' ').unwrap_or(0);
            if end == 0 {
                end = rest.len();
                break;
            }
        }
        canvas.text(&font::TEXT, MARGIN, y, &rest[..end], color);
        rest = rest[end..].trim_start();
        y += 22;
    }
    let area = button();
    canvas.rounded(area, 8, ACCENT, 255);
    canvas.text_centered(&font::BOLD, area, action, BG);
    window.present();
}
