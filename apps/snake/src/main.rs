#![no_std]
#![no_main]

//! Snake: a small demo game. The snake eats stars and grows; it must not hit the walls or itself.

use core::fmt::Write;

use libdelta::delta_abi::KeyCode;
use libdelta::{println, uptime_ms};
use libdelta_ui::client::{Event, Window};
use libdelta_ui::i18n::tr;
use libdelta_ui::{
    ACCENT, ACCENT_AMBER, ACCENT_DIM, BG, MUTED, OK_GREEN, PANEL, Rect, TEXT, Text, font,
};

const COLUMNS: i32 = 24;
const ROWS: i32 = 16;
const CELL: i32 = 16;
const TOP: i32 = 32;
const WIDTH: i32 = COLUMNS * CELL;
const HEIGHT: i32 = TOP + ROWS * CELL;
const MOST: usize = (COLUMNS * ROWS) as usize;

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Ready,
    Playing,
    Paused,
    Over,
}

struct Game {
    /// A ring: the head is at `head`, the tail `length - 1` places before it.
    body: [(i32, i32); MOST],
    head: usize,
    length: usize,
    /// Where the snake goes, and where it goes after the next step.
    way: (i32, i32),
    next_way: (i32, i32),
    food: (i32, i32),
    state: State,
    score: u32,
    best: u32,
    random: u32,
}

impl Game {
    fn new(best: u32) -> Self {
        let mut game = Game {
            body: [(0, 0); MOST],
            head: 2,
            length: 3,
            way: (1, 0),
            next_way: (1, 0),
            food: (0, 0),
            state: State::Ready,
            score: 0,
            best,
            random: uptime_ms() as u32 | 1,
        };
        for (i, part) in game.body[..3].iter_mut().enumerate() {
            *part = (4 + i as i32, ROWS / 2);
        }
        game.place_food();
        game
    }

    fn next_random(&mut self) -> u32 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 17;
        self.random ^= self.random << 5;
        self.random
    }

    fn part(&self, back: usize) -> (i32, i32) {
        self.body[(self.head + MOST - back) % MOST]
    }

    fn covers(&self, place: (i32, i32)) -> bool {
        (0..self.length).any(|back| self.part(back) == place)
    }

    fn place_food(&mut self) {
        if self.length >= MOST {
            return;
        }
        loop {
            let place = self.next_random() as usize % MOST;
            let place = (place as i32 % COLUMNS, place as i32 / COLUMNS);
            if !self.covers(place) {
                self.food = place;
                return;
            }
        }
    }

    /// Time between two steps: faster as the snake grows.
    fn step_ms(&self) -> u64 {
        140u64.saturating_sub(self.score as u64 * 3).max(60)
    }

    fn turn(&mut self, way: (i32, i32)) {
        // Never straight back into itself.
        if way.0 != -self.way.0 || way.1 != -self.way.1 {
            self.next_way = way;
        }
        if self.state == State::Ready {
            self.state = State::Playing;
        }
    }

    fn step(&mut self) {
        self.way = self.next_way;
        let (x, y) = self.part(0);
        let new = (x + self.way.0, y + self.way.1);
        let outside = new.0 < 0 || new.1 < 0 || new.0 >= COLUMNS || new.1 >= ROWS;
        let eats = new == self.food;
        // The tail moves away in the same step, unless the snake grows.
        let body = (0..self.length - usize::from(!eats)).any(|back| self.part(back) == new);
        if outside || body {
            self.state = State::Over;
            self.best = self.best.max(self.score);
            return;
        }
        self.head = (self.head + 1) % MOST;
        self.body[self.head] = new;
        if eats {
            self.length = (self.length + 1).min(MOST);
            self.score += 1;
            self.place_food();
        }
    }

    fn draw(&self, window: &mut Window) {
        let mut canvas = window.canvas();
        canvas.fill(canvas.clip(), BG);
        canvas.fill(Rect::new(0, 0, WIDTH, TOP), PANEL);
        let mut line = Text::<64>::default();
        let _ = write!(
            line,
            "{} {}    {} {}",
            tr("Score", "Wynik"),
            self.score,
            tr("Best", "Rekord"),
            self.best.max(self.score)
        );
        canvas.text(&font::BOLD, 10, 9, &line, TEXT);
        // A chessboard that can barely be seen helps to aim.
        for row in 0..ROWS {
            for column in (row % 2..COLUMNS).step_by(2) {
                let cell = Rect::new(column * CELL, TOP + row * CELL, CELL, CELL);
                canvas.fill(cell, 0x0016_1D2C);
            }
        }
        let cell = |(x, y): (i32, i32), inset: i32| {
            Rect::new(
                x * CELL + inset,
                TOP + y * CELL + inset,
                CELL - 2 * inset,
                CELL - 2 * inset,
            )
        };
        canvas.rounded(cell(self.food, 3), 5, ACCENT_AMBER, 255);
        for back in (0..self.length).rev() {
            let color = match back {
                0 => ACCENT,
                _ if back % 2 == 0 => OK_GREEN,
                _ => 0x0035_A046,
            };
            canvas.rounded(cell(self.part(back), 1), 4, color, 255);
        }
        let message = match self.state {
            State::Ready => Some(tr(
                "Arrows: start and steer   [P] Pause   [Esc] Close",
                "Strzałki: start i skręt   [P] Pauza   [Esc] Zamknij",
            )),
            State::Paused => Some(tr("Paused. [P] Play on", "Pauza. [P] Graj dalej")),
            State::Over => Some(tr(
                "Game over. [Enter] Play again",
                "Koniec gry. [Enter] Jeszcze raz",
            )),
            State::Playing => None,
        };
        if let Some(message) = message {
            let area = Rect::new(20, TOP + ROWS * CELL / 2 - 20, WIDTH - 40, 40);
            canvas.rounded(area, 10, PANEL, 235);
            canvas.rounded(Rect::new(area.x, area.y, 4, area.h), 2, ACCENT_DIM, 255);
            canvas.text_centered(&font::TEXT, area, message, TEXT);
        } else {
            let hint = tr("[P] Pause", "[P] Pauza");
            canvas.text(&font::TEXT, WIDTH - 90, 9, hint, MUTED);
        }
        window.present();
    }
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    let mut window = match Window::open(tr("Snake", "Wąż"), WIDTH as usize, HEIGHT as usize) {
        Ok(window) => window,
        Err(code) => {
            println!("Snake: no window, error {code}");
            return 1;
        }
    };
    let mut game = Game::new(0);
    let mut next = uptime_ms();
    loop {
        let now = uptime_ms();
        if game.state == State::Playing && now >= next {
            game.step();
            next = now + game.step_ms();
        }
        game.draw(&mut window);
        let wait = match game.state {
            State::Playing => next.saturating_sub(uptime_ms()).max(1),
            _ => 60_000,
        };
        let Some(Event::Key(key, character)) = window.event(wait as u32) else {
            continue;
        };
        match (key, character) {
            (KeyCode::Esc, _) => return 0,
            (KeyCode::Up, _) => game.turn((0, -1)),
            (KeyCode::Down, _) => game.turn((0, 1)),
            (KeyCode::Left, _) => game.turn((-1, 0)),
            (KeyCode::Right, _) => game.turn((1, 0)),
            (_, 'p' | 'P') => {
                game.state = match game.state {
                    State::Playing => State::Paused,
                    State::Paused => State::Playing,
                    other => other,
                };
                next = uptime_ms() + game.step_ms();
            }
            (KeyCode::Enter, _) | (_, ' ') if game.state == State::Over => {
                game = Game::new(game.best);
            }
            _ => {}
        }
    }
}
