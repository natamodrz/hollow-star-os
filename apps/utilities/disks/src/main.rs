#![no_std]
#![no_main]

//! Disk management. One page has the disks with their partitions, and tools that test them. The
//! other one shows how full the open partitions are, what takes the space, and formats them.

#[path = "../../../install/src/disk.rs"]
mod disk;
mod tools;

use core::cell::RefCell;
use core::fmt::Write;

use disk::{BUFFER, RemoteDisk};
use libdelta::delta_abi::{
    FORMAT_GPT, FORMAT_MBR, KeyCode, LAUNCH_FOLDER, LAUNCH_NOTICE, MSG_SD_INFO, SVC_BLK, SVC_SD,
    SVC_USB, SdIoPacket, pack_msg, unpack_msg,
};
use libdelta::{Shm, fs, port_call, println, service_lookup};
use libdelta_ui::client::{self, Event, Window};
use libdelta_ui::field::{self, Field};
use libdelta_ui::i18n::tr;
use libdelta_ui::theme::{CYAN, OK_GREEN, WARN_RED};
use libdelta_ui::{
    ACCENT, ACCENT_AMBER, Align, BG, BORDER, Canvas, MUTED, PANEL, PANEL_ALT, Rect, TEXT, Text,
    font,
};
use tools::{Job, Report};
use vfs_core::disk::{Disk, SECTOR};
use vfs_core::{MAX_DISKS, PARTITION_DELTAFS, PARTITION_FAT32, PARTITION_LINUX, partitions};

const WIDTH: i32 = 640;
const HEIGHT: i32 = 460;
const MARGIN: i32 = 16;
const MOST_MOUNTS: usize = 12;
/// Height of the page tabs.
const TABS: i32 = 40;
const MOST_USB: usize = 2;
const MOST_FOUND: usize = MAX_DISKS + 2 * MOST_USB;
/// Disks that fit into the window.
const SEEN: usize = 4;

#[derive(Clone, Copy)]
struct Found {
    /// Its driver, and its number there.
    server: usize,
    number: usize,
    /// `usb` or `sd` for disks that can be unplugged, which may be erased as a whole.
    driver: Option<&'static str>,
    name: Text<40>,
    sectors: u64,
    parts: [Option<(u8, u64, u64)>; vfs_core::MAX_PARTITIONS],
}

#[derive(Clone, Copy, Default)]
struct Mount {
    path: Text<24>,
    /// Name of its disk, if this is the folder of the disk.
    name: Text<32>,
    kind: Text<12>,
    total: u64,
    free: u64,
    writable: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Disks,
    Partitions,
}

struct Disks {
    page: Page,
    disks: [Option<Found>; MOST_FOUND],
    /// A disk, for the tools.
    disk: usize,
    mounts: [Mount; MOST_MOUNTS],
    count: usize,
    /// A mounted partition.
    selected: usize,
    /// What was chosen for the selected partition, while asking whether to erase it.
    format: Option<Choice>,
    /// The new name of the selected partition, while it is typed.
    rename: Option<Field>,
}

/// File systems that can be made, with the names shown.
const SYSTEMS: [(u8, &str); 2] = [(PARTITION_FAT32, "FAT32"), (PARTITION_DELTAFS, "DeltaFS")];

/// How to format: the file system, the partition table of the whole disk (0 for only the
/// partition, or `FORMAT_MBR` and `FORMAT_GPT`), and the name.
#[derive(Clone, Copy)]
struct Choice {
    kind: u8,
    table: u64,
    name: Field,
    /// The whole disk chosen on the page of disks, which may have no partition that can be read.
    disk: Option<usize>,
}

/// Characters of names that every system can read.
const NAME_CHARACTERS: &str =
    "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789 -_!#$%&()";
/// The longest name of FAT32.
const NAME_LENGTH: usize = 11;

/// Ways to format, with the names shown.
fn tables() -> [(u64, &'static str); 3] {
    [
        (0, tr("Only this partition", "Tylko ta partycja")),
        (FORMAT_MBR, tr("Whole disk, MBR", "Cały dysk, MBR")),
        (FORMAT_GPT, tr("Whole disk, GPT", "Cały dysk, GPT")),
    ]
}

/// Buttons of the two pages.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tool {
    Wipe,
    Rename,
    Speed,
    Surface,
    Details,
    Files,
    Usage,
    Eject,
    Format,
}

impl Page {
    fn tools(self) -> &'static [Tool] {
        match self {
            Self::Disks => &[Tool::Speed, Tool::Surface, Tool::Details, Tool::Wipe],
            Self::Partitions => &[
                Tool::Files,
                Tool::Usage,
                Tool::Rename,
                Tool::Eject,
                Tool::Format,
            ],
        }
    }
}

impl Tool {
    fn label(self) -> &'static str {
        match self {
            Self::Speed => tr("Speed test", "Test szybkości"),
            Self::Surface => tr("Check surface", "Sprawdź powierzchnię"),
            Self::Details => tr("Details", "Szczegóły"),
            Self::Files => tr("Show files", "Pokaż pliki"),
            Self::Usage => tr("What takes space", "Co zajmuje miejsce"),
            Self::Eject => tr("Eject", "Wysuń"),
            Self::Format => tr("Format...", "Formatuj..."),
            Self::Wipe => tr("Format disk...", "Formatuj dysk..."),
            Self::Rename => tr("Name...", "Nazwa..."),
        }
    }
}

/// What is above the pages.
#[expect(
    clippy::large_enum_variant,
    reason = "there is only one, without a heap"
)]
enum Over<'a> {
    Nothing,
    Job(Job<'a>),
    Report(Report),
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    let mut window = match Window::open(tr("Disks", "Dyski"), WIDTH as usize, HEIGHT as usize) {
        Ok(window) => window,
        Err(code) => {
            println!("No window: error {code}");
            return 1;
        }
    };
    let Ok(buffer) = Shm::new(BUFFER) else {
        return 1;
    };
    let buffer = RefCell::new(buffer);
    let mut disks = Disks {
        page: Page::Disks,
        disks: [None; MOST_FOUND],
        disk: 0,
        mounts: [Mount::default(); MOST_MOUNTS],
        count: 0,
        selected: 0,
        format: None,
        rename: None,
    };
    find_disks(&mut disks.disks, &buffer);
    let mut over = Over::Nothing;
    loop {
        if let Over::Job(job) = &mut over {
            job.step();
        } else {
            read_mounts(&mut disks);
        }
        let canvas = &mut window.canvas();
        draw(canvas, &disks);
        match &over {
            Over::Job(job) => draw_report(canvas, &job.report),
            Over::Report(report) => draw_report(canvas, report),
            Over::Nothing => {}
        }
        window.present();
        let busy = matches!(&over, Over::Job(job) if !job.report.done);
        let event = window.event(if busy { 1 } else { 2000 });
        if !matches!(over, Over::Nothing) {
            match event {
                Some(Event::Key(KeyCode::Esc | KeyCode::Enter, _)) => over = Over::Nothing,
                Some(Event::Click { x, y, .. }) if dialog_buttons()[1].contains(x, y) => {
                    over = Over::Nothing;
                }
                _ => {}
            }
            continue;
        }
        if let Some(mut name) = disks.rename {
            let [cancel, save] = dialog_buttons();
            disks.rename = match event {
                Some(Event::Key(KeyCode::Esc, _)) => None,
                Some(Event::Click { x, y, .. }) if cancel.contains(x, y) => None,
                Some(Event::Key(KeyCode::Enter, _)) => rename(&disks, &name),
                Some(Event::Click { x, y, .. }) if save.contains(x, y) => rename(&disks, &name),
                Some(Event::Key(key, character)) => {
                    type_name(&mut name, key, character);
                    Some(name)
                }
                _ => Some(name),
            };
            continue;
        }
        if let Some(mut choice) = disks.format {
            let other_kind = SYSTEMS[usize::from(choice.kind == SYSTEMS[0].0)].0;
            // Removable disks only: the system's disk keeps its table.
            let first = usize::from(choice.disk.is_some());
            let ways = if choice.disk.is_some() || whole_disk_allowed(&disks) {
                3
            } else {
                1
            };
            let table_at = tables()
                .iter()
                .position(|t| t.0 == choice.table)
                .unwrap_or(0);
            let with_table = |i: usize| Choice {
                table: tables()[(i % ways).max(first)].0,
                ..choice
            };
            disks.format = match event {
                Some(Event::Key(KeyCode::Esc, _)) => None,
                Some(Event::Key(KeyCode::Tab, _)) => Some(Choice {
                    kind: other_kind,
                    ..choice
                }),
                Some(Event::Key(KeyCode::Down, _)) if first == 1 => {
                    Some(with_table(table_at % 2 + 1))
                }
                Some(Event::Key(KeyCode::Up, _)) if first == 1 => {
                    Some(with_table(table_at % 2 + 1))
                }
                Some(Event::Key(KeyCode::Down, _)) => Some(with_table(table_at + 1)),
                Some(Event::Key(KeyCode::Up, _)) => Some(with_table(table_at + ways - 1)),
                Some(Event::Key(KeyCode::Enter, _)) => {
                    format(&mut window, &mut disks, choice, &buffer)
                }
                Some(Event::Key(key, character)) => {
                    type_name(&mut choice.name, key, character);
                    Some(choice)
                }
                Some(Event::Click { x, y, .. }) => {
                    let [cancel, erase] = dialog_buttons();
                    let system = (0..SYSTEMS.len()).find(|i| system_button(*i).contains(x, y));
                    let table = (first..ways).find(|i| table_button(*i).contains(x, y));
                    match (system, table) {
                        (Some(i), _) => Some(Choice {
                            kind: SYSTEMS[i].0,
                            ..choice
                        }),
                        (_, Some(i)) => Some(with_table(i)),
                        _ if erase.contains(x, y) => {
                            format(&mut window, &mut disks, choice, &buffer)
                        }
                        _ if cancel.contains(x, y) => None,
                        _ => Some(choice),
                    }
                }
                _ => Some(choice),
            };
            continue;
        }
        let (chosen, count) = match disks.page {
            Page::Disks => {
                let count = disks.disks.iter().flatten().count();
                (&mut disks.disk, count.min(SEEN))
            }
            Page::Partitions => (&mut disks.selected, disks.count),
        };
        let count = count.max(1);
        match event {
            Some(Event::Key(KeyCode::Esc, _)) => return 0,
            Some(Event::Key(KeyCode::Down | KeyCode::Tab, _)) => *chosen = (*chosen + 1) % count,
            Some(Event::Key(KeyCode::Up, _)) => *chosen = (*chosen + count - 1) % count,
            Some(Event::Key(KeyCode::Left | KeyCode::Right, _)) => {
                disks.turn(match disks.page {
                    Page::Disks => Page::Partitions,
                    Page::Partitions => Page::Disks,
                });
            }
            Some(Event::Key(KeyCode::Enter, _)) => {
                let tool = match disks.page {
                    Page::Disks => Tool::Details,
                    Page::Partitions => Tool::Files,
                };
                over = disks.use_tool(tool, &buffer);
            }
            Some(Event::Click { x, y, .. }) => {
                if let Some(page) = [Page::Disks, Page::Partitions]
                    .into_iter()
                    .enumerate()
                    .find(|(i, _)| tab(*i).contains(x, y))
                {
                    disks.turn(page.1);
                }
                let tools = disks.page.tools();
                if let Some(i) =
                    (0..tools.len()).find(|i| tool_button(*i, tools.len()).contains(x, y))
                {
                    over = disks.use_tool(tools[i], &buffer);
                }
                match disks.page {
                    Page::Disks => {
                        let places = disks.disks.iter().flatten().count().min(SEEN);
                        if let Some(i) = (0..places).find(|i| disk_row(*i).contains(x, y)) {
                            disks.disk = i;
                        }
                    }
                    Page::Partitions => {
                        if let Some(i) = (0..disks.count).find(|i| mount_row(*i).contains(x, y)) {
                            disks.selected = i;
                        }
                    }
                }
            }
            _ => {}
        }
        // Disks come and go.
        if event.is_none() && disks.page == Page::Disks {
            find_disks(&mut disks.disks, &buffer);
        }
    }
}

impl Disks {
    fn turn(&mut self, page: Page) {
        self.page = page;
    }

    fn found(&self) -> Option<&Found> {
        self.disks.iter().flatten().nth(self.disk)
    }

    fn mount(&self) -> Option<&Mount> {
        self.mounts[..self.count].get(self.selected)
    }

    /// Whether a button does something for what is chosen.
    fn usable(&self, tool: Tool) -> bool {
        match tool {
            Tool::Speed | Tool::Surface | Tool::Details => self.found().is_some(),
            Tool::Files | Tool::Usage => self.mount().is_some(),
            Tool::Eject => self.mount().is_some_and(|m| fs::can_eject(&m.path)),
            Tool::Format => can_format(self),
            Tool::Wipe => self.found().is_some_and(|f| f.driver.is_some()),
            Tool::Rename => {
                can_format(self)
                    && self
                        .mount()
                        .is_some_and(|m| m.writable && matches!(&*m.kind, "FAT32" | "DeltaFS"))
            }
        }
    }

    fn use_tool<'a>(&mut self, tool: Tool, buffer: &'a RefCell<Shm>) -> Over<'a> {
        if !self.usable(tool) {
            return Over::Nothing;
        }
        let disk = || {
            let found = self.found()?;
            RemoteDisk::open(found.server, found.number, buffer).ok()
        };
        match tool {
            Tool::Speed => disk().map_or(Over::Nothing, |disk| Over::Job(Job::speed(disk))),
            Tool::Surface => disk().map_or(Over::Nothing, |disk| Over::Job(Job::surface(disk))),
            Tool::Details => self
                .found()
                .map_or(Over::Nothing, |f| Over::Report(details(f))),
            Tool::Usage => self
                .mount()
                .map_or(Over::Nothing, |mount| Over::Job(Job::usage(&mount.path))),
            Tool::Files => {
                open(self);
                Over::Nothing
            }
            Tool::Eject => {
                if let Some(mount) = self.mount() {
                    match fs::eject(&mount.path) {
                        Ok(()) => {
                            let text =
                                tr("You can unplug the disk now.", "Możesz już odłączyć dysk.");
                            let _ = client::show_message(LAUNCH_NOTICE, text);
                        }
                        Err(code) => drop(client::show_error(&mount.path, code)),
                    }
                }
                Over::Nothing
            }
            Tool::Format => {
                self.format = Some(Choice {
                    kind: PARTITION_FAT32,
                    table: 0,
                    name: name_field(""),
                    disk: None,
                });
                Over::Nothing
            }
            Tool::Wipe => {
                self.format = Some(Choice {
                    kind: PARTITION_FAT32,
                    table: FORMAT_MBR,
                    name: name_field(""),
                    disk: Some(self.disk),
                });
                Over::Nothing
            }
            Tool::Rename => {
                let mut name = Text::<40>::default();
                if let Some(mount) = self.mount() {
                    let _ = fs::disks(|disk| {
                        if disk.path == &*mount.path {
                            name = Text::from(disk.name);
                        }
                    });
                }
                self.rename = Some(name_field(&name));
                Over::Nothing
            }
        }
    }
}

/// Numbers of a disk and of its partitions.
fn details(found: &Found) -> Report {
    let mut report = Report::new(tr("Details of the disk", "Szczegóły dysku"));
    report.line("Model", &found.name);
    let mut text = Text::<96>::default();
    let bytes = found.sectors * SECTOR as u64;
    let _ = write!(text, "{} ({bytes} B)", &*size(bytes));
    report.line(tr("Size", "Pojemność"), &text);
    text = Text::default();
    let _ = write!(text, "{} x {SECTOR} B", found.sectors);
    report.line(tr("Sectors", "Sektory"), &text);
    let table = match found.parts.iter().flatten().next() {
        Some((0xEE, ..)) => "GPT",
        Some(_) => "MBR",
        None => tr("none", "brak"),
    };
    report.line(tr("Partition table", "Tablica partycji"), table);
    for (number, part) in (1..).zip(&found.parts) {
        let Some((code, start, sectors)) = *part else {
            continue;
        };
        let mut label = Text::<24>::default();
        let _ = write!(label, "{} {number}", tr("Part", "Część"));
        text = Text::default();
        let bytes = size(sectors * SECTOR as u64);
        let from = tr("from sector", "od sektora");
        let _ = write!(
            text,
            "{} ({code:02X}), {}, {from} {start}",
            kind(code).0,
            &*bytes
        );
        report.line(&label, &text);
    }
    report.done = true;
    report
}

fn name_field(name: &str) -> Field {
    Field::new(name, Some(NAME_CHARACTERS))
}

/// Takes a key for a name, which FAT32 keeps short.
fn type_name(name: &mut Field, key: KeyCode, character: char) {
    let mut longer = *name;
    longer.key(key, character);
    if longer.text.chars().count() <= NAME_LENGTH {
        *name = longer;
    }
}

/// Gives the chosen partition the typed name. Asks no more afterwards.
fn rename(disks: &Disks, name: &Field) -> Option<Field> {
    if let Some(mount) = disks.mount()
        && let Err(code) = fs::set_label(&mount.path, name.text.trim())
    {
        let _ = client::show_error(&mount.path, code);
    }
    None
}

/// Shows the files of the chosen partition.
fn open(disks: &Disks) {
    if let Some(mount) = disks.mount() {
        let _ = client::open_path(LAUNCH_FOLDER, &mount.path);
    }
}

/// The chosen partition, unless the system needs it.
fn can_format(disks: &Disks) -> bool {
    disks
        .mount()
        .is_some_and(|m| !matches!(m.path.trim_matches('/'), "system" | "user" | "boot"))
}

/// A USB disk or a memory card, whose whole disk may be erased.
fn whole_disk_allowed(disks: &Disks) -> bool {
    disks.mount().is_some_and(|m| {
        let name = m.path.trim_matches('/');
        name.starts_with("usb") || name.starts_with("sd")
    })
}

/// Erases the chosen partition, or its whole disk. Asks no more afterwards.
fn format(
    window: &mut Window,
    disks: &mut Disks,
    choice: Choice,
    buffer: &RefCell<Shm>,
) -> Option<Choice> {
    let mut path = Text::<24>::default();
    match choice
        .disk
        .and_then(|i| disks.disks.iter().flatten().nth(i))
    {
        Some(found) => {
            let driver = found.driver.unwrap_or("usb");
            let _ = write!(path, "/dev/{driver}/{}", found.number);
        }
        None => path = disks.mounts[disks.selected].path,
    }
    let mut canvas = window.canvas();
    let area = dialog_area();
    canvas.rounded(area, 12, PANEL_ALT, 255);
    canvas.outline(area, 12, ACCENT);
    canvas.text_centered(
        &font::BOLD,
        area,
        tr("Formatting...", "Formatowanie..."),
        TEXT,
    );
    window.present();
    let how = choice.table | u64::from(choice.kind);
    let done = fs::format_named(&path, how, choice.name.text.trim());
    if let Err(code) = done {
        let _ = client::show_error(&path, code);
    }
    // The table may say something else now.
    find_disks(&mut disks.disks, buffer);
    None
}

/// Fixed disks and those at USB ports, with their partition tables.
fn find_disks(found: &mut [Option<Found>; MOST_FOUND], buffer: &RefCell<Shm>) {
    *found = [None; MOST_FOUND];
    let mut places = found.iter_mut();
    let mut add = |server, number, driver| {
        let Ok(mut disk) = RemoteDisk::open(server, number, buffer) else {
            return;
        };
        let name = match disk.name() {
            "RAM disk" => tr("Live system (memory)", "System live (pamięć)"),
            "" => tr("USB disk", "Dysk USB"),
            name => name,
        };
        if let Some(place) = places.next() {
            *place = Some(Found {
                server,
                number,
                driver,
                name: Text::from(name),
                sectors: disk.sectors(),
                parts: partitions(&mut disk),
            });
        }
    };
    if let Ok(server) = service_lookup(SVC_BLK)
        && buffer.borrow().allow(server).is_ok()
    {
        (0..MAX_DISKS).for_each(|number| add(server, number, None));
    }
    for (service, driver) in [(SVC_USB, "usb"), (SVC_SD, "sd")] {
        let Ok(server) = service_lookup(service) else {
            continue;
        };
        if buffer.borrow().allow(server).is_err() {
            continue;
        }
        let numbers = (0..MOST_USB).filter_map(|index| usb_number(server, index));
        numbers.for_each(|number| add(server, number, Some(driver)));
    }
}

/// Number of a disk in the list of the USB or card driver.
fn usb_number(server: usize, index: usize) -> Option<usize> {
    let request = SdIoPacket {
        lba: 0,
        shm_id: 0,
        count: 0,
        status: -1 - index as i32,
    };
    let reply = port_call(server, &pack_msg(MSG_SD_INFO, &request)).ok()?;
    let reply = unpack_msg::<SdIoPacket>(&reply)?;
    (reply.status == 0).then_some(reply.count as usize)
}

fn read_mounts(disks: &mut Disks) {
    let mut count = 0;
    let _ = fs::partitions(|partition| {
        if let Some(place) = disks.mounts.get_mut(count) {
            *place = Mount {
                path: Text::from(partition.path),
                name: Text::default(),
                kind: Text::from(partition.kind),
                total: partition.total_bytes,
                free: partition.free_bytes,
                writable: partition.writable,
            };
            count += 1;
        }
    });
    disks.count = count;
    disks.selected = disks.selected.min(count.saturating_sub(1));
    let _ = fs::disks(|disk| {
        let mounts = disks.mounts[..count].iter_mut();
        if let Some(mount) = mounts.into_iter().find(|m| &*m.path == disk.path)
            && !matches!(disk.path, "/user" | "/system")
        {
            mount.name = Text::from(disk.name);
        }
    });
}

fn size(bytes: u64) -> Text<16> {
    let mut text = Text::default();
    let mb = bytes / 1_000_000;
    let _ = if mb >= 1000 {
        write!(text, "{}.{} GB", mb / 1000, mb % 1000 / 100)
    } else {
        write!(text, "{mb} MB")
    };
    text
}

fn kind(kind: u8) -> (&'static str, u32) {
    match kind {
        PARTITION_DELTAFS => ("DeltaFS", ACCENT),
        PARTITION_FAT32 | 0x0B => ("FAT32", OK_GREEN),
        PARTITION_LINUX => ("Linux", CYAN),
        0x07 => ("NTFS", 0x005C_A8FF),
        0x05 | 0x0F | 0x85 => (tr("Extended", "Rozszerzona"), MUTED),
        _ => (tr("Other", "Inna"), MUTED),
    }
}

fn tab(i: usize) -> Rect {
    Rect::new(MARGIN + i as i32 * 130, 8, 122, 28)
}

fn disk_row(i: usize) -> Rect {
    let y = TABS + 12 + i as i32 * 84;
    Rect::new(MARGIN - 6, y, WIDTH - 2 * MARGIN + 12, 80)
}

fn mount_row(i: usize) -> Rect {
    let y = TABS + 14 + i as i32 * 28;
    Rect::new(MARGIN, y, WIDTH - 2 * MARGIN, 24)
}

/// Buttons at the lower edge, of the same width.
fn tool_button(i: usize, count: usize) -> Rect {
    const GAP: i32 = 10;
    let count = count as i32;
    let w = (WIDTH - 2 * MARGIN - GAP * (count - 1)) / count;
    Rect::new(MARGIN + i as i32 * (w + GAP), HEIGHT - MARGIN - 38, w, 38)
}

fn dialog_area() -> Rect {
    Rect::new(MARGIN + 20, 56, WIDTH - 2 * MARGIN - 40, 360)
}

fn system_button(i: usize) -> Rect {
    let area = dialog_area();
    Rect::new(area.x + 20 + i as i32 * 150, area.y + 96, 140, 34)
}

fn table_button(i: usize) -> Rect {
    let area = dialog_area();
    Rect::new(area.x + 20 + i as i32 * 180, area.y + 170, 170, 34)
}

/// Cancel, and Format.
fn dialog_buttons() -> [Rect; 2] {
    let area = dialog_area();
    let y = area.y + area.h - 52;
    [
        Rect::new(area.x + area.w - 280, y, 120, 34),
        Rect::new(area.x + area.w - 150, y, 130, 34),
    ]
}

/// Asks whether to erase the chosen partition, with which file system and partition table.
fn draw_dialog(canvas: &mut Canvas, disks: &Disks, choice: Choice) {
    let kind = choice.kind;
    let area = dialog_area();
    canvas.rounded(area, 12, PANEL, 255);
    canvas.outline(area, 12, WARN_RED);
    let mut title: Text<96> = Text::default();
    let whole = choice
        .disk
        .and_then(|i| disks.disks.iter().flatten().nth(i));
    match whole {
        Some(found) => {
            let _ = write!(title, "{} {}?", tr("Format", "Sformatować"), &*found.name);
        }
        None => {
            let path = &*disks.mounts[disks.selected].path;
            let _ = write!(title, "{} {path}?", tr("Format", "Sformatować"));
        }
    }
    canvas.text_wrapped(
        &font::BOLD,
        Rect::new(area.x + 20, area.y + 16, area.w - 40, 24),
        &title,
        TEXT,
        Align::Left,
    );
    let warning = match whole {
        Some(_) => tr(
            "All partitions and files of the disk will be erased.",
            "Wszystkie partycje i pliki dysku zostaną usunięte.",
        ),
        None => tr(
            "All files on it will be erased.",
            "Wszystkie pliki na niej zostaną usunięte.",
        ),
    };
    canvas.text_wrapped(
        &font::TEXT,
        Rect::new(area.x + 20, area.y + 42, area.w - 40, 34),
        warning,
        WARN_RED,
        Align::Left,
    );
    let hint = tr("File system:", "System plików:");
    canvas.text(&font::TEXT, area.x + 20, area.y + 72, hint, MUTED);
    for (i, (code, name)) in SYSTEMS.into_iter().enumerate() {
        let button = system_button(i);
        let chosen = code == kind;
        canvas.rounded(button, 8, if chosen { PANEL_ALT } else { BG }, 255);
        canvas.outline(button, 8, if chosen { ACCENT } else { BORDER });
        canvas.text_centered(
            &font::BOLD,
            button,
            name,
            if chosen { ACCENT_AMBER } else { TEXT },
        );
    }
    if whole.is_some() || whole_disk_allowed(disks) {
        let hint = tr("Partition table:", "Tablica partycji:");
        canvas.text(&font::TEXT, area.x + 20, area.y + 146, hint, MUTED);
        let first = usize::from(whole.is_some());
        for (i, (table, name)) in tables().into_iter().enumerate().skip(first) {
            let button = table_button(i);
            let chosen = table == choice.table;
            canvas.rounded(button, 8, if chosen { PANEL_ALT } else { BG }, 255);
            canvas.outline(button, 8, if chosen { ACCENT } else { BORDER });
            let color = if chosen { ACCENT_AMBER } else { TEXT };
            canvas.text_centered(&font::BOLD, button, name, color);
        }
        let about = match choice.table {
            0 => tr(
                "The other partitions of the disk stay as they are.",
                "Pozostałe partycje dysku zostają bez zmian.",
            ),
            FORMAT_MBR => tr(
                "All partitions are erased. MBR: read by every computer, up to 2 TiB.",
                "Wszystkie partycje zostaną usunięte. MBR: czyta go każdy komputer, do 2 TiB.",
            ),
            _ => tr(
                "All partitions are erased. GPT: for UEFI and disks above 2 TiB.",
                "Wszystkie partycje zostaną usunięte. GPT: dla UEFI i dysków ponad 2 TiB.",
            ),
        };
        let color = if choice.table == 0 { MUTED } else { WARN_RED };
        canvas.text_wrapped(
            &font::TEXT,
            Rect::new(area.x + 20, area.y + 212, area.w - 40, 36),
            about,
            color,
            Align::Left,
        );
    }
    canvas.text(
        &font::TEXT,
        area.x + 20,
        area.y + 248,
        tr("Name:", "Nazwa:"),
        MUTED,
    );
    let hint = if choice.kind == PARTITION_FAT32 {
        "HOLLOW"
    } else {
        "DATA"
    };
    choice.name.draw(canvas, name_area(), true, hint);
    let [cancel, erase] = dialog_buttons();
    canvas.rounded(cancel, 8, PANEL_ALT, 255);
    canvas.outline(cancel, 8, BORDER);
    canvas.text_centered(&font::BOLD, cancel, tr("Cancel", "Anuluj"), TEXT);
    canvas.rounded(erase, 8, WARN_RED, 255);
    canvas.text_centered(&font::BOLD, erase, tr("Format", "Formatuj"), TEXT);
}

fn name_area() -> Rect {
    let area = dialog_area();
    Rect::new(area.x + 20, area.y + 268, 220, field::HEIGHT)
}

/// Asks for a new name of the chosen partition.
fn draw_rename(canvas: &mut Canvas, disks: &Disks, name: &Field) {
    let area = dialog_area();
    canvas.rounded(area, 12, PANEL, 255);
    canvas.outline(area, 12, ACCENT);
    let mut title: Text<64> = Text::default();
    let path = disks.mount().map_or("", |m| &m.path);
    let _ = write!(title, "{} {path}", tr("Name of", "Nazwa"));
    canvas.text_wrapped(
        &font::BOLD,
        Rect::new(area.x + 20, area.y + 16, area.w - 40, 24),
        &title,
        TEXT,
        Align::Left,
    );
    let about = tr(
        "Shown in Files and on other computers. At most 11 letters.",
        "Widać ją w Plikach i na innych komputerach. Najwyżej 11 znaków.",
    );
    canvas.text_wrapped(
        &font::TEXT,
        Rect::new(area.x + 20, area.y + 42, area.w - 40, 36),
        about,
        MUTED,
        Align::Left,
    );
    name.draw(
        canvas,
        Rect::new(area.x + 20, area.y + 80, 260, field::HEIGHT),
        true,
        "",
    );
    let [cancel, save] = dialog_buttons();
    canvas.rounded(cancel, 8, PANEL_ALT, 255);
    canvas.outline(cancel, 8, BORDER);
    canvas.text_centered(&font::BOLD, cancel, tr("Cancel", "Anuluj"), TEXT);
    canvas.rounded(save, 8, ACCENT, 255);
    canvas.text_centered(&font::BOLD, save, tr("Save", "Zapisz"), BG);
}

/// What a tool has found out until now.
fn draw_report(canvas: &mut Canvas, report: &Report) {
    let area = dialog_area();
    canvas.rounded(area, 12, PANEL, 255);
    canvas.outline(area, 12, ACCENT);
    canvas.text_wrapped(
        &font::TITLE,
        Rect::new(area.x + 20, area.y + 16, area.w - 40, 34),
        report.title,
        TEXT,
        Align::Left,
    );
    let [_, button] = dialog_buttons();
    let mut y = area.y + 54;
    for line in &report.lines[..report.count] {
        if y >= button.y - 8 {
            break;
        }
        y += canvas
            .text_wrapped(
                &font::TEXT,
                Rect::new(area.x + 20, y, area.w - 40, button.y - 8 - y),
                line,
                TEXT,
                Align::Left,
            )
            .max(20)
            + 4;
    }
    if !report.done {
        let bar = Rect::new(area.x + 20, button.y + 14, button.x - area.x - 40, 8);
        canvas.rounded(bar, 4, PANEL_ALT, 255);
        let part = (bar.w as i64 * i64::from(report.part) / 1000) as i32;
        canvas.rounded(Rect::new(bar.x, bar.y, part.max(8), bar.h), 4, ACCENT, 255);
    }
    let label = match report.done {
        true => tr("Close", "Zamknij"),
        false => tr("Stop", "Zatrzymaj"),
    };
    canvas.rounded(button, 8, PANEL_ALT, 255);
    canvas.outline(button, 8, BORDER);
    canvas.text_centered(&font::BOLD, button, label, TEXT);
}

fn draw(canvas: &mut Canvas, disks: &Disks) {
    canvas.fill(canvas.clip(), BG);
    for (i, (page, label)) in [
        (Page::Disks, tr("Disks", "Dyski")),
        (Page::Partitions, tr("Partitions", "Partycje")),
    ]
    .into_iter()
    .enumerate()
    {
        let chosen = page == disks.page;
        canvas.rounded(tab(i), 8, if chosen { PANEL_ALT } else { BG }, 255);
        if chosen {
            canvas.outline(tab(i), 8, ACCENT);
        }
        let color = if chosen { ACCENT_AMBER } else { MUTED };
        canvas.text_centered(&font::BOLD, tab(i), label, color);
    }
    canvas.fill(Rect::new(MARGIN, TABS + 2, WIDTH - 2 * MARGIN, 1), BORDER);
    match disks.page {
        Page::Disks => draw_disks(canvas, disks),
        Page::Partitions => draw_mounts(canvas, disks),
    }
    let tools = disks.page.tools();
    for (i, tool) in tools.iter().enumerate() {
        let button = tool_button(i, tools.len());
        canvas.rounded(button, 8, PANEL_ALT, 255);
        canvas.outline(button, 8, BORDER);
        let color = if disks.usable(*tool) { TEXT } else { MUTED };
        let label_area = Rect::new(button.x + 5, button.y, (button.w - 10).max(1), button.h);
        canvas.text_centered(&font::BOLD, label_area, tool.label(), color);
    }
    if let Some(choice) = disks.format {
        draw_dialog(canvas, disks, choice);
    }
    if let Some(name) = &disks.rename {
        draw_rename(canvas, disks, name);
    }
}

fn draw_disks(canvas: &mut Canvas, disks: &Disks) {
    for (i, found) in disks.disks.iter().flatten().take(SEEN).enumerate() {
        let row = disk_row(i);
        let y = row.y + 6;
        if i == disks.disk {
            canvas.rounded(row, 8, PANEL_ALT, 120);
            canvas.outline(row, 8, ACCENT);
        }
        let mut title: Text<64> = Text::default();
        let bytes = found.sectors * SECTOR as u64;
        let _ = write!(title, "{}   {}", &*found.name, &*size(bytes));
        canvas.text(&font::TEXT, MARGIN, y, &title, TEXT);
        // The partitions where they are on the disk.
        let bar = Rect::new(MARGIN, y + 20, WIDTH - 2 * MARGIN, 26);
        canvas.rounded(bar, 6, PANEL, 255);
        canvas.outline(bar, 6, BORDER);
        let mut legend = MARGIN;
        for (number, part) in found.parts.iter().enumerate() {
            let Some((code, start, sectors)) = *part else {
                continue;
            };
            let total = found.sectors.max(1);
            let x = bar.x + (bar.w as u64 * start / total) as i32;
            let w = ((bar.w as u64 * sectors / total) as i32).max(3);
            let (name, color) = kind(code);
            canvas.rounded(Rect::new(x + 1, bar.y + 3, w - 2, bar.h - 6), 4, color, 200);
            let mut text: Text<48> = Text::default();
            let _ = write!(
                text,
                "{} {}: {name}, {}",
                tr("Part", "Część"),
                number + 1,
                &*size(sectors * SECTOR as u64)
            );
            legend = canvas.text(&font::TEXT, legend, y + 52, &text, MUTED) + 16;
        }
        if found.parts.iter().all(Option::is_none) {
            canvas.text(
                &font::TEXT,
                MARGIN,
                y + 52,
                tr("No partitions", "Brak partycji"),
                MUTED,
            );
        }
    }
}

fn draw_mounts(canvas: &mut Canvas, disks: &Disks) {
    for (i, mount) in disks.mounts[..disks.count].iter().enumerate() {
        let row = mount_row(i);
        if row.y + row.h > tool_button(0, 1).y - 4 {
            break;
        }
        let chosen = i == disks.selected;
        if chosen {
            canvas.rounded(row, 6, PANEL_ALT, 255);
            canvas.outline(row, 6, ACCENT);
        }
        let color = if chosen { ACCENT_AMBER } else { TEXT };
        let end = canvas.text(&font::TEXT, row.x + 8, row.y + 4, &mount.path, color);
        canvas.text(&font::TEXT, end + 10, row.y + 4, &mount.name, MUTED);
        canvas.text(&font::TEXT, row.x + 210, row.y + 4, &mount.kind, MUTED);
        let used = mount.total.saturating_sub(mount.free);
        let bar = Rect::new(row.x + 290, row.y + 8, 120, 8);
        canvas.rounded(bar, 4, PANEL, 255);
        let filled = (used * bar.w as u64 / mount.total.max(1)) as i32;
        let full = mount.free < mount.total / 10;
        if filled > 0 {
            canvas.rounded(
                Rect::new(bar.x, bar.y, filled.max(8), 8),
                4,
                if full { WARN_RED } else { ACCENT },
                255,
            );
        }
        let mut text: Text<48> = Text::default();
        let _ = write!(text, "{} {}", &*size(mount.free), tr("free", "wolne"));
        if !mount.writable {
            let _ = write!(text, ", {}", tr("read only", "tylko odczyt"));
        }
        canvas.text(&font::TEXT, bar.x + bar.w + 12, row.y + 4, &text, MUTED);
    }
}
