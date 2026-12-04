#![no_std]
#![no_main]

//! Game: find all fields without a mine.

use core::fmt::Write;

use libdelta::delta_abi::{KeyCode, pointer_btn};
use libdelta::{println, uptime_ms};
use libdelta_ui::client::{Event, MenuBar, Pointer, Window};
use libdelta_ui::i18n::tr;
use libdelta_ui::sound::{self, Sound};
use libdelta_ui::{
    ACCENT, ACCENT_AMBER, BG, BORDER, Canvas, MUTED, PANEL, PANEL_ALT, Rect, TEXT, Text, font,
    icons,
};

const SIZE: usize = 10;
const FIELDS: usize = SIZE * SIZE;
const MINES: usize = 15;
const CELL: i32 = 34;
const EDGE: i32 = 14;
const HEADER: i32 = 58;
const WIDTH: i32 = SIZE as i32 * CELL + 2 * EDGE;
const FOOTER: i32 = 40;
const HEIGHT: i32 = HEADER + SIZE as i32 * CELL + FOOTER;

const COLORS: [u32; 8] = [
    0x7DD3FC, 0x5CE07C, 0xFF8A8A, 0xC4B5FD, 0xFFB86B, 0x5CE1C6, 0xF4F1E8, 0x93A3BF,
];

#[derive(Clone, Copy, Default)]
struct Field {
    mine: bool,
    open: bool,
    flag: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    /// Mines are placed after the first field was opened.
    New,
    /// Since this time.
    Playing(u64),
    /// Seconds that it took.
    Won(u64),
    Lost(u64),
}

struct Game {
    fields: [Field; FIELDS],
    state: State,
    selected: usize,
}

fn neighbors(index: usize) -> impl Iterator<Item = usize> {
    let (column, row) = (index % SIZE, index / SIZE);
    (row.saturating_sub(1)..(row + 2).min(SIZE))
        .flat_map(move |r| (column.saturating_sub(1)..(column + 2).min(SIZE)).map(move |c| (r, c)))
        .map(|(r, c)| r * SIZE + c)
        .filter(move |other| *other != index)
}

impl Game {
    fn new(selected: usize) -> Self {
        Self {
            fields: [Field::default(); FIELDS],
            state: State::New,
            selected,
        }
    }

    fn mines_around(&self, index: usize) -> usize {
        neighbors(index).filter(|i| self.fields[*i].mine).count()
    }

    fn place_mines(&mut self, first: usize) {
        // The player decides the time, so each game is different.
        let mut random = uptime_ms() as u32 | 1;
        let mut left = MINES;
        while left > 0 {
            random ^= random << 13;
            random ^= random >> 17;
            random ^= random << 5;
            let place = random as usize % FIELDS;
            let free = place != first && !neighbors(first).any(|i| i == place);
            if free && !self.fields[place].mine {
                self.fields[place].mine = true;
                left -= 1;
            }
        }
    }

    fn open(&mut self, index: usize) {
        if self.state == State::New {
            self.place_mines(index);
            self.state = State::Playing(uptime_ms());
        }
        let State::Playing(start) = self.state else {
            *self = Self::new(self.selected);
            return;
        };
        let field = self.fields[index];
        if field.flag {
            return;
        }
        // Fields still to open. Each one gets here once.
        let mut waiting = [0; FIELDS];
        let mut count = 0;
        let mut add = |fields: &mut [Field; FIELDS], waiting: &mut [usize; FIELDS], i: usize| {
            if !fields[i].open && !fields[i].flag {
                fields[i].open = true;
                waiting[count] = i;
                count += 1;
            }
            count
        };
        let mut end = 0;
        if field.open {
            // All its mines are marked, so the others can be opened.
            let flags = neighbors(index).filter(|i| self.fields[*i].flag).count();
            if flags == self.mines_around(index) {
                for other in neighbors(index) {
                    end = add(&mut self.fields, &mut waiting, other);
                }
            }
        } else {
            end = add(&mut self.fields, &mut waiting, index);
        }
        let mut next = 0;
        while next < end {
            let index = waiting[next];
            next += 1;
            if !self.fields[index].mine && self.mines_around(index) == 0 {
                for other in neighbors(index) {
                    end = add(&mut self.fields, &mut waiting, other);
                }
            }
        }
        let seconds = (uptime_ms() - start) / 1000;
        if self.fields.iter().any(|f| f.mine && f.open) {
            self.state = State::Lost(seconds);
            sound::play(Sound::Error);
        } else if self.fields.iter().all(|f| f.mine || f.open) {
            self.state = State::Won(seconds);
            sound::play(Sound::Asterisk);
        }
    }

    fn mark(&mut self, index: usize) {
        let field = &mut self.fields[index];
        if matches!(self.state, State::New | State::Playing(_)) && !field.open {
            field.flag = !field.flag;
        }
    }

    fn draw(&self, canvas: &mut Canvas) {
        canvas.fill(canvas.clip(), BG);
        let (seconds, text) = match self.state {
            State::New => (0, tr("Find the safe fields", "Znajdź bezpieczne pola")),
            State::Playing(start) => ((uptime_ms() - start) / 1000, ""),
            State::Won(seconds) => (seconds, tr("You won!", "Wygrana!")),
            State::Lost(seconds) => (
                seconds,
                tr("Boom! Click to try again", "Bum! Kliknij, by zagrać znowu"),
            ),
        };
        canvas.icon(&icons::MINES, EDGE, 12, 34);
        let flags = self.fields.iter().filter(|f| f.flag).count();
        let mut left = Text::<24>::default();
        let _ = write!(left, "{}", MINES as i32 - flags as i32);
        canvas.text(&font::TITLE, EDGE + 44, 22, &left, TEXT);
        let mut time = Text::<24>::default();
        let _ = write!(time, "{}:{:02}", seconds / 60, seconds % 60);
        let x = canvas.width() - EDGE - font::TITLE.width(&time);
        canvas.text(&font::TITLE, x, 22, &time, TEXT);
        let middle = Rect::new(EDGE + 70, 12, x - EDGE - 76, 34);
        canvas.text_centered(&font::TEXT, middle, text, ACCENT_AMBER);

        let ended = matches!(self.state, State::Won(_) | State::Lost(_));
        for (i, field) in self.fields.iter().enumerate() {
            let area = area(canvas, i);
            let size = match area.w {
                56.. => 48,
                40.. => 34,
                _ => 24,
            };
            let (icon_x, icon_y) = (area.x + (area.w - size) / 2, area.y + (area.h - size) / 2);
            let shown = field.open || ended && field.mine;
            canvas.rounded(area, 6, if shown { PANEL } else { PANEL_ALT }, 255);
            let chosen = i == self.selected;
            canvas.outline(area, 6, if chosen { ACCENT } else { BORDER });
            if field.mine && shown {
                canvas.icon(&icons::MINE, icon_x, icon_y, size);
            } else if field.flag {
                canvas.icon(&icons::FLAG, icon_x, icon_y, size);
            } else if field.open {
                let count = self.mines_around(i);
                if count > 0 {
                    let mut text = Text::<4>::default();
                    let _ = write!(text, "{count}");
                    canvas.text_centered(&font::TITLE, area, &text, COLORS[count - 1]);
                }
            }
        }
        let hint = tr("Right button or F: flag", "Prawy przycisk lub F: flaga");
        canvas.text(&font::TEXT, EDGE, canvas.height() - 24, hint, MUTED);
    }
}

fn area(canvas: &Canvas, index: usize) -> Rect {
    let (column, row) = ((index % SIZE) as i32, (index / SIZE) as i32);
    let count = SIZE as i32;
    let (w, h) = (canvas.width(), canvas.height() - HEADER - FOOTER);
    let cell = ((w - 2 * EDGE) / count).min(h / count);
    let (left, top) = ((w - count * cell) / 2, HEADER + (h - count * cell) / 2);
    Rect::new(left + column * cell, top + row * cell, cell, cell).grow(-2)
}

fn menus(bar: &mut MenuBar) {
    bar.menu(tr("Game", "Gra"))
        .item(tr("New game\tN", "Nowa gra\tN"), KeyCode::Char, 'n')
        .item(tr("Flag\tF", "Flaga\tF"), KeyCode::Char, 'f');
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    let mut window = match Window::growable("Mines", WIDTH as usize, HEIGHT as usize) {
        Ok(window) => window,
        Err(code) => {
            println!("No window: error {code}");
            return 1;
        }
    };
    window.set_menus(menus);
    let mut game = Game::new(0);
    loop {
        game.draw(&mut window.canvas());
        window.present();
        let at = game.selected;
        match window.event_over(1000, |_, _| Pointer::Arrow) {
            Some(Event::Key(key, character)) => match (key, character) {
                (KeyCode::Left, _) => game.selected = (at + FIELDS - 1) % FIELDS,
                (KeyCode::Right, _) => game.selected = (at + 1) % FIELDS,
                (KeyCode::Up, _) => game.selected = (at + FIELDS - SIZE) % FIELDS,
                (KeyCode::Down, _) => game.selected = (at + SIZE) % FIELDS,
                (KeyCode::Enter, _) | (_, ' ') => game.open(at),
                (_, 'f' | 'F') => game.mark(at),
                (_, 'n' | 'N') => game = Game::new(0),
                (KeyCode::Esc, _) => return 0,
                _ => {}
            },
            Some(Event::Click { x, y, buttons }) => {
                let canvas = &window.canvas();
                if let Some(index) = (0..FIELDS).find(|i| area(canvas, *i).contains(x, y)) {
                    game.selected = index;
                    if buttons & pointer_btn::RIGHT != 0 {
                        game.mark(index);
                    } else {
                        game.open(index);
                    }
                }
            }
            _ => {}
        }
    }
}
