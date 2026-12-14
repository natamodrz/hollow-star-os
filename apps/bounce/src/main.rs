#![no_std]
#![no_main]

//! Bounce: a small demo game. The ball breaks the bricks and must not fall past the paddle,
//! which follows the pointer or the arrows.

use core::fmt::Write;

use libdelta::delta_abi::KeyCode;
use libdelta::{println, uptime_ms};
use libdelta_ui::client::{Event, Window};
use libdelta_ui::i18n::tr;
use libdelta_ui::{
    ACCENT, ACCENT_AMBER, ACCENT_DIM, BG, CYAN, MUTED, OK_GREEN, PANEL, Rect, TEXT, Text, WARN_RED,
    font,
};

const WIDTH: i32 = 400;
const TOP: i32 = 32;
const FIELD: i32 = 300;
const HEIGHT: i32 = TOP + FIELD;
const COLUMNS: usize = 8;
const ROWS: usize = 5;
const BRICK_W: i32 = WIDTH / COLUMNS as i32;
const BRICK_H: i32 = 16;
const BRICKS_TOP: i32 = 40;
const PADDLE_W: i32 = 70;
const PADDLE_H: i32 = 10;
const PADDLE_Y: i32 = FIELD - 24;
const BALL: i32 = 8;
/// Positions of the ball are in sixteenths of a pixel.
const FINE: i32 = 16;
const FRAME_MS: u64 = 16;
const ROW_COLORS: [u32; ROWS] = [WARN_RED, ACCENT_AMBER, ACCENT, OK_GREEN, CYAN];

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    /// The ball waits on the paddle.
    Ready,
    Playing,
    Over,
    Won,
}

struct Game {
    bricks: [[bool; COLUMNS]; ROWS],
    paddle: i32,
    /// Middle of the ball and its speed, in sixteenths of a pixel.
    ball: (i32, i32),
    speed: (i32, i32),
    lives: u32,
    score: u32,
    level: u32,
    state: State,
}

impl Game {
    fn new() -> Self {
        let mut game = Game {
            bricks: [[true; COLUMNS]; ROWS],
            paddle: (WIDTH - PADDLE_W) / 2,
            ball: (0, 0),
            speed: (0, 0),
            lives: 3,
            score: 0,
            level: 1,
            state: State::Ready,
        };
        game.serve();
        game
    }

    /// Puts the ball on the paddle.
    fn serve(&mut self) {
        self.state = State::Ready;
        self.follow_paddle();
    }

    fn follow_paddle(&mut self) {
        let x = self.paddle + PADDLE_W / 2;
        self.ball = (x * FINE, (PADDLE_Y - BALL / 2 - 1) * FINE);
    }

    fn launch(&mut self) {
        if self.state == State::Ready {
            let fast = 40 + 6 * self.level as i32;
            self.speed = (fast / 2, -fast);
            self.state = State::Playing;
        }
    }

    fn move_paddle(&mut self, x: i32) {
        self.paddle = x.clamp(0, WIDTH - PADDLE_W);
        if self.state == State::Ready {
            self.follow_paddle();
        }
    }

    fn step(&mut self) {
        if self.state != State::Playing {
            return;
        }
        let (mut x, mut y) = (self.ball.0 + self.speed.0, self.ball.1 + self.speed.1);
        let half = BALL / 2 * FINE;
        if x < half || x > WIDTH * FINE - half {
            self.speed.0 = -self.speed.0;
            x = x.clamp(half, WIDTH * FINE - half);
        }
        if y < half {
            self.speed.1 = self.speed.1.abs();
            y = half;
        }
        // The paddle sends the ball further aside the further from its middle it is hit.
        let paddle_top = PADDLE_Y * FINE;
        let on_paddle = (self.paddle * FINE..=(self.paddle + PADDLE_W) * FINE).contains(&x);
        let falls_on = y + half >= paddle_top && self.ball.1 + half <= paddle_top + FINE;
        if self.speed.1 > 0 && falls_on && on_paddle {
            let middle = (self.paddle + PADDLE_W / 2) * FINE;
            let aside = (x - middle) / (PADDLE_W / 2);
            let fast = 40 + 6 * self.level as i32;
            self.speed = ((aside * fast / FINE).clamp(-fast, fast), -fast);
            y = paddle_top - half;
        }
        if y > FIELD * FINE {
            self.lives = self.lives.saturating_sub(1);
            if self.lives == 0 {
                self.state = State::Over;
            } else {
                self.serve();
            }
            return;
        }
        // A brick under the middle of the ball breaks and sends it back.
        let (column, row) = (x / FINE / BRICK_W, (y / FINE - BRICKS_TOP) / BRICK_H);
        if y / FINE >= BRICKS_TOP
            && (0..ROWS as i32).contains(&row)
            && (0..COLUMNS as i32).contains(&column)
            && self.bricks[row as usize][column as usize]
        {
            self.bricks[row as usize][column as usize] = false;
            self.score += (ROWS - row as usize) as u32 * 10;
            let old_row = (self.ball.1 / FINE - BRICKS_TOP).div_euclid(BRICK_H);
            if old_row != row {
                self.speed.1 = -self.speed.1;
            } else {
                self.speed.0 = -self.speed.0;
            }
        }
        self.ball = (x, y);
        if self.bricks.iter().flatten().all(|brick| !brick) {
            self.state = State::Won;
        }
    }

    fn next_level(&mut self) {
        self.level += 1;
        self.bricks = [[true; COLUMNS]; ROWS];
        self.serve();
    }

    fn draw(&self, window: &mut Window) {
        let mut canvas = window.canvas();
        canvas.fill(canvas.clip(), BG);
        canvas.fill(Rect::new(0, 0, WIDTH, TOP), PANEL);
        let mut line = Text::<64>::default();
        let _ = write!(
            line,
            "{} {}   {} {}   {} {}",
            tr("Score", "Wynik"),
            self.score,
            tr("Level", "Poziom"),
            self.level,
            tr("Balls", "Piłki"),
            self.lives
        );
        canvas.text(&font::BOLD, 10, 9, &line, TEXT);
        for (row, bricks) in self.bricks.iter().enumerate() {
            for (column, _) in bricks.iter().enumerate().filter(|(_, b)| **b) {
                let area = Rect::new(
                    column as i32 * BRICK_W + 2,
                    TOP + BRICKS_TOP + row as i32 * BRICK_H + 2,
                    BRICK_W - 4,
                    BRICK_H - 4,
                );
                canvas.rounded(area, 4, ROW_COLORS[row], 255);
            }
        }
        let paddle = Rect::new(self.paddle, TOP + PADDLE_Y, PADDLE_W, PADDLE_H);
        canvas.rounded(paddle, 5, TEXT, 255);
        let ball = Rect::new(
            self.ball.0 / FINE - BALL / 2,
            TOP + self.ball.1 / FINE - BALL / 2,
            BALL,
            BALL,
        );
        canvas.rounded(ball, BALL / 2, ACCENT_AMBER, 255);
        let message = match self.state {
            State::Ready => Some(tr(
                "Mouse or arrows: paddle   Click or [Space]: start",
                "Mysz lub strzałki: paletka   Klik lub [Spacja]: start",
            )),
            State::Over => Some(tr(
                "Game over. [Enter] Play again",
                "Koniec gry. [Enter] Jeszcze raz",
            )),
            State::Won => Some(tr(
                "All bricks are gone! [Enter] Next level",
                "Wszystkie cegły zbite! [Enter] Następny poziom",
            )),
            State::Playing => None,
        };
        if let Some(message) = message {
            let area = Rect::new(16, TOP + FIELD / 2 + 10, WIDTH - 32, 40);
            canvas.rounded(area, 10, PANEL, 235);
            canvas.rounded(Rect::new(area.x, area.y, 4, area.h), 2, ACCENT_DIM, 255);
            canvas.text_centered(&font::TEXT, area, message, TEXT);
        } else {
            canvas.text(
                &font::TEXT,
                WIDTH - 90,
                9,
                tr("[Esc] Close", "[Esc] Zamknij"),
                MUTED,
            );
        }
        window.present();
    }
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    let title = tr("Bounce", "Odbijanka");
    let mut window = match Window::game(title, WIDTH as usize, HEIGHT as usize) {
        Ok(window) => window,
        Err(code) => {
            println!("Bounce: no window, error {code}");
            return 1;
        }
    };
    let mut game = Game::new();
    let mut next = uptime_ms();
    loop {
        let now = uptime_ms();
        if game.state == State::Playing && now >= next {
            // Catches up after a pause, but never runs far ahead.
            for _ in 0..((now - next) / FRAME_MS + 1).min(4) {
                game.step();
            }
            next = now + FRAME_MS;
        }
        game.draw(&mut window);
        let wait = match game.state {
            State::Playing => next.saturating_sub(uptime_ms()).max(1),
            _ => 60_000,
        };
        match window.event(wait as u32) {
            Some(Event::Key(key, character)) => match (key, character) {
                (KeyCode::Esc, _) => return 0,
                (KeyCode::Left, _) => game.move_paddle(game.paddle - 24),
                (KeyCode::Right, _) => game.move_paddle(game.paddle + 24),
                (KeyCode::Enter, _) | (_, ' ') => match game.state {
                    State::Ready => game.launch(),
                    State::Over => game = Game::new(),
                    State::Won => game.next_level(),
                    State::Playing => {}
                },
                _ => {}
            },
            Some(Event::Hover { x, .. } | Event::Drag { x, .. }) => {
                game.move_paddle(x - PADDLE_W / 2);
            }
            Some(Event::Click { x, .. }) => {
                game.move_paddle(x - PADDLE_W / 2);
                game.launch();
            }
            _ => {}
        }
        if game.state == State::Playing && next < uptime_ms().saturating_sub(100) {
            next = uptime_ms();
        }
    }
}
