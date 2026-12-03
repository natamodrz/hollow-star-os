//! Top bar, dock, Start, help and pointer.

use core::fmt::Write;

use libdelta::delta_abi::ClockPacket;
use libdelta_ui::i18n::tr;
use libdelta_ui::icons::{self, Icon};
use libdelta_ui::{
    ACCENT, ACCENT_AMBER, BG, BORDER, CYAN, Canvas, MUTED, PANEL, PANEL_ALT, Rect, TEXT, Text, font,
};

use crate::window::Edge;

pub const TOPBAR_HEIGHT: i32 = 30;
const LOGO_WIDTH: i32 = 46;
const HELP_WIDTH: i32 = 40;

/// Height of the dock with the space around it.
pub const DOCK_SPACE: i32 = 62;
const DOCK_HEIGHT: i32 = 52;
const DOCK_ICON: i32 = 34;
const DOCK_STEP: i32 = DOCK_ICON + 10;
const DOCK_EDGE: i32 = 12;
const DIVIDER: i32 = 14;

const TILE_WIDTH: i32 = 88;
const TILE_HEIGHT: i32 = 94;
const START_HEADER: i32 = 48;
const START_FOOTER: i32 = 36;
const START_EDGE: i32 = 16;
const START_COLUMNS: usize = 5;

pub struct App {
    pub name: &'static str,
    polish: &'static str,
    pub icon: &'static Icon,
}

/// Programs in the dock and in Start.
pub const APPS: [App; 5] = [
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
];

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

pub fn system_menu() -> [&'static str; 4] {
    tr(
        ["About this computer", "Settings", "Help", "Restart"],
        [
            "O tym komputerze",
            "Ustawienia",
            "Pomoc",
            "Uruchom ponownie",
        ],
    )
}

const HELP: [(&str, &str); 12] = [
    ("Windows key", "Open Start"),
    ("F2", "Open the ★ menu"),
    ("Alt + Tab", "Next window"),
    ("Alt + F4, Ctrl + Q", "Close the window"),
    ("Arrows, Enter", "Choose and open"),
    ("Tab", "Menu of the chosen file"),
    ("Esc", "Close a menu"),
    ("Right Alt + letter", "Type a Polish letter"),
    ("Right click", "Menu of a file or the desktop"),
    ("Mouse", "Drag windows, their edges, and files"),
    ("Double-click on a title", "Fill the screen"),
    ("Ctrl + C, X, V, A", "Copy, cut, paste, select all"),
];
const HELP_POLISH: [(&str, &str); 12] = [
    ("Klawisz Windows", "Otwórz Start"),
    ("F2", "Otwórz menu ★"),
    ("Alt + Tab", "Następne okno"),
    ("Alt + F4, Ctrl + Q", "Zamknij okno"),
    ("Strzałki, Enter", "Wybierz i otwórz"),
    ("Tab", "Menu wybranego pliku"),
    ("Esc", "Zamknij menu"),
    ("Prawy Alt + litera", "Wpisz polską literę"),
    ("Prawy przycisk", "Menu pliku lub pulpitu"),
    ("Mysz", "Przeciągaj okna, ich krawędzie i pliki"),
    ("Dwa kliknięcia tytułu", "Okno na cały ekran"),
    ("Ctrl + C, X, V, A", "Kopiuj, wytnij, wklej, zaznacz"),
];

pub fn topbar_area(screen: Rect) -> Rect {
    Rect::new(0, 0, screen.w, TOPBAR_HEIGHT)
}

pub fn logo_area() -> Rect {
    Rect::new(0, 0, LOGO_WIDTH, TOPBAR_HEIGHT)
}

pub fn help_button(screen: Rect) -> Rect {
    let x = screen.w - HELP_WIDTH;
    Rect::new(x, 0, HELP_WIDTH, TOPBAR_HEIGHT)
}

pub fn topbar(canvas: &mut Canvas, screen: Rect, title: &str, time: Option<ClockPacket>) {
    let bar = topbar_area(screen);
    canvas.tint(bar, PANEL, 232);
    canvas.fill(Rect::new(0, bar.h - 1, bar.w, 1), BORDER);
    canvas.text_centered(&font::TITLE, logo_area(), "★", ACCENT);
    let mut x = LOGO_WIDTH;
    if !title.is_empty() {
        x = canvas.text(&font::BOLD, x, 10, title, TEXT) + 14;
    }
    canvas.text(&font::TEXT, x, 10, "[F2]", MUTED);
    let help = help_button(screen);
    canvas.text_centered(&font::TEXT, help, "F1", MUTED);
    if let Some(time) = time {
        let mut text = Text::<24>::default();
        let (day, month) = (time.day, time.month);
        let _ = write!(
            text,
            "{:02}:{:02}   {day:02}.{month:02}",
            time.hour, time.minute
        );
        canvas.text(
            &font::BOLD,
            help.x - font::BOLD.width(&text) - 10,
            10,
            &text,
            TEXT,
        );
    }
}

/// `others` is the number of open windows whose program has no place of its own in the dock.
pub fn dock_area(screen: Rect, others: usize) -> Rect {
    let last = dock_slot(screen, APPS.len() + others);
    let y = screen.h - DOCK_HEIGHT - 6;
    Rect::new(6, y, last.x + last.w + DOCK_EDGE - 6, DOCK_HEIGHT)
}

/// Slot 0 opens Start. Programs follow, and then other open windows.
pub fn dock_slot(screen: Rect, slot: usize) -> Rect {
    let gap = if slot > 0 { DIVIDER } else { 0 };
    let x = 6 + DOCK_EDGE + slot as i32 * DOCK_STEP + gap;
    let y = screen.h - 6 - DOCK_HEIGHT + (DOCK_HEIGHT - DOCK_ICON) / 2;
    Rect::new(x, y, DOCK_ICON, DOCK_ICON)
}

/// `hovered` is the slot under the pointer.
pub fn dock(canvas: &mut Canvas, screen: Rect, others: usize, start: bool, hovered: Option<usize>) {
    let area = dock_area(screen, others);
    panel(canvas, area);
    let divider = dock_slot(screen, 1).x - DIVIDER / 2 - 5;
    canvas.fill(Rect::new(divider, area.y + 12, 1, area.h - 24), BORDER);
    for slot in 0..=APPS.len() + others {
        let place = dock_slot(screen, slot);
        if hovered == Some(slot) {
            canvas.rounded(place.grow(4), 9, TEXT, 30);
        }
        let icon = match slot {
            0 => &icons::START,
            slot => APPS.get(slot - 1).map_or(&icons::APP, |app| app.icon),
        };
        canvas.icon(icon, place.x, place.y, DOCK_ICON);
    }
    if start {
        let place = dock_slot(screen, 0);
        let line = Rect::new(place.x + 6, place.y + DOCK_ICON + 4, DOCK_ICON - 12, 3);
        canvas.rounded(line, 1, ACCENT, 255);
    }
}

/// Dot below a program that is open.
pub fn dock_dot(canvas: &mut Canvas, screen: Rect, slot: usize) {
    let place = dock_slot(screen, slot);
    let dot = Rect::new(place.x + DOCK_ICON / 2 - 2, place.y + DOCK_ICON + 3, 4, 4);
    canvas.rounded(dot, 2, TEXT, 255);
}

/// Name above a dock slot.
pub fn dock_label_area(screen: Rect, slot: usize, name: &str) -> Rect {
    let place = dock_slot(screen, slot);
    let y = screen.h - DOCK_HEIGHT - 6 - 28;
    Rect::new(place.x - 8, y, font::TEXT.width(name) + 20, 24)
}

pub fn dock_label(canvas: &mut Canvas, screen: Rect, slot: usize, name: &str) {
    let area = dock_label_area(screen, slot, name);
    canvas.rounded(area, 6, PANEL, 255);
    canvas.outline(area, 6, ACCENT);
    canvas.text_centered(&font::TEXT, area, name, ACCENT_AMBER);
}

pub fn start_area(screen: Rect) -> Rect {
    let columns = APPS.len().min(START_COLUMNS) as i32;
    let rows = APPS.len().div_ceil(START_COLUMNS) as i32;
    let w = columns * TILE_WIDTH + 2 * START_EDGE - 8;
    let h = START_HEADER + rows * TILE_HEIGHT + START_FOOTER;
    Rect::new((screen.w - w) / 2, (screen.h - h) / 2, w, h)
}

pub fn start_tile(screen: Rect, index: usize) -> Rect {
    let area = start_area(screen);
    let (column, row) = (index % START_COLUMNS, index / START_COLUMNS);
    let x = area.x + START_EDGE + column as i32 * TILE_WIDTH;
    let y = area.y + START_HEADER + row as i32 * TILE_HEIGHT;
    Rect::new(x, y, TILE_WIDTH - 8, TILE_HEIGHT - 8)
}

pub fn start(canvas: &mut Canvas, screen: Rect, selected: usize) {
    let area = start_area(screen);
    panel(canvas, area);
    canvas.text(&font::TITLE, area.x + 16, area.y + 14, "★", ACCENT);
    let x = area.x + 44;
    canvas.text(
        &font::BOLD,
        x,
        area.y + 17,
        tr("Start - Applications", "Start - Programy"),
        ACCENT_AMBER,
    );
    canvas.fill(Rect::new(area.x + 16, area.y + 38, area.w - 32, 1), BORDER);
    for (i, app) in APPS.iter().enumerate() {
        let tile = start_tile(screen, i);
        let chosen = i == selected;
        canvas.rounded(tile, 8, if chosen { PANEL_ALT } else { BG }, 220);
        canvas.outline(tile, 8, if chosen { ACCENT } else { BORDER });
        canvas.icon(app.icon, tile.x + (tile.w - 48) / 2, tile.y + 9, 48);
        let label = Rect::new(tile.x, tile.y + 62, tile.w, 18);
        canvas.text_centered(&font::TEXT, label, app.label(), TEXT);
    }
    let footer = Rect::new(
        area.x,
        area.y + area.h - START_FOOTER,
        area.w,
        START_FOOTER - 6,
    );
    let hint = tr(
        "[Arrows] Choose    [Enter] Open    [Esc] Close",
        "[Strzałki] Wybierz    [Enter] Otwórz    [Esc] Zamknij",
    );
    canvas.text_centered(&font::TEXT, footer, hint, CYAN);
}

pub fn help_area(screen: Rect) -> Rect {
    let (width, height) = (470, 62 + HELP.len() as i32 * 26);
    let (x, y) = ((screen.w - width) / 2, (screen.h - height) / 2);
    Rect::new(x, y, width, height)
}

pub fn help(canvas: &mut Canvas, screen: Rect) {
    let area = help_area(screen);
    panel(canvas, area);
    canvas.text(
        &font::TITLE,
        area.x + 20,
        area.y + 18,
        tr("Help", "Pomoc"),
        TEXT,
    );
    for (i, (key, action)) in tr(HELP, HELP_POLISH).into_iter().enumerate() {
        let y = area.y + 56 + i as i32 * 26;
        canvas.text(&font::BOLD, area.x + 20, y, key, ACCENT_AMBER);
        canvas.text(&font::TEXT, area.x + 180, y, action, TEXT);
    }
}

pub fn restarting(canvas: &mut Canvas, screen: Rect) {
    canvas.tint(screen, 0, 150);
    let text = tr("Restarting…", "Uruchamianie ponownie…");
    canvas.text_centered(&font::TITLE, screen, text, TEXT);
}

fn panel(canvas: &mut Canvas, area: Rect) {
    canvas.rounded(area, 12, PANEL, 236);
    canvas.outline(area, 12, ACCENT);
}

/// Place of the icon of a file that is being dragged.
pub fn dragged_area(x: i32, y: i32) -> Rect {
    Rect::new(x - 24, y - 24, 48, 48)
}

pub fn dragged(canvas: &mut Canvas, icon: &Icon, x: i32, y: i32) {
    let area = dragged_area(x, y);
    canvas.faded_icon(icon, area.x, area.y, area.w, 190);
}

pub fn pointer_area(x: i32, y: i32) -> Rect {
    Rect::new(x - 12, y - 12, 34, 35)
}

/// `edge` is the one that can be moved here.
pub fn pointer(canvas: &mut Canvas, x: i32, y: i32, edge: Option<Edge>) {
    let Some(edge) = edge else {
        return canvas.icon(&icons::POINTER, x - 2, y - 1, 24);
    };
    let arrows = match (edge.x, edge.y) {
        (0, _) => &icons::DOWN,
        (_, 0) => &icons::ACROSS,
        (1, _) => &icons::FALLING,
        _ => &icons::RISING,
    };
    canvas.icon(arrows, x - 12, y - 12, 24);
}
