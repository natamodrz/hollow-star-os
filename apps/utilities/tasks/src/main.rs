#![no_std]
#![no_main]

//! Task manager: the running programs, how busy they keep the processors, and ending them. The
//! Performance page draws the last minute of the processors, memory and graphics; each graph can
//! also go to a small window of its own that stays above the others.

mod graphs;

use core::fmt::Write;

use graphs::{History, Kind};
use libdelta::delta_abi::{KeyCode, ProcessInfo, errno};
use libdelta::{end_process, println, processes, sys_caps, uptime_ms};
use libdelta_ui::client::{Event, Window};
use libdelta_ui::i18n::tr;
use libdelta_ui::sound::{self, Sound};
use libdelta_ui::theme::WARN_RED;
use libdelta_ui::{
    ACCENT, ACCENT_AMBER, BG, BORDER, Canvas, MUTED, PANEL, PANEL_ALT, Rect, TEXT, Text, font,
};

const WIDTH: i32 = 520;
const HEIGHT: i32 = 420;
const MARGIN: i32 = 16;
const TOP: i32 = 98;
/// Height of the page tabs.
const TABS: i32 = 40;
const ROW: i32 = 22;
const MOST: usize = 32;
/// Timer ticks per second.
const TICKS: u64 = 100;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Processes,
    Performance,
}

struct Tasks {
    page: Page,
    /// The graph shown large on the Performance page.
    shown: Kind,
    history: History,
    list: [ProcessInfo; MOST],
    count: usize,
    /// Share of one second of all processors, in tenths of a percent, by place in `list`.
    busy: [u32; MOST],
    /// Ticks of each pid at the last look, and when that was.
    before: [(u32, u64); MOST],
    before_ms: u64,
    cpus: u64,
    selected: Option<u32>,
    /// Why the last ending failed.
    refused: bool,
    size: (i32, i32),
}

impl Tasks {
    fn look(&mut self) {
        let mut list = [ProcessInfo::default(); MOST];
        let count = processes(&mut list).unwrap_or(0);
        list[..count].sort_unstable_by_key(|p| p.pid);
        let now = uptime_ms();
        let elapsed = (now - self.before_ms).max(1) * TICKS / 1000 * self.cpus;
        for (i, process) in list[..count].iter().enumerate() {
            let old = self.before.iter().find(|b| b.0 == process.pid);
            let used = old.map_or(0, |old| process.ticks.saturating_sub(old.1));
            self.busy[i] = (used * 1000 / elapsed.max(1)).min(1000) as u32;
        }
        for (place, process) in self.before.iter_mut().zip(&list[..count]) {
            *place = (process.pid, process.ticks);
        }
        self.before_ms = now;
        (self.list, self.count) = (list, count);
        self.history.add(&self.list[..count], &self.busy[..count]);
        if self
            .selected
            .is_some_and(|pid| !self.list[..count].iter().any(|p| p.pid == pid))
        {
            self.selected = None;
        }
    }

    fn select(&mut self, index: usize) {
        let chosen = self.list[..self.count].get(index);
        self.selected = chosen.map(|p| p.pid).or(self.selected);
        self.refused = false;
    }

    fn chosen(&self) -> Option<&ProcessInfo> {
        let pid = self.selected?;
        self.list[..self.count].iter().find(|p| p.pid == pid)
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

    fn rows(&self) -> usize {
        ((self.size.1 - TOP - 70) / ROW).max(1) as usize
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
        list: [ProcessInfo::default(); MOST],
        count: 0,
        busy: [0; MOST],
        before: [(0, 0); MOST],
        before_ms: uptime_ms(),
        cpus: sys_caps().map_or(1, |caps| u64::from(caps.cpu_count.max(1))),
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
        let place = tasks.list[..tasks.count]
            .iter()
            .position(|p| Some(p.pid) == tasks.selected);
        let event = window.event(1000);
        // Switching pages.
        match event {
            Some(Event::Key(KeyCode::Left | KeyCode::Right, _)) => {
                tasks.page = match tasks.page {
                    Page::Processes => Page::Performance,
                    Page::Performance => Page::Processes,
                };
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
        match event {
            Some(Event::Key(KeyCode::Esc, _)) => return 0,
            Some(Event::Key(KeyCode::Down, _)) => tasks.select(place.map_or(0, |p| p + 1)),
            Some(Event::Key(KeyCode::Up, _)) => {
                tasks.select(place.map_or(0, |p| p.saturating_sub(1)))
            }
            Some(Event::Key(KeyCode::Enter, _)) => tasks.end(),
            Some(Event::Click { x, y, .. }) => {
                if tasks.end_button().contains(x, y) {
                    tasks.end();
                } else if y >= TOP && y < TOP + tasks.rows() as i32 * ROW {
                    tasks.select(((y - TOP) / ROW) as usize);
                }
            }
            Some(Event::Resize { width, height }) => {
                tasks.size = (width, height);
            }
            _ => {}
        }
    }
}

fn tab_area(i: i32) -> Rect {
    Rect::new(MARGIN + i * 130, 8, 122, 28)
}

fn tab_at(x: i32) -> Option<Page> {
    [Page::Processes, Page::Performance]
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
    let (w, _) = tasks.size;
    let total: u32 = tasks.busy[..tasks.count].iter().sum();
    let mut text: Text<64> = Text::default();
    let _ = write!(
        text,
        "{}: {}    {}: {}.{}%",
        tr("Programs", "Programy"),
        tasks.count,
        tr("Processors busy", "Zajęcie procesorów"),
        total.min(1000) / 10,
        total.min(1000) % 10
    );
    canvas.text(&font::BOLD, MARGIN, TABS + 12, &text, ACCENT_AMBER);
    let columns = [MARGIN + 8, w - 230, w - 150, w - 80];
    for (x, label) in columns.iter().zip([
        tr("Name", "Nazwa"),
        "PID",
        tr("Processor", "Procesor"),
        tr("Kind", "Rodzaj"),
    ]) {
        canvas.text(&font::BOLD, *x, TOP - 24, label, MUTED);
    }
    canvas.fill(Rect::new(MARGIN, TOP - 4, w - 2 * MARGIN, 1), BORDER);
    for (i, process) in tasks.list[..tasks.count]
        .iter()
        .enumerate()
        .take(tasks.rows())
    {
        let y = TOP + i as i32 * ROW;
        let row = Rect::new(MARGIN, y, w - 2 * MARGIN, ROW - 2);
        let chosen = tasks.selected == Some(process.pid);
        if chosen {
            canvas.rounded(row, 6, PANEL_ALT, 255);
            canvas.outline(row, 6, ACCENT);
        }
        let color = if chosen { ACCENT_AMBER } else { TEXT };
        canvas.text(&font::TEXT, columns[0], y + 3, process.name(), color);
        let mut number: Text<16> = Text::default();
        let _ = write!(number, "{}", process.pid);
        canvas.text(&font::TEXT, columns[1], y + 3, &number, MUTED);
        let busy = tasks.busy[i];
        let bar = Rect::new(columns[2], y + 6, 50, 8);
        canvas.rounded(bar, 4, PANEL, 255);
        let filled = (50 * busy as i32 / 1000).max(i32::from(busy > 0) * 4);
        if filled > 0 {
            canvas.rounded(Rect::new(bar.x, bar.y, filled, 8), 4, ACCENT, 255);
        }
        let kind = if process.system != 0 {
            tr("System", "System")
        } else {
            tr("Program", "Program")
        };
        canvas.text(&font::TEXT, columns[3], y + 3, kind, MUTED);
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
            "[Up, Down] Choose   [Enter] End   [Right] Performance",
            "[Góra, Dół] Wybór   [Enter] Zakończ   [Prawo] Wydajność",
        )
    };
    canvas.text(&font::TEXT, MARGIN, button.y + 10, hint, MUTED);
}
