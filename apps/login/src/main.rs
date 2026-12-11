#![no_std]
#![no_main]

//! Shows the accounts behind slowly moving bands of light and logs in to the one that is chosen.

use libdelta::delta_abi::{KeyCode, POWER_CMD_REBOOT, POWER_CMD_SHUTDOWN, errno};
use libdelta::{Shm, clock, fs, println, uptime_ms};
use libdelta_ui::client::{self, Event, Pointer, Window, pixels};
use libdelta_ui::i18n::tr;
use libdelta_ui::sound::{self, Sound};
use libdelta_ui::{
    ACCENT, ACCENT_AMBER, BORDER, CYAN, Canvas, MUTED, OK_GREEN, PANEL, PANEL_ALT, Rect, TEXT,
    Text, WARN_RED, ease_out_cubic, font, settings,
};
use vfs_core::accounts;

/// Time between two pictures while something moves.
const FRAME_MS: u32 = 40;
/// Size of a picture of an account, and of the chosen one.
const TILE: i32 = 96;
const TILE_GROWN: i32 = 116;
const GAP: i32 = 36;
const STRIP_HEIGHT: i32 = 250;
const FIELD_WIDTH: i32 = 260;
const FIELD_HEIGHT: i32 = 34;
const SHAKE_MS: u64 = 450;
const FADE_MS: u64 = 450;
/// Colors of the pictures of the accounts.
const COLORS: [u32; 5] = [ACCENT, CYAN, OK_GREEN, 0x00B4_8CFF, 0x00FF_8A5C];

#[derive(Clone, Copy, Default)]
struct Person {
    name: Text<16>,
    password: bool,
    /// How much the picture has grown, `0..=256`.
    grown: i32,
}

struct Login {
    people: [Person; accounts::MAX],
    count: usize,
    chosen: usize,
    /// The password can be typed.
    asking: bool,
    password: Text<64>,
    /// How far the password field has opened, `0..=256`.
    opened: i32,
    /// When the password was wrong.
    wrong: Option<u64>,
    /// Since when the screen fades, after logging in.
    leaving: Option<u64>,
    /// Whether things move. Off in the settings for slow computers.
    effects: bool,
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
    paint_sky(&mut Canvas::new(pixels(&mut base), width as usize), screen);
    let mut login = Login::read();
    login.effects = settings::get(&settings::load(), "effects") != Some("0");
    if login.count == 0 {
        println!("[login]  There are no accounts");
        return 1;
    }
    login.people[0].grown = 256;
    login.asking = login.people[0].password;
    login.opened = if login.asking { 256 } else { 0 };
    loop {
        let now = uptime_ms();
        login.step();
        login.draw(&mut window.canvas(), pixels(&mut base), screen, now);
        window.present();
        if let Some(start) = login.leaving
            && now >= start + FADE_MS
        {
            let _ = client::settings_changed();
            return 0;
        }
        let wait = if login.moving(now) { FRAME_MS } else { 1000 };
        window.pointer = Pointer::Arrow;
        let event = window.event_over(wait, |x, y| Pointer::hand(login.clickable(screen, x, y)));
        if let Some(event) = event {
            login.handle(event, screen);
        }
    }
}

impl Login {
    fn read() -> Self {
        let mut login = Self {
            people: [Person::default(); accounts::MAX],
            count: 0,
            chosen: 0,
            asking: false,
            password: Text::default(),
            opened: 0,
            wrong: None,
            leaving: None,
            effects: true,
        };
        if let Ok(file) = fs::read(accounts::FILE) {
            let text = core::str::from_utf8(&file).unwrap_or("");
            for account in accounts::all(text) {
                login.people[login.count] = Person {
                    name: Text::from(account.name),
                    password: account.has_password(),
                    grown: 0,
                };
                login.count += 1;
            }
        }
        login
    }

    /// Whether the next picture differs without an event.
    fn moving(&self, now: u64) -> bool {
        let growing = self.people[..self.count]
            .iter()
            .enumerate()
            .any(|(i, p)| p.grown != if i == self.chosen { 256 } else { 0 });
        let opening = self.opened != if self.asking { 256 } else { 0 };
        let shaking = self.wrong.is_some_and(|start| now < start + SHAKE_MS);
        self.effects || growing || opening || shaking || self.leaving.is_some()
    }

    /// Moves the pictures a part of the way to where they should be.
    fn step(&mut self) {
        let toward = |value: &mut i32, target: i32, effects: bool| {
            let rest = target - *value;
            *value += if effects && rest.abs() > 8 {
                rest / 3
            } else {
                rest
            };
        };
        for (i, person) in self.people[..self.count].iter_mut().enumerate() {
            toward(
                &mut person.grown,
                if i == self.chosen { 256 } else { 0 },
                self.effects,
            );
        }
        toward(
            &mut self.opened,
            if self.asking { 256 } else { 0 },
            self.effects,
        );
    }

    fn handle(&mut self, event: Event, screen: Rect) {
        if self.leaving.is_some() {
            return;
        }
        match event {
            Event::Key(KeyCode::Left, _) if self.password.is_empty() => {
                self.choose(self.chosen + self.count - 1)
            }
            Event::Key(KeyCode::Right | KeyCode::Tab, _) if self.password.is_empty() => {
                self.choose(self.chosen + 1)
            }
            Event::Key(KeyCode::Enter, _) => self.log_in(),
            Event::Key(KeyCode::Esc, _) => {
                self.password = Text::default();
                self.wrong = None;
            }
            Event::Key(KeyCode::Backspace, _) => self.password.pop(),
            Event::Key(KeyCode::Char, character) if self.asking && !character.is_control() => {
                self.password.push(character);
                self.wrong = None;
            }
            Event::Click { x, y, .. } => {
                if let Some(i) = (0..self.count).find(|i| self.tile(screen, *i).contains(x, y)) {
                    if i == self.chosen {
                        self.log_in();
                    } else {
                        self.choose(i);
                    }
                } else if self.arrow(screen).contains(x, y) {
                    self.log_in();
                } else if power_button(screen, 0).contains(x, y) {
                    let _ = client::power(POWER_CMD_REBOOT);
                } else if power_button(screen, 1).contains(x, y) {
                    let _ = client::power(POWER_CMD_SHUTDOWN);
                }
            }
            _ => {}
        }
    }

    fn choose(&mut self, index: usize) {
        self.chosen = index % self.count;
        self.asking = self.people[self.chosen].password;
        self.password = Text::default();
        self.wrong = None;
        sound::play(Sound::Menu);
    }

    fn log_in(&mut self) {
        let person = self.people[self.chosen];
        if person.password && !self.asking {
            self.asking = true;
            return;
        }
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
        let tiles = (0..self.count).any(|i| self.tile(screen, i).contains(x, y));
        let power = (0..2).any(|i| power_button(screen, i).contains(x, y));
        tiles || power || (self.asking && self.arrow(screen).contains(x, y))
    }

    /// The glass band across the middle of the screen.
    fn strip(screen: Rect) -> Rect {
        Rect::new(0, screen.h / 2 - STRIP_HEIGHT / 2, screen.w, STRIP_HEIGHT)
    }

    /// Picture of account `index`, which grows when it is chosen.
    fn tile(&self, screen: Rect, index: usize) -> Rect {
        let count = self.count as i32;
        let all = count * TILE + (count - 1) * GAP + (TILE_GROWN - TILE);
        let strip = Self::strip(screen);
        let mut x = (screen.w - all) / 2;
        for person in &self.people[..index] {
            x += TILE + GAP + (TILE_GROWN - TILE) * person.grown / 256;
        }
        let size = TILE + (TILE_GROWN - TILE) * self.people[index].grown / 256;
        let middle = strip.y + 30 + TILE_GROWN / 2;
        Rect::new(x, middle - size / 2, size, size)
    }

    fn field(&self, screen: Rect, now: u64) -> Rect {
        let tile = self.tile(screen, self.chosen);
        let width = FIELD_WIDTH * ease_out_cubic((self.opened as u32) << 8) as i32 / 65536;
        let shake = match self.wrong {
            Some(start) if now < start + SHAKE_MS => {
                let t = (now - start) as i32;
                let left = SHAKE_MS as i32 - t;
                sine(t * 6) * 12 * left / SHAKE_MS as i32 / 256
            }
            _ => 0,
        };
        let middle = tile.x + tile.w / 2 + shake;
        Rect::new(
            middle - width / 2,
            tile.y + tile.h + 36,
            width,
            FIELD_HEIGHT,
        )
    }

    fn arrow(&self, screen: Rect) -> Rect {
        let field = self.field(screen, 0);
        Rect::new(
            field.x + field.w - FIELD_HEIGHT,
            field.y,
            FIELD_HEIGHT,
            FIELD_HEIGHT,
        )
    }

    fn draw(&self, canvas: &mut Canvas, base: &[u32], screen: Rect, now: u64) {
        canvas.restore(screen, base);
        let time = if self.effects { now } else { 0 };
        let strip = Self::strip(screen);
        bands(canvas, screen, time);
        // The glass band with a thin light at both edges.
        canvas.tint(strip, PANEL, 150);
        canvas.tint(Rect::new(0, strip.y, screen.w, 1), ACCENT_AMBER, 110);
        canvas.tint(
            Rect::new(0, strip.y + strip.h - 1, screen.w, 1),
            ACCENT_AMBER,
            60,
        );
        canvas.tint(Rect::new(0, strip.y + 1, screen.w, 18), 0x00FF_FFFF, 8);

        canvas.text(&font::TITLE, 32, 30, "★", ACCENT);
        canvas.text(&font::TITLE, 62, 30, "Hollow Star OS", TEXT);
        if let Some(time) = clock() {
            let mut text = Text::<8>::default();
            for (i, part) in [time.hour, time.minute].into_iter().enumerate() {
                if i > 0 {
                    text.push(':');
                }
                text.push(char::from(b'0' + part / 10));
                text.push(char::from(b'0' + part % 10));
            }
            let x = screen.w - 32 - font::CLOCK.width(&text);
            canvas.text(&font::CLOCK, x, 26, &text, TEXT);
        }
        let question = tr("Choose your account", "Wybierz swoje konto");
        let above = Rect::new(0, strip.y - 44, screen.w, 20);
        canvas.text_centered(&font::TITLE, above, question, TEXT);

        for i in 0..self.count {
            self.draw_person(canvas, screen, i);
        }
        if self.opened > 0 {
            self.draw_field(canvas, screen, now);
        }
        for i in 0..2 {
            let area = power_button(screen, i);
            canvas.rounded(area, 8, PANEL_ALT, 170);
            canvas.outline(area, 8, BORDER);
            let label = match i {
                0 => tr("Restart", "Uruchom ponownie"),
                _ => tr("Switch off", "Wyłącz"),
            };
            canvas.text_centered(&font::TEXT, area, label, TEXT);
        }
        let keys = tr(
            "[←/→] Account   [Enter] Log in",
            "[←/→] Konto   [Enter] Zaloguj",
        );
        canvas.text(&font::TEXT, 32, screen.h - 38, keys, MUTED);
        if let Some(start) = self.leaving {
            let part = ((now - start) * 255 / FADE_MS).min(255) as u8;
            canvas.tint(screen, 0, part);
        }
    }

    fn draw_person(&self, canvas: &mut Canvas, screen: Rect, index: usize) {
        let person = &self.people[index];
        let area = self.tile(screen, index);
        let chosen = index == self.chosen;
        let color = COLORS[person.name.bytes().map(usize::from).sum::<usize>() % COLORS.len()];
        // A glow around the chosen one.
        if person.grown > 0 {
            for ring in 1..=6 {
                let glow = Rect::new(
                    area.x - ring,
                    area.y - ring,
                    area.w + 2 * ring,
                    area.h + 2 * ring,
                );
                let alpha = (person.grown * (7 - ring) / 256 * 6) as u8;
                canvas.rounded(glow, 18 + ring, ACCENT_AMBER, alpha);
            }
        }
        canvas.rounded(area, 18, PANEL_ALT, 255);
        let inner = Rect::new(area.x + 6, area.y + 6, area.w - 12, area.h - 12);
        canvas.rounded(inner, 14, color, 70 + (person.grown / 3) as u8);
        canvas.outline(area, 18, if chosen { ACCENT } else { BORDER });
        let mut letter = [0; 4];
        let first = person
            .name
            .chars()
            .next()
            .unwrap_or('?')
            .to_ascii_uppercase();
        canvas.text_centered(&font::TITLE, inner, first.encode_utf8(&mut letter), TEXT);
        let name = Rect::new(area.x - GAP / 2, area.y + area.h + 8, area.w + GAP, 18);
        let font = if chosen { &font::BOLD } else { &font::TEXT };
        canvas.text_centered(font, name, &person.name, if chosen { TEXT } else { MUTED });
    }

    fn draw_field(&self, canvas: &mut Canvas, screen: Rect, now: u64) {
        let field = self.field(screen, now);
        let wrong = self.wrong.is_some();
        canvas.rounded(field, 10, PANEL, 235);
        canvas.outline(field, 10, if wrong { WARN_RED } else { ACCENT });
        if self.opened < 200 {
            return;
        }
        let saved = canvas.clip();
        canvas.set_clip(Rect::new(
            field.x + 12,
            field.y,
            field.w - FIELD_HEIGHT - 12,
            field.h,
        ));
        let y = field.y + (field.h - font::TEXT.capitals) / 2;
        if self.password.is_empty() {
            let hint = match wrong {
                true => tr("Wrong password", "Złe hasło"),
                false => tr("Password", "Hasło"),
            };
            canvas.text(
                &font::TEXT,
                field.x + 12,
                y,
                hint,
                if wrong { WARN_RED } else { MUTED },
            );
        } else {
            let mut dots = Text::<64>::default();
            for _ in self.password.chars() {
                dots.push('•');
            }
            let end = canvas.text(&font::BOLD, field.x + 12, y, &dots, TEXT);
            canvas.fill(
                Rect::new(end + 2, y - 2, 2, font::TEXT.capitals + 4),
                ACCENT,
            );
        }
        canvas.set_clip(saved);
        let arrow = Rect::new(
            field.x + field.w - FIELD_HEIGHT,
            field.y,
            FIELD_HEIGHT,
            field.h,
        );
        canvas.rounded(
            Rect::new(arrow.x + 4, arrow.y + 4, arrow.w - 8, arrow.h - 8),
            8,
            ACCENT,
            255,
        );
        canvas.text_centered(&font::BOLD, arrow, "→", PANEL);
    }
}

fn power_button(screen: Rect, index: i32) -> Rect {
    let width = 150;
    let x = screen.w - 32 - (2 - index) * (width + 12) + 12;
    Rect::new(x, screen.h - 50, width, 32)
}

/// The sky: dark blue at the top, a little lighter below.
fn paint_sky(canvas: &mut Canvas, screen: Rect) {
    const TOP: u32 = 0x000A_101C;
    const BOTTOM: u32 = 0x001A_2640;
    for row in 0..screen.h {
        let t = (row * 255 / screen.h.max(1)) as u8;
        let color = libdelta_ui::lerp_color(TOP, BOTTOM, t);
        canvas.fill(Rect::new(0, row, screen.w, 1), color);
    }
}

/// Soft bands of light that wave slowly across the screen.
fn bands(canvas: &mut Canvas, screen: Rect, now: u64) {
    // Height in parts of the screen, color, speed and wave length.
    const BANDS: [(i32, u32, i32, i32); 3] = [
        (340, CYAN, 7, 3),
        (620, ACCENT, -5, 2),
        (820, 0x0070_90FF, 4, 4),
    ];
    let time = (now / 8) as i32;
    for (place, color, speed, waves) in BANDS {
        let middle = screen.h * place / 1000;
        let phase = time * speed / 4;
        let step = 4;
        for x in (0..screen.w).step_by(step) {
            let angle = x * 1024 * waves / screen.w.max(1) / 2 + phase;
            let wave =
                sine(angle) * screen.h / 14 + sine(angle * 3 / 2 + phase / 2) * screen.h / 40;
            let y = middle + wave / 256;
            for (height, alpha) in [(90, 7), (46, 9), (14, 14)] {
                let column = Rect::new(x, y - height / 2, step as i32, height);
                canvas.tint(column, color, alpha);
            }
        }
    }
}

/// Sine of `angle` (1024 for a whole circle) times 256.
fn sine(angle: i32) -> i32 {
    let angle = angle.rem_euclid(1024);
    let (half, sign) = if angle < 512 {
        (angle, 1)
    } else {
        (angle - 512, -1)
    };
    // Bhaskara's approximation on the half circle 0..512.
    let product = half * (512 - half);
    sign * 256 * 4 * product / (5 * 512 * 512 / 4 - product)
}
