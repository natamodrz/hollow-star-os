//! What the window shows and what can be clicked in it.

use core::fmt::Write;

use libdelta_ui::i18n::tr;
use libdelta_ui::{
    ACCENT, ACCENT_AMBER, Align, BG, BORDER, Canvas, MUTED, OK_GREEN, PANEL, PANEL_ALT, Rect, TEXT,
    Text, WARN_RED, font, icons,
};
use linux_manager::Step;
use linux_manager::options::{self, CHOICES};
use linux_manager::systems::State;

use crate::{Action, PAGES, Page, Tool, Typing};

pub const WIDTH: i32 = 660;
/// Small netbooks have 1024x600.
pub const HEIGHT: i32 = 460;
const MARGIN: i32 = 20;
const INNER: i32 = WIDTH - 2 * MARGIN;
/// Where the pages begin.
const TOP: i32 = 122;
/// The line with the message and the main button.
const BOTTOM: i32 = HEIGHT - 48;
/// Two columns: what to install and where.
const HALF: i32 = (INNER - 20) / 2;
const RIGHT: i32 = MARGIN + HALF + 20;
const ROW: i32 = 30;

fn switch_area() -> Rect {
    Rect::new(WIDTH - MARGIN - 52, 22, 52, 28)
}

fn tab(index: usize) -> Rect {
    Rect::new(MARGIN + index as i32 * 150, 74, 142, 32)
}

fn system_row(index: usize) -> Rect {
    Rect::new(MARGIN, TOP + index as i32 * 40, INNER, 36)
}

/// The buttons below the systems.
fn button(index: usize) -> Rect {
    Rect::new(MARGIN + index as i32 * 157, BOTTOM - 48, 149, 36)
}

fn column_row(x: i32, index: usize) -> Rect {
    Rect::new(x, TOP + 24 + index as i32 * ROW, HALF, ROW - 3)
}

fn main_button() -> Rect {
    Rect::new(WIDTH - MARGIN - 170, BOTTOM, 170, 36)
}

fn choice_button(choice: usize, second: bool) -> Rect {
    let x = WIDTH - MARGIN - if second { 146 } else { 298 };
    Rect::new(x, TOP + choice as i32 * 58 + 4, 146, 34)
}

fn addition(index: usize) -> Rect {
    Rect::new(MARGIN + index as i32 * 262, TOP + 246, 252, 36)
}

pub fn stops(x: i32, y: i32) -> bool {
    main_button().contains(x, y)
}

/// All that can be clicked, and whether it does something now.
fn actions(tool: &Tool, visit: &mut dyn FnMut(Rect, Action, bool)) {
    visit(switch_area(), Action::Switch, tool.admin);
    for (i, page) in PAGES.iter().enumerate() {
        visit(tab(i), Action::Open(*page), true);
    }
    let ready = tool.on && tool.used().is_some();
    match tool.page {
        Page::Systems => {
            for i in 0..tool.system_count {
                visit(system_row(i), Action::Select(i), true);
            }
            let system = tool.system();
            let usable = system.is_some_and(|s| s.state == State::Ready) && tool.selected > 0;
            visit(button(0), Action::Use, usable && tool.admin);
            visit(button(1), Action::Terminal, ready);
            visit(button(2), Action::Update, ready && tool.admin);
            visit(button(3), Action::Remove, system.is_some() && tool.admin);
        }
        Page::Install => {
            for i in 0..tool.typed_source() {
                visit(column_row(MARGIN, i), Action::Source(i), true);
            }
            let field = column_row(MARGIN, tool.typed_source());
            visit(field, Action::TypeSource, true);
            for i in 0..tool.place_count {
                visit(column_row(RIGHT, i), Action::Place(i), true);
            }
            let field = column_row(RIGHT, tool.place_count);
            visit(field, Action::TypePlace, true);
            visit(main_button(), Action::Install, tool.admin);
        }
        Page::Options => {
            for choice in 0..CHOICES.len() {
                for second in [false, true] {
                    let area = choice_button(choice, second);
                    visit(area, Action::Choose(choice, second), tool.admin);
                }
            }
            visit(addition(0), Action::Mesa, ready && tool.admin);
            visit(addition(1), Action::Full, ready && tool.admin);
        }
    }
}

pub fn action_at(tool: &Tool, x: i32, y: i32) -> Option<Action> {
    let mut found = None;
    actions(tool, &mut |area, action, active| {
        if active && area.contains(x, y) {
            found = Some(action);
        }
    });
    found
}

pub fn window(canvas: &mut Canvas, tool: &Tool) {
    canvas.fill(canvas.clip(), BG);
    canvas.scaled_icon(&icons::LINUX, Rect::new(MARGIN, 10, 54, 54));
    let x = MARGIN + 70;
    let title = tr("Programs made for Linux", "Programy z Linuksa");
    canvas.text(&font::TITLE, x, 14, title, TEXT);
    let line = match (tool.on, tool.used().is_some()) {
        (false, _) => tr(
            "Turned off: the kernel does not run them.",
            "Wyłączone: jądro ich nie uruchamia.",
        ),
        (true, false) => tr(
            "Turned on. Most programs need a system: install one.",
            "Włączone. Większość programów wymaga systemu: zainstaluj go.",
        ),
        (true, true) => tr(
            "Turned on. They are in Start, in the folder Linux.",
            "Włączone. Są w menu Start, w folderze Linux.",
        ),
    };
    canvas.text(&font::TEXT, x, 44, line, MUTED);
    canvas.fill(Rect::new(MARGIN, 112, INNER, 1), BORDER);
    actions(tool, &mut |area, action, active| {
        draw_action(canvas, tool, area, action, active);
    });
    match tool.page {
        Page::Systems if tool.system().is_none() && tool.system_count < 2 => {
            let text = tr(
                "There is no Linux system yet. The page Install downloads one or takes an archive.",
                "Nie ma jeszcze systemu Linux. Strona Instalacja pobiera go lub bierze z archiwum.",
            );
            let area = Rect::new(MARGIN, TOP + 54, INNER, 60);
            canvas.text_wrapped(&font::TEXT, area, text, MUTED, Align::Left);
        }
        Page::Systems => {}
        Page::Install => {
            let what = tr("What to install", "Co zainstalować");
            canvas.text(&font::BOLD, MARGIN, TOP, what, ACCENT_AMBER);
            let place = tr("Where", "Gdzie");
            canvas.text(&font::BOLD, RIGHT, TOP, place, ACCENT_AMBER);
            let mut text = tr(
                "Archives may be tar, tar.gz or tar.xz with the files of a system for x86_64. You \
                 can also drop a file or a folder here.",
                "Archiwa mogą być tar, tar.gz albo tar.xz z plikami systemu dla x86_64. Plik lub \
                 folder można tu też upuścić.",
            );
            let mut color = MUTED;
            if !tool.admin {
                text = tr(
                    "Only an administrator can install a system.",
                    "Tylko administrator może zainstalować system.",
                );
                color = WARN_RED;
            }
            let area = Rect::new(MARGIN, BOTTOM - 48, INNER, 40);
            canvas.text_wrapped(&font::TEXT, area, text, color, Align::Left);
        }
        Page::Options => {
            for (i, (name, about)) in labels().into_iter().enumerate() {
                let y = TOP + i as i32 * 58;
                canvas.text(&font::BOLD, MARGIN, y + 4, name, TEXT);
                canvas.text(&font::TEXT, MARGIN, y + 24, about, MUTED);
            }
            canvas.fill(Rect::new(MARGIN, TOP + 234, INNER, 1), BORDER);
        }
    }
    if let Some((text, color)) = &tool.message {
        let button = if tool.page == Page::Install { 182 } else { 0 };
        let area = Rect::new(MARGIN, BOTTOM + 2, INNER - button, 40);
        canvas.text_wrapped(&font::TEXT, area, text, *color, Align::Left);
    }
}

/// Name and description of each of [`CHOICES`].
fn labels() -> [(&'static str, &'static str); CHOICES.len()] {
    let mut all = [("", ""); CHOICES.len()];
    all[options::GRAPHICS] = (
        tr("OpenGL and Vulkan", "OpenGL i Vulkan"),
        tr("Whose libraries draw", "Czyje biblioteki rysują"),
    );
    all[options::FILES] = (
        tr("Files", "Pliki"),
        tr("What programs can see", "Co widzą programy"),
    );
    all[options::USER] = (
        tr("User", "Użytkownik"),
        tr("It gives no more rights", "Nie daje więcej praw"),
    );
    all[options::MISSING] = (
        tr("Missing system calls", "Brakujące wywołania"),
        tr("For finding out why it fails", "By znaleźć przyczynę błędu"),
    );
    all
}

fn choice_text(choice: usize, second: bool) -> &'static str {
    match (choice, second) {
        (options::GRAPHICS, false) => tr("Automatic", "Automatycznie"),
        (options::GRAPHICS, true) => tr("System's Mesa", "Mesa systemu"),
        (options::FILES, false) => tr("All files", "Wszystkie"),
        (options::FILES, true) => tr("Own and my folder", "Własne i mój folder"),
        (options::USER, false) => tr("My account", "Moje konto"),
        (options::USER, true) => "root",
        (_, false) => tr("Say nothing", "Nie zgłaszaj"),
        (_, true) => tr("Tell in the terminal", "Pisz w terminalu"),
    }
}

fn draw_action(canvas: &mut Canvas, tool: &Tool, area: Rect, action: Action, active: bool) {
    match action {
        Action::Switch => draw_switch(canvas, area, tool.on, active),
        Action::Open(page) => {
            let name = match page {
                Page::Systems => tr("Systems", "Systemy"),
                Page::Install => tr("Install", "Instalacja"),
                Page::Options => tr("Options", "Opcje"),
            };
            let open = page == tool.page;
            draw_button(canvas, area, name, true, open);
        }
        Action::Select(index) => draw_system(canvas, tool, area, index),
        Action::Source(index) => {
            let mut note = Text::<32>::default();
            let mut name = Text::<96>::default();
            match tool.offers[..tool.offer_count].get(index) {
                Some(offer) => {
                    name.push_str(&offer.name);
                    let _ = write!(note, "{} MiB", offer.mib);
                }
                None => {
                    let used = tool.used().map_or("", |system| &*system.name);
                    let _ = write!(name, "{} {used}", tr("Copy of", "Kopia"));
                }
            }
            draw_row(canvas, area, &name, &note, tool.source == index);
        }
        Action::Place(index) => {
            let (root, free) = &tool.places[index];
            draw_row(canvas, area, root, &size(*free), tool.place == index);
        }
        Action::TypeSource => {
            let hint = tr("Address or file", "Adres albo plik");
            let typing = tool.typing == Some(Typing::Source);
            let chosen = typing || tool.source == tool.typed_source();
            tool.source_field.draw(canvas, area, chosen, hint);
        }
        Action::TypePlace => {
            let hint = tr("Another folder", "Inny folder");
            let typing = tool.typing == Some(Typing::Place);
            let chosen = typing || tool.place == tool.place_count;
            tool.place_field.draw(canvas, area, chosen, hint);
        }
        Action::Choose(choice, second) => {
            let chosen = tool.options.second[choice] == second;
            draw_button(canvas, area, choice_text(choice, second), active, chosen);
        }
        Action::Use => draw_button(canvas, area, tr("Use", "Użyj"), active, active),
        Action::Terminal => draw_button(canvas, area, "Terminal", active, false),
        Action::Update => {
            let text = tr("Update", "Aktualizuj");
            draw_button(canvas, area, text, active, false);
        }
        Action::Remove => draw_button(canvas, area, tr("Remove", "Usuń"), active, false),
        Action::Install => {
            let text = tr("Install", "Zainstaluj");
            draw_button(canvas, area, text, active, true);
        }
        Action::Mesa => {
            let text = tr("Install Mesa", "Zainstaluj Mesę");
            draw_button(canvas, area, text, active, false);
        }
        Action::Full => {
            let text = tr("Make Debian complete", "Uzupełnij Debiana");
            draw_button(canvas, area, text, active, false);
        }
    }
}

fn draw_switch(canvas: &mut Canvas, area: Rect, on: bool, active: bool) {
    let color = match (on, active) {
        (true, true) => ACCENT,
        (true, false) => BORDER,
        (false, _) => PANEL_ALT,
    };
    canvas.rounded(area, area.h / 2, color, 255);
    canvas.outline(area, area.h / 2, BORDER);
    let side = area.h - 8;
    let x = if on {
        area.x + area.w - side - 4
    } else {
        area.x + 4
    };
    let knob = Rect::new(x, area.y + 4, side, side);
    canvas.rounded(knob, side / 2, if on { BG } else { MUTED }, 255);
}

fn draw_button(canvas: &mut Canvas, area: Rect, text: &str, active: bool, main: bool) {
    let (back, color) = match (active, main) {
        (false, false) => (PANEL, MUTED),
        (false, true) => (BORDER, TEXT),
        (true, false) => (PANEL_ALT, TEXT),
        (true, true) => (ACCENT, BG),
    };
    canvas.rounded(area, 8, back, 255);
    if !main {
        canvas.outline(area, 8, BORDER);
    }
    canvas.text_centered(&font::BOLD, area, text, color);
}

/// Something to choose from, with a note at its end.
fn draw_row(canvas: &mut Canvas, area: Rect, text: &str, note: &str, chosen: bool) {
    canvas.rounded(area, 8, if chosen { PANEL_ALT } else { PANEL }, 255);
    canvas.outline(area, 8, if chosen { ACCENT } else { BORDER });
    let y = area.y + (area.h - font::TEXT.capitals) / 2;
    let end = area.x + area.w - 10 - font::TEXT.width(note);
    canvas.text(&font::TEXT, end, y, note, MUTED);
    canvas.text(
        &font::TEXT,
        area.x + 10,
        y,
        shortened(text, end - area.x - 20),
        TEXT,
    );
}

/// As much of a text as fits.
fn shortened(text: &str, width: i32) -> &str {
    let mut end = text.len();
    while font::TEXT.width(&text[..end]) > width {
        end = text[..end].char_indices().next_back().map_or(0, |c| c.0);
    }
    &text[..end]
}

fn draw_system(canvas: &mut Canvas, tool: &Tool, area: Rect, index: usize) {
    let system = &tool.systems[index];
    let (state, color) = match system.state {
        State::Ready if index == 0 => (tr("in use", "używany"), OK_GREEN),
        State::Ready => ("", MUTED),
        State::Unfinished => (tr("not complete", "niekompletny"), WARN_RED),
        State::Empty | State::Other => (tr("no system", "brak systemu"), MUTED),
    };
    let chosen = index == tool.selected;
    canvas.rounded(area, 8, if chosen { PANEL_ALT } else { PANEL }, 255);
    canvas.outline(area, 8, if chosen { ACCENT } else { BORDER });
    let y = area.y + (area.h - font::TEXT.capitals) / 2;
    let end = area.x + area.w - 12 - font::TEXT.width(state);
    canvas.text(&font::TEXT, end, y, state, color);
    let mut x = area.x + 12;
    if !system.name.is_empty() {
        x = canvas.text(&font::BOLD, x, y, &system.name, TEXT) + 14;
    }
    let root = shortened(&system.root, end - x - 10);
    canvas.text(&font::TEXT, x, y, root, MUTED);
}

fn size(bytes: u64) -> Text<32> {
    let mib = bytes >> 20;
    let mut text = Text::default();
    let free = tr("free", "wolne");
    let _ = match mib {
        0..1024 => write!(text, "{mib} MiB {free}"),
        _ => write!(
            text,
            "{}.{} GiB {free}",
            mib >> 10,
            ((mib & 1023) * 10) >> 10
        ),
    };
    text
}

/// In place of the message and the button.
pub fn progress(canvas: &mut Canvas, step: Step) {
    canvas.fill(Rect::new(0, BOTTOM - 4, WIDTH, HEIGHT - BOTTOM + 4), BG);
    let (name, part) = step.describe();
    let mut text = Text::<64>::from(name);
    let _ = write!(text, "  {}%", part / 10);
    canvas.text(&font::TEXT, MARGIN, BOTTOM, &text, TEXT);
    let bar = Rect::new(MARGIN, BOTTOM + 24, INNER - 186, 8);
    canvas.rounded(bar, 4, PANEL_ALT, 255);
    let done = (bar.w * part as i32 / 1000).max(bar.h);
    canvas.rounded(Rect::new(bar.x, bar.y, done, bar.h), 4, ACCENT, 255);
    let stop = tr("Stop", "Przerwij");
    draw_button(canvas, main_button(), stop, true, false);
}
