//! Window that connects a server as a network drive, and the list of servers from earlier.

use core::fmt::Write;

use libdelta::delta_abi::{KeyCode, LAUNCH_FOLDER, NETFS_FTP, NETFS_NAME, NETFS_SMB, errno};
use libdelta::{Result, fs};
use libdelta_ui::client::{self, Event, Pointer, Window};
use libdelta_ui::field::{self, Field};
use libdelta_ui::i18n::tr;
use libdelta_ui::sound::{self, Sound};
use libdelta_ui::theme::WARN_RED;
use libdelta_ui::{
    ACCENT, Align, BG, BORDER, Canvas, MUTED, PANEL, PANEL_ALT, Rect, TEXT, Text, font, icons,
    settings,
};

/// Servers that were connected before, one in each line: name, `|` and address. If the user wants
/// it, the address has the user, and `|` and the password in hexadecimal follow. That is no
/// protection: whoever can read the files of the account can read the password.
const FILE: &str = "/user/config/servers.cfg";
const MOST_SAVED: usize = 6;

const LIST: usize = 2400;
pub type List = Text<LIST>;

/// A line of [`FILE`].
pub struct Saved<'a> {
    pub name: &'a str,
    /// Such as `ftp://ola@example.org/music`.
    url: &'a str,
    /// In hexadecimal, if the user and the password were saved.
    password: Option<&'a str>,
}

impl<'a> Saved<'a> {
    pub fn all(list: &'a str) -> impl Iterator<Item = Self> {
        list.lines().filter_map(|line| {
            let mut parts = line.splitn(3, '|');
            Some(Self {
                name: parts.next()?,
                url: parts.next()?,
                password: parts.next(),
            })
        })
    }

    /// The saved password.
    fn password(&self) -> Text<96> {
        let digits = self.password.unwrap_or("").as_bytes();
        let mut bytes = [0; 96];
        let mut len = 0;
        for (place, pair) in bytes.iter_mut().zip(digits.as_chunks::<2>().0) {
            let digits = core::str::from_utf8(pair).ok();
            *place = digits
                .and_then(|d| u8::from_str_radix(d, 16).ok())
                .unwrap_or(0);
            len += 1;
        }
        Text::from(core::str::from_utf8(&bytes[..len]).unwrap_or(""))
    }

    /// Protocol, address and user.
    fn parts(&self) -> (Protocol, &'a str, &'a str) {
        let (scheme, rest) = self.url.split_once("://").unwrap_or(("", self.url));
        let protocol = match scheme {
            "smb" => Protocol::Smb,
            _ => Protocol::Ftp,
        };
        // The address itself has no `@`.
        let (user, address) = rest.rsplit_once('@').unwrap_or(("", rest));
        (protocol, address, user)
    }
}

pub fn load() -> List {
    let file = fs::read(FILE);
    let text = file.as_deref().map(core::str::from_utf8);
    text.map_or(List::default(), |text| List::from(text.unwrap_or("")))
}

/// Removes a server from the list.
pub fn forget(name: &str) -> Result<()> {
    keep(name, None)
}

/// Writes the list without `name`, and with its new line first: an address, and the password if it
/// is to be saved.
fn keep(name: &str, new_line: Option<(&str, Option<&str>)>) -> Result<()> {
    let old = load();
    let mut new = List::default();
    if let Some((url, password)) = new_line {
        let _ = write!(new, "{name}|{url}");
        if let Some(password) = password {
            new.push('|');
            for byte in password.bytes() {
                let _ = write!(new, "{byte:02x}");
            }
        }
        new.push('\n');
    }
    let url = new_line.map(|line| line.0);
    let others = Saved::all(&old).filter(|saved| saved.name != name && Some(saved.url) != url);
    for saved in others.take(MOST_SAVED - usize::from(url.is_some())) {
        let password = saved.password.unwrap_or("");
        // No half lines.
        if new.len() + saved.name.len() + saved.url.len() + password.len() + 3 > LIST {
            continue;
        }
        let _ = write!(new, "{}|{}", saved.name, saved.url);
        if saved.password.is_some() {
            let _ = write!(new, "|{password}");
        }
        new.push('\n');
    }
    if *new == *old {
        return Ok(());
    }
    let _ = fs::make_dir("/user/config");
    fs::write(FILE, new.as_bytes())?;
    // Other windows read the list again.
    client::settings_changed()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Protocol {
    Ftp,
    Smb,
}

const WIDTH: i32 = 440;
const HEIGHT: i32 = 362;
const EDGE: i32 = 20;
const FIELDS: i32 = 128;

/// Place of the box for saving among the fields.
const SAVE: usize = 3;

struct Form {
    protocol: Protocol,
    /// Address, user and password.
    fields: [Field; 3],
    /// Number of the field, or [`SAVE`].
    active: usize,
    /// Whether the user and the password are saved.
    save: bool,
    /// Of a server from the list.
    name: Text<NETFS_NAME>,
    message: Text<160>,
    failed: bool,
}

/// Shows the window for `ftp://`, `smb://`, or `net://` with the name of a server from the list.
pub fn run(argument: &str) -> Result<()> {
    settings::load();
    let secret = Field {
        secret: true,
        ..Field::default()
    };
    let mut form = Form {
        protocol: Protocol::Ftp,
        fields: [Field::default(), Field::default(), secret],
        active: 0,
        save: false,
        name: Text::default(),
        message: Text::default(),
        failed: false,
    };
    let (scheme, rest) = argument.split_once("://").unwrap_or(("ftp", argument));
    let list = load();
    if scheme == "net" {
        let mut all = Saved::all(&list);
        let saved = all.find(|saved| saved.name == rest).ok_or(errno::ENOENT)?;
        let (protocol, address, user) = saved.parts();
        form.protocol = protocol;
        form.name = Text::from(saved.name);
        form.fields[0].text = Text::from(address);
        form.fields[1].text = Text::from(user);
        form.fields[2].text = saved.password();
        form.save = saved.password.is_some();
        // Usually only the password is missing.
        form.active = 2;
    } else {
        let whole = Saved {
            name: "",
            url: argument,
            password: None,
        };
        let (protocol, address, user) = whole.parts();
        form.protocol = protocol;
        form.fields[0].text = Text::from(address);
        form.fields[1].text = Text::from(user);
    }
    let title = tr("Connect to a server", "Połącz z serwerem");
    let mut window = Window::open(title, WIDTH as usize, HEIGHT as usize)?;
    // Everything is known.
    let mut ready = scheme == "net" && form.save;
    loop {
        form.show(&mut window);
        if core::mem::take(&mut ready) {
            if form.connect(&mut window) {
                return Ok(());
            }
            // Shows why it did not work.
            form.show(&mut window);
        }
        let over = |x, y| {
            if (0..2).any(|i| button(i).contains(x, y)) || save_box().contains(x, y) {
                Pointer::Hand
            } else {
                Pointer::Arrow
            }
        };
        match window.event_over(60_000, over) {
            Some(Event::Key(KeyCode::Tab | KeyCode::Down, _)) => {
                form.active = (form.active + 1) % 4;
            }
            Some(Event::Key(KeyCode::Up, _)) => form.active = (form.active + 3) % 4,
            Some(Event::Key(KeyCode::Esc, _)) => return Ok(()),
            Some(Event::Key(KeyCode::Enter, _)) => ready = true,
            Some(Event::Key(_, ' ')) if form.active == SAVE => form.save = !form.save,
            Some(Event::Key(_, _)) if form.active == SAVE => {}
            Some(Event::Key(key, character)) => {
                if form.fields[form.active].key(key, character) {
                    form.message = Text::default();
                }
            }
            Some(Event::Click { x, y, .. }) => {
                if let Some(index) = (0..3).find(|i| place(*i).contains(x, y)) {
                    form.active = index;
                }
                if save_box().contains(x, y) {
                    form.save = !form.save;
                }
                if button(0).contains(x, y) {
                    return Ok(());
                }
                ready = button(1).contains(x, y);
            }
            _ => {}
        }
    }
}

impl Form {
    /// Address without what the user may have copied around it, with the folder.
    fn address(&self) -> Text<96> {
        let text = self.fields[0].text.trim();
        let text = text.split_once("://").map_or(text, |parts| parts.1);
        let mut address = Text::<96>::default();
        for character in text.chars() {
            address.push(if character == '\\' { '/' } else { character });
        }
        Text::from(address.trim_matches('/'))
    }

    /// Connects, remembers the server, and opens the drive in a window. Returns whether it worked.
    fn connect(&mut self, window: &mut Window) -> bool {
        let address = self.address();
        let user = Text::<96>::from(self.fields[1].text.trim());
        let problem = if address.is_empty() {
            tr(
                "Type the address of the server first.",
                "Najpierw wpisz adres serwera.",
            )
        } else if address.contains(['@', '|']) || user.contains('|') {
            tr(
                "The user goes into the field below, not into the address.",
                "Użytkownika wpisz w polu poniżej, a nie w adresie.",
            )
        } else if self.protocol == Protocol::Smb && !address.contains('/') {
            tr(
                "Add the name of the shared folder, for example: server/Music.",
                "Dopisz nazwę udostępnionego folderu, na przykład: serwer/Muzyka.",
            )
        } else {
            ""
        };
        if !problem.is_empty() {
            self.active = 0;
            self.fail(problem);
            return false;
        }
        self.failed = false;
        self.message = Text::from(tr("Connecting...", "Łączenie..."));
        self.show(window);

        let kind = match self.protocol {
            Protocol::Ftp => NETFS_FTP,
            Protocol::Smb => NETFS_SMB,
        };
        let mut url = Text::<200>::default();
        let _ = write!(url, "{}://", self.protocol.scheme());
        let password = &self.fields[2].text;
        if self.save && !user.is_empty() {
            let _ = write!(url, "{}@", &*user);
        }
        let _ = write!(url, "{}", &*address);
        let name = self.drive_name(&address, &url);
        match fs::connect(kind, &name, &address, &user, password) {
            Ok(folder) => {
                let name = folder.rsplit_once('/').map_or("", |parts| parts.1);
                let saved = self.save.then_some(&**password);
                if let Err(code) = keep(name, Some((&url, saved))) {
                    let _ = client::show_error(FILE, code);
                }
                if let Err(code) = client::open_path(LAUNCH_FOLDER, &folder) {
                    let _ = client::show_error(&folder, code);
                }
                true
            }
            Err(code) => {
                if code == errno::EACCES {
                    self.active = if user.is_empty() { 1 } else { 2 };
                }
                self.fail(&reason(code, self.protocol));
                false
            }
        }
    }

    fn fail(&mut self, message: &str) {
        self.message = Text::from(message);
        self.failed = true;
        sound::play(Sound::Exclamation);
    }

    /// Name for the drive: its last folder or its server, and not that of another server in the list.
    fn drive_name(&self, address: &str, url: &str) -> Text<NETFS_NAME> {
        if !self.name.is_empty() {
            return self.name;
        }
        let list = load();
        if let Some(known) = Saved::all(&list).find(|saved| saved.url == url) {
            return Text::from(known.name);
        }
        let (host, folder) = address.split_once('/').unwrap_or((address, ""));
        let host = host.split_once(':').map_or(host, |parts| parts.0);
        let last = folder.rsplit_once('/').map_or(folder, |parts| parts.1);
        let base = match last.trim_start_matches('.') {
            "" => host,
            last => last,
        };
        let mut name = Text::<NETFS_NAME>::from(base);
        for number in 2..=MOST_SAVED + 1 {
            if !Saved::all(&list).any(|saved| *saved.name == *name) {
                break;
            }
            name = Text::default();
            for character in base.chars() {
                if name.len() + character.len_utf8() + 2 > NETFS_NAME {
                    break;
                }
                name.push(character);
            }
            let _ = write!(name, " {number}");
        }
        name
    }

    fn show(&self, window: &mut Window) {
        self.draw(&mut window.canvas());
        window.present();
    }

    fn draw(&self, canvas: &mut Canvas) {
        canvas.fill(canvas.clip(), BG);
        canvas.icon(&icons::NETWORK, EDGE, EDGE, 48);
        let left = EDGE + 66;
        canvas.text(&font::TITLE, left, EDGE, self.protocol.title(), TEXT);
        let about = Rect::new(left, EDGE + 28, WIDTH - left - EDGE, 60);
        let text = match self.protocol {
            Protocol::Ftp => tr(
                "FTP does not encrypt anything. Use it only in networks that you trust.",
                "FTP niczego nie szyfruje. Używaj go tylko w sieciach, którym ufasz.",
            ),
            Protocol::Smb => tr(
                "A folder that another computer or a NAS shares.",
                "Folder udostępniony przez inny komputer lub serwer NAS.",
            ),
        };
        canvas.text_wrapped(&font::TEXT, about, text, MUTED, Align::Left);
        let labels = [
            tr("Address", "Adres"),
            tr("User", "Użytkownik"),
            tr("Password", "Hasło"),
        ];
        let guest = tr("empty for a guest", "puste dla gościa");
        let hints = [self.protocol.example(), guest, ""];
        for (i, field) in self.fields.iter().enumerate() {
            let place = place(i);
            canvas.text(&font::TEXT, EDGE, place.y + 8, labels[i], TEXT);
            field.draw(canvas, place, i == self.active, hints[i]);
        }
        let color = if self.failed { WARN_RED } else { MUTED };
        let area = save_box();
        let square = Rect::new(area.x, area.y + 3, 18, 18);
        canvas.rounded(square, 5, if self.save { ACCENT } else { PANEL }, 255);
        let edge = if self.active == SAVE { ACCENT } else { BORDER };
        canvas.outline(square, 5, edge);
        if self.save {
            canvas.text_centered(&font::BOLD, square, "✓", BG);
        }
        let label = tr("Save the user and password", "Zapisz użytkownika i hasło");
        canvas.text(&font::TEXT, square.x + 28, area.y + 4, label, TEXT);
        let y = area.y + area.h + 6;
        let area = Rect::new(EDGE, y, WIDTH - 2 * EDGE, 36);
        canvas.text_wrapped(&font::TEXT, area, &self.message, color, Align::Left);
        canvas.fill(Rect::new(0, HEIGHT - 54, WIDTH, 54), PANEL);
        canvas.fill(Rect::new(0, HEIGHT - 54, WIDTH, 1), BORDER);
        let labels = [tr("Cancel", "Anuluj"), tr("Connect", "Połącz")];
        for (i, label) in labels.into_iter().enumerate() {
            let area = button(i);
            canvas.rounded(area, 6, PANEL_ALT, 255);
            canvas.outline(area, 6, if i == 1 { ACCENT } else { BORDER });
            canvas.text_centered(&font::BOLD, area, label, TEXT);
        }
    }
}

impl Protocol {
    fn scheme(self) -> &'static str {
        match self {
            Self::Ftp => "ftp",
            Self::Smb => "smb",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Ftp => tr("FTP server", "Serwer FTP"),
            Self::Smb => tr("Windows or Samba (SMB)", "Windows lub Samba (SMB)"),
        }
    }

    fn example(self) -> &'static str {
        match self {
            Self::Ftp => tr("ftp.example.com/folder", "ftp.przyklad.pl/folder"),
            Self::Smb => tr("server/Music", "serwer/Muzyka"),
        }
    }
}

fn place(index: usize) -> Rect {
    let y = FIELDS - 20 + index as i32 * (field::HEIGHT + 8);
    Rect::new(EDGE + 90, y, WIDTH - 2 * EDGE - 90, field::HEIGHT)
}

/// The box for saving, with its text.
fn save_box() -> Rect {
    let last = place(2);
    Rect::new(last.x, last.y + field::HEIGHT + 8, last.w, 24)
}

/// Cancel and Connect.
fn button(index: usize) -> Rect {
    let x = WIDTH - EDGE - 104 - (1 - index as i32) * 114;
    Rect::new(x, HEIGHT - 42, 104, 30)
}

fn reason(code: isize, protocol: Protocol) -> Text<160> {
    let text = match code {
        errno::EACCES => tr(
            "The server does not accept this user and password.",
            "Serwer nie przyjmuje tego użytkownika i hasła.",
        ),
        errno::ENOENT => tr(
            "This server or folder does not exist. Check the address.",
            "Nie ma takiego serwera albo folderu. Sprawdź adres.",
        ),
        errno::ECONNREFUSED if protocol == Protocol::Smb => tr(
            "This computer does not share any folders.",
            "Ten komputer nie udostępnia żadnych folderów.",
        ),
        errno::ECONNREFUSED => tr(
            "There is no FTP server at this address.",
            "Pod tym adresem nie ma serwera FTP.",
        ),
        errno::ETIMEDOUT | errno::EAGAIN | errno::EHOSTUNREACH => {
            tr("The server does not answer.", "Serwer nie odpowiada.")
        }
        errno::ENETUNREACH => tr(
            "This computer is not connected to a network.",
            "Ten komputer nie jest połączony z siecią.",
        ),
        errno::EINVAL => tr(
            "This address is not correct.",
            "Ten adres jest niepoprawny.",
        ),
        errno::ENOMEM => tr(
            "There are too many network drives. Disconnect one first.",
            "Jest za dużo dysków sieciowych. Najpierw odłącz któryś.",
        ),
        errno::EPROTONOSUPPORT | errno::EOPNOTSUPP | errno::ECONNRESET => tr(
            "The server does not understand this. It may be too old, or something else runs there.",
            "Serwer tego nie rozumie. Może być za stary albo działa tam coś innego.",
        ),
        _ => {
            let mut text = Text::default();
            let failed = tr("It could not be connected", "Nie udało się połączyć");
            let _ = write!(text, "{failed} ({code}).");
            return text;
        }
    };
    Text::from(text)
}
