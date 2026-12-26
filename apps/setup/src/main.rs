#![no_std]
#![no_main]

//! First start: the user chooses a language, makes the first account, may add more accounts and
//! learns the first steps. Systems from before the accounts only make the account. On a system
//! started from a USB stick, disc or the network, which forgets everything, the user tries the
//! system with a ready account or installs it instead. In a window of Hollow Star VM it takes the
//! language and the time zone of the Mac and explains how both work together.

mod account;
mod host;

use host::Host;
use libdelta::delta_abi::{KeyCode, errno};
use libdelta::{fs, println, spawn_elf, try_wait_pid};
use libdelta_ui::accounts::{self as people, Form};
use libdelta_ui::client::{self, Event, Window};
use libdelta_ui::i18n::{self, tr};
use libdelta_ui::{
    ACCENT, ACCENT_AMBER, BG, BORDER, Canvas, MUTED, PANEL, PANEL_ALT, Rect, TEXT, Text, WARN_RED,
    font, settings,
};

const WIDTH: i32 = 540;
const HEIGHT: i32 = 400;
const MARGIN: i32 = 28;

/// Only systems that can be installed have these files, and the program that installs them.
const PAYLOAD: &str = "/system/install";
const INSTALLER: &str = "/user/desktop/Install.hsapp/exec";
const INSTALLER_FOLDER: &str = "/user/desktop/Install.hsapp";
/// The account for trying the system.
const DEMO: &str = "demo";

/// Keys and what they do, in both languages.
const HINTS: [[&str; 4]; 6] = [
    [
        "Double-click",
        "Podwójne kliknięcie",
        "opens files and programs",
        "otwiera pliki i programy",
    ],
    [
        "Right click",
        "Prawy przycisk",
        "shows what else you can do",
        "pokazuje inne czynności",
    ],
    [
        "Windows key",
        "Klawisz Windows",
        "shows all programs",
        "pokazuje wszystkie programy",
    ],
    [
        "Alt + Tab",
        "Alt + Tab",
        "goes to the next window",
        "przechodzi do następnego okna",
    ],
    [
        "Right Alt + letter",
        "Prawy Alt + litera",
        "types Polish letters",
        "wpisuje polskie litery",
    ],
    [
        "Start, Help",
        "Start, Pomoc",
        "explains all keys",
        "wyjaśnia wszystkie klawisze",
    ],
];

/// These have other names on the keyboard of a Mac: the row, and the key in both languages.
const MAC_KEYS: [(usize, [&str; 2]); 3] = [
    (2, ["Left Command", "Lewy Command"]),
    (3, ["Option + Tab", "Option + Tab"]),
    (4, ["Right Option + letter", "Prawy Option + litera"]),
];

/// How the system and the Mac work together, in both languages.
const TOGETHER: [[&str; 4]; 5] = [
    [
        "Files",
        "Pliki",
        "drop them on the window, or open",
        "upuść je na okno albo otwórz",
    ],
    [
        "",
        "",
        "Files, Network, Mac folder",
        "Pliki, Sieć, Folder Maca",
    ],
    [
        "Clipboard",
        "Schowek",
        "copy here and paste on the Mac, or back",
        "skopiuj tu i wklej na Macu albo odwrotnie",
    ],
    [
        "Command + key",
        "Command + klawisz",
        "is Ctrl + key here",
        "działa tu jak Ctrl + klawisz",
    ],
    [
        "Start again",
        "Od nowa",
        "menu Machine of the app erases and reinstalls",
        "menu Maszyna formatuje i instaluje system",
    ],
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Language,
    /// Only on systems that can be installed: to try the system or to install it.
    Purpose,
    Account,
    /// More accounts, after the first one was made.
    Others,
    /// Only in Hollow Star VM: how it works together with the Mac.
    Mac,
    Hints,
}

/// What is typed on the page of the account.
#[derive(Default)]
struct FirstForm {
    name: Text<16>,
    password: Text<64>,
    again: Text<64>,
    /// Field with the cursor: name, password, password again.
    field: usize,
    problem: Option<&'static str>,
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    let mut window = match Window::open("Hollow Star OS", WIDTH as usize, HEIGHT as usize) {
        Ok(window) => window,
        Err(code) => {
            println!("No window: error {code}");
            return 1;
        }
    };
    // Only the account is missing on systems that were set up before there were accounts.
    let only_account = settings::get(&settings::load(), "setup_done") == Some("1");
    let mut page = if only_account {
        Page::Account
    } else {
        Page::Language
    };
    let live = host::is_live() && fs::stat(PAYLOAD).is_ok() && fs::stat(INSTALLER).is_ok();
    let mut host = Host::default();
    // The user has chosen the language.
    let mut chosen = false;
    let mut purpose = Purpose::default();
    let mut form = FirstForm::default();
    // The form for more accounts, and their names.
    let mut other = Form::account(true);
    let mut added = people::People::read("");
    loop {
        if page == Page::Language && host.look() && !chosen {
            host.use_language();
        }
        draw(
            &mut window.canvas(),
            page,
            &form,
            (&other, &added),
            &purpose,
            &host,
            only_account,
        );
        window.present();
        let waits = purpose.installer.is_some() || (page == Page::Language && !host.is_known());
        let event = window.event(if waits { 200 } else { 1000 });
        if page == Page::Purpose {
            page = purpose.react(event, &host);
            continue;
        }
        if page == Page::Others {
            if others(event, &mut other, &mut added) {
                page = if host.is_here { Page::Mac } else { Page::Hints };
            }
            continue;
        }
        let next = match event {
            Some(Event::Key(KeyCode::Enter, _)) => true,
            Some(Event::Key(KeyCode::Esc, _)) if !only_account => {
                page = match page {
                    Page::Hints if purpose.demo => Page::Hints,
                    Page::Hints if host.is_here => Page::Mac,
                    Page::Hints | Page::Mac => Page::Others,
                    _ => Page::Language,
                };
                false
            }
            Some(Event::Key(
                KeyCode::Left | KeyCode::Right | KeyCode::Up | KeyCode::Down | KeyCode::Tab,
                _,
            )) if page == Page::Language => {
                i18n::set_polish(!i18n::polish());
                chosen = true;
                false
            }
            Some(Event::Key(key, character)) if page == Page::Account => {
                form.key(key, character);
                false
            }
            Some(Event::Click { x, y, .. }) => {
                for polish in [false, true] {
                    if page == Page::Language && language_button(polish).contains(x, y) {
                        i18n::set_polish(polish);
                        chosen = true;
                    }
                }
                if page == Page::Account
                    && let Some(field) = (0..3).find(|i| field_area(*i).contains(x, y))
                {
                    form.field = field;
                }
                next_button().contains(x, y)
            }
            _ => false,
        };
        match page {
            Page::Language if next && live => page = Page::Purpose,
            Page::Language if next => page = Page::Account,
            Page::Account if next => {
                form.problem = form.check();
                if form.problem.is_none() {
                    if host.is_here && !live {
                        host::remove_installer([INSTALLER_FOLDER, PAYLOAD]);
                    }
                    // The account is made now, so that its administrator can add more.
                    if let Err(problem) = make_first(&form.name, &form.password, &host) {
                        form.problem = Some(problem);
                    } else if only_account {
                        let _ = client::settings_changed();
                        return 0;
                    } else {
                        page = Page::Others;
                    }
                }
            }
            Page::Mac if next => page = Page::Hints,
            Page::Hints if next => {
                let _ = client::settings_changed();
                return 0;
            }
            _ => {}
        }
    }
}

/// The page for trying the system or installing it.
#[derive(Default)]
struct Purpose {
    install: bool,
    /// The system is tried with a ready account.
    demo: bool,
    /// The program that installs the system, while it is open.
    installer: Option<usize>,
    problem: Option<&'static str>,
}

impl Purpose {
    /// Takes an event. Returns the page that is shown next.
    fn react(&mut self, event: Option<Event>, host: &Host) -> Page {
        if let Some(pid) = self.installer {
            if try_wait_pid(pid) != Err(errno::EAGAIN) {
                self.installer = None;
            }
            return Page::Purpose;
        }
        match event {
            Some(Event::Key(KeyCode::Esc, _)) => return Page::Language,
            Some(Event::Key(
                KeyCode::Left | KeyCode::Right | KeyCode::Up | KeyCode::Down | KeyCode::Tab,
                _,
            )) => self.install = !self.install,
            Some(Event::Key(KeyCode::Enter, _)) => return self.start(host),
            Some(Event::Click { x, y, .. }) if next_button().contains(x, y) => {
                return self.start(host);
            }
            Some(Event::Click { x, y, .. }) => {
                let hit = [false, true].into_iter();
                let mut hit = hit.filter(|install| purpose_row(*install).contains(x, y));
                self.install = hit.next().unwrap_or(self.install);
            }
            _ => return Page::Purpose,
        }
        self.problem = None;
        Page::Purpose
    }

    fn start(&mut self, host: &Host) -> Page {
        if !self.install {
            self.problem = make_first(DEMO, "", host).err();
            self.demo = self.problem.is_none();
            return match self.problem {
                None => Page::Hints,
                Some(_) => Page::Purpose,
            };
        }
        save_settings(false, host);
        match open_installer() {
            Ok(pid) => self.installer = Some(pid),
            Err(code) => {
                println!("The installer did not start: error {code}");
                self.problem = Some(tr(
                    "The installer did not start.",
                    "Instalator się nie uruchomił.",
                ));
            }
        }
        Page::Purpose
    }
}

fn open_installer() -> libdelta::Result<usize> {
    spawn_elf("Install", &fs::read(INSTALLER)?)
}

/// Takes an event on the page with more accounts. Returns whether to go on.
fn others(event: Option<Event>, form: &mut Form, added: &mut people::People) -> bool {
    let add = match event {
        // Enter adds what was typed, or goes on when nothing was.
        Some(Event::Key(KeyCode::Enter, _)) if form.name.is_empty() => return true,
        Some(Event::Key(KeyCode::Enter, _)) => true,
        Some(Event::Key(KeyCode::Esc, _)) => return true,
        Some(Event::Key(key, character)) => {
            form.key(key, character);
            false
        }
        Some(Event::Click { x, y, .. }) if next_button().contains(x, y) => return true,
        Some(Event::Click { x, y, .. }) => {
            form.click(other_form_area(), x, y);
            add_button().contains(x, y)
        }
        _ => false,
    };
    if !add {
        return false;
    }
    if let Some(problem) = form.check() {
        form.problem = Some(problem);
        return false;
    }
    match people::change(&form.name, form.change()) {
        Ok(()) => {
            if let Some(slot) = added.all.get_mut(added.count) {
                slot.name = form.name;
                slot.admin = form.admin;
                added.count += 1;
            }
            *form = Form::account(true);
        }
        Err(code) => form.problem = Some(people::problem(code)),
    }
    false
}

impl FirstForm {
    fn key(&mut self, key: KeyCode, character: char) {
        let field = self.field;
        match key {
            KeyCode::Tab | KeyCode::Down => self.field = (field + 1) % 3,
            KeyCode::Up => self.field = (field + 2) % 3,
            KeyCode::Backspace => match field {
                0 => self.name.pop(),
                1 => self.password.pop(),
                _ => self.again.pop(),
            },
            KeyCode::Char if !character.is_control() => {
                match field {
                    // Names are typed in small letters.
                    0 => self.name.push(character.to_ascii_lowercase()),
                    1 => self.password.push(character),
                    _ => self.again.push(character),
                };
            }
            _ => return,
        }
        self.problem = None;
    }

    fn check(&self) -> Option<&'static str> {
        if self.name.is_empty() {
            return Some(tr("Type a name.", "Wpisz nazwę."));
        }
        if !vfs_core::accounts::valid_name(&self.name) {
            return Some(tr(
                "Names have small letters a-z and digits only.",
                "Nazwa ma tylko małe litery a-z i cyfry.",
            ));
        }
        (*self.password != *self.again).then(|| {
            tr(
                "The passwords are not the same.",
                "Hasła nie są takie same.",
            )
        })
    }
}

/// Saves the language, the time zone of the Mac, and whether the first start is done. They stay
/// outside the accounts too, for the login screen.
fn save_settings(done: bool, host: &Host) {
    // Reading the settings changes the language to the one in them.
    let polish = i18n::polish();
    let old = settings::load();
    i18n::set_polish(polish);
    let mut new = settings::set(&old, "lang", tr("en", "pl"));
    if let Some(zone) = host
        .timezone()
        .filter(|_| settings::get(&new, "tz").is_none())
    {
        new = settings::set(&new, "tz", &zone);
    }
    if done {
        new = settings::set(&new, "setup_done", "1");
    }
    if let Err(code) = settings::save(&new) {
        println!("The settings were not saved: error {code}");
    }
}

/// Makes the first account and logs in.
fn make_first(name: &str, password: &str, host: &Host) -> Result<(), &'static str> {
    save_settings(true, host);
    account::create(name, password).map_err(|code| {
        println!("The account was not made: error {code}");
        people::problem(code)
    })
}

fn purpose_row(install: bool) -> Rect {
    Rect::new(
        MARGIN,
        112 + i32::from(install) * 84,
        WIDTH - 2 * MARGIN,
        72,
    )
}

fn language_button(polish: bool) -> Rect {
    let w = (WIDTH - 2 * MARGIN - 20) / 2;
    Rect::new(MARGIN + i32::from(polish) * (w + 20), 150, w, 90)
}

fn field_area(field: usize) -> Rect {
    Rect::new(
        MARGIN + 170,
        112 + field as i32 * 46,
        WIDTH - 2 * MARGIN - 170,
        32,
    )
}

fn next_button() -> Rect {
    Rect::new(WIDTH - MARGIN - 130, HEIGHT - MARGIN - 36, 130, 36)
}

/// The form for more accounts.
fn other_form_area() -> Rect {
    Rect::new(MARGIN, 108, WIDTH - 2 * MARGIN, 4 * people::ROW)
}

fn add_button() -> Rect {
    let next = next_button();
    Rect::new(next.x - 140, next.y, 130, next.h)
}

fn draw(
    canvas: &mut Canvas,
    page: Page,
    form: &FirstForm,
    (other, added): (&Form, &people::People),
    purpose: &Purpose,
    host: &Host,
    only_account: bool,
) {
    canvas.fill(canvas.clip(), BG);
    canvas.text(&font::TITLE, MARGIN, 30, "★", ACCENT);
    let title = match page {
        Page::Language => tr("Welcome to Hollow Star OS", "Witaj w Hollow Star OS"),
        Page::Purpose => tr("What do you want to do?", "Co chcesz zrobić?"),
        Page::Account => tr("Your account", "Twoje konto"),
        Page::Others => tr("Other accounts", "Inne konta"),
        Page::Mac => tr("Together with your Mac", "Razem z Makiem"),
        Page::Hints => tr("Good to know", "Warto wiedzieć"),
    };
    canvas.text(&font::TITLE, MARGIN + 32, 30, title, TEXT);
    canvas.fill(Rect::new(MARGIN, 66, WIDTH - 2 * MARGIN, 1), BORDER);

    match page {
        Page::Language => {
            canvas.text(&font::TEXT, MARGIN, 88, "Choose your language", TEXT);
            canvas.text(&font::TEXT, MARGIN, 112, "Wybierz język", TEXT);
            for (polish, name) in [(false, "English"), (true, "Polski")] {
                let area = language_button(polish);
                let chosen = polish == i18n::polish();
                canvas.rounded(area, 10, if chosen { PANEL_ALT } else { PANEL }, 255);
                canvas.outline(area, 10, if chosen { ACCENT } else { BORDER });
                let color = if chosen { ACCENT_AMBER } else { TEXT };
                canvas.text_centered(&font::TITLE, area, name, color);
            }
        }
        Page::Purpose => draw_purpose(canvas, purpose),
        Page::Account => draw_form(canvas, form),
        Page::Others => draw_others(canvas, other, added),
        Page::Mac => {
            for (i, row) in TOGETHER.iter().enumerate() {
                let (key, action) = tr((row[0], row[2]), (row[1], row[3]));
                draw_hint(canvas, i, key, action);
            }
            let zone = host.timezone();
            let zone = zone.as_deref();
            let zone = zone.unwrap_or(tr("choose it in Settings", "wybierz ją w Ustawieniach"));
            let key = tr("Time zone", "Strefa czasowa");
            draw_hint(canvas, TOGETHER.len(), key, zone);
        }
        Page::Hints => {
            for (i, hint) in HINTS.iter().enumerate() {
                let (mut key, action) = tr((hint[0], hint[2]), (hint[1], hint[3]));
                let on_mac = MAC_KEYS.iter().find(|(row, _)| *row == i && host.is_here);
                if let Some((_, [english, polish])) = on_mac {
                    key = tr(english, polish);
                }
                draw_hint(canvas, i, key, action);
            }
        }
    }

    let button = next_button();
    canvas.rounded(button, 8, ACCENT, 255);
    let label = match page {
        Page::Account if only_account => tr("Start", "Zaczynamy"),
        Page::Purpose if purpose.install => tr("Install", "Zainstaluj"),
        Page::Purpose => tr("Try", "Wypróbuj"),
        Page::Others if added.count == 0 => tr("Skip", "Pomiń"),
        Page::Language | Page::Account | Page::Others | Page::Mac => tr("Next", "Dalej"),
        Page::Hints => tr("Start", "Zaczynamy"),
    };
    canvas.text_centered(&font::BOLD, button, label, BG);
    let keys = match page {
        Page::Language => tr(
            "[Arrows] Choose   [Enter] Next",
            "[Strzałki] Wybór   [Enter] Dalej",
        ),
        Page::Purpose => tr(
            "[Arrows] Choose   [Esc] Back",
            "[Strzałki] Wybór   [Esc] Wstecz",
        ),
        Page::Account => tr(
            "[Tab] Next field   [Enter] Next",
            "[Tab] Następne pole   [Enter] Dalej",
        ),
        Page::Others => tr("[Tab] Field   [Enter] Add", "[Tab] Pole   [Enter] Dodaj"),
        Page::Mac => tr("[Esc] Back   [Enter] Next", "[Esc] Wstecz   [Enter] Dalej"),
        Page::Hints if purpose.demo => "[Enter] Start",
        Page::Hints => tr("[Esc] Back   [Enter] Start", "[Esc] Wstecz   [Enter] Start"),
    };
    canvas.text(&font::TEXT, MARGIN, button.y + 13, keys, MUTED);
}

/// A row of a list of hints.
fn draw_hint(canvas: &mut Canvas, row: usize, key: &str, action: &str) {
    let y = 90 + row as i32 * 30;
    canvas.text(&font::BOLD, MARGIN, y, key, ACCENT_AMBER);
    canvas.text(&font::TEXT, MARGIN + 170, y, action, TEXT);
}

/// The two choices on a system that can be installed.
fn draw_purpose(canvas: &mut Canvas, purpose: &Purpose) {
    let intro = tr(
        "The system now runs from the USB stick, disc or network.",
        "System działa teraz z pendrive'a, płyty lub sieci.",
    );
    canvas.text(&font::TEXT, MARGIN, 84, intro, MUTED);
    let rows = tr(
        [
            [
                "Try the system (demo)",
                "Nothing on your disks changes.",
                "Everything you make is forgotten when the computer goes off.",
            ],
            [
                "Install on the disk",
                "Next to other systems or on the whole disk.",
                "You choose the disk and confirm before anything is written.",
            ],
        ],
        [
            [
                "Wypróbuj system (demo)",
                "Na Twoich dyskach nic się nie zmieni.",
                "Po wyłączeniu komputera wszystkie zmiany znikną.",
            ],
            [
                "Zainstaluj na dysku",
                "Obok innych systemów albo na całym dysku.",
                "Wybierzesz dysk i potwierdzisz, zanim cokolwiek się zapisze.",
            ],
        ],
    );
    for (install, lines) in [false, true].into_iter().zip(rows) {
        let area = purpose_row(install);
        let chosen = purpose.install == install;
        canvas.rounded(area, 10, if chosen { PANEL_ALT } else { PANEL }, 255);
        canvas.outline(area, 10, if chosen { ACCENT } else { BORDER });
        let color = if chosen { ACCENT_AMBER } else { TEXT };
        canvas.text(&font::BOLD, area.x + 14, area.y + 9, lines[0], color);
        canvas.text(&font::TEXT, area.x + 14, area.y + 31, lines[1], TEXT);
        canvas.text(&font::TEXT, area.x + 14, area.y + 49, lines[2], MUTED);
    }
    let y = purpose_row(true).y + 84;
    if let Some(problem) = purpose.problem {
        canvas.text(&font::TEXT, MARGIN, y, problem, WARN_RED);
    } else if purpose.installer.is_some() {
        let open = tr("The installer is open.", "Instalator jest otwarty.");
        canvas.text(&font::TEXT, MARGIN, y, open, MUTED);
    }
}

/// The form for more accounts and the accounts added so far.
fn draw_others(canvas: &mut Canvas, form: &Form, added: &people::People) {
    let intro = tr(
        "Others who use this computer can get their own account.",
        "Inne osoby mogą dostać własne konto na tym komputerze.",
    );
    canvas.text(&font::TEXT, MARGIN, 84, intro, MUTED);
    form.draw(canvas, other_form_area());
    let y = other_form_area().y + form.height() + 2;
    if let Some(problem) = form.problem {
        canvas.text(&font::TEXT, MARGIN, y, problem, WARN_RED);
    } else if added.count == 0 {
        let none = tr("The password may stay empty.", "Hasło może zostać puste.");
        canvas.text(&font::TEXT, MARGIN, y, none, MUTED);
    } else {
        let mut x = MARGIN;
        for person in added.iter() {
            let picture = Rect::new(x, y - 5, 22, 22);
            people::picture(canvas, picture, &person.name, person.face, None);
            x = canvas.text(&font::TEXT, x + 28, y, &person.name, TEXT) + 16;
        }
    }
    let add = add_button();
    canvas.rounded(add, 8, PANEL_ALT, 255);
    canvas.outline(add, 8, BORDER);
    canvas.text_centered(&font::BOLD, add, tr("Add", "Dodaj"), TEXT);
}

fn draw_form(canvas: &mut Canvas, form: &FirstForm) {
    let intro = tr("The password may stay empty.", "Hasło może zostać puste.");
    canvas.text(&font::TEXT, MARGIN, 84, intro, MUTED);
    let labels = tr(
        ["Name", "Password", "Password again"],
        ["Nazwa", "Hasło", "Hasło jeszcze raz"],
    );
    for (i, label) in labels.iter().enumerate() {
        let area = field_area(i);
        canvas.text(&font::BOLD, MARGIN, area.y + 11, label, TEXT);
        let active = form.field == i;
        canvas.rounded(area, 8, if active { PANEL_ALT } else { PANEL }, 255);
        canvas.outline(area, 8, if active { ACCENT } else { BORDER });
        let mut shown = Text::<64>::default();
        match i {
            0 => shown.push_str(&form.name),
            _ => {
                let typed = if i == 1 { &form.password } else { &form.again };
                typed.chars().for_each(|_| {
                    shown.push('•');
                });
            }
        }
        let end = canvas.text(&font::TEXT, area.x + 10, area.y + 11, &shown, TEXT);
        if active {
            canvas.fill(Rect::new(end + 2, area.y + 8, 2, 16), ACCENT);
        }
    }
    if let Some(problem) = form.problem {
        canvas.text(&font::TEXT, MARGIN, 256, problem, WARN_RED);
    }
}
