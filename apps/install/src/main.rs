#![no_std]
#![no_main]

//! Installs Hollow Star OS on a hard disk or SSD, next to other systems or on the whole disk
//! (TBA-1.5). It runs on the system started from a USB stick, a disc or the network, whose live
//! disk carries GRUB and the kernel in `/system/install`.

mod disk;

use core::cell::RefCell;
use core::fmt::Write;

use disk::{BUFFER, RemoteDisk};
use libdelta::delta_abi::{GUARDIAN_CANCELLED, GUARDIAN_OK, KeyCode, POWER_CMD_REBOOT, SVC_BLK};
use libdelta::{
    Shm, fs, guardian, println, process_user, reboot, service_lookup, vm_allocate, wait_pid,
};
use libdelta_ui::client::{self, Event, Window};
use libdelta_ui::i18n::tr;
use libdelta_ui::theme::WARN_RED;
use libdelta_ui::{
    ACCENT, ACCENT_AMBER, BG, BORDER, Canvas, MUTED, PANEL, PANEL_ALT, Rect, TEXT, Text, font,
    settings,
};
use vfs_core::disk::{CACHE_BYTES, Cached, Disk, SECTOR};
use vfs_core::install::{self, Choice, Files, Grub, Plan, Survey, Table};
use vfs_core::{MAX_DISKS, PARTITION_DELTAFS, accounts};

const WIDTH: i32 = 580;
const HEIGHT: i32 = 400;
const MARGIN: i32 = 28;
const PAYLOAD: &str = "/system/install";
/// What stays on the live system only. The installed one asks for its own first account, which then
/// gets the files copied from the account of the live system.
const SKIPPED: [&str; 3] = [PAYLOAD, "/user/desktop/Install.hsapp", accounts::FILE];
const ARCH: &str = if cfg!(target_arch = "x86_64") {
    "x86_64"
} else {
    "x86"
};
const PAGE: usize = 4096;
/// The rows of the place page.
const CHOICES: [Choice; 3] = [Choice::FreeSpace, Choice::Reinstall, Choice::WholeDisk];

/// A disk that the system could go to.
#[derive(Clone, Copy)]
struct Found {
    number: usize,
    name: Text<40>,
    survey: Survey,
    /// Why it cannot be used, in both languages.
    unusable: Option<(&'static str, &'static str)>,
    /// Hollow Star OS is already on it.
    has_system: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    /// The system was not started from a USB stick, disc or the network.
    Unavailable,
    Disks,
    Place,
    Sure,
    Done,
    Failed,
}

struct Installer {
    page: Page,
    disks: [Option<Found>; MAX_DISKS],
    disk: usize,
    choice: Choice,
    /// The install button was pressed once.
    armed: bool,
    failure: (&'static str, &'static str),
}

/// A failed step, in both languages.
type Failure = (&'static str, &'static str);

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    // For the language of the title.
    let _ = settings::load();
    // Only the system writes sectors.
    let refused = match process_user(0) {
        Ok(0) => None,
        _ => match ask_guardian() {
            Ok(()) => return 0,
            Err(failure) => Some(failure),
        },
    };
    let title = tr("Install Hollow Star OS", "Instalacja Hollow Star OS");
    let mut window = match Window::open(title, WIDTH as usize, HEIGHT as usize) {
        Ok(window) => window,
        Err(code) => {
            println!("No window: error {code}");
            return 1;
        }
    };
    let mut installer = Installer {
        page: Page::Disks,
        disks: [None; MAX_DISKS],
        disk: 0,
        choice: Choice::FreeSpace,
        armed: false,
        failure: ("", ""),
    };
    if let Some(failure) = refused {
        installer.page = Page::Failed;
        installer.failure = failure;
    } else if fs::stat(PAYLOAD).is_err() {
        installer.page = Page::Unavailable;
    } else {
        find_disks(&mut installer.disks);
        installer.disk = first_usable(&installer.disks).unwrap_or(0);
    }
    loop {
        draw(&mut window.canvas(), &installer);
        window.present();
        let action = match window.event(1000) {
            Some(Event::Key(KeyCode::Enter, _)) => Action::Next,
            Some(Event::Key(KeyCode::Esc, _)) => Action::Back,
            Some(Event::Key(KeyCode::Up | KeyCode::Left, _)) => Action::Move(-1),
            Some(Event::Key(KeyCode::Down | KeyCode::Right | KeyCode::Tab, _)) => Action::Move(1),
            Some(Event::Click { x, y, .. }) => installer.clicked(x, y),
            _ => Action::None,
        };
        if installer.act(action, &mut window) {
            return 0;
        }
    }
}

/// Lets Guardian start this program again with the rights of the system, and waits for its end.
fn ask_guardian() -> Result<(), Failure> {
    // Its path, an empty argument, and no variables.
    const COMMAND: &[u8] = b"/user/desktop/Install.hsapp/exec\0\0\0";
    let reply = guardian::run(COMMAND, "", "").map(|reply| (reply.code, reply.number()));
    match reply {
        Ok((GUARDIAN_OK, pid)) => {
            let _ = wait_pid(pid as usize);
            Ok(())
        }
        Ok((GUARDIAN_CANCELLED, _)) => Ok(()),
        other => {
            println!("Guardian did not start the installer: {other:?}");
            Err((
                "Only an administrator can install the system.",
                "Tylko administrator może zainstalować system.",
            ))
        }
    }
}

#[derive(Clone, Copy)]
enum Action {
    None,
    Next,
    Back,
    Move(i32),
    Pick(usize),
}

impl Installer {
    fn usable(&self) -> impl Iterator<Item = usize> + '_ {
        (0..MAX_DISKS).filter(|&i| self.disks[i].is_some_and(|d| d.unusable.is_none()))
    }

    fn found(&self) -> Option<&Found> {
        self.disks[self.disk].as_ref()
    }

    fn plan(&self, choice: Choice) -> Option<Plan> {
        install::plan(&self.found()?.survey, choice).ok()
    }

    fn clicked(&self, x: i32, y: i32) -> Action {
        if next_button().contains(x, y) {
            return Action::Next;
        }
        if self.page != Page::Done && back_button().contains(x, y) {
            return Action::Back;
        }
        let rows = match self.page {
            Page::Disks => MAX_DISKS,
            Page::Place => CHOICES.len(),
            _ => 0,
        };
        (0..rows)
            .find(|&i| row(i).contains(x, y))
            .map_or(Action::None, Action::Pick)
    }

    /// Returns whether the program ends.
    fn act(&mut self, action: Action, window: &mut Window) -> bool {
        match (self.page, action) {
            (Page::Unavailable | Page::Failed, Action::Next | Action::Back) => return true,
            (Page::Disks, Action::Back) => return true,
            (Page::Disks, Action::Pick(i))
                if self.disks[i].is_some_and(|d| d.unusable.is_none()) =>
            {
                self.disk = i;
            }
            (Page::Disks, Action::Move(step)) => {
                let mut usable = [0; MAX_DISKS];
                let mut count = 0;
                for i in self.usable() {
                    usable[count] = i;
                    count += 1;
                }
                if count > 0 {
                    let place = usable[..count].iter().position(|&i| i == self.disk);
                    let place = place.unwrap_or(0) as i32 + step;
                    self.disk = usable[place.rem_euclid(count as i32) as usize];
                }
            }
            (Page::Disks, Action::Next) if self.found().is_some_and(|d| d.unusable.is_none()) => {
                let first = [Choice::Reinstall, Choice::FreeSpace, Choice::WholeDisk];
                self.choice = (first.into_iter())
                    .find(|&choice| self.plan(choice).is_some())
                    .unwrap_or(Choice::WholeDisk);
                self.page = Page::Place;
            }
            (Page::Place, Action::Pick(i)) => {
                let choice = CHOICES[i];
                if self.plan(choice).is_some() {
                    self.choice = choice;
                }
            }
            (Page::Place, Action::Move(step)) => {
                let now = CHOICES.iter().position(|&c| c == self.choice).unwrap_or(0) as i32;
                let count = CHOICES.len() as i32;
                if let Some(other) = (1..count)
                    .map(|i| CHOICES[(now + step * i).rem_euclid(count) as usize])
                    .find(|&choice| self.plan(choice).is_some())
                {
                    self.choice = other;
                }
            }
            (Page::Place, Action::Back) => self.page = Page::Disks,
            (Page::Place, Action::Next) if self.plan(self.choice).is_some() => {
                self.armed = false;
                self.page = Page::Sure;
            }
            (Page::Sure, Action::Back) => self.page = Page::Place,
            (Page::Sure, Action::Next) if !self.armed => self.armed = true,
            (Page::Sure, Action::Next) => {
                let found = *self.found().expect("a chosen disk");
                self.page = match run(found.number, self.choice, window) {
                    Ok(()) => Page::Done,
                    Err(failure) => {
                        self.failure = failure;
                        Page::Failed
                    }
                };
            }
            (Page::Done, Action::Next) => {
                // Logs out first. Without the desktop it restarts at once.
                if client::power(POWER_CMD_REBOOT).is_err() {
                    let _ = reboot();
                }
            }
            _ => {}
        }
        false
    }
}

/// Fixed disks of `svc.blk`. Removable ones are served by `svc.usb`, and the live disk is in memory.
fn find_disks(disks: &mut [Option<Found>; MAX_DISKS]) {
    let Ok(server) = service_lookup(SVC_BLK) else {
        return;
    };
    let Ok(buffer) = Shm::new(BUFFER) else { return };
    if buffer.allow(server).is_err() {
        return;
    }
    let buffer = RefCell::new(buffer);
    for (number, place) in disks.iter_mut().enumerate() {
        let Ok(mut disk) = RemoteDisk::open(server, number, &buffer) else {
            continue;
        };
        if disk.name() == "RAM disk" {
            continue;
        }
        let Ok(survey) = install::survey(&mut disk) else {
            continue;
        };
        let has_system = (survey.used.iter().flatten()).any(|used| used.kind == PARTITION_DELTAFS);
        let unusable = if install::plan(&survey, Choice::WholeDisk).is_err() {
            Some(("Too small", "Za mały"))
        } else {
            None
        };
        *place = Some(Found {
            number,
            name: Text::from(disk.name()),
            survey,
            unusable,
            has_system,
        });
    }
}

fn first_usable(disks: &[Option<Found>; MAX_DISKS]) -> Option<usize> {
    (0..MAX_DISKS).find(|&i| disks[i].is_some_and(|d| d.unusable.is_none()))
}

/// Installs the system and shows how far it got.
fn run(number: usize, choice: Choice, window: &mut Window) -> Result<(), Failure> {
    const READING: Failure = (
        "The files of the installer could not be read.",
        "Nie udało się odczytać plików instalatora.",
    );
    const DISK: Failure = (
        "The disk could not be read or written.",
        "Nie udało się odczytać lub zapisać dysku.",
    );
    let unread = |path: &str, code: isize| {
        println!("{path} could not be read: error {code}");
        READING
    };
    let mut show = |done: usize, total: usize, path: &str| {
        draw_progress(&mut window.canvas(), done, total, path);
        window.present();
    };
    show(0, 1, "");
    let server = service_lookup(SVC_BLK).map_err(|_| DISK)?;
    let buffer = Shm::new(BUFFER).map_err(|_| DISK)?;
    buffer.allow(server).map_err(|_| DISK)?;
    let buffer = RefCell::new(buffer);
    let disk = RemoteDisk::open(server, number, &buffer).map_err(|_| DISK)?;
    let memory = vm_allocate(CACHE_BYTES.div_ceil(PAGE)).map_err(|_| DISK)?;
    // SAFETY: fresh zeroed memory of at least this size, used nowhere else and never freed.
    let memory = unsafe { core::slice::from_raw_parts_mut(memory, CACHE_BYTES) };
    let mut disk = Cached::new(disk, memory);

    let read = |name: &str| {
        let mut path = Path::default();
        path.push(PAYLOAD);
        path.push(name);
        fs::read(path.as_str()).map_err(|code| unread(path.as_str(), code))
    };
    let (boot_img, core_img) = (read("/boot.img")?, read("/core.img")?);
    let survey = install::survey(&mut disk).map_err(|_| DISK)?;
    let plan = install::plan(&survey, choice).map_err(|_| DISK)?;
    let grub = Grub {
        boot_img: &boot_img,
        core_img: &core_img,
    };
    let old = install::install(&mut disk, &plan, &grub).map_err(|_| DISK)?;
    let mut files = Files::open(&mut disk, &plan).map_err(|_| DISK)?;
    install::describe(&mut files, &plan, &old, Some(ARCH)).map_err(|_| DISK)?;

    // GRUB for BIOS and UEFI, and the kernel.
    let mut kernel = Path::default();
    let _ = write!(kernel, "/boot/hollow-star/kernel-{ARCH}.elf");
    let boot_files = [
        ("/grub.cfg", "/boot/hollow-star/grub.cfg"),
        ("/kernel.elf", kernel.as_str()),
        ("/BOOTX64.EFI", "/boot/EFI/BOOT/BOOTX64.EFI"),
        ("/BOOTIA32.EFI", "/boot/EFI/BOOT/BOOTIA32.EFI"),
    ];
    for (i, (from, to)) in boot_files.into_iter().enumerate() {
        match read(from) {
            Ok(data) => files.write(to, &data).map_err(|_| DISK)?,
            // A system without UEFI files starts with a BIOS only.
            Err(failure) if i < 2 => return Err(failure),
            Err(_) => {}
        }
    }

    let mut total = 0;
    for top in ["/system", "/user"] {
        walk(&mut Path::from(top), &mut |_, _| {
            total += 1;
            Ok(())
        })?;
    }
    let mut done = 0;
    for top in ["/system", "/user"] {
        walk(&mut Path::from(top), &mut |path, is_dir| {
            done += 1;
            if is_dir {
                files.make_dir(path).map_err(|_| DISK)
            } else {
                show(done, total, path);
                let data = fs::read(path).map_err(|code| unread(path, code))?;
                files.write(path, &data).map_err(|_| DISK)
            }
        })?;
    }
    disk.flush().map_err(|_| DISK)
}

/// Visits everything below `path`, directories before what they hold.
fn walk(
    path: &mut Path,
    visit: &mut dyn FnMut(&str, bool) -> Result<(), Failure>,
) -> Result<(), Failure> {
    const LIST: Failure = (
        "A folder of the system could not be read.",
        "Nie udało się odczytać folderu systemu.",
    );
    let list = fs::list(path.as_str()).map_err(|_| LIST)?;
    let text = core::str::from_utf8(&list).unwrap_or("");
    // `/user` lists the folders of the accounts. The files of this one are copied without its
    // folder, for the first account of the new system.
    let home = fs::home();
    let has_home = path.as_str() == "/user" && *home != *"/user";
    let own = match has_home {
        true => Some(fs::list(&home).map_err(|_| LIST)?),
        false => None,
    };
    let own = own.as_deref().unwrap_or(&[]);
    let own = core::str::from_utf8(own).unwrap_or("").lines();
    let lines = text.lines().map(|line| (line, true));
    for (line, is_shared) in lines.chain(own.map(|line| (line, false))) {
        let (name, is_dir) = if let Some(name) = line.strip_prefix("[DIR]  ") {
            (name.trim_end_matches('/'), true)
        } else if let Some(rest) = line.strip_prefix("[FILE] ") {
            (rest.rsplit_once(" (").map_or(rest, |(name, _)| name), false)
        } else {
            continue;
        };
        if has_home && is_shared != accounts::SHARED.contains(&name) {
            continue;
        }
        let len = path.len;
        if !path.push("/") || !path.push(name) {
            return Err(LIST);
        }
        if !SKIPPED.contains(&path.as_str()) {
            visit(path.as_str(), is_dir)?;
            if is_dir {
                walk(path, visit)?;
            }
        }
        path.len = len;
    }
    Ok(())
}

/// A path without a heap.
struct Path {
    bytes: [u8; 256],
    len: usize,
}

impl Default for Path {
    fn default() -> Self {
        Self {
            bytes: [0; 256],
            len: 0,
        }
    }
}

impl From<&str> for Path {
    fn from(text: &str) -> Self {
        let mut path = Self::default();
        path.push(text);
        path
    }
}

impl Path {
    /// Returns whether there was room.
    fn push(&mut self, text: &str) -> bool {
        let Some(place) = self.bytes.get_mut(self.len..self.len + text.len()) else {
            return false;
        };
        place.copy_from_slice(text.as_bytes());
        self.len += text.len();
        true
    }

    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap_or("")
    }
}

impl Write for Path {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        self.push(text).then_some(()).ok_or(core::fmt::Error)
    }
}

fn size(sectors: u64) -> Text<16> {
    let mut text = Text::default();
    let mb = sectors * SECTOR as u64 / 1_000_000;
    let _ = if mb >= 1000 {
        write!(text, "{}.{} GB", mb / 1000, mb % 1000 / 100)
    } else {
        write!(text, "{mb} MB")
    };
    text
}

fn kind_name(kind: u8) -> &'static str {
    match kind {
        0x07 => "Windows (NTFS)",
        0x0B | 0x0C => "FAT32",
        0x01 | 0x04 | 0x06 | 0x0E => "FAT",
        0x83 => "Linux",
        0x82 => "Linux swap",
        0x05 | 0x0F | 0x85 => tr("Extended", "Rozszerzona"),
        0x27 => tr("Windows recovery", "Odzyskiwanie Windows"),
        0xA5 | 0xA6 | 0xA9 => "BSD",
        0xAF => "macOS",
        _ => tr("Other", "Inna"),
    }
}

fn next_button() -> Rect {
    Rect::new(WIDTH - MARGIN - 200, HEIGHT - MARGIN - 36, 200, 36)
}

fn back_button() -> Rect {
    Rect::new(WIDTH - MARGIN - 320, HEIGHT - MARGIN - 36, 110, 36)
}

fn row(i: usize) -> Rect {
    Rect::new(MARGIN, 112 + i as i32 * 58, WIDTH - 2 * MARGIN, 50)
}

fn heading(canvas: &mut Canvas, title: &str) {
    canvas.fill(canvas.clip(), BG);
    canvas.text(&font::TITLE, MARGIN, 30, "★", ACCENT);
    canvas.text(&font::TITLE, MARGIN + 32, 30, title, TEXT);
    canvas.fill(Rect::new(MARGIN, 66, WIDTH - 2 * MARGIN, 1), BORDER);
}

fn button(canvas: &mut Canvas, area: Rect, label: &str, color: u32) {
    canvas.rounded(area, 8, color, 255);
    canvas.text_centered(&font::BOLD, area, label, BG);
}

fn choice_row(canvas: &mut Canvas, i: usize, chosen: bool, usable: bool, lines: [&str; 2]) {
    let area = row(i);
    canvas.rounded(area, 10, if chosen { PANEL_ALT } else { PANEL }, 255);
    canvas.outline(area, 10, if chosen { ACCENT } else { BORDER });
    let color = match (chosen, usable) {
        (true, _) => ACCENT_AMBER,
        (_, true) => TEXT,
        _ => MUTED,
    };
    canvas.text(&font::BOLD, area.x + 14, area.y + 8, lines[0], color);
    canvas.text(&font::TEXT, area.x + 14, area.y + 28, lines[1], MUTED);
}

fn draw(canvas: &mut Canvas, installer: &Installer) {
    heading(
        canvas,
        tr("Install Hollow Star OS", "Instalacja Hollow Star OS"),
    );
    let found = installer.found();
    let line = |canvas: &mut Canvas, y: i32, text: &str, color: u32| {
        canvas.text(&font::TEXT, MARGIN, y, text, color);
    };
    let (next, back) = match installer.page {
        Page::Unavailable => {
            line(
                canvas,
                88,
                tr(
                    "Start Hollow Star OS from the USB stick, disc or network",
                    "Uruchom Hollow Star OS z pendrive'a, płyty lub sieci,",
                ),
                TEXT,
            );
            line(
                canvas,
                112,
                tr("to install it on a disk.", "aby zainstalować go na dysku."),
                TEXT,
            );
            (tr("Close", "Zamknij"), None)
        }
        Page::Disks => {
            line(
                canvas,
                84,
                tr(
                    "Choose the disk for the system:",
                    "Wybierz dysk dla systemu:",
                ),
                TEXT,
            );
            let mut any = false;
            for (i, found) in installer.disks.iter().enumerate() {
                let Some(found) = found else { continue };
                any = true;
                let mut first: Text<64> = Text::default();
                let _ = write!(first, "{}   {}", &*found.name, &*size(found.survey.sectors));
                let mut second: Text<96> = Text::default();
                let others = found.survey.used.iter().flatten().count();
                let _ = match found.unusable {
                    Some(why) => write!(second, "{}", tr(why.0, why.1)),
                    None if found.has_system => write!(
                        second,
                        "{}",
                        tr(
                            "Hollow Star OS is here: you can install it again",
                            "Hollow Star OS już tu jest: można zainstalować go ponownie"
                        )
                    ),
                    None if found.survey.table == Table::Gpt => {
                        write!(
                            second,
                            "{}",
                            tr("GPT disk: only the whole disk", "Dysk GPT: tylko cały dysk")
                        )
                    }
                    None if others == 0 => write!(second, "{}", tr("Empty", "Pusty")),
                    None => write!(
                        second,
                        "{}: {others}",
                        tr("Partitions of other systems", "Partycje innych systemów")
                    ),
                };
                let usable = found.unusable.is_none();
                choice_row(
                    canvas,
                    i,
                    usable && i == installer.disk,
                    usable,
                    [&first, &second],
                );
            }
            if !any {
                line(
                    canvas,
                    120,
                    tr(
                        "No hard disk or SSD was found.",
                        "Nie znaleziono dysku twardego ani SSD.",
                    ),
                    WARN_RED,
                );
            }
            (tr("Next", "Dalej"), Some(tr("Cancel", "Anuluj")))
        }
        Page::Place => {
            line(
                canvas,
                84,
                tr("Where on the disk?", "W którym miejscu dysku?"),
                TEXT,
            );
            for (i, choice) in CHOICES.into_iter().enumerate() {
                let plan = installer.plan(choice);
                let mut second: Text<96> = Text::default();
                let first = match choice {
                    Choice::FreeSpace => {
                        let _ = match plan {
                            Some(plan) => write!(
                                second,
                                "{} {}. {}",
                                tr("Uses", "Zajmuje"),
                                &*size(plan.user.0 + plan.user.1 - plan.grub),
                                tr("Nothing is erased.", "Nic nie zostanie usunięte.")
                            ),
                            None => write!(
                                second,
                                "{}",
                                tr(
                                    "Not enough free space or partition slots.",
                                    "Za mało wolnego miejsca lub miejsc na partycje."
                                )
                            ),
                        };
                        tr("Next to the other systems", "Obok innych systemów")
                    }
                    Choice::Reinstall => {
                        let _ = match plan {
                            Some(plan) => write!(
                                second,
                                "{} {}. {}",
                                tr("Uses", "Zajmuje"),
                                &*size(plan.user.0 + plan.user.1 - plan.grub),
                                tr(
                                    "Its files are erased, other systems stay.",
                                    "Jego pliki zostaną usunięte, inne systemy zostają."
                                )
                            ),
                            None => write!(
                                second,
                                "{}",
                                tr(
                                    "Hollow Star OS is not on this disk.",
                                    "Na tym dysku nie ma Hollow Star OS."
                                )
                            ),
                        };
                        tr(
                            "Install Hollow Star OS again",
                            "Zainstaluj Hollow Star OS ponownie",
                        )
                    }
                    Choice::WholeDisk => {
                        let _ = write!(
                            second,
                            "{}",
                            tr(
                                "Everything on the disk is erased.",
                                "Wszystko na dysku zostanie usunięte."
                            )
                        );
                        tr("Erase the whole disk", "Wymaż cały dysk")
                    }
                };
                let chosen = choice == installer.choice;
                choice_row(canvas, i, chosen, plan.is_some(), [first, &second]);
            }
            (tr("Next", "Dalej"), Some(tr("Back", "Wstecz")))
        }
        Page::Sure => {
            let found = found.expect("a chosen disk");
            let mut text: Text<96> = Text::default();
            let _ = write!(text, "{}: {}", tr("Disk", "Dysk"), &*found.name);
            line(canvas, 88, &text, TEXT);
            let erases = installer.choice == Choice::WholeDisk;
            let (erased, color) = if erases {
                (
                    tr(
                        "Everything on this disk will be erased.",
                        "Wszystko na tym dysku zostanie usunięte.",
                    ),
                    WARN_RED,
                )
            } else if installer.choice == Choice::Reinstall {
                (
                    tr(
                        "Hollow Star OS here and all its files will be erased.",
                        "Obecny Hollow Star OS i wszystkie jego pliki zostaną usunięte.",
                    ),
                    WARN_RED,
                )
            } else {
                (
                    tr(
                        "Only free space is used. Other systems stay.",
                        "Zajęte zostanie tylko wolne miejsce. Inne systemy zostają.",
                    ),
                    TEXT,
                )
            };
            line(canvas, 116, erased, color);
            let mut y = 144;
            let plan = installer.plan(installer.choice);
            if !erases {
                for used in plan.iter().flat_map(|plan| plan.keep).flatten() {
                    let mut text: Text<96> = Text::default();
                    let _ = write!(
                        text,
                        "{} {}: {}, {}",
                        tr("Partition", "Partycja"),
                        used.slot + 1,
                        kind_name(used.kind),
                        &*size(used.sectors)
                    );
                    line(canvas, y, &text, MUTED);
                    y += 22;
                }
            }
            let others =
                (plan.iter().flat_map(|plan| plan.keep).flatten()).any(|used| used.bootable);
            if others && !erases {
                line(
                    canvas,
                    y + 12,
                    tr(
                        "The start menu will offer Hollow Star OS and the other systems.",
                        "Menu startowe zaproponuje Hollow Star OS i inne systemy.",
                    ),
                    MUTED,
                );
            }
            let label = match (installer.armed, installer.choice) {
                (false, _) => tr("Install", "Zainstaluj"),
                (true, Choice::FreeSpace) => tr("Yes, install", "Tak, instaluj"),
                (true, _) => tr("Yes, erase and install", "Tak, wymaż i instaluj"),
            };
            (label, Some(tr("Back", "Wstecz")))
        }
        Page::Done => {
            line(
                canvas,
                88,
                tr(
                    "Hollow Star OS is installed.",
                    "Hollow Star OS jest zainstalowany.",
                ),
                TEXT,
            );
            line(
                canvas,
                116,
                tr(
                    "Take out the USB stick or disc, then restart.",
                    "Wyjmij pendrive'a lub płytę i uruchom ponownie.",
                ),
                MUTED,
            );
            (tr("Restart", "Uruchom ponownie"), None)
        }
        Page::Failed => {
            line(
                canvas,
                88,
                tr("Installing failed.", "Instalacja nie powiodła się."),
                WARN_RED,
            );
            let failure = installer.failure;
            line(canvas, 116, tr(failure.0, failure.1), TEXT);
            (tr("Close", "Zamknij"), None)
        }
    };
    let danger =
        installer.page == Page::Sure && installer.armed && installer.choice != Choice::FreeSpace;
    button(
        canvas,
        next_button(),
        next,
        if danger { WARN_RED } else { ACCENT },
    );
    if let Some(back) = back {
        canvas.rounded(back_button(), 8, PANEL_ALT, 255);
        canvas.text_centered(&font::BOLD, back_button(), back, TEXT);
    }
}

fn draw_progress(canvas: &mut Canvas, done: usize, total: usize, path: &str) {
    heading(canvas, tr("Installing…", "Instalowanie…"));
    canvas.text(
        &font::TEXT,
        MARGIN,
        88,
        tr("Do not switch the computer off.", "Nie wyłączaj komputera."),
        TEXT,
    );
    let bar = Rect::new(MARGIN, 140, WIDTH - 2 * MARGIN, 14);
    canvas.rounded(bar, 7, PANEL_ALT, 255);
    let filled = (bar.w as usize * done / total.max(1)) as i32;
    if filled > 0 {
        canvas.rounded(
            Rect::new(bar.x, bar.y, filled.max(14), bar.h),
            7,
            ACCENT,
            255,
        );
    }
    canvas.text(&font::TEXT, MARGIN, 170, path, MUTED);
}
