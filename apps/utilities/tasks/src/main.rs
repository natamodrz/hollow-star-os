#![no_std]
#![no_main]

//! Task manager: the running programs, how busy they keep the processors, how much memory they
//! have, and ending them. The Performance page draws the last minute of the processors, memory and
//! graphics; each graph can also go to a small window of its own that stays above the others. The
//! Information page describes the computer.

mod graphs;
mod info;

use core::cmp::Reverse;
use core::fmt::Write;

use graphs::{History, Kind};
use libdelta::delta_abi::{KeyCode, ProcessInfo, errno};
use libdelta::{end_process, fs, println, processes, sys_caps, uptime_ms};
use libdelta_ui::client::{Event, Window};
use libdelta_ui::i18n::tr;
use libdelta_ui::sound::{self, Sound};
use libdelta_ui::theme::WARN_RED;
use libdelta_ui::{
    ACCENT, ACCENT_AMBER, BG, BORDER, Canvas, MUTED, PANEL, PANEL_ALT, Rect, TEXT, Text, font,
};

const WIDTH: i32 = 660;
const HEIGHT: i32 = 470;
const MARGIN: i32 = 16;
const TOP: i32 = 98;
/// Height of the page tabs.
const TABS: i32 = 40;
const ROW: i32 = 22;
const MOST: usize = 64;
/// Timer ticks per second.
const TICKS: u64 = 100;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Processes,
    Performance,
    Information,
}

const PAGES: [Page; 3] = [Page::Processes, Page::Performance, Page::Information];

impl Page {
    fn step(self, by: usize) -> Self {
        let place = PAGES.iter().position(|page| *page == self).unwrap_or(0);
        PAGES[(place + by) % PAGES.len()]
    }
}

/// What the list is sorted by: one of its columns.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Column {
    Name,
    Pid,
    Processor,
    Memory,
    Time,
    Account,
}

const COLUMNS: [Column; 6] = [
    Column::Name,
    Column::Pid,
    Column::Processor,
    Column::Memory,
    Column::Time,
    Column::Account,
];

impl Column {
    fn title(self) -> &'static str {
        match self {
            Self::Name => tr("Name", "Nazwa"),
            Self::Pid => "PID",
            Self::Processor => tr("Processor", "Procesor"),
            Self::Memory => tr("Memory", "Pamięć"),
            Self::Time => tr("Time", "Czas"),
            Self::Account => tr("Account", "Konto"),
        }
    }

    /// Where it begins in a window of this width.
    fn x(self, width: i32) -> i32 {
        match self {
            Self::Name => MARGIN + 8,
            Self::Pid => width - 450,
            Self::Processor => width - 400,
            Self::Memory => width - 280,
            Self::Time => width - 195,
            Self::Account => width - 115,
        }
    }
}

/// One program in the list.
#[derive(Clone, Copy, Default)]
struct Row {
    info: ProcessInfo,
    /// Share of one second of all processors, in tenths of a percent.
    busy: u32,
}

struct Tasks {
    page: Page,
    /// The graph shown large on the Performance page.
    shown: Kind,
    history: History,
    list: [Row; MOST],
    count: usize,
    sorted: Column,
    /// The first row that is seen.
    first: usize,
    /// Ticks of each pid at the last look, and when that was.
    before: [(u32, u64); MOST],
    before_ms: u64,
    cpus: u64,
    /// The account that uses the computer, with its user number.
    account: (u32, Text<16>),
    selected: Option<u32>,
    /// Why the last ending failed.
    refused: bool,
    size: (i32, i32),
}

/// Seconds as hours, minutes and seconds.
pub fn duration(seconds: u64) -> Text<16> {
    let mut text = Text::default();
    let (hours, minutes, rest) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    let _ = match hours {
        0 => write!(text, "{minutes}:{rest:02}"),
        _ => write!(text, "{hours}:{minutes:02}:{rest:02}"),
    };
    text
}

impl Tasks {
    fn look(&mut self) {
        let mut list = [ProcessInfo::default(); MOST];
        let count = processes(&mut list).unwrap_or(0);
        let now = uptime_ms();
        let elapsed = (now - self.before_ms).max(1) * TICKS / 1000 * self.cpus;
        let mut busy = [0; MOST];
        for (busy, process) in busy.iter_mut().zip(&list[..count]) {
            let old = self.before.iter().find(|b| b.0 == process.pid);
            let used = old.map_or(0, |old| process.ticks.saturating_sub(old.1));
            *busy = (used * 1000 / elapsed.max(1)).min(1000) as u32;
        }
        for (place, process) in self.before.iter_mut().zip(&list[..count]) {
            *place = (process.pid, process.ticks);
        }
        self.before_ms = now;
        self.history.add(&list[..count], &busy[..count]);
        for (row, (info, busy)) in self.list.iter_mut().zip(list.into_iter().zip(busy)) {
            *row = Row { info, busy };
        }
        self.count = count;
        self.sort();
        if self.chosen().is_none() {
            self.selected = None;
        }
        if let Some(session) = fs::session() {
            self.account = (session.user, Text::from(session.name()));
        }
    }

    fn rows(&self) -> &[Row] {
        &self.list[..self.count]
    }

    /// The largest numbers come first.
    fn sort(&mut self) {
        let rows = &mut self.list[..self.count];
        rows.sort_unstable_by_key(|row| row.info.pid);
        // Small sorts that keep the order of equal rows, so that nothing jumps.
        let less = |a: &Row, b: &Row| match self.sorted {
            Column::Name => a.info.name() > b.info.name(),
            Column::Pid => false,
            Column::Processor => Reverse(a.busy) > Reverse(b.busy),
            Column::Memory => a.info.memory_kib < b.info.memory_kib,
            Column::Time => a.info.ticks < b.info.ticks,
            Column::Account => (a.info.system, b.info.user) > (b.info.system, a.info.user),
        };
        for end in (1..rows.len()).rev() {
            for i in 0..end {
                if less(&rows[i], &rows[i + 1]) {
                    rows.swap(i, i + 1);
                }
            }
        }
    }

    fn select(&mut self, index: usize) {
        let chosen = self.rows().get(index);
        self.selected = chosen.map(|row| row.info.pid).or(self.selected);
        self.refused = false;
        // The chosen row stays in sight.
        let index = index.min(self.count.saturating_sub(1));
        self.first = self
            .first
            .clamp((index + 1).saturating_sub(self.seen()), index);
    }

    fn chosen(&self) -> Option<&ProcessInfo> {
        let pid = self.selected?;
        let mut rows = self.rows().iter().map(|row| &row.info);
        rows.find(|info| info.pid == pid)
    }

    fn end(&mut self) {
        let Some(process) = self.chosen() else { return };
        self.refused = match end_process(process.pid as usize) {
            Ok(_) => false,
            Err(code) => {
                println!("Ending {} failed: error {code}", process.name());
                sound::play(Sound::Exclamation);
                code == errno::EPERM
            }
        };
    }

    /// How many rows fit into the window.
    fn seen(&self) -> usize {
        ((self.size.1 - TOP - 70) / ROW).max(1) as usize
    }

    fn scroll(&mut self, by: i32) {
        let most = self.count.saturating_sub(self.seen());
        self.first = self.first.saturating_add_signed(by as isize).min(most);
    }

    /// Whose program it is.
    fn owner(&self, info: &ProcessInfo) -> &str {
        match u32::from(info.user) {
            _ if info.system != 0 => "System",
            0 => "-",
            user if user == self.account.0 => &self.account.1,
            _ => tr("another", "inne"),
        }
    }

    fn end_button(&self) -> Rect {
        Rect::new(
            self.size.0 - MARGIN - 150,
            self.size.1 - MARGIN - 34,
            150,
            34,
        )
    }
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    // Started for one graph, from the Detach button.
    if let Ok(argument) = Window::argument()
        && let Some(kind) = Kind::from_name(&argument)
    {
        return usize::from(graphs::detached(kind).is_err());
    }
    let title = tr("Tasks", "Zadania");
    let mut window = match Window::growable(title, WIDTH as usize, HEIGHT as usize) {
        Ok(window) => window,
        Err(code) => {
            println!("No window: error {code}");
            return 1;
        }
    };
    let mut tasks = Tasks {
        page: Page::Processes,
        shown: Kind::Processor,
        history: History::default(),
        list: [Row::default(); MOST],
        count: 0,
        sorted: Column::Processor,
        first: 0,
        before: [(0, 0); MOST],
        before_ms: uptime_ms(),
        cpus: sys_caps().map_or(1, |caps| u64::from(caps.cpu_count.max(1))),
        account: (0, Text::default()),
        selected: None,
        refused: false,
        size: (WIDTH, HEIGHT),
    };
    tasks.look();
    let mut last = uptime_ms();
    loop {
        if uptime_ms() - last >= 1000 {
            tasks.look();
            last = uptime_ms();
        }
        draw(&mut window.canvas(), &tasks);
        window.present();
        let mut rows = tasks.rows().iter();
        let place = rows.position(|row| Some(row.info.pid) == tasks.selected);
        let event = window.event(1000);
        // Switching pages.
        match event {
            Some(Event::Key(KeyCode::Right | KeyCode::Tab, _)) => {
                tasks.page = tasks.page.step(1);
                continue;
            }
            Some(Event::Key(KeyCode::Left, _)) => {
                tasks.page = tasks.page.step(PAGES.len() - 1);
                continue;
            }
            Some(Event::Click { x, y, .. }) if y < TABS => {
                if let Some(page) = tab_at(x) {
                    tasks.page = page;
                }
                continue;
            }
            _ => {}
        }
        if tasks.page == Page::Performance {
            match event {
                Some(Event::Key(KeyCode::Esc, _)) => return 0,
                Some(Event::Key(KeyCode::Up, _)) => tasks.shown = tasks.shown.step(-1),
                Some(Event::Key(KeyCode::Down, _)) => tasks.shown = tasks.shown.step(1),
                Some(Event::Key(KeyCode::Enter, _)) => graphs::detach(tasks.shown),
                Some(Event::Click { x, y, .. }) => {
                    let layout = graphs::Layout::new(tasks.size);
                    if layout.detach.contains(x, y) {
                        graphs::detach(tasks.shown);
                    } else if let Some(kind) = layout.picked(x, y) {
                        tasks.shown = kind;
                    }
                }
                Some(Event::Resize { width, height }) => tasks.size = (width, height),
                _ => {}
            }
            continue;
        }
        if tasks.page == Page::Information {
            match event {
                Some(Event::Key(KeyCode::Esc, _)) => return 0,
                Some(Event::Resize { width, height }) => tasks.size = (width, height),
                _ => {}
            }
            continue;
        }
        match event {
            Some(Event::Key(KeyCode::Esc, _)) => return 0,
            Some(Event::Scroll(steps)) => tasks.scroll(-3 * i32::from(steps)),
            Some(Event::Key(KeyCode::Down, _)) => tasks.select(place.map_or(0, |p| p + 1)),
            Some(Event::Key(KeyCode::Up, _)) => {
                tasks.select(place.map_or(0, |p| p.saturating_sub(1)))
            }
            Some(Event::Key(KeyCode::Enter, _)) => tasks.end(),
            Some(Event::Click { x, y, .. }) => {
                if tasks.end_button().contains(x, y) {
                    tasks.end();
                } else if y >= TOP && y < TOP + tasks.seen() as i32 * ROW {
                    tasks.select(tasks.first + ((y - TOP) / ROW) as usize);
                } else if (TOP - 30..TOP).contains(&y) {
                    let mut columns = COLUMNS.into_iter().rev();
                    let picked = columns.find(|column| x >= column.x(tasks.size.0) - 4);
                    tasks.sorted = picked.unwrap_or(Column::Name);
                    tasks.sort();
                    tasks.first = 0;
                }
            }
            Some(Event::Resize { width, height }) => {
                tasks.size = (width, height);
                tasks.scroll(0);
            }
            _ => {}
        }
    }
}

fn tab_area(i: i32) -> Rect {
    Rect::new(MARGIN + i * 130, 8, 122, 28)
}

fn tab_at(x: i32) -> Option<Page> {
    PAGES
        .into_iter()
        .enumerate()
        .find(|(i, _)| tab_area(*i as i32).contains(x, 20))
        .map(|(_, page)| page)
}

fn draw(canvas: &mut Canvas, tasks: &Tasks) {
    canvas.fill(canvas.clip(), BG);
    for (i, (page, label)) in [
        (Page::Processes, tr("Processes", "Procesy")),
        (Page::Performance, tr("Performance", "Wydajność")),
        (Page::Information, tr("Information", "Informacje")),
    ]
    .into_iter()
    .enumerate()
    {
        let area = tab_area(i as i32);
        let chosen = tasks.page == page;
        canvas.rounded(area, 8, if chosen { PANEL_ALT } else { BG }, 255);
        if chosen {
            canvas.outline(area, 8, ACCENT);
        }
        let color = if chosen { ACCENT_AMBER } else { MUTED };
        canvas.text_centered(&font::BOLD, area, label, color);
    }
    canvas.fill(
        Rect::new(MARGIN, TABS + 2, tasks.size.0 - 2 * MARGIN, 1),
        BORDER,
    );
    if tasks.page == Page::Performance {
        graphs::draw_page(canvas, &tasks.history, tasks.shown, tasks.size);
        return;
    }
    if tasks.page == Page::Information {
        return info::draw(canvas, tasks);
    }
    let (w, _) = tasks.size;
    let total: u32 = tasks.rows().iter().map(|row| row.busy).sum();
    let mut text: Text<64> = Text::default();
    let _ = write!(
        text,
        "{}: {}    {}: {}{}{}%",
        tr("Programs", "Programy"),
        tasks.count,
        tr("Processors busy", "Zajęcie procesorów"),
        total.min(1000) / 10,
        tr('.', ','),
        total.min(1000) % 10
    );
    canvas.text(&font::BOLD, MARGIN, TABS + 12, &text, ACCENT_AMBER);
    for column in COLUMNS {
        let color = if column == tasks.sorted {
            ACCENT_AMBER
        } else {
            MUTED
        };
        canvas.text(&font::BOLD, column.x(w), TOP - 24, column.title(), color);
    }
    canvas.fill(Rect::new(MARGIN, TOP - 4, w - 2 * MARGIN, 1), BORDER);
    let seen = tasks.rows().iter().skip(tasks.first).take(tasks.seen());
    for (i, row) in (0..).zip(seen) {
        let process = &row.info;
        let y = TOP + i * ROW;
        let area = Rect::new(MARGIN, y, w - 2 * MARGIN, ROW - 2);
        let chosen = tasks.selected == Some(process.pid);
        if chosen {
            canvas.rounded(area, 6, PANEL_ALT, 255);
            canvas.outline(area, 6, ACCENT);
        }
        let color = if chosen { ACCENT_AMBER } else { TEXT };
        let mut write = |column: Column, shift: i32, text: &str, color: u32| {
            canvas.text(&font::TEXT, column.x(w) + shift, y + 3, text, color);
        };
        let room = Column::Pid.x(w) - Column::Name.x(w) - 8;
        let name = font::TEXT.shorten(process.name(), room);
        write(Column::Name, 0, &name, color);
        let mut number: Text<16> = Text::default();
        let _ = write!(number, "{}", process.pid);
        write(Column::Pid, 0, &number, MUTED);
        let mut share: Text<16> = Text::default();
        let _ = write!(share, "{}{}{}%", row.busy / 10, tr('.', ','), row.busy % 10);
        write(Column::Processor, 58, &share, MUTED);
        let mut memory: Text<16> = Text::default();
        let tenths = process.memory_kib * 10 / 1024;
        let _ = write!(memory, "{}{}{} MiB", tenths / 10, tr('.', ','), tenths % 10);
        write(Column::Memory, 0, &memory, MUTED);
        write(Column::Time, 0, &duration(process.ticks / TICKS), MUTED);
        write(Column::Account, 0, tasks.owner(process), MUTED);
        let bar = Rect::new(Column::Processor.x(w), y + 6, 50, 8);
        canvas.rounded(bar, 4, PANEL, 255);
        let filled = (50 * row.busy as i32 / 1000).max(i32::from(row.busy > 0) * 4);
        if filled > 0 {
            canvas.rounded(Rect::new(bar.x, bar.y, filled, 8), 4, ACCENT, 255);
        }
    }
    // Where the rows are that do not fit.
    if tasks.count > tasks.seen() {
        let way = tasks.seen() as i32 * ROW;
        let count = tasks.count as i32;
        let mark = Rect::new(
            w - MARGIN + 4,
            TOP + way * tasks.first as i32 / count,
            5,
            way * tasks.seen() as i32 / count,
        );
        canvas.rounded(mark, 2, BORDER, 255);
    }
    let button = tasks.end_button();
    let can_end = tasks.chosen().is_some_and(|p| p.system == 0);
    canvas.rounded(button, 8, if can_end { WARN_RED } else { PANEL_ALT }, 255);
    canvas.text_centered(
        &font::BOLD,
        button,
        tr("End program", "Zakończ program"),
        if can_end { BG } else { MUTED },
    );
    let hint = if tasks.refused {
        tr(
            "Parts of the system cannot be ended.",
            "Części systemu nie można zakończyć.",
        )
    } else {
        tr(
            "[Up, Down] Choose   [Enter] End",
            "[Góra, Dół] Wybór   [Enter] Zakończ",
        )
    };
    canvas.text(&font::TEXT, MARGIN, button.y + 10, hint, MUTED);
}
