//! The page of Guardian: which programs may use the network, and whether the keys of the owner count.
//! Everybody sees it. A change is a command `guard ...`, for which Guardian asks in its own window, so
//! this program needs no rights of its own.

use core::fmt::Write;

use guardian_core::firewall::{self, RULES, Rule, Rules};
use guardian_core::signed::{OWN_KEYS, Own};
use libdelta::delta_abi::{
    APP_NAME, GUARDIAN_AWAY, GUARDIAN_BUSY, GUARDIAN_CANCELLED, GUARDIAN_NOT_ADMIN, GUARDIAN_OK,
    GUARDIAN_WAIT, IpcMessage, KeyCode, MSG_NET_APPS, NET_NO_APP, SVC_NET,
};
use libdelta::{Shm, fs, guardian, port_call, service_lookup, wait_pid};
use libdelta_ui::client::Event;
use libdelta_ui::i18n::tr;
use libdelta_ui::sound::{self, Sound};
use libdelta_ui::{
    ACCENT, ACCENT_AMBER, BG, BORDER, Canvas, MUTED, OK_GREEN, PANEL, PANEL_ALT, Rect, TEXT, Text,
    WARN_RED, font,
};

/// English title of the page in `pages.txt`.
pub const TITLE: &str = "Guardian";
const ROW: i32 = 40;
const PILL: i32 = 26;
const GAP: i32 = 6;
/// Space between the edge of a row and its texts.
const INSET: i32 = 14;
/// Height of the title above the programs.
const HEADING: i32 = 34;
/// Rows above the programs.
const FIXED: usize = 2;
const PROGRAMS: usize = 48;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Row {
    /// Programs without a rule.
    New,
    Developer,
    Program(usize),
}

impl Row {
    fn at(index: usize) -> Self {
        match index {
            0 => Self::New,
            1 => Self::Developer,
            _ => Self::Program(index - FIXED),
        }
    }

    /// What can be chosen, in the order of [`Page::chosen`].
    fn choices(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::New => &[("Allow", "Wpuść"), ("Ask", "Pytaj"), ("Block", "Zablokuj")],
            Self::Developer => &[("Off", "Wyłączony"), ("On", "Włączony")],
            Self::Program(_) => &[
                ("Allow", "Wpuść"),
                ("Block", "Zablokuj"),
                ("No rule", "Bez reguły"),
            ],
        }
    }
}

#[derive(Clone, Copy)]
struct Program {
    app: Text<APP_NAME>,
    rule: Option<bool>,
}

pub struct Page {
    new: Rule,
    developer: bool,
    /// Keys of the owner.
    keys: usize,
    programs: [Option<Program>; PROGRAMS],
    count: usize,
    active: usize,
    /// First program that is shown.
    first: usize,
    message: Option<(&'static str, bool)>,
}

fn text_of(file: &libdelta::Result<Shm>) -> &str {
    core::str::from_utf8(file.as_deref().unwrap_or(&[])).unwrap_or("")
}

impl Page {
    pub fn new() -> Self {
        Self {
            new: Rule::Allow,
            developer: false,
            keys: 0,
            programs: [None; PROGRAMS],
            count: 0,
            active: 0,
            first: 0,
            message: None,
        }
    }

    /// Looks again, before it is drawn. That is about once a second if nothing happens.
    pub fn refresh(&mut self) {
        let index = self.active.checked_sub(FIXED);
        let active = index.and_then(|index| self.program(index)).map(|p| p.app);
        self.read();
        // The same program stays chosen if others come before it.
        let is_active = |program: &Option<Program>| program.map(|p| p.app) == active;
        if active.is_some()
            && let Some(index) = self.programs[..self.count].iter().position(is_active)
        {
            self.active = FIXED + index;
        }
        self.active = self.active.min(FIXED + self.count - 1);
        self.first = self.first.min(self.count.saturating_sub(1));
    }

    fn read(&mut self) {
        let file = fs::read(OWN_KEYS);
        let own = Own(text_of(&file));
        (self.developer, self.keys) = (own.developer(), own.keys().count());
        let file = fs::read(RULES);
        let rules = Rules(text_of(&file));
        self.new = rules.new_ones();
        self.count = 0;
        for (app, _) in rules.all() {
            self.add(app, rules.own(app));
        }
        // The others that wanted to use the network since the start of the computer.
        let Ok(net) = service_lookup(SVC_NET) else {
            return;
        };
        for index in 0..PROGRAMS as u32 {
            let mut request = IpcMessage::new(MSG_NET_APPS);
            request.flags = index;
            let Ok(reply) = port_call(net, &request) else {
                break;
            };
            if reply.flags == NET_NO_APP {
                break;
            }
            let app = core::str::from_utf8(reply.payload()).unwrap_or("");
            self.add(app, rules.own(app));
        }
    }

    fn add(&mut self, app: &str, rule: Option<bool>) {
        let known = |program: &Option<Program>| program.is_some_and(|p| &*p.app == app);
        if !firewall::is_app(app)
            || self.count == PROGRAMS
            || self.programs[..self.count].iter().any(known)
        {
            return;
        }
        let app = Text::from(app);
        self.programs[self.count] = Some(Program { app, rule });
        self.count += 1;
    }

    fn program(&self, index: usize) -> Option<&Program> {
        self.programs[..self.count].get(index)?.as_ref()
    }

    /// Which choice of a row holds now.
    fn chosen(&self, row: Row) -> usize {
        match row {
            Row::New => match self.new {
                Rule::Allow => 0,
                Rule::Ask => 1,
                Rule::Block => 2,
            },
            Row::Developer => self.developer.into(),
            Row::Program(index) => match self.program(index).and_then(|p| p.rule) {
                Some(true) => 0,
                Some(false) => 1,
                None => 2,
            },
        }
    }

    /// How many programs fit under the other rows.
    fn visible(area: Rect) -> usize {
        ((area.h - FIXED as i32 * ROW - HEADING) / ROW).max(1) as usize
    }

    /// The place of a row, `None` while it is not in sight.
    fn place(&self, area: Rect, index: usize) -> Option<Rect> {
        let top = index as i32 * ROW;
        let y = match index.checked_sub(FIXED) {
            None => top,
            Some(program) => {
                let shown = program.checked_sub(self.first)?;
                if shown >= Self::visible(area) {
                    return None;
                }
                (FIXED + shown) as i32 * ROW + HEADING
            }
        };
        Some(Rect::new(area.x, area.y + y, area.w, ROW - 4))
    }

    /// The choices of a row from left to right.
    fn pills(row: Row, place: Rect) -> impl Iterator<Item = (usize, Rect, &'static str)> {
        let choices = row.choices().iter().map(|names| tr(names.0, names.1));
        let width = |name: &str| font::TEXT.width(name) + 24;
        let all: i32 = choices.clone().map(|name| width(name) + GAP).sum();
        let mut x = place.x + place.w - INSET + GAP - all;
        choices.enumerate().map(move |(i, name)| {
            let pill = Rect::new(x, place.y + (place.h - PILL) / 2, width(name), PILL);
            x += pill.w + GAP;
            (i, pill, name)
        })
    }

    /// The row and the choice at a point.
    fn hit(&self, area: Rect, x: i32, y: i32) -> Option<(usize, usize)> {
        (0..FIXED + self.count).find_map(|index| {
            let place = self.place(area, index)?;
            let mut pills = Self::pills(Row::at(index), place);
            let pill = pills.find(|(_, pill, _)| pill.contains(x, y))?;
            Some((index, pill.0))
        })
    }

    pub fn clickable(&self, area: Rect, x: i32, y: i32) -> bool {
        self.hit(area, x, y).is_some()
    }

    pub fn handle(&mut self, event: Event, area: Rect) {
        if matches!(event, Event::Key(..) | Event::Click { .. }) {
            self.message = None;
        }
        let last = FIXED + self.count - 1;
        match event {
            Event::Key(KeyCode::Up, _) => self.go(self.active.saturating_sub(1), area),
            Event::Key(KeyCode::Down, _) => self.go((self.active + 1).min(last), area),
            Event::Key(key @ (KeyCode::Left | KeyCode::Right), _) => {
                let row = Row::at(self.active);
                let (now, count) = (self.chosen(row), row.choices().len());
                let next = match key {
                    KeyCode::Left => now.checked_sub(1),
                    _ => Some(now + 1).filter(|next| *next < count),
                };
                if let Some(next) = next {
                    self.choose(row, next);
                }
            }
            Event::Scroll(steps) => {
                let most = self.count.saturating_sub(Self::visible(area));
                let first = self.first as i32 - i32::from(steps);
                self.first = first.clamp(0, most as i32) as usize;
            }
            Event::Click { x, y, .. } => {
                if let Some((index, choice)) = self.hit(area, x, y) {
                    self.active = index;
                    if self.chosen(Row::at(index)) != choice {
                        self.choose(Row::at(index), choice);
                    }
                }
            }
            _ => {}
        }
    }

    fn go(&mut self, index: usize, area: Rect) {
        self.active = index;
        if let Some(program) = index.checked_sub(FIXED) {
            let least = (program + 1).saturating_sub(Self::visible(area));
            self.first = self.first.clamp(least, program);
        }
    }

    /// Lets Guardian ask, and `guard` change it.
    fn choose(&mut self, row: Row, choice: usize) {
        // Every argument ends with a zero byte. An empty one ends the list, another one the
        // variables, of which there are none.
        let mut info = Text::<256>::default();
        let _ = match row {
            Row::New => {
                let word = [Rule::Allow, Rule::Ask, Rule::Block][choice].word();
                write!(info, "guard\0firewall\0{word}\0\0\0")
            }
            Row::Developer => {
                let word = ["off", "on"][choice];
                write!(info, "guard\0developer\0{word}\0\0\0")
            }
            Row::Program(index) => {
                let Some(program) = self.program(index) else {
                    return;
                };
                let word = ["allow", "block", "forget"][choice];
                write!(info, "guard\0firewall\0{word}\0{}\0\0\0", &*program.app)
            }
        };
        let failed = tr("Guardian does not answer.", "Guardian nie odpowiada.");
        let (text, good) = match guardian::run(info.as_bytes(), "", "") {
            Ok(reply) => match reply.code {
                GUARDIAN_OK => match wait_pid(reply.number() as usize) {
                    Ok(0) => (tr("Saved.", "Zapisano."), true),
                    _ => (tr("It did not work.", "Nie udało się."), false),
                },
                GUARDIAN_NOT_ADMIN => (
                    tr(
                        "Only an administrator can change this.",
                        "Tylko administrator może to zmienić.",
                    ),
                    false,
                ),
                GUARDIAN_CANCELLED => (
                    tr(
                        "Guardian did not get your permission. Nothing was changed.",
                        "Guardian nie dostał Twojej zgody. Nic nie zmieniono.",
                    ),
                    false,
                ),
                GUARDIAN_BUSY | GUARDIAN_WAIT | GUARDIAN_AWAY => (
                    tr(
                        "Guardian cannot ask now. Try again in a while.",
                        "Guardian nie może teraz zapytać. Spróbuj za chwilę.",
                    ),
                    false,
                ),
                _ => (failed, false),
            },
            Err(_) => (failed, false),
        };
        self.message = Some((text, good));
        if !good {
            sound::play(Sound::Exclamation);
        }
    }

    /// The hint at the bottom of the window.
    pub fn hint(&self) -> (&str, u32) {
        if let Some((text, good)) = self.message {
            return (text, if good { OK_GREEN } else { WARN_RED });
        }
        let text = match Row::at(self.active) {
            Row::Developer => tr(
                "Also trusts drivers and packages signed with your own keys (guard -h)",
                "Ufa też sterownikom i paczkom podpisanym Twoimi kluczami (guard -h)",
            ),
            _ => tr(
                "[Up, Down] Row   [Left, Right] Change",
                "[Góra, Dół] Wiersz   [Lewo, Prawo] Zmiana",
            ),
        };
        (text, MUTED)
    }

    pub fn draw(&self, canvas: &mut Canvas, area: Rect) {
        for index in 0..FIXED + self.count {
            let Some(place) = self.place(area, index) else {
                continue;
            };
            let row = Row::at(index);
            canvas.rounded(place, 8, PANEL, 255);
            let border = if index == self.active { ACCENT } else { BORDER };
            canvas.outline(place, 8, border);
            let (now, mut left) = (self.chosen(row), place.x + place.w);
            for (i, pill, name) in Self::pills(row, place) {
                left = left.min(pill.x);
                let (back, color) = match i == now {
                    true => (ACCENT, BG),
                    false => (PANEL_ALT, TEXT),
                };
                canvas.rounded(pill, PILL / 2, back, 255);
                canvas.text_centered(&font::TEXT, pill, name, color);
            }
            let x = place.x + INSET;
            self.draw_name(canvas, row, Rect::new(x, place.y, left - x - 10, place.h));
        }
        let y = area.y + FIXED as i32 * ROW + 8;
        let title = tr("Programs and the network", "Programy i sieć");
        canvas.text(&font::BOLD, area.x, y, title, ACCENT_AMBER);
        let mut count = Text::<48>::default();
        let shown = Self::visible(area);
        if self.count == 0 {
            let text = tr(
                "None has used it yet.",
                "Żaden jeszcze z niej nie korzystał.",
            );
            canvas.text(&font::TEXT, area.x, y + HEADING - 4, text, MUTED);
        } else if self.count > shown {
            let last = (self.first + shown).min(self.count);
            let _ = write!(count, "{}-{last} / {}", self.first + 1, self.count);
            let x = area.x + area.w - font::TEXT.width(&count);
            canvas.text(&font::TEXT, x, y, &count, MUTED);
        }
    }

    fn draw_name(&self, canvas: &mut Canvas, row: Row, place: Rect) {
        let y = place.y + (place.h - font::TEXT.capitals) / 2;
        let mut text = Text::<160>::default();
        match row {
            Row::New => {
                text.push_str(tr("Programs without a rule", "Programy bez reguły"));
            }
            Row::Developer => {
                text.push_str(tr("Developer mode", "Tryb deweloperski"));
                if self.keys > 0 {
                    let _ = write!(text, " ({}: {})", tr("keys", "klucze"), self.keys);
                }
            }
            Row::Program(index) => {
                if let Some(program) = self.program(index) {
                    text.push_str(firewall::title(&program.app));
                }
            }
        }
        canvas.text(&font::BOLD, place.x, y, &text, TEXT);
        // Where it is tells programs with the same name apart.
        let Row::Program(index) = row else { return };
        let Some(program) = self.program(index) else {
            return;
        };
        let x = place.x + font::BOLD.width(&text) + 10;
        let mut shown: &str = &program.app;
        while font::TEXT.width(shown) > place.x + place.w - x && !shown.is_empty() {
            let mut chars = shown.chars();
            chars.next_back();
            shown = chars.as_str();
        }
        if shown != &*text {
            canvas.text(&font::TEXT, x, y, shown, MUTED);
        }
    }
}
