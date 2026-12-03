#![no_std]
#![no_main]

//! Shows what the keys and the mouse do.

use libdelta::delta_abi::KeyCode;
use libdelta::println;
use libdelta_ui::client::{Event, Window};
use libdelta_ui::i18n::tr;
use libdelta_ui::{ACCENT_AMBER, BG, Canvas, TEXT, font, settings};

const WIDTH: usize = 470;
const MARGIN: i32 = 22;
const ACTIONS: i32 = 185;
const LINE: i32 = 26;

/// Keys and what they do, in English and Polish. The first one can be turned off.
const LINES: [[&str; 4]; 12] = [
    ["F2", "Open the ★ menu", "F2", "Otwórz menu ★"],
    [
        "Windows key",
        "Open Start",
        "Klawisz Windows",
        "Otwórz Start",
    ],
    ["Alt + Tab", "Next window", "Alt + Tab", "Następne okno"],
    [
        "Alt + F4, Ctrl + Q",
        "Close the window",
        "Alt + F4, Ctrl + Q",
        "Zamknij okno",
    ],
    [
        "Arrows, Enter",
        "Choose and open",
        "Strzałki, Enter",
        "Wybierz i otwórz",
    ],
    [
        "Tab",
        "Menu of the chosen file",
        "Tab",
        "Menu wybranego pliku",
    ],
    ["Esc", "Close a menu", "Esc", "Zamknij menu"],
    [
        "Right Alt + letter",
        "Type a Polish letter",
        "Prawy Alt + litera",
        "Wpisz polską literę",
    ],
    [
        "Right click",
        "Menu of a file or the desktop",
        "Prawy przycisk",
        "Menu pliku lub pulpitu",
    ],
    [
        "Mouse",
        "Drag windows, their edges, and files",
        "Mysz",
        "Przeciągaj okna, ich krawędzie i pliki",
    ],
    [
        "Double-click on a title",
        "Fill the screen",
        "Dwa kliknięcia tytułu",
        "Okno na cały ekran",
    ],
    [
        "Ctrl + C, X, V, A",
        "Copy, cut, paste, select all",
        "Ctrl + C, X, V, A",
        "Kopiuj, wytnij, wklej, zaznacz",
    ],
];

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    let height = 2 * MARGIN + LINES.len() as i32 * LINE - 10;
    let mut window = match Window::open("Help", WIDTH, height as usize) {
        Ok(window) => window,
        Err(code) => {
            println!("No window: error {code}");
            return 1;
        }
    };
    loop {
        draw(&mut window.canvas());
        window.present();
        if window.event(1000) == Some(Event::Key(KeyCode::Esc, '\0')) {
            return 0;
        }
    }
}

fn draw(canvas: &mut Canvas) {
    canvas.fill(canvas.clip(), BG);
    let hidden = usize::from(!settings::menu_key(&settings::load()));
    let mut y = MARGIN;
    for [key, action, key_polish, action_polish] in &LINES[hidden..] {
        let (key, action) = tr((*key, *action), (*key_polish, *action_polish));
        canvas.text(&font::BOLD, MARGIN, y, key, ACCENT_AMBER);
        canvas.text(&font::TEXT, ACTIONS, y, action, TEXT);
        y += LINE;
    }
}
