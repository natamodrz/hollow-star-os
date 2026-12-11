#![no_std]
#![no_main]

//! The login screen. Dark glass bars at the top and the bottom, ribbons of light drifting behind,
//! the Hollow Star emblem on the left and the accounts on the right: the chosen one sits in a
//! glowing glass frame and opens a password field next to its picture.

mod look;
mod sky;

use libdelta::delta_abi::{KeyCode, POWER_CMD_REBOOT, POWER_CMD_SHUTDOWN, errno};
use libdelta::{Shm, fs, println, uptime_ms};
use libdelta_ui::accounts::{People, people};
use libdelta_ui::client::{self, Event, Pointer, Window, pixels};
use libdelta_ui::sound::{self, Sound};
use libdelta_ui::{Canvas, Rect, Text, ease_out_cubic, settings};
use vfs_core::accounts;

/// Time between two pictures while something moves: about 22 a second, and 15 when only the
/// ribbons do.
const FRAME_MS: u64 = 45;
const IDLE_MS: u64 = 66;
/// How long the screen takes to appear, to shake after a wrong password and to fade out.
const INTRO_MS: u64 = 700;
const SHAKE_MS: u64 = 500;
const LEAVE_MS: u64 = 800;

pub struct Login {
    people: People,
    chosen: usize,
    password: Text<64>,
    /// How far each account is chosen, `0..=256`: rows grow and the frame glides with it.
    grown: [i32; accounts::MAX],
    /// How far the password field is open, `0..=256`.
    opened: i32,
    /// When the password was wrong.
    wrong: Option<u64>,
    /// When the screen appeared, and since when it fades after logging in.
    started: u64,
    leaving: Option<u64>,
    /// Whether things move. Off in the settings for slow computers.
    effects: bool,
    glow: look::Glow,
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    let mut window = match Window::background() {
        Ok(window) => window,
        Err(code) => {
            println!("[login]  No screen: error {code}");
            return 1;
        }
    };
    let (width, height) = {
        let canvas = window.canvas();
        (canvas.width(), canvas.height())
    };
    let screen = Rect::new(0, 0, width, height);
    let Ok(mut base) = Shm::new((width * height * 4) as usize) else {
        return 1;
    };
    sky::paint(pixels(&mut base), width, height);
    let mut login = Login {
        people: people(),
        chosen: 0,
        password: Text::default(),
        grown: [0; accounts::MAX],
        opened: 0,
        wrong: None,
        started: uptime_ms(),
        leaving: None,
        effects: settings::get(&settings::load(), "effects") != Some("0"),
        glow: look::Glow::new(),
    };
    if login.people.count == 0 {
        println!("[login]  There are no accounts");
        return 1;
    }
    {
        let layout = look::Layout::new(&login, screen, u64::MAX);
        look::still(&mut Canvas::new(pixels(&mut base), width as usize), &layout);
    }
    login.grown[0] = 256;
    login.opened = if login.needs_password() { 256 } else { 0 };
    let mut last = uptime_ms();
    let mut frames = 0u32;
    loop {
        let now = uptime_ms();
        login.step(now - last);
        last = now;
        login.draw(&mut window.canvas(), pixels(&mut base), screen, now);
        // While only the ribbons move, only the part between the bars changes; the clock above
        // is shown now and then.
        frames += 1;
        if login.settled(now) && !frames.is_multiple_of(30) {
            let layout = look::Layout::new(&login, screen, now);
            window.present_part(Rect::new(0, layout.top, width, layout.bottom - layout.top));
        } else {
            window.present();
        }
        if let Some(start) = login.leaving
            && (now >= start + LEAVE_MS || !login.effects)
        {
            let _ = client::settings_changed();
            return 0;
        }
        let spent = uptime_ms() - now;
        // The ribbons alone drift slowly; fewer pictures are enough for them.
        let frame = if login.settled(now) {
            IDLE_MS
        } else {
            FRAME_MS
        };
        let wait = match login.moving(now) {
            true => frame.saturating_sub(spent).max(5),
            false => 1000,
        };
        window.pointer = Pointer::Arrow;
        let event = window.event_over(wait as u32, |x, y| {
            Pointer::hand(login.clickable(screen, x, y))
        });
        if let Some(event) = event {
            login.handle(event, screen);
        }
    }
}

impl Login {
    fn needs_password(&self) -> bool {
        self.people.all[self.chosen].password
    }

    /// Whether the next picture differs without an event.
    fn moving(&self, now: u64) -> bool {
        self.effects || !self.settled(now)
    }

    /// Whether only the ribbons move.
    fn settled(&self, now: u64) -> bool {
        let rows = (0..self.people.count).all(|i| self.grown[i] == self.target(i));
        let opened = self.opened == if self.needs_password() { 256 } else { 0 };
        let intro = now < self.started + INTRO_MS;
        let shaking = self.wrong.is_some_and(|start| now < start + SHAKE_MS);
        rows && opened && !intro && !shaking && self.leaving.is_none()
    }

    fn target(&self, index: usize) -> i32 {
        if index == self.chosen { 256 } else { 0 }
    }

    /// Moves everything a part of the way to where it should be, by the time that passed.
    fn step(&mut self, ms: u64) {
        // Part of the rest that is done in this step, 0..=256: about 9/10 in 250 ms.
        let part = match self.effects {
            true => (ms as i32 * 256 / (ms as i32 + 70)).clamp(1, 256),
            false => 256,
        };
        let toward = |value: &mut i32, target: i32| {
            let rest = target - *value;
            *value += if rest.abs() <= 2 {
                rest
            } else {
                rest * part / 256
            };
        };
        for i in 0..self.people.count {
            let target = self.target(i);
            toward(&mut self.grown[i], target);
        }
        let target = if self.needs_password() { 256 } else { 0 };
        toward(&mut self.opened, target);
    }

    fn handle(&mut self, event: Event, screen: Rect) {
        if self.leaving.is_some() {
            return;
        }
        let count = self.people.count;
        match event {
            Event::Key(KeyCode::Up, _) => self.choose(self.chosen + count - 1),
            Event::Key(KeyCode::Down | KeyCode::Tab, _) => self.choose(self.chosen + 1),
            Event::Key(KeyCode::Left, _) if self.password.is_empty() => {
                self.choose(self.chosen + count - 1)
            }
            Event::Key(KeyCode::Right, _) if self.password.is_empty() => {
                self.choose(self.chosen + 1)
            }
            Event::Key(KeyCode::Enter, _) => self.log_in(),
            Event::Key(KeyCode::Esc, _) => {
                self.password = Text::default();
                self.wrong = None;
            }
            Event::Key(KeyCode::Backspace, _) => self.password.pop(),
            Event::Key(KeyCode::Char, character)
                if self.needs_password() && !character.is_control() =>
            {
                self.password.push(character);
                self.wrong = None;
            }
            Event::Click { x, y, .. } => {
                let layout = look::Layout::new(self, screen, uptime_ms());
                if layout.arrow.contains(x, y) {
                    self.log_in();
                } else if let Some(i) = (0..count).find(|i| layout.row(self, *i).contains(x, y)) {
                    if i == self.chosen {
                        if !self.needs_password() {
                            self.log_in();
                        }
                    } else {
                        self.choose(i);
                    }
                } else if layout.power(0).contains(x, y) {
                    let _ = client::power(POWER_CMD_SHUTDOWN);
                } else if layout.power(1).contains(x, y) {
                    let _ = client::power(POWER_CMD_REBOOT);
                }
            }
            _ => {}
        }
    }

    fn choose(&mut self, index: usize) {
        let index = index % self.people.count;
        if index == self.chosen {
            return;
        }
        self.chosen = index;
        self.password = Text::default();
        self.wrong = None;
        sound::play(Sound::Menu);
    }

    fn log_in(&mut self) {
        let person = self.people.all[self.chosen];
        match fs::log_in(&person.name, &self.password) {
            Ok(()) => {
                sound::play(Sound::Startup);
                self.leaving = Some(uptime_ms());
            }
            Err(code) => {
                if code != errno::EACCES {
                    println!("[login]  {} cannot log in: error {code}", &*person.name);
                }
                sound::play(Sound::Error);
                self.wrong = Some(uptime_ms());
                self.password = Text::default();
            }
        }
    }

    fn clickable(&self, screen: Rect, x: i32, y: i32) -> bool {
        let layout = look::Layout::new(self, screen, uptime_ms());
        let rows = (0..self.people.count).any(|i| layout.row(self, i).contains(x, y));
        let power = (0..2).any(|i| layout.power(i).contains(x, y));
        rows || power || (self.opened > 200 && layout.arrow.contains(x, y))
    }

    /// How far the screen has appeared, `0..=256`, eased.
    fn shown(&self, now: u64) -> i32 {
        if !self.effects {
            return 256;
        }
        let part = ((now - self.started.min(now)) * 65536 / INTRO_MS).min(65536) as u32;
        (ease_out_cubic(part) >> 8) as i32
    }

    /// Sideways movement of the password field after a wrong password.
    fn shake(&self, now: u64) -> i32 {
        match self.wrong {
            Some(start) if now < start + SHAKE_MS && self.effects => {
                let t = (now - start) as i32;
                let left = SHAKE_MS as i32 - t;
                sky::sine(t * 7) * 14 * left / SHAKE_MS as i32 / 256
            }
            _ => 0,
        }
    }

    /// How far logging in has gone, `0..=256`.
    fn left(&self, now: u64) -> i32 {
        match self.leaving {
            Some(start) => ((now - start.min(now)) * 256 / LEAVE_MS).min(256) as i32,
            None => 0,
        }
    }

    fn draw(&self, canvas: &mut Canvas, base: &[u32], screen: Rect, now: u64) {
        canvas.restore(screen, base);
        let time = if self.effects { now } else { 0 };
        let layout = look::Layout::new(self, screen, now);
        sky::ribbons(
            canvas.pixels_mut(),
            screen.w,
            screen.h,
            (layout.top, layout.bottom),
            time,
        );
        look::draw(self, canvas, &layout, now);
    }
}
