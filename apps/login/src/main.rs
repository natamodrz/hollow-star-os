#![no_std]
#![no_main]

//! The login screen. With the Aurora theme, rays of light sway behind a glass frame with a light
//! panel. With the classic one, stars twinkle behind a dark card with a clock. The panel lists the
//! accounts; the chosen one takes the place of the list and asks for its password, and its
//! wallpaper appears.

mod glass;
mod look;

use core::cell::Cell;
use glass::Overlay;

use libdelta::delta_abi::{
    ClockPacket, GUARDIAN_WAIT, GUARDIAN_WRONG, KeyCode, POWER_CMD_REBOOT, POWER_CMD_SHUTDOWN,
    errno,
};
use libdelta::{Shm, clock, fs, guardian, println, uptime_ms};
use libdelta_ui::accounts::{People, login_settings, people};
use libdelta_ui::aurora::{self, Look, blend, sine};
use libdelta_ui::client::{self, Event, Pointer, Window, pixels};
use libdelta_ui::sound::{self, Sound};
use libdelta_ui::wallpaper::{self, Movement, Picture};
use libdelta_ui::{Canvas, Rect, Text, ease_in_out_quad, settings, theme};
use look::ROW;
use vfs_core::accounts::MAX;

/// Time between two pictures while something moves: about 30 a second, and 15 when only the rays
/// do.
const FRAME_MS: u64 = 28;
const IDLE_MS: u64 = 66;
/// How long the screen takes to appear, to shake after a wrong password, and from logging in to
/// the desktop.
const INTRO_MS: u64 = 1100;
const SHAKE_MS: u64 = 500;
const LEAVE_MS: u64 = 2300;
/// After logging in: when the first words appear, how long each is shown, and how long the star
/// takes to vanish.
const WORDS_MS: u64 = 500;
const WORD_MS: u64 = 480;
const VANISH_MS: u64 = 380;
/// From logging in to an account whose programs are still running.
const RETURN_MS: u64 = 750;
/// How long the wallpaper of an account takes to appear.
const SCENE_MS: i32 = 550;

pub struct Login {
    people: People,
    /// Accounts whose programs are still running.
    online: [bool; MAX],
    /// The account that has locked the screen, if it has.
    locked: Option<usize>,
    chosen: usize,
    password: Text<64>,
    /// The chosen account has taken the place of the list, and how far, `0..=256`.
    open: bool,
    opened: i32,
    /// How far the list is scrolled, and where that goes, and where its mark is, seen from the
    /// first row. In sixteenths of a pixel.
    scrolled: i32,
    scroll: i32,
    marked: i32,
    /// Chosen entry of the menu that switches the computer off, while it is open.
    menu: Option<usize>,
    /// When the password was wrong.
    wrong: Option<u64>,
    /// Seconds until Guardian looks at the next one, after too many wrong ones.
    waits: u32,
    /// When the screen appeared, and since when it fades after logging in.
    started: u64,
    leaving: Option<u64>,
    /// Whether things move. Off in the settings for slow computers.
    effects: bool,
    glass: Overlay,
    star: Overlay,
    /// What is behind everything, and the stars that twinkle there.
    base: Picture,
    sky: Movement,
    time: Option<ClockPacket>,
    tz: Text<32>,
    /// What the frame covers, while it vanishes.
    below: Shm,
    /// An account was picked, so that its wallpaper is wanted.
    picked: bool,
    /// Wallpaper of the account `painted`, and how much of it is seen, `0..=256`.
    wallpaper: Shm,
    painted: Option<usize>,
    picture: Picture,
    scene: i32,
    /// The account that has just used the desktop, until its wallpaper is painted.
    desktop: Option<usize>,
    /// The computer is switched off or the user is logged out (0) and only words are shown: 1
    /// restarts, 2 switches off, and 3 says that the user must do that.
    farewell: Option<u64>,
    /// The star was there before.
    continued: bool,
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
    let mut screen = Rect::new(0, 0, width, height);
    let mut before = None;
    loop {
        match show(&mut window, &mut screen, before) {
            Ok(wallpaper) => before = Some(wallpaper),
            Err(code) => return code,
        }
    }
}

/// Shows the accounts, or words while the computer is switched off or the user is logged out.
/// Returns whether the wallpaper of an account is on the screen when the desktop wants the other
/// one, or the exit code as an error. `before`: the same about what was shown before, if there was
/// something.
fn show(
    window: &mut Window,
    area: &mut Rect,
    before: Option<bool>,
) -> core::result::Result<bool, usize> {
    let screen = *area;
    let (width, height) = (screen.w, screen.h);
    let Ok(mut base) = Shm::new((width * height * 4) as usize) else {
        return Err(1);
    };
    let size = (width * height) as usize;
    // The desktop tells who has locked the screen.
    let purpose = Window::purpose().unwrap_or_default();
    let (kind, locked) = purpose;
    let farewell = (&*locked == "farewell").then_some(kind);
    let locked = if farewell.is_some() {
        Text::default()
    } else {
        locked
    };
    let shared = settings::load();
    let settings = login_settings(&locked);
    let behind = Picture::of_login(&settings);
    let is_aurora = behind != Picture::Night;
    let effects = settings::get(&settings, "effects") != Some("0");
    theme::set_aurora(false);
    theme::set_scheme(0);
    let mut painted = Canvas::new(&mut pixels(&mut base)[..size], width as usize);
    match is_aurora {
        true => aurora::paint(&mut painted, screen, Look::default()),
        false => behind.draw(&mut painted, screen),
    }
    let (Ok(below), Ok(wallpaper)) = (Shm::new(size * 4), Shm::new(size * 4)) else {
        return Err(1);
    };
    let (w, h) = look::FRAME;
    let colors = look::Colors::of(is_aurora);
    let (Ok(glass), Ok(star)) = (glass::frame(w, h), glass::star(colors.star)) else {
        return Err(1);
    };
    let sky = match effects && !is_aurora {
        true => Movement::new("wallpaper=stars\n", screen),
        false => Movement::NONE,
    };
    let mut login = Login {
        people: people(),
        online: [false; MAX],
        locked: None,
        chosen: 0,
        password: Text::default(),
        open: false,
        opened: 0,
        scrolled: 0,
        scroll: 0,
        marked: 0,
        menu: None,
        wrong: None,
        waits: 0,
        started: uptime_ms(),
        leaving: None,
        effects,
        glass,
        star,
        base: behind,
        sky,
        time: None,
        tz: Text::from(settings::timezone(&settings)),
        below,
        picked: false,
        wallpaper,
        painted: None,
        picture: behind,
        scene: 0,
        desktop: None,
        farewell,
        continued: before.is_some(),
    };
    if login.people.count == 0 && farewell.is_none() {
        println!("[login]  There are no accounts");
        return Err(1);
    }
    // The farewell after work has the wallpaper of the desktop, which vanishes before the accounts
    // come. Whoever switches the computer off on the login screen only sees that one.
    if before.unwrap_or(farewell.is_some()) {
        // Until the account is logged out, the settings are its own and do not tell its name.
        let session = fs::read_part("/proc/session", 0, 128);
        let session = session.as_deref().map(core::str::from_utf8);
        let session = session.ok().and_then(Result::ok).unwrap_or("");
        let last = match session.split_whitespace().next() {
            Some(name) => name,
            None => settings::get(&shared, "last_account").unwrap_or(""),
        };
        login.desktop = login.people.iter().position(|p| *p.name == *last);
    }
    // A single account needs no list.
    if login.people.count == 1 {
        (login.open, login.opened) = (true, 256);
    }
    let logins = fs::read_part("/proc/logins", 0, 1024);
    let logins = logins.as_deref().map(core::str::from_utf8);
    if let Ok(Ok(names)) = logins {
        for name in names.lines() {
            if let Some(index) = login.people.iter().position(|p| &*p.name == name) {
                login.online[index] = true;
            }
        }
    }
    login.locked = login.people.iter().position(|p| *p.name == *locked);
    if let Some(index) = login.locked {
        login.choose_quietly(index);
        (login.open, login.opened, login.picked) = (true, 256, true);
    }
    let mut last = uptime_ms();
    let mut was_settled = false;
    let mut last_blink = false;
    let place = Cell::new((-1, -1));
    loop {
        let now = uptime_ms();
        login.prepare(screen);
        login.step(now, now - last);
        last = now;
        login.draw(&mut window.canvas(), pixels(&mut base), screen, now);
        // While only the rays move, nothing changes below the horizon and the glass — except when
        // the password caret blinks or the user typed/clicked inside the glass panel.
        let blink = login.open && login.needs_password() && (now / 530).is_multiple_of(2);
        if blink != last_blink {
            last_blink = blink;
            was_settled = false;
        }
        let settled = login.settled(now);
        if settled && was_settled && login.is_aurora() {
            window.present_part(look::Layout::new(&login, screen, now).lively(screen));
        } else {
            window.present();
        }
        was_settled = settled;
        if let Some(start) = login.leaving
            && (now >= start + login.leave_ms() || !login.effects)
        {
            let _ = client::settings_changed();
            return Err(0);
        }
        let spent = uptime_ms() - now;
        let frame = if settled { IDLE_MS } else { FRAME_MS };
        let wait = match login.moving(now) {
            true => frame.saturating_sub(spent).max(5),
            false => 1000,
        };
        // What is below the pointer may have changed since it moved.
        let (x, y) = place.get();
        window.pointer = Pointer::hand(login.clickable(screen, x, y));
        let event = window.event_over(wait as u32, |x, y| {
            place.set((x, y));
            Pointer::hand(login.clickable(screen, x, y))
        });
        if let Some(event) = event {
            // The screen of a virtual machine has another size: all pictures are made again.
            if let Event::Resize { width, height } = event {
                *area = Rect::new(0, 0, width, height);
                return match login.leaving {
                    Some(_) => {
                        let _ = client::settings_changed();
                        Err(0)
                    }
                    None => Ok(login.scene > 0),
                };
            }
            if matches!(event, Event::Settings)
                && login.leaving.is_none()
                && Window::purpose().is_ok_and(|new| (new.0, &*new.1) != (purpose.0, &*purpose.1))
            {
                return Ok(login.scene > 0);
            }
            login.handle(event, screen);
            was_settled = false;
        }
    }
}

impl Login {
    fn is_aurora(&self) -> bool {
        self.base != Picture::Night
    }

    /// Whether the chosen account is logged in already, with its programs.
    fn is_back(&self) -> bool {
        self.online[self.chosen]
    }

    /// From logging in to the desktop.
    fn leave_ms(&self) -> u64 {
        if self.is_back() { RETURN_MS } else { LEAVE_MS }
    }

    fn needs_password(&self) -> bool {
        self.people.all[self.chosen].password
    }

    /// Whether the next picture differs without an event.
    fn moving(&self, now: u64) -> bool {
        self.effects || !self.settled(now)
    }

    /// Whether only the rays move.
    fn settled(&self, now: u64) -> bool {
        let opened = self.opened == if self.open { 256 } else { 0 };
        let list = self.scrolled == self.scroll && self.marked == self.mark();
        let intro = self.effects && now < self.started + INTRO_MS;
        let shaking = self.wrong.is_some_and(|start| now < start + SHAKE_MS);
        let scene = self.scene == self.wanted_scene(now);
        opened && list && scene && !intro && !shaking && self.leaving.is_none()
    }

    /// Paints the wallpaper of the picked account, or of the desktop that was just left, when it is
    /// needed for the first time.
    fn prepare(&mut self, screen: Rect) {
        let index = match self.desktop.take() {
            Some(index) => {
                self.scene = 256;
                index
            }
            None if self.picked && self.painted != Some(self.chosen) => {
                self.scene = 0;
                self.chosen
            }
            None => return,
        };
        self.painted = Some(index);
        let mut path = Text::<96>::default();
        for part in ["/user/", &self.people.all[index].name, "/config/"] {
            path.push_str(part);
        }
        let mut image = path;
        image.push_str("wallpaper");
        path.push_str("os.cfg");
        // Accounts that have never logged in have no settings yet.
        let file = fs::read(&path);
        let text = file.as_deref().map(core::str::from_utf8);
        self.picture = match text {
            Ok(Ok(text)) => Picture::new(text),
            _ => Picture::Night,
        };
        let size = (screen.w * screen.h) as usize;
        let pixels = &mut pixels(&mut self.wallpaper)[..size];
        let mut canvas = Canvas::new(pixels, screen.w as usize);
        if matches!(self.picture, Picture::File(_)) {
            if wallpaper::file::draw(&image, &mut canvas, screen).is_ok() {
                return;
            }
            self.picture = Picture::Night;
        }
        self.picture.draw(&mut canvas, screen);
    }

    /// What is behind the login screen goes on moving until the desktop comes. Other wallpapers
    /// appear at once.
    fn wanted_scene(&self, now: u64) -> i32 {
        let vanishes = self
            .leaving
            .is_some_and(|start| now + VANISH_MS + 200 >= start + self.leave_ms());
        let wanted = match self.farewell {
            // It stays as the desktop was, also with the same picture in another color.
            Some(_) => self.painted.is_some(),
            None => self.picked && (self.picture != self.base || vanishes),
        };
        match wanted {
            true => 256,
            false => 0,
        }
    }

    /// Where the mark of the chosen row belongs.
    fn mark(&self) -> i32 {
        self.chosen as i32 * ROW * 16
    }

    /// How many pixels the list can be scrolled in a panel of this height.
    fn furthest(&self, height: i32) -> i32 {
        (self.people.count as i32 * ROW - height).max(0)
    }

    fn can_cancel(&self) -> bool {
        let list = self.open && self.people.count > 1;
        list || !self.password.is_empty() || self.menu.is_some()
    }

    /// Moves everything a part of the way to where it should be, by the time that passed.
    fn step(&mut self, now: u64, ms: u64) {
        if !self.is_aurora() {
            self.sky.step(now);
            if self.time.is_none() || now / 1000 != now.saturating_sub(ms) / 1000 {
                self.time = clock().map(|t| settings::local_time(t, &self.tz));
            }
        }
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
        toward(&mut self.opened, if self.open { 256 } else { 0 });
        let (scroll, mark) = (self.scroll, self.mark());
        toward(&mut self.scrolled, scroll);
        toward(&mut self.marked, mark);
        // The wallpaper takes longer, and goes the same way all the time.
        let (scene, wanted) = (self.scene, self.wanted_scene(now));
        let way = if self.effects {
            (ms as i32 * 256 / SCENE_MS).max(1)
        } else {
            256
        };
        self.scene = scene + (wanted - scene).clamp(-way, way);
    }

    fn handle(&mut self, event: Event, screen: Rect) {
        if self.leaving.is_some() || self.farewell.is_some() {
            return;
        }
        let count = self.people.count;
        if let Some(entry) = self.menu {
            return self.handle_menu(event, entry, screen);
        }
        match event {
            Event::Key(KeyCode::F2, _) => self.menu = Some(0),
            Event::Key(KeyCode::Esc, _) => self.cancel(),
            Event::Key(KeyCode::Enter, _) => self.enter(),
            Event::Key(KeyCode::Backspace, _) => self.password.pop(),
            Event::Key(KeyCode::Up | KeyCode::Left, _) if !self.open => {
                self.choose(self.chosen.saturating_sub(1))
            }
            Event::Key(KeyCode::Down | KeyCode::Right, _) if !self.open => {
                self.choose((self.chosen + 1).min(count - 1))
            }
            Event::Key(KeyCode::Tab, _) if !self.open => self.choose((self.chosen + 1) % count),
            Event::Key(KeyCode::Char, character)
                if self.needs_password() && !character.is_control() =>
            {
                self.open = true;
                self.picked = true;
                self.password.push(character);
                self.wrong = None;
            }
            Event::Scroll(steps) if !self.open => {
                let furthest = self.furthest(look::panel_height(self.is_aurora()));
                let scroll = self.scroll - i32::from(steps) * ROW * 16;
                self.scroll = scroll.clamp(0, furthest * 16);
            }
            Event::Click { x, y, .. } => {
                let layout = look::Layout::new(self, screen, uptime_ms());
                if layout.word(0).contains(x, y) {
                    self.menu = Some(0);
                    sound::play(Sound::Menu);
                } else if layout.word(1).contains(x, y) {
                    self.cancel();
                } else if let Some(index) = self.row_at(&layout, x, y) {
                    self.choose(index);
                    self.enter();
                } else if self.button_at(&layout, x, y) {
                    self.log_in();
                } else if self.open && layout.picture.contains(x, y) {
                    self.picked = true;
                }
            }
            _ => {}
        }
    }

    /// The small menu: switches the computer off or restarts it.
    fn handle_menu(&mut self, event: Event, entry: usize, screen: Rect) {
        let chosen = match event {
            Event::Key(KeyCode::Up | KeyCode::Down | KeyCode::Tab, _) => {
                self.menu = Some((entry + 1) % look::ENTRIES);
                return;
            }
            Event::Key(KeyCode::Enter, _) => Some(entry),
            Event::Key(KeyCode::Esc | KeyCode::F2, _) => None,
            Event::Click { x, y, .. } => {
                let layout = look::Layout::new(self, screen, uptime_ms());
                (0..look::ENTRIES).find(|i| layout.entry(*i).contains(x, y))
            }
            _ => return,
        };
        self.menu = None;
        if let Some(entry) = chosen {
            let _ = client::power([POWER_CMD_SHUTDOWN, POWER_CMD_REBOOT][entry]);
        }
    }

    /// The account in the list at a point.
    fn row_at(&self, layout: &look::Layout, x: i32, y: i32) -> Option<usize> {
        if self.open || !layout.panel.contains(x, y) {
            return None;
        }
        (0..self.people.count).find(|i| layout.row(self, *i).contains(x, y))
    }

    /// Whether a point logs in: the round button, or the picture without a password.
    fn button_at(&self, layout: &look::Layout, x: i32, y: i32) -> bool {
        let area = match self.needs_password() {
            true => layout.button,
            false => layout.picture,
        };
        self.open && area.contains(x, y)
    }

    /// Opens the chosen account, or logs in when nothing is left to ask.
    fn enter(&mut self) {
        self.picked = true;
        if self.open || !self.needs_password() {
            return self.log_in();
        }
        self.open = true;
        sound::play(Sound::Menu);
    }

    /// Forgets what was typed and goes back to the list.
    fn cancel(&mut self) {
        self.password = Text::default();
        self.wrong = None;
        self.open = self.people.count == 1;
        self.picked = false;
    }

    fn choose(&mut self, index: usize) {
        if index != self.chosen {
            self.password = Text::default();
            self.wrong = None;
            sound::play(Sound::Menu);
        }
        self.choose_quietly(index);
    }

    fn choose_quietly(&mut self, index: usize) {
        self.chosen = index;
        // The whole row can be seen.
        let height = look::panel_height(self.is_aurora());
        let top = index as i32 * ROW;
        let least = (top + ROW - height).max(0) * 16;
        self.scroll = self.scroll.clamp(least, top * 16);
    }

    /// Logs in after Guardian has checked the password, which slows down guessing. The file server
    /// checks it too.
    fn confirm(&mut self, name: &str) -> libdelta::Result<()> {
        match guardian::confirm(name, &self.password) {
            Ok(reply) if reply.code == GUARDIAN_WRONG => Err(errno::EACCES),
            Ok(reply) if reply.code == GUARDIAN_WAIT => {
                self.waits = reply.number().div_ceil(1000);
                Err(errno::EACCES)
            }
            // Nobody is locked out if Guardian does not run.
            _ => fs::log_in(name, &self.password),
        }
    }

    fn log_in(&mut self) {
        let person = self.people.all[self.chosen];
        keep_last(&person.name);
        self.waits = 0;
        match self.confirm(&person.name) {
            Ok(()) => {
                // With the volume and the sounds of this account.
                sound::settings_changed();
                sound::play(Sound::Logon);
                self.open = true;
                self.picked = true;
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
        if self.farewell.is_some() {
            return false;
        }
        let layout = look::Layout::new(self, screen, uptime_ms());
        if self.menu.is_some() {
            return (0..look::ENTRIES).any(|i| layout.entry(i).contains(x, y));
        }
        let word =
            layout.word(0).contains(x, y) || (self.can_cancel() && layout.word(1).contains(x, y));
        word || self.row_at(&layout, x, y).is_some() || self.button_at(&layout, x, y)
    }

    /// How far something is, `0..=256`, eased, that begins `from` ms after `start` and takes
    /// `length` ms.
    fn part(&self, now: u64, start: u64, from: u64, length: u64) -> i32 {
        if !self.effects {
            return 256;
        }
        let gone = now.saturating_sub(start + from).min(length);
        (ease_in_out_quad((gone * 65536 / length) as u32) >> 8) as i32
    }

    /// How far the frame has appeared, `0..=256`.
    fn shown(&self, now: u64) -> i32 {
        if self.farewell.is_some() {
            return 0;
        }
        self.part(now, self.started, 550, INTRO_MS - 550)
    }

    /// How far the star is on its way from the middle of the screen to its place above the frame.
    fn risen(&self, now: u64) -> i32 {
        match self.leaving {
            _ if self.farewell.is_some() => 0,
            Some(start) => 256 - self.part(now, start, 100, 450),
            None => self.part(now, self.started, 350, 600),
        }
    }

    /// How much of the star is seen, `0..=256`.
    fn star_seen(&self, now: u64) -> i32 {
        match self.leaving {
            Some(start) => 256 - self.part(now, start, self.leave_ms() - VANISH_MS, VANISH_MS - 50),
            None if self.continued => 256,
            None => self.part(now, self.started, 0, 250),
        }
    }

    /// Which words are below the star after logging in.
    fn stage(&self, now: u64) -> Option<usize> {
        let gone = now.checked_sub(self.leaving? + WORDS_MS)?;
        if self.is_back() {
            return None;
        }
        Some(((gone / WORD_MS) as usize).min(2))
    }

    /// Sideways movement of the password field after a wrong password.
    fn shake(&self, now: u64) -> i32 {
        match self.wrong {
            Some(start) if now < start + SHAKE_MS && self.effects => {
                let t = (now - start) as i32;
                let left = SHAKE_MS as i32 - t;
                sine(t * 7) * 14 * left / SHAKE_MS as i32 / 256
            }
            _ => 0,
        }
    }

    /// How far the frame has vanished after logging in, `0..=256`. The greeting is seen first.
    fn left(&self, now: u64) -> i32 {
        self.leaving
            .map_or(0, |start| self.part(now, start, 0, 300))
    }

    fn draw(&mut self, canvas: &mut Canvas, base: &[u32], screen: Rect, now: u64) {
        if self.scene < 256 {
            canvas.restore(screen, base);
            // They start as in the picture that the desktop shows before.
            let time = if self.effects {
                now - self.started.min(now)
            } else {
                0
            };
            match self.is_aurora() {
                true => aurora::rays(canvas, screen, time, Look::default(), aurora::NOWHERE),
                false => self.sky.draw(canvas),
            }
        }
        let wallpaper = pixels(&mut self.wallpaper);
        match (ease_in_out_quad((self.scene as u32) << 8) >> 8).min(256) {
            0 => {}
            256 => canvas.restore(screen, wallpaper),
            part => {
                for (pixel, new) in canvas.pixels_mut().iter_mut().zip(wallpaper) {
                    *pixel = blend(*pixel, *new, part);
                }
            }
        }
        let layout = look::Layout::new(self, screen, now);
        look::draw(self, canvas, &layout, screen, now);
    }
}

/// The next login screen looks like the theme of this account. Nobody is logged in yet, so these
/// are the settings of the login screen.
fn keep_last(name: &str) {
    let all = settings::load();
    // The login screen has its own colors.
    theme::set_aurora(false);
    theme::set_scheme(0);
    if settings::get(&all, "last_account") != Some(name) {
        let _ = settings::save(&settings::set(&all, "last_account", name));
    }
}
