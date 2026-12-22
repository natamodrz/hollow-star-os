//! Small windows: messages, questions, and what is known about a file or folder.

use core::fmt::Write;

use libdelta::delta_abi::{
    KeyCode, LAUNCH_DELETE, LAUNCH_ERROR, LAUNCH_INFO, LAUNCH_WARNING, errno,
};
use libdelta::{Result, fs, uptime_ms};
use libdelta_ui::client::{self, Event, Pointer, Window};
use libdelta_ui::i18n::tr;
use libdelta_ui::icons::{self, Icon};
use libdelta_ui::sound::{self, Sound};
use libdelta_ui::{
    ACCENT, Align, BG, BORDER, Canvas, MUTED, PANEL, PANEL_ALT, Rect, TEXT, Text, font, settings,
};

use crate::items::{self, Item, Kind, TRASH};

const WIDTH: i32 = 420;
const EDGE: i32 = 20;
const ICON: i32 = 48;
const LEFT: i32 = EDGE + ICON + 18;
const ROOM: i32 = WIDTH - LEFT - EDGE;
const LINE: i32 = 21;
const FOOTER: i32 = 54;
const VALUES: i32 = LEFT + 92;

struct Dialog {
    icon: &'static Icon,
    heading: Text<64>,
    text: Text<160>,
    /// Names and values, for a file.
    facts: [(&'static str, Text<64>); 5],
    buttons: &'static [&'static str],
    selected: usize,
}

/// Shows the window for one of the `LAUNCH_*` values until it is closed.
pub fn run(launch: u64, argument: &str) -> Result<()> {
    // The language.
    settings::load();
    let (kind, code) = (launch & 0xFFFF_FFFF, -((launch >> 32) as isize));
    let mut dialog = Dialog {
        icon: &icons::INFO,
        heading: Text::default(),
        text: Text::default(),
        facts: [("", Text::default()); 5],
        buttons: &["OK"],
        selected: 0,
    };
    let name = argument.rsplit_once('/').map_or(argument, |p| p.1);
    let (title, sound) = match kind {
        LAUNCH_INFO => {
            dialog.describe(argument);
            (tr("Information", "Informacje"), None)
        }
        LAUNCH_DELETE => {
            dialog.icon = &icons::WARNING;
            dialog.buttons = tr(&["Cancel", "Delete"], &["Anuluj", "Usuń"]);
            if argument == TRASH {
                dialog.heading = Text::from(tr("Empty the Trash?", "Opróżnić Kosz?"));
            } else {
                let _ = write!(dialog.heading, "{} {name}", tr("Delete", "Usunąć"));
                dialog.heading = question(&dialog.heading);
            }
            dialog.text = Text::from(tr(
                "The files will be gone forever.",
                "Plików nie będzie można odzyskać.",
            ));
            (tr("Warning", "Ostrzeżenie"), Some(Sound::Exclamation))
        }
        LAUNCH_ERROR => {
            dialog.icon = &icons::ERROR;
            if code == 0 {
                dialog.text = Text::from(argument);
            } else {
                dialog.heading = Text::from(name);
                dialog.text = reason(code);
            }
            (tr("Error", "Błąd"), Some(Sound::Error))
        }
        LAUNCH_WARNING => {
            dialog.icon = &icons::WARNING;
            dialog.text = Text::from(argument);
            (tr("Warning", "Ostrzeżenie"), Some(Sound::Exclamation))
        }
        _ => {
            dialog.text = Text::from(argument);
            (tr("Information", "Informacje"), Some(Sound::Asterisk))
        }
    };
    // Only for the height.
    let height = dialog.draw(&mut Canvas::new(&mut [0], 1)).max(EDGE + ICON) + 10 + FOOTER;
    let open = match kind {
        LAUNCH_INFO => Window::open,
        _ => Window::on_top,
    };
    let mut window = open(title, WIDTH as usize, height as usize)?;
    dialog.show(&mut window);
    if let Some(sound) = sound {
        sound::play(sound);
    }
    if kind == LAUNCH_INFO && fs::stat(argument).is_ok_and(|stat| stat.is_dir) {
        dialog.count(&mut window, argument);
    }
    loop {
        let height = window.canvas().height();
        let buttons = dialog.buttons;
        let hit = |x, y| (0..buttons.len()).find(|i| button(buttons, *i, height).contains(x, y));
        let event = window.event_over(1000, |x, y| Pointer::hand(hit(x, y).is_some()));
        let count = buttons.len();
        let chosen = match event {
            Some(Event::Key(KeyCode::Left | KeyCode::Right | KeyCode::Tab, _)) => {
                dialog.selected = (dialog.selected + 1) % count;
                None
            }
            Some(Event::Key(KeyCode::Enter, _)) => Some(dialog.selected),
            // The first button never changes anything.
            Some(Event::Key(KeyCode::Esc, _)) => Some(0),
            Some(Event::Click { x, y, .. }) => hit(x, y),
            None => continue,
            _ => None,
        };
        match chosen {
            None => dialog.show(&mut window),
            Some(0) => return Ok(()),
            Some(_) => {
                drop(window);
                return delete(argument);
            }
        }
    }
}

fn delete(path: &str) -> Result<()> {
    let result = match path {
        TRASH => items::empty(TRASH),
        path => items::delete(path),
    };
    match result {
        Ok(()) => sound::play(Sound::Trash),
        Err(code) => client::show_error(path, code)?,
    }
    Ok(())
}

/// Adds a question mark, making room at the end if `text` fills `Text<64>`.
fn question(text: &str) -> Text<64> {
    let mut text = Text::from(text);
    if text.len() == 64 {
        text.pop();
    }
    text.push('?');
    text
}

fn reason(code: isize) -> Text<160> {
    const NOT_EMPTY: isize = -39;
    const READ_ONLY: isize = -30;
    const FULL: isize = -28;
    const EXISTS: isize = -17;
    let reason = match code {
        errno::ENOENT => tr(
            "It was not found. Was it deleted, or the disk unplugged?",
            "Nie znaleziono. Może plik jest usunięty albo dysk odłączony?",
        ),
        errno::EIO => tr(
            "The disk cannot be read or written here. It may be damaged.",
            "Dysku nie da się tu odczytać ani zapisać. Może być uszkodzony.",
        ),
        errno::ENOMEM => tr(
            "It is too large, or there is not enough free memory.",
            "To za duże albo brakuje wolnej pamięci.",
        ),
        errno::EINVAL => tr(
            "This cannot be done here. The name may be too long or not allowed.",
            "Tego nie da się tu zrobić. Nazwa może być za długa albo niedozwolona.",
        ),
        errno::EACCES | errno::EPERM => tr(
            "You are not allowed to do this here.",
            "Nie masz tu na to pozwolenia.",
        ),
        errno::ETIMEDOUT | errno::ECONNRESET | errno::EHOSTUNREACH | errno::ENETUNREACH => tr(
            "The server does not answer. Check the network.",
            "Serwer nie odpowiada. Sprawdź sieć.",
        ),
        NOT_EMPTY => tr("The folder is not empty.", "Folder nie jest pusty."),
        READ_ONLY => tr(
            "Nothing can be changed in this place.",
            "W tym miejscu nie można nic zmienić.",
        ),
        FULL => tr("The disk is full.", "Dysk jest pełny."),
        EXISTS => tr("This name already exists.", "Ta nazwa już istnieje."),
        _ => {
            let mut text = Text::default();
            let _ = write!(text, "{} {code}.", tr("Error", "Błąd"));
            return text;
        }
    };
    Text::from(reason)
}

/// Size in the largest unit that fits.
pub fn amount(bytes: u64) -> Text<64> {
    let mut text = Text::default();
    let units = ["B", "KiB", "MiB", "GiB"];
    let unit = (0..3).find(|i| bytes >> (10 * (i + 1)) == 0).unwrap_or(3);
    let tenths = (bytes * 10) >> (10 * unit);
    let _ = match unit {
        0 => write!(text, "{bytes} B"),
        _ => {
            let point = tr('.', ',');
            write!(
                text,
                "{}{point}{} {}",
                tenths / 10,
                tenths % 10,
                units[unit]
            )
        }
    };
    text
}

#[derive(Default)]
struct Total {
    files: usize,
    folders: usize,
    bytes: u64,
}

impl Total {
    /// Adds everything in a folder. Calls `pause` now and then.
    fn add(&mut self, folder: &str, pause: &mut dyn FnMut(&Self)) {
        let Ok(list) = fs::list(folder) else { return };
        for line in core::str::from_utf8(&list).unwrap_or("").lines() {
            let Some(item) = Item::parse(line) else {
                continue;
            };
            if line.starts_with("[DIR]") {
                self.folders += 1;
                if let Ok(path) = items::join(folder, &item.name) {
                    self.add(&path, pause);
                }
            } else {
                self.files += 1;
                let size = line
                    .rsplit_once(" (")
                    .and_then(|part| part.1.split_once(' '));
                self.bytes += size.and_then(|s| s.0.parse::<u64>().ok()).unwrap_or(0);
            }
        }
        pause(self);
    }
}

impl Dialog {
    /// Collects what is known about a file or folder.
    fn describe(&mut self, path: &str) {
        let path = if path.len() > 1 {
            path.trim_end_matches('/')
        } else {
            path
        };
        let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
        let stat = fs::stat(path);
        let is_dir = stat.is_ok_and(|stat| stat.is_dir);
        // Partitions are the folders that are not in another one.
        let network = fs::network_drive(path) == Some(path);
        let partition = folder.is_empty() && is_dir && !fs::is_network(path);
        let kind = match partition {
            _ if network => Kind::Network,
            true if fs::can_eject(path) => Kind::of_disk(path),
            _ => Kind::of(name, is_dir),
        };
        self.heading = Text::from(name);
        let name = Text::from(name);
        self.icon = Item { kind, name }.icon(false);
        let kind = match kind {
            Kind::AudioCd => tr("Audio CD", "Płyta Audio CD"),
            Kind::Disc => tr("Disc", "Płyta"),
            Kind::Network => tr("Network drive", "Dysk sieciowy"),
            _ if partition => tr("Disk partition", "Partycja dysku"),
            Kind::App => tr("Program", "Program"),
            Kind::Text => tr("Text", "Tekst"),
            Kind::Sound => tr("Sound", "Dźwięk"),
            Kind::SoundTheme => tr("Sound theme", "Motyw dźwięków"),
            Kind::Picture => tr("Picture", "Obrazek"),
            Kind::Font => tr("Font", "Czcionka"),
            Kind::Package => tr("Package", "Paczka"),
            Kind::Folder => tr("Folder", "Folder"),
            _ => tr("File", "Plik"),
        };
        let size = match stat {
            Ok(stat) if !stat.is_dir => amount(stat.size as u64),
            Ok(_) => Text::from("…"),
            Err(_) => Text::from("?"),
        };
        let place = if folder.is_empty() { "/" } else { folder };
        self.facts[0] = (tr("Kind", "Rodzaj"), Text::from(kind));
        self.facts[1] = (tr("Place", "Miejsce"), Text::from(place));
        self.facts[2] = (tr("Size", "Rozmiar"), size);
        if is_dir {
            self.facts[3] = (tr("Contents", "Zawartość"), Text::from("…"));
        }
        if let Some(drive) = fs::network_drive(path)
            && let Ok((total, free)) = fs::network_space(drive)
            && total > 0
        {
            let mut text = amount(free);
            let _ = write!(text, " {} {}", tr("of", "z"), &*amount(total));
            self.facts[4] = (tr("Free", "Wolne"), text);
        }
        let _ = fs::partitions(|part| {
            let inside = path.strip_prefix(part.path);
            if inside.is_some_and(|rest| rest.is_empty() || rest.starts_with('/')) {
                let mut text = amount(part.free_bytes);
                let total = amount(part.total_bytes);
                let _ = write!(text, " {} {}", tr("of", "z"), &*total);
                if !part.writable {
                    text = Text::from(tr("Read only", "Tylko do odczytu"));
                }
                self.facts[4] = (tr("Free", "Wolne"), text);
            }
        });
    }

    /// Finds out how much there is in a folder, which can take a while.
    fn count(&mut self, window: &mut Window, folder: &str) {
        let mut total = Total::default();
        let mut shown = uptime_ms();
        total.add(folder, &mut |total| {
            if uptime_ms() > shown + 250 {
                shown = uptime_ms();
                self.show_total(total);
                self.show(window);
                // Ends the program if the window was closed.
                while let Some(event) = window.event(0) {
                    if event == Event::Key(KeyCode::Esc, '\0') {
                        libdelta::exit(0);
                    }
                }
            }
        });
        self.show_total(&total);
        self.show(window);
    }

    fn show_total(&mut self, total: &Total) {
        self.facts[2].1 = amount(total.bytes);
        let mut text = Text::default();
        let _ = write!(
            text,
            "{}: {}, {}: {}",
            tr("Files", "Pliki"),
            total.files,
            tr("folders", "foldery"),
            total.folders
        );
        self.facts[3].1 = text;
    }

    fn show(&self, window: &mut Window) {
        self.draw(&mut window.canvas());
        window.present();
    }

    /// Returns how far down the text reaches.
    fn draw(&self, canvas: &mut Canvas) -> i32 {
        canvas.fill(canvas.clip(), BG);
        canvas.icon(self.icon, EDGE, EDGE, ICON);
        let file = !self.facts[0].0.is_empty();
        let mut y = EDGE + if self.heading.is_empty() { 16 } else { 4 };
        if !self.heading.is_empty() {
            let font = if file { &font::TITLE } else { &font::BOLD };
            y += canvas.text_wrapped(
                font,
                Rect::new(LEFT, y, ROOM, 120),
                &self.heading,
                TEXT,
                Align::Left,
            ) + if file { 10 } else { 4 };
        }
        if !self.text.is_empty() {
            y += canvas.text_wrapped(
                &font::TEXT,
                Rect::new(LEFT, y, ROOM, 320),
                &self.text,
                TEXT,
                Align::Left,
            ) + 4;
        }
        for (name, value) in self.facts.iter().filter(|fact| !fact.0.is_empty()) {
            canvas.text(&font::TEXT, LEFT, y, name, MUTED);
            y += canvas
                .text_wrapped(
                    &font::TEXT,
                    Rect::new(VALUES, y, WIDTH - EDGE - VALUES, 80),
                    value,
                    TEXT,
                    Align::Left,
                )
                .max(LINE);
        }
        let height = canvas.height();
        let footer = Rect::new(0, height - FOOTER, WIDTH, FOOTER);
        canvas.fill(footer, PANEL);
        canvas.fill(Rect::new(0, footer.y, WIDTH, 1), BORDER);
        for (i, label) in self.buttons.iter().enumerate() {
            let area = button(self.buttons, i, height);
            canvas.rounded(area, 6, PANEL_ALT, 255);
            let edge = if i == self.selected { ACCENT } else { BORDER };
            canvas.outline(area, 6, edge);
            canvas.text_centered(&font::BOLD, area, label, TEXT);
        }
        y
    }
}

fn button(buttons: &[&str], index: usize, height: i32) -> Rect {
    const W: i32 = 104;
    let from_right = (buttons.len() - index) as i32;
    let x = WIDTH - EDGE - from_right * (W + 10) + 10;
    Rect::new(x, height - FOOTER + 12, W, 30)
}
