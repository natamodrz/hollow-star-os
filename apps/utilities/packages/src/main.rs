#![no_std]
#![no_main]

//! Packages: installs a package (`.hspkg`) that Files opens, and lists and removes installed ones.
//!
//! Everything is checked before the first file is written: the manifest, the processor, the
//! places of the files (only those of `vfs_core::package::PLACES`: programs, sounds, fonts,
//! drivers, and commands in `/system/bin`), the SHA-256 digest of each file and who signed the
//! package. One from Hollow Star OS is installed here (`install.rs`). For one from somebody else
//! that changes the system, Guardian asks and then runs the command `hspkg`, and a driver of somebody
//! else is refused, as `init` would not start it. The manifest of an installed package stays in
//! `/user/packages`, so that removing it takes away exactly its files.

mod install;

use core::fmt::Write;

use guardian_core::signed::{Author, OWN_KEYS};
use install::{
    ARCH, EXISTS, NO_SPACE, author, check_sums, cost, install, installed_version, is_admin,
    manifest_value, missing_need, needs_admin, read_head, record_path, remove_file, remove_parents,
};
use libdelta::delta_abi::{
    GUARDIAN_AWAY, GUARDIAN_BUSY, GUARDIAN_CANCELLED, GUARDIAN_OK, GUARDIAN_WAIT, KeyCode, errno,
};
use libdelta::fs::Batch;
use libdelta::{Result, Shm, fs, guardian, println, try_wait_pid};
use libdelta_ui::client::{Event, Window};
use libdelta_ui::i18n::tr;
use libdelta_ui::sound::{self, Sound};
use libdelta_ui::theme::{OK_GREEN, WARN_RED};
use libdelta_ui::{
    ACCENT, ACCENT_AMBER, BG, BORDER, MUTED, PANEL, PANEL_ALT, Rect, TEXT, Text, font,
};
use vfs_core::package::{self, Error, Package, RECORDS};
use vfs_core::sha256;

const WIDTH: i32 = 540;
const HEIGHT: i32 = 400;
const MARGIN: i32 = 20;
const ROW: i32 = 48;
const MOST: usize = 32;
#[derive(Clone, Copy, PartialEq)]
enum State {
    /// The package can be installed.
    Ready,
    /// It has a driver or is from somebody unknown, and the user was warned once.
    Warned,
    /// It cannot, and why.
    Refused(&'static str),
    Done,
    Failed(&'static str),
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    match run() {
        Ok(()) => 0,
        Err(code) => {
            println!("Packages ended: error {code}");
            1
        }
    }
}

fn run() -> Result<()> {
    let argument = Window::argument().unwrap_or_default();
    let title = tr("Packages", "Paczki");
    let mut window = Window::open(title, WIDTH as usize, HEIGHT as usize)?;
    if argument.ends_with(".hspkg") {
        install_window(&mut window, &argument)
    } else {
        manage_window(&mut window)
    }
}

fn describe(error: Error) -> &'static str {
    let (english, polish) = error.describe();
    tr(english, polish)
}

/// Shows how much is done in the place of the button.
struct Progress<'w> {
    window: &'w mut Window,
    text: &'static str,
    done: usize,
    all: usize,
    shown: usize,
}

impl<'w> Progress<'w> {
    fn new(window: &'w mut Window, text: &'static str, all: usize) -> Self {
        let mut progress = Self {
            window,
            text,
            done: 0,
            all,
            shown: 0,
        };
        progress.show();
        progress
    }

    fn add(&mut self, amount: usize) {
        self.done += amount;
        let percent = (self.done as u64 * 100 / self.all.max(1) as u64).min(100) as usize;
        if percent != self.shown {
            self.shown = percent;
            self.show();
        }
    }

    fn show(&mut self) {
        let mut text: Text<48> = Text::default();
        let _ = match self.shown {
            0 => write!(text, "{}...", self.text),
            percent => write!(text, "{} {percent}%", self.text),
        };
        draw_busy(self.window, &text);
    }
}

fn install_window(window: &mut Window, path: &str) -> Result<()> {
    let unreadable = || {
        State::Refused(tr(
            "The package cannot be read.",
            "Nie można odczytać paczki.",
        ))
    };
    let head = read_head(path);
    let parsed = head.as_ref().map(|head| match head {
        Ok((head, size)) => Package::open(head, *size),
        Err(error) => Err(*error),
    });
    if let Ok(Ok(package)) = &parsed
        && package.total_size() > fs::PART
    {
        draw_install(window, Some(package), Author::Nobody, None, State::Ready);
    }
    let mut check = |path: &str, package: &Package| {
        let mut progress = Progress::new(window, tr("Checking", "Sprawdzanie"), cost(package));
        check_sums(path, package, &mut |amount| progress.add(amount))
    };
    let keys = fs::read(OWN_KEYS).ok();
    let keys = keys
        .as_deref()
        .map_or("", |keys| core::str::from_utf8(keys).unwrap_or(""));
    let checked = match &parsed {
        Err(_) => Err(unreadable()),
        Ok(Err(error)) => Err(State::Refused(describe(*error))),
        Ok(Ok(package)) => match package.check_layout(ARCH) {
            Err(error) => Err(State::Refused(describe(error))),
            Ok(()) => match check(path, package) {
                Err(_) => Err(unreadable()),
                Ok(Err(error)) => Err(State::Refused(describe(error))),
                Ok(Ok(())) => Ok(package),
            },
        },
    };
    let mut state = match checked {
        Err(refused) => refused,
        Ok(package) if !is_admin() && needs_admin(package) => State::Refused(tr(
            "Only an administrator can install system-wide packages. You can install apps only for your own account.",
            "Tylko administrator może instalować paczki systemowe. Możesz instalować aplikacje tylko dla własnego konta.",
        )),
        Ok(package) if missing_need(package).is_some() => State::Refused(tr(
            "First install the packages that this one needs.",
            "Najpierw zainstaluj paczki, których ta potrzebuje.",
        )),
        Ok(package) if author(package, keys) == Author::Forged => State::Refused(tr(
            "The package was changed after it was signed. Do not install it.",
            "Paczka została zmieniona po podpisaniu. Nie instaluj jej.",
        )),
        Ok(package) if package.has_driver() && !author(package, keys).is_trusted() => {
            State::Refused(tr(
                "Only drivers signed by Hollow Star OS start. Developers can sign them with a key of their own, see the command: guard -h",
                "Uruchamiają się tylko sterowniki podpisane przez Hollow Star OS. Programiści mogą podpisać je własnym kluczem, opisuje to polecenie: guard -h",
            ))
        }
        Ok(_) => State::Ready,
    };
    let package = parsed.ok().and_then(|p| p.ok());
    let author = package.as_ref().map_or(Author::Nobody, |p| author(p, keys));
    let installed = package.as_ref().and_then(|p| installed_version(p.name()));
    loop {
        draw_install(
            window,
            package.as_ref(),
            author,
            installed.as_deref(),
            state,
        );
        let pressed = match window.event(60_000) {
            Some(Event::Key(KeyCode::Esc, _)) => return Ok(()),
            Some(Event::Key(KeyCode::Enter, _)) => Some(true),
            Some(Event::Click { x, y, .. }) if button().contains(x, y) => Some(true),
            Some(Event::Click { x, y, .. }) if cancel().contains(x, y) => Some(false),
            _ => None,
        };
        match (pressed, state, &package) {
            (Some(true), State::Ready, Some(package))
                if package.has_driver() || !(author.is_trusted() || needs_admin(package)) =>
            {
                state = State::Warned;
                sound::play(Sound::Exclamation);
            }
            (Some(true), State::Ready | State::Warned, Some(package)) => {
                let text = tr("Installing", "Instalowanie");
                let installed = if author.is_trusted() || !needs_admin(package) {
                    let mut progress = Progress::new(window, text, cost(package));
                    install(path, package, &mut |amount| progress.add(amount))
                } else {
                    draw_busy(window, tr("Guardian asks...", "Pyta Guardian..."));
                    match ask_guardian(path, package) {
                        Ok(pid) => {
                            draw_busy(window, text);
                            wait_for(pid, window)
                        }
                        Err(why) => {
                            state = State::Failed(why);
                            continue;
                        }
                    }
                };
                state = match installed {
                    Ok(()) => State::Done,
                    Err(NO_SPACE) => State::Failed(tr(
                        "There is not enough free space on the disk.",
                        "Na dysku jest za mało wolnego miejsca.",
                    )),
                    Err(EXISTS) => State::Failed(tr(
                        "A file of the package is already there and belongs to something else.",
                        "Plik z paczki już istnieje i należy do czegoś innego.",
                    )),
                    Err(_) => State::Failed(tr(
                        "Installing failed. Nothing was left behind.",
                        "Instalacja nie powiodła się. Nic nie zostało.",
                    )),
                };
                sound::play(match state {
                    State::Done => Sound::Notice,
                    _ => Sound::Exclamation,
                });
            }
            (Some(false), State::Ready | State::Warned, _) => return Ok(()),
            (Some(true), _, _) => return Ok(()),
            _ => {}
        }
    }
}

/// Asks Guardian to run `hspkg` for the package, which takes only the one with this manifest, also if
/// the file changes until then. Returns the process.
fn ask_guardian(path: &str, package: &Package) -> core::result::Result<usize, &'static str> {
    // Arguments, an empty one, and no variables.
    let mut info = Text::<400>::default();
    let _ = write!(info, "hspkg\0install\0{path}\0--unsigned\0--sum\0");
    for byte in sha256::digest(package.manifest.as_bytes()) {
        let _ = write!(info, "{byte:02x}");
    }
    let _ = write!(info, "\0\0\0");
    if !info.ends_with("\0\0\0") {
        return Err(tr("The path is too long.", "Ścieżka jest za długa."));
    }
    let failed = || tr("Guardian does not answer.", "Guardian nie odpowiada.");
    let reply = guardian::run(info.as_bytes(), "", "").map_err(|_| failed())?;
    match reply.code {
        GUARDIAN_OK => Ok(reply.number() as usize),
        GUARDIAN_CANCELLED => Err(tr(
            "Guardian did not get your permission. Nothing was changed.",
            "Guardian nie dostał Twojej zgody. Nic nie zmieniono.",
        )),
        GUARDIAN_BUSY | GUARDIAN_WAIT | GUARDIAN_AWAY => Err(tr(
            "Guardian cannot ask now. Try again in a while.",
            "Guardian nie może teraz zapytać. Spróbuj za chwilę.",
        )),
        _ => Err(failed()),
    }
}

/// Waits for `hspkg` and returns how it ended.
fn wait_for(pid: usize, window: &mut Window) -> Result<()> {
    loop {
        match try_wait_pid(pid) {
            Ok(0) => return Ok(()),
            Ok(code) => return Err(-(code as isize)),
            Err(errno::EAGAIN) => {
                window.event(100);
            }
            Err(code) => return Err(code),
        }
    }
}

fn button() -> Rect {
    Rect::new(WIDTH - MARGIN - 150, HEIGHT - MARGIN - 36, 150, 36)
}

fn cancel() -> Rect {
    let button = button();
    Rect::new(button.x - 130, button.y, 120, 36)
}

fn draw_busy(window: &mut Window, text: &str) {
    let canvas = &mut window.canvas();
    let area = button();
    canvas.rounded(area, 8, PANEL_ALT, 255);
    canvas.text_centered(&font::BOLD, area, text, MUTED);
    window.present();
}

fn amount(bytes: usize) -> Text<24> {
    let mut text = Text::default();
    let _ = match bytes {
        0..1024 => write!(text, "{bytes} B"),
        1024..1_048_576 => write!(text, "{} KiB", bytes.div_ceil(1024)),
        _ => write!(
            text,
            "{}.{} MiB",
            bytes >> 20,
            ((bytes & 0xF_FFFF) * 10) >> 20
        ),
    };
    text
}

/// Writes `text` in lines that fit and returns where the next line goes.
fn wrapped(canvas: &mut libdelta_ui::Canvas, mut y: i32, text: &str, color: u32) -> i32 {
    let mut rest = text;
    while !rest.is_empty() {
        let mut end = rest.len();
        while font::TEXT.width(&rest[..end]) > WIDTH - 2 * MARGIN {
            match rest[..end].rfind(' ') {
                Some(space) if space > 0 => end = space,
                _ => break,
            }
        }
        canvas.text(&font::TEXT, MARGIN, y, &rest[..end], color);
        rest = rest[end..].trim_start();
        y += 20;
    }
    y
}

fn draw_install(
    window: &mut Window,
    package: Option<&Package>,
    author: Author,
    installed: Option<&str>,
    state: State,
) {
    let canvas = &mut window.canvas();
    canvas.fill(canvas.clip(), BG);
    let mut y = 18;
    if let Some(package) = package {
        let mut line: Text<96> = Text::default();
        let _ = write!(
            line,
            "{} {}",
            package.name(),
            package.get("version").unwrap_or("")
        );
        canvas.text(&font::TITLE, MARGIN, y, &line, ACCENT_AMBER);
        y += 36;
        if let Some(author) = package.get("author") {
            line = Text::default();
            let _ = write!(line, "{} {author}", tr("By", "Autor:"));
            canvas.text(&font::TEXT, MARGIN, y, &line, MUTED);
            y += 22;
        }
        let mut signer: Text<96> = Text::default();
        let (text, color) = match author {
            Author::System => (
                tr("Signed by Hollow Star OS", "Podpis: Hollow Star OS"),
                OK_GREEN,
            ),
            Author::Own(name) => {
                let _ = write!(
                    signer,
                    "{} {name}",
                    tr("Signed with your key", "Podpis Twoim kluczem")
                );
                (&*signer, OK_GREEN)
            }
            Author::Unknown(key) => {
                let start = &key[..16];
                let _ = write!(
                    signer,
                    "{} {start}",
                    tr("Signed by an unknown key", "Podpis nieznanym kluczem")
                );
                (&*signer, ACCENT_AMBER)
            }
            Author::Nobody => (tr("Not signed", "Bez podpisu"), ACCENT_AMBER),
            Author::Forged => (tr("Wrong signature", "Zły podpis"), WARN_RED),
        };
        canvas.text(&font::BOLD, MARGIN, y, text, color);
        y += 22;
        y = wrapped(canvas, y, package.get("description").unwrap_or(""), TEXT) + 8;

        let files = package.files().flatten().count();
        line = Text::default();
        let _ = write!(
            line,
            "{}: {files}, {}",
            tr("Files", "Pliki"),
            &*amount(package.total_size())
        );
        canvas.text(&font::BOLD, MARGIN, y, &line, TEXT);
        y += 22;
        for entry in package.files().flatten().take(4) {
            canvas.text(&font::TEXT, MARGIN + 12, y, entry.path, MUTED);
            y += 20;
        }
        if files > 4 {
            canvas.text(&font::TEXT, MARGIN + 12, y, "...", MUTED);
            y += 20;
        }
        y += 6;
        line = Text::default();
        let _ = write!(line, "{}: ", tr("Asks for", "Prosi o"));
        let mut any = false;
        for permission in package.values("permissions") {
            let _ = write!(line, "{}{permission}", if any { ", " } else { "" });
            any = true;
        }
        if !any {
            line = Text::from(tr("Asks for no permissions", "Nie prosi o uprawnienia"));
        }
        canvas.text(&font::TEXT, MARGIN, y, &line, TEXT);
        y += 22;
        let mut needs = package.values("needs").peekable();
        if needs.peek().is_some() {
            line = Text::default();
            let _ = write!(line, "{}: ", tr("Needs", "Potrzebuje"));
            for (i, need) in needs.enumerate() {
                let _ = write!(line, "{}{need}", if i > 0 { ", " } else { "" });
            }
            canvas.text(&font::TEXT, MARGIN, y, &line, TEXT);
            y += 22;
        }
    } else {
        let title = tr("Package", "Paczka");
        canvas.text(&font::TITLE, MARGIN, y, title, ACCENT_AMBER);
        y += 40;
    }
    let mut note: Text<192> = Text::default();
    let (message, color, action) = match state {
        State::Ready => {
            if let Some(old_ver) = installed {
                let new_ver = package.and_then(|p| p.get("version")).unwrap_or("");
                if old_ver == new_ver {
                    let _ = write!(
                        note,
                        "{} ({old_ver}). {}",
                        tr("Already installed", "Ta paczka jest już zainstalowana"),
                        tr(
                            "Installing again will replace its files.",
                            "Ponowna instalacja nadpisze jej pliki.",
                        )
                    );
                    (&*note, ACCENT_AMBER, tr("Reinstall", "Przeinstaluj"))
                } else {
                    let _ = write!(
                        note,
                        "{} {old_ver}. {} {new_ver}.",
                        tr("Already installed: version", "Zainstalowano już wersję"),
                        tr(
                            "Installing will update it to",
                            "Instalacja zaktualizuje ją do"
                        ),
                    );
                    (&*note, ACCENT_AMBER, tr("Update", "Aktualizuj"))
                }
            } else if !author.is_trusted() && package.is_some_and(needs_admin) {
                (
                    tr(
                        "This package changes the system, and Hollow Star OS has not signed it. Guardian will ask for your permission.",
                        "Ta paczka zmienia system, a Hollow Star OS jej nie podpisał. O zgodę zapyta Guardian.",
                    ),
                    ACCENT_AMBER,
                    tr("Install", "Zainstaluj"),
                )
            } else {
                (
                    tr(
                        "Programs go to /user/apps, commands to /system/bin, sounds to /user/sounds, fonts to /user/Fonts and files for Linux programs to /user/linux.",
                        "Programy trafią do /user/apps, polecenia do /system/bin, dźwięki do /user/sounds, czcionki do /user/Fonts, a pliki programów z Linuksa do /user/linux.",
                    ),
                    MUTED,
                    tr("Install", "Zainstaluj"),
                )
            }
        }
        State::Warned if !package.is_some_and(|p| p.has_driver()) => (
            tr(
                "Nobody knows who made this package and whether it was changed. Install it only if you trust the place it comes from.",
                "Nie wiadomo, kto zrobił tę paczkę i czy ktoś jej nie zmienił. Zainstaluj ją tylko, jeśli ufasz miejscu, z którego pochodzi.",
            ),
            WARN_RED,
            tr("Install anyway", "Zainstaluj mimo to"),
        ),
        State::Warned => (
            tr(
                "This package has a driver. A driver gets direct access to the hardware and starts with the next restart. Install it only if you trust its author.",
                "Ta paczka ma sterownik. Sterownik dostaje bezpośredni dostęp do sprzętu i uruchomi się po restarcie. Zainstaluj go tylko, jeśli ufasz autorowi.",
            ),
            WARN_RED,
            tr("Install driver", "Zainstaluj sterownik"),
        ),
        State::Refused(why) => (why, WARN_RED, tr("Close", "Zamknij")),
        State::Done if package.is_some_and(|p| p.has_driver()) => (
            tr(
                "Installed. The driver starts with the next restart. To remove it, use Settings > General > Packages.",
                "Zainstalowano. Sterownik uruchomi się po restarcie. Usuniesz go w Ustawienia > Ogólne > Paczki.",
            ),
            OK_GREEN,
            tr("Close", "Zamknij"),
        ),
        State::Done => (
            tr(
                "Installed. Programs are in /user/apps, commands in /system/bin. To remove it, use Settings > General > Packages.",
                "Zainstalowano. Programy są w /user/apps, polecenia w /system/bin. Usuniesz ją w Ustawienia > Ogólne > Paczki.",
            ),
            OK_GREEN,
            tr("Close", "Zamknij"),
        ),
        State::Failed(why) => (why, WARN_RED, tr("Close", "Zamknij")),
    };
    wrapped(canvas, y.max(HEIGHT - 130), message, color);
    if matches!(state, State::Ready | State::Warned) {
        let area = cancel();
        canvas.rounded(area, 8, PANEL_ALT, 255);
        canvas.outline(area, 8, BORDER);
        canvas.text_centered(&font::BOLD, area, tr("Cancel", "Anuluj"), TEXT);
    }
    let area = button();
    canvas.rounded(area, 8, ACCENT, 255);
    canvas.text_centered(&font::BOLD, area, action, BG);
    window.present();
}

/// An installed package: its name, and its manifest in `records`.
struct Installed {
    records: [Option<Shm>; MOST],
    selected: usize,
    message: Option<(&'static str, u32)>,
    /// Remove was pressed once for the selected package.
    asked: bool,
}

impl Installed {
    fn find(&mut self) {
        self.records = [const { None }; MOST];
        let Ok(list) = fs::list(RECORDS) else {
            return;
        };
        let text = core::str::from_utf8(&list).unwrap_or("");
        let names = text.lines().filter_map(|line| {
            // `[FILE] name.list (size)`
            let name = line.split_once(']').map_or("", |p| p.1.trim_start());
            let name = name.rsplit_once(" (").map_or(name, |p| p.0);
            name.strip_suffix(".list")
        });
        for (place, name) in self.records.iter_mut().zip(names) {
            *place = fs::read(&record_path(name)).ok();
        }
        self.records
            .sort_unstable_by(|a, b| sort_key(a).cmp(&sort_key(b)));
        self.selected = self.selected.min(self.count().saturating_sub(1));
    }

    fn count(&self) -> usize {
        self.records.iter().flatten().count()
    }

    fn manifest(&self, index: usize) -> &str {
        let record = self.records.iter().flatten().nth(index);
        record.map_or("", |r| core::str::from_utf8(r).unwrap_or(""))
    }

    /// Takes away the selected package, unless another one needs it.
    fn remove(&mut self, window: &mut Window) {
        let name: Text<48> = Text::from(manifest_value(
            self.manifest(self.selected).as_bytes(),
            "name",
        ));
        let name = &*name;
        if name.is_empty() {
            return;
        }
        let needed = (0..self.count()).any(|i| {
            let other = self.manifest(i);
            other.lines().any(|line| {
                line.split_once('=')
                    .is_some_and(|(k, v)| k.trim() == "needs" && v.trim() == name)
            })
        });
        if !self.asked && !needed {
            self.asked = true;
            self.message = Some((
                tr(
                    "Press Remove again to remove the package and its files.",
                    "Naciśnij Usuń jeszcze raz, aby usunąć paczkę i jej pliki.",
                ),
                ACCENT_AMBER,
            ));
            return;
        }
        self.asked = false;
        if needed {
            self.message = Some((
                tr(
                    "Another package needs this one. Remove that one first.",
                    "Inna paczka potrzebuje tej. Najpierw usuń tamtą.",
                ),
                WARN_RED,
            ));
            sound::play(Sound::Exclamation);
            return;
        }
        let manifest = self.manifest(self.selected);
        let files = || package::files(manifest).flatten().map(|entry| entry.path);
        let mut progress = Progress::new(window, tr("Removing", "Usuwanie"), files().count());
        // A folder is tried after a row of files in it, not after each of them.
        let folder = |path: &'_ str| path.rfind('/').unwrap_or(0);
        let mut take = || -> Result<()> {
            let mut batch = Batch::new()?;
            let mut last = "";
            for path in files() {
                if last[..folder(last)] != path[..folder(path)] {
                    remove_parents(&mut batch, last)?;
                }
                if package::allowed(path) {
                    batch.remove(path)?;
                    last = path;
                }
                progress.add(1);
            }
            remove_parents(&mut batch, last)?;
            for folder in package::values(manifest, "folder") {
                remove_file(&mut batch, folder)?;
            }
            batch.finish()
        };
        if take().is_err() {
            // The package stays in the list, so that it can be tried again.
            self.message = Some((
                tr(
                    "Some files could not be removed.",
                    "Nie udało się usunąć części plików.",
                ),
                WARN_RED,
            ));
            sound::play(Sound::Exclamation);
            return;
        }
        let record = record_path(name);
        let _ = fs::remove(&record);
        self.message = Some((tr("Removed.", "Usunięto."), OK_GREEN));
        self.find();
    }
}

/// Installed packages by name, then the free places.
fn sort_key(record: &Option<Shm>) -> (bool, &str) {
    let name = record.as_deref().map_or("", |r| manifest_value(r, "name"));
    (record.is_none(), name)
}

fn row(index: usize) -> Rect {
    Rect::new(
        MARGIN,
        60 + index as i32 * (ROW + 6),
        WIDTH - 2 * MARGIN,
        ROW,
    )
}

/// Rows that fit above the button.
fn rows() -> usize {
    ((button().y - 16 - 60) / (ROW + 6)) as usize
}

fn manage_window(window: &mut Window) -> Result<()> {
    let mut installed = Installed {
        records: [const { None }; MOST],
        selected: 0,
        message: None,
        asked: false,
    };
    installed.find();
    loop {
        draw_manage(window, &installed);
        let count = installed.count();
        let before = installed.selected;
        match window.event(60_000) {
            Some(Event::Key(KeyCode::Esc, _)) => return Ok(()),
            Some(Event::Key(KeyCode::Up, _)) => {
                installed.selected = installed.selected.saturating_sub(1);
            }
            Some(Event::Key(KeyCode::Down, _)) if installed.selected + 1 < count => {
                installed.selected += 1;
            }
            Some(Event::Key(KeyCode::Backspace, _)) if count > 0 => installed.remove(window),
            Some(Event::Click { x, y, .. }) if count > 0 && button().contains(x, y) => {
                installed.remove(window);
            }
            Some(Event::Click { x, y, .. }) => {
                let first = installed.selected.saturating_sub(rows() - 1);
                if let Some(i) = (0..rows()).find(|&i| row(i).contains(x, y))
                    && first + i < count
                {
                    installed.selected = first + i;
                }
            }
            _ => {}
        }
        if installed.selected != before {
            installed.asked = false;
            installed.message = None;
        }
    }
}

fn draw_manage(window: &mut Window, installed: &Installed) {
    let canvas = &mut window.canvas();
    canvas.fill(canvas.clip(), BG);
    let title = tr("Installed packages", "Zainstalowane paczki");
    canvas.text(&font::TITLE, MARGIN, 18, title, ACCENT_AMBER);
    let count = installed.count();
    if count == 0 {
        wrapped(
            canvas,
            70,
            tr(
                "No packages yet. To install one, open a .hspkg file in Files.",
                "Nie ma jeszcze paczek. Aby zainstalować, otwórz plik .hspkg w Plikach.",
            ),
            MUTED,
        );
    }
    let first = installed.selected.saturating_sub(rows() - 1);
    for (place, index) in (first..count).take(rows()).enumerate() {
        let area = row(place);
        let chosen = index == installed.selected;
        canvas.rounded(area, 8, if chosen { PANEL_ALT } else { PANEL }, 255);
        if chosen {
            canvas.outline(area, 8, ACCENT);
        }
        let manifest = installed.manifest(index).as_bytes();
        let mut line: Text<96> = Text::default();
        let _ = write!(
            line,
            "{}  {}",
            manifest_value(manifest, "name"),
            manifest_value(manifest, "version")
        );
        canvas.text(&font::BOLD, area.x + 12, area.y + 6, &line, TEXT);
        let description = manifest_value(manifest, "description");
        let mut end = description.len();
        while font::TEXT.width(&description[..end]) > area.w - 24 {
            end = description[..end]
                .char_indices()
                .last()
                .map_or(0, |(i, _)| i);
        }
        let short = &description[..end];
        canvas.text(&font::TEXT, area.x + 12, area.y + 26, short, MUTED);
    }
    let area = button();
    if let Some((message, color)) = installed.message {
        canvas.text(&font::TEXT, MARGIN, area.y - 26, message, color);
    }
    if count > 0 {
        canvas.rounded(area, 8, ACCENT, 255);
        canvas.text_centered(&font::BOLD, area, tr("Remove", "Usuń"), BG);
        let hint = tr("[Up, Down] Choose", "[Góra, Dół] Wybór");
        canvas.text(&font::TEXT, MARGIN, area.y + 9, hint, MUTED);
    }
    window.present();
}
