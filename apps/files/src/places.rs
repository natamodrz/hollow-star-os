//! List of places at the left edge of a window: pinned folders, disks and the network.

use libdelta::delta_abi::errno;
use libdelta::{Result, fs};
use libdelta_ui::i18n::tr;
use libdelta_ui::{
    ACCENT_DIM, BORDER, Canvas, MUTED, PANEL, Rect, TEXT, Text, client, font, icons, settings,
};

use crate::items::{DESKTOP, Path};

pub const WIDTH: i32 = 172;
/// Narrower windows have no list.
const NARROWEST: i32 = 400;
const TITLE: i32 = 24;
const ROW: i32 = 28;
const MAX_PINS: usize = 6;
const MAX_DISKS: usize = 8;
const DOCUMENTS: &str = "/user/documents";
const MUSIC: &str = "/user/music";
/// Folders that are pinned at first.
const PINS: &str = "/user/desktop|/user/documents|/user/music";
pub const FOLDERS: [&str; 2] = [DOCUMENTS, MUSIC];

#[derive(Default)]
pub struct Places {
    pins: [Option<Path>; MAX_PINS],
    disks: [Option<Path>; MAX_DISKS],
    disk_names: [Text<40>; MAX_DISKS],
}

impl Places {
    pub fn new() -> Self {
        let mut places = Self::default();
        let mut free = places.disks.iter_mut().zip(&mut places.disk_names);
        let _ = fs::disks(|disk| {
            if let Some((path, name)) = free.next() {
                *path = Some(Path::from(disk.path));
                *name = Text::from(disk.name);
            }
        });
        places.read_pins();
        places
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
            (tr("Network", "Sieć"), &[]),
        ];
        for (title, paths) in groups {
            visit(Rect::new(6, y, WIDTH - 12, TITLE), title, None);
            y += TITLE;
            for path in paths.iter().flatten() {
                visit(Rect::new(6, y, WIDTH - 12, ROW - 2), "", Some(path));
                y += ROW;
            }
            y += 4;
        }
        // Network places appear here as soon as there is a driver.
        let none = tr("Not connected", "Brak połączenia");
        visit(Rect::new(6, y - 4, WIDTH - 12, TITLE), none, None);
    }

    /// Folder at a point.
    pub fn hit(&self, top: i32, x: i32, y: i32) -> Option<Path> {
        let mut found = None;
        self.lines(top, |area, _, path| {
            if area.contains(x, y) {
                found = path.copied();
            }
        });
        found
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
                Some(disk) if titles == 2 => ("disk", &*self.disk_names[disk]),
                _ => describe(path),
            };
            if let Some(icon) = icons::small(icon) {
                canvas.icon(icon, row.x + 6, row.y + 1, 24);
            }
            let name = font::TEXT.shorten(name, row.w - 42);
            canvas.text(&font::TEXT, row.x + 36, row.y + 8, &name, TEXT);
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
        _ => ("folder", name),
    }
}
