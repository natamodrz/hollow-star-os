#![no_std]
#![no_main]

//! Packages: installs a package (`.hspkg`) that Files opens, and lists and removes installed ones.
//!
//! Everything is checked before the first file is written: the manifest, the processor, the
//! places of the files (only those of `vfs_core::package::PLACES`: programs, sounds, fonts,
//! drivers, and commands in `/system/bin`) and the SHA-256
//! digest of each file. The manifest of an installed package stays in `/user/packages`, so that
//! removing it takes away exactly its files.

use core::fmt::Write;

use libdelta::delta_abi::{KeyCode, errno};
use libdelta::fs::Batch;
use libdelta::{Result, Shm, fs, println};
use libdelta_ui::client::{Event, Window};
use libdelta_ui::i18n::tr;
use libdelta_ui::sound::{self, Sound};
use libdelta_ui::theme::{OK_GREEN, WARN_RED};
use libdelta_ui::{
    ACCENT, ACCENT_AMBER, BG, BORDER, MUTED, PANEL, PANEL_ALT, Rect, TEXT, Text, font,
};
use vfs_core::package::{self, Entry, Error, Kept, Package, RECORDS};
use vfs_core::sha256::{self, Sha256};

const WIDTH: i32 = 540;
const HEIGHT: i32 = 400;
const MARGIN: i32 = 20;
const ROW: i32 = 48;
const MOST: usize = 32;
/// A file is already there (`EEXIST`, which `delta_abi::errno` does not have).
const EXISTS: isize = -17;
/// The disk is full (`ENOSPC`).
const NO_SPACE: isize = -28;
const ARCH: &str = if cfg!(target_arch = "x86_64") {
    "x86_64"
} else {
    "x86"
};

type Path = Text<220>;

#[derive(Clone, Copy, PartialEq)]
enum State {
    /// The package can be installed.
    Ready,
    /// It has a driver, and the user was warned once.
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

/// The first package that `package` needs and that is not installed.
fn missing_need(package: &Package) -> Option<Text<48>> {
    package.values("needs").find_map(|need| {
        let record = record_path(need);
        fs::stat(&record).is_err().then(|| Text::from(need))
    })
}

fn record_path(name: &str) -> Path {
    let mut path = Path::default();
    let _ = write!(path, "{RECORDS}/{name}.list");
    path
}

/// Version of `name` already recorded in [`RECORDS`], if installed.
fn installed_version(name: &str) -> Option<Text<32>> {
    let data = fs::read(&record_path(name)).ok()?;
    let manifest = core::str::from_utf8(&data).ok()?;
    let version = manifest
        .lines()
        .find_map(|line| {
            let (k, v) = line.split_once('=')?;
            (k.trim() == "version").then(|| v.trim())
        })
        .filter(|v| !v.is_empty())
        .unwrap_or("?");
    Some(Text::from(version))
}

fn describe(error: Error) -> &'static str {
    let (english, polish) = error.describe();
    tr(english, polish)
}

/// Whether installing `package` touches `/system/` (drivers, system binaries, etc.).
fn needs_admin(package: &Package) -> bool {
    package
        .files()
        .flatten()
        .any(|entry| !entry.path.starts_with("/user/") || entry.path.starts_with(package::LINUX))
}

fn is_admin() -> bool {
    fs::session().is_none_or(|session| session.admin)
}

/// The beginning of a package, with its manifest, and the size of the whole file. The contents
/// are read in parts, so that a package may be larger than the memory.
fn read_head(path: &str) -> Result<core::result::Result<(Shm, usize), Error>> {
    let size = fs::stat(path)?.size;
    if size < package::HEAD {
        return Ok(Err(Error::NotPackage));
    }
    let head = fs::read_part(path, 0, package::HEAD)?;
    match Package::head_len(&head) {
        Ok(len) if len <= size => Ok(Ok((fs::read_part(path, 0, len)?, size))),
        Ok(_) => Ok(Err(Error::Damaged)),
        Err(error) => Ok(Err(error)),
    }
}

/// Reads the file `entry` of the package at `path`, whose contents start at `place`, in parts,
/// gives each with its offset to `part` and tells whether the digest is right.
fn each_part(
    path: &str,
    (place, entry): (usize, Entry),
    mut part: impl FnMut(usize, &[u8]) -> Result<()>,
) -> Result<bool> {
    let mut sum = Sha256::new();
    let mut done = 0;
    while done < entry.size {
        let len = fs::PART.min(entry.size - done);
        let data = fs::read_part(path, (place + done) as u64, len)?;
        if data.len() != len {
            return Err(errno::EIO);
        }
        sum.update(&data);
        part(done, &data)?;
        done += len;
    }
    Ok(sum.finish() == entry.sum)
}

/// The digests of all files.
fn check_sums(
    path: &str,
    package: &Package,
    progress: &mut Progress,
) -> Result<core::result::Result<(), Error>> {
    for (number, file) in package.placed().enumerate() {
        let good = each_part(path, file, |_, data| {
            progress.add(data.len());
            Ok(())
        })?;
        if !good {
            return Ok(Err(Error::Sum(number)));
        }
        progress.add(FILE_COST);
    }
    Ok(Ok(()))
}

/// So many bytes take as long as creating a file.
const FILE_COST: usize = 64 * 1024;

/// The work of reading or writing all files of `package`.
fn cost(package: &Package) -> usize {
    package.total_size() + package.files().count() * FILE_COST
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
        draw_install(window, Some(package), None, State::Ready);
    }
    let mut check = |path: &str, package: &Package| {
        let mut progress = Progress::new(window, tr("Checking", "Sprawdzanie"), cost(package));
        check_sums(path, package, &mut progress)
    };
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
        Ok(_) => State::Ready,
    };
    let package = parsed.ok().and_then(|p| p.ok());
    let installed = package.as_ref().and_then(|p| installed_version(p.name()));
    loop {
        draw_install(window, package.as_ref(), installed.as_deref(), state);
        let pressed = match window.event(60_000) {
            Some(Event::Key(KeyCode::Esc, _)) => return Ok(()),
            Some(Event::Key(KeyCode::Enter, _)) => Some(true),
            Some(Event::Click { x, y, .. }) if button().contains(x, y) => Some(true),
            Some(Event::Click { x, y, .. }) if cancel().contains(x, y) => Some(false),
            _ => None,
        };
        match (pressed, state, &package) {
            (Some(true), State::Ready, Some(package)) if package.has_driver() => {
                state = State::Warned;
                sound::play(Sound::Exclamation);
            }
            (Some(true), State::Ready | State::Warned, Some(package)) => {
                let mut progress =
                    Progress::new(window, tr("Installing", "Instalowanie"), cost(package));
                state = match install(path, package, &mut progress) {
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

/// Writes the files of a checked package and its record.
fn install(source: &str, package: &Package, progress: &mut Progress) -> Result<()> {
    if !is_admin() && needs_admin(package) {
        return Err(errno::EPERM);
    }
    let old = fs::read(&record_path(package.name())).ok();
    let old_manifest = old.as_deref().and_then(|o| core::str::from_utf8(o).ok());
    let mut old_files = Paths::new(old_manifest.unwrap_or(""));
    let mut owned = |path: &str| old_files.contains(path);
    let state = package.get("state").and_then(|path| fs::read(path).ok());
    let state = state.map(|data| sha256::digest(&data));
    let kept = Kept::new(package, old_manifest.unwrap_or(""), state);
    // Nothing of another package or of the user is replaced.
    for entry in package.files().flatten() {
        if !kept.contains(entry.path) && fs::stat(entry.path).is_ok() && !owned(entry.path) {
            return Err(EXISTS);
        }
    }
    if !has_space(package, &kept) {
        return Err(NO_SPACE);
    }
    let _ = fs::make_dir(RECORDS);
    let record = record_path(package.name());
    if old.is_none() {
        // First of all: if the computer is turned off in the middle, the files that are there belong
        // to the package, so it can be installed again or removed.
        fs::write(&record, package.manifest.as_bytes())?;
    }
    let mut written = 0;
    let mut result = Ok(());
    let mut batch = Batch::new()?;
    let mut folder = "";
    for file in package.placed() {
        if kept.contains(file.1.path) {
            progress.add(FILE_COST + file.1.size);
            written += 1;
            continue;
        }
        let parent = file.1.path.rsplit_once('/').map_or("", |p| p.0);
        if parent != folder {
            result = make_parents(&mut batch, file.1.path);
            folder = parent;
        }
        result = result.and_then(|()| write_file(source, file, &mut batch, progress));
        progress.add(FILE_COST);
        // Also a file that is only partly there is removed.
        written += 1;
        if result.is_err() {
            break;
        }
    }
    if let Err(code) = result.and_then(|()| batch.finish()) {
        for entry in package.files().flatten().take(written) {
            if !kept.contains(entry.path) && !owned(entry.path) {
                batch.remove(entry.path)?;
            }
        }
        batch.finish()?;
        if old.is_none() {
            let _ = fs::remove(&record);
        }
        return Err(code);
    }
    for folder in package.values("folder").filter(|f| !kept.contains(f)) {
        make_parents(&mut batch, folder)?;
        batch.make_dir(folder)?;
    }
    // Files of the older version that the new one no longer has.
    if let Some(old) = old_manifest {
        let mut new_files = Paths::new(package.manifest);
        for entry in package::files(old).flatten() {
            if !new_files.contains(entry.path) && !kept.contains(entry.path) {
                remove_file(&mut batch, entry.path)?;
            }
        }
    }
    batch.finish()?;
    fs::write(&record, package.manifest.as_bytes())
}

/// Whether the files of `package` fit into the free space of `/user` and `/system`.
fn has_space(package: &Package, kept: &Kept) -> bool {
    const BLOCK: usize = 4096;
    let mut enough = true;
    let _ = fs::partitions(|part| {
        let files = package.files().flatten().filter(|entry| {
            let rest = entry.path.strip_prefix(part.path);
            rest.is_some_and(|rest| rest.starts_with('/')) && !kept.contains(entry.path)
        });
        // Every file and its name also need a little.
        let needed = files.map(|entry| (entry.size.div_ceil(BLOCK).max(1) * BLOCK + 256) as u64);
        enough &= needed.sum::<u64>() <= part.free_bytes;
    });
    enough
}

/// The paths of the files in a manifest. Asked in their order, each is found at once.
struct Paths<'a> {
    manifest: &'a str,
    /// Bytes in front of the line to look at first.
    next: usize,
}

impl<'a> Paths<'a> {
    fn new(manifest: &'a str) -> Self {
        Self { manifest, next: 0 }
    }

    fn contains(&mut self, path: &str) -> bool {
        for (from, to) in [(self.next, self.manifest.len()), (0, self.next)] {
            let mut place = from;
            while place < to {
                let line = self.manifest[place..].lines().next().unwrap_or("");
                place += line.len() + 1;
                // `file=<size> <sha256> <path>`
                if line.starts_with("file=") && line.splitn(3, ' ').nth(2) == Some(path) {
                    self.next = place.min(self.manifest.len());
                    return true;
                }
            }
        }
        false
    }
}

/// Writes `entry` of the package at `source`, in parts if it is large.
fn write_file(
    source: &str,
    file: (usize, Entry),
    batch: &mut Batch,
    progress: &mut Progress,
) -> Result<()> {
    let entry = file.1;
    let large = entry.size > fs::PART;
    if large {
        // Its folder may still be missing.
        batch.finish()?;
        fs::create(entry.path, entry.size as u64)?;
    } else if entry.size == 0 {
        batch.write(entry.path, &[])?;
    }
    let good = each_part(source, file, |offset, data| {
        progress.add(data.len());
        if large {
            fs::write_part(entry.path, offset as u64, data)
        } else {
            batch.write(entry.path, data)
        }
    })?;
    // Checked before, so the package changed in the meantime.
    if good { Ok(()) } else { Err(errno::EIO) }
}

/// Creates the folders above `path` that are missing.
fn make_parents(batch: &mut Batch, path: &str) -> Result<()> {
    let mut end = 0;
    while let Some(next) = path[end + 1..].find('/') {
        end += 1 + next;
        let dir = &path[..end];
        if fs::stat(dir).is_err() {
            batch.make_dir(dir)?;
        }
    }
    Ok(())
}

/// Removes a file of a package and the folders above it that it leaves empty.
fn remove_file(batch: &mut Batch, path: &str) -> Result<()> {
    if package::allowed(path) {
        batch.remove(path)?;
        remove_parents(batch, path)?;
    }
    Ok(())
}

/// Removes the folders of `path` that are empty now.
fn remove_parents(batch: &mut Batch, path: &str) -> Result<()> {
    let mut dir = path;
    while let Some((parent, _)) = dir.rsplit_once('/')
        && package::allowed(parent)
    {
        batch.remove(parent)?;
        dir = parent;
    }
    Ok(())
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

fn manifest_value<'a>(manifest: &'a [u8], key: &str) -> &'a str {
    let text = core::str::from_utf8(manifest).unwrap_or("");
    text.lines()
        .find_map(|line| {
            let (k, value) = line.split_once('=')?;
            (k.trim() == key).then(|| value.trim())
        })
        .unwrap_or("")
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
