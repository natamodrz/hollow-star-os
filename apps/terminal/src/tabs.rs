//! The tabs of the window: each has its own shell, text and keys.

use core::fmt::Write;

use libdelta::delta_abi::{
    IpcMessage, MSG_UART_ACK, MSG_UART_READ, ProcessInfo, UART_ANSWER_EDITED, UART_ANSWER_END,
    errno, signal,
};
use libdelta::{Result, port_reply, process_status, try_wait_pid};
use libdelta_ui::i18n::tr;
use libdelta_ui::{
    ACCENT, BORDER, Canvas, MUTED, PANEL, PANEL_ALT, Rect, TEXT, Text, font, icons, linux,
};
use line_input::Input;

use crate::ask::{Closing, Question, Running, name_of};
use crate::screen::Screen;
use crate::{Terminal, family, hang_up, resize, send_foreground, serve, start_shell};

/// Height of the tabs above the text.
pub const HEIGHT: i32 = 32;
const MOST: usize = 8;
const WIDEST: i32 = 190;
/// Each of the two buttons after the tabs.
const BUTTON: i32 = 30;
const CROSS: i32 = 24;
/// Time between two looks at the names of the programs.
const NAMES_MS: u64 = 700;
/// Programs whose tab is known.
const OWNERS: usize = 64;

pub struct Tab {
    pub screen: &'static mut Screen,
    pub terminal: Terminal,
    /// The program in the foreground.
    name: Text<24>,
    /// It has a shell of the Linux system.
    linux: bool,
    /// Something was written since it was last seen.
    news: bool,
}

/// What is at a point of the bar.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Tab(usize),
    Close(usize),
    New,
    NewLinux,
}

pub struct Tabs {
    /// The first [`Self::count`] are there.
    list: [Option<Tab>; MOST],
    pub selected: usize,
    /// Of the window.
    pub size: (i32, i32),
    /// The mouse was pressed on the bar and is still held.
    pub pressed: bool,
    /// Waits for the answer of the user.
    pub question: Option<Question>,
    has_linux: bool,
    /// Text of closed tabs, for new ones.
    spare: [Option<&'static mut Screen>; MOST],
    /// Shells of closed tabs that still run.
    leaving: [usize; MOST],
    /// Programs that wrote or read last, and the shell above them.
    owners: [(u64, usize); OWNERS],
    next_owner: usize,
    last_names: u64,
}

impl Tabs {
    pub fn new(size: (i32, i32), has_linux: bool) -> Self {
        Self {
            list: [const { None }; MOST],
            selected: 0,
            size,
            pressed: false,
            question: None,
            has_linux,
            spare: [const { None }; MOST],
            leaving: [0; MOST],
            owners: [(0, 0); OWNERS],
            next_owner: 0,
            last_names: 0,
        }
    }

    pub fn count(&self) -> usize {
        self.list.iter().flatten().count()
    }

    pub fn is_empty(&self) -> bool {
        self.count() == 0
    }

    /// The tab that is seen. There is one unless [`Self::is_empty`].
    pub fn current(&mut self) -> &mut Tab {
        let tab = self.list[self.selected].as_mut();
        tab.expect("a tab is selected")
    }

    pub fn select(&mut self, index: usize) {
        self.selected = index.min(self.count().saturating_sub(1));
        if let Some(tab) = &mut self.list[self.selected] {
            tab.news = false;
        }
    }

    /// Opens a tab after the others and shows it. `argument` is as for [`start_shell`].
    pub fn open(&mut self, argument: &str) -> Result<()> {
        let index = self.count();
        if index == MOST {
            return Err(errno::ENOMEM);
        }
        let screen = match self.spare.iter_mut().find_map(Option::take) {
            Some(screen) => {
                screen.renew();
                screen
            }
            None => Screen::new()?,
        };
        resize(screen, self.size);
        let started = start_shell(argument);
        let shell = *started.as_ref().unwrap_or(&0);
        // The shell and what it starts are a group of their own, apart from the desktop.
        if shell != 0 {
            let _ = libdelta::set_process_group(shell, 0);
        }
        if let Err(code) = started {
            let text = tr("The shell cannot start", "Powłoka nie może wystartować");
            let mut line = Text::<128>::default();
            let _ = writeln!(line, "{text} (error {code}).");
            screen.write(line.as_bytes());
        }
        let linux = argument.starts_with(linux::TERMINAL);
        self.list[index] = Some(Tab {
            screen,
            terminal: Terminal {
                input: Input::new(),
                foreground: 0,
                shell,
                pointer: (0, 0),
                held: None,
            },
            name: Text::from(if linux { "Linux" } else { "bash" }),
            linux,
            news: false,
        });
        self.select(index);
        Ok(())
    }

    /// Like [`Self::open`]; what went wrong is written in the present tab.
    pub fn open_or_tell(&mut self, argument: &str) -> bool {
        if self.open(argument).is_err() {
            let text = tr("\r\nNo more tabs.\r\n", "\r\nWięcej kart już nie ma.\r\n");
            self.current().screen.write(text.as_bytes());
        }
        true
    }

    /// The programs that end with the tabs that `closing` means.
    fn running(&self, closing: Closing) -> Running {
        let mut list = [ProcessInfo::default(); 64];
        let count = libdelta::processes(&mut list).unwrap_or(0);
        let list = &list[..count];
        let mut running = Running::default();
        for tab in self.list.iter().flatten() {
            let shell = tab.terminal.shell;
            if shell == 0 || (closing != Closing::Window && closing != Closing::Tab(shell)) {
                continue;
            }
            let (family, len) = family(list, shell);
            let is_child = |p: &&ProcessInfo| family[1..len].contains(&(p.pid as usize));
            for program in list.iter().filter(is_child) {
                running.add(&name_of(program));
            }
            // A loop of the shell itself. How a shell for Linux waits is not known here.
            if len == 1 && !tab.linux && !tab.terminal.input.is_awaited() {
                running.add(&tab.name);
            }
        }
        running
    }

    /// Closes a tab, or asks first if programs run there.
    pub fn close_or_ask(&mut self, index: usize) {
        let Some(tab) = self.list.get(index).and_then(Option::as_ref) else {
            return;
        };
        self.ask(Closing::Tab(tab.terminal.shell));
        match self.question {
            Some(_) => self.select(index),
            None => self.close(index),
        }
    }

    /// Closes all tabs, or asks first if programs run there.
    pub fn close_all_or_ask(&mut self) {
        self.ask(Closing::Window);
        if self.question.is_none() {
            self.close_all();
        }
    }

    fn ask(&mut self, closing: Closing) {
        let running = self.running(closing);
        self.question = (!running.is_empty()).then(|| Question::new(closing, running));
    }

    /// Does what the user was asked about.
    pub fn close_asked(&mut self) {
        match self.question.take().map(|question| question.closing) {
            None => {}
            Some(Closing::Window) => self.close_all(),
            Some(Closing::Tab(shell)) => {
                let its = |t: &Option<Tab>| t.as_ref().is_some_and(|t| t.terminal.shell == shell);
                if let Some(index) = self.list.iter().position(its) {
                    self.close(index);
                }
            }
        }
    }

    pub fn close_all(&mut self) {
        while !self.is_empty() {
            self.close(0);
        }
    }

    /// Ends the programs of a tab and closes it.
    pub fn close(&mut self, index: usize) {
        let Some(mut tab) = self.list.get_mut(index).and_then(Option::take) else {
            return;
        };
        hang_up(&tab.terminal);
        tab.terminal.input.end();
        let shell = tab.terminal.shell;
        self.question
            .take_if(|question| question.closing == Closing::Tab(shell));
        if shell != 0
            && try_wait_pid(shell).is_err()
            && let Some(free) = self.leaving.iter_mut().find(|pid| **pid == 0)
        {
            *free = shell;
        }
        if let Some(free) = self.spare.iter_mut().find(|s| s.is_none()) {
            *free = Some(tab.screen);
        }
        self.list[index..].rotate_left(1);
        if index < self.selected {
            self.selected -= 1;
        }
        self.select(self.selected);
    }

    /// Uses a window of another size.
    pub fn resize(&mut self, size: (i32, i32)) {
        self.size = size;
        for tab in self.list.iter_mut().flatten() {
            resize(tab.screen, size);
            send_foreground(&tab.terminal, signal::WINCH, false);
        }
    }

    /// Closes tabs whose shell has ended and looks at the names. Returns whether the picture
    /// changed.
    pub fn look(&mut self, now: u64) -> bool {
        let mut changed = false;
        for index in (0..self.count()).rev() {
            let shell = self.list[index].as_ref().map_or(0, |t| t.terminal.shell);
            if shell != 0 && try_wait_pid(shell).is_ok() {
                self.close(index);
                changed = true;
            }
        }
        if now - self.last_names < NAMES_MS {
            return changed;
        }
        self.last_names = now;
        for pid in self.leaving.iter_mut().filter(|pid| **pid != 0) {
            if try_wait_pid(*pid).is_ok() {
                *pid = 0;
            }
        }
        let mut list = [ProcessInfo::default(); 64];
        let count = libdelta::processes(&mut list).unwrap_or(0);
        for tab in self.list.iter_mut().flatten() {
            let leader = |p: &&ProcessInfo| i64::from(p.pid) == tab.terminal.foreground;
            let Some(program) = list[..count].iter().find(leader) else {
                continue;
            };
            let name = name_of(program);
            if *tab.name != *name {
                tab.name = name;
                changed = true;
            }
        }
        changed
    }

    /// The tab of a program: that of the shell which is it or is above it.
    fn tab_of(&mut self, program: u64) -> Option<usize> {
        let of = |list: &[Option<Tab>], shell: usize| {
            let its = |tab: &Option<Tab>| tab.as_ref().is_some_and(|t| t.terminal.shell == shell);
            list.iter().position(its)
        };
        if let Some((_, shell)) = self.owners.iter().find(|(pid, _)| *pid == program) {
            return of(&self.list, *shell);
        }
        let mut pid = program as usize;
        let mut group = 0;
        // Deeper families are not expected.
        for _ in 0..32 {
            if let Some(index) = of(&self.list, pid).filter(|_| pid != 0) {
                self.owners[self.next_owner] = (program, pid);
                self.next_owner = (self.next_owner + 1) % OWNERS;
                return Some(index);
            }
            let Ok((status, _)) = process_status(pid, &mut []) else {
                break;
            };
            if group == 0 {
                group = i64::from(status.group);
            }
            pid = status.parent as usize;
        }
        // Its parents have ended: the group in the foreground tells.
        let its = |t: &Option<Tab>| t.as_ref().is_some_and(|t| t.terminal.foreground == group);
        self.list.iter().position(its).filter(|_| group != 0)
    }

    /// Answers a program. Returns whether the picture changed.
    pub fn serve(&mut self, msg: &IpcMessage) -> bool {
        let Some(index) = self.tab_of(msg.sender_pid) else {
            // Its tab was closed: nobody sees what it writes, and there is nothing to read.
            let mut reply = IpcMessage::new(MSG_UART_ACK);
            reply.len = msg.payload().len() as u32;
            if msg.tag == MSG_UART_READ {
                reply.len = 0;
                reply.flags = UART_ANSWER_EDITED | UART_ANSWER_END;
            }
            let _ = port_reply(msg, &reply);
            return false;
        };
        let Some(tab) = &mut self.list[index] else {
            return false;
        };
        let changed = serve(msg, tab.screen, &mut tab.terminal);
        if index == self.selected {
            return changed;
        }
        changed && !core::mem::replace(&mut tab.news, true)
    }

    fn buttons(&self) -> i32 {
        if self.has_linux { 2 * BUTTON } else { BUTTON }
    }

    fn place(&self, index: usize) -> Rect {
        let room = self.size.0 - self.buttons() - 12;
        let width = (room / self.count().max(1) as i32).min(WIDEST);
        Rect::new(6 + index as i32 * width, 4, width - 4, HEIGHT - 4)
    }

    fn button(&self, index: i32) -> Rect {
        let last = self.place(self.count().max(1) - 1);
        Rect::new(last.x + last.w + 6 + index * BUTTON, 5, BUTTON - 4, 24)
    }

    fn cross(tab: Rect) -> Rect {
        Rect::new(tab.x + tab.w - CROSS, tab.y + 2, CROSS - 2, CROSS)
    }

    pub fn part_at(&self, x: i32, y: i32) -> Option<Part> {
        for index in 0..self.count() {
            let area = self.place(index);
            if area.contains(x, y) {
                return Some(match Self::cross(area).contains(x, y) {
                    true => Part::Close(index),
                    false => Part::Tab(index),
                });
            }
        }
        if self.button(0).contains(x, y) {
            return Some(Part::New);
        }
        (self.has_linux && self.button(1).contains(x, y)).then_some(Part::NewLinux)
    }

    pub fn draw(&self, canvas: &mut Canvas) {
        canvas.fill(Rect::new(0, 0, self.size.0, HEIGHT), PANEL);
        for (index, tab) in self.list.iter().flatten().enumerate() {
            let area = self.place(index);
            let selected = index == self.selected;
            let middle = area.y + area.h / 2;
            if selected {
                // Its lower corners go on into the text.
                canvas.rounded(area, 7, crate::screen::BACKGROUND, 255);
                let below = Rect::new(area.x, area.y + area.h - 8, area.w, 8);
                canvas.fill(below, crate::screen::BACKGROUND);
                canvas.rounded(
                    Rect::new(area.x + 8, area.y, area.w - 16, 2),
                    1,
                    ACCENT,
                    255,
                );
            } else {
                canvas.rounded(area, 7, PANEL_ALT, 255);
            }
            let mut x = area.x + 10;
            if tab.linux {
                canvas.scaled_icon(&icons::TUX, Rect::new(x, middle - 8, 16, 16));
                x += 22;
            }
            if tab.news {
                canvas.rounded(Rect::new(x, middle - 3, 6, 6), 3, ACCENT, 255);
                x += 12;
            }
            let cross = Self::cross(area);
            let mut name = tab.name;
            while !name.is_empty() && font::TEXT.width(&name) > cross.x - x {
                name.pop();
            }
            let color = if selected { TEXT } else { MUTED };
            canvas.text(&font::TEXT, x, middle - 5, &name, color);
            canvas.text_centered(&font::TEXT, cross, "×", MUTED);
        }
        let new = self.button(0);
        canvas.rounded(new, 7, PANEL_ALT, 255);
        let (x, y) = (new.x + new.w / 2, new.y + new.h / 2);
        canvas.fill(Rect::new(x - 5, y - 1, 11, 2), TEXT);
        canvas.fill(Rect::new(x - 1, y - 6, 2, 12), TEXT);
        if self.has_linux {
            let area = self.button(1);
            canvas.rounded(area, 7, PANEL_ALT, 255);
            let icon = Rect::new(area.x + (area.w - 18) / 2, area.y + 3, 18, 18);
            canvas.scaled_icon(&icons::TUX, icon);
        }
        canvas.fill(Rect::new(0, HEIGHT - 1, self.size.0, 1), BORDER);
        if !self.is_empty() {
            let area = self.place(self.selected);
            let gap = Rect::new(area.x, HEIGHT - 1, area.w, 1);
            canvas.fill(gap, crate::screen::BACKGROUND);
        }
    }
}
