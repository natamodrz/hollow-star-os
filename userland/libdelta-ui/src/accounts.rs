//! Accounts as Setup, Settings and the login screen show them: pictures, the form for a new
//! account or password, and the requests to the file server, which checks every change
//! (`vfs_core::accounts::apply`).

use core::fmt::Write;

use delta_abi::KeyCode;
use vfs_core::accounts::{self, NAME_MAX, PASSWORD_MAX};

use crate::i18n::tr;
use crate::icons::{self, Icon};
use crate::{
    ACCENT, ACCENT_AMBER, BORDER, CYAN, Canvas, OK_GREEN, PANEL, PANEL_ALT, Rect, TEXT, Text, font,
    lerp_color,
};

pub use vfs_core::accounts::Change;

/// Colors of the pictures of the accounts.
pub const COLORS: [u32; 12] = [
    ACCENT,
    CYAN,
    OK_GREEN,
    0x00B4_8CFF,
    0x00FF_8A5C,
    0x005C_C8FF,
    0x00FF_6B6B,
    0x00FF_7AC0,
    0x003D_6BFF,
    0x0030_C9A0,
    0x008C_9AB4,
    0x002C_3650,
];
/// How many of them accounts get by their name.
const BY_NAME: usize = 6;

/// Drawings for the pictures of the accounts.
pub static SYMBOLS: [&Icon; 16] = [
    &icons::FACE_STAR,
    &icons::FACE_HEART,
    &icons::FACE_MOON,
    &icons::FACE_SUN,
    &icons::FACE_FLOWER,
    &icons::FACE_TREE,
    &icons::FACE_PLANET,
    &icons::FACE_ROCKET,
    &icons::FACE_CAT,
    &icons::FACE_DOG,
    &icons::FACE_FOX,
    &icons::FACE_PENGUIN,
    &icons::FACE_GHOST,
    &icons::FACE_ROBOT,
    &icons::FACE_MUSIC,
    &icons::FACE_GAME,
];

/// What is on the picture of an account.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Symbol {
    /// The first letter of the name.
    #[default]
    Letter,
    /// One of [`SYMBOLS`].
    Drawing(usize),
    /// The copy of a photo in the folder of the account.
    Photo,
}

/// The picture that a person has chosen, `face=<color>:<symbol>` in the settings. The color `0`
/// depends on the name, and the symbol is `0` for the letter, the number of a drawing or `photo`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Face {
    /// Place in [`COLORS`].
    pub color: Option<usize>,
    pub symbol: Symbol,
}

impl Face {
    /// Unknown values mean the same as none.
    pub fn parse(value: &str) -> Self {
        let (color, symbol) = value.split_once(':').unwrap_or((value, ""));
        let number = |text: &str, count: usize| {
            let number = text.parse::<usize>().ok()?.checked_sub(1)?;
            (number < count).then_some(number)
        };
        let symbol = match symbol {
            "photo" => Symbol::Photo,
            symbol => number(symbol, SYMBOLS.len()).map_or(Symbol::Letter, Symbol::Drawing),
        };
        Self {
            color: number(color, COLORS.len()),
            symbol,
        }
    }

    pub fn text(&self) -> Text<16> {
        let mut text = Text::default();
        let _ = write!(text, "{}:", self.color.map_or(0, |color| color + 1));
        let _ = match self.symbol {
            Symbol::Letter => write!(text, "0"),
            Symbol::Drawing(number) => write!(text, "{}", number + 1),
            Symbol::Photo => write!(text, "photo"),
        };
        text
    }

    /// The color, which is always the same for a name when none was chosen.
    pub fn color(&self, name: &str) -> u32 {
        let by_name = || name.bytes().map(usize::from).sum::<usize>() % BY_NAME;
        COLORS[self.color.unwrap_or_else(by_name)]
    }
}

/// Width and height of the copy of a photo.
pub const PHOTO: i32 = 96;

/// Draws the photo, if the account has chosen it and it is there.
pub fn draw_photo(
    canvas: &mut Canvas,
    area: Rect,
    radius: i32,
    face: Face,
    photo: Option<&[u32]>,
) -> bool {
    let photo = photo.filter(|_| face.symbol == Symbol::Photo);
    if let Some(photo) = photo {
        canvas.scaled_picture(area, radius, photo, PHOTO);
    }
    photo.is_some()
}

/// Draws the symbol, if it is a drawing.
pub fn draw_symbol(canvas: &mut Canvas, area: Rect, face: Face) -> bool {
    let Symbol::Drawing(number) = face.symbol else {
        return false;
    };
    let size = (area.w * 7 / 8).min(64);
    let place = Rect::new(
        area.x + (area.w - size) / 2,
        area.y + (area.h - size) / 2,
        size,
        size,
    );
    canvas.scaled_icon(SYMBOLS[number], place);
    true
}

/// First letter of a name, in capitals.
pub fn letter<'a>(name: &str, out: &'a mut [u8; 4]) -> &'a str {
    let first = name.chars().next().unwrap_or('?').to_ascii_uppercase();
    first.encode_utf8(out)
}

/// The picture of an account: a rounded square with its photo, or of its color with a drawing or
/// its first letter.
pub fn picture(canvas: &mut Canvas, area: Rect, name: &str, face: Face, photo: Option<&[u32]>) {
    let radius = area.w / 4;
    let color = face.color(name);
    if draw_photo(canvas, area, radius, face, photo) {
        return canvas.outline(area, radius, lerp_color(BORDER, color, 120));
    }
    canvas.rounded(area, radius, lerp_color(PANEL_ALT, color, 150), 255);
    // Lighter at the top, like light from above.
    let top = Rect::new(area.x, area.y, area.w, area.h / 2);
    let saved = canvas.clip();
    canvas.set_clip(top);
    canvas.rounded(area, radius, 0x00FF_FFFF, 28);
    canvas.set_clip(saved);
    canvas.outline(area, radius, lerp_color(BORDER, color, 120));
    if draw_symbol(canvas, area, face) {
        return;
    }
    let font = if area.w >= 60 {
        &font::HEADING
    } else if area.w >= 30 {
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
    /// The default if the settings of the account cannot be read.
    pub face: Face,
}

/// All accounts, in the order of the file.
pub struct People {
    pub all: [Person; accounts::MAX],
    pub count: usize,
    /// The photos one after another, if there are any. Those of accounts without one are black.
    #[cfg(target_os = "none")]
    photos: Option<libdelta::Shm>,
}

impl People {
    pub fn read(text: &str) -> Self {
        let mut people = Self {
            all: [Person::default(); accounts::MAX],
            count: 0,
            #[cfg(target_os = "none")]
            photos: None,
        };
        for account in accounts::all(text) {
            people.all[people.count] = Person {
                name: Text::from(account.name),
                admin: account.admin,
                password: account.has_password(),
                face: Face::default(),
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
        -95 => tr(
            "Only the first administrator may change this account.",
            "To konto może zmienić tylko pierwszy administrator.",
        ),
        -28 => tr("There are too many accounts.", "Kont jest za dużo."),
        -11 => tr(
            "Too many wrong passwords. Wait a minute.",
            "Za dużo złych haseł. Poczekaj minutę.",
        ),
        -12 => tr(
            "There is not enough free memory. Close a program.",
            "Za mało wolnej pamięci. Zamknij jakiś program.",
        ),
        _ => tr(
            "This did not work. Is there a disk with /user?",
            "To się nie udało. Czy jest dysk z /user?",
        ),
    }
}

#[cfg(target_os = "none")]
mod requests {
    use libdelta::delta_abi::errno;
    use libdelta::{Result, Shm, fs};
    use libmedia::photo::fill;
    use vfs_core::accounts::{self, Change, PASSWORD_MAX};

    use super::{Face, PHOTO, People, Symbol};
    use crate::Text;
    use crate::client::pixels;
    use crate::settings::{self, Settings};

    /// Settings for the login screen: those of the account that has locked the screen, or of the
    /// one that was used last, as they are now.
    pub fn login_settings(locked: &str) -> Settings {
        let own = |name: &str| read(&file_of(name, "os.cfg"));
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

    fn file_of(name: &str, file: &str) -> Text<96> {
        let mut path = Text::default();
        for part in ["/user/", name, "/config/", file] {
            path.push_str(part);
        }
        path
    }

    /// All accounts, with their pictures.
    pub fn people() -> People {
        let file = fs::read(accounts::LIST).ok();
        let text = file.as_deref().and_then(|t| core::str::from_utf8(t).ok());
        let mut people = People::read(text.unwrap_or(""));
        for index in 0..people.count {
            let name = people.all[index].name;
            let settings = read(&file_of(&name, "os.cfg")).unwrap_or_default();
            let face = settings::get(&settings, "face").unwrap_or("");
            people.all[index].face = Face::parse(face);
            if people.all[index].face.symbol == Symbol::Photo
                && people.load(index, &file_of(&name, FILE)).is_err()
            {
                people.all[index].face.symbol = Symbol::Letter;
            }
        }
        people
    }

    const FILE: &str = "picture";
    const MAGIC: &[u8] = b"HSFACE1\0";
    const POINTS: usize = (PHOTO * PHOTO) as usize;

    /// Saves a photo for the pictures of the account that is logged in.
    pub fn save_photo(picture: &[u32], size: (usize, usize)) -> Result<()> {
        let mut points = Shm::new(POINTS * 4)?;
        let points = &mut pixels(&mut points)[..POINTS];
        fill(picture, size, points, PHOTO as usize);
        let mut data = Shm::new(MAGIC.len() + POINTS * 3)?;
        let (magic, colors) = data.split_at_mut(MAGIC.len());
        magic.copy_from_slice(MAGIC);
        for (point, bytes) in points.iter().zip(colors.as_chunks_mut::<3>().0) {
            let [_, color @ ..] = point.to_be_bytes();
            *bytes = color;
        }
        let _ = fs::make_dir("/user/config");
        fs::write("/user/config/picture", &data[..MAGIC.len() + POINTS * 3])
    }

    impl People {
        /// The photo of an account, [`PHOTO`] pixels wide and high.
        pub fn photo(&self, index: usize) -> Option<&[u32]> {
            let photos = self.photos.as_ref()?;
            // SAFETY: every bit pattern is a valid `u32`.
            let points = unsafe { photos.align_to::<u32>().1 };
            points.get(index * POINTS..(index + 1) * POINTS)
        }

        /// Whether the account has saved a photo, also if it has chosen something else.
        pub fn load_photo(&mut self, index: usize) -> bool {
            let name = self.all[index].name;
            self.load(index, &file_of(&name, FILE)).is_ok()
        }

        fn load(&mut self, index: usize, path: &str) -> Result<()> {
            let file = fs::read(path)?;
            let colors = file.strip_prefix(MAGIC).ok_or(errno::EINVAL)?;
            if colors.len() < POINTS * 3 {
                return Err(errno::EINVAL);
            }
            if self.photos.is_none() {
                self.photos = Some(Shm::new(accounts::MAX * POINTS * 4)?);
            }
            let photos = self.photos.as_mut().ok_or(errno::ENOMEM)?;
            let points = &mut pixels(photos)[index * POINTS..(index + 1) * POINTS];
            for (point, [red, green, blue]) in points.iter_mut().zip(colors.as_chunks::<3>().0) {
                *point = u32::from_be_bytes([0, *red, *green, *blue]);
            }
            Ok(())
        }
    }
}

#[cfg(target_os = "none")]
pub use requests::{change, login_settings, people, save_photo};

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn faces_survive_the_settings() {
        for symbol in [Symbol::Letter, Symbol::Drawing(15), Symbol::Photo] {
            for color in [None, Some(0), Some(11)] {
                let face = Face { color, symbol };
                assert_eq!(Face::parse(&face.text()), face);
            }
        }
        for wrong in ["", "0", "13:17", "x:y", ":", "-1:-1"] {
            assert_eq!(Face::parse(wrong), Face::default());
        }
        assert_eq!(Face::default().color("a"), COLORS[97 % BY_NAME]);
    }
}
