#![no_std]
#![no_main]

//! Plays WAV files of any length.

mod track;

use core::fmt::Write;

use libdelta::delta_abi::KeyCode;
use libdelta::{fs, println};
use libdelta_ui::client::{Event, MenuBar, Window};
use libdelta_ui::i18n::tr;
use libdelta_ui::{
    ACCENT, ACCENT_AMBER, BG, BORDER, Canvas, MUTED, PANEL, PANEL_ALT, Rect, TEXT, Text, font,
    icons,
};
use track::Track;

const WIDTH: i32 = 420;
const HEIGHT: i32 = 380;
const EDGE: i32 = 16;
const LIST: i32 = 128;
const ROW: i32 = 26;
const ROWS: usize = 8;
const MAX_FILES: usize = 64;
/// Searched without a chosen file.
const FOLDERS: [&str; 2] = ["/user/music", "/user/desktop"];

type Name = Text<60>;

struct Player {
    folder: Text<64>,
    files: [Name; MAX_FILES],
    count: usize,
    selected: usize,
    /// Number of the open file, and the file.
    track: Option<(usize, Track)>,
    failed: bool,
}

impl Player {
    fn new(path: &str) -> Self {
        let mut player = Self {
            folder: Text::default(),
            files: [Name::default(); MAX_FILES],
            count: 0,
            selected: 0,
            track: None,
            failed: false,
        };
        if let Some((folder, name)) = path.rsplit_once('/') {
            player.read_folder(folder);
            let files = &player.files[..player.count];
            if let Some(index) = files.iter().position(|file| **file == *name) {
                player.start(index);
            }
        } else {
            for folder in FOLDERS {
                if player.count == 0 {
                    player.read_folder(folder);
                }
            }
        }
        player
    }

    fn read_folder(&mut self, folder: &str) {
        self.folder = Text::from(folder);
        let list = fs::list(folder);
        let text = list.as_deref().map_or(Ok(""), core::str::from_utf8);
        for line in text.unwrap_or("").lines() {
            let name = line.split_once(']').map_or("", |part| part.1.trim_start());
            let name = name.rsplit_once(" (").map_or(name, |part| part.0);
            if is_sound(name) && self.count < MAX_FILES {
                self.files[self.count] = Name::from(name);
                self.count += 1;
            }
        }
    }

    fn start(&mut self, index: usize) {
        self.track = None;
        self.selected = index;
        let mut path = Text::<128>::default();
        let _ = write!(path, "{}/{}", &*self.folder, &*self.files[index]);
        let track = Track::open(&path).and_then(|mut track| track.play().map(|()| track));
        self.failed = track.is_err();
        self.track = track.ok().map(|track| (index, track));
    }

    /// Plays or pauses.
    fn toggle(&mut self) {
        match &mut self.track {
            Some((_, track)) if track.plays() => track.pause(),
            Some((_, track)) => self.failed = track.play().is_err(),
            None if self.count > 0 => self.start(self.selected),
            None => {}
        }
    }

    /// Starts the next file or, with -1, the one before.
    fn skip(&mut self, by: isize) {
        let current = self.track.as_ref().map_or(self.selected, |track| track.0);
        if let Some(next) = current.checked_add_signed(by).filter(|i| *i < self.count) {
            self.start(next);
        }
    }

    fn tick(&mut self) {
        if let Some((_, track)) = &mut self.track
            && track.tick()
        {
            track.pause();
            track.seek(0);
            self.skip(1);
        }
    }

    /// Number of the first file that the list shows.
    fn first(&self) -> usize {
        let last = self.count.saturating_sub(ROWS);
        self.selected.saturating_sub(ROWS / 2).min(last)
    }

    fn draw(&self, canvas: &mut Canvas) {
        canvas.fill(canvas.clip(), BG);
        let (title, at, length, plays) = match &self.track {
            Some((index, track)) => {
                let title = font::BOLD.shorten(&self.files[*index], WIDTH - 2 * EDGE);
                (title, track.position(), track.length(), track.plays())
            }
            None if self.failed => {
                let text = tr(
                    "This file cannot be played",
                    "Tego pliku nie da się odtworzyć",
                );
                (Text::from(text), 0, 0, false)
            }
            None => (
                Text::from(tr("Nothing is playing", "Nic nie gra")),
                0,
                0,
                false,
            ),
        };
        canvas.text(&font::BOLD, EDGE, 16, &title, TEXT);
        let bar = bar();
        canvas.rounded(bar, 3, PANEL_ALT, 255);
        let done = (bar.w as u64 * at).checked_div(length).unwrap_or(0) as i32;
        if done > 0 {
            canvas.rounded(Rect::new(bar.x, bar.y, done.max(6), bar.h), 3, ACCENT, 255);
            canvas.rounded(
                Rect::new(bar.x + done - 6, bar.y - 3, 12, 12),
                6,
                ACCENT_AMBER,
                255,
            );
        }
        let mut time = Text::<32>::default();
        let (at, length) = (at / 1000, length / 1000);
        let _ = write!(
            time,
            "{}:{:02} / {}:{:02}",
            at / 60,
            at % 60,
            length / 60,
            length % 60
        );
        canvas.text(&font::TEXT, EDGE, 84, &time, MUTED);
        let play = if plays { &icons::PAUSE } else { &icons::PLAY };
        for (i, icon) in [&icons::PREVIOUS, play, &icons::NEXT]
            .into_iter()
            .enumerate()
        {
            let area = button(i);
            canvas.rounded(area, 8, PANEL_ALT, 255);
            canvas.outline(area, 8, if i == 1 { ACCENT } else { BORDER });
            canvas.icon(
                icon,
                area.x + (area.w - 24) / 2,
                area.y + (area.h - 24) / 2,
                24,
            );
        }

        let list = Rect::new(EDGE, LIST, WIDTH - 2 * EDGE, ROWS as i32 * ROW + 8);
        canvas.rounded(list, 8, PANEL, 255);
        canvas.outline(list, 8, BORDER);
        if self.count == 0 {
            let text = tr(
                "No WAV files in /user/music or on the desktop",
                "Brak plików WAV w /user/music i na pulpicie",
            );
            canvas.text_centered(&font::TEXT, list, text, MUTED);
        }
        for i in self.first()..self.count.min(self.first() + ROWS) {
            let area = row(i - self.first());
            if i == self.selected {
                canvas.rounded(area, 5, PANEL_ALT, 255);
            }
            let current = self.track.as_ref().is_some_and(|track| track.0 == i);
            let color = if current { ACCENT_AMBER } else { TEXT };
            let name = font::TEXT.shorten(&self.files[i], area.w - 20);
            canvas.text(&font::TEXT, area.x + 10, area.y + 8, &name, color);
        }
        let hint = tr(
            "[Space] Play or pause   [Enter] Play this",
            "[Spacja] Graj lub pauza   [Enter] Graj to",
        );
        canvas.text(&font::TEXT, EDGE, HEIGHT - 22, hint, MUTED);
    }
}

fn is_sound(name: &str) -> bool {
    let ending = name.rsplit_once('.').map_or("", |part| part.1);
    ending.eq_ignore_ascii_case("wav")
}

fn bar() -> Rect {
    Rect::new(EDGE, 48, WIDTH - 2 * EDGE, 6)
}

fn button(index: usize) -> Rect {
    Rect::new(WIDTH - EDGE - (3 - index as i32) * 52 + 6, 74, 46, 36)
}

fn row(index: usize) -> Rect {
    let y = LIST + 4 + index as i32 * ROW;
    Rect::new(EDGE + 4, y, WIDTH - 2 * EDGE - 8, ROW)
}

fn menus(bar: &mut MenuBar) {
    bar.menu(tr("Playback", "Odtwarzanie"))
        .item(
            tr("Play or pause\tSpace", "Graj lub pauza\tSpacja"),
            KeyCode::Char,
            ' ',
        )
        .item(tr("Next\t→", "Następny\t→"), KeyCode::Right, '\0')
        .item(tr("Previous\t←", "Poprzedni\t←"), KeyCode::Left, '\0');
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    let path = Window::argument().unwrap_or_default();
    let mut window = match Window::open("Player", WIDTH as usize, HEIGHT as usize) {
        Ok(window) => window,
        Err(code) => {
            println!("No window: error {code}");
            return 1;
        }
    };
    window.set_menus(menus);
    let mut player = Player::new(&path);
    loop {
        player.tick();
        player.draw(&mut window.canvas());
        window.present();
        match window.event(200) {
            Some(Event::Key(key, character)) => match (key, character) {
                (KeyCode::Up, _) => player.selected = player.selected.saturating_sub(1),
                (KeyCode::Down, _) if player.selected + 1 < player.count => player.selected += 1,
                (KeyCode::Left, _) => player.skip(-1),
                (KeyCode::Right, _) => player.skip(1),
                (KeyCode::Enter, _) if player.count > 0 => player.start(player.selected),
                (_, ' ') => player.toggle(),
                (KeyCode::Esc, _) => return 0,
                _ => {}
            },
            Some(Event::Click { x, y, .. }) => {
                let first = player.first();
                let visible = 0..ROWS.min(player.count);
                if let Some(index) = visible.into_iter().find(|i| row(*i).contains(x, y)) {
                    player.start(first + index);
                } else if bar().grow(8).contains(x, y)
                    && let Some((_, track)) = &mut player.track
                {
                    let part = (x - EDGE).clamp(0, bar().w) as u64;
                    track.seek(track.length() * part / bar().w as u64);
                } else {
                    match (0..3).find(|i| button(*i).contains(x, y)) {
                        Some(0) => player.skip(-1),
                        Some(1) => player.toggle(),
                        Some(_) => player.skip(1),
                        None => {}
                    }
                }
            }
            Some(Event::Drop { path, .. }) if is_sound(&path) => player = Player::new(&path),
            _ => {}
        }
    }
}
