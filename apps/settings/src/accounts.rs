//! The page with the accounts: everybody sees them and changes their own password;
//! administrators also add and remove accounts and choose their kind. The file server checks
//! every change again.

use core::fmt::Write;

use libdelta::delta_abi::KeyCode;
use libdelta::fs::{self, Session};
use libdelta_ui::accounts::{self as people, Change, Form, People};
use libdelta_ui::client::Event;
use libdelta_ui::i18n::tr;
use libdelta_ui::sound::{self, Sound};
use libdelta_ui::{
    ACCENT, ACCENT_AMBER, BG, BORDER, Canvas, MUTED, OK_GREEN, PANEL, PANEL_ALT, Rect, TEXT, Text,
    WARN_RED, font,
};

/// English title of the page in `pages.txt`.
pub const TITLE: &str = "Accounts";
const ROW: i32 = 50;
const BUTTON: i32 = 34;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Password,
    Kind,
    Remove,
    Add,
}

#[derive(Clone, Copy)]
enum Mode {
    List,
    Add(Form),
    Password(Form),
    Remove,
}

pub struct Page {
    people: People,
    me: Option<Session>,
    selected: usize,
    /// The active button under the list.
    action: usize,
    /// First account shown, when they do not all fit.
    first: usize,
    mode: Mode,
    message: Option<(Text<160>, bool)>,
}

impl Page {
    pub fn new() -> Self {
        let mut page = Self {
            people: people::people(),
            me: fs::session(),
            selected: 0,
            action: 0,
            first: 0,
            mode: Mode::List,
            message: None,
        };
        page.selected = page.mine().unwrap_or(0);
        page
    }

    fn reload(&mut self) {
        let name = self.name();
        self.people = people::people();
        self.me = fs::session();
        let found = self.people.iter().position(|p| *p.name == *name);
        self.selected = found.unwrap_or(0).min(self.people.count.saturating_sub(1));
        self.action = 0;
    }

    fn mine(&self) -> Option<usize> {
        let me = self.me?;
        self.people.iter().position(|p| *p.name == *me.name())
    }

    fn admin(&self) -> bool {
        self.me.is_some_and(|me| me.admin) || self.people.count == 0
    }

    fn name(&self) -> Text<16> {
        let person = self
            .people
            .all
            .get(self.selected)
            .filter(|_| self.people.count > 0);
        person.map_or_else(Text::default, |p| p.name)
    }

    /// Whether keys like Tab and Esc belong to the page.
    pub fn typing(&self) -> bool {
        !matches!(self.mode, Mode::List)
    }

    /// What can be done with the chosen account.
    fn actions(&self) -> ([Option<Action>; 4], usize) {
        let mut list = [None; 4];
        let mut count = 0;
        let mut add = |action| {
            list[count] = Some(action);
            count += 1;
        };
        let yourself = self.mine() == Some(self.selected) && self.people.count > 0;
        if self.people.count > 0 && (yourself || self.admin()) {
            add(Action::Password);
        }
        if self.people.count > 0 && self.admin() && !yourself {
            add(Action::Kind);
            add(Action::Remove);
        }
        if self.admin() {
            add(Action::Add);
        }
        (list, count)
    }

    fn label(&self, action: Action) -> &'static str {
        let yourself = self.mine() == Some(self.selected);
        let admin = self.people.all[self.selected].admin;
        match action {
            Action::Password if yourself => tr("Change password", "Zmień hasło"),
            Action::Password => tr("Set password", "Ustaw hasło"),
            Action::Kind if admin => tr("Make a user", "Zrób użytkownikiem"),
            Action::Kind => tr("Make an administrator", "Zrób administratorem"),
            Action::Remove => tr("Remove", "Usuń"),
            Action::Add => tr("Add account", "Dodaj konto"),
        }
    }

    /// Buttons under the list, or under a form.
    fn buttons(&self, area: Rect) -> ([Option<(Rect, &'static str)>; 4], usize) {
        let mut labels = [None; 4];
        let count = match self.mode {
            Mode::List => {
                let (actions, count) = self.actions();
                for (label, action) in labels.iter_mut().zip(actions.iter().flatten()) {
                    *label = Some(self.label(*action));
                }
                count
            }
            Mode::Add(_) => {
                labels[0] = Some(tr("Add", "Dodaj"));
                labels[1] = Some(tr("Cancel", "Anuluj"));
                2
            }
            Mode::Password(_) => {
                labels[0] = Some(tr("Save", "Zapisz"));
                labels[1] = Some(tr("Cancel", "Anuluj"));
                2
            }
            Mode::Remove => {
                labels[0] = Some(tr("Remove", "Usuń"));
                labels[1] = Some(tr("Cancel", "Anuluj"));
                2
            }
        };
        let mut buttons = [None; 4];
        let mut x = area.x;
        let y = area.y + area.h - BUTTON;
        for (button, label) in buttons.iter_mut().zip(labels.iter().flatten()) {
            let w = font::TEXT.width(label) + 28;
            *button = Some((Rect::new(x, y, w, BUTTON), *label));
            x += w + 8;
        }
        (buttons, count)
    }

    /// The list of accounts, and how many rows fit.
    fn rows(&self, area: Rect) -> (Rect, usize) {
        let list = Rect::new(area.x, area.y, area.w, area.h - BUTTON - 34);
        (list, (list.h / ROW).max(1) as usize)
    }

    fn row(&self, area: Rect, index: usize) -> Option<Rect> {
        let (list, fits) = self.rows(area);
        let shown = index.checked_sub(self.first).filter(|i| *i < fits)?;
        Some(Rect::new(
            list.x,
            list.y + shown as i32 * ROW,
            list.w,
            ROW - 6,
        ))
    }

    fn form_area(area: Rect) -> Rect {
        Rect::new(area.x, area.y + 34, area.w, area.h - 34)
    }

    pub fn clickable(&self, area: Rect, x: i32, y: i32) -> bool {
        let (buttons, _) = self.buttons(area);
        let on_button = buttons.iter().flatten().any(|(r, _)| r.contains(x, y));
        let on_row = matches!(self.mode, Mode::List)
            && (0..self.people.count).any(|i| self.row(area, i).is_some_and(|r| r.contains(x, y)));
        on_button || on_row
    }

    pub fn handle(&mut self, event: Event, area: Rect) {
        if matches!(event, Event::Key(..) | Event::Click { .. }) {
            self.message = None;
        }
        let (_, count) = self.buttons(area);
        let pressed = match event {
            Event::Key(key, character) => match (&mut self.mode, key) {
                (Mode::List, KeyCode::Up) => {
                    (self.selected, self.action) = (self.selected.saturating_sub(1), 0);
                    None
                }
                (Mode::List, KeyCode::Down) => {
                    let last = self.people.count.saturating_sub(1);
                    (self.selected, self.action) = ((self.selected + 1).min(last), 0);
                    None
                }
                (Mode::List, KeyCode::Left) if count > 0 => {
                    self.action = (self.action + count - 1) % count;
                    None
                }
                (Mode::List, KeyCode::Right) if count > 0 => {
                    self.action = (self.action + 1) % count;
                    None
                }
                (Mode::List, KeyCode::Enter) if count > 0 => Some(self.action.min(count - 1)),
                (Mode::Add(_) | Mode::Password(_) | Mode::Remove, KeyCode::Enter) => Some(0),
                (Mode::Add(_) | Mode::Password(_) | Mode::Remove, KeyCode::Esc) => Some(1),
                (Mode::Add(form) | Mode::Password(form), _) => {
                    form.key(key, character);
                    None
                }
                _ => None,
            },
            Event::Click { x, y, .. } => {
                let (buttons, _) = self.buttons(area);
                let hit = buttons.iter().flatten().position(|(r, _)| r.contains(x, y));
                if hit.is_none() {
                    match &mut self.mode {
                        Mode::List => {
                            let rows = 0..self.people.count;
                            let mut found = rows.filter(|i| self.row(area, *i).is_some());
                            if let Some(i) =
                                found.find(|i| self.row(area, *i).is_some_and(|r| r.contains(x, y)))
                            {
                                (self.selected, self.action) = (i, 0);
                            }
                        }
                        Mode::Add(form) | Mode::Password(form) => {
                            form.click(Self::form_area(area), x, y);
                        }
                        Mode::Remove => {}
                    }
                } else if matches!(self.mode, Mode::List) {
                    self.action = hit.unwrap_or(0);
                }
                hit
            }
            Event::Scroll(steps) if matches!(self.mode, Mode::List) => {
                let (_, fits) = self.rows(area);
                let last = self.people.count.saturating_sub(fits);
                self.first = (self.first as i32 - i32::from(steps)).clamp(0, last as i32) as usize;
                None
            }
            _ => None,
        };
        if let Some(button) = pressed {
            self.press(button);
        }
        // The chosen account stays visible.
        let (_, fits) = self.rows(area);
        if self.selected < self.first {
            self.first = self.selected;
        } else if self.selected >= self.first + fits {
            self.first = self.selected + 1 - fits;
        }
    }

    fn press(&mut self, button: usize) {
        let name = self.name();
        match self.mode {
            Mode::List => {
                let (actions, _) = self.actions();
                let Some(action) = actions.get(button).copied().flatten() else {
                    return;
                };
                self.message = None;
                self.mode = match action {
                    Action::Password => {
                        let yourself = self.mine() == Some(self.selected);
                        Mode::Password(Form::password(yourself))
                    }
                    Action::Kind => {
                        let admin = !self.people.all[self.selected].admin;
                        self.finish(&name, Change::Kind { admin });
                        Mode::List
                    }
                    Action::Remove => Mode::Remove,
                    Action::Add => Mode::Add(Form::account(self.people.count > 0)),
                };
            }
            _ if button == 1 => self.mode = Mode::List,
            Mode::Add(mut form) | Mode::Password(mut form) => {
                if let Some(problem) = form.check() {
                    form.problem = Some(problem);
                    self.set_form(form);
                    sound::play(Sound::Exclamation);
                    return;
                }
                let target = if form.name.is_empty() {
                    name
                } else {
                    form.name
                };
                if let Err(code) = people::change(&target, form.change()) {
                    form.problem = Some(people::problem(code));
                    self.set_form(form);
                    sound::play(Sound::Exclamation);
                    return;
                }
                let mut text = Text::default();
                let _ = match form.change() {
                    Change::Add { .. } => write!(
                        text,
                        "{} {}",
                        tr("Added the account", "Dodano konto"),
                        &*target
                    ),
                    _ => write!(
                        text,
                        "{}",
                        tr("The password was changed.", "Hasło zmieniono.")
                    ),
                };
                self.message = Some((text, true));
                self.mode = Mode::List;
                self.reload();
                if let Change::Add { .. } = form.change() {
                    let found = self.people.iter().position(|p| *p.name == *target);
                    self.selected = found.unwrap_or(self.selected);
                }
            }
            Mode::Remove => {
                self.mode = Mode::List;
                self.finish(&name, Change::Remove);
            }
        }
    }

    fn set_form(&mut self, form: Form) {
        match &mut self.mode {
            Mode::Add(old) | Mode::Password(old) => *old = form,
            _ => {}
        }
    }

    /// Makes a change that needs no form and says how it went.
    fn finish(&mut self, name: &str, change: Change) {
        let mut text = Text::default();
        let good = match people::change(name, change) {
            Ok(()) => {
                let _ = match change {
                    Change::Remove => write!(
                        text,
                        "{} {name}. {}",
                        tr("Removed the account", "Usunięto konto"),
                        tr("Its files are in your Trash.", "Jego pliki są w Koszu.")
                    ),
                    _ => write!(text, "{}", tr("Saved.", "Zapisano.")),
                };
                sound::play(Sound::Notice);
                true
            }
            Err(code) => {
                let _ = write!(text, "{}", people::problem(code));
                sound::play(Sound::Exclamation);
                false
            }
        };
        self.message = Some((text, good));
        self.reload();
    }

    /// The hint at the bottom of the window.
    pub fn hint(&self) -> (&str, u32) {
        if let Some((text, good)) = &self.message {
            return (text, if *good { OK_GREEN } else { WARN_RED });
        }
        let keys = match self.mode {
            Mode::List => tr(
                "[Up, Down] Account   [Left, Right] Button   [Enter] OK",
                "[Góra, Dół] Konto   [Lewo, Prawo] Przycisk   [Enter] OK",
            ),
            Mode::Remove => tr(
                "[Enter] Remove   [Esc] Cancel",
                "[Enter] Usuń   [Esc] Anuluj",
            ),
            _ => tr(
                "[Tab] Next field   [Enter] Save   [Esc] Cancel",
                "[Tab] Następne pole   [Enter] Zapisz   [Esc] Anuluj",
            ),
        };
        (keys, MUTED)
    }

    pub fn draw(&self, canvas: &mut Canvas, area: Rect) {
        let name = self.name();
        match &self.mode {
            Mode::List => self.draw_list(canvas, area),
            Mode::Add(form) | Mode::Password(form) => {
                let mut title = Text::<64>::default();
                let _ = match self.mode {
                    Mode::Add(_) => write!(title, "{}", tr("New account", "Nowe konto")),
                    _ => write!(
                        title,
                        "{} {}",
                        tr("New password for", "Nowe hasło dla"),
                        &*name
                    ),
                };
                canvas.text(&font::BOLD, area.x, area.y + 4, &title, ACCENT_AMBER);
                let place = Self::form_area(area);
                form.draw(canvas, place);
                if let Some(problem) = form.problem {
                    let y = place.y + form.height() + 2;
                    canvas.text(&font::TEXT, area.x, y, problem, WARN_RED);
                } else if matches!(self.mode, Mode::Add(_)) {
                    let y = place.y + form.height() + 2;
                    let note = tr("The password may stay empty.", "Hasło może zostać puste.");
                    canvas.text(&font::TEXT, area.x, y, note, MUTED);
                }
            }
            Mode::Remove => {
                let mut line = Text::<96>::default();
                let _ = write!(
                    line,
                    "{} {}?",
                    tr("Remove the account", "Usunąć konto"),
                    &*name
                );
                canvas.text(&font::BOLD, area.x, area.y + 4, &line, ACCENT_AMBER);
                let mut place = Text::<96>::default();
                let _ = write!(place, "/user/trash/{}", &*name);
                let lines = [
                    tr(
                        "Its files are not deleted: they go to your Trash,",
                        "Jego pliki nie znikną: trafią do Twojego Kosza,",
                    ),
                    &place,
                    tr(
                        "where you can keep them or empty the Trash.",
                        "gdzie możesz je zachować albo opróżnić Kosz.",
                    ),
                ];
                for (i, text) in lines.iter().enumerate() {
                    let color = if i == 1 { TEXT } else { MUTED };
                    canvas.text(
                        &font::TEXT,
                        area.x,
                        area.y + 40 + i as i32 * 24,
                        text,
                        color,
                    );
                }
            }
        }
        let (buttons, _) = self.buttons(area);
        let active = match self.mode {
            Mode::List => self.action,
            _ => 0,
        };
        for (i, (rect, label)) in buttons.iter().flatten().enumerate() {
            let main = i == active;
            let danger = matches!(self.mode, Mode::Remove) && i == 0;
            let fill = match (main, danger) {
                (true, true) => WARN_RED,
                (true, false) => ACCENT,
                _ => PANEL_ALT,
            };
            canvas.rounded(*rect, 8, fill, 255);
            if !main {
                canvas.outline(*rect, 8, BORDER);
            }
            canvas.text_centered(&font::TEXT, *rect, label, if main { BG } else { TEXT });
        }
    }

    fn draw_list(&self, canvas: &mut Canvas, area: Rect) {
        if self.people.count == 0 {
            let none = tr("There are no accounts yet.", "Nie ma jeszcze kont.");
            canvas.text(&font::TEXT, area.x, area.y + 4, none, MUTED);
            return;
        }
        for (i, person) in self.people.iter().enumerate() {
            let Some(row) = self.row(area, i) else {
                continue;
            };
            let chosen = i == self.selected;
            canvas.rounded(row, 10, if chosen { PANEL_ALT } else { PANEL }, 255);
            canvas.outline(row, 10, if chosen { ACCENT } else { BORDER });
            let picture = Rect::new(row.x + 6, row.y + 5, row.h - 10, row.h - 10);
            people::picture(canvas, picture, &person.name);
            let x = picture.x + picture.w + 12;
            let end = canvas.text(&font::BOLD, x, row.y + 8, &person.name, TEXT);
            if self.mine() == Some(i) {
                let you = tr("(you)", "(Ty)");
                canvas.text(&font::TEXT, end + 8, row.y + 8, you, ACCENT_AMBER);
            }
            let mut about = Text::<64>::default();
            let kind = match person.admin {
                true => tr("Administrator", "Administrator"),
                false => tr("User", "Użytkownik"),
            };
            let _ = write!(about, "{kind}");
            if !person.password {
                let _ = write!(about, "  ·  {}", tr("no password", "bez hasła"));
            }
            canvas.text(&font::TEXT, x, row.y + 26, &about, MUTED);
        }
        let (list, fits) = self.rows(area);
        if self.people.count > fits {
            let mut more = Text::<32>::default();
            let shown = (self.first + fits).min(self.people.count);
            let _ = write!(more, "{}–{} / {}", self.first + 1, shown, self.people.count);
            let x = list.x + list.w - font::TEXT.width(&more);
            canvas.text(&font::TEXT, x, list.y + fits as i32 * ROW, &more, MUTED);
        }
    }
}
