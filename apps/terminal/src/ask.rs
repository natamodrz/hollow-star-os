//! The question before a tab or the window closes while a program still runs there.

use core::fmt::Write;

use libdelta::delta_abi::{FOREIGN_PREFIX, KeyCode, ProcessInfo};
use libdelta::process_status;
use libdelta_ui::client::Event;
use libdelta_ui::i18n::tr;
use libdelta_ui::sound::{self, Sound};
use libdelta_ui::{
    ACCENT, Align, BORDER, Canvas, PANEL, PANEL_ALT, Rect, TEXT, Text, font, icons, shadow,
};

use crate::tabs::{self, Tabs};

const WIDTH: i32 = 400;
const HEIGHT: i32 = 150;
const EDGE: i32 = 16;
const ICON: i32 = 32;
const BUTTON: (i32, i32) = (108, 30);
/// Names in the text; more are only counted.
const NAMES: usize = 4;

/// What the user wants to close.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Closing {
    /// The tab with this shell: its place may change while the user reads.
    Tab(usize),
    Window,
}

/// The programs that would end, without those that only have the same name again.
#[derive(Default)]
pub struct Running {
    names: [Text<24>; NAMES],
    count: usize,
}

impl Running {
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn add(&mut self, name: &str) {
        let shown = self.count.min(NAMES);
        if self.names[..shown].iter().any(|known| **known == *name) {
            return;
        }
        if let Some(free) = self.names.get_mut(self.count) {
            *free = Text::from(name);
        }
        self.count += 1;
    }

    fn describe(&self) -> Text<200> {
        let mut text = Text::default();
        let one = self.count == 1;
        let start = match one {
            true => tr("Still running:", "Nadal działa:"),
            false => tr("Still running:", "Nadal działają:"),
        };
        let _ = write!(text, "{start} ");
        for (i, name) in self.names[..self.count.min(NAMES)].iter().enumerate() {
            let _ = write!(text, "{}{}", if i > 0 { ", " } else { "" }, &**name);
        }
        if self.count > NAMES {
            let _ = write!(text, ", +{}", self.count - NAMES);
        }
        let end = match one {
            true => tr(
                "Closing ends it, and what is not saved is lost.",
                "Zamknięcie zakończy ten program, a niezapisane dane przepadną.",
            ),
            false => tr(
                "Closing ends them, and what is not saved is lost.",
                "Zamknięcie zakończy te programy, a niezapisane dane przepadną.",
            ),
        };
        let _ = write!(text, ". {end}");
        text
    }
}

/// Name of a program as the user knows it. Those that are many commands in one, and programs made
/// for Linux, are called as the command that was typed.
pub fn name_of(program: &ProcessInfo) -> Text<24> {
    let name = &program.name[..usize::from(program.name_len).min(program.name.len())];
    let name = core::str::from_utf8(name).unwrap_or("?");
    // `linux` itself, until the program has said its name.
    let linux = name == "linux" || name.starts_with(FOREIGN_PREFIX);
    let mut start = [0; 256];
    let len = if linux || matches!(name, "busybox" | "nettools" | "systools") {
        process_status(program.pid as usize, &mut start).map_or(0, |(_, len)| len)
    } else {
        0
    };
    // Only the first ones matter, so a letter that is cut in two at the end does not.
    let text = match core::str::from_utf8(&start[..len]) {
        Ok(text) => text,
        Err(error) => core::str::from_utf8(&start[..error.valid_up_to()]).unwrap_or(""),
    };
    let mut words = text.split('\0').take_while(|word| !word.is_empty());
    let command = |word: &str| -> Text<24> {
        Text::from(
            word.rsplit('/')
                .next()
                .unwrap_or(word)
                .trim_start_matches('-'),
        )
    };
    if linux {
        // `linux -0 <name> <file> ...`, which it starts itself with, or `linux -n <script> ...`.
        let word = words.nth(1).filter(|word| matches!(*word, "-0" | "-n"));
        let word = word.and(words.next());
        return match word.map(command) {
            Some(word) if !matches!(&*word, "" | "sh" | "bash") => word,
            _ => Text::from("Linux"),
        };
    }
    let mut words = words.take(2).map(command);
    words
        .find(|word| **word != *name && !word.is_empty())
        .unwrap_or_else(|| Text::from(name))
}

pub struct Question {
    pub closing: Closing,
    running: Running,
    /// The button for Enter: the first one keeps everything, so that nothing ends by accident.
    selected: usize,
}

/// What the user has decided.
pub enum Answer {
    Nothing,
    Keep,
    Close,
}

impl Question {
    pub fn new(closing: Closing, running: Running) -> Self {
        sound::play(Sound::Exclamation);
        Self {
            closing,
            running,
            selected: 0,
        }
    }

    fn area(size: (i32, i32)) -> Rect {
        let w = WIDTH.min(size.0 - 16);
        let room = size.1 - tabs::HEIGHT;
        Rect::new(
            (size.0 - w) / 2,
            tabs::HEIGHT + ((room - HEIGHT) / 3).max(4),
            w,
            HEIGHT,
        )
    }

    fn button(size: (i32, i32), index: i32) -> Rect {
        let Rect { x, y, w, h } = Self::area(size);
        let (width, height) = BUTTON;
        let x = x + w - EDGE - (2 - index) * (width + 10) + 10;
        Rect::new(x, y + h - EDGE - height, width, height)
    }

    /// The button at a point.
    pub fn hit(size: (i32, i32), x: i32, y: i32) -> Option<usize> {
        (0..2).find(|index| Self::button(size, *index as i32).contains(x, y))
    }

    pub fn react(&mut self, event: &Event, size: (i32, i32)) -> Answer {
        let chosen = match *event {
            Event::Key(KeyCode::Left | KeyCode::Right | KeyCode::Tab, _) => {
                self.selected = 1 - self.selected;
                return Answer::Nothing;
            }
            Event::Key(KeyCode::Enter, _) => Some(self.selected),
            Event::Key(KeyCode::Esc, _) => Some(0),
            Event::Click { x, y, .. } => Self::hit(size, x, y),
            _ => None,
        };
        match chosen {
            None => Answer::Nothing,
            Some(0) => Answer::Keep,
            Some(_) => Answer::Close,
        }
    }

    pub fn draw(&self, canvas: &mut Canvas, tabs: &Tabs) {
        let area = Self::area(tabs.size);
        shadow::MENU.draw(canvas, area, 10);
        canvas.rounded(area, 10, PANEL, 255);
        canvas.outline(area, 10, BORDER);
        let (x, y) = (area.x + EDGE, area.y + EDGE);
        canvas.scaled_icon(&icons::WARNING, Rect::new(x, y, ICON, ICON));
        let heading = match self.closing {
            Closing::Tab(_) => tr("Close this tab?", "Zamknąć tę kartę?"),
            Closing::Window => tr("Close the Terminal?", "Zamknąć Terminal?"),
        };
        let left = x + ICON + 14;
        let room = area.x + area.w - EDGE - left;
        canvas.text(&font::BOLD, left, y + 2, heading, TEXT);
        let place = Rect::new(left, y + 26, room, HEIGHT - 2 * EDGE - 26 - BUTTON.1 - 6);
        let text = self.running.describe();
        canvas.text_wrapped(&font::TEXT, place, &text, TEXT, Align::Left);
        let labels = [tr("Cancel", "Anuluj"), tr("Close", "Zamknij")];
        for (i, label) in labels.into_iter().enumerate() {
            let button = Self::button(tabs.size, i as i32);
            canvas.rounded(button, 6, PANEL_ALT, 255);
            let edge = if i == self.selected { ACCENT } else { BORDER };
            canvas.outline(button, 6, edge);
            canvas.text_centered(&font::BOLD, button, label, TEXT);
        }
    }
}
