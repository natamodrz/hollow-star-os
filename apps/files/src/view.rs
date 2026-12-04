//! Icons that can be selected, opened, renamed and moved.

use core::fmt::Write;

use libdelta::delta_abi::{
    CLIPBOARD_SIZE, ClockPacket, KeyCode, LAUNCH_FOLDER, LAUNCH_PICTURE, LAUNCH_PROGRAM,
    LAUNCH_SOUND, LAUNCH_TEXT, errno, pointer_btn,
};
use libdelta::{Result, clock, fs, uptime_ms};
use libdelta_ui::client::{self, Event, MenuBar, Pointer, drag_path, open_path};
use libdelta_ui::i18n::tr;
use libdelta_ui::scroll::{self, ScrollBar};
use libdelta_ui::sound::{self, Sound};
use libdelta_ui::wallpaper::{self, Movement};
use libdelta_ui::{
    ACCENT, ACCENT_AMBER, BG, BORDER, Canvas, MUTED, PANEL, PANEL_ALT, Rect, TEXT, Text, font,
    menu, settings,
};

use crate::items::{self, DESKTOP, Item, Kind, Path, TRASH};
use crate::places::{MAX_DISKS, Places};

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
    // Only for the question before something is lost.
    Cancel,
    DeleteNow,
    EmptyNow,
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
            Self::Cancel => tr("Cancel", "Anuluj"),
            Self::DeleteNow => tr("Yes, delete forever", "Tak, usuń na zawsze"),
            Self::EmptyNow => tr("Yes, empty the Trash", "Tak, opróżnij Kosz"),
        }
    }
}

/// In one menu.
const MOST_ACTIONS: usize = 5;

/// In the order of their numbers.
const ACTIONS: [Action; 13] = [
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
    let file = [Open, NewFolder, NewText, Rename, ToTrash, EmptyTrash];
    add(tr("File", "Plik"), &file);
    add(tr("Edit", "Edycja"), &[Copy, Paste]);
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
    items: [Option<Item>; MAX_ITEMS],
    count: usize,
    /// Changes when the directory does.
    checksum: u32,
    trash_full: bool,
    selected: Option<usize>,
    /// Rows above the visible ones.
    scroll: i32,
    bar: ScrollBar,
    places: Places,
    /// Place in the list whose menu is open.
    pinned: Option<Path>,
    menu: Option<Menu>,
    /// New name of the selected item.
    name: Option<NewName>,
    press: Option<Press>,
    last_click: (usize, u64),
    notice: Text<80>,
    time: Option<ClockPacket>,
    change: Rect,
    /// Of the wallpaper.
    pub movement: Movement,
}

impl View {
    /// Shows the desktop without a path.
    pub fn new(width: i32, height: i32, path: Option<Path>) -> Self {
        let home = path.is_none();
        if home {
            items::prepare();
        }
        let mut view = Self {
            screen: Rect::new(0, 0, width, height),
            dock_icon: settings::dock_icon(&settings::load()),
            home,
            dir: path.unwrap_or(Path::from(DESKTOP)),
            items: [None; MAX_ITEMS],
            count: 0,
            checksum: 0,
            trash_full: false,
            selected: None,
            scroll: 0,
            bar: ScrollBar::default(),
            places: if home {
                Places::default()
            } else {
                Places::new()
            },
            pinned: None,
            menu: None,
            name: None,
            press: None,
            last_click: (0, 0),
            notice: Text::default(),
            time: None,
            change: Rect::new(0, 0, 0, 0),
            movement: Movement::NONE,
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
            let time = clock();
            let minute = |t: Option<ClockPacket>| t.map(|t| (t.day, t.hour, t.minute));
            if minute(time) != minute(self.time) {
                self.change(self.clock_area());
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
        let list = fs::list(&self.dir);
        if list.is_err() && fs::is_removable(&self.dir) {
            // The disk is gone.
            self.dir = Path::from("/");
            (self.selected, self.scroll) = (None, 0);
            return self.reload();
        }
        let text = list.as_deref().unwrap_or(&[]);
        let checksum = text.iter().fold(1, |sum: u32, byte| {
            (sum ^ u32::from(*byte)).wrapping_mul(0x0100_0193)
        });
        if checksum == self.checksum || self.name.is_some() || self.press.is_some() {
            return;
        }
        self.checksum = checksum;
        let selected = self.item(self.selected).map(|item| item.name);
        self.items.fill(None);
        self.count = 0;
        if self.home {
            self.add(Kind::Computer, tr("Computer", "Komputer"));
            for place in 0..MAX_DISKS {
                let name = self
                    .places
                    .removable()
                    .nth(place)
                    .map(|d| Text::<60>::from(d.1));
                if let Some(name) = name {
                    self.add(Kind::Disk, &name);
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
    fn place(&self, x: i32, y: i32) -> Option<Path> {
        let inside = x < self.side() && (HEADER..self.screen.h - FOOTER).contains(&y);
        self.places.hit(HEADER, x, y).filter(|_| inside)
    }

    fn cell(&self, index: usize) -> Rect {
        let i = index as i32;
        let (x, y) = if !self.home {
            let (column, row) = (i % self.columns(), i / self.columns() - self.scroll);
            let x = self.side() + 6 + column * CELL_WIDTH;
            (x, HEADER + 8 + row * CELL_HEIGHT)
        } else if index + 1 == self.count {
            let y = self.screen.h - CELL_HEIGHT - 6;
            (self.screen.w - CELL_WIDTH - 8, y)
        } else {
            let rows =
                ((self.screen.h - HOME_TOP - HOME_BOTTOM - self.dock_icon) / CELL_HEIGHT).max(1);
            let (column, row) = (i / rows, i % rows);
            (8 + column * CELL_WIDTH, HOME_TOP + row * CELL_HEIGHT)
        };
        Rect::new(x, y, CELL_WIDTH, CELL_HEIGHT)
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
        match self.item(index).map(|item| item.kind) {
            Some(Kind::Trash) => &[Open, EmptyTrash],
            Some(Kind::Computer) => &[Open],
            Some(Kind::Disk) => &[Open, Eject],
            Some(_) if in_trash => &[Restore, Delete],
            // Partitions stay where they are.
            Some(_) if &*self.dir == "/" => &[Open],
            // The Trash only has room for files of `/user`.
            Some(_) if fs::is_removable(&self.dir) => &[Open, Copy, Rename, Delete],
            Some(Kind::Folder) if !self.home => &[Open, Copy, Rename, Pin, ToTrash],
            Some(_) => &[Open, Copy, Rename, ToTrash],
            None if in_trash => &[EmptyTrash],
            None if &*self.dir == "/" => &[],
            None => &[NewFolder, NewText, Paste],
        }
    }

    fn open_menu(&mut self, x: i32, y: i32) {
        let actions = match self.pinned {
            Some(path) if fs::is_removable(&path) => &[Action::Eject],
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
        Pointer::hand(match &self.menu {
            Some(menu) => menu::hit(menu.area, menu.actions.len(), x, y).is_some(),
            None => !self.home && (up_button().contains(x, y) || self.place(x, y).is_some()),
        })
    }

    /// The wallpaper moves above the dock only, whose blurred background would be too slow.
    fn start_movement(&mut self) {
        if self.home {
            let mut area = self.screen;
            area.y = HOME_TOP;
            area.h -= HOME_TOP + HOME_BOTTOM + self.dock_icon;
            self.movement = Movement::new(&settings::load(), area);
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
                self.dock_icon = settings::dock_icon(&settings::load());
                self.start_movement();
                self.change_all();
                if !self.home {
                    self.places.read_pins();
                }
                self.reload();
            }
            Event::Release { .. } => self.press = None,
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
        if key == KeyCode::MenuAction {
            let Some(action) = ACTIONS.get(ch as usize) else {
                return;
            };
            (self.menu, self.name) = (None, None);
            // The Trash can always be emptied.
            let possible =
                self.actions(self.selected).contains(action) || self.actions(None).contains(action);
            if possible || *action == Action::EmptyTrash {
                self.perform(*action);
            } else {
                sound::play(Sound::Exclamation);
            }
            return;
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
            KeyCode::Esc => self.selected = None,
            _ => {}
        }
    }

    fn select(&mut self, index: usize) {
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
        if !self.home && up_button().contains(x, y) {
            return self.go_up();
        }
        self.notice = Text::default();
        self.selected = self.hit(x, y);
        self.pinned = None;
        if let Some(path) = self.place(x, y) {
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
            if self.places.is_pinned(&path) || fs::is_removable(&path) {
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
        let Some(item) = self.selected else { return };
        let now = uptime_ms();
        if self.last_click.0 == item && now - self.last_click.1 < DOUBLE_CLICK_MS {
            self.last_click.1 = 0;
            return self.perform(Action::Open);
        }
        self.last_click = (item, now);
        self.press = Some(Press { item, x, y });
    }

    /// Lets the desktop move the item, so that it can leave this window.
    fn drag(&mut self, x: i32, y: i32) {
        let Some(press) = &self.press else { return };
        if (x - press.x).abs().max((y - press.y).abs()) < DRAG_START {
            return;
        }
        let index = press.item;
        self.press = None;
        let kind = match self.item(Some(index)).map(|item| item.kind) {
            None | Some(Kind::Computer | Kind::Disk | Kind::Trash) => return,
            Some(Kind::Folder) => LAUNCH_FOLDER,
            Some(Kind::App) => LAUNCH_PROGRAM,
            Some(Kind::Text) => LAUNCH_TEXT,
            Some(Kind::Sound) => LAUNCH_SOUND,
            Some(Kind::Picture) => LAUNCH_PICTURE,
            Some(Kind::SoundTheme | Kind::File) => 0,
        };
        let result = self.path(index).and_then(|path| drag_path(kind, &path));
        self.report(result);
    }

    /// Puts a dropped file into the folder at this point, or into the open one.
    fn receive(&mut self, x: i32, y: i32, path: &str) {
        self.change_all();
        let target = self.hit(x, y);
        let place = self.place(x, y);
        let dir = match self.item(target) {
            _ if place.is_some() => place.ok_or(errno::ENOENT),
            Some(item) if item.kind == Kind::Trash => Ok(Path::from(TRASH)),
            Some(item) if item.kind == Kind::Disk => self.path(target.unwrap_or(0)),
            Some(item) if item.kind == Kind::Folder => items::join(&self.dir, &item.name),
            _ => Ok(self.dir),
        };
        let result = dir.and_then(|dir| {
            let parent = path.rsplit_once('/').map_or("", |p| p.0);
            // Dropped where it was.
            if &*dir == path || *dir == *parent {
                return Ok(());
            }
            items::transfer(path, &dir)
        });
        self.report(result);
        self.reload();
    }

    fn path(&self, index: usize) -> Result<Path> {
        let item = self.item(Some(index));
        if let Some(item) = item.filter(|item| item.kind == Kind::Disk) {
            let mut disks = self.places.removable();
            let disk = disks.find(|disk| *disk.1 == *item.name);
            return disk.map(|disk| *disk.0).ok_or(errno::ENOENT);
        }
        items::join(&self.dir, &item.map(|item| item.name).unwrap_or_default())
    }

    fn report(&mut self, result: Result<()>) {
        self.notice = Text::default();
        if let Err(code) = result {
            sound::play(Sound::Error);
            let reason = match code {
                -30 => tr("This place cannot be changed", "Tu nie można nic zmienić"),
                -28 => tr("The disk is full", "Dysk jest pełny"),
                -17 => tr("This name already exists", "Ta nazwa już istnieje"),
                -2 => tr(
                    "Not found. Is there a disk with /user?",
                    "Nie znaleziono. Czy jest dysk z /user?",
                ),
                _ => tr("This did not work: error", "To się nie udało: błąd"),
            };
            self.notice.push_str(reason);
            if !matches!(code, -30 | -28 | -17 | -2) {
                let _ = write!(self.notice, " {code}");
            }
        }
    }

    fn go_to(&mut self, dir: Path) {
        sound::play(Sound::Folder);
        self.dir = dir;
        self.selected = None;
        self.scroll = 0;
        self.reload();
    }

    fn go_up(&mut self) {
        let parent = self.dir.rsplit_once('/').map_or("", |p| p.0);
        self.go_to(Path::from(if parent.is_empty() { "/" } else { parent }));
    }

    /// Asks before files are lost.
    fn ask(&mut self, actions: &'static [Action]) {
        let near = match self.selected {
            Some(index) => self.cell(index),
            None => self.screen,
        };
        sound::play(Sound::Exclamation);
        self.show_menu(near.x + near.w / 2, near.y + near.h / 2, actions);
    }

    fn perform(&mut self, action: Action) {
        let index = self.selected.unwrap_or(0);
        let path = self.path(index);
        let result = match action {
            Action::Open => self.open(),
            Action::Copy => return self.report(path.and_then(|path| client::copy(&path))),
            Action::Paste => self.paste(),
            Action::Rename => return self.start_name(),
            Action::ToTrash => path.and_then(|path| items::move_to(&path, TRASH)),
            Action::Restore => path.and_then(|path| items::move_to(&path, DESKTOP)),
            Action::Cancel => return,
            Action::Delete => return self.ask(&[Action::Cancel, Action::DeleteNow]),
            Action::EmptyTrash => return self.ask(&[Action::Cancel, Action::EmptyNow]),
            Action::DeleteNow => path.and_then(|path| items::delete(&path)),
            Action::EmptyNow => items::empty(TRASH).inspect(|()| sound::play(Sound::Trash)),
            Action::NewFolder => self.create(tr("New folder", "Nowy folder"), fs::make_dir),
            Action::NewText => self.create(tr("New text.txt", "Nowy tekst.txt"), |path| {
                fs::write(path, b"")
            }),
            Action::Pin => path.and_then(|path| self.places.pin(&path)),
            Action::Unpin => match self.pinned.take() {
                Some(path) => self.places.unpin(&path),
                None => Ok(()),
            },
            Action::Eject => {
                let path = self.pinned.take().map_or(path, Ok);
                return self.eject(path);
            }
        };
        self.report(result);
        if action != Action::Open {
            self.reload();
        }
    }

    fn eject(&mut self, path: Result<Path>) {
        let result = path.and_then(|path| fs::eject(&path));
        self.report(result);
        if result.is_ok() {
            sound::play(Sound::Asterisk);
            let text = tr("You can unplug the disk now", "Możesz już odłączyć dysk");
            self.notice = Text::from(text);
        }
        self.refresh();
    }

    /// Copies the file whose path is on the clipboard.
    fn paste(&self) -> Result<()> {
        let mut buffer = [0; CLIPBOARD_SIZE];
        let path = client::paste(&mut buffer)?;
        if path.is_empty() || path.len() > 64 {
            return Err(errno::ENOENT);
        }
        items::copy_to(path, &self.dir)
    }

    /// Creates something and lets the user choose its name.
    fn create(&mut self, name: &str, make: impl Fn(&str) -> Result<()>) -> Result<()> {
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
            Kind::Disk => self.path(self.selected.unwrap_or(0))?,
            _ => items::join(&self.dir, &item.name)?,
        };
        match item.kind {
            Kind::Folder if !self.home => {
                self.go_to(path);
                Ok(())
            }
            Kind::Computer | Kind::Disk | Kind::Trash | Kind::Folder => {
                open_path(LAUNCH_FOLDER, &path)
            }
            Kind::App => open_path(LAUNCH_PROGRAM, &path),
            Kind::Sound => open_path(LAUNCH_SOUND, &path),
            Kind::Picture => open_path(LAUNCH_PICTURE, &path),
            Kind::SoundTheme => items::use_sounds(&path),
            Kind::Text | Kind::File => open_path(LAUNCH_TEXT, &path),
        }
    }

    fn clock_area(&self) -> Rect {
        Rect::new(self.screen.w / 2 - 150, 44, 300, 110)
    }

    pub fn draw(&self, canvas: &mut Canvas) {
        if self.home {
            wallpaper::draw(canvas, self.screen);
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
        } else if !self.notice.is_empty() {
            let w = font::TEXT.width(&self.notice) + 32;
            let area = Rect::new((self.screen.w - w) / 2, 170, w, 30);
            canvas.rounded(area, 8, PANEL, 240);
            canvas.outline(area, 8, ACCENT);
            canvas.text_centered(&font::TEXT, area, &self.notice, TEXT);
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
        if selected {
            canvas.rounded(cell.grow(-2), 8, ACCENT, 46);
            canvas.outline(cell.grow(-2), 8, ACCENT);
        }
        let x = cell.x + (cell.w - ICON) / 2;
        canvas.icon(item.icon(self.trash_full), x, cell.y + 7, ICON);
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
        canvas.shadowed(&font::TEXT, x, label.y + 4, &name, TEXT);
    }

    /// Path at the top and messages at the bottom of a window.
    fn draw_frame(&self, canvas: &mut Canvas) {
        let w = self.screen.w;
        canvas.fill(Rect::new(0, 0, w, HEADER), PANEL);
        canvas.fill(Rect::new(0, HEADER - 1, w, 1), BORDER);
        canvas.rounded(up_button(), 6, PANEL_ALT, 255);
        canvas.text_centered(&font::BOLD, up_button(), "↑", ACCENT);
        let address = Rect::new(46, 7, w - 54, 26);
        canvas.rounded(address, 6, BG, 255);
        canvas.outline(address, 6, BORDER);
        let place = match &*self.dir {
            "/" => tr("Computer", "Komputer"),
            TRASH => tr("Trash", "Kosz"),
            dir => dir,
        };
        canvas.text(&font::TEXT, address.x + 10, address.y + 8, place, TEXT);

        let footer = Rect::new(0, self.screen.h - FOOTER, w, FOOTER);
        canvas.fill(footer, PANEL);
        let mut text = Text::<80>::from(&*self.notice);
        if text.is_empty() {
            let _ = match self.item(self.selected) {
                Some(item) => write!(text, "{}", &*item.name),
                None if self.count == 0 => write!(text, "{}", tr("Empty", "Pusto")),
                None => write!(text, "{}: {}", tr("Items", "Elementy"), self.count),
            };
        }
        let color = if self.notice.is_empty() {
            MUTED
        } else {
            ACCENT_AMBER
        };
        canvas.text(&font::TEXT, 10, footer.y + 7, &text, color);
    }
}

fn up_button() -> Rect {
    Rect::new(8, 7, 30, 26)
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
