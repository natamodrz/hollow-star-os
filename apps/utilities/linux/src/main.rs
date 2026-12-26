#![no_std]
#![no_main]

//! Linux: looks after the files of programs made for Linux (`lin-compat`). It chooses the folder
//! that they see as `/`, copies the system there, opens its terminal and updates it with `apt`.

mod copy;

use core::fmt::Write;

use libdelta::delta_abi::{KeyCode, errno};
use libdelta::{Result, fs, println, uptime_ms};
use libdelta_ui::client::{self, Event, Pointer, Window};
use libdelta_ui::field::Field;
use libdelta_ui::i18n::tr;
use libdelta_ui::linux::{self, Root};
use libdelta_ui::{
    ACCENT, ACCENT_AMBER, BG, BORDER, Canvas, MUTED, OK_GREEN, PANEL, PANEL_ALT, Rect, TEXT, Text,
    WARN_RED, font, icons,
};

const WIDTH: i32 = 600;
const HEIGHT: i32 = 470;
const MARGIN: i32 = 20;
const LIST: i32 = 196;
const ROW: i32 = 40;
const MOST: usize = 4;
/// Time between two pictures while copying.
const PICTURE_MS: u64 = 100;

#[derive(Clone, Copy, Default)]
struct Place {
    root: Root,
    /// It has a Linux system, and a complete one.
    system: bool,
    /// Free space of its partition, if that is known.
    free: Option<u64>,
}

impl Place {
    fn new(root: &str, free: Option<u64>) -> Self {
        let mut mark = Text::<128>::from(root);
        mark.push_str(copy::MARK);
        Self {
            root: Root::from(root),
            system: linux::is_system(root) && fs::stat(&mark).is_err(),
            free,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Terminal,
    Update,
    /// Adds what the small Debian of the package leaves out.
    Full,
    /// Uses the chosen folder, or copies the system there first.
    Use,
    Select(usize),
    Type,
}

struct Tool {
    layer: bool,
    /// Whether the system has the script of `linux -f`.
    can_grow: bool,
    admin: bool,
    /// The folder that is used now.
    root: Root,
    name: Text<64>,
    places: [Place; MOST],
    count: usize,
    selected: usize,
    /// Another folder, typed or dropped here.
    field: Field,
    typing: bool,
    /// The user was asked and has to press the button again.
    asked: bool,
    message: Option<(Text<120>, u32)>,
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    match run() {
        Ok(()) => 0,
        Err(code) => {
            println!("Linux ended: error {code}");
            1
        }
    }
}

fn run() -> Result<()> {
    let mut window = Window::open("Linux", WIDTH as usize, HEIGHT as usize)?;
    let mut tool = Tool {
        layer: false,
        can_grow: false,
        admin: fs::session().is_none_or(|session| session.admin),
        root: Root::default(),
        name: Text::default(),
        places: [Place::default(); MOST],
        count: 0,
        selected: 0,
        field: Field::default(),
        typing: false,
        asked: false,
        message: None,
    };
    tool.look();
    loop {
        draw(&mut window.canvas(), &tool);
        window.present();
        let hand = |x, y| Pointer::hand(action_at(&tool, x, y).is_some());
        match window.event_over(30_000, hand) {
            Some(Event::Key(KeyCode::Esc, _)) if tool.typing => tool.typing = false,
            Some(Event::Key(KeyCode::Esc, _)) => return Ok(()),
            Some(Event::Key(KeyCode::Enter, _)) if tool.typing => tool.take_field(),
            Some(Event::Key(key, character)) if tool.typing => {
                tool.field.key(key, character);
            }
            Some(Event::Key(KeyCode::Up, _)) => tool.select(tool.selected.saturating_sub(1)),
            Some(Event::Key(KeyCode::Down, _)) => tool.select(tool.selected + 1),
            Some(Event::Key(KeyCode::Enter, _)) => tool.act(Action::Use, &mut window),
            Some(Event::Click { x, y, buttons: 1 }) => {
                tool.typing = false;
                if let Some(action) = action_at(&tool, x, y) {
                    tool.act(action, &mut window);
                }
            }
            Some(Event::Drop { path, .. }) => {
                if fs::stat(&path).is_ok_and(|stat| stat.is_dir) {
                    tool.field.text = Text::from(&*path);
                    tool.take_field();
                }
            }
            // Something may have been installed meanwhile.
            None | Some(Event::Settings) => tool.look(),
            _ => {}
        }
    }
}

impl Tool {
    /// Finds out what is there.
    fn look(&mut self) {
        self.layer = fs::stat(linux::PROGRAM).is_ok();
        self.root = linux::root();
        self.name = system_name(&self.root);
        let mut script = self.root;
        script.push_str(linux::FULL);
        self.can_grow = fs::stat(&script).is_ok();
        let chosen = self.places[self.selected].root;
        let mut places = [Place::default(); MOST];
        let mut count = 0;
        let mut add = |root: &str, free: Option<u64>| {
            if count < MOST && !places[..count].iter().any(|p: &Place| *p.root == *root) {
                places[count] = Place::new(root, free);
                count += 1;
            }
        };
        let mut found = [(Root::default(), 0); 8];
        let mut partitions = 0;
        let _ = fs::partitions(|part| {
            // FAT32 cannot have all the names that Linux uses.
            if part.writable && !part.kind.starts_with("FAT") && partitions < found.len() {
                found[partitions] = (Root::from(part.path.trim_end_matches('/')), part.free_bytes);
                partitions += 1;
            }
        });
        let found = &found[..partitions];
        // The longest one that fits is its partition.
        let free = |path: &str| {
            let on = |mount: &str| {
                let rest = path.strip_prefix(mount);
                rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
            };
            let its = found.iter().filter(|(mount, _)| on(mount));
            its.max_by_key(|(mount, _)| mount.len()).map(|f| f.1)
        };
        add(&self.root, free(&self.root));
        add(linux::USUAL, free(linux::USUAL));
        if !self.field.text.is_empty() {
            add(&self.field.text, free(&self.field.text));
        }
        for (mount, bytes) in found {
            // That of the accounts has the usual place already, and that of our system is small.
            let ours = linux::USUAL.starts_with(&**mount) || linux::PROGRAM.starts_with(&**mount);
            if !mount.is_empty() && !ours {
                let mut path = *mount;
                path.push_str("/linux");
                add(&path, Some(*bytes));
            }
        }
        (self.places, self.count) = (places, count);
        let same = places[..count].iter().position(|p| *p.root == *chosen);
        self.selected = same.unwrap_or(0);
    }

    fn select(&mut self, index: usize) {
        self.selected = index.min(self.count - 1);
        self.asked = false;
        self.message = None;
    }

    /// The folder that was typed becomes one of the list.
    fn take_field(&mut self) {
        self.typing = false;
        let path = Text::<96>::from(self.field.text.trim_end_matches('/'));
        let parts = path.split('/').skip(1);
        let safe = parts.clone().count() > 0
            && path.starts_with('/')
            && parts.clone().all(|part| !matches!(part, "" | "." | ".."));
        if !safe {
            self.say(
                tr(
                    "Type a whole path, such as /usb1/linux.",
                    "Wpisz całą ścieżkę, na przykład /usb1/linux.",
                ),
                WARN_RED,
            );
            return;
        }
        self.field.text = path;
        self.look();
        let place = self.places[..self.count]
            .iter()
            .position(|p| *p.root == *path);
        self.select(place.unwrap_or(self.selected));
    }

    fn say(&mut self, text: &str, color: u32) {
        self.message = Some((Text::from(text), color));
    }

    fn act(&mut self, action: Action, window: &mut Window) {
        match action {
            Action::Select(index) => self.select(index),
            Action::Type => self.typing = true,
            Action::Terminal => self.open_terminal(""),
            Action::Update if !self.admin => self.refuse(),
            Action::Update => self.open_terminal("-u"),
            Action::Full if !self.admin => self.refuse(),
            Action::Full => self.open_terminal("-f"),
            Action::Use if !self.admin => self.refuse(),
            Action::Use => self.use_selected(window),
        }
    }

    fn refuse(&mut self) {
        self.say(
            tr(
                "Only an administrator can do this.",
                "Tylko administrator może to zrobić.",
            ),
            WARN_RED,
        );
    }

    fn open_terminal(&mut self, argument: &str) {
        let mut text = Text::<64>::from("Terminal:");
        let _ = write!(text, "{}{argument}", linux::TERMINAL);
        if client::open_path(0, &text).is_err() {
            self.say(
                tr("The Terminal did not start.", "Terminal nie uruchomił się."),
                WARN_RED,
            );
        }
    }

    fn use_selected(&mut self, window: &mut Window) {
        let place = self.places[self.selected];
        if *place.root == *self.root {
            return;
        }
        if !place.system {
            if !self.asked {
                self.asked = true;
                self.say(
                    tr(
                        "This copies the system there and uses the copy. Press the button again.",
                        "System zostanie tam skopiowany i użyty. Naciśnij przycisk jeszcze raz.",
                    ),
                    ACCENT_AMBER,
                );
                return;
            }
            self.asked = false;
            if let Err(code) = self.copy_to(&place.root, window) {
                let mut text = Text::<120>::default();
                let _ = match code {
                    errno::EINTR => write!(text, "{}", tr("Stopped.", "Przerwano.")),
                    code => write!(
                        text,
                        "{} {code}.",
                        tr("The copy failed: error", "Kopiowanie nie udało się: błąd")
                    ),
                };
                self.say(&text, WARN_RED);
                return;
            }
        }
        match linux::set_root(&place.root) {
            Ok(()) => {
                self.look();
                self.say(
                    tr(
                        "New Linux programs use this folder.",
                        "Nowe programy z Linuksa używają tego folderu.",
                    ),
                    OK_GREEN,
                );
            }
            Err(_) => self.say(
                tr("The choice was not saved.", "Nie zapisano wyboru."),
                WARN_RED,
            ),
        }
    }

    /// Copies the present system and shows how far it is. Esc stops it.
    fn copy_to(&mut self, to: &str, window: &mut Window) -> Result<()> {
        let from = self.root;
        let inside = |path: &str, folder: &str| {
            let rest = path.strip_prefix(folder);
            rest.is_some_and(|rest| rest.starts_with('/'))
        };
        if !linux::is_system(&from) || inside(to, &from) || inside(&from, to) {
            return Err(errno::EINVAL);
        }
        let mut show = |part: usize, all: usize| {
            draw_progress(&mut window.canvas(), part, all);
            window.present();
            !matches!(
                window.event(0),
                Some(Event::Key(KeyCode::Esc, _) | Event::Click { .. })
            )
        };
        show(0, 1);
        let all = copy::count(&from)?;
        let (mut part, mut last) = (0, 0);
        copy::all(&from, to, &mut || {
            part += 1;
            let now = uptime_ms();
            if now - last < PICTURE_MS {
                return true;
            }
            last = now;
            show(part, all)
        })
    }
}

/// `PRETTY_NAME` of `os-release`.
fn system_name(root: &str) -> Text<64> {
    // The one in `etc` is a link to this one.
    for name in ["usr/lib/os-release", "etc/os-release"] {
        let Ok(file) = copy::joined(root, name).and_then(|path| fs::read(&path)) else {
            continue;
        };
        let text = core::str::from_utf8(&file).unwrap_or("");
        let mut names = text.lines().filter_map(|l| l.strip_prefix("PRETTY_NAME="));
        if let Some(name) = names.next() {
            return Text::from(name.trim_matches('"'));
        }
    }
    Text::default()
}

fn terminal_button() -> Rect {
    Rect::new(WIDTH - MARGIN - 288, 104, 138, 36)
}

fn update_button() -> Rect {
    Rect::new(WIDTH - MARGIN - 140, 104, 140, 36)
}

fn full_button() -> Rect {
    Rect::new(WIDTH - MARGIN - 436, 104, 138, 36)
}

fn row(index: usize) -> Rect {
    let y = LIST + index as i32 * ROW;
    Rect::new(MARGIN, y, WIDTH - 2 * MARGIN, ROW - 6)
}

fn field_area() -> Rect {
    let y = LIST + MOST as i32 * ROW + 6;
    Rect::new(MARGIN, y, WIDTH - 2 * MARGIN, 32)
}

fn use_button() -> Rect {
    Rect::new(WIDTH - MARGIN - 190, HEIGHT - 50, 190, 36)
}

fn action_at(tool: &Tool, x: i32, y: i32) -> Option<Action> {
    let ready = tool.layer && tool.places[0].system;
    let buttons = [
        (terminal_button(), Action::Terminal, ready),
        (update_button(), Action::Update, ready),
        (full_button(), Action::Full, ready && tool.can_grow),
        (use_button(), Action::Use, can_use(tool)),
        (field_area(), Action::Type, true),
    ];
    let rows = (0..tool.count).map(|i| (row(i), Action::Select(i), true));
    let mut all = buttons.into_iter().chain(rows);
    all.find(|(area, _, active)| *active && area.contains(x, y))
        .map(|(_, action, _)| action)
}

fn can_use(tool: &Tool) -> bool {
    let place = &tool.places[tool.selected];
    *place.root != *tool.root && (place.system || tool.places[0].system)
}

fn draw_button(canvas: &mut Canvas, area: Rect, text: &str, active: bool, main: bool) {
    let (back, color) = match (active, main) {
        (false, _) => (PANEL, MUTED),
        (true, false) => (PANEL_ALT, TEXT),
        (true, true) => (ACCENT, BG),
    };
    canvas.rounded(area, 8, back, 255);
    if !main || !active {
        canvas.outline(area, 8, BORDER);
    }
    canvas.text_centered(&font::BOLD, area, text, color);
}

fn draw(canvas: &mut Canvas, tool: &Tool) {
    canvas.fill(canvas.clip(), BG);
    canvas.scaled_icon(&icons::LINUX, Rect::new(MARGIN, 18, 60, 60));
    let x = MARGIN + 76;
    let ready = tool.layer && tool.places[0].system;
    let name = match &*tool.name {
        "" => tr("No Linux system", "Brak systemu Linux"),
        name => name,
    };
    canvas.text(&font::TITLE, x, 22, name, TEXT);
    let line = match (tool.layer, ready) {
        (false, _) => tr(
            "Install the package Linux.hspkg first. It needs a 64-bit computer.",
            "Najpierw zainstaluj paczkę Linux.hspkg. Wymaga komputera 64-bitowego.",
        ),
        (true, false) => tr(
            "Choose a folder with a Linux system.",
            "Wybierz folder z systemem Linux.",
        ),
        (true, true) => tr(
            "Programs from Linux are in Start, in the folder Linux.",
            "Programy z Linuksa są w menu Start, w folderze Linux.",
        ),
    };
    canvas.text(&font::TEXT, x, 54, line, MUTED);
    let terminal = tr("Terminal", "Terminal");
    draw_button(canvas, terminal_button(), terminal, ready, false);
    let update = tr("Update", "Aktualizuj");
    draw_button(canvas, update_button(), update, ready && tool.admin, false);
    if tool.can_grow {
        let full = tr("Full Debian", "Pełny Debian");
        draw_button(canvas, full_button(), full, ready && tool.admin, false);
    } else {
        let hint = tr("Its shell and its packages:", "Jego powłoka i paczki:");
        canvas.text(&font::TEXT, MARGIN, 114, hint, TEXT);
    }
    canvas.fill(Rect::new(MARGIN, 156, WIDTH - 2 * MARGIN, 1), BORDER);
    let title = tr("Where the system is", "Gdzie jest system");
    canvas.text(&font::BOLD, MARGIN, 170, title, ACCENT_AMBER);
    for (i, place) in tool.places[..tool.count].iter().enumerate() {
        draw_place(canvas, row(i), place, i == tool.selected, i == 0);
    }
    let hint = tr(
        "Another folder: type its path or drop it here",
        "Inny folder: wpisz ścieżkę albo upuść go tutaj",
    );
    tool.field.draw(canvas, field_area(), tool.typing, hint);
    if let Some((text, color)) = &tool.message {
        let width = use_button().x - MARGIN - 12;
        canvas.text_wrapped(
            &font::TEXT,
            Rect::new(MARGIN, HEIGHT - 50, width, 40),
            text,
            *color,
            libdelta_ui::Align::Left,
        );
    }
    let text = match tool.places[tool.selected].system {
        true => tr("Use this folder", "Użyj tego folderu"),
        false => tr("Copy it here", "Skopiuj tutaj"),
    };
    let active = can_use(tool) && tool.admin;
    draw_button(canvas, use_button(), text, active, true);
}

fn draw_place(canvas: &mut Canvas, area: Rect, place: &Place, selected: bool, used: bool) {
    canvas.rounded(area, 8, if selected { PANEL_ALT } else { PANEL }, 255);
    canvas.outline(area, 8, if selected { ACCENT } else { BORDER });
    let (x, y) = (area.x + 18, area.y + area.h / 2);
    canvas.rounded(Rect::new(x - 6, y - 6, 12, 12), 6, BORDER, 255);
    if used {
        canvas.rounded(Rect::new(x - 4, y - 4, 8, 8), 4, ACCENT, 255);
    }
    let y = area.y + 9;
    canvas.text(&font::BOLD, x + 16, y, &place.root, TEXT);
    let mut about = Text::<64>::default();
    let state = match (used, place.system) {
        (true, true) => tr("used now", "używany teraz"),
        (false, true) => tr("has a system", "ma system"),
        (_, false) => tr("empty", "pusty"),
    };
    about.push_str(state);
    if let Some(free) = place.free {
        let free = free >> 20;
        let label = tr("free", "wolne");
        let _ = match free {
            0..1024 => write!(about, "  •  {free} MiB {label}"),
            _ => write!(
                about,
                "  •  {}.{} GiB {label}",
                free >> 10,
                ((free & 1023) * 10) >> 10
            ),
        };
    }
    let x = area.x + area.w - 12 - font::TEXT.width(&about);
    let color = if used { OK_GREEN } else { MUTED };
    canvas.text(&font::TEXT, x, y, &about, color);
}

fn draw_progress(canvas: &mut Canvas, part: usize, all: usize) {
    let area = Rect::new(0, HEIGHT - 62, WIDTH, 62);
    canvas.fill(area, BG);
    let mut text = Text::<96>::default();
    let _ = match part {
        0 => write!(text, "{}", tr("Counting the files…", "Liczenie plików…")),
        _ => write!(
            text,
            "{} {part} / {all}   {}",
            tr("Copying files:", "Kopiowanie plików:"),
            tr("[Esc] Stop", "[Esc] Przerwij")
        ),
    };
    canvas.text(&font::TEXT, MARGIN, area.y + 8, &text, TEXT);
    let bar = Rect::new(MARGIN, area.y + 34, WIDTH - 2 * MARGIN, 8);
    canvas.rounded(bar, 4, PANEL_ALT, 255);
    let done = (bar.w as usize * part.min(all) / all.max(1)) as i32;
    canvas.rounded(Rect::new(bar.x, bar.y, done.max(8), bar.h), 4, ACCENT, 255);
}
