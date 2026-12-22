//! Icons that can be selected, opened, renamed and moved.

use core::fmt::Write;

use libdelta::delta_abi::{
    ARROW_SHIFT, CLIPBOARD_SIZE, ClockPacket, KeyCode, LAUNCH_DELETE, LAUNCH_FACE, LAUNCH_FOLDER,
    LAUNCH_FONT, LAUNCH_INFO, LAUNCH_NOTICE, LAUNCH_PACKAGE, LAUNCH_PICTURE, LAUNCH_PROGRAM,
    LAUNCH_SOUND, LAUNCH_TEXT, LAUNCH_WALLPAPER, NET_FOLDER, errno, pointer_btn,
};
use libdelta::{Result, clock, fs, uptime_ms};
use libdelta_ui::client::{self, Event, MenuBar, Pointer, drag_path, open_path};
use libdelta_ui::i18n::tr;
use libdelta_ui::scroll::{self, ScrollBar};
use libdelta_ui::sound::{self, Sound};
use libdelta_ui::wallpaper::{self, Movement, Painted};
use libdelta_ui::{
    ACCENT, ACCENT_AMBER, ACCENT_DIM, BG, BORDER, Canvas, MUTED, PANEL, PANEL_ALT, Rect, TEXT,
    Text, font, icons, menu, settings,
};

use crate::items::{self, DESKTOP, Item, Kind, Path, TRASH};
use crate::places::{Hit, MAX_DISKS, Places};
use crate::spots::Spots;
use crate::{connect, copy};

const MAX_ITEMS: usize = 150;
const CELL_WIDTH: i32 = 94;
const CELL_HEIGHT: i32 = 84;
const ICON: i32 = 48;

/// The desktop's top bar and dock cover these parts of the background.
const HOME_TOP: i32 = 42;
/// Around the icons of the dock.
const HOME_BOTTOM: i32 = 30;
const HEADER: i32 = 40;
const FOOTER: i32 = 24;

const DOUBLE_CLICK_MS: u64 = 450;
/// Movements below this many pixels are still a click.
const DRAG_START: i32 = 6;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Open,
    Copy,
    Paste,
    Rename,
    ToTrash,
    Restore,
    Delete,
    EmptyTrash,
    NewFolder,
    NewText,
    Pin,
    Unpin,
    Eject,
    Info,
    Wallpaper,
    Face,
    ConnectFtp,
    ConnectSmb,
    Keep,
    DeleteAll,
    Arrange,
    Grid,
    Free,
    Forget,
    CopyPlace,
    PastePlace,
}

impl Action {
    fn label(self) -> &'static str {
        match self {
            Self::Open => tr("Open", "Otwórz"),
            Self::Copy => tr("Copy", "Kopiuj"),
            Self::Paste => tr("Paste", "Wklej"),
            Self::Rename => tr("Rename", "Zmień nazwę"),
            Self::ToTrash => tr("Move to Trash", "Przenieś do Kosza"),
            Self::Restore => tr("Put on the desktop", "Przenieś na pulpit"),
            Self::Delete => tr("Delete forever", "Usuń na zawsze"),
            Self::EmptyTrash => tr("Empty the Trash", "Opróżnij Kosz"),
            Self::NewFolder => tr("New folder", "Nowy folder"),
            Self::NewText => tr("New text file", "Nowy plik tekstowy"),
            Self::Pin => tr("Pin to the side", "Przypnij z boku"),
            Self::Unpin => tr("Unpin", "Odepnij"),
            Self::Eject => tr("Eject", "Wysuń"),
            Self::Info => tr("Information", "Informacje"),
            Self::Wallpaper => tr("Set as wallpaper", "Ustaw jako tapetę"),
            Self::Face => tr("Set as my account picture", "Ustaw jako zdjęcie konta"),
            Self::Keep => tr("Keep", "Zostaw"),
            Self::DeleteAll => tr("Yes, delete forever", "Tak, usuń na zawsze"),
            Self::Arrange => tr("Arrange icons", "Uporządkuj ikony"),
            Self::Grid => tr("Align icons to the grid", "Wyrównuj ikony do siatki"),
            Self::Free => tr("Place icons freely", "Układaj ikony swobodnie"),
            Self::ConnectFtp => tr("FTP server...", "Serwer FTP..."),
            Self::ConnectSmb => tr("Windows, Samba (SMB)...", "Windows, Samba (SMB)..."),
            Self::CopyPlace => tr("Copy the location", "Kopiuj lokalizację"),
            Self::PastePlace => tr("Paste and go there", "Wklej i przejdź"),
            Self::Forget => tr("Remove from the list", "Usuń z listy"),
        }
    }
}

/// Where desktop icons are held while they are dragged.
#[derive(Clone, Copy)]
struct Grip {
    item: usize,
    x: i32,
    y: i32,
    /// Of the folder: after a change, the icons have other numbers.
    checksum: u32,
}

/// In one menu.
const MOST_ACTIONS: usize = 7;

/// In the order of their numbers.
const ACTIONS: [Action; 18] = [
    Action::Open,
    Action::Copy,
    Action::Paste,
    Action::Rename,
    Action::ToTrash,
    Action::Restore,
    Action::Delete,
    Action::EmptyTrash,
    Action::NewFolder,
    Action::NewText,
    Action::Pin,
    Action::Unpin,
    Action::Eject,
    Action::Info,
    Action::Wallpaper,
    Action::Face,
    Action::ConnectFtp,
    Action::ConnectSmb,
];

/// Menus in the top bar.
pub fn menus(bar: &mut MenuBar) {
    let mut add = |title, actions: &[Action]| {
        bar.menu(title);
        for action in actions {
            let number = char::from(*action as u8);
            bar.item(action.label(), KeyCode::MenuAction, number);
        }
    };
    use Action::*;
    let file = [Open, Info, NewFolder, NewText, Rename, ToTrash, EmptyTrash];
    add(tr("File", "Plik"), &file);
    add(tr("Edit", "Edycja"), &[Copy, Paste]);
    add(tr("Network", "Sieć"), &[ConnectFtp, ConnectSmb]);
}

struct Menu {
    actions: &'static [Action],
    selected: usize,
    area: Rect,
}

struct NewName {
    text: Text<60>,
    /// Added unless the user types another one.
    ending: Text<60>,
    /// The first character replaces the old name.
    untouched: bool,
}

struct Address {
    text: Text<96>,
    /// All of it is selected: the first character replaces it.
    whole: bool,
}

struct Press {
    item: usize,
    x: i32,
    y: i32,
}

pub struct View {
    screen: Rect,
    /// Size of the icons in the dock.
    dock_icon: i32,
    /// Behind all windows.
    home: bool,
    dir: Path,
    /// [`Self::dir`] with the folder of the account, for the user.
    shown: Path,
    items: [Option<Item>; MAX_ITEMS],
    count: usize,
    /// Changes when the directory does.
    checksum: u32,
    trash_full: bool,
    selected: Option<usize>,
    /// Several items, instead of the selected one.
    marks: [bool; MAX_ITEMS],
    /// Rectangle that marks items: where it started, and the pointer.
    band: Option<[(i32, i32); 2]>,
    /// Rows above the visible ones.
    scroll: i32,
    bar: ScrollBar,
    places: Places,
    /// Changes when something on a network drive does (see `NET_FOLDER`).
    network: usize,
    /// Place in the list whose menu is open.
    pinned: Option<Path>,
    menu: Option<Menu>,
    /// New name of the selected item.
    name: Option<NewName>,
    /// What is typed as the address.
    address: Option<Address>,
    press: Option<Press>,
    /// Computer, Trash or a disk that is being moved on the desktop, and how far.
    shift: Option<(usize, i32, i32)>,
    /// Files of the desktop that are being dragged.
    grip: Option<Grip>,
    last_click: (usize, u64),
    time: Option<ClockPacket>,
    tz: Text<32>,
    /// Where the clock of the desktop is, in percent of the free space.
    clock_place: [i32; 2],
    change: Rect,
    /// Of the wallpaper.
    pub movement: Movement,
    painted: Painted,
    /// Where the user has put desktop icons.
    spots: Spots,
}

/// Whether two icons would hide each other. Cells next to each other may share their edges.
fn overlaps(a: Rect, b: Rect) -> bool {
    !a.grow(-8).intersect(b.grow(-8)).is_empty()
}

/// Size of the clock on the desktop.
const CLOCK: (i32, i32) = (220, 110);

fn clock_place() -> [i32; 2] {
    let all = settings::load();
    let percent = |key, standard: i32| {
        let value = settings::get(&all, key).and_then(|value| value.parse().ok());
        value.unwrap_or(standard).clamp(0, 100)
    };
    [percent("clock_x", 50), percent("clock_y", 10)]
}

impl View {
    /// Shows the desktop without a path.
    pub fn new(width: i32, height: i32, path: Option<Path>) -> Self {
        let home = path.is_none();
        if home {
            items::prepare();
        }
        let all = settings::load();
        let mut view = Self {
            screen: Rect::new(0, 0, width, height),
            dock_icon: settings::dock_icon(&all),
            home,
            dir: items::short(&path.unwrap_or(Path::from(DESKTOP))),
            shown: Path::default(),
            items: [None; MAX_ITEMS],
            count: 0,
            checksum: 0,
            trash_full: false,
            selected: None,
            marks: [false; MAX_ITEMS],
            band: None,
            scroll: 0,
            bar: ScrollBar::default(),
            places: if home {
                Places::default()
            } else {
                Places::new()
            },
            network: 0,
            pinned: None,
            menu: None,
            name: None,
            address: None,
            press: None,
            shift: None,
            grip: None,
            last_click: (0, 0),
            time: None,
            tz: Text::from(settings::timezone(&all)),
            clock_place: clock_place(),
            change: Rect::new(0, 0, 0, 0),
            movement: Movement::NONE,
            painted: Painted::default(),
            spots: Spots::load(),
        };
        view.start_movement();
        view.refresh();
        view
    }

    /// Part that must be drawn again.
    pub fn take_change(&mut self) -> Rect {
        core::mem::replace(&mut self.change, Rect::new(0, 0, 0, 0)).intersect(self.screen)
    }

    fn change(&mut self, area: Rect) {
        self.change = self.change.union(area);
    }

    fn change_all(&mut self) {
        self.change = self.screen;
    }

    /// Reads the directory again if it has changed.
    pub fn refresh(&mut self) {
        if self.home {
            let time = clock().map(|t| settings::local_time(t, &self.tz));
            let minute = |t: Option<ClockPacket>| t.map(|t| (t.day, t.hour, t.minute));
            if minute(time) != minute(self.time) {
                self.change(self.clock_area());
                // The sky gets dark in the evening.
                let old = wallpaper::picture();
                settings::load();
                if wallpaper::picture() != old {
                    self.start_movement();
                    self.change_all();
                }
            }
            self.time = time;
            let full = !items::is_empty(TRASH) && fs::stat(TRASH).is_ok();
            if full != self.trash_full {
                self.trash_full = full;
                self.change_all();
            }
        }
        let disks_changed = self.places.read_disks();
        if disks_changed {
            self.checksum = 0;
            self.change_all();
        }
        if self.shown.is_empty() {
            self.shown = items::whole(&self.dir);
        }
        let drive = fs::network_drive(&self.dir);
        if let Some(drive) = drive {
            if !self.places.has(drive) {
                // It was disconnected.
                return self.leave("/");
            }
            // Asking the server takes time, so only after changes and when the user wants it.
            let changes = fs::stat(NET_FOLDER).map_or(0, |folder| folder.size);
            if self.busy() || changes == self.network && self.checksum != 0 {
                return;
            }
            self.network = changes;
        }
        let list = fs::list(&self.dir);
        if let (Err(code), Some(drive)) = (&list, drive) {
            self.report(Err(*code));
            // Only this folder may be closed to the user.
            let refused = matches!(*code, errno::EACCES | errno::ENOENT) && *drive != *self.dir;
            let parent = self.dir.rsplit_once('/').map_or("/", |p| p.0);
            return self.leave(&Path::from(if refused { parent } else { "/" }));
        }
        if list.is_err() && fs::can_eject(&self.dir) {
            // The disk is gone.
            return self.leave("/");
        }
        let text = list.as_deref().unwrap_or(&[]);
        let checksum = text.iter().fold(1, |sum: u32, byte| {
            (sum ^ u32::from(*byte)).wrapping_mul(0x0100_0193)
        });
        if checksum == self.checksum || self.busy() {
            return;
        }
        self.checksum = checksum;
        let selected = self.item(self.selected).map(|item| item.name);
        self.marks.fill(false);
        self.items.fill(None);
        self.count = 0;
        if self.home {
            self.add(Kind::Computer, tr("Computer", "Komputer"));
            for place in 0..MAX_DISKS {
                let name = self
                    .places
                    .removable()
                    .nth(place)
                    .map(|d| (Text::<60>::from(d.1), d.2));
                if let Some((name, kind)) = name {
                    self.add(kind, &name);
                }
            }
        }
        let lines = core::str::from_utf8(text).unwrap_or("").lines();
        let last = MAX_ITEMS - 1;
        // Other systems put files with such names on disks for themselves.
        let items = lines.filter_map(Item::parse);
        let items = items.filter(|item| !item.name.starts_with('.'));
        for item in items.take(last - self.count) {
            self.items[self.count] = Some(item);
            self.count += 1;
        }
        self.items[..self.count].sort_unstable_by(|a, b| {
            let key = |item: &Option<Item>| item.map(|item| item.kind.min(Kind::App));
            let name = |item: &Option<Item>| item.map(|item| item.name).unwrap_or_default();
            key(a).cmp(&key(b)).then_with(|| name(a).cmp(&name(b)))
        });
        if self.home {
            self.add(Kind::Trash, tr("Trash", "Kosz"));
        }
        self.selected = selected.and_then(|name| self.find(&name));
        self.change_all();
    }

    /// Shows another folder instead of one that cannot be read any more.
    fn leave(&mut self, dir: &str) {
        self.dir = items::short(dir);
        self.shown = Path::default();
        self.unselect();
        self.scroll = 0;
        self.reload();
    }

    /// The items must stay where they are.
    fn busy(&self) -> bool {
        self.name.is_some() || self.press.is_some() || self.band.is_some() || self.shift.is_some()
    }

    fn several(&self) -> bool {
        self.marks.contains(&true)
    }

    /// Selects everything in an area.
    fn mark(&mut self, area: Rect) {
        let all = 0..self.count;
        let inside = |i: &usize| !self.icon_area(*i).intersect(area).is_empty();
        let inside: [bool; MAX_ITEMS] = core::array::from_fn(|i| all.contains(&i) && inside(&i));
        for index in all {
            if inside[index] != (self.marks[index] || self.selected == Some(index)) {
                self.change(self.cell(index));
            }
        }
        // One item has more actions.
        let mut found = (0..self.count).filter(|i| inside[*i]);
        self.selected = found.next().filter(|_| found.next().is_none());
        self.marks = inside;
        if let Some(index) = self.selected {
            self.marks[index] = false;
        }
    }

    /// Files and folders among the marked items.
    fn marked(&self) -> impl Iterator<Item = usize> {
        (0..self.count).filter(|i| {
            let special = |item: Item| {
                item.kind.is_disk() || matches!(item.kind, Kind::Computer | Kind::Trash)
            };
            self.marks[*i] && self.items[*i].is_some_and(|item| !special(item))
        })
    }

    /// Their paths, one per line.
    fn marked_paths<'a>(&self, buffer: &'a mut [u8; CLIPBOARD_SIZE]) -> Result<&'a str> {
        let mut len = 0;
        for index in self.marked() {
            for part in [&*self.path(index)?, "\n"] {
                let place = buffer.get_mut(len..len + part.len()).ok_or(errno::EINVAL)?;
                place.copy_from_slice(part.as_bytes());
                len += part.len();
            }
        }
        core::str::from_utf8(&buffer[..len]).map_err(|_| errno::EINVAL)
    }

    fn add(&mut self, kind: Kind, name: &str) {
        let name = Text::from(name);
        self.items[self.count] = Some(Item { kind, name });
        self.count += 1;
    }

    fn find(&self, name: &str) -> Option<usize> {
        let same = |item: &Option<Item>| item.is_some_and(|item| &*item.name == name);
        self.items.iter().position(same)
    }

    fn item(&self, index: Option<usize>) -> Option<Item> {
        self.items.get(index?).copied().flatten()
    }

    /// Shows the directory again after this program has changed it.
    fn reload(&mut self) {
        self.checksum = 0;
        self.refresh();
    }

    fn columns(&self) -> i32 {
        ((self.screen.w - self.side() - 12) / CELL_WIDTH).max(1)
    }

    /// Width of the list of places.
    fn side(&self) -> i32 {
        if self.home {
            0
        } else {
            Places::width(self.screen.w)
        }
    }

    /// Place from the list at a point.
    fn place(&self, x: i32, y: i32) -> Option<Hit> {
        let inside = x < self.side() && (HEADER..self.screen.h - FOOTER).contains(&y);
        self.places.hit(HEADER, x, y).filter(|_| inside)
    }

    fn cell(&self, index: usize) -> Rect {
        let i = index as i32;
        let (x, y) = if !self.home {
            let (column, row) = (i % self.columns(), i / self.columns() - self.scroll);
            let x = self.side() + 6 + column * CELL_WIDTH;
            (x, HEADER + 8 + row * CELL_HEIGHT)
        } else if let Some((_, x, y)) = self
            .shift
            .filter(|s| s.0 == index || self.marks[s.0] && self.marks[index])
        {
            let cell = self.resting(index);
            (cell.x + x, cell.y + y)
        } else {
            return self.resting(index);
        };
        Rect::new(x, y, CELL_WIDTH, CELL_HEIGHT)
    }

    /// Where an icon of the desktop is when nobody moves it.
    fn resting(&self, index: usize) -> Rect {
        let (x, y) = if let Some(place) = self.spot(index) {
            place
        } else if index + 1 == self.count {
            let y = self.screen.h - CELL_HEIGHT - 6;
            (self.screen.w - CELL_WIDTH - 8, y)
        } else {
            // The next free cell of the columns, after the icons before it.
            let last = self.count.saturating_sub(1);
            let before = (0..index).filter(|i| self.spot(*i).is_none()).count();
            let taken = |slot: &Rect| {
                (0..=last)
                    .filter_map(|i| self.spot(i))
                    .any(|(x, y)| overlaps(*slot, Rect::new(x, y, CELL_WIDTH, CELL_HEIGHT)))
            };
            let mut free = (0..)
                .map(|slot| self.slot(slot))
                .filter(|slot| !taken(slot));
            let slot = free.nth(before).unwrap_or(self.slot(0));
            (slot.x, slot.y)
        };
        Rect::new(x, y, CELL_WIDTH, CELL_HEIGHT)
    }

    /// A cell of the columns on the desktop.
    fn slot(&self, slot: i32) -> Rect {
        let rows = ((self.screen.h - HOME_TOP - HOME_BOTTOM - self.dock_icon) / CELL_HEIGHT).max(1);
        let (column, row) = (slot / rows, slot % rows);
        Rect::new(
            8 + column * CELL_WIDTH,
            HOME_TOP + row * CELL_HEIGHT,
            CELL_WIDTH,
            CELL_HEIGHT,
        )
    }

    /// Where the user has put an icon of the desktop. The screen may have been larger then.
    fn spot(&self, index: usize) -> Option<(i32, i32)> {
        let place = self.spots.get(&self.spot_name(index)?)?;
        Some(self.on_screen(place))
    }

    /// The nearest place for an icon that nothing covers.
    fn on_screen(&self, (x, y): (i32, i32)) -> (i32, i32) {
        let bottom = self.screen.h - 6 - CELL_HEIGHT;
        (
            x.clamp(0, (self.screen.w - CELL_WIDTH).max(0)),
            y.clamp(HOME_TOP, bottom.max(HOME_TOP)),
        )
    }

    /// The name its place is kept under. Others than files have a '/', which no file name has.
    fn spot_name(&self, index: usize) -> Option<Text<60>> {
        let item = self.item(Some(index))?;
        let mut name: Text<60> = Text::default();
        let _ = match item.kind {
            Kind::Computer => write!(name, "/computer"),
            Kind::Trash => write!(name, "/trash"),
            kind if kind.is_disk() => write!(name, "/disk/{}", &*item.name),
            _ => write!(name, "{}", &*item.name),
        };
        Some(name)
    }

    /// Where an icon goes that was dropped at `place`: there, or with the grid into the nearest
    /// cell that is free of the icons in `taken`.
    fn settle(&self, place: (i32, i32), taken: &[Option<Rect>]) -> (i32, i32) {
        let bottom = self.screen.h - HOME_BOTTOM - self.dock_icon - CELL_HEIGHT;
        let bottom = bottom.max(HOME_TOP);
        let (x, y) = self.on_screen(place);
        let place = (x, y.min(bottom));
        if !self.spots.grid {
            return place;
        }
        let columns = ((self.screen.w - 8) / CELL_WIDTH).max(1);
        let rows = (bottom - HOME_TOP) / CELL_HEIGHT + 1;
        let cells = (0..columns * rows).map(|i| {
            Rect::new(
                8 + i / rows * CELL_WIDTH,
                HOME_TOP + i % rows * CELL_HEIGHT,
                CELL_WIDTH,
                CELL_HEIGHT,
            )
        });
        let free = cells.filter(|cell| !taken.iter().flatten().any(|t| overlaps(*cell, *t)));
        let nearest = free.min_by_key(|cell| (cell.x - place.0).pow(2) + (cell.y - place.1).pow(2));
        nearest.map_or(place, |cell| (cell.x, cell.y))
    }

    /// The icons that move together with `item`: all selected ones, or only this one.
    fn group(&self, item: usize) -> [bool; MAX_ITEMS] {
        match self.marks[item] {
            true => self.marks,
            false => core::array::from_fn(|i| i == item),
        }
    }

    /// Moves desktop icons by the same distance. All others stay where they are.
    fn move_icons(&mut self, moving: &[bool; MAX_ITEMS], right: i32, down: i32) {
        let mut cells = [None; MAX_ITEMS];
        for (index, cell) in cells.iter_mut().enumerate().take(self.count) {
            *cell = Some(self.resting(index));
        }
        let mut taken = cells;
        for index in (0..self.count).filter(|i| moving[*i]) {
            taken[index] = None;
        }
        for index in 0..self.count {
            let (Some(cell), Some(name)) = (cells[index], self.spot_name(index)) else {
                continue;
            };
            let mut place = (cell.x, cell.y);
            if moving[index] {
                place = self.settle((cell.x + right, cell.y + down), &taken);
                taken[index] = Some(Rect::new(place.0, place.1, CELL_WIDTH, CELL_HEIGHT));
            } else if index + 1 == self.count {
                // The Trash keeps its corner on every screen until the user moves it.
                continue;
            }
            self.spots.set(&name, place);
        }
        self.keep_spots();
        self.change_all();
    }

    /// Puts files of the desktop that came from a window at the pointer, below each other.
    fn place_icons(&mut self, x: i32, y: i32, paths: &str) {
        let mut taken = [None; MAX_ITEMS];
        let named =
            |item: &Item, path: &str| path.rsplit_once('/').is_some_and(|p| p.1 == &*item.name);
        for (index, cell) in taken.iter_mut().enumerate().take(self.count) {
            let item = self.item(Some(index));
            let moves = item.is_some_and(|item| paths.lines().any(|path| named(&item, path)));
            *cell = (!moves).then(|| self.resting(index));
        }
        for (i, path) in paths.lines().enumerate() {
            let name = path.rsplit_once('/').map_or(path, |p| p.1);
            let Some(index) = self.find(name) else {
                continue;
            };
            let wanted = (x - CELL_WIDTH / 2, y - 30 + i as i32 * CELL_HEIGHT);
            let place = self.settle(wanted, &taken);
            taken[index] = Some(Rect::new(place.0, place.1, CELL_WIDTH, CELL_HEIGHT));
            self.spots.set(name, place);
        }
        self.keep_spots();
        self.change_all();
    }

    /// Saves the places without those of files that are gone. Disks may come back.
    fn keep_spots(&mut self) {
        let items = &self.items[..self.count];
        self.spots.retain(|name| {
            name.starts_with('/') || items.iter().flatten().any(|item| &*item.name == name)
        });
        self.spots.save();
    }

    fn icon_area(&self, index: usize) -> Rect {
        let cell = self.cell(index);
        Rect::new(cell.x + (cell.w - ICON) / 2, cell.y + 7, ICON, ICON)
    }

    fn hit(&self, x: i32, y: i32) -> Option<usize> {
        if !self.home && (x < self.side() || y < HEADER || y >= self.screen.h - FOOTER) {
            return None;
        }
        (0..self.count).find(|i| self.cell(*i).grow(-4).contains(x, y))
    }

    fn actions(&self, index: Option<usize>) -> &'static [Action] {
        use Action::*;
        let in_trash = &*self.dir == TRASH;
        let all_disks = matches!(&*self.dir, "/" | NET_FOLDER);
        // The Trash only has room for files of `/user`.
        let no_trash = fs::is_removable(&self.dir) || fs::is_network(&self.dir);
        if index.is_none() && self.several() {
            return match () {
                () if in_trash => &[Restore, Delete],
                () if all_disks => &[],
                () if fs::is_disc(&self.dir) => &[Copy],
                () if no_trash => &[Copy, Delete],
                () => &[Copy, ToTrash],
            };
        }
        match self.item(index).map(|item| item.kind) {
            Some(Kind::Trash) => &[Open, EmptyTrash],
            Some(Kind::Computer) => &[Open],
            Some(kind) if kind.is_disk() => &[Open, Eject, Info],
            Some(_) if in_trash => &[Restore, Delete, Info],
            // Partitions stay where they are.
            Some(_) if all_disks => &[Open, Info],
            Some(Kind::Picture) if fs::is_disc(&self.dir) => &[Open, Wallpaper, Face, Copy, Info],
            Some(_) if fs::is_disc(&self.dir) => &[Open, Copy, Info],
            None if fs::is_disc(&self.dir) => &[Info],
            Some(Kind::Picture) if no_trash => &[Open, Wallpaper, Face, Copy, Rename, Delete, Info],
            Some(_) if no_trash => &[Open, Copy, Rename, Delete, Info],
            Some(Kind::Folder) if !self.home => &[Open, Copy, Rename, Pin, ToTrash, Info],
            Some(Kind::Picture) => &[Open, Wallpaper, Face, Copy, Rename, ToTrash, Info],
            Some(_) => &[Open, Copy, Rename, ToTrash, Info],
            None if in_trash => &[EmptyTrash],
            None if all_disks => &[],
            None if self.home && self.spots.grid => {
                &[NewFolder, NewText, Paste, Arrange, Free, Info]
            }
            None if self.home => &[NewFolder, NewText, Paste, Arrange, Grid, Info],
            None => &[NewFolder, NewText, Paste, Info],
        }
    }

    fn open_menu(&mut self, x: i32, y: i32) {
        let actions = match self.pinned {
            Some(path) if path.starts_with("net://") => &[Action::Forget],
            Some(path) if fs::can_eject(&path) || fs::is_network(&path) => &[Action::Eject],
            Some(_) => &[Action::Unpin],
            None => self.actions(self.selected),
        };
        self.show_menu(x, y, actions);
    }

    fn show_menu(&mut self, x: i32, y: i32, actions: &'static [Action]) {
        if actions.is_empty() {
            return;
        }
        let mut bounds = self.screen;
        if self.home {
            bounds.h -= HOME_BOTTOM + self.dock_icon;
        }
        let mut labels = [""; MOST_ACTIONS];
        let area = menu::area(x, y, labels_of(actions, &mut labels), bounds);
        self.menu = Some(Menu {
            actions,
            selected: 0,
            area,
        });
        self.change_all();
    }

    /// Rows of icons in a window.
    fn rows(&self) -> scroll::View {
        let h = self.screen.h - HEADER - FOOTER;
        let x = self.screen.w - scroll::WIDTH;
        scroll::View {
            area: Rect::new(x, HEADER + 2, scroll::WIDTH, h - 4),
            total: (self.count as i32 + self.columns() - 1) / self.columns(),
            visible: h / CELL_HEIGHT,
            first: self.scroll,
        }
    }

    /// Icons can be clicked too, but a hand over all of them would be too much.
    pub fn pointer(&self, x: i32, y: i32) -> Pointer {
        if !self.home && self.menu.is_none() && address_area(self.screen.w).contains(x, y) {
            return Pointer::Text;
        }
        Pointer::hand(match &self.menu {
            Some(menu) => menu::hit(menu.area, menu.actions.len(), x, y).is_some(),
            None => {
                !self.home
                    && (up_button().contains(x, y)
                        || refresh_button(self.screen.w).contains(x, y)
                        || self.place(x, y).is_some())
            }
        })
    }

    /// The wallpaper moves above the dock only, whose blurred background would be too slow.
    fn start_movement(&mut self) {
        if self.home {
            let mut area = self.screen;
            area.y = HOME_TOP;
            area.h -= HOME_TOP + HOME_BOTTOM + self.dock_icon;
            self.movement = Movement::new(&settings::load(), area).after(&self.movement);
            self.painted
                .renew(self.screen, self.movement.rays().is_some());
        }
    }

    pub fn react(&mut self, event: Event) {
        if !self.home && self.menu.is_none() {
            let held = self.bar.held();
            let new = self.bar.react(&event, &self.rows());
            if new.is_some() || held {
                self.scroll = new.unwrap_or(self.scroll);
                return self.change_all();
            }
        }
        match event {
            Event::Key(key, ch) => self.key(key, ch),
            Event::Click { x, y, buttons } => self.click(x, y, buttons),
            Event::Drag { x, y, .. } => self.drag(x, y),
            Event::Hover { x, y } => {
                if let Some(menu) = &mut self.menu
                    && let Some(hit) = menu::hit(menu.area, menu.actions.len(), x, y)
                    && menu.selected != hit
                {
                    menu.selected = hit;
                    let area = menu.area;
                    self.change(area);
                }
            }
            Event::Resize { width, height } => {
                self.screen = Rect::new(0, 0, width, height);
                self.start_movement();
                self.menu = None;
                self.scroll = 0;
                self.change_all();
            }
            Event::Settings => {
                let all = settings::load();
                self.dock_icon = settings::dock_icon(&all);
                self.tz = Text::from(settings::timezone(&all));
                self.time = clock().map(|t| settings::local_time(t, &self.tz));
                self.clock_place = clock_place();
                self.start_movement();
                self.change_all();
                if !self.home {
                    self.places.read_pins();
                    self.places.read_known();
                }
                self.reload();
            }
            Event::Release { .. } => self.release(),
            Event::Drop { x, y, path } => self.receive(x, y, &path),
            Event::Scroll(steps) if !self.home => {
                let last = self.rows().last();
                self.scroll = (self.scroll - i32::from(steps)).clamp(0, last);
                self.change_all();
            }
            _ => {}
        }
    }

    fn key(&mut self, key: KeyCode, ch: char) {
        self.change_all();
        let place = self.address.is_some() && key == KeyCode::MenuAction;
        // Edit in the menu bar is for the address while it is typed.
        let key = match ACTIONS.get(ch as usize) {
            Some(Action::Copy) if place => KeyCode::CtrlC,
            Some(Action::Paste) if place => KeyCode::CtrlV,
            _ => key,
        };
        if key == KeyCode::MenuAction {
            self.address = None;
            let Some(action) = ACTIONS.get(ch as usize) else {
                return;
            };
            (self.menu, self.name) = (None, None);
            // The Trash can always be emptied.
            let possible =
                self.actions(self.selected).contains(action) || self.actions(None).contains(action);
            if possible
                || matches!(
                    *action,
                    Action::EmptyTrash | Action::ConnectFtp | Action::ConnectSmb
                )
            {
                self.perform(*action);
            } else {
                sound::play(Sound::Exclamation);
            }
            return;
        }
        if self.address.is_some() {
            return self.type_address(key, ch);
        }
        if let Some(name) = &mut self.name {
            match key {
                KeyCode::Char if ch != '/' && !ch.is_control() => {
                    if core::mem::take(&mut name.untouched) {
                        name.text = Text::default();
                    }
                    name.text.push(ch);
                }
                KeyCode::Backspace if core::mem::take(&mut name.untouched) => {
                    name.text = Text::default();
                }
                KeyCode::Backspace => name.text.pop(),
                KeyCode::Enter => self.finish_name(),
                KeyCode::Esc => self.name = None,
                _ => {}
            }
            return;
        }
        if let Some(menu) = &mut self.menu {
            let count = menu.actions.len();
            match key {
                KeyCode::Up => menu.selected = (menu.selected + count - 1) % count,
                KeyCode::Down | KeyCode::Tab => menu.selected = (menu.selected + 1) % count,
                KeyCode::Enter => {
                    let action = menu.actions[menu.selected];
                    self.menu = None;
                    self.perform(action);
                }
                KeyCode::Esc => self.menu = None,
                _ => {}
            }
            return;
        }
        let last = self.count.saturating_sub(1);
        let columns = self.columns() as usize;
        let (across, down) = if self.home { (5, 1) } else { (1, columns) };
        let from = |index: Option<usize>, step: usize, forward: bool| match index {
            None => 0,
            Some(i) if forward => (i + step).min(last),
            Some(i) => i.saturating_sub(step),
        };
        match key {
            KeyCode::Left => self.select(from(self.selected, across, false)),
            KeyCode::Right => self.select(from(self.selected, across, true)),
            KeyCode::Up => self.select(from(self.selected, down, false)),
            KeyCode::Down => self.select(from(self.selected, down, true)),
            KeyCode::Enter if self.selected.is_some() => self.perform(Action::Open),
            KeyCode::Backspace if !self.home => self.go_up(),
            KeyCode::CtrlC if self.actions(self.selected).contains(&Action::Copy) => {
                self.perform(Action::Copy);
            }
            KeyCode::CtrlV if self.actions(None).contains(&Action::Paste) => {
                self.perform(Action::Paste);
            }
            KeyCode::Tab => {
                let place = self.selected.map(|i| self.cell(i));
                let place = place.unwrap_or(Rect::new(40, 60, 0, 0));
                self.open_menu(place.x + place.w / 2, place.y + ICON);
            }
            KeyCode::CtrlA => self.mark(self.screen),
            KeyCode::Delete if self.selected.is_some() || self.several() => {
                let allowed = self.actions(self.selected);
                let shift = ch == ARROW_SHIFT as char;
                if shift
                    && (allowed.contains(&Action::Delete) || allowed.contains(&Action::ToTrash))
                {
                    self.perform(Action::Delete);
                } else if !shift && allowed.contains(&Action::ToTrash) {
                    self.perform(Action::ToTrash);
                } else if !shift && allowed.contains(&Action::Delete) {
                    self.perform(Action::Delete);
                } else {
                    sound::play(Sound::Exclamation);
                }
            }
            KeyCode::Esc => self.unselect(),
            _ => {}
        }
    }

    /// Takes a key while the address is typed.
    fn type_address(&mut self, key: KeyCode, ch: char) {
        let Some(address) = &mut self.address else {
            return;
        };
        match key {
            KeyCode::Char if !ch.is_control() => {
                if core::mem::take(&mut address.whole) {
                    address.text = Text::default();
                }
                address.text.push(ch);
            }
            KeyCode::Backspace if core::mem::take(&mut address.whole) => {
                address.text = Text::default();
            }
            KeyCode::Backspace => address.text.pop(),
            KeyCode::CtrlA => address.whole = true,
            KeyCode::Left | KeyCode::Right => address.whole = false,
            KeyCode::CtrlC | KeyCode::CtrlX => {
                let copied = client::copy(&address.text);
                if key == KeyCode::CtrlX && copied.is_ok() {
                    address.text = Text::default();
                }
                self.report(copied);
            }
            KeyCode::CtrlV => {
                let mut buffer = [0; CLIPBOARD_SIZE];
                let Ok(text) = client::paste(&mut buffer) else {
                    return sound::play(Sound::Exclamation);
                };
                if core::mem::take(&mut address.whole) {
                    address.text = Text::default();
                }
                address.text.push_str(text.lines().next().unwrap_or(""));
            }
            KeyCode::Enter => {
                let text = address.text;
                if self.visit(&text) {
                    self.address = None;
                }
            }
            KeyCode::Esc => self.address = None,
            _ => {}
        }
    }

    /// Goes to a typed location: a folder, a file, which is opened, or a server. Returns whether
    /// there is something.
    fn visit(&mut self, text: &str) -> bool {
        let text = text.trim();
        let result = self.find_place(text);
        if let Err(code) = result
            && client::show_error(text, code).is_err()
        {
            sound::play(Sound::Error);
        }
        result.is_ok()
    }

    fn find_place(&mut self, text: &str) -> Result<()> {
        let share = text.strip_prefix("\\\\");
        if share.is_some() || text.starts_with("ftp://") || text.starts_with("smb://") {
            let mut url = Text::<96>::default();
            if let Some(share) = share {
                url.push_str("smb://");
                for character in share.chars() {
                    url.push(if character == '\\' { '/' } else { character });
                }
            } else {
                url.push_str(text);
            }
            // The desktop passes no more on.
            if url.len() > 64 {
                return Err(errno::EINVAL);
            }
            return open_path(LAUNCH_FOLDER, &url);
        }
        let path = items::resolve(&self.dir, text)?;
        if fs::stat(&path)?.is_dir {
            self.go_to(path);
            return Ok(());
        }
        let (folder, name) = path.rsplit_once('/').ok_or(errno::EINVAL)?;
        self.go_to(Path::from(if folder.is_empty() { "/" } else { folder }));
        self.selected = self.find(name);
        self.open()
    }

    fn unselect(&mut self) {
        self.selected = None;
        self.marks.fill(false);
    }

    fn select(&mut self, index: usize) {
        self.marks.fill(false);
        self.selected = Some(index);
        if !self.home {
            let row = index as i32 / self.columns();
            let visible = (self.screen.h - HEADER - FOOTER) / CELL_HEIGHT;
            self.scroll = self.scroll.clamp((row - visible + 1).max(0), row);
        }
    }

    fn click(&mut self, x: i32, y: i32, buttons: u8) {
        self.change_all();
        if self.name.is_some() {
            self.finish_name();
        }
        if let Some(menu) = self.menu.take() {
            if let Some(index) = menu::hit(menu.area, menu.actions.len(), x, y) {
                self.perform(menu.actions[index]);
            }
            return;
        }
        self.address = None;
        if !self.home && address_area(self.screen.w).contains(x, y) {
            if buttons & pointer_btn::LEFT == 0 {
                return self.show_menu(x, y, &[Action::CopyPlace, Action::PastePlace]);
            }
            self.address = Some(Address {
                text: Text::from(&*self.shown),
                whole: true,
            });
            return;
        }
        if !self.home && up_button().contains(x, y) {
            return self.go_up();
        }
        if !self.home && refresh_button(self.screen.w).contains(x, y) {
            return self.reload();
        }
        let hit = self.hit(x, y);
        self.pinned = None;
        if let Some(item) = hit.filter(|item| self.marks[*item]) {
            // All of them can be dragged.
            if buttons & pointer_btn::LEFT == 0 {
                self.open_menu(x, y);
            } else {
                self.last_click = (item, uptime_ms());
                self.press = Some(Press { item, x, y });
            }
            return;
        }
        self.unselect();
        self.selected = hit;
        let place = self.place(x, y);
        if let Some(Hit::Add) = place {
            self.selected = None;
            return self.show_menu(x, y, &[Action::ConnectFtp, Action::ConnectSmb]);
        }
        if let Some(Hit::Server(server)) = place {
            if buttons & pointer_btn::LEFT != 0 {
                return self.report(open_path(LAUNCH_FOLDER, &server));
            }
            self.pinned = Some(server);
            return self.open_menu(x, y);
        }
        if let Some(Hit::Folder(path)) = place {
            if self.places.ejects(&path, x) {
                self.pinned = Some(path);
                return self.perform(Action::Eject);
            }
            if buttons & pointer_btn::LEFT != 0 {
                return match fs::stat(&path) {
                    Ok(_) => self.go_to(path),
                    Err(code) => self.report(Err(code)),
                };
            }
            let drive = fs::can_eject(&path) || fs::is_network(&path);
            if self.places.is_pinned(&path) || drive {
                self.pinned = Some(path);
                self.open_menu(x, y);
            }
            return;
        }
        if x < self.side() {
            return;
        }
        if buttons & pointer_btn::LEFT == 0 {
            return self.open_menu(x, y);
        }
        let Some(item) = self.selected else {
            if self.home || y >= HEADER && y < self.screen.h - FOOTER {
                self.band = Some([(x, y); 2]);
            }
            return;
        };
        let now = uptime_ms();
        if self.last_click.0 == item && now - self.last_click.1 < DOUBLE_CLICK_MS {
            self.last_click.1 = 0;
            return self.perform(Action::Open);
        }
        self.last_click = (item, now);
        self.press = Some(Press { item, x, y });
    }

    fn release(&mut self) {
        if let Some((index, right, down)) = self.shift.take() {
            let grip = self.grip.as_ref().map(|grip| (grip.x, grip.y));
            let at = grip.map(|grip| (grip.0 + right, grip.1 + down));
            if at.is_none_or(|at| !self.eject_into_trash(index, at)) {
                self.move_icons(&self.group(index), right, down);
            }
        }
        self.grip = None;
        if self.band.take().is_some() {
            self.change_all();
        }
        // A click on one of several items selects it.
        if let Some(press) = self.press.take().filter(|_| self.several()) {
            self.select(press.item);
            self.change_all();
        }
    }

    /// Ejects the disks that were dropped on the Trash. Returns whether there were any.
    fn eject_into_trash(&mut self, item: usize, (x, y): (i32, i32)) -> bool {
        let moving = self.group(item);
        let is = |i: usize, test: fn(Kind) -> bool| {
            self.item(Some(i)).is_some_and(|item| test(item.kind))
        };
        let trash = (0..self.count).find(|i| is(*i, |kind| kind == Kind::Trash));
        // The pointer or the middle of the icon.
        let grip = self.grip.as_ref().map_or((x, y), |grip| (grip.x, grip.y));
        let icon = self.resting(item);
        let middle = (
            icon.x + icon.w / 2 + x - grip.0,
            icon.y + icon.h / 2 + y - grip.1,
        );
        let on_trash = |i: usize| {
            let area = self.resting(i);
            !moving[i] && (area.contains(x, y) || area.contains(middle.0, middle.1))
        };
        if !trash.is_some_and(on_trash) {
            return false;
        }
        let mut paths = [None; MAX_ITEMS];
        for i in (0..self.count).filter(|i| moving[*i] && is(*i, Kind::is_disk)) {
            paths[i] = self.path(i).ok();
        }
        self.change_all();
        for path in paths.iter().flatten() {
            self.eject(Ok(*path));
        }
        paths.iter().any(Option::is_some)
    }

    /// Whether the pointer moves a disk, which the Trash would eject.
    fn moves_disk(&self) -> bool {
        let item = self.shift.and_then(|shift| self.item(Some(shift.0)));
        item.is_some_and(|item| item.kind.is_disk())
    }

    /// Lets the desktop move the item, so that it can leave this window.
    fn drag(&mut self, x: i32, y: i32) {
        if let Some(band) = self.band {
            let new = [band[0], (x, y)];
            self.band = Some(new);
            self.change(area_of(band));
            self.change(area_of(new));
            return self.mark(area_of(new).intersect(self.items_area()));
        }
        if let (Some(shift), Some(grip)) = (&mut self.shift, &self.grip) {
            (shift.1, shift.2) = (x - grip.x, y - grip.y);
            return self.change_all();
        }
        let Some(press) = &self.press else { return };
        if (x - press.x).abs().max((y - press.y).abs()) < DRAG_START {
            return;
        }
        let index = press.item;
        let grip = Grip {
            item: index,
            x: press.x,
            y: press.y,
            checksum: self.checksum,
        };
        self.grip = self.home.then_some(grip);
        self.press = None;
        let kind = self.item(Some(index)).map(|item| item.kind);
        // These are no files, so only this window moves them.
        let fixed = |kind: Kind| kind.is_disk() || matches!(kind, Kind::Computer | Kind::Trash);
        if self.home && kind.is_some_and(fixed) {
            self.shift = Some((index, x - grip.x, y - grip.y));
            return self.change_all();
        }
        let kind = match kind {
            None => return,
            Some(kind) if fixed(kind) => return,
            Some(Kind::Folder) => LAUNCH_FOLDER,
            Some(Kind::App) => LAUNCH_PROGRAM,
            Some(Kind::Text) => LAUNCH_TEXT,
            Some(Kind::Sound) => LAUNCH_SOUND,
            Some(Kind::Picture) => LAUNCH_PICTURE,
            Some(Kind::Font) => LAUNCH_FONT,
            Some(Kind::Package) => LAUNCH_PACKAGE,
            Some(_) => 0,
        };
        let mut buffer = [0; CLIPBOARD_SIZE];
        let result = if self.several() {
            let paths = self.marked_paths(&mut buffer);
            paths.and_then(|paths| client::drag_paths(kind, paths))
        } else {
            self.path(index).and_then(|path| drag_path(kind, &path))
        };
        self.report(result);
    }

    /// Puts a dropped file into the folder at this point, or into the open one.
    fn receive(&mut self, x: i32, y: i32, path: &str) {
        self.change_all();
        let mut buffer = [0; CLIPBOARD_SIZE];
        let paths = client::dropped(path, &mut buffer);
        // Icons of the desktop that were moved on it, onto no other icon.
        let on_desktop = |path: &str| path.rsplit_once('/').is_some_and(|p| p.0 == DESKTOP);
        let own = self.home && paths.lines().all(on_desktop);
        let mut target = self.hit(x, y);
        let grip = self.grip.take();
        if let Some(grip) = grip.filter(|grip| own && grip.checksum == self.checksum) {
            let moving = self.group(grip.item);
            let dragged = |index: usize| {
                let item = self.item(Some(index));
                item.is_some_and(|item| {
                    let mut names = paths.lines().filter_map(|path| path.rsplit_once('/'));
                    names.any(|path| path.1 == &*item.name)
                })
            };
            if dragged(grip.item) {
                // Nothing goes into itself.
                target = target.filter(|target| !moving[*target]);
                if target.is_none() {
                    return self.move_icons(&moving, x - grip.x, y - grip.y);
                }
            }
        }
        let place = match self.place(x, y) {
            Some(Hit::Folder(path)) => Some(path),
            // Nothing can be dropped here.
            Some(_) => return,
            None => None,
        };
        let dir = match self.item(target) {
            _ if place.is_some() => place.ok_or(errno::ENOENT),
            Some(item) if item.kind == Kind::Trash => Ok(Path::from(TRASH)),
            Some(item) if item.kind.is_disk() => self.path(target.unwrap_or(0)),
            Some(item) if item.kind == Kind::Folder => items::join(&self.dir, &item.name),
            _ => Ok(items::for_new(&self.dir)),
        };
        if own && target.is_none() {
            return self.place_icons(x, y, paths);
        }
        // Folders of whole disks, from the window that shows all of them.
        let disk = |path: &str| path.rfind('/') == Some(0) && fs::can_eject(path);
        if dir.is_ok_and(|dir| &*dir == TRASH) && paths.lines().all(disk) {
            for path in paths.lines() {
                self.eject(Ok(Path::from(path)));
            }
            return;
        }
        let result = dir.and_then(|dir| {
            // Dropped where it was.
            let elsewhere = |path: &&str| {
                let parent = path.rsplit_once('/').map_or("", |p| p.0);
                &*dir != *path && *dir != *parent
            };
            let mut copied: Text<2048> = Text::default();
            let mut moved = Ok(());
            for path in paths.lines().filter(elsewhere) {
                if items::copies(path, &dir) {
                    let _ = writeln!(copied, "{path}");
                } else {
                    moved = moved.and(items::move_to(path, &dir));
                }
            }
            if !copied.is_empty() {
                moved = moved.and(copy::start(&copied, &dir));
            }
            moved
        });
        self.report(result);
        self.reload();
    }

    fn path(&self, index: usize) -> Result<Path> {
        let item = self.item(Some(index));
        if let Some(item) = item.filter(|item| item.kind.is_disk()) {
            let mut disks = self.places.removable();
            let disk = disks.find(|disk| *disk.1 == *item.name);
            return disk.map(|disk| *disk.0).ok_or(errno::ENOENT);
        }
        items::join(&self.dir, &item.map(|item| item.name).unwrap_or_default())
    }

    /// Shows what went wrong with the selected file or the open folder.
    fn report(&self, result: Result<()>) {
        if let Err(code) = result {
            let name = self.item(self.selected).map(|item| item.name);
            let name = name.unwrap_or(Text::from(&*self.dir));
            if client::show_error(&name, code).is_err() {
                sound::play(Sound::Error);
            }
        }
    }

    fn go_to(&mut self, dir: Path) {
        sound::play(Sound::Folder);
        self.dir = items::short(&dir);
        self.shown = Path::default();
        self.unselect();
        self.scroll = 0;
        self.reload();
    }

    fn go_up(&mut self) {
        let parent = self.shown.rsplit_once('/').map_or("", |p| p.0);
        self.go_to(Path::from(if parent.is_empty() { "/" } else { parent }));
    }

    fn perform(&mut self, action: Action) {
        if self.selected.is_none() && self.several() && self.perform_all(action) {
            return;
        }
        let index = self.selected.unwrap_or(0);
        let path = self.path(index);
        let result = match action {
            Action::Open => self.open(),
            Action::Copy => return self.report(path.and_then(|path| client::copy(&path))),
            Action::Paste => self.paste(),
            Action::Rename => return self.start_name(),
            Action::ToTrash => path.and_then(|path| items::move_to(&path, TRASH)),
            Action::Restore => path.and_then(|path| items::move_to(&path, DESKTOP)),
            // These windows do the rest.
            Action::Delete => path.and_then(|path| open_path(LAUNCH_DELETE, &path)),
            Action::EmptyTrash => open_path(LAUNCH_DELETE, TRASH),
            Action::Info => {
                let path = if self.selected.is_some() {
                    path
                } else {
                    Ok(self.dir)
                };
                path.and_then(|path| open_path(LAUNCH_INFO, &path))
            }
            // Another window, because large photos take some time.
            Action::Face => path.and_then(|path| open_path(LAUNCH_FACE, &path)),
            Action::Wallpaper => path.and_then(|path| open_path(LAUNCH_WALLPAPER, &path)),
            Action::NewFolder => self.create(tr("New folder", "Nowy folder"), fs::make_dir),
            Action::NewText => self.create(tr("New text.txt", "Nowy tekst.txt"), |path| {
                fs::write(path, b"")
            }),
            // Only for several items.
            Action::Keep | Action::DeleteAll => return,
            Action::Arrange | Action::Grid | Action::Free => {
                match action {
                    Action::Arrange => self.spots.clear(),
                    _ => self.spots.grid = action == Action::Grid,
                }
                self.spots.save();
                return self.change_all();
            }
            Action::Pin => path.and_then(|path| self.places.pin(&path)),
            Action::Unpin => match self.pinned.take() {
                Some(path) => self.places.unpin(&path),
                None => Ok(()),
            },
            Action::Eject => {
                let path = self.pinned.take().map_or(path, Ok);
                return self.eject(path);
            }
            Action::ConnectFtp => open_path(LAUNCH_FOLDER, "ftp://"),
            Action::ConnectSmb => open_path(LAUNCH_FOLDER, "smb://"),
            Action::CopyPlace => return self.report(client::copy(&self.shown)),
            Action::PastePlace => {
                let mut buffer = [0; CLIPBOARD_SIZE];
                return match client::paste(&mut buffer) {
                    Ok(text) => {
                        self.visit(text.lines().next().unwrap_or(""));
                    }
                    Err(code) => self.report(Err(code)),
                };
            }
            Action::Forget => {
                let server = self.pinned.take().unwrap_or_default();
                let result = connect::forget(server.trim_start_matches("net://"));
                self.places.read_known();
                result
            }
        };
        self.report(result);
        if action != Action::Open {
            self.reload();
        }
    }

    /// Does something with all marked items, if that is possible.
    fn perform_all(&mut self, action: Action) -> bool {
        let each: fn(&str) -> Result<()> = match action {
            Action::Copy => {
                let mut buffer = [0; CLIPBOARD_SIZE];
                let paths = self.marked_paths(&mut buffer);
                self.report(paths.and_then(client::copy));
                return true;
            }
            Action::Delete => {
                let first = self.marked().next().map(|i| self.icon_area(i));
                let place = first.unwrap_or(self.items_area());
                self.show_menu(place.x, place.y, &[Action::Keep, Action::DeleteAll]);
                return true;
            }
            Action::DeleteAll => items::delete,
            Action::ToTrash => |path| items::move_to(path, TRASH),
            Action::Restore => |path| items::move_to(path, DESKTOP),
            Action::Keep => return true,
            _ => return false,
        };
        let results = self
            .marked()
            .map(|i| self.path(i).and_then(|path| each(&path)));
        let result = results.fold(Ok(()), Result::and);
        self.report(result);
        self.reload();
        true
    }

    fn eject(&mut self, path: Result<Path>) {
        // Only a disk can be unplugged.
        let quiet = path.is_ok_and(|path| fs::is_disc(&path) || fs::is_network(&path));
        let result = path.and_then(|path| fs::eject(&path));
        self.report(result);
        // A drive that opens says it itself.
        if result.is_ok() && !quiet {
            let text = tr("You can unplug the disk now.", "Możesz już odłączyć dysk.");
            let _ = client::show_message(LAUNCH_NOTICE, text);
        }
        self.refresh();
    }

    /// Copies the file whose path is on the clipboard.
    fn paste(&self) -> Result<()> {
        let mut buffer = [0; CLIPBOARD_SIZE];
        let path = client::paste(&mut buffer)?;
        // Other text can be there too.
        if path.is_empty() || path.lines().any(|path| path.len() > 64) {
            return Err(errno::ENOENT);
        }
        copy::start(path, &items::for_new(&self.dir))
    }

    /// Creates something and lets the user choose its name.
    fn create(&mut self, name: &str, make: impl Fn(&str) -> Result<()>) -> Result<()> {
        let dir = items::for_new(&self.dir);
        if dir != self.dir {
            self.go_to(dir);
        }
        let path = items::free_path(&self.dir, name)?;
        make(&path)?;
        self.reload();
        self.selected = path.rsplit_once('/').and_then(|p| self.find(p.1));
        if let Some(index) = self.selected {
            self.select(index);
        }
        self.start_name();
        Ok(())
    }

    fn start_name(&mut self) {
        self.name = self.item(self.selected).map(|item| {
            let name = &*item.name;
            let (text, ending) = match name.rfind('.') {
                Some(dot) if dot > 0 => name.split_at(dot),
                _ => (name, ""),
            };
            NewName {
                text: Text::from(text),
                ending: Text::from(ending),
                untouched: true,
            }
        });
    }

    fn finish_name(&mut self) {
        let (Some(new), Some(index)) = (self.name.take(), self.selected) else {
            return;
        };
        let mut name = new.text;
        if !name.is_empty() && !name.contains('.') {
            name.push_str(&new.ending);
        }
        let old = self.item(Some(index)).map(|item| item.name);
        if name.is_empty() || old.is_some_and(|old| *old == *name) {
            return;
        }
        let result = self
            .path(index)
            .and_then(|old| fs::rename(&old, &items::join(&self.dir, &name)?));
        if self.home
            && result.is_ok()
            && let Some(old) = old
        {
            self.spots.rename(&old, &name);
            self.spots.save();
        }
        self.report(result);
        self.reload();
        self.selected = self.find(&name);
    }

    fn open(&mut self) -> Result<()> {
        let Some(item) = self.item(self.selected) else {
            return Ok(());
        };
        let path = match item.kind {
            Kind::Computer => Path::from("/"),
            Kind::Trash => Path::from(TRASH),
            kind if kind.is_disk() => self.path(self.selected.unwrap_or(0))?,
            _ => items::join(&self.dir, &item.name)?,
        };
        match item.kind {
            Kind::Folder if !self.home => {
                self.go_to(path);
                Ok(())
            }
            Kind::Computer
            | Kind::Disk
            | Kind::Card
            | Kind::Disc
            | Kind::AudioCd
            | Kind::Network
            | Kind::Trash
            | Kind::Folder => open_path(LAUNCH_FOLDER, &path),
            Kind::App => open_path(LAUNCH_PROGRAM, &path),
            Kind::Sound => open_path(LAUNCH_SOUND, &path),
            Kind::Picture => open_path(LAUNCH_PICTURE, &path),
            Kind::Font => open_path(LAUNCH_FONT, &path),
            Kind::Package => open_path(LAUNCH_PACKAGE, &path),
            Kind::SoundTheme => items::use_sounds(&path),
            Kind::Text | Kind::File => open_path(LAUNCH_TEXT, &path),
        }
    }

    /// Where icons are.
    fn items_area(&self) -> Rect {
        if self.home {
            return self.screen;
        }
        let x = self.side();
        Rect::new(
            x,
            HEADER,
            self.screen.w - x,
            self.screen.h - HEADER - FOOTER,
        )
    }

    fn clock_area(&self) -> Rect {
        let [across, down] = self.clock_place;
        let free = [self.screen.w - CLOCK.0, self.screen.h - CLOCK.1];
        // Below the bar at the top, and above the dock.
        let top = 34;
        Rect::new(
            free[0] * across / 100,
            top + (free[1] - top - 60).max(0) * down / 100,
            CLOCK.0,
            CLOCK.1,
        )
    }

    pub fn draw(&mut self, canvas: &mut Canvas) {
        if self.home {
            let rays = self.movement.rays();
            self.painted.draw(canvas, self.screen, rays);
            self.movement.draw(canvas);
            self.draw_clock(canvas);
        } else {
            canvas.fill(self.screen, BG);
        }
        for index in 0..self.count {
            self.draw_item(canvas, index);
        }
        if !self.home {
            self.rows().draw(canvas, self.bar.held());
            let height = self.screen.h - HEADER - FOOTER;
            let side = Rect::new(0, HEADER, self.side(), height);
            if side.w > 0 {
                self.places.draw(canvas, side, &self.dir);
            }
            self.draw_frame(canvas);
        }
        if let Some(band) = self.band {
            let area = area_of(band).intersect(self.items_area());
            canvas.rounded(area, 3, ACCENT, 64);
            canvas.outline(area, 3, ACCENT);
        }
        if let Some(menu) = &self.menu {
            let mut labels = [""; MOST_ACTIONS];
            let labels = labels_of(menu.actions, &mut labels);
            menu::draw(canvas, menu.area, labels, menu.selected);
        }
    }

    fn draw_clock(&self, canvas: &mut Canvas) {
        const MONTHS: [&str; 12] = [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ];
        const POLISH: [&str; 12] = [
            "sty", "lut", "mar", "kwi", "maj", "cze", "lip", "sie", "wrz", "paź", "lis", "gru",
        ];
        let Some(time) = self.time else { return };
        let area = self.clock_area();
        let mut text = Text::<24>::default();
        let _ = write!(text, "{:02}:{:02}", time.hour, time.minute);
        let x = area.x + (area.w - font::CLOCK.width(&text)) / 2;
        canvas.shadowed(&font::CLOCK, x, area.y + 8, &text, TEXT);
        let month = tr(MONTHS, POLISH)[usize::from(time.month - 1) % 12];
        let mut text = Text::<24>::default();
        let _ = write!(text, "{:02} {month} {}", time.day, time.year);
        let x = area.x + (area.w - font::BOLD.width(&text)) / 2;
        canvas.shadowed(&font::BOLD, x, area.y + 80, &text, ACCENT_AMBER);
    }

    fn draw_item(&self, canvas: &mut Canvas, index: usize) {
        let Some(item) = self.items[index] else {
            return;
        };
        let cell = self.cell(index);
        if cell.intersect(canvas.clip()).is_empty() {
            return;
        }
        let selected = self.selected == Some(index);
        let marked = selected || self.marks[index];
        let icon = self.icon_area(index);
        if marked {
            canvas.rounded(icon.grow(4), 7, TEXT, 36);
            canvas.outline(icon.grow(4), 7, MUTED);
        }
        if item.kind == Kind::Trash && self.moves_disk() {
            canvas.rounded(icon, 12, ACCENT_DIM, 235);
            canvas.icon(&icons::EJECT, icon.x, icon.y, ICON);
        } else {
            canvas.icon(item.icon(self.trash_full), icon.x, icon.y, ICON);
        }
        let label = Rect::new(cell.x + 4, cell.y + 59, cell.w - 8, 18);
        if let Some(new) = self.name.as_ref().filter(|_| selected) {
            let name = &new.text;
            canvas.rounded(
                label,
                3,
                if new.untouched { ACCENT_AMBER } else { TEXT },
                255,
            );
            let clip = canvas.clip();
            canvas.set_clip(clip.intersect(label.grow(-2)));
            // The end stays visible, because typing happens there.
            let room = label.w - 8;
            let x = label.x + 4 + (room - font::TEXT.width(name)).min(0);
            let end = canvas.text(&font::TEXT, x, label.y + 4, name, BG);
            canvas.fill(Rect::new(end, label.y + 3, 1, 13), BG);
            canvas.set_clip(clip);
            return;
        }
        let name = font::TEXT.shorten(&item.name, label.w);
        let x = label.x + (label.w - font::TEXT.width(&name)) / 2;
        if marked {
            let width = font::TEXT.width(&name) + 10;
            canvas.rounded(Rect::new(x - 5, label.y + 1, width, 18), 5, ACCENT, 255);
            canvas.text(&font::TEXT, x, label.y + 4, &name, BG);
        } else {
            canvas.shadowed(&font::TEXT, x, label.y + 4, &name, TEXT);
        }
    }

    /// Path at the top and messages at the bottom of a window.
    fn draw_frame(&self, canvas: &mut Canvas) {
        let w = self.screen.w;
        canvas.fill(Rect::new(0, 0, w, HEADER), PANEL);
        canvas.fill(Rect::new(0, HEADER - 1, w, 1), BORDER);
        canvas.rounded(up_button(), 6, PANEL_ALT, 255);
        canvas.text_centered(&font::BOLD, up_button(), "↑", ACCENT);
        let refresh = refresh_button(w);
        canvas.rounded(refresh, 6, PANEL_ALT, 255);
        canvas.icon(&icons::REFRESH, refresh.x + 3, refresh.y + 1, 24);
        let address = address_area(w);
        canvas.rounded(address, 6, BG, 255);
        canvas.outline(address, 6, BORDER);
        let place = match &*self.dir {
            _ if self.address.is_some() => "",
            "/" => tr("Computer", "Komputer"),
            TRASH => tr("Trash", "Kosz"),
            _ => &self.shown,
        };
        canvas.text(&font::TEXT, address.x + 10, address.y + 8, place, TEXT);
        if let Some(typed) = &self.address {
            canvas.outline(address, 6, ACCENT);
            let clip = canvas.clip();
            canvas.set_clip(clip.intersect(address.grow(-3)));
            // The end stays visible, because typing happens there.
            let width = font::TEXT.width(&typed.text);
            let x = address.x + 10 + (address.w - 24 - width).min(0);
            if typed.whole && width > 0 {
                let selected = Rect::new(x - 3, address.y + 5, width + 6, 17);
                canvas.rounded(selected, 4, ACCENT_DIM, 255);
            }
            let end = canvas.text(&font::TEXT, x, address.y + 8, &typed.text, TEXT);
            if !typed.whole || width == 0 {
                canvas.fill(Rect::new(end + 1, address.y + 6, 2, 15), ACCENT);
            }
            canvas.set_clip(clip);
        }

        let footer = Rect::new(0, self.screen.h - FOOTER, w, FOOTER);
        canvas.fill(footer, PANEL);
        let mut text = Text::<80>::default();
        let marked = self.marks.iter().filter(|mark| **mark).count();
        let _ = match self.item(self.selected) {
            None if marked > 0 => write!(text, "{}: {marked}", tr("Selected", "Wybrane")),
            Some(item) => write!(text, "{}", &*item.name),
            None if self.count == 0 => write!(text, "{}", tr("Empty", "Pusto")),
            None => write!(text, "{}: {}", tr("Items", "Elementy"), self.count),
        };
        canvas.text(&font::TEXT, 10, footer.y + 7, &text, MUTED);
    }
}

/// Between two points.
fn area_of([a, b]: [(i32, i32); 2]) -> Rect {
    let (x, y) = (a.0.min(b.0), a.1.min(b.1));
    Rect::new(x, y, (a.0 - b.0).abs() + 1, (a.1 - b.1).abs() + 1)
}

fn up_button() -> Rect {
    Rect::new(8, 7, 30, 26)
}

fn address_area(width: i32) -> Rect {
    Rect::new(46, 7, (refresh_button(width).x - 54).max(60), 26)
}

fn refresh_button(width: i32) -> Rect {
    Rect::new(width - 38, 7, 30, 26)
}

fn labels_of<'a>(
    actions: &[Action],
    labels: &'a mut [&'static str; MOST_ACTIONS],
) -> &'a [&'static str] {
    for (label, action) in labels.iter_mut().zip(actions) {
        *label = action.label();
    }
    &labels[..actions.len()]
}
