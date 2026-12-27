#![no_std]
#![no_main]

//! Plays music, with playlists and a small window for the corner of the screen.

mod file;
mod library;
mod track;
mod view;
mod visual;

use core::fmt::Write;
use libdelta::delta_abi::{
    KeyCode, LAUNCH_COPY, MEDIA_NEXT, MEDIA_PLAY, MEDIA_PREVIOUS, MEDIA_STOP, NOTIFY_INFO,
    NOTIFY_WARN,
};
use libdelta::{Result, fs, println, uptime_ms};
use libdelta_ui::Text;
use libdelta_ui::client::{self, Event, MenuBar, Pointer, Window};
use libdelta_ui::i18n::tr;
use libdelta_ui::scroll::ScrollBar;
use library::{LARGE, Library, MAX_LISTS, Name, Songs};
use track::Track;
use view::Hit;
use visual::Kind;

/// What the buttons at the bottom of the sidebar and the menus do.
const NEW_LIST: char = 'n';
const DELETE_LIST: char = 'D';
const MINI: char = 'm';
const ADD: char = '+';
const REMOVE: char = '-';
const REFRESH: char = 'r';
const VISUAL: char = 'v';
const DISC: char = 'c';
const COPY_CD: char = 'k';

pub struct Player {
    library: &'static mut Library,
    track: Track,
    /// The playlist that is open, or all songs.
    list: Option<usize>,
    /// The songs of discs are open instead.
    disc: bool,
    /// A playlist whose delete button was clicked once.
    deleting: Option<usize>,
    /// What the place of the songs shows instead of them.
    visual: Kind,
    /// Songs in the window.
    shown: Songs,
    selected: usize,
    first: usize,
    /// Songs that play one after the other, and the current one.
    queue: Songs,
    at: usize,
    failed: bool,
    mini: bool,
    /// Size of the window.
    size: (i32, i32),
    /// Song that gets into a playlist as soon as one is chosen.
    adding: Option<usize>,
    /// Name of a new playlist while it is typed.
    naming: Option<Name>,
    picture: [u32; LARGE * LARGE],
    has_picture: bool,
    pictured: Option<usize>,
    scroll: ScrollBar,
}

impl Player {
    fn new(path: &str) -> Result<Self> {
        let mut player = Self {
            library: Library::new()?,
            track: Track::new()?,
            list: None,
            disc: false,
            deleting: None,
            visual: Kind::Off,
            shown: Songs::NONE,
            selected: 0,
            first: 0,
            queue: Songs::NONE,
            at: 0,
            failed: false,
            mini: false,
            size: view::SIZE,
            adding: None,
            naming: None,
            picture: [0; LARGE * LARGE],
            has_picture: false,
            pictured: None,
            scroll: ScrollBar::default(),
        };
        player.open_list(None);
        player.open_path(path);
        Ok(player)
    }

    fn open_path(&mut self, path: &str) {
        let Some(song) = self.library.find(path) else {
            return;
        };
        self.open_list(None);
        let index = self.shown.iter().position(|other| other == song);
        if let Some(index) = index {
            self.select(index);
            self.start(index);
        }
    }

    fn open_list(&mut self, list: Option<usize>) {
        (self.list, self.disc, self.deleting) = (list, false, None);
        self.shown = match list {
            Some(list) => self.library.list(list),
            None => self.library.all,
        };
        (self.selected, self.first) = (0, 0);
    }

    fn open_disc(&mut self) {
        self.open_list(None);
        self.disc = true;
        self.shown = self.library.discs;
    }

    /// Copies all tracks on `/cd` into `/user/music/<Album>/`, preserving UTF-8 special characters
    /// in titles while sanitizing forbidden path characters and fitting within `VFS_MAX_PATH`.
    fn copy_cd_to_folder(&mut self) {
        if self.library.discs.len() == 0 {
            client::notify_kind(
                tr("Audio CD", "Płyta Audio CD"),
                tr(
                    "No tracks found on the CD.",
                    "Nie znaleziono utworów na płycie CD.",
                ),
                NOTIFY_WARN,
                4000,
            );
            return;
        }
        // Derive album folder name from `/proc/disks` label of `/cd` (or "Audio CD").
        let mut raw_label: Text<48> = Text::default();
        if let Ok(disks) = fs::read("/proc/disks")
            && let Ok(text) = core::str::from_utf8(&disks)
        {
            for line in text.lines() {
                if let Some(rest) = line.strip_prefix("/cd ") {
                    let parts: [&str; 4] = {
                        let mut p = [""; 4];
                        for (slot, word) in p.iter_mut().zip(rest.splitn(4, ' ')) {
                            *slot = word;
                        }
                        p
                    };
                    let label = parts[3].trim();
                    if !label.is_empty() {
                        raw_label.push_str(label);
                    }
                    break;
                }
            }
        }
        let mut folder_name: Text<24> = Text::default();
        for ch in raw_label.chars() {
            let safe = match ch {
                '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
                c if c.is_control() => continue,
                c => c,
            };
            let mut buf = [0u8; 4];
            let s = safe.encode_utf8(&mut buf);
            if folder_name.len() + s.len() > 22 {
                break;
            }
            folder_name.push_str(s);
        }
        let clean = folder_name.trim_matches([' ', '.']);
        let album = if clean.is_empty() { "Audio CD" } else { clean };
        let _ = fs::make_dir("/user/music");
        let mut dest: Text<64> = Text::default();
        let _ = write!(dest, "/user/music/{album}");
        let _ = fs::make_dir(&dest);

        let mut job: Text<2048> = Text::default();
        let _ = writeln!(job, "{}", &*dest);
        let mut count = 0usize;
        for i in 0..self.library.discs.len() {
            if let Some(song_idx) = self.library.discs.get(i) {
                let path = &*self.library.songs[song_idx].path;
                if writeln!(job, "{path}").is_ok() {
                    count += 1;
                }
            }
        }
        if count == 0 {
            return;
        }
        let mut job_path: Text<64> = Text::default();
        let _ = write!(job_path, "/user/.copy-{}", uptime_ms());
        if fs::write(&job_path, job.as_bytes()).is_ok()
            && client::open_path(LAUNCH_COPY, &job_path).is_ok()
        {
            client::notify_kind(
                tr("Copying Audio CD", "Kopiowanie płyty Audio CD"),
                &dest,
                NOTIFY_INFO,
                3500,
            );
        } else {
            client::notify_kind(
                tr("Audio CD", "Płyta Audio CD"),
                tr(
                    "Could not start copying.",
                    "Nie udało się rozpocząć kopiowania.",
                ),
                NOTIFY_WARN,
                4000,
            );
        }
    }

    /// Looks for music again, for example after a disc or a stick was put in. The song that
    /// plays goes on.
    fn refresh(&mut self) {
        let path = self.current().map(|song| self.library.songs[song].path);
        let selected = self.selected;
        let (list, disc) = (self.list, self.disc);
        self.library.rescan();
        match list.filter(|list| *list < self.library.list_count) {
            _ if disc => self.open_disc(),
            list => self.open_list(list),
        }
        self.select(selected);
        self.pictured = None;
        let mut songs = self.shown.iter();
        let at = path.and_then(|path| songs.position(|song| self.library.songs[song].path == path));
        match at {
            Some(at) => (self.queue, self.at) = (self.shown, at),
            None => (self.queue, self.at) = (Songs::NONE, 0),
        }
    }

    fn delete_list(&mut self, list: usize) {
        if self.deleting != Some(list) {
            self.deleting = Some(list);
            return;
        }
        self.failed = self.library.delete(list).is_err();
        self.open_list(None);
    }

    /// The selected song is always visible.
    fn select(&mut self, index: usize) {
        self.selected = index.min(self.shown.len().saturating_sub(1));
        self.first = self.first.min(self.selected);
        self.first = self
            .first
            .max((self.selected + 1).saturating_sub(self.rows()));
    }

    fn scroll_to(&mut self, first: usize) {
        self.first = first.min(self.shown.len().saturating_sub(self.rows()));
    }

    /// Plays a song of the window and then those below.
    fn start(&mut self, index: usize) {
        self.queue = self.shown;
        self.play(index);
    }

    fn play(&mut self, at: usize) {
        self.at = at;
        if let Some(song) = self.queue.get(at) {
            self.failed = self.track.open(&self.library.songs[song].path).is_err();
        }
    }

    /// The song that plays or has been stopped.
    fn current(&self) -> Option<usize> {
        self.queue.get(self.at)
    }

    /// Plays or pauses.
    fn toggle(&mut self) {
        if self.track.plays() {
            self.track.pause();
        } else if self.track.is_open() {
            self.failed = self.track.play().is_err();
        } else {
            self.start(self.selected);
        }
    }

    /// Starts the next song or, with -1, the one before.
    fn skip(&mut self, by: isize) {
        let next = self.at.checked_add_signed(by);
        if let Some(next) = next.filter(|next| *next < self.queue.len()) {
            self.play(next);
        }
    }

    /// Returns whether another song has started.
    fn tick(&mut self) -> bool {
        let ended = self.track.tick();
        if ended {
            self.track.pause();
            self.track.seek(0);
            self.skip(1);
        }
        ended
    }

    /// Does a part of the work that can wait. Returns whether something changed, or `None` if
    /// everything is done.
    fn work(&mut self) -> Option<bool> {
        let current = self.current();
        if self.pictured != current
            && let Some(song) = current
        {
            // Its texts come first.
            if self.library.learn_song(song) {
                return Some(true);
            }
            self.pictured = current;
            self.has_picture = self.library.look(song, &mut self.picture);
            return Some(true);
        }
        if self.mini {
            return None;
        }
        for row in self.first..self.first + self.rows() {
            if let Some(song) = self.shown.get(row)
                && (self.library.learn_song(song) || self.library.see(song))
            {
                return Some(true);
            }
        }
        self.library.learn().map(|()| false)
    }

    fn add_to(&mut self, list: usize) {
        if let Some(song) = self.adding.take() {
            let mut songs = self.library.list(list);
            if !songs.iter().any(|other| other == song) {
                songs.push(song);
                let name = self.library.lists[list];
                self.failed = self.library.save(&name, &songs).is_err();
            }
            if self.list == Some(list) {
                self.shown = songs;
            }
        } else {
            self.open_list(Some(list));
        }
    }

    fn remove_selected(&mut self) {
        if let Some(list) = self.list {
            self.shown.remove(self.selected);
            let name = self.library.lists[list];
            self.failed = self.library.save(&name, &self.shown).is_err();
            self.select(self.selected);
            self.scroll_to(self.first);
        }
    }

    fn new_list(&mut self) {
        if self.library.list_count < MAX_LISTS {
            self.naming = Some(Name::default());
        }
    }

    /// Keys while a new playlist gets its name.
    fn type_name(&mut self, key: KeyCode, character: char) {
        let Some(name) = &mut self.naming else { return };
        match key {
            KeyCode::Backspace => name.pop(),
            KeyCode::Char if !character.is_control() => {
                name.push(character);
            }
            KeyCode::Enter => {
                if let Ok(list) = self.library.create(name) {
                    self.naming = None;
                    self.add_to(list);
                    self.open_list(Some(list));
                }
            }
            KeyCode::Esc => (self.naming, self.adding) = (None, None),
            _ => {}
        }
    }

    /// Returns whether the program goes on.
    fn key(&mut self, key: KeyCode, character: char) -> bool {
        if key == KeyCode::Media {
            match character as u32 as u8 {
                MEDIA_PLAY => self.toggle(),
                MEDIA_STOP => {
                    self.track.pause();
                    self.track.seek(0);
                }
                MEDIA_NEXT => self.skip(1),
                MEDIA_PREVIOUS => self.skip(-1),
                _ => {}
            }
            return true;
        }
        if self.naming.is_some() {
            self.type_name(key, character);
            return true;
        }
        match (key, character) {
            (KeyCode::Up, _) => self.select(self.selected.saturating_sub(1)),
            (KeyCode::Down, _) => self.select(self.selected + 1),
            (KeyCode::Left, _) => self.skip(-1),
            (KeyCode::Right, _) => self.skip(1),
            (KeyCode::Enter, _) => self.start(self.selected),
            (KeyCode::Esc, _) if self.adding.is_some() => self.adding = None,
            (KeyCode::Esc, _) if self.deleting.is_some() => self.deleting = None,
            (KeyCode::Esc, _) if self.visual != Kind::Off => self.visual = Kind::Off,
            (KeyCode::Esc, _) if self.mini => self.mini = false,
            (KeyCode::Esc, _) => return false,
            (_, ' ') => self.toggle(),
            (_, MINI) => self.mini = !self.mini,
            (_, NEW_LIST) => self.new_list(),
            (_, ADD) => self.adding = self.shown.get(self.selected),
            (_, REMOVE) => self.remove_selected(),
            (_, REFRESH) | (KeyCode::Function, '\u{5}') => self.refresh(),
            (_, VISUAL) => self.visual = self.visual.next(),
            (_, DISC) => self.open_disc(),
            (_, COPY_CD) => self.copy_cd_to_folder(),
            (_, DELETE_LIST) => {
                if let Some(list) = self.list {
                    self.failed = self.library.delete(list).is_err();
                    self.open_list(None);
                }
            }
            _ => {}
        }
        true
    }

    fn click(&mut self, x: i32, y: i32) {
        let hit = self.hit(x, y);
        if !matches!(hit, Some(Hit::Delete(_))) {
            self.deleting = None;
        }
        match hit {
            Some(Hit::Song(index)) if index == self.selected => self.start(index),
            Some(Hit::Song(index)) => self.select(index),
            Some(Hit::Cover(index)) => {
                self.select(index);
                self.start(index);
            }
            Some(Hit::Change(index)) => {
                self.select(index);
                match self.list {
                    Some(_) => self.remove_selected(),
                    None => self.adding = self.shown.get(index),
                }
            }
            Some(Hit::All) => {
                self.adding = None;
                self.open_list(None);
            }
            Some(Hit::List(list)) => self.add_to(list),
            Some(Hit::Disc) => {
                self.adding = None;
                self.open_disc();
            }
            Some(Hit::Delete(list)) => self.delete_list(list),
            Some(Hit::Refresh) => self.refresh(),
            Some(Hit::Visual) => self.visual = self.visual.next(),
            Some(Hit::NewList) => self.new_list(),
            Some(Hit::Previous) => self.skip(-1),
            Some(Hit::Toggle) => self.toggle(),
            Some(Hit::Next) => self.skip(1),
            Some(Hit::Mini) => self.mini = !self.mini,
            Some(Hit::Time(part)) => self.track.seek(self.track.length() * part / 1000),
            None => {}
        }
    }
}

fn menus(bar: &mut MenuBar) {
    let key = KeyCode::Char;
    bar.menu(tr("Playback", "Odtwarzanie"))
        .item(
            tr("Play or pause\tSpace", "Graj lub pauza\tSpacja"),
            key,
            ' ',
        )
        .item(tr("Next\t→", "Następny\t→"), KeyCode::Right, '\0')
        .item(tr("Previous\t←", "Poprzedni\t←"), KeyCode::Left, '\0')
        .item(tr("Mini player\tM", "Mini odtwarzacz\tM"), key, MINI)
        .item(tr("Visualizations\tV", "Wizualizacje\tV"), key, VISUAL);
    bar.menu(tr("Library", "Biblioteka"))
        .item(tr("Refresh\tF5", "Odśwież\tF5"), key, REFRESH)
        .item(tr("CD or DVD\tC", "Płyta CD/DVD\tC"), key, DISC)
        .item(
            tr("Copy CD to folder\tK", "Kopiuj płytę CD do folderu\tK"),
            key,
            COPY_CD,
        );
    bar.menu(tr("Playlist", "Playlista"))
        .item(tr("New playlist…\tN", "Nowa playlista…\tN"), key, NEW_LIST)
        .item(tr("Add this song…\t+", "Dodaj ten utwór…\t+"), key, ADD)
        .item(
            tr("Remove this song\t-", "Usuń z niej ten utwór\t-"),
            key,
            REMOVE,
        )
        .item(tr("Delete playlist", "Usuń playlistę"), key, DELETE_LIST);
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    run().map_or_else(
        |code| {
            println!("[player] Error {code}");
            1
        },
        |()| 0,
    )
}

fn run() -> Result<()> {
    let path: Text<64> = Window::argument().unwrap_or_default();
    let pair = |(width, height): (i32, i32)| (width as usize, height as usize);
    let (width, height) = pair(view::SIZE);
    let mut window = Window::growable("Player", width, height)?;
    window.set_menus(menus);
    window.media_keys = true;
    let mut player = Player::new(&path)?;
    let mut mini = false;
    // Size without the mini player.
    let mut full = view::SIZE;
    let mut changed = true;
    loop {
        changed |= player.tick();
        if player.mini != mini {
            mini = player.mini;
            if mini {
                full = player.size;
                window.least = pair(view::MINI_SIZE);
                window.most = (usize::MAX, window.least.1);
            } else {
                window.least = pair(view::SIZE);
                window.most = (usize::MAX, usize::MAX);
            }
            // Music stays in sight while other windows are used.
            window.set_style(mini, mini);
            let (width, height) = pair(if mini { view::MINI_SIZE } else { full });
            window.resize(width, height)?;
            changed = true;
        }
        let canvas = window.canvas();
        let size = (canvas.width(), canvas.height());
        if player.size != size {
            player.size = size;
            player.scroll_to(player.first);
        }
        let moving = player.visual != Kind::Off && player.track.plays() && !mini;
        if changed || moving {
            player.draw(&mut window.canvas());
            window.present();
        } else if player.track.plays() {
            let area = player.draw_time(&mut window.canvas());
            window.present_part(area);
        }
        // Waits only if there is nothing to do.
        let event = window.event(0);
        let worked = if event.is_none() { player.work() } else { None };
        changed = worked == Some(true);
        let event = match worked {
            Some(_) => continue,
            None => event.or_else(|| window.event(if moving { 40 } else { 250 })),
        };
        changed |= event.is_some();
        if !mini
            && let Some(event) = &event
            && let Some(first) = player.scroll.react(event, &player.scroll_view())
        {
            player.scroll_to(first as usize);
            continue;
        }
        match event {
            Some(Event::Key(key, character)) if !player.key(key, character) => return Ok(()),
            Some(Event::Click { x, y, .. }) if mini && player.hit(x, y).is_none() => {
                window.follow_pointer();
            }
            Some(Event::Click { x, y, .. }) => player.click(x, y),
            Some(Event::Scroll(up)) if !mini => {
                let first = player.first.saturating_add_signed(-isize::from(up));
                player.scroll_to(first);
            }
            Some(Event::Drop { path, .. }) => player.open_path(&path),
            Some(Event::Hover { x, y }) => {
                let hit = player.hit(x, y);
                window.pointer = Pointer::hand(hit.is_some_and(|hit| !matches!(hit, Hit::Song(_))));
                changed = false;
            }
            _ => {}
        }
    }
}
