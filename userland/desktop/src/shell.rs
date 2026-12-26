//! Top bar, dock, Start and pointer.

use core::fmt::Write;
use core::sync::atomic::{AtomicU8, AtomicUsize, Ordering as Atomic};

use libdelta::delta_abi::POINTER_IMAGE_SIZE;
use libdelta::{Result, Shm};
use libdelta_ui::client::{self, pixels};
use libdelta_ui::glass as clear;
use libdelta_ui::i18n::tr;
use libdelta_ui::icons::{self, Icon};
use libdelta_ui::menu;
use libdelta_ui::{
    ACCENT, ACCENT_AMBER, ACCENT_DIM, BG, BORDER, CYAN, Canvas, MUTED, PANEL, PANEL_ALT, Rect,
    TEXT, Text, font, settings, shadow, theme,
};

use crate::window::Edge;

pub const TOPBAR_HEIGHT: i32 = 30;
const WHITE: u32 = 0x00F4_F1E8;
const BLACK: u32 = 0x0005_0811;
const LOGO_WIDTH: i32 = 46;

const DOCK_GAP: i32 = 10;
const DOCK_EDGE: i32 = 12;
/// Between the dock and the edges of the screen.
const DOCK_MARGIN: i32 = 6;
/// Above and below the icons.
const DOCK_FRAME: i32 = 18;
const DIVIDER: i32 = 14;
/// Round corners of panels.
const RADIUS: i32 = 12;

const TILE_WIDTH: i32 = 88;
const TILE_HEIGHT: i32 = 94;
const START_HEADER: i32 = 48;
const START_FOOTER: i32 = 36;
const START_EDGE: i32 = 16;
pub const START_COLUMNS: usize = 5;
const START_ROWS_DEFAULT: usize = 4;
const START_COLS_MIN: usize = 4;
const START_COLS_MAX: usize = 8;
const START_ROWS_MIN: usize = 3;
const START_ROWS_MAX: usize = 6;
/// Maximum number of user-installed apps shown in Start.
pub const MAX_USER_APPS: usize = 32;

static START_COLS: AtomicUsize = AtomicUsize::new(START_COLUMNS);
static START_ROWS: AtomicUsize = AtomicUsize::new(START_ROWS_DEFAULT);

pub fn set_start_grid(cols: usize, rows: usize) {
    START_COLS.store(cols.clamp(START_COLS_MIN, START_COLS_MAX), Atomic::Relaxed);
    START_ROWS.store(rows.clamp(START_ROWS_MIN, START_ROWS_MAX), Atomic::Relaxed);
}

pub fn start_columns() -> usize {
    START_COLS.load(Atomic::Relaxed)
}

fn start_fit_cols(screen: Rect) -> usize {
    let avail = (screen.w - 24 - 2 * START_EDGE + 8).max(TILE_WIDTH);
    (avail / TILE_WIDTH) as usize
}

fn start_fit_rows(screen: Rect) -> usize {
    let avail = (screen.h - 2 * TOPBAR_HEIGHT - START_HEADER - START_FOOTER).max(TILE_HEIGHT);
    (avail / TILE_HEIGHT) as usize
}

pub fn start_columns_for(screen: Rect) -> usize {
    let max_c = start_fit_cols(screen).clamp(START_COLS_MIN, START_COLS_MAX);
    start_columns().min(max_c)
}

fn start_rows_for(screen: Rect) -> usize {
    let max_r = start_fit_rows(screen).clamp(START_ROWS_MIN, START_ROWS_MAX);
    START_ROWS.load(Atomic::Relaxed).min(max_r)
}

/// Persisted order of the main Start menu tiles (`0..=FOLDER`).
pub struct StartOrder {
    order: [usize; FOLDER + 1],
}

impl Default for StartOrder {
    fn default() -> Self {
        Self {
            order: core::array::from_fn(|i| i),
        }
    }
}

impl StartOrder {
    const FILE: &'static str = "/user/config/start-order";

    pub fn load() -> Self {
        let mut me = Self::default();
        let Ok(raw) = libdelta::fs::read(Self::FILE) else {
            return me;
        };
        let Ok(text) = core::str::from_utf8(&raw) else {
            return me;
        };
        let mut used = [false; FOLDER + 1];
        let mut out = [0usize; FOLDER + 1];
        let mut len = 0usize;
        for name in text.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            if let Some(idx) = (0..=FOLDER).find(|&i| APPS[i].name == name)
                && !used[idx]
            {
                used[idx] = true;
                out[len] = idx;
                len += 1;
            }
        }
        for (i, &seen) in used.iter().enumerate() {
            if !seen {
                out[len] = i;
                len += 1;
            }
        }
        me.order = out;
        me
    }

    pub fn save(&self) {
        let mut text: Text<256> = Text::default();
        for (i, &app) in self.order.iter().enumerate() {
            if i > 0 {
                text.push_str(",");
            }
            text.push_str(APPS[app].name);
        }
        let _ = libdelta::fs::make_dir("/user/config");
        let _ = libdelta::fs::write(Self::FILE, text.as_bytes());
    }

    pub fn app_at(&self, index: usize) -> usize {
        self.order.get(index).copied().unwrap_or(index)
    }

    pub fn move_tile(&mut self, from: usize, to: usize) {
        if from >= self.order.len() || to >= self.order.len() || from == to {
            return;
        }
        let item = self.order[from];
        if from < to {
            for i in from..to {
                self.order[i] = self.order[i + 1];
            }
        } else {
            for i in (to + 1..=from).rev() {
                self.order[i] = self.order[i - 1];
            }
        }
        self.order[to] = item;
    }
}

/// What a tile after those of [`APPS`] does.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Kind {
    /// Starts the program at [`UserApp::path`].
    #[default]
    Program,
    /// Opens the folder with the programs of the Linux system.
    LinuxFolder,
    /// A terminal of the Linux system.
    LinuxTerminal,
    /// The program that looks after the Linux system.
    LinuxTool,
    /// Runs the command in [`UserApp::path`], made for Linux, with a window or in a terminal.
    Linux { terminal: bool },
}

/// A tile after those of [`APPS`], such as a program that the user has installed in `/user/apps`
/// (or `/user/<account>/apps`).
#[derive(Clone, Copy, Default)]
pub struct UserApp {
    pub name: Text<32>,
    pub path: Text<160>,
    pub kind: Kind,
}

impl UserApp {
    fn icon(&self) -> &'static Icon {
        match self.kind {
            Kind::Program | Kind::Linux { .. } => &icons::APP,
            Kind::LinuxFolder => &icons::FOLDER,
            Kind::LinuxTerminal => &icons::TERMINAL,
            Kind::LinuxTool => &icons::LINUX,
        }
    }

    fn is_linux(&self) -> bool {
        !matches!(self.kind, Kind::Program | Kind::LinuxTool)
    }
}

/// The penguin in the upper right corner of an icon.
pub fn linux_mark(canvas: &mut Canvas, icon: Rect) {
    let side = (icon.w * 9 / 20).max(14);
    let area = Rect::new(icon.x + icon.w - side + 3, icon.y - 3, side, side);
    canvas.scaled_icon(&icons::TUX, area);
}

pub struct App {
    pub name: &'static str,
    polish: &'static str,
    pub icon: &'static Icon,
}

/// How many of [`APPS`] are in the dock until the user changes that.
const PINNED: usize = 6;

/// Programs in Start. Those after [`FOLDER`] are inside it.
pub const APPS: [App; 18] = [
    App {
        name: "Terminal",
        polish: "Terminal",
        icon: &icons::TERMINAL,
    },
    App {
        name: "Notes",
        polish: "Notatki",
        icon: &icons::NOTES,
    },
    App {
        name: "Files",
        polish: "Pliki",
        icon: &icons::FILES,
    },
    App {
        name: "System",
        polish: "System",
        icon: &icons::SYSTEM,
    },
    App {
        name: "Settings",
        polish: "Ustawienia",
        icon: &icons::SETTINGS,
    },
    App {
        name: "Help",
        polish: "Pomoc",
        icon: &icons::HELP,
    },
    App {
        name: "Calculator",
        polish: "Kalkulator",
        icon: &icons::CALCULATOR,
    },
    App {
        name: "Player",
        polish: "Odtwarzacz",
        icon: &icons::PLAYER,
    },
    App {
        name: "Mines",
        polish: "Saper",
        icon: &icons::MINES,
    },
    App {
        name: "Paint",
        polish: "Paint",
        icon: &icons::PAINT,
    },
    App {
        name: "Utilities",
        polish: "Narzędzia",
        icon: &icons::FOLDER,
    },
    App {
        name: "Disks",
        polish: "Dyski",
        icon: &icons::DISKS,
    },
    App {
        name: "Tasks",
        polish: "Zadania",
        icon: &icons::TASKS,
    },
    App {
        name: "Network",
        polish: "Sieć",
        icon: &icons::NETWORK,
    },
    App {
        name: "Fonts",
        polish: "Czcionki",
        icon: &icons::FONTS,
    },
    App {
        name: "Update",
        polish: "Aktualizacja",
        icon: &icons::UPDATE,
    },
    App {
        name: "Packages",
        polish: "Paczki",
        icon: &icons::PACKAGES,
    },
    App {
        name: "Linux",
        polish: "Linux",
        icon: &icons::LINUX,
    },
];

/// Place of the folder of utilities in [`APPS`]. It opens in Start.
pub const FOLDER: usize = 10;

/// What Start shows.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Folder {
    Main,
    Utilities,
    /// The programs of the Linux system.
    Linux,
}

static OPEN: AtomicU8 = AtomicU8::new(Folder::Main as u8);

/// Shows all programs of Start or those of a folder.
pub fn open_folder(folder: Folder) {
    OPEN.store(folder as u8, Atomic::Relaxed);
}

pub fn folder() -> Folder {
    match OPEN.load(Atomic::Relaxed) {
        1 => Folder::Utilities,
        2 => Folder::Linux,
        _ => Folder::Main,
    }
}

pub fn in_folder() -> bool {
    folder() != Folder::Main
}

/// Places in [`APPS`] that Start shows now.
pub fn start_apps() -> core::ops::Range<usize> {
    match folder() {
        Folder::Main => 0..FOLDER + 1,
        // The last one is Linux, whose programs need 64 bits.
        Folder::Utilities => FOLDER + 1..APPS.len() - usize::from(cfg!(target_arch = "x86")),
        Folder::Linux => 0..0,
    }
}

impl App {
    pub fn label(&self) -> &'static str {
        tr(self.name, self.polish)
    }
}

/// Title of a window in the language of the user, if it has the name of a program.
pub fn translated(title: &str) -> &str {
    match APPS.iter().find(|app| *app.name == *title) {
        Some(app) => app.label(),
        None => title,
    }
}

/// Programs that always are in the dock, as places in [`APPS`].
pub struct Pins([usize; APPS.len()], usize);

impl Pins {
    pub fn new(settings: &str) -> Self {
        let mut pins = Self(core::array::from_fn(|app| app), PINNED);
        if let Some(names) = settings::get(settings, "dock") {
            pins.1 = 0;
            for name in names.split(',') {
                let app = APPS.iter().position(|app| app.name == name);
                if let Some(app) = app.filter(|app| !pins.list().contains(app)) {
                    pins.toggle(app);
                }
            }
        }
        pins
    }

    pub fn list(&self) -> &[usize] {
        &self.0[..self.1]
    }

    /// Adds a program at the end, or takes it out.
    pub fn toggle(&mut self, app: usize) {
        match self.list().iter().position(|pin| *pin == app) {
            Some(place) => {
                self.0[place..self.1].rotate_left(1);
                self.1 -= 1;
            }
            None => {
                self.0[self.1] = app;
                self.1 += 1;
            }
        }
    }

    /// Value for the settings.
    pub fn names(&self) -> Text<160> {
        let mut names = Text::default();
        for (i, app) in self.list().iter().enumerate() {
            names.push_str(if i > 0 { "," } else { "" });
            names.push_str(APPS[*app].name);
        }
        names
    }
}

pub fn topbar_area(screen: Rect) -> Rect {
    Rect::new(0, 0, screen.w, TOPBAR_HEIGHT)
}

pub fn logo_area() -> Rect {
    Rect::new(0, 0, LOGO_WIDTH, TOPBAR_HEIGHT)
}

/// The name of the program in the top bar, which opens its menu.
pub fn title_area(title: &str) -> Rect {
    Rect::new(
        LOGO_WIDTH - 8,
        3,
        font::BOLD.width(title) + 16,
        TOPBAR_HEIGHT - 7,
    )
}

/// Which menu of the top bar is open, for its highlight.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Open {
    Nothing,
    /// The menu of the program, under its name.
    App,
    Tab(usize),
    Tray(u64),
}

/// Titles of the menus in the top bar.
pub type Tabs = [Text<20>; MAX_TABS];
pub const MAX_TABS: usize = 6;

/// Place of a menu title.
pub fn tab_area(title: &str, tabs: &Tabs, index: usize) -> Rect {
    let width = |text: &str| font::TEXT.width(text) + 20;
    let space = if title.is_empty() { 0 } else { 8 };
    let before: i32 = tabs[..index].iter().map(|tab| width(tab)).sum();
    let x = LOGO_WIDTH + font::BOLD.width(title) + space + before;
    Rect::new(x, 3, width(&tabs[index]), TOPBAR_HEIGHT - 7)
}

/// `open` is the number of the menu that is open.
#[allow(clippy::too_many_arguments)]
pub fn topbar(
    canvas: &mut Canvas,
    screen: Rect,
    title: &str,
    tray: &crate::tray::TrayStore,
    user: u32,
    tabs: &Tabs,
    open: Open,
    glass: &mut Glass,
    scratch: &mut [u32],
) {
    let bar = topbar_area(screen);
    let aurora = theme::aurora();
    let tint = if aurora { 128 } else { 205 };
    let picture = pixels(&mut glass.pixels);
    if glass.blur == 0 {
        glass.area = bar;
    }
    if glass.area != bar && canvas.frost(bar, PANEL, (tint, glass.blur), picture, scratch) {
        glass.area = bar;
        if aurora {
            let size = (bar.w * bar.h) as usize;
            let mut pic = Canvas::new(&mut picture[..size], bar.w as usize);
            clear::shine(&mut pic, Rect::new(0, 0, bar.w, bar.h), 0, 150);
        }
    }
    if glass.blur > 0 && glass.area == bar {
        canvas.glass(bar, 0, picture);
    } else if aurora {
        canvas.tint(bar, PANEL, 150);
        clear::shine(canvas, bar, 0, 150);
    } else {
        canvas.tint(bar, PANEL, 232);
    }
    canvas.fill(Rect::new(0, bar.h - 1, bar.w, 1), BORDER);
    canvas.text_centered(&font::TITLE, logo_area(), "★", ACCENT);
    if open == Open::App && !title.is_empty() {
        canvas.rounded(title_area(title), 6, ACCENT_DIM, 255);
    }
    canvas.text(&font::BOLD, LOGO_WIDTH, 10, title, TEXT);
    for (i, tab) in tabs.iter().enumerate().filter(|tab| !tab.1.is_empty()) {
        let area = tab_area(title, tabs, i);
        if open == Open::Tab(i) {
            canvas.rounded(area, 6, ACCENT_DIM, 255);
        }
        canvas.text(&font::TEXT, area.x + 10, 10, tab, TEXT);
    }
    let tray_open = match open {
        Open::Tray(pid) => Some(pid),
        _ => None,
    };
    tray.draw(canvas, screen, user, tray_open);
}

/// Place of the dock and its icons.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Dock {
    screen: Rect,
    /// Size of the icons.
    icon: i32,
    /// Slots after Start.
    pub count: usize,
    pub hidden: bool,
}

impl Dock {
    /// The icons get smaller than `icon` if there are too many.
    pub fn new(screen: Rect, icon: i32, count: usize) -> Self {
        let slots = count as i32 + 1;
        let room = screen.w - 2 * DOCK_MARGIN - 2 * DOCK_EDGE - DIVIDER;
        Self {
            screen,
            icon: icon.min((room + DOCK_GAP) / slots - DOCK_GAP),
            count,
            hidden: false,
        }
    }

    fn height(&self) -> i32 {
        self.icon + DOCK_FRAME
    }

    /// Height with the space around it.
    pub fn space(&self) -> i32 {
        self.height() + DOCK_GAP
    }

    /// Empty while the dock is hidden.
    pub fn area(&self) -> Rect {
        if self.hidden {
            return Rect::new(0, 0, 0, 0);
        }
        let last = self.slot(self.count);
        let y = self.screen.h - self.height() - DOCK_MARGIN;
        let width = last.x + last.w + DOCK_EDGE - DOCK_MARGIN;
        Rect::new(DOCK_MARGIN, y, width, self.height())
    }

    /// Slot 0 opens Start. Programs follow, and then other open windows.
    pub fn slot(&self, slot: usize) -> Rect {
        let gap = if slot > 0 { DIVIDER } else { 0 };
        let x = DOCK_MARGIN + DOCK_EDGE + slot as i32 * (self.icon + DOCK_GAP) + gap;
        let y = self.screen.h - DOCK_MARGIN - self.height() + DOCK_FRAME / 2;
        Rect::new(x, y, self.icon, self.icon)
    }

    /// Slot at a point.
    pub fn hit(&self, x: i32, y: i32) -> Option<usize> {
        let mut slots = 0..=self.count;
        slots.find(|slot| !self.hidden && self.slot(*slot).grow(5).contains(x, y))
    }

    /// Place of the name above a slot.
    pub fn label_area(&self, slot: usize, name: &str) -> Rect {
        let y = self.screen.h - self.height() - DOCK_MARGIN - 28;
        Rect::new(self.slot(slot).x - 8, y, font::TEXT.width(name) + 20, 24)
    }
}

/// `programs` are the icons after Start, and `hovered` is the slot under the pointer.
pub fn dock(
    canvas: &mut Canvas,
    dock: &Dock,
    programs: &[&Icon],
    start: bool,
    hovered: Option<usize>,
    glass: &mut Glass,
    scratch: &mut [u32],
) {
    let area = dock.area();
    panel(canvas, area, RADIUS, glass, scratch);
    let divider = dock.slot(1).x - (DIVIDER + DOCK_GAP) / 2;
    if !programs.is_empty() {
        canvas.fill(Rect::new(divider, area.y + 12, 1, area.h - 24), BORDER);
    }
    let icons = [&icons::START].into_iter().chain(programs.iter().copied());
    for (slot, icon) in icons.enumerate() {
        let place = dock.slot(slot);
        if hovered == Some(slot) {
            canvas.rounded(place.grow(4), 9, TEXT, 30);
        }
        canvas.scaled_icon(icon, place);
    }
    if start {
        let place = dock.slot(0);
        let line = Rect::new(place.x + 6, place.y + place.h + 4, place.w - 12, 3);
        canvas.rounded(line, 1, ACCENT, 255);
    }
}

/// Eight dots in a circle, of which the brightest goes round with `step`.
pub fn busy(canvas: &mut Canvas, area: Rect, step: u64) {
    const PLACES: [(i32, i32); 8] = [
        (0, -8),
        (6, -6),
        (8, 0),
        (6, 6),
        (0, 8),
        (-6, 6),
        (-8, 0),
        (-6, -6),
    ];
    let (x, y) = (area.x + area.w / 2, area.y + area.h / 2);
    for (i, place) in PLACES.iter().enumerate() {
        let behind = (step + 8 - i as u64) % 8;
        let dot = Rect::new(x + place.0 - 2, y + place.1 - 2, 4, 4);
        canvas.rounded(dot, 2, ACCENT, 255 - behind as u8 * 28);
    }
}

/// Dot below a program that is open.
pub fn dock_dot(canvas: &mut Canvas, dock: &Dock, slot: usize) {
    let place = dock.slot(slot);
    let dot = Rect::new(place.x + place.w / 2 - 2, place.y + place.h + 3, 4, 4);
    canvas.rounded(dot, 2, TEXT, 255);
}

/// Name above a slot.
pub fn dock_label(canvas: &mut Canvas, dock: &Dock, slot: usize, name: &str) {
    let area = dock.label_area(slot, name);
    canvas.rounded(area, 6, PANEL, 255);
    canvas.outline(area, 6, ACCENT);
    canvas.text_centered(&font::TEXT, area, name, ACCENT_AMBER);
}

/// How many tiles fit in Start on `screen` after those of [`APPS`].
pub fn start_capacity(screen: Rect) -> usize {
    let total = start_rows_for(screen) * start_columns_for(screen);
    total.saturating_sub(start_apps().len()).min(MAX_USER_APPS)
}

pub fn start_area(screen: Rect, _count: usize) -> Rect {
    let cols = start_columns_for(screen) as i32;
    let rows = start_rows_for(screen) as i32;
    let w = (cols * TILE_WIDTH + 2 * START_EDGE - 8).min(screen.w - 16);
    let h = (START_HEADER + rows * TILE_HEIGHT + START_FOOTER).min(screen.h - 2 * TOPBAR_HEIGHT);
    Rect::new((screen.w - w) / 2, (screen.h - h) / 2, w, h)
}

/// Largest Start area possible on `screen`, for allocating [`Glass`].
pub fn start_max_area(screen: Rect) -> Rect {
    let max_cols = start_fit_cols(screen).clamp(START_COLS_MIN, START_COLS_MAX) as i32;
    let max_rows = start_fit_rows(screen).clamp(START_ROWS_MIN, START_ROWS_MAX) as i32;
    let w = (max_cols * TILE_WIDTH + 2 * START_EDGE - 8).min(screen.w - 16);
    let h =
        (START_HEADER + max_rows * TILE_HEIGHT + START_FOOTER).min(screen.h - 2 * TOPBAR_HEIGHT);
    Rect::new((screen.w - w) / 2, (screen.h - h) / 2, w, h)
}

pub fn start_tile(screen: Rect, count: usize, index: usize) -> Rect {
    let area = start_area(screen, count);
    let cols = start_columns_for(screen);
    let (column, row) = (index % cols, index / cols);
    let x = area.x + START_EDGE + column as i32 * TILE_WIDTH;
    let y = area.y + START_HEADER + row as i32 * TILE_HEIGHT;
    Rect::new(x, y, TILE_WIDTH - 8, TILE_HEIGHT - 8)
}

pub fn start(
    canvas: &mut Canvas,
    screen: Rect,
    order: &StartOrder,
    user_apps: &[UserApp],
    selected: usize,
    glass: &mut Glass,
    scratch: &mut [u32],
) {
    let built_in = &APPS[start_apps()];
    let extras = match folder() {
        Folder::Utilities => &[],
        _ => user_apps,
    };
    let count = built_in.len() + extras.len();
    let area = start_area(screen, count);
    shadow::MENU.draw(canvas, area, RADIUS);
    panel(canvas, area, RADIUS, glass, scratch);
    canvas.text(&font::TITLE, area.x + 16, area.y + 14, "★", ACCENT);
    let x = area.x + 44;
    canvas.text(
        &font::BOLD,
        x,
        area.y + 17,
        match folder() {
            Folder::Main => tr("Start - Applications", "Start - Programy"),
            Folder::Utilities => tr("Start - Utilities", "Start - Narzędzia"),
            Folder::Linux => tr("Start - Linux programs", "Start - Programy z Linuksa"),
        },
        if theme::aurora() { TEXT } else { ACCENT_AMBER },
    );
    canvas.fill(Rect::new(area.x + 16, area.y + 38, area.w - 32, 1), BORDER);
    let draw_tile = |canvas: &mut Canvas, i: usize, icon: &Icon, name: &str| {
        let tile = start_tile(screen, count, i);
        if tile.intersect(canvas.clip()).is_empty() {
            return;
        }
        let chosen = i == selected;
        if theme::aurora() {
            let color = if chosen {
                (ACCENT, 130)
            } else {
                (0x00FF_FFFF, 18)
            };
            clear::tile(canvas, tile, 8, color);
            let edge = if chosen { 0x00E4_DAFF } else { 0x0086_78C4 };
            canvas.outline(tile, 8, theme::tinted(edge));
        } else {
            let clear = if glass.blur > 0 { 150 } else { 220 };
            canvas.rounded(tile, 8, if chosen { PANEL_ALT } else { BG }, clear);
            canvas.outline(tile, 8, if chosen { ACCENT } else { BORDER });
        }
        canvas.icon(icon, tile.x + (tile.w - 48) / 2, tile.y + 9, 48);
        let label = Rect::new(tile.x, tile.y + 62, tile.w, 18);
        canvas.text_centered(&font::TEXT, label, name, TEXT);
    };
    let max_tiles = start_rows_for(screen) * start_columns_for(screen);
    for i in 0..built_in.len().min(max_tiles) {
        let app = if in_folder() {
            &built_in[i]
        } else {
            &APPS[order.app_at(i)]
        };
        draw_tile(canvas, i, app.icon, app.label());
    }
    for (j, app) in extras.iter().enumerate() {
        let idx = built_in.len() + j;
        if idx >= max_tiles {
            break;
        }
        draw_tile(canvas, idx, app.icon(), &app.name);
        if app.is_linux() {
            let tile = start_tile(screen, count, idx);
            let icon = Rect::new(tile.x + (tile.w - 48) / 2, tile.y + 9, 48, 48);
            linux_mark(canvas, icon);
        }
    }
    let footer = Rect::new(
        area.x,
        area.y + area.h - START_FOOTER,
        area.w,
        START_FOOTER - 6,
    );
    let hint = match folder() {
        Folder::Linux => tr("[Enter] Open   [Esc] Back", "[Enter] Otwórz   [Esc] Wróć"),
        _ => tr(
            "[Enter] Open   [Drag] Move   [Right click] Pin to the dock",
            "[Enter] Otwórz   [Przeciągnij] Przesuń   [Prawy] Przypnij do docka",
        ),
    };
    canvas.text_centered(&font::TEXT, footer, hint, CYAN);
}

const START_STEPS: i32 = 4;

pub fn boot_area(screen: Rect) -> Rect {
    let w = 460.min(screen.w);
    Rect::new((screen.w - w) / 2, (screen.h - 200) / 2, w, 200)
}

/// The name of the system with its star, what happens now, and how far the start is.
pub fn boot(canvas: &mut Canvas, screen: Rect, step: i32) {
    const NAME: &str = "Hollow Star OS";
    const GAP: i32 = 18;
    canvas.fill(screen, 0);
    let area = boot_area(screen);
    let (name, star) = (font::LOGO.width(NAME), font::EMBLEM.width("★"));
    let x = area.x + (area.w - name - GAP - star) / 2;
    let row = |x, w| Rect::new(x, area.y, w, 110);
    canvas.text_centered(&font::EMBLEM, row(x, star), "★", ACCENT);
    canvas.text_centered(&font::LOGO, row(x + star + GAP, name), NAME, TEXT);
    let steps = tr(
        [
            "Starting the drivers",
            "Checking the disks",
            "Checking the protection of programs",
            "Starting the desktop",
        ],
        [
            "Uruchamianie sterowników",
            "Sprawdzanie dysków",
            "Sprawdzanie ochrony programów",
            "Uruchamianie pulpitu",
        ],
    );
    let text = steps[step.clamp(0, START_STEPS - 1) as usize];
    let line = Rect::new(area.x, area.y + 124, area.w, 22);
    canvas.text_centered(&font::TEXT, line, text, MUTED);
    let bar = Rect::new(area.x + 70, area.y + 160, area.w - 140, 6);
    canvas.rounded(bar, 3, PANEL_ALT, 255);
    let part = (bar.w * (step + 1) / (START_STEPS + 1)).min(bar.w);
    canvas.rounded(Rect::new(bar.x, bar.y, part, bar.h), 3, ACCENT, 255);
}

/// How the work with the computer ends.
#[derive(Clone, Copy)]
pub enum End {
    Restart = 1,
    Off,
    /// The computer cannot switch itself off.
    Failed,
}

/// Says how it ends when the login screen cannot do that.
pub fn ending(canvas: &mut Canvas, screen: Rect, end: End) {
    canvas.tint(screen, 0, 150);
    let text = match end {
        End::Restart => tr("Restarting…", "Uruchamianie ponownie…"),
        End::Off => tr("Switching off…", "Wyłączanie…"),
        End::Failed => tr(
            "You can now switch the computer off.",
            "Możesz teraz wyłączyć komputer przyciskiem.",
        ),
    };
    canvas.text_centered(&font::TITLE, screen, text, TEXT);
}

/// Part of a panel that is not next to a round corner.
pub fn inside(panel: Rect) -> Rect {
    Rect::new(panel.x, panel.y + RADIUS, panel.w, panel.h - 2 * RADIUS)
}

const MAX_BLUR: usize = 24;
/// How much of the panel's own color is in its glass, of 255.
const TINT: u8 = 165;
const AURORA_TINT: u8 = 92;
/// Menus have small text, which must be easy to read.
const POPUP_TINT: u8 = 140;

/// The setting of the blur, from 0 to 100, in pixels.
pub fn blur_pixels(percent: usize) -> usize {
    (percent * MAX_BLUR).div_ceil(100)
}

/// Blurred background of a panel. Making it takes long, so it is kept.
pub struct Glass {
    pixels: Shm,
    area: Rect,
    /// In pixels. With 0, nothing can be seen through the panel, which is faster.
    pub blur: usize,
}

impl Glass {
    pub fn new(area: Rect) -> Result<Self> {
        Ok(Self {
            pixels: Shm::new((area.w * area.h * 4) as usize)?,
            area: Rect::new(0, 0, 0, 0),
            blur: 0,
        })
    }

    /// Changes the blur, from 0 to 100.
    /// The glass is blurred again only when the strength changes, so that other settings do
    /// not make the screen wait for it.
    pub fn set_blur(&mut self, percent: usize) {
        let blur = blur_pixels(percent);
        if blur != self.blur {
            self.blur = blur;
            self.forget();
        }
    }

    pub fn memory(&self) -> &Shm {
        &self.pixels
    }

    pub fn fits(&self, area: Rect) -> bool {
        self.area == area
    }

    /// The next picture needs all that is below.
    pub fn forget(&mut self) {
        self.area = Rect::new(0, 0, 0, 0);
    }
}

/// The glass below what `draw` puts on it, with a shadow.
pub fn notices(canvas: &mut Canvas, area: Rect, glass: &mut Glass, scratch: &mut [u32]) {
    shadow::MENU.draw(canvas, area, 8);
    panel(canvas, area, 8, glass, scratch);
}

fn panel(canvas: &mut Canvas, area: Rect, radius: i32, glass: &mut Glass, scratch: &mut [u32]) {
    let picture = pixels(&mut glass.pixels);
    if glass.blur == 0 {
        glass.area = area;
    }
    let aurora = theme::aurora();
    let tint = match aurora {
        true if radius < RADIUS => POPUP_TINT,
        true => AURORA_TINT,
        false => TINT,
    };
    if glass.area != area && canvas.frost(area, PANEL, (tint, glass.blur), picture, scratch) {
        glass.area = area;
        if aurora {
            let size = (area.w * area.h) as usize;
            let mut picture = Canvas::new(&mut picture[..size], area.w as usize);
            clear::shine(&mut picture, Rect::new(0, 0, area.w, area.h), 0, 190);
        }
    }
    if glass.blur > 0 && glass.area == area {
        canvas.glass(area, radius, picture);
    } else {
        canvas.rounded(area, radius, PANEL, 255);
    }
    if aurora {
        clear::rim(canvas, area, radius);
    } else {
        canvas.outline(area, radius, ACCENT);
    }
}

/// A menu of glass like Start.
pub fn popup(
    canvas: &mut Canvas,
    area: Rect,
    labels: &[&str],
    selected: usize,
    glass: &mut Glass,
    scratch: &mut [u32],
) {
    shadow::MENU.draw(canvas, area, 8);
    panel(canvas, area, 8, glass, scratch);
    menu::rows(canvas, area, labels, selected);
}

/// Place of the icon of a file that is being dragged.
pub fn dragged_area(x: i32, y: i32) -> Rect {
    Rect::new(x - 24, y - 24, 48, 48)
}

/// With the number of files when there are several.
pub fn dragged(canvas: &mut Canvas, icon: &Icon, count: u32, x: i32, y: i32) {
    let area = dragged_area(x, y);
    canvas.faded_icon(icon, area.x, area.y, area.w, 190);
    if count > 1 {
        let mut text = Text::<8>::default();
        let _ = write!(text, "{count}");
        let width = (font::BOLD.width(&text) + 10).max(18);
        let badge = Rect::new(area.x + area.w - width, area.y, width, 18);
        canvas.rounded(badge, 9, ACCENT, 255);
        canvas.text_centered(&font::BOLD, badge, &text, BG);
    }
}

/// What the pointer shows.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Program(client::Pointer),
    /// A window is being moved.
    Move,
    /// This edge can be moved.
    Edge(Edge),
    /// The picture of a program ([`Picture`]) with this number.
    Image(u32),
    Hidden,
}

/// Width and height of a picture of the pointer.
const SIDE: usize = POINTER_IMAGE_SIZE;

/// How a program has drawn the pointer: pixels multiplied by their alpha.
pub struct Picture {
    pixels: Shm,
    hot: (i32, i32),
    pub number: u32,
}

impl Picture {
    pub fn new() -> Result<Self> {
        Ok(Self {
            pixels: Shm::new(SIDE * SIDE * 4)?,
            hot: (0, 0),
            number: 0,
        })
    }

    /// Another picture, which gets a number of its own.
    pub fn set(&mut self, pixels: &[u32], hot: (u32, u32)) {
        for (to, from) in client::pixels(&mut self.pixels).iter_mut().zip(pixels) {
            *to = *from;
        }
        let most = SIDE as u32 - 1;
        self.hot = (hot.0.min(most) as i32, hot.1.min(most) as i32);
        self.number = self.number.wrapping_add(1);
    }

    fn area(&self, x: i32, y: i32) -> Rect {
        Rect::new(x - self.hot.0, y - self.hot.1, SIDE as i32, SIDE as i32)
    }

    fn draw(&mut self, canvas: &mut Canvas, x: i32, y: i32) {
        let area = self.area(x, y);
        let picture = pixels(&mut self.pixels);
        let visible = area.intersect(canvas.clip());
        let width = canvas.width();
        let screen = canvas.pixels_mut();
        for y in visible.y..visible.y + visible.h {
            for x in visible.x..visible.x + visible.w {
                let color = picture[((y - area.y) * area.w + x - area.x) as usize];
                let keep = 255 - (color >> 24);
                let below = &mut screen[(y * width + x) as usize];
                let part = |shift: u32| {
                    let sum =
                        (color >> shift & 0xFF) + ((*below >> shift & 0xFF) * keep + 127) / 255;
                    sum.min(255) << shift
                };
                *below = part(16) | part(8) | part(0);
            }
        }
    }
}

/// Colors and size of the pointer.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Pointer {
    size: i32,
    /// Inside, tail and edge.
    colors: [u32; 3],
    /// Color of the glass instead of the colors.
    glass: Option<u32>,
}

impl Pointer {
    pub const NORMAL: Self = Self {
        size: 32,
        colors: [WHITE, ACCENT, BLACK],
        glass: None,
    };

    /// The colors have the same numbers as on Deck. From 4 on they are of glass.
    pub fn new(settings: &str) -> Self {
        let colors = match settings::get(settings, "cursor") {
            Some("1") => [ACCENT, ACCENT_AMBER, BLACK],
            Some("2") => [0x0010_141C, ACCENT, WHITE],
            Some("3") => [0x005C_E1E6, WHITE, BLACK],
            _ => Self::NORMAL.colors,
        };
        let glass = match settings::get(settings, "cursor") {
            Some("4") => Some(0x0084_98C8),
            Some("5") => Some(0x002A_72F0),
            Some("6") => Some(0x0010_B4C8),
            Some("7") => Some(0x0022_B45A),
            Some("8") => Some(0x00F0_A010),
            Some("9") => Some(0x00E8_3A48),
            Some("10") => Some(0x00F0_5AA8),
            Some("11") => Some(0x0084_4AF0),
            Some("12") => Some(0x0020_283C),
            _ => None,
        };
        let size = match settings::get(settings, "cursor_size") {
            Some("2") => 44,
            Some("3") => 56,
            _ => Self::NORMAL.size,
        };
        Self {
            size,
            colors,
            glass,
        }
    }

    /// Pixels of the largest area.
    pub const PIXELS: usize = 102 * 102;

    /// `picture` is what [`Shape::Image`] shows.
    pub fn area(&self, x: i32, y: i32, shape: Shape, picture: &Picture) -> Rect {
        if matches!(shape, Shape::Image(_)) {
            return picture.area(x, y);
        }
        let before = self.size / 2 + self.shadow();
        let size = self.size + self.size / 2 + 2 * self.shadow();
        Rect::new(x - before, y - before, size, size)
    }

    /// How far the shadow goes to the right and down.
    fn shadow(&self) -> i32 {
        self.size / 8 + 2
    }

    /// Renders `shape` into a 64×64 premultiplied ARGB32 hardware cursor buffer and returns
    /// `(pixels, hot_x, hot_y)` so the display plane can be placed at `(x - hot_x, y - hot_y)`.
    /// Uses dual black/white background rendering to recover exact anti-aliased alpha, black
    /// outlines, soft drop shadows, and glass translucency.
    pub fn hw_bitmap(&self, shape: Shape, picture: &mut Picture) -> ([u32; 64 * 64], i32, i32) {
        use client::Pointer::{Arrow, Hand};
        if matches!(shape, Shape::Image(_)) {
            let mut copy = [0; SIDE * SIDE];
            copy.copy_from_slice(&pixels(&mut picture.pixels)[..SIDE * SIDE]);
            return (copy, picture.hot.0, picture.hot.1);
        }
        let (at_x, at_y) = match shape {
            Shape::Program(Arrow) => (2, 1),
            Shape::Program(Hand) => (10, 2),
            _ => (12, 12),
        };
        // Place the icon at (2, 2) inside the 64×64 buffer so all cursor sizes (32/44/56) fit
        // without clipping on any side, and return the exact hotspot offset.
        let hot_x = (self.size * at_x / 24 + 2).clamp(0, 63);
        let hot_y = (self.size * at_y / 24 + 2).clamp(0, 63);
        let mut blk = [0x0000_0000u32; 64 * 64];
        let mut wht = [0x00FF_FFFFu32; 64 * 64];
        {
            let mut c = Canvas::new(&mut blk, 64);
            self.draw(&mut c, hot_x, hot_y, shape, picture);
        }
        {
            let mut c = Canvas::new(&mut wht, 64);
            self.draw(&mut c, hot_x, hot_y, shape, picture);
        }
        let mut out = [0u32; 64 * 64];
        for i in 0..(64 * 64) {
            let b = blk[i];
            let w = wht[i];
            let dr = ((w >> 16) & 0xFF).saturating_sub((b >> 16) & 0xFF);
            let dg = ((w >> 8) & 0xFF).saturating_sub((b >> 8) & 0xFF);
            let db = (w & 0xFF).saturating_sub(b & 0xFF);
            let alpha = 255u32.saturating_sub((dr + dg + db + 1) / 3);
            out[i] = if alpha == 0 {
                0
            } else {
                (alpha << 24) | (b & 0x00FF_FFFF)
            };
        }
        (out, hot_x, hot_y)
    }

    pub fn draw(&self, canvas: &mut Canvas, x: i32, y: i32, shape: Shape, picture: &mut Picture) {
        use client::Pointer::{Arrow, Hand, Text};
        let size = self.size;
        // The point of the icon that is at the position, on a grid of 24 x 24.
        let (icon, at_x, at_y) = match shape {
            Shape::Program(Arrow) => (&icons::POINTER, 2, 1),
            Shape::Program(Hand) => (&icons::HAND, 10, 2),
            Shape::Program(Text) => (&icons::BEAM, 12, 12),
            Shape::Image(_) => return picture.draw(canvas, x, y),
            Shape::Hidden => return,
            Shape::Move => (&icons::MOVING, 12, 12),
            Shape::Edge(edge) => {
                let icon = match (edge.x, edge.y) {
                    (0, _) => &icons::DOWN,
                    (_, 0) => &icons::ACROSS,
                    (1, _) => &icons::FALLING,
                    _ => &icons::RISING,
                };
                (icon, 12, 12)
            }
        };
        let (x, y) = (x - size * at_x / 24, y - size * at_y / 24);
        // Thin lines need less of it to stay sharp.
        let strength = if core::ptr::eq(icon, &icons::BEAM) {
            80
        } else {
            130
        };
        canvas.icon_shadow(icon, x, y, size, strength);
        if let Some(tint) = self.glass {
            canvas.glass_icon(icon, x, y, size, tint);
        } else {
            canvas.colored_icon(icon, x, y, size, self.colors);
        }
    }
}
