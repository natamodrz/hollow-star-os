//! Wallpaper, taskbar, Start menu, help and pointer.

use libdelta_ui::{
    ACCENT, ACCENT_AMBER, BORDER, Canvas, MUTED, PANEL, PANEL_ALT, Rect, TEXT, font, lerp_color,
};

pub const TASKBAR_HEIGHT: i32 = 40;
const START_WIDTH: i32 = 92;
const HELP_WIDTH: i32 = 76;
const MAX_TASK_WIDTH: i32 = 170;

const MENU_WIDTH: i32 = 300;
const MENU_HEADER: i32 = 58;
const MENU_ROW: i32 = 48;

const WALLPAPER_TOP: u32 = 0x0025_3150;
const WALLPAPER_BOTTOM: u32 = 0x0010_1521;

pub struct Entry {
    pub icon: &'static str,
    pub name: &'static str,
    pub description: &'static str,
}

pub const HELP: [(&str, &str); 7] = [
    ("Windows key", "Open Start"),
    ("Alt + Tab", "Next window"),
    ("Alt + F4, Ctrl + Q", "Close the window"),
    ("↑ ↓ Enter", "Choose in a menu"),
    ("Esc", "Close a menu"),
    ("F1", "This help"),
    ("Mouse", "Drag a title bar to move a window"),
];

pub fn wallpaper(canvas: &mut Canvas, screen: Rect, hint: &str) {
    let clip = canvas.clip();
    for y in clip.y..clip.y + clip.h {
        let shade = (y * 255 / screen.h.max(1)) as u8;
        let color = lerp_color(WALLPAPER_TOP, WALLPAPER_BOTTOM, shade);
        canvas.fill(Rect::new(clip.x, y, clip.w, 1), color);
    }
    let emblem = Rect::new(0, screen.h / 2 - 130, screen.w, 120);
    let faint = |color| lerp_color(WALLPAPER_BOTTOM, color, 130);
    canvas.text_centered(&font::EMBLEM, emblem, "★", faint(ACCENT));
    let title = Rect::new(0, emblem.y + 140, screen.w, 20);
    canvas.text_centered(&font::TITLE, title, "Hollow Star OS", faint(TEXT));
    let hint_area = Rect::new(0, title.y + 34, screen.w, 12);
    canvas.text_centered(&font::TEXT, hint_area, hint, faint(MUTED));
}

pub fn taskbar_area(screen: Rect) -> Rect {
    Rect::new(0, screen.h - TASKBAR_HEIGHT, screen.w, TASKBAR_HEIGHT)
}

pub fn start_button(screen: Rect) -> Rect {
    Rect::new(
        6,
        screen.h - TASKBAR_HEIGHT + 5,
        START_WIDTH,
        TASKBAR_HEIGHT - 10,
    )
}

pub fn help_button(screen: Rect) -> Rect {
    let x = screen.w - HELP_WIDTH - 6;
    Rect::new(
        x,
        screen.h - TASKBAR_HEIGHT + 5,
        HELP_WIDTH,
        TASKBAR_HEIGHT - 10,
    )
}

/// Button of window `index` of `count` in the taskbar.
pub fn task_button(screen: Rect, index: usize, count: usize) -> Rect {
    let left = START_WIDTH + 14;
    let room = screen.w - left - HELP_WIDTH - 12;
    let width = (room / count.max(1) as i32).min(MAX_TASK_WIDTH);
    let x = left + index as i32 * width;
    Rect::new(
        x,
        screen.h - TASKBAR_HEIGHT + 5,
        width - 6,
        TASKBAR_HEIGHT - 10,
    )
}

pub fn taskbar(canvas: &mut Canvas, screen: Rect, menu_open: bool) {
    let bar = taskbar_area(screen);
    canvas.tint(bar, PANEL, 235);
    canvas.fill(Rect::new(0, bar.y, bar.w, 1), BORDER);
    let start = start_button(screen);
    let (fill, text) = if menu_open {
        (ACCENT, PANEL)
    } else {
        (PANEL_ALT, TEXT)
    };
    canvas.rounded(start, 6, fill, 255);
    let icon = if menu_open { PANEL } else { ACCENT };
    let y = start.y + (start.h - font::TITLE.capitals) / 2;
    canvas.text(&font::TITLE, start.x + 10, y, "★", icon);
    canvas.text(&font::BOLD, start.x + 38, start.y + 10, "Start", text);
    canvas.text_centered(&font::TEXT, help_button(screen), "F1  Help", MUTED);
}

pub fn task(canvas: &mut Canvas, area: Rect, title: &str, focused: bool, minimized: bool) {
    canvas.rounded(area, 6, PANEL_ALT, if focused { 255 } else { 110 });
    if focused {
        canvas.fill(
            Rect::new(area.x + 8, area.y + area.h - 2, area.w - 16, 2),
            ACCENT,
        );
    }
    let clip = canvas.clip();
    canvas.set_clip(clip.intersect(Rect::new(area.x + 10, area.y, area.w - 18, area.h)));
    let color = if minimized { MUTED } else { TEXT };
    canvas.text(&font::TEXT, area.x + 10, area.y + 10, title, color);
    canvas.set_clip(clip);
}

pub fn menu_area(screen: Rect, entries: usize) -> Rect {
    let height = MENU_HEADER + entries as i32 * MENU_ROW + 8;
    Rect::new(
        6,
        screen.h - TASKBAR_HEIGHT - height - 6,
        MENU_WIDTH,
        height,
    )
}

pub fn menu_row(menu: Rect, index: usize) -> Rect {
    let y = menu.y + MENU_HEADER + index as i32 * MENU_ROW;
    Rect::new(menu.x + 8, y, menu.w - 16, MENU_ROW - 4)
}

pub fn menu(canvas: &mut Canvas, screen: Rect, entries: &[Entry], selected: usize) {
    let area = menu_area(screen, entries.len());
    panel(canvas, area);
    canvas.text(&font::TITLE, area.x + 18, area.y + 18, "★", ACCENT);
    canvas.text(
        &font::TITLE,
        area.x + 48,
        area.y + 18,
        "Hollow Star OS",
        TEXT,
    );
    for (i, entry) in entries.iter().enumerate() {
        let row = menu_row(area, i);
        if i == selected {
            canvas.rounded(row, 6, PANEL_ALT, 255);
            canvas.rounded(Rect::new(row.x, row.y + 10, 3, row.h - 20), 1, ACCENT, 255);
        }
        let icon_y = row.y + (row.h - font::TITLE.capitals) / 2;
        canvas.text(&font::TITLE, row.x + 13, icon_y, entry.icon, ACCENT_AMBER);
        canvas.text(&font::BOLD, row.x + 46, row.y + 9, entry.name, TEXT);
        canvas.text(
            &font::TEXT,
            row.x + 46,
            row.y + 26,
            entry.description,
            MUTED,
        );
    }
}

pub fn help_area(screen: Rect) -> Rect {
    let (width, height) = (430, 62 + HELP.len() as i32 * 26);
    Rect::new(
        (screen.w - width) / 2,
        (screen.h - height) / 2,
        width,
        height,
    )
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
    canvas.rounded(area, 8, BORDER, 255);
    canvas.rounded(area.grow(-1), 7, PANEL, 255);
}

/// `#` is the outline and `o` the body.
const POINTER: [&[u8]; 17] = [
    b"#",
    b"##",
    b"#o#",
    b"#oo#",
    b"#ooo#",
    b"#oooo#",
    b"#ooooo#",
    b"#oooooo#",
    b"#ooooooo#",
    b"#oooooooo#",
    b"#ooooo#####",
    b"#oo#oo#",
    b"#o# #oo#",
    b"##  #oo#",
    b"#    #oo#",
    b"     #oo#",
    b"      ##",
];

pub fn pointer_area(x: i32, y: i32) -> Rect {
    Rect::new(x, y, 11, POINTER.len() as i32)
}

pub fn pointer(canvas: &mut Canvas, x: i32, y: i32) {
    for (row, pixels) in POINTER.into_iter().enumerate() {
        for (column, pixel) in pixels.iter().enumerate() {
            let color = match pixel {
                b'#' => 0x0010_1521,
                b'o' => lerp_color(0x00FF_FFFF, ACCENT, (row * 12) as u8),
                _ => continue,
            };
            canvas.fill(Rect::new(x + column as i32, y + row as i32, 1, 1), color);
        }
    }
}
