//! Accounts as Setup, Settings and the login screen show them: pictures, the form for a new
//! account or password, and the requests to the file server, which checks every change
//! (`vfs_core::accounts::apply`).

use delta_abi::KeyCode;
use vfs_core::accounts::{self, NAME_MAX, PASSWORD_MAX};

use crate::i18n::tr;
use crate::{
    ACCENT, ACCENT_AMBER, BORDER, CYAN, Canvas, OK_GREEN, PANEL, PANEL_ALT, Rect, TEXT, Text, font,
    lerp_color,
};

pub use vfs_core::accounts::Change;

/// Colors of the pictures of the accounts.
pub const COLORS: [u32; 6] = [
    ACCENT,
    CYAN,
    OK_GREEN,
    0x00B4_8CFF,
    0x00FF_8A5C,
    0x005C_C8FF,
];

/// The color of an account, always the same for a name.
pub fn color(name: &str) -> u32 {
    COLORS[name.bytes().map(usize::from).sum::<usize>() % COLORS.len()]
}

/// First letter of a name, in capitals.
pub fn letter<'a>(name: &str, out: &'a mut [u8; 4]) -> &'a str {
    let first = name.chars().next().unwrap_or('?').to_ascii_uppercase();
    first.encode_utf8(out)
}

/// The picture of an account: a rounded square of its color with its first letter.
pub fn picture(canvas: &mut Canvas, area: Rect, name: &str) {
    let radius = area.w / 4;
    let color = color(name);
    canvas.rounded(area, radius, lerp_color(PANEL_ALT, color, 150), 255);
    // Lighter at the top, like light from above.
    let top = Rect::new(area.x, area.y, area.w, area.h / 2);
    let saved = canvas.clip();
    canvas.set_clip(top);
    canvas.rounded(area, radius, 0x00FF_FFFF, 28);
    canvas.set_clip(saved);
    canvas.outline(area, radius, lerp_color(BORDER, color, 120));
    let font = if area.w >= 30 {
        &font::TITLE
    } else {
        &font::BOLD
    };
    canvas.text_centered(font, area, letter(name, &mut [0; 4]), TEXT);
}

/// What is known about an account without its password.
#[derive(Clone, Copy, Default)]
pub struct Person {
    pub name: Text<NAME_MAX>,
    pub admin: bool,
    pub password: bool,
}

/// All accounts, in the order of the file.
#[derive(Clone, Copy)]
pub struct People {
    pub all: [Person; accounts::MAX],
    pub count: usize,
}

impl People {
    pub fn read(text: &str) -> Self {
        let mut people = Self {
            all: [Person::default(); accounts::MAX],
            count: 0,
        };
        for account in accounts::all(text) {
            people.all[people.count] = Person {
                name: Text::from(account.name),
                admin: account.admin,
                password: account.has_password(),
            };
            people.count += 1;
        }
        people
    }

    pub fn iter(&self) -> impl Iterator<Item = &Person> {
        self.all[..self.count].iter()
    }
}

/// Explains an error of the file server about accounts.
pub fn problem(code: isize) -> &'static str {
    match code {
        -1 => tr(
            "Only administrators may do this.",
            "Tylko administratorzy mogą to zrobić.",
        ),
        -13 => tr("The old password is wrong.", "Stare hasło jest złe."),
        -17 => tr(
            "There is an account with this name.",
            "Jest już konto o tej nazwie.",
        ),
        -22 => tr(
            "Names have small letters a-z and digits only.",
            "Nazwa ma tylko małe litery a-z i cyfry.",
        ),
        -16 => tr(
            "The last administrator and everybody logged in must stay.",
            "Ostatni administrator i zalogowane konta muszą zostać.",
        ),
        -28 => tr("There are too many accounts.", "Kont jest za dużo."),
        _ => tr(
            "This did not work. Is there a disk with /user?",
            "To się nie udało. Czy jest dysk z /user?",
        ),
    }
}

#[cfg(target_os = "none")]
mod requests {
    use libdelta::{Result, fs};
    use vfs_core::accounts::{self, Change, PASSWORD_MAX};

    use super::People;
    use crate::Text;
    use crate::settings::{self, Settings};

    /// Settings for the login screen: those of the account that has locked the screen, or of the
    /// one that was used last, as they are now.
    pub fn login_settings(locked: &str) -> Settings {
        let own = |name: &str| {
            let mut path = Text::<96>::default();
            for part in ["/user/", name, "/config/os.cfg"] {
                path.push_str(part);
            }
            read(&path)
        };
        if !locked.is_empty() {
            return own(locked).unwrap_or_default();
        }
        let shared = read("/user/config/os.cfg").unwrap_or_default();
        let people = people();
        let last = settings::get(&shared, "last_account");
        let known = people.iter().find(|person| Some(&*person.name) == last);
        // Before anybody has logged in, the first account counts.
        let person = known.or(people.iter().next());
        person.and_then(|p| own(&p.name)).unwrap_or(shared)
    }

    fn read(path: &str) -> Option<Settings> {
        let file = fs::read(path).ok()?;
        core::str::from_utf8(&file).ok().map(Settings::from)
    }

    /// Asks the file server to change the account `name`.
    pub fn change(name: &str, change: Change) -> Result<()> {
        let mut secret = [0; 2 * PASSWORD_MAX + 1];
        let (offset, len) = change.write(&mut secret);
        fs::change_account(name, offset, &secret[..len])
    }

    /// The accounts in `/user/accounts`.
    pub fn people() -> People {
        let file = fs::read(accounts::FILE).ok();
        let text = file.as_deref().and_then(|t| core::str::from_utf8(t).ok());
        People::read(text.unwrap_or(""))
    }
}

#[cfg(target_os = "none")]
pub use requests::{change, login_settings, people};

/// The parts of a [`Form`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Field {
    Name,
    Old,
    Password,
    Again,
    /// Administrator or plain user.
    Kind,
}

/// A new account, or a new password, as it is typed.
#[derive(Clone, Copy)]
pub struct Form {
    fields: [Option<Field>; 4],
    /// The field with the cursor.
    pub active: usize,
    pub name: Text<NAME_MAX>,
    pub old: Text<PASSWORD_MAX>,
    pub password: Text<PASSWORD_MAX>,
    pub again: Text<PASSWORD_MAX>,
    pub admin: bool,
    pub problem: Option<&'static str>,
}

/// Height of one field with its gap.
pub const ROW: i32 = 44;
/// Width of the names of the fields.
pub const LABELS: i32 = 150;

impl Form {
    /// A new account: name, password twice and, if `kind`, whether it is an administrator.
    pub fn account(kind: bool) -> Self {
        let kind = kind.then_some(Field::Kind);
        Self::with([
            Some(Field::Name),
            Some(Field::Password),
            Some(Field::Again),
            kind,
        ])
    }

    /// A new password, after the old one if `old`.
    pub fn password(old: bool) -> Self {
        let old = old.then_some(Field::Old);
        let fields = [old, Some(Field::Password), Some(Field::Again), None];
        let mut fields = fields.into_iter().flatten();
        Self::with([fields.next(), fields.next(), fields.next(), None])
    }

    fn with(fields: [Option<Field>; 4]) -> Self {
        Self {
            fields,
            active: 0,
            name: Text::default(),
            old: Text::default(),
            password: Text::default(),
            again: Text::default(),
            admin: false,
            problem: None,
        }
    }

    pub fn fields(&self) -> impl Iterator<Item = Field> + '_ {
        self.fields.iter().flatten().copied()
    }

    fn count(&self) -> usize {
        self.fields().count()
    }

    fn field(&self) -> Option<Field> {
        self.fields().nth(self.active)
    }

    fn typed(&mut self, field: Field) -> Option<&mut Text<PASSWORD_MAX>> {
        match field {
            Field::Old => Some(&mut self.old),
            Field::Password => Some(&mut self.password),
            Field::Again => Some(&mut self.again),
            Field::Name | Field::Kind => None,
        }
    }

    /// Takes a key. Returns whether the form used it; Enter and Esc are for the program.
    pub fn key(&mut self, key: KeyCode, character: char) -> bool {
        let count = self.count().max(1);
        let field = self.field();
        match key {
            KeyCode::Tab | KeyCode::Down => self.active = (self.active + 1) % count,
            KeyCode::Up => self.active = (self.active + count - 1) % count,
            KeyCode::Left | KeyCode::Right if field == Some(Field::Kind) => {
                self.admin = !self.admin
            }
            KeyCode::Backspace => match field {
                Some(Field::Name) => self.name.pop(),
                Some(other) => {
                    if let Some(text) = self.typed(other) {
                        text.pop();
                    }
                }
                None => {}
            },
            KeyCode::Char if character == ' ' && field == Some(Field::Kind) => {
                self.admin = !self.admin
            }
            KeyCode::Char if !character.is_control() => match field {
                // Names are typed in small letters.
                Some(Field::Name) => {
                    self.name.push(character.to_ascii_lowercase());
                }
                Some(other) => {
                    if let Some(text) = self.typed(other) {
                        text.push(character);
                    }
                }
                None => {}
            },
            _ => return false,
        }
        self.problem = None;
        true
    }

    /// Where field `index` is, in a form drawn in `area`.
    pub fn place(&self, area: Rect, index: usize) -> Rect {
        let x = area.x + LABELS.min(area.w / 3);
        Rect::new(x, area.y + index as i32 * ROW, area.x + area.w - x, 32)
    }

    /// The two choices of the kind of account.
    fn kinds(place: Rect) -> [Rect; 2] {
        let w = (place.w - 10) / 2;
        [
            Rect::new(place.x, place.y, w, place.h),
            Rect::new(place.x + w + 10, place.y, w, place.h),
        ]
    }

    /// Takes a click. Returns whether it was on the form.
    pub fn click(&mut self, area: Rect, x: i32, y: i32) -> bool {
        let fields = self.fields;
        for (index, field) in fields.into_iter().flatten().enumerate() {
            let place = self.place(area, index);
            if !place.contains(x, y) {
                continue;
            }
            self.active = index;
            if field == Field::Kind {
                let [admin, _] = Self::kinds(place);
                self.admin = admin.contains(x, y);
            }
            self.problem = None;
            return true;
        }
        false
    }

    pub fn clickable(&self, area: Rect, x: i32, y: i32) -> bool {
        (0..self.count()).any(|index| self.place(area, index).contains(x, y))
    }

    /// Height of the form.
    pub fn height(&self) -> i32 {
        self.count() as i32 * ROW
    }

    /// What is wrong before the file server is asked.
    pub fn check(&self) -> Option<&'static str> {
        if self.fields().any(|f| f == Field::Name) {
            if self.name.is_empty() {
                return Some(tr("Type a name.", "Wpisz nazwę."));
            }
            if !accounts::valid_name(&self.name) {
                return Some(problem(-22));
            }
        }
        (*self.password != *self.again).then(|| {
            tr(
                "The passwords are not the same.",
                "Hasła nie są takie same.",
            )
        })
    }

    /// The change that the form asks for.
    pub fn change(&self) -> Change<'_> {
        match self.fields().any(|f| f == Field::Name) {
            true => Change::Add {
                admin: self.admin || !self.fields().any(|f| f == Field::Kind),
                password: &self.password,
            },
            false => Change::Password {
                old: &self.old,
                new: &self.password,
            },
        }
    }

    pub fn draw(&self, canvas: &mut Canvas, area: Rect) {
        for (index, field) in self.fields().enumerate() {
            let place = self.place(area, index);
            let label = match field {
                Field::Name => tr("Name", "Nazwa"),
                Field::Old => tr("Old password", "Stare hasło"),
                Field::Password => tr("Password", "Hasło"),
                Field::Again => tr("Password again", "Hasło jeszcze raz"),
                Field::Kind => tr("Kind", "Rodzaj"),
            };
            let active = index == self.active;
            let color = if active { ACCENT_AMBER } else { TEXT };
            canvas.text(&font::BOLD, area.x, place.y + 11, label, color);
            if field == Field::Kind {
                let names = [
                    tr("Administrator", "Administrator"),
                    tr("User", "Użytkownik"),
                ];
                for (i, choice) in Self::kinds(place).into_iter().enumerate() {
                    let chosen = (i == 0) == self.admin;
                    canvas.rounded(choice, 8, if chosen { PANEL_ALT } else { PANEL }, 255);
                    let edge = match (chosen, active) {
                        (true, true) => ACCENT_AMBER,
                        (true, false) => ACCENT,
                        _ => BORDER,
                    };
                    canvas.outline(choice, 8, edge);
                    canvas.text_centered(&font::TEXT, choice, names[i], TEXT);
                }
                continue;
            }
            canvas.rounded(place, 8, if active { PANEL_ALT } else { PANEL }, 255);
            canvas.outline(place, 8, if active { ACCENT } else { BORDER });
            let mut shown = Text::<PASSWORD_MAX>::default();
            match field {
                Field::Name => shown.push_str(&self.name),
                Field::Old => self.old.chars().for_each(|_| _ = shown.push('•')),
                Field::Password => self.password.chars().for_each(|_| _ = shown.push('•')),
                _ => self.again.chars().for_each(|_| _ = shown.push('•')),
            }
            let shown = font::TEXT.shorten(&shown, place.w - 24);
            let end = canvas.text(&font::TEXT, place.x + 10, place.y + 11, &shown, TEXT);
            if active {
                canvas.fill(Rect::new(end + 2, place.y + 8, 2, 16), ACCENT);
            }
        }
    }
}
