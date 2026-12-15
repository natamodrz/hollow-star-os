//! What the window looks like.

use core::fmt::Write;

use libdelta_ui::i18n::tr;
use libdelta_ui::icons::{self, Icon};
use libdelta_ui::scroll::{self, View};
use libdelta_ui::{
    ACCENT, ACCENT_AMBER, ACCENT_DIM, Align, BG, BORDER, Canvas, MUTED, PANEL, PANEL_ALT, Rect,
    TEXT, Text, WARN_RED, font,
};

use crate::Player;
use crate::library::{LARGE, SMALL};
use crate::visual::Kind;

/// Smallest size of the window.
pub const SIZE: (i32, i32) = (660, 436);
pub const MINI_SIZE: (i32, i32) = (340, 92);
const SIDE: i32 = 192;
/// Height of the part with the current song.
const BAR: i32 = 86;
const ROW: i32 = 50;
const LINE: i32 = 30;

/// What is at a point.
pub enum Hit {
    Song(usize),
    Cover(usize),
    /// Adds a song to a playlist or removes it.
    Change(usize),
    All,
    /// Songs on a CD or DVD.
    Disc,
    List(usize),
    NewList,
    /// Deletes a playlist; the first click only asks.
    Delete(usize),
    Refresh,
    Visual,
    Previous,
    Toggle,
    Next,
    Mini,
    /// In thousandths of the song.
    Time(u64),
}

fn line(index: usize) -> Rect {
    let gap = if index > 0 { 14 } else { 0 };
    Rect::new(8, 10 + index as i32 * LINE + gap, SIDE - 16, LINE - 2)
}

/// The button that deletes the playlist on a line.
fn delete(line: Rect) -> Rect {
    Rect::new(line.x + line.w - 26, line.y + 2, 24, line.h - 4)
}

/// Refresh and visualizations, at the bottom of the sidebar. `height` is that of the window.
fn tools(height: i32) -> [Rect; 2] {
    let y = height - BAR - 40;
    let w = (SIDE - 16 - 6) / 2;
    [Rect::new(8, y, w, 32), Rect::new(8 + w + 6, y, w, 32)]
}

/// What the lines of the sidebar are.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    All,
    Disc,
    List(usize),
    New,
}

/// `width` is that of the window.
fn row(width: i32, index: usize) -> Rect {
    let width = width - SIDE - scroll::WIDTH;
    Rect::new(SIDE + 6, index as i32 * ROW + 2, width - 8, ROW - 4)
}

fn cover(row: Rect) -> Rect {
    Rect::new(row.x + 5, row.y + 4, SMALL as i32, SMALL as i32)
}

fn change(row: Rect) -> Rect {
    Rect::new(row.x + row.w - 36, row.y + 8, 30, 30)
}

/// Places of the parts that belong to the current song.
struct Bar {
    area: Rect,
    cover: Rect,
    /// Previous song, play, next song and mini player.
    buttons: [Rect; 4],
    texts: Rect,
    time: Rect,
    /// Time of day as text.
    clock: Option<Rect>,
}

impl Bar {
    fn new(mini: bool, (width, height): (i32, i32)) -> Self {
        let size = LARGE as i32;
        if mini {
            let button = |i: i32| Rect::new(width - 176 + i * 42, 50, 36, 30);
            return Self {
                area: Rect::new(0, 0, width, height),
                cover: Rect::new(12, 12, size, size),
                buttons: core::array::from_fn(|i| button(i as i32)),
                texts: Rect::new(88, 12, width - 100, 34),
                time: Rect::new(12, height - 8, width - 24, 4),
                clock: None,
            };
        }
        let top = height - BAR;
        let button = |i: i32| Rect::new(width - 192 + i * 46, top + 12, 40, 34);
        Self {
            area: Rect::new(0, top, width, BAR),
            cover: Rect::new(12, top + 11, size, size),
            buttons: core::array::from_fn(|i| button(i as i32)),
            texts: Rect::new(88, top + 12, width - 192 - 88 - 12, 34),
            time: Rect::new(88, top + 64, width - 88 - 110, 6),
            clock: Some(Rect::new(width - 100, top + 56, 88, 22)),
        }
    }
}

fn duration(seconds: u64) -> Text<16> {
    let mut text = Text::default();
    let _ = write!(text, "{}:{:02}", seconds / 60, seconds % 60);
    text
}

impl Player {
    /// Songs that fit into the window.
    pub fn rows(&self) -> usize {
        ((self.size.1 - BAR) / ROW).max(1) as usize
    }

    pub fn scroll_view(&self) -> View {
        View {
            area: Rect::new(
                self.size.0 - scroll::WIDTH,
                2,
                scroll::WIDTH,
                self.size.1 - BAR - 4,
            ),
            total: self.shown.len() as i32,
            visible: self.rows() as i32,
            first: self.first as i32,
        }
    }

    fn sides(&self) -> impl Iterator<Item = Side> {
        let disc = (self.library.discs.len() > 0).then_some(Side::Disc);
        let lists = (0..self.library.list_count).map(Side::List);
        [Side::All]
            .into_iter()
            .chain(disc)
            .chain(lists)
            .chain([Side::New])
    }

    pub fn hit(&self, x: i32, y: i32) -> Option<Hit> {
        let bar = Bar::new(self.mini, self.size);
        match bar.buttons.iter().position(|button| button.contains(x, y)) {
            Some(0) => return Some(Hit::Previous),
            Some(1) => return Some(Hit::Toggle),
            Some(2) => return Some(Hit::Next),
            Some(_) => return Some(Hit::Mini),
            None => {}
        }
        if bar.time.grow(6).contains(x, y) {
            let part = (x - bar.time.x).clamp(0, bar.time.w) * 1000 / bar.time.w;
            return Some(Hit::Time(part as u64));
        }
        if self.mini || bar.area.contains(x, y) {
            return None;
        }
        let [refresh, visual] = tools(self.size.1);
        if refresh.contains(x, y) {
            return Some(Hit::Refresh);
        }
        if visual.contains(x, y) {
            return Some(Hit::Visual);
        }
        let side = self
            .sides()
            .enumerate()
            .find(|(i, _)| line(*i).contains(x, y));
        match side {
            Some((i, Side::List(list)))
                if self.list == Some(list) && delete(line(i)).contains(x, y) =>
            {
                return Some(Hit::Delete(list));
            }
            Some((_, Side::All)) => return Some(Hit::All),
            Some((_, Side::Disc)) => return Some(Hit::Disc),
            Some((_, Side::List(list))) => return Some(Hit::List(list)),
            Some((_, Side::New)) => return Some(Hit::NewList),
            None => {}
        }
        if self.visual != Kind::Off {
            return None;
        }
        let index = (0..self.rows()).find(|i| row(self.size.0, *i).contains(x, y))?;
        let (area, index) = (row(self.size.0, index), index + self.first);
        self.shown.get(index)?;
        Some(if cover(area).contains(x, y) {
            Hit::Cover(index)
        } else if change(area).contains(x, y) {
            Hit::Change(index)
        } else {
            Hit::Song(index)
        })
    }

    pub fn draw(&self, canvas: &mut Canvas) {
        canvas.fill(canvas.clip(), BG);
        if !self.mini {
            self.draw_lists(canvas);
            self.draw_songs(canvas);
        }
        self.draw_current(canvas);
        self.draw_time(canvas);
        if self.mini {
            // It has no other border.
            let (w, h) = self.size;
            canvas.outline(Rect::new(0, 0, w, h), 0, BORDER);
        }
    }

    fn draw_lists(&self, canvas: &mut Canvas) {
        canvas.fill(Rect::new(0, 0, SIDE, self.size.1 - BAR), PANEL);
        canvas.fill(Rect::new(SIDE - 1, 0, 1, self.size.1 - BAR), BORDER);
        let lists = &self.library.lists[..self.library.list_count];
        let entry =
            |canvas: &mut Canvas, index: usize, icon: &Icon, name: &str, open: bool, list: bool| {
                let area = line(index);
                if open {
                    canvas.rounded(area, 6, ACCENT_DIM, 255);
                } else if self.adding.is_some() && list {
                    // These can be chosen now.
                    canvas.outline(area, 6, ACCENT);
                }
                canvas.icon(icon, area.x + 6, area.y + 2, 24);
                let room = if open && list {
                    area.w - 72
                } else {
                    area.w - 44
                };
                let name = font::TEXT.shorten(name, room);
                canvas.text(&font::TEXT, area.x + 36, area.y + 9, &name, TEXT);
            };
        let chosen = self.adding.is_none();
        for (i, side) in self.sides().enumerate() {
            match side {
                Side::All => {
                    let player = icons::small("player").unwrap_or(&icons::PLAYLIST);
                    let all = tr("All songs", "Wszystkie utwory");
                    let open = self.list.is_none() && !self.disc && chosen;
                    entry(canvas, i, player, all, open, false);
                }
                Side::Disc => {
                    let icon = icons::small("audiocd").unwrap_or(&icons::PLAYLIST);
                    entry(
                        canvas,
                        i,
                        icon,
                        tr("CD or DVD", "Płyta CD/DVD"),
                        self.disc && chosen,
                        false,
                    );
                }
                Side::List(list) => {
                    let open = self.list == Some(list) && chosen;
                    entry(canvas, i, &icons::PLAYLIST, &lists[list], open, true);
                    if open {
                        let button = delete(line(i));
                        let asks = self.deleting == Some(list);
                        canvas.rounded(button, 5, if asks { WARN_RED } else { PANEL_ALT }, 255);
                        if let Some(trash) = icons::small("trash") {
                            canvas.icon(trash, button.x, button.y + (button.h - 24) / 2, 24);
                        }
                    }
                }
                Side::New => match &self.naming {
                    Some(name) => {
                        let mut text = *name;
                        text.push('|');
                        entry(canvas, i, &icons::PLAYLIST, &text, true, false);
                    }
                    None => {
                        let new = tr("New playlist", "Nowa playlista");
                        entry(canvas, i, &icons::PLUS, new, false, false);
                    }
                },
            }
        }
        let [refresh, visual] = tools(self.size.1);
        for (button, icon, label, on) in [
            (refresh, "update", tr("Refresh", "Odśwież"), false),
            (
                visual,
                "visual",
                tr("Visuals", "Efekty"),
                self.visual != Kind::Off,
            ),
        ] {
            canvas.rounded(button, 7, if on { ACCENT_DIM } else { PANEL_ALT }, 255);
            canvas.outline(button, 7, BORDER);
            if let Some(icon) = icons::small(icon) {
                canvas.icon(icon, button.x + 4, button.y + 4, 24);
            }
            let text_area = Rect::new(button.x + 28, button.y, button.w - 32, button.h);
            canvas.text_wrapped(&font::TEXT, text_area, label, TEXT, Align::Center);
        }
        let hint = match (&self.naming, self.adding, self.deleting) {
            (Some(_), _, _) => tr("Name, then [Enter]", "Nazwa, potem [Enter]"),
            (None, Some(_), _) => tr("Choose a playlist", "Wybierz playlistę"),
            (None, None, Some(_)) => tr("Click again to delete", "Kliknij znowu, by usunąć"),
            _ => return,
        };
        canvas.text(&font::TEXT, 14, self.size.1 - BAR - 62, hint, ACCENT_AMBER);
    }

    fn draw_songs(&self, canvas: &mut Canvas) {
        if self.visual != Kind::Off {
            let area = Rect::new(
                SIDE + 16,
                16,
                self.size.0 - SIDE - 32,
                self.size.1 - BAR - 32,
            );
            let at = self.track.position();
            self.track.levels.draw(canvas, area, self.visual, at);
            if !self.track.plays() {
                let text = tr(
                    "Play a song to see its sound",
                    "Włącz utwór, aby zobaczyć jego dźwięk",
                );
                canvas.text_centered(&font::TEXT, area, text, MUTED);
            }
            return;
        }
        if self.shown.len() == 0 {
            let area = Rect::new(SIDE, 0, self.size.0 - SIDE, self.size.1 - BAR);
            let text = match self.list {
                _ if self.disc => tr("There is no music on the disc", "Na płycie nie ma muzyki"),
                Some(_) => tr(
                    "Choose \"+\" beside a song to add it here",
                    "Wybierz „+” obok utworu, żeby go tu dodać",
                ),
                None => tr(
                    "Copy music (MP3, M4A, WAV) to the Music folder",
                    "Skopiuj muzykę (MP3, M4A, WAV) do folderu Muzyka",
                ),
            };
            canvas.text_centered(&font::TEXT, area, text, MUTED);
        }
        for i in 0..self.rows() {
            let Some(number) = self.shown.get(self.first + i) else {
                break;
            };
            let (area, song) = (row(self.size.0, i), &self.library.songs[number]);
            let selected = self.first + i == self.selected;
            if selected {
                canvas.rounded(area, 7, PANEL_ALT, 255);
            }
            let picture = song.has_picture.then_some(&song.picture[..]);
            draw_cover(canvas, cover(area), 5, picture);
            let x = area.x + SMALL as i32 + 16;
            let room = change(area).x - 52 - x;
            let current = self.current() == Some(number);
            let color = match () {
                () if song.protected => MUTED,
                () if current => ACCENT_AMBER,
                () => TEXT,
            };
            let title = font::BOLD.shorten(&song.title, room);
            canvas.text(&font::BOLD, x, area.y + 10, &title, color);
            let artist = match song.protected {
                true => tr("Protected by the shop", "Zabezpieczony przez sklep"),
                false => &song.artist,
            };
            let artist = font::TEXT.shorten(artist, room);
            canvas.text(&font::TEXT, x, area.y + 27, &artist, MUTED);
            if song.seconds > 0 {
                let time = duration(song.seconds.into());
                let x = change(area).x - 8 - font::TEXT.width(&time);
                canvas.text(&font::TEXT, x, area.y + 18, &time, MUTED);
            }
            if selected {
                let icon = match self.list {
                    Some(_) => &icons::MINUS,
                    None => &icons::PLUS,
                };
                let button = change(area);
                canvas.outline(button, 7, BORDER);
                canvas.icon(icon, button.x + 3, button.y + 3, 24);
            }
        }
        self.scroll_view().draw(canvas, self.scroll.held());
    }

    fn draw_current(&self, canvas: &mut Canvas) {
        let bar = Bar::new(self.mini, self.size);
        if !self.mini {
            canvas.fill(bar.area, PANEL);
            canvas.fill(Rect::new(0, bar.area.y, self.size.0, 1), BORDER);
        }
        let current = self.current();
        let has_picture = self.has_picture && self.pictured == current && current.is_some();
        let picture = has_picture.then_some(&self.picture[..]);
        draw_cover(canvas, bar.cover, 8, picture);

        let song = current.map(|song| &self.library.songs[song]);
        let nothing = tr("Nothing is playing", "Nic nie gra");
        let title = song.map_or(nothing, |song| &*song.title);
        let artist = match song {
            Some(song) if song.protected => tr(
                "Only the shop's own program may play this",
                "Ten plik może grać tylko program sklepu",
            ),
            _ if self.failed => tr("This cannot be played", "Tego nie da się odtworzyć"),
            Some(song) => &song.artist,
            None => "",
        };
        let texts = bar.texts;
        let title = font::BOLD.shorten(title, texts.w);
        canvas.text(&font::BOLD, texts.x, texts.y + 2, &title, TEXT);
        let artist = font::TEXT.shorten(artist, texts.w);
        canvas.text(&font::TEXT, texts.x, texts.y + 20, &artist, MUTED);

        let play = match self.track.plays() {
            true => &icons::PAUSE,
            false => &icons::PLAY,
        };
        let buttons = [&icons::PREVIOUS, play, &icons::NEXT, &icons::MINI];
        for (i, (area, icon)) in bar.buttons.into_iter().zip(buttons).enumerate() {
            canvas.rounded(area, 8, PANEL_ALT, 255);
            canvas.outline(area, 8, if i == 1 { ACCENT } else { BORDER });
            let (x, y) = (area.x + (area.w - 24) / 2, area.y + (area.h - 24) / 2);
            canvas.icon(icon, x, y, 24);
        }
    }

    /// Draws only what changes while a song plays. Returns where that is.
    pub fn draw_time(&self, canvas: &mut Canvas) -> Rect {
        let bar = Bar::new(self.mini, self.size);
        let (time, color) = (bar.time, if self.mini { BG } else { PANEL });
        let right = bar.clock.map_or(time.x + time.w, |clock| clock.x + clock.w);
        let mut area = time.grow(8);
        area.w = right - area.x + 6;
        if self.mini {
            // The buttons are close.
            area = time.grow(2);
        }
        if let Some(clock) = bar.clock {
            (area.y, area.h) = (clock.y, clock.h);
        }
        canvas.fill(area, color);
        let (at, length) = (self.track.position(), self.track.length());
        canvas.rounded(time, time.h / 2, PANEL_ALT, 255);
        let done = (time.w as u64 * at).checked_div(length).unwrap_or(0) as i32;
        if done > 0 {
            let done = Rect::new(time.x, time.y, done.max(time.h), time.h);
            canvas.rounded(done, time.h / 2, ACCENT, 255);
        }
        if let Some(clock) = bar.clock.filter(|_| length > 0) {
            let mut text = Text::<40>::default();
            let (at, length) = (duration(at / 1000), duration(length / 1000));
            let _ = write!(text, "{} / {}", &*at, &*length);
            canvas.text_centered(&font::TEXT, clock, &text, MUTED);
            let knob = Rect::new(time.x + done - 6, time.y - 3, 12, 12);
            canvas.rounded(knob, 6, ACCENT_AMBER, 255);
        }
        area
    }
}

/// Draws a picture, or a note if there is none.
fn draw_cover(canvas: &mut Canvas, area: Rect, radius: i32, picture: Option<&[u32]>) {
    match picture {
        Some(picture) => canvas.glass(area, radius, picture),
        None => {
            canvas.rounded(area, radius, PANEL_ALT, 255);
            let size = if area.w > 48 { 48 } else { 24 };
            let (x, y) = (area.x + (area.w - size) / 2, area.y + (area.h - size) / 2);
            if let Some(icon) = icons::small("player").filter(|_| size == 24) {
                canvas.icon(icon, x, y, size);
            } else {
                canvas.icon(&icons::PLAYER, x, y, size);
            }
        }
    }
}
