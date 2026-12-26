//! The question in its window: which program asks, what exactly will run, and who allows it.

use core::fmt::{self, Write};

use guardian_core::command::{self, Command};
use guardian_core::limits::TRIES;
use guardian_core::method::Proof;
use libdelta::delta_abi::{
    GUARDIAN_AWAY, GUARDIAN_CANCELLED, GUARDIAN_FAILED, GUARDIAN_NOT_ADMIN, GUARDIAN_OK,
    GUARDIAN_WAIT, GUARDIAN_WRONG, KeyCode, errno, pointer_btn,
};
use libdelta::{Shm, fs, process_user, uptime_ms};
use libdelta_ui::client::{Event, Pointer, Window};
use libdelta_ui::field::{self, Field};
use libdelta_ui::i18n::tr;
use libdelta_ui::sound::{self, Sound};
use libdelta_ui::{
    ACCENT, ACCENT_AMBER, Align, BG, BORDER, Canvas, MUTED, PANEL, PANEL_ALT, Rect, TEXT, Text,
    WARN_RED, font, icons,
};
use vfs_core::accounts::{self, Account};

use crate::programs::Program;
use crate::{Server, text_of};

pub const WIDTH: i32 = 540;
pub const EDGE: i32 = 14;
const ROOM: i32 = WIDTH - 2 * EDGE;
pub const ICON: i32 = 48;
/// Width of the names in front of the facts.
const NAMES: i32 = 84;
/// Height of a line of the command, and of a fact.
const LINE: i32 = 18;
/// Most lines of the command at a time.
const LINES: i32 = 6;
/// Space around the command in its box.
const PAD: i32 = 10;
/// Width of a character of the monospace font.
const CELL: i32 = 8;
const COLUMNS: usize = ((ROOM - 2 * PAD - 8) / CELL) as usize;
pub const BUTTON: (i32, i32) = (126, 34);

/// Keys that were meant for another window do not answer.
pub const DEAF_MS: u64 = 500;
/// The same for the button of accounts without a password, which is all that they need.
const DEAF_BUTTON_MS: u64 = 1000;
/// How long the window waits for keys before it looks at requests of other programs.
pub const LOOK_MS: u32 = 80;

pub struct Question<'a> {
    pub command: &'a Command<'a>,
    pub program: &'a Program,
    /// Names of the programs that ask.
    pub asker: &'a str,
    pub sender: usize,
    /// User number of the account.
    pub user: u32,
    pub account: &'a Account<'a>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Focus {
    Password,
    Cancel,
    Allow,
}

/// The command as text, however long it gets.
struct Shown {
    memory: Shm,
    len: usize,
}

impl Write for Shown {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let end = self.len + text.len();
        let place = self.memory.get_mut(self.len..end).ok_or(fmt::Error)?;
        place.copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}

struct View<'a> {
    question: &'a Question<'a>,
    command: &'a str,
    folder: &'a str,
    /// Lines of the command: all, those with room, and the first one in sight.
    lines: i32,
    visible: i32,
    first: i32,
    /// Its end was in sight.
    read: bool,
    field: Field,
    focus: Focus,
    problem: Text<96>,
    tries: u32,
    opened: u64,
}

impl Question<'_> {
    /// Shows the window until somebody answers. Returns one of `GUARDIAN_*`.
    pub fn ask(&self, server: &mut Server) -> u32 {
        let Ok(memory) = Shm::new(32 * 1024) else {
            return GUARDIAN_FAILED;
        };
        let mut shown = Shown { memory, len: 0 };
        let mut folder = guardian_core::Buffer::<{ command::PATH_MAX }>::default();
        let folded = command::join("/", self.command.folder(), &mut folder);
        if self.command.show(&mut shown).is_err() || folded.is_err() {
            return GUARDIAN_FAILED;
        }
        let text = text_of(&shown.memory[..shown.len]);
        // The language of the account.
        libdelta_ui::settings::load();
        let secret = self.account.has_password();
        let mut view = View {
            question: self,
            command: text,
            folder: folder.as_str(),
            lines: text.chars().count().div_ceil(COLUMNS).max(1) as i32,
            visible: LINES,
            first: 0,
            read: false,
            field: Field {
                secret: true,
                ..Field::default()
            },
            focus: if secret {
                Focus::Password
            } else {
                Focus::Cancel
            },
            problem: Text::default(),
            tries: 0,
            opened: uptime_ms(),
        };
        view.visible = view.lines.min(LINES);
        let height = view.height();
        let mut window = match Window::guardian(WIDTH as usize, height as usize, self.user) {
            Ok(window) => window,
            Err(errno::EACCES) => return GUARDIAN_AWAY,
            Err(_) => return GUARDIAN_FAILED,
        };
        // On a small screen, less of the command is in sight at a time.
        let missing = height - window.canvas().height();
        view.visible = (view.visible - (missing + LINE - 1).max(0) / LINE).max(1);
        view.read = view.visible >= view.lines;
        let code = view.run(&mut window, server);
        // The password does not stay in memory.
        view.field = Field::default();
        core::hint::black_box(&mut view.field);
        let now = uptime_ms();
        if code == GUARDIAN_CANCELLED {
            server.limits.closed(self.account.name, now);
        }
        code
    }
}

impl View<'_> {
    fn run(&mut self, window: &mut Window, server: &mut Server) -> u32 {
        self.show(window);
        self.opened = uptime_ms();
        loop {
            // The program that asked was closed, or it is not what it was.
            if process_user(self.question.sender) != Ok(self.question.user) {
                return GUARDIAN_CANCELLED;
            }
            let layout = self.layout(window.canvas().height());
            let secret = self.has_password();
            let over = |x, y| match () {
                () if secret && layout.field.contains(x, y) => Pointer::Text,
                () => Pointer::hand(layout.allow.contains(x, y) || layout.cancel.contains(x, y)),
            };
            if let Some(event) = window.event_over(LOOK_MS, over) {
                if let Some(code) = self.react(event, &layout, server) {
                    return code;
                }
                self.show(window);
            }
            // Others hear at once that they have to wait, and the login screen gets its answer.
            server.next(1);
        }
    }

    fn has_password(&self) -> bool {
        self.question.account.has_password()
    }

    /// Returns the answer once there is one.
    fn react(&mut self, event: Event, layout: &Layout, server: &mut Server) -> Option<u32> {
        let since = uptime_ms() - self.opened;
        let page = (self.visible - 1).max(1);
        match event {
            Event::Close => return Some(GUARDIAN_AWAY),
            Event::Key(KeyCode::Esc, _) => return Some(GUARDIAN_CANCELLED),
            Event::Key(KeyCode::Enter, _) if since < DEAF_MS => {}
            Event::Key(KeyCode::Enter, _) => match self.focus {
                Focus::Cancel => return Some(GUARDIAN_CANCELLED),
                _ => return self.allow(server),
            },
            Event::Key(KeyCode::Tab, _) => {
                self.focus = match self.focus {
                    Focus::Password => Focus::Cancel,
                    Focus::Cancel => Focus::Allow,
                    Focus::Allow if self.has_password() => Focus::Password,
                    Focus::Allow => Focus::Cancel,
                }
            }
            Event::Key(KeyCode::Up, _) => self.scroll(-1),
            Event::Key(KeyCode::Down, _) => self.scroll(1),
            Event::Key(KeyCode::PageUp, _) => self.scroll(-page),
            Event::Key(KeyCode::PageDown, _) => self.scroll(page),
            Event::Scroll(steps) => self.scroll(-i32::from(steps) * 2),
            Event::Key(key, character) if self.has_password() => {
                if self.field.key(key, character) {
                    self.focus = Focus::Password;
                    self.problem = Text::default();
                }
            }
            Event::Click { x, y, buttons } if buttons & pointer_btn::LEFT != 0 => {
                if layout.cancel.contains(x, y) {
                    return Some(GUARDIAN_CANCELLED);
                } else if layout.allow.contains(x, y) {
                    return self.allow(server);
                } else if self.has_password() && layout.field.contains(x, y) {
                    self.focus = Focus::Password;
                }
            }
            _ => {}
        }
        None
    }

    fn scroll(&mut self, lines: i32) {
        let last = (self.lines - self.visible).max(0);
        self.first = (self.first + lines).clamp(0, last);
        if self.first == last {
            self.read = true;
            self.problem = Text::default();
        }
    }

    fn allow(&mut self, server: &mut Server) -> Option<u32> {
        let account = self.question.account;
        let since = uptime_ms() - self.opened;
        if !self.read {
            self.problem = Text::from(tr(
                "Read the whole command first: scroll to its end.",
                "Najpierw przeczytaj całe polecenie: przewiń do końca.",
            ));
            return None;
        }
        let proof = match self.has_password() {
            true if self.field.text.is_empty() => {
                self.problem = Text::from(tr("Type the password.", "Wpisz hasło."));
                self.focus = Focus::Password;
                return None;
            }
            true => Proof::Password(&self.field.text),
            false if since < DEAF_BUTTON_MS => return None,
            false => Proof::Presence,
        };
        // As it is now: the account may have changed since the window was opened.
        let file = fs::read(accounts::FILE);
        let text = file.as_deref().map_or("", text_of);
        if accounts::find(text, account.name).is_none_or(|now| !now.admin) {
            return Some(GUARDIAN_NOT_ADMIN);
        }
        let (code, number) = server.check(text, account.name, proof);
        self.problem = Text::default();
        match code {
            GUARDIAN_OK => return Some(GUARDIAN_OK),
            GUARDIAN_WAIT => {
                let seconds = number.div_ceil(1000);
                let _ = match libdelta_ui::i18n::polish() {
                    true => write!(self.problem, "Za dużo złych haseł. Poczekaj {seconds} s."),
                    false => write!(self.problem, "Too many wrong passwords. Wait {seconds} s."),
                };
            }
            GUARDIAN_WRONG => {
                self.tries += 1;
                if self.tries >= TRIES {
                    return Some(GUARDIAN_WRONG);
                }
                self.field.text = Text::default();
                self.problem = Text::from(tr("The password is wrong.", "Hasło jest złe."));
            }
            code => return Some(code),
        }
        sound::play(Sound::Error);
        self.focus = Focus::Password;
        None
    }

    fn show(&self, window: &mut Window) {
        self.draw(&mut window.canvas());
        window.present();
    }

    /// What is known about the program, with the height of each.
    fn facts(&self) -> [(&'static str, &str, i32); 3] {
        let height = |value: &str| Canvas::wrapped_height(&font::TEXT, ROOM - NAMES, value);
        [
            (tr("Asks", "Prosi"), self.question.asker),
            (
                tr("Program", "Program"),
                self.question.program.path.as_str(),
            ),
            (tr("Folder", "Folder"), self.folder),
        ]
        .map(|(name, value)| (name, value, height(value).max(LINE) + 4))
    }

    /// Height of the window with `visible` lines of the command.
    fn height(&self) -> i32 {
        self.layout(0).end
    }

    fn layout(&self, height: i32) -> Layout {
        let mut y = 74;
        let command = Rect::new(EDGE, y, ROOM, self.visible * LINE + 2 * PAD - 4);
        y += command.h + 12;
        let facts = y;
        y += self.facts().iter().map(|fact| fact.2).sum::<i32>();
        let warning = y;
        if !self.question.program.of_system() {
            y += 24;
        }
        let label = y + 6;
        let field = Rect::new(EDGE, label + 20, ROOM, field::HEIGHT);
        let problem = match self.has_password() {
            true => field.y + field.h + 8,
            false => label + 40,
        };
        let end = problem + 20 + BUTTON.1 + EDGE;
        let bottom = if height > 0 { height } else { end };
        let button = |from_right: i32| {
            let x = WIDTH - EDGE - from_right * (BUTTON.0 + 10) + 10;
            Rect::new(x, bottom - EDGE - BUTTON.1, BUTTON.0, BUTTON.1)
        };
        Layout {
            command,
            facts,
            warning,
            label,
            field,
            problem,
            cancel: button(2),
            allow: button(1),
            end,
        }
    }

    fn draw(&self, canvas: &mut Canvas) {
        let layout = self.layout(canvas.height());
        canvas.fill(canvas.clip(), PANEL);
        canvas.icon(&icons::GUARDIAN, EDGE, 8, ICON);
        let x = EDGE + ICON + 14;
        let title = tr("Run as administrator?", "Uruchomić jako administrator?");
        canvas.text(&font::TITLE, x, 12, title, TEXT);
        let text = tr(
            "This command gets all rights on this computer.",
            "To polecenie dostanie wszystkie prawa na tym komputerze.",
        );
        canvas.text(&font::TEXT, x, 42, text, MUTED);
        self.draw_command(canvas, layout.command);
        let mut y = layout.facts;
        for (name, value, height) in self.facts() {
            canvas.text(&font::TEXT, EDGE, y, name, MUTED);
            let place = Rect::new(EDGE + NAMES, y, ROOM - NAMES, height);
            canvas.text_wrapped(&font::TEXT, place, value, TEXT, Align::Left);
            y += height;
        }
        if !self.question.program.of_system() {
            let text = tr(
                "This program is not a part of the system. Allow it only if you trust it.",
                "Ten program nie jest częścią systemu. Zezwól tylko, jeśli mu ufasz.",
            );
            canvas.icon(&icons::WARNING, EDGE, layout.warning - 3, 18);
            canvas.text(&font::TEXT, EDGE + 26, layout.warning, text, ACCENT_AMBER);
        }
        let mut label = Text::<96>::default();
        let name = self.question.account.name;
        if self.has_password() {
            let _ = write!(label, "{} {name}", tr("Password of", "Hasło konta"));
            canvas.text(&font::TEXT, EDGE, layout.label, &label, MUTED);
            let active = self.focus == Focus::Password;
            self.field.draw(canvas, layout.field, active, "");
        } else {
            let text = tr(
                "has no password: allow only what you have started yourself.",
                "nie ma hasła: zezwalaj tylko na to, co uruchamiasz.",
            );
            let _ = write!(label, "{name} {text}");
            canvas.text(&font::TEXT, EDGE, layout.label, &label, MUTED);
        }
        canvas.text(&font::TEXT, EDGE, layout.problem, &self.problem, WARN_RED);
        let ready = self.read && (!self.has_password() || !self.field.text.is_empty());
        for (area, text, focus) in [
            (layout.cancel, tr("Cancel", "Anuluj"), Focus::Cancel),
            (layout.allow, tr("Allow", "Zezwól"), Focus::Allow),
        ] {
            let kind = match focus {
                Focus::Allow if ready => Button::Main,
                Focus::Allow => Button::NotYet,
                _ => Button::Plain,
            };
            button(canvas, area, text, kind, self.focus == focus);
        }
    }

    fn draw_command(&self, canvas: &mut Canvas, area: Rect) {
        canvas.rounded(area, 8, BG, 255);
        canvas.outline(area, 8, BORDER);
        let mut starts = self.command.char_indices().map(|(place, _)| place);
        let mut starts = core::iter::from_fn(|| {
            let start = starts.next()?;
            // The other characters of the line.
            let _ = starts.by_ref().take(COLUMNS - 1).count();
            Some(start)
        });
        let mut start = starts.by_ref().nth(self.first as usize);
        let mut y = area.y + PAD + 1;
        for _ in 0..self.visible {
            let Some(from) = start else { break };
            start = starts.next();
            let line = &self.command[from..start.unwrap_or(self.command.len())];
            canvas.text(&font::MONO, area.x + PAD, y, line, ACCENT_AMBER);
            y += LINE;
        }
        if self.lines > self.visible {
            let bar = Rect::new(area.x + area.w - 9, area.y + 6, 5, area.h - 12);
            canvas.rounded(bar, 2, PANEL_ALT, 255);
            let length = (bar.h * self.visible / self.lines).max(12);
            let last = (self.lines - self.visible).max(1);
            let place = bar.y + (bar.h - length) * self.first / last;
            canvas.rounded(Rect::new(bar.x, place, bar.w, length), 2, ACCENT, 255);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Main,
    Plain,
    /// Something else has to happen first.
    NotYet,
}

pub fn button(canvas: &mut Canvas, area: Rect, text: &str, kind: Button, has_focus: bool) {
    let (back, color) = match kind {
        Button::Main => (ACCENT, BG),
        Button::Plain => (PANEL_ALT, TEXT),
        Button::NotYet => (PANEL_ALT, MUTED),
    };
    canvas.rounded(area, 8, back, 255);
    if has_focus {
        canvas.outline(area.grow(3), 10, ACCENT);
    } else if kind != Button::Main {
        canvas.outline(area, 8, BORDER);
    }
    canvas.text_centered(&font::BOLD, area, text, color);
}

/// Where everything is.
struct Layout {
    command: Rect,
    facts: i32,
    warning: i32,
    label: i32,
    field: Rect,
    problem: i32,
    cancel: Rect,
    allow: Rect,
    end: i32,
}
