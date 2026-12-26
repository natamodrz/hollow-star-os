#![no_std]
#![no_main]

//! Linux: turns on programs made for Linux (`lin-compat`), installs systems whose files they see,
//! and changes what they get. The command `lin-compat` does the same in a terminal.

mod draw;

use core::fmt::Write;

use libdelta::delta_abi::{KeyCode, errno};
use libdelta::{Result, fs, println, uptime_ms};
use libdelta_ui::client::{self, Event, Pointer, Window};
use libdelta_ui::field::Field;
use libdelta_ui::i18n::tr;
use libdelta_ui::linux;
use libdelta_ui::{ACCENT_AMBER, OK_GREEN, Text, WARN_RED};
use linux_manager::install::{self, Offer};
use linux_manager::options::{self, Options};
use linux_manager::systems::{self, Partitions, State, System};
use linux_manager::{Failure, Step, files};

/// As many as the window has place for.
const MOST: usize = 6;
const MOST_OFFERS: usize = 5;
/// Time between two pictures of the progress.
const PICTURE_MS: u64 = 100;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Systems,
    Install,
    Options,
}

const PAGES: [Page; 3] = [Page::Systems, Page::Install, Page::Options];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Open(Page),
    /// Turns the programs on or off.
    Switch,
    /// One of the systems.
    Select(usize),
    Use,
    Terminal,
    Update,
    Remove,
    /// What to install, and where.
    Source(usize),
    Place(usize),
    TypeSource,
    TypePlace,
    Install,
    /// One of `options::CHOICES`, and whether it gets its second value.
    Choose(usize, bool),
    Mesa,
    Full,
}

/// The field that takes the keys.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Typing {
    Source,
    Place,
}

struct Tool {
    page: Page,
    admin: bool,
    options: Options,
    /// What the kernel does now.
    on: bool,
    systems: [System; MOST],
    system_count: usize,
    selected: usize,
    offers: [Offer; MOST_OFFERS],
    offer_count: usize,
    /// One of the offers, then a copy of the system in use. After them comes what is typed.
    source: usize,
    source_field: Field<240>,
    places: [(linux::Root, u64); MOST],
    place_count: usize,
    /// One of the places, or after them what is typed.
    place: usize,
    place_field: Field,
    typing: Option<Typing>,
    /// The user was asked and has to press the button again.
    asked: Option<Action>,
    message: Option<(Text<160>, u32)>,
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
    let mut window = Window::open("Linux", draw::WIDTH as usize, draw::HEIGHT as usize)?;
    let mut tool = Tool {
        page: Page::Systems,
        admin: fs::session().is_none_or(|session| session.admin),
        options: Options::default(),
        on: false,
        systems: [System::default(); MOST],
        system_count: 0,
        selected: 0,
        offers: [Offer::default(); MOST_OFFERS],
        offer_count: 0,
        source: 0,
        source_field: Field::default(),
        places: [(linux::Root::default(), 0); MOST],
        place_count: 0,
        place: 0,
        place_field: Field::default(),
        typing: None,
        asked: None,
        message: None,
    };
    tool.look();
    if tool.system().is_none() {
        tool.page = Page::Install;
    }
    loop {
        draw::window(&mut window.canvas(), &tool);
        window.present();
        let hand = |x, y| Pointer::hand(draw::action_at(&tool, x, y).is_some());
        match window.event_over(30_000, hand) {
            Some(Event::Key(key, character)) => {
                if tool.typing.is_some() {
                    tool.type_key(key, character);
                } else if key == KeyCode::Esc {
                    return Ok(());
                } else if let Some(action) = tool.key_action(key) {
                    tool.act(action, &mut window);
                }
            }
            Some(Event::Click { x, y, buttons: 1 }) => {
                tool.typing = None;
                if let Some(action) = draw::action_at(&tool, x, y) {
                    tool.act(action, &mut window);
                }
            }
            Some(Event::Drop { path, .. }) => tool.take_dropped(&path),
            // Something may have changed meanwhile.
            None | Some(Event::Settings) => tool.look(),
            _ => {}
        }
    }
}

impl Tool {
    /// Finds out what is there.
    fn look(&mut self) {
        let partitions = Partitions::now();
        self.on = options::is_switched_on();
        self.options = Options::read();
        (self.systems, self.system_count) = systems::list(&partitions);
        self.selected = self.selected.min(self.system_count.saturating_sub(1));
        (self.offers, self.offer_count) = install::offers();
        self.source = self.source.min(self.typed_source());
        self.find_places(&partitions);
    }

    fn find_places(&mut self, partitions: &Partitions) {
        let offer = self.offers[..self.offer_count].get(self.source);
        let id = offer.map_or(Text::from("system"), |offer| offer.id);
        let (places, count) = systems::places::<MOST>(partitions, &id);
        self.places = places.map(|root| (root, partitions.free(&root).unwrap_or(0)));
        self.place_count = count;
        self.place = self.place.min(count);
    }

    /// The selected system, if it is one.
    fn system(&self) -> Option<&System> {
        let system = self.systems[..self.system_count].get(self.selected)?;
        matches!(system.state, State::Ready | State::Unfinished).then_some(system)
    }

    /// The system in use, if there is one.
    fn used(&self) -> Option<&System> {
        let first = self.systems[..self.system_count].first()?;
        (first.state == State::Ready).then_some(first)
    }

    /// The number of the source that is typed. In front of it are the offers and the copy.
    fn typed_source(&self) -> usize {
        self.offer_count + usize::from(self.used().is_some())
    }

    fn say(&mut self, text: &str, color: u32) {
        self.message = Some((Text::from(text), color));
    }

    fn fail(&mut self, failure: Failure) {
        self.message = Some((failure.describe(), WARN_RED));
    }

    fn type_key(&mut self, key: KeyCode, character: char) {
        match (key, self.typing) {
            (KeyCode::Esc | KeyCode::Enter, _) | (_, None) => self.typing = None,
            (KeyCode::Tab, Some(Typing::Source)) => {
                self.typing = Some(Typing::Place);
                self.place = self.place_count;
            }
            (KeyCode::Tab, Some(Typing::Place)) => self.typing = None,
            (_, Some(Typing::Source)) => {
                self.source_field.key(key, character);
            }
            (_, Some(Typing::Place)) => {
                self.place_field.key(key, character);
            }
        }
    }

    fn key_action(&self, key: KeyCode) -> Option<Action> {
        let page = PAGES.iter().position(|page| *page == self.page)?;
        let up = key == KeyCode::Up;
        let next = |now: usize| if up { now.saturating_sub(1) } else { now + 1 };
        Some(match (key, self.page) {
            (KeyCode::Tab, _) => Action::Open(PAGES[(page + 1) % PAGES.len()]),
            (KeyCode::Up | KeyCode::Down, Page::Systems) => {
                Action::Select(next(self.selected).min(self.system_count.saturating_sub(1)))
            }
            (KeyCode::Up | KeyCode::Down, Page::Install) => {
                Action::Source(next(self.source).min(self.typed_source()))
            }
            (KeyCode::Enter, Page::Systems) => Action::Use,
            (KeyCode::Enter, Page::Install) => Action::Install,
            _ => return None,
        })
    }

    /// A folder is a place, a file has a system.
    fn take_dropped(&mut self, path: &str) {
        self.page = Page::Install;
        match fs::stat(path) {
            Ok(stat) if stat.is_dir => {
                self.place_field.text = Text::from(path);
                self.place = self.place_count;
            }
            Ok(_) => {
                self.source_field.text = Text::from(path);
                self.source = self.typed_source();
            }
            Err(_) => {}
        }
    }

    fn act(&mut self, action: Action, window: &mut Window) {
        let asked = self.asked.take() == Some(action);
        self.message = None;
        let changes = !matches!(
            action,
            Action::Open(_)
                | Action::Select(_)
                | Action::Source(_)
                | Action::Place(_)
                | Action::TypeSource
                | Action::TypePlace
                | Action::Terminal
        );
        if changes && !self.admin {
            return self.fail(Failure::Code(errno::EPERM));
        }
        match action {
            Action::Open(page) => self.page = page,
            Action::Switch => self.switch(!self.on),
            Action::Select(index) => self.selected = index,
            Action::Use => self.use_selected(),
            Action::Terminal => self.open_terminal(""),
            Action::Update => self.open_terminal("-u"),
            Action::Mesa => self.open_terminal("-m"),
            Action::Full => self.open_terminal("-f"),
            Action::Remove => self.remove(asked, window),
            Action::Source(index) => {
                self.source = index;
                self.find_places(&Partitions::now());
            }
            Action::TypeSource => {
                self.source = self.typed_source();
                self.typing = Some(Typing::Source);
            }
            Action::Place(index) => self.place = index,
            Action::TypePlace => {
                self.place = self.place_count;
                self.typing = Some(Typing::Place);
            }
            Action::Install => self.install(window),
            Action::Choose(choice, second) => {
                self.options.second[choice] = second;
                match self.options.save() {
                    Ok(()) => self.say(
                        tr(
                            "Programs that start from now on get this.",
                            "Dotyczy programów uruchamianych od teraz.",
                        ),
                        OK_GREEN,
                    ),
                    Err(code) => self.fail(Failure::Code(code)),
                }
            }
        }
    }

    fn switch(&mut self, on: bool) {
        match options::switch(on) {
            Ok(true) => {}
            Ok(false) => self.say(
                tr(
                    "This was not saved, so it lasts until the computer restarts.",
                    "Nie zapisano tego, więc działa do ponownego uruchomienia.",
                ),
                ACCENT_AMBER,
            ),
            Err(code) => self.fail(Failure::Code(code)),
        }
        self.look();
    }

    fn open_terminal(&mut self, argument: &str) {
        let mut text = Text::<64>::from("Terminal:");
        let _ = write!(text, "{}{argument}", linux::TERMINAL);
        if let Err(code) = client::open_path(0, &text) {
            self.fail(Failure::Code(code));
        }
    }

    fn use_selected(&mut self) {
        let Some(system) = self.system().copied() else {
            return;
        };
        if system.state != State::Ready || self.selected == 0 {
            return;
        }
        match systems::select(&system.root) {
            Ok(()) => {
                self.selected = 0;
                self.look();
                self.say(
                    tr(
                        "New Linux programs use this system.",
                        "Nowe programy z Linuksa używają tego systemu.",
                    ),
                    OK_GREEN,
                );
            }
            Err(code) => self.fail(Failure::Code(code)),
        }
    }

    fn remove(&mut self, asked: bool, window: &mut Window) {
        let Some(root) = self.system().map(|system| system.root) else {
            return;
        };
        if !asked {
            self.asked = Some(Action::Remove);
            return self.say(
                tr(
                    "This deletes the system with all its programs. Press the button again.",
                    "To usunie system ze wszystkimi programami. Naciśnij przycisk jeszcze raz.",
                ),
                ACCENT_AMBER,
            );
        }
        let mut result = files::remove(&root, &mut progress(window));
        if result.is_ok() {
            result = systems::forget(&root).map_err(Failure::Code);
        }
        self.look();
        match result {
            Ok(()) => self.say(tr("The system was removed.", "Usunięto system."), OK_GREEN),
            Err(failure) => self.fail(failure),
        }
    }

    fn install(&mut self, window: &mut Window) {
        let place = match self.places[..self.place_count].get(self.place) {
            Some((root, _)) => *root,
            None => Text::from(self.place_field.text.trim_end_matches('/')),
        };
        let offer = self.offers[..self.offer_count].get(self.source);
        let typed = self.source == self.typed_source();
        let address = offer.map_or(self.source_field.text, |offer| offer.url);
        let result = if offer.is_some() || typed {
            install::install(address.trim(), &place, &mut progress(window))
        } else {
            self.copy_used(&place, window)
        };
        let result = result.and_then(|()| Ok(systems::select(&place)?));
        if let Err(failure) = result {
            self.look();
            return self.fail(failure);
        }
        self.page = Page::Systems;
        self.selected = 0;
        self.switch(true);
        if self.message.is_none() {
            let text = tr(
                "The system is installed. Its programs are in Start, in the folder Linux.",
                "Zainstalowano system. Jego programy są w menu Start, w folderze Linux.",
            );
            self.say(text, OK_GREEN);
        }
    }

    fn copy_used(&self, to: &str, window: &mut Window) -> core::result::Result<(), Failure> {
        let from = self.used().ok_or(Failure::NoSystem)?.root;
        if !systems::is_place(to) {
            return Err(Failure::Path);
        }
        if !matches!(systems::state(to), State::Empty | State::Unfinished) {
            return Err(Failure::Taken);
        }
        files::copy(&from, to, &mut progress(window))
    }
}

/// Shows how far something is. Esc or a click on the button stops it.
fn progress(window: &mut Window) -> impl FnMut(Step) -> bool {
    let mut last = 0;
    move |step| {
        let now = uptime_ms();
        if now - last < PICTURE_MS {
            return true;
        }
        last = now;
        draw::progress(&mut window.canvas(), step);
        window.present();
        match window.event(0) {
            Some(Event::Key(KeyCode::Esc, _)) => false,
            Some(Event::Click { x, y, .. }) => !draw::stops(x, y),
            _ => true,
        }
    }
}
