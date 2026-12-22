//! List of places at the left edge of a window: pinned folders, disks and the network.

use core::fmt::Write;

use libdelta::delta_abi::{NET_FOLDER, errno};
use libdelta::{Result, fs};
use libdelta_ui::i18n::tr;
use libdelta_ui::{
    ACCENT_DIM, BORDER, Canvas, MUTED, PANEL, PANEL_ALT, Rect, TEXT, Text, client, font, icons,
    settings,
};

use crate::connect::{self, Saved};
use crate::items::{self, DESKTOP, Item, Kind, Path};

pub const WIDTH: i32 = 172;
/// Narrower windows have no list.
const NARROWEST: i32 = 400;
const TITLE: i32 = 24;
const ROW: i32 = 28;
const MAX_PINS: usize = 6;
pub const MAX_DISKS: usize = 8;
const MAX_NETWORK: usize = 6;
const DOCUMENTS: &str = "/user/documents";
const MUSIC: &str = "/user/music";
/// Folders that are pinned at first.
const PINS: &str = "/user/desktop|/user/documents|/user/music";
/// Folder that a virtual machine shares with the computer that runs it (`drv-host`).
const SHARED: &str = "/user/Mac";
pub const FOLDERS: [&str; 2] = [DOCUMENTS, MUSIC];

#[derive(Default)]
pub struct Places {
    pins: [Option<Path>; MAX_PINS],
    disks: [Option<Path>; MAX_DISKS],
    disk_names: [Text<40>; MAX_DISKS],
    kinds: [Option<Kind>; MAX_DISKS],
    /// [`SHARED`], if it exists, and the network drives.
    network: [Option<Path>; 1 + MAX_NETWORK],
    /// Servers that were connected before, as `net://` and their name.
    known: [Option<Path>; MAX_NETWORK],
}

/// What the user can click in the list.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    Folder(Path),
    /// A server that is not connected now, as `net://` and its name.
    Server(Path),
    /// The button that adds a network drive.
    Add,
}

/// Number of the title of the network places.
const NETWORK: i32 = 3;

/// The button at the right end of a title.
fn add_button(title: Rect) -> Rect {
    Rect::new(title.x + title.w - 25, title.y + 2, 22, 20)
}

/// Where a click next to the name of a disk ejects it.
const EJECT: i32 = 26;

impl Places {
    pub fn new() -> Self {
        let mut places = Self::default();
        places.read_disks();
        places.read_pins();
        places
    }

    /// Returns whether disks were plugged in or out, or the shared folder has appeared.
    pub fn read_disks(&mut self) -> bool {
        let mut disks = [None; MAX_DISKS];
        let mut names = [Text::default(); MAX_DISKS];
        let mut count = 0;
        let _ = fs::disks(|disk| {
            if count < MAX_DISKS {
                let mut name = Text::from(disk.name);
                if names[..count].contains(&name) {
                    name.push_str(" 2");
                }
                (disks[count], names[count]) = (Some(Path::from(disk.path)), name);
                count += 1;
            }
        });
        let changed = disks != self.disks || names != self.disk_names;
        if changed {
            let kind = |disk: Option<Path>| disk.map(|path| Kind::of_disk(&path));
            self.kinds = disks.map(kind);
        }
        (self.disks, self.disk_names) = (disks, names);
        let shared = fs::stat(SHARED).is_ok_and(|found| found.is_dir);
        let mut network = [None; 1 + MAX_NETWORK];
        network[0] = shared.then(|| Path::from(SHARED));
        if let Ok(list) = fs::list(NET_FOLDER) {
            let names = core::str::from_utf8(&list).unwrap_or("").lines();
            let names = names.filter_map(Item::parse);
            for (place, item) in network[1..].iter_mut().zip(names) {
                *place = items::join(NET_FOLDER, &item.name).ok();
            }
        }
        let changed = changed | (core::mem::replace(&mut self.network, network) != network);
        if changed {
            self.read_known();
        }
        changed
    }

    /// Finds the servers from earlier that are not connected.
    pub fn read_known(&mut self) {
        let network = self.network;
        let connected = |saved: &Saved| {
            let mut drives = network[1..].iter().flatten();
            drives.any(|path| path.rsplit_once('/').is_some_and(|p| p.1 == saved.name))
        };
        let list = connect::load();
        let mut saved = Saved::all(&list).filter(|saved| !connected(saved));
        self.known = [(); MAX_NETWORK].map(|()| {
            saved.next().map(|saved| {
                let mut place = Path::default();
                let _ = write!(place, "net://{}", saved.name);
                place
            })
        });
    }

    /// Whether a network drive is connected.
    pub fn has(&self, drive: &str) -> bool {
        self.network.iter().flatten().any(|path| &**path == drive)
    }

    /// Folders, names and kinds of the disks that can be ejected.
    pub fn removable(&self) -> impl Iterator<Item = (&Path, &str, Kind)> {
        let disks = self.disks.iter().zip(&self.disk_names).zip(&self.kinds);
        let disks = disks.filter_map(|((path, name), kind)| {
            Some((path.as_ref()?, &**name, kind.unwrap_or(Kind::Disk)))
        });
        disks.filter(|disk| fs::can_eject(disk.0))
    }

    /// Other windows may have changed them.
    pub fn read_pins(&mut self) {
        let settings = settings::load();
        let pins = settings::get(&settings, "pinned").unwrap_or(PINS);
        let mut pins = pins.split('|').filter(|pin| !pin.is_empty());
        self.pins = [(); MAX_PINS].map(|()| pins.next().map(Path::from));
    }

    pub fn pin(&mut self, path: &str) -> Result<()> {
        if self.pins.iter().flatten().any(|pin| &**pin == path) {
            return Ok(());
        }
        let free = self.pins.iter_mut().find(|pin| pin.is_none());
        // The list uses this character.
        let free = free.filter(|_| !path.contains('|')).ok_or(errno::EINVAL)?;
        *free = Some(Path::from(path));
        self.save()
    }

    pub fn unpin(&mut self, path: &str) -> Result<()> {
        for pin in &mut self.pins {
            pin.take_if(|pin| &**pin == path);
        }
        self.save()
    }

    pub fn is_pinned(&self, path: &str) -> bool {
        self.pins.iter().flatten().any(|pin| &**pin == path)
    }

    fn save(&self) -> Result<()> {
        let mut text = Text::<400>::default();
        for pin in self.pins.iter().flatten() {
            text.push_str(pin);
            text.push_str("|");
        }
        settings::save(&settings::set(&settings::load(), "pinned", &text))?;
        client::settings_changed()
    }

    /// How much of a window of this width the list needs.
    pub fn width(window: i32) -> i32 {
        if window < NARROWEST { 0 } else { WIDTH }
    }

    /// Calls `visit` with the place of each line from `top` on. Titles have no path.
    fn lines(&self, top: i32, mut visit: impl FnMut(Rect, &'static str, Option<&Path>)) {
        let mut y = top + 6;
        let groups = [
            (tr("Pinned", "Przypięte"), &self.pins[..]),
            (tr("Disks", "Dyski"), &self.disks[..]),
            (tr("Network", "Sieć"), &self.network[..]),
        ];
        let known = self.known.iter().flatten();
        for (title, paths) in groups {
            visit(Rect::new(6, y, WIDTH - 12, TITLE), title, None);
            y += TITLE;
            let more = known.clone().filter(|_| paths.len() == self.network.len());
            for path in paths.iter().flatten().chain(more) {
                visit(Rect::new(6, y, WIDTH - 12, ROW - 2), "", Some(path));
                y += ROW;
            }
            y += 4;
        }
        if self.network.iter().any(Option::is_some) || known.count() > 0 {
            return;
        }
        let none = tr("No network places", "Brak miejsc sieciowych");
        visit(Rect::new(6, y - 4, WIDTH - 12, TITLE), none, None);
    }

    /// What is at a point.
    pub fn hit(&self, top: i32, x: i32, y: i32) -> Option<Hit> {
        let mut found = None;
        let mut titles = 0;
        self.lines(top, |area, _, path| {
            titles += i32::from(path.is_none());
            if path.is_none() && titles == NETWORK && add_button(area).contains(x, y) {
                found = Some(Hit::Add);
            } else if area.contains(x, y) {
                found = path.map(|path| match path.starts_with("net://") {
                    true => Hit::Server(*path),
                    false => Hit::Folder(*path),
                });
            }
        });
        found
    }

    /// Whether a click at this place is for ejecting the disk.
    pub fn ejects(&self, path: &str, x: i32) -> bool {
        let drive = fs::network_drive(path).is_some() || self.removable().any(|d| **d.0 == *path);
        x >= WIDTH - 6 - EJECT && drive
    }

    /// `open` is the folder that the window shows.
    pub fn draw(&self, canvas: &mut Canvas, area: Rect, open: &str) {
        canvas.fill(area, PANEL);
        canvas.fill(Rect::new(area.w - 1, area.y, 1, area.h), BORDER);
        let clip = canvas.clip();
        canvas.set_clip(clip.intersect(area));
        let mut titles = 0;
        self.lines(area.y, |row, title, path| {
            let Some(path) = path else {
                titles += 1;
                let (letters, x) = match titles {
                    ..=3 => (&font::BOLD, row.x + 6),
                    _ => (&font::TEXT, row.x + 8),
                };
                canvas.text(letters, x, row.y + 7, title, MUTED);
                if titles == NETWORK {
                    let button = add_button(row);
                    canvas.rounded(button, 6, PANEL_ALT, 255);
                    canvas.icon(&icons::PLUS, button.x - 1, button.y - 2, 24);
                }
                return;
            };
            if &**path == open {
                canvas.rounded(row, 6, ACCENT_DIM, 255);
            }
            let disk = self
                .disks
                .iter()
                .position(|disk| disk.as_ref() == Some(path));
            let (icon, name) = match disk {
                Some(disk) if titles == 2 => {
                    let icon = match self.kinds[disk] {
                        Some(Kind::Disc) => "disc",
                        Some(Kind::AudioCd) => "audiocd",
                        Some(Kind::Card) => "sdcard",
                        _ if fs::is_removable(path) => "stick",
                        _ => "disk",
                    };
                    (icon, &*self.disk_names[disk])
                }
                _ => describe(path),
            };
            let mut room = row.w - 42;
            let known = path.starts_with("net://");
            if titles == 2 && fs::can_eject(path) || fs::network_drive(path).is_some() {
                room -= EJECT;
                let x = row.x + row.w - EJECT + 1;
                canvas.icon(&icons::EJECT, x, row.y + 1, 24);
            }
            if let Some(icon) = icons::small(icon) {
                canvas.icon(icon, row.x + 6, row.y + 1, 24);
            }
            let name = font::TEXT.shorten(name, room);
            // Servers that are not connected are grey.
            let color = if known { MUTED } else { TEXT };
            canvas.text(&font::TEXT, row.x + 36, row.y + 8, &name, color);
        });
        canvas.set_clip(clip);
    }
}

/// Icon and name of a folder.
fn describe(path: &str) -> (&'static str, &str) {
    let name = path.rsplit_once('/').map_or(path, |p| p.1);
    match path {
        DESKTOP => ("computer", tr("Desktop", "Pulpit")),
        DOCUMENTS => ("text", tr("Documents", "Dokumenty")),
        MUSIC => ("player", tr("Music", "Muzyka")),
        SHARED => ("folder", tr("Mac folder", "Folder Maca")),
        _ if fs::is_network(path) || path.starts_with("net://") => ("network", name),
        _ => ("folder", name),
    }
}
