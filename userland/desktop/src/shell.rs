//! Top bar, dock, Start, help and pointer.

use core::fmt::Write;

use libdelta::delta_abi::ClockPacket;
use libdelta_ui::icons::{self, Icon};
use libdelta_ui::{
    ACCENT, ACCENT_AMBER, BG, BORDER, CYAN, Canvas, MUTED, PANEL, PANEL_ALT, Rect, TEXT, Text, font,
};

pub const TOPBAR_HEIGHT: i32 = 30;
const LOGO_WIDTH: i32 = 46;
const HELP_WIDTH: i32 = 40;

/// Height of the dock with the space around it.
pub const DOCK_SPACE: i32 = 62;
const DOCK_HEIGHT: i32 = 52;
const DOCK_ICON: i32 = 34;
const DOCK_STEP: i32 = DOCK_ICON + 10;
const DOCK_EDGE: i32 = 12;
/// Room at the right edge for the Trash.
const DOCK_RIGHT: i32 = 112;
const DIVIDER: i32 = 14;
const MAX_TASK_WIDTH: i32 = 150;

const TILE_WIDTH: i32 = 88;
const TILE_HEIGHT: i32 = 94;
const START_HEADER: i32 = 48;
const START_FOOTER: i32 = 36;
const START_EDGE: i32 = 16;
const START_COLUMNS: usize = 5;

pub struct App {
    pub name: &'static str,
    pub icon: &'static Icon,
}

/// Programs in the dock and in Start.
pub const APPS: [App; 4] = [
    App {
        name: "Terminal",
        icon: &icons::TERMINAL,
    },
    App {
        name: "Notes",
        icon: &icons::NOTES,
    },
    App {
        name: "Files",
        icon: &icons::FILES,
    },
    App {
        name: "System",
        icon: &icons::SYSTEM,
    },
];
/// Start has one more tile, which restarts the computer.
pub const TILES: usize = APPS.len() + 1;
pub const SYSTEM_MENU: [&str; 3] = ["About this computer", "Help", "Restart"];

const HELP: [(&str, &str); 9] = [
    ("Windows key", "Open Start"),
    ("F2", "Open the ★ menu"),
    ("Alt + Tab", "Next window"),
    ("Alt + F4, Ctrl + Q", "Close the window"),
    ("Arrows, Enter", "Choose and open"),
    ("Tab", "Menu of the chosen file"),
    ("Esc", "Close a menu"),
    ("Right click", "Menu of a file or the desktop"),
    ("Mouse", "Drag windows, and files to the Trash"),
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
    let x = canvas.text(&font::BOLD, LOGO_WIDTH, 10, title, TEXT);
    canvas.text(&font::TEXT, x + 14, 10, "[F2]", MUTED);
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

/// Right edge of the last program in the dock.
const APPS_END: i32 = 6 + DOCK_EDGE + DOCK_STEP * APPS.len() as i32 + DIVIDER + DOCK_ICON;
/// Left edge of the window buttons.
const TASKS_START: i32 = APPS_END + DIVIDER + 6;

fn task_width(screen: Rect, count: usize) -> i32 {
    let room = screen.w - DOCK_RIGHT - TASKS_START;
    (room / count.max(1) as i32).min(MAX_TASK_WIDTH)
}

pub fn dock_area(screen: Rect, tasks: usize) -> Rect {
    let end = match tasks {
        0 => APPS_END + DOCK_EDGE,
        _ => TASKS_START + task_width(screen, tasks) * tasks as i32 + 4,
    };
    let y = screen.h - DOCK_HEIGHT - 6;
    Rect::new(6, y, end - 6, DOCK_HEIGHT)
}

/// Slot 0 opens Start, the others are programs.
pub fn dock_slot(screen: Rect, slot: usize) -> Rect {
    let gap = if slot > 0 { DIVIDER } else { 0 };
    let x = 6 + DOCK_EDGE + slot as i32 * DOCK_STEP + gap;
    let y = screen.h - 6 - DOCK_HEIGHT + (DOCK_HEIGHT - DOCK_ICON) / 2;
    Rect::new(x, y, DOCK_ICON, DOCK_ICON)
}

/// Button of window `index` of `count`.
pub fn task_button(screen: Rect, index: usize, count: usize) -> Rect {
    let width = task_width(screen, count);
    let x = TASKS_START + index as i32 * width;
    Rect::new(x, screen.h - DOCK_HEIGHT + 1, width - 6, DOCK_HEIGHT - 14)
}

/// `hovered` is the slot under the pointer.
pub fn dock(canvas: &mut Canvas, screen: Rect, tasks: usize, start: bool, hovered: Option<usize>) {
    let area = dock_area(screen, tasks);
    panel(canvas, area);
    let mut divider = |x| canvas.fill(Rect::new(x, area.y + 12, 1, area.h - 24), BORDER);
    divider(dock_slot(screen, 1).x - DIVIDER / 2 - 5);
    if tasks > 0 {
        divider(APPS_END + 10);
    }
    for slot in 0..=APPS.len() {
        let place = dock_slot(screen, slot);
        if hovered == Some(slot) {
            canvas.rounded(place.grow(4), 9, TEXT, 30);
        }
        let icon = match slot {
            0 => &icons::START,
            slot => APPS[slot - 1].icon,
        };
        canvas.icon(icon, place.x, place.y, DOCK_ICON);
    }
    if start {
        let place = dock_slot(screen, 0);
        let line = Rect::new(place.x + 6, place.y + DOCK_ICON + 4, DOCK_ICON - 12, 3);
        canvas.rounded(line, 1, ACCENT, 255);
    }
}

/// Name of the program in a dock slot, above it.
pub fn dock_label_area(screen: Rect, slot: usize) -> Rect {
    let name = slot_name(slot);
    let place = dock_slot(screen, slot);
    let y = screen.h - DOCK_HEIGHT - 6 - 28;
    Rect::new(place.x - 8, y, font::TEXT.width(name) + 20, 24)
}

fn slot_name(slot: usize) -> &'static str {
    match slot {
        0 => "Start",
        slot => APPS[slot - 1].name,
    }
}

pub fn dock_label(canvas: &mut Canvas, screen: Rect, slot: usize) {
    let area = dock_label_area(screen, slot);
    canvas.rounded(area, 6, PANEL, 255);
    canvas.outline(area, 6, ACCENT);
    canvas.text_centered(&font::TEXT, area, slot_name(slot), ACCENT_AMBER);
}

pub fn task(canvas: &mut Canvas, area: Rect, icon: &Icon, title: &str, focused: bool, small: bool) {
    canvas.rounded(area, 8, PANEL_ALT, if focused { 255 } else { 120 });
    if focused {
        let line = Rect::new(area.x + 10, area.y + area.h - 3, area.w - 20, 3);
        canvas.rounded(line, 1, ACCENT, 255);
    }
    let y = area.y + (area.h - 20) / 2;
    canvas.faded_icon(icon, area.x + 8, y, 20, if small { 130 } else { 255 });
    let clip = canvas.clip();
    canvas.set_clip(clip.intersect(Rect::new(area.x + 34, area.y, area.w - 40, area.h)));
    let color = if small { MUTED } else { TEXT };
    canvas.text(&font::TEXT, area.x + 34, y + 5, title, color);
    canvas.set_clip(clip);
}

pub fn start_area(screen: Rect) -> Rect {
    let columns = TILES.min(START_COLUMNS) as i32;
    let rows = TILES.div_ceil(START_COLUMNS) as i32;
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
        "Start - Applications",
        ACCENT_AMBER,
    );
    canvas.fill(Rect::new(area.x + 16, area.y + 38, area.w - 32, 1), BORDER);
    for i in 0..TILES {
        let tile = start_tile(screen, i);
        let (icon, name) = match APPS.get(i) {
            Some(app) => (app.icon, app.name),
            None => (&icons::RESTART, "Restart"),
        };
        let chosen = i == selected;
        canvas.rounded(tile, 8, if chosen { PANEL_ALT } else { BG }, 220);
        canvas.outline(tile, 8, if chosen { ACCENT } else { BORDER });
        canvas.icon(icon, tile.x + (tile.w - 48) / 2, tile.y + 9, 48);
        let label = Rect::new(tile.x, tile.y + 62, tile.w, 18);
        canvas.text_centered(&font::TEXT, label, name, TEXT);
    }
    let footer = Rect::new(
        area.x,
        area.y + area.h - START_FOOTER,
        area.w,
        START_FOOTER - 6,
    );
    let hint = "[Arrows] Choose    [Enter] Open    [Esc] Close";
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
    canvas.text(&font::TITLE, area.x + 20, area.y + 18, "Help", TEXT);
    for (i, (key, action)) in HELP.into_iter().enumerate() {
        let y = area.y + 56 + i as i32 * 26;
        canvas.text(&font::BOLD, area.x + 20, y, key, ACCENT_AMBER);
        canvas.text(&font::TEXT, area.x + 180, y, action, TEXT);
    }
}

fn panel(canvas: &mut Canvas, area: Rect) {
    canvas.rounded(area, 12, PANEL, 236);
    canvas.outline(area, 12, ACCENT);
}

pub fn pointer_area(x: i32, y: i32) -> Rect {
    Rect::new(x - 2, y - 1, 24, 24)
}

pub fn pointer(canvas: &mut Canvas, x: i32, y: i32) {
    let area = pointer_area(x, y);
    canvas.icon(&icons::POINTER, area.x, area.y, area.w);
}
