//! The Performance page: graphs of the last minute, and graphs in windows of their own.

use core::fmt::Write;

use libdelta::delta_abi::{KeyCode, ProcessInfo};
use libdelta::{Result, processes, sys_caps, uptime_ms};
use libdelta_ui::client::{self, Event, Window};
use libdelta_ui::i18n::tr;
use libdelta_ui::theme::{CYAN, OK_GREEN};
use libdelta_ui::{ACCENT, BG, BORDER, Canvas, MUTED, PANEL, PANEL_ALT, Rect, TEXT, Text, font};

use crate::{MARGIN, TABS, TICKS};

/// Seconds that a graph shows.
pub const SECONDS: usize = 60;
const MOST: usize = 32;
/// Programs that draw the screen. Without a driver for the graphics chip they do its work.
const DRAWING: [&str; 2] = ["display driver", "desktop"];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Processor,
    Memory,
    Graphics,
}

pub const KINDS: [Kind; 3] = [Kind::Processor, Kind::Memory, Kind::Graphics];

impl Kind {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "graph:cpu" => Some(Self::Processor),
            "graph:memory" => Some(Self::Memory),
            "graph:gpu" => Some(Self::Graphics),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Processor => "graph:cpu",
            Self::Memory => "graph:memory",
            Self::Graphics => "graph:gpu",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Processor => tr("Processor", "Procesor"),
            Self::Memory => tr("Memory", "Pamięć"),
            Self::Graphics => "GPU",
        }
    }

    fn color(self) -> u32 {
        match self {
            Self::Processor => ACCENT,
            Self::Memory => CYAN,
            Self::Graphics => OK_GREEN,
        }
    }

    fn index(self) -> usize {
        KINDS.iter().position(|k| *k == self).unwrap_or(0)
    }

    pub fn step(self, by: i32) -> Self {
        KINDS[(self.index() as i32 + by).rem_euclid(KINDS.len() as i32) as usize]
    }
}

/// The last minute, in tenths of a percent, oldest first.
pub struct History {
    values: [[u16; SECONDS]; 3],
    len: usize,
    memory_used: u64,
    memory_total: u64,
    cpus: u8,
}

impl Default for History {
    fn default() -> Self {
        Self {
            values: [[0; SECONDS]; 3],
            len: 0,
            memory_used: 0,
            memory_total: 0,
            cpus: 1,
        }
    }
}

impl History {
    /// Adds one second: `busy` is the share of each process in `list`, in tenths of a percent.
    pub fn add(&mut self, list: &[ProcessInfo], busy: &[u32]) {
        let processor: u32 = busy.iter().sum();
        let drawing: u32 = (list.iter().zip(busy))
            .filter(|(p, _)| DRAWING.contains(&p.name()))
            .map(|(_, busy)| busy)
            .sum();
        let caps = sys_caps().ok();
        let (total, free) = caps.map_or((0, 0), |c| (c.ram_total_bytes, c.ram_free_bytes));
        self.memory_total = total;
        self.memory_used = total.saturating_sub(free);
        self.cpus = caps.map_or(1, |c| c.cpu_count.max(1));
        let memory = (self.memory_used * 1000).checked_div(total).unwrap_or(0);
        let now = [
            processor.min(1000),
            memory.min(1000) as u32,
            drawing.min(1000),
        ];
        for (values, now) in self.values.iter_mut().zip(now) {
            values.copy_within(1.., 0);
            values[SECONDS - 1] = now as u16;
        }
        self.len = (self.len + 1).min(SECONDS);
    }

    fn last(&self, kind: Kind) -> u16 {
        self.values[kind.index()][SECONDS - 1]
    }

    /// The value as text, like "12.5%" or "310 of 1013 MiB".
    fn describe(&self, kind: Kind) -> Text<64> {
        let mut text = Text::default();
        let value = self.last(kind);
        let _ = match kind {
            Kind::Memory => write!(
                text,
                "{} {} {} MiB",
                self.memory_used >> 20,
                tr("of", "z"),
                self.memory_total >> 20
            ),
            _ => write!(text, "{}{}{}%", value / 10, tr('.', ','), value % 10),
        };
        text
    }

    fn details(&self, kind: Kind) -> &'static str {
        match kind {
            Kind::Processor if self.cpus > 1 => {
                tr("All processors together", "Wszystkie procesory razem")
            }
            Kind::Processor => tr("One processor", "Jeden procesor"),
            Kind::Memory => tr("Memory in use", "Używana pamięć"),
            Kind::Graphics => tr(
                "Drawing the screen (done by the processor)",
                "Rysowanie ekranu (wykonuje procesor)",
            ),
        }
    }
}

/// Places on the Performance page.
pub struct Layout {
    list: [Rect; 3],
    graph: Rect,
    pub detach: Rect,
}

impl Layout {
    pub fn new((w, h): (i32, i32)) -> Self {
        let top = TABS + 14;
        let list = core::array::from_fn(|i| Rect::new(MARGIN, top + i as i32 * 66, 150, 58));
        let left = MARGIN + 166;
        let detach = Rect::new(w - MARGIN - 130, h - MARGIN - 32, 130, 32);
        Self {
            list,
            graph: Rect::new(left, top + 46, w - left - MARGIN, detach.y - top - 46 - 40),
            detach,
        }
    }

    pub fn picked(&self, x: i32, y: i32) -> Option<Kind> {
        let place = self.list.iter().position(|area| area.contains(x, y))?;
        Some(KINDS[place])
    }
}

pub fn draw_page(canvas: &mut Canvas, history: &History, shown: Kind, size: (i32, i32)) {
    let layout = Layout::new(size);
    for (kind, area) in KINDS.into_iter().zip(layout.list) {
        let chosen = kind == shown;
        canvas.rounded(area, 8, if chosen { PANEL_ALT } else { PANEL }, 255);
        if chosen {
            canvas.outline(area, 8, kind.color());
        }
        let small = Rect::new(area.x + 8, area.y + 8, 42, area.h - 16);
        graph(canvas, small, history, kind, false);
        canvas.text(&font::BOLD, area.x + 58, area.y + 10, kind.title(), TEXT);
        canvas.text(
            &font::TEXT,
            area.x + 58,
            area.y + 32,
            &history.describe(kind),
            MUTED,
        );
    }
    let area = layout.graph;
    canvas.text(&font::TITLE, area.x, area.y - 44, shown.title(), TEXT);
    let value = history.describe(shown);
    let right = area.x + area.w - font::BOLD.width(&value);
    canvas.text(&font::BOLD, right, area.y - 34, &value, shown.color());
    canvas.text(
        &font::TEXT,
        area.x,
        area.y - 18,
        history.details(shown),
        MUTED,
    );
    graph(canvas, area, history, shown, true);
    let mut scale: Text<32> = Text::default();
    let _ = write!(scale, "{SECONDS} {}", tr("seconds", "sekund"));
    canvas.text(&font::TEXT, area.x, area.y + area.h + 6, &scale, MUTED);
    let top = area.x + area.w - font::TEXT.width("100%");
    canvas.text(&font::TEXT, top, area.y - 18, "100%", MUTED);
    let bottom = area.x + area.w - font::TEXT.width("0");
    canvas.text(&font::TEXT, bottom, area.y + area.h + 6, "0", MUTED);

    let button = layout.detach;
    canvas.rounded(button, 8, PANEL_ALT, 255);
    canvas.outline(button, 8, BORDER);
    canvas.text_centered(
        &font::BOLD,
        button,
        tr("Detach graph", "Wypnij wykres"),
        TEXT,
    );
    canvas.text(
        &font::TEXT,
        MARGIN,
        button.y + 9,
        tr(
            "[Up, Down] Choose   [Enter] Detach",
            "[Góra, Dół] Wybór   [Enter] Wypnij",
        ),
        MUTED,
    );
}

/// The last minute of `kind` in `area`, newest on the right.
fn graph(canvas: &mut Canvas, area: Rect, history: &History, kind: Kind, grid: bool) {
    canvas.fill(area, BG);
    if grid {
        for i in 1..4 {
            canvas.fill(
                Rect::new(area.x, area.y + area.h * i / 4, area.w, 1),
                PANEL_ALT,
            );
        }
        for i in 1..6 {
            canvas.fill(
                Rect::new(area.x + area.w * i / 6, area.y, 1, area.h),
                PANEL_ALT,
            );
        }
    }
    let values = &history.values[kind.index()];
    let color = kind.color();
    let height = |value: i32| (value * (area.h - 2) / 1000).clamp(0, area.h - 2);
    // Each column between two seconds, so the line has no steps.
    let first = SECONDS - history.len.max(1);
    for x in 0..area.w {
        let place = x * (SECONDS as i32 - 1) * 16 / (area.w - 1).max(1);
        let (i, part) = ((place / 16) as usize, place % 16);
        if i < first {
            continue;
        }
        let next = values[(i + 1).min(SECONDS - 1)] as i32;
        let value = (values[i] as i32 * (16 - part) + next * part) / 16;
        let top = area.y + area.h - 1 - height(value);
        let below = Rect::new(area.x + x, top, 1, area.y + area.h - top);
        canvas.rounded(below, 0, color, 60);
        canvas.fill(Rect::new(area.x + x, top, 1, 2), color);
    }
    canvas.outline(area, 0, BORDER);
}

/// Opens the graph of `kind` in a window of its own.
pub fn detach(kind: Kind) {
    let mut text: Text<64> = Text::default();
    let _ = write!(text, "Tasks:{}", kind.name());
    let _ = client::open_path(0, &text);
}

/// The window of one graph, which stays above the others.
pub fn detached(kind: Kind) -> Result<()> {
    let mut window = Window::on_top(kind.title(), 300, 150)?;
    let mut history = History::default();
    let cpus = sys_caps().map_or(1, |c| u64::from(c.cpu_count.max(1)));
    let mut before = [(0u32, 0u64); MOST];
    let mut before_ms = uptime_ms();
    let mut last = 0;
    loop {
        if uptime_ms() - last >= 1000 {
            last = uptime_ms();
            let mut list = [ProcessInfo::default(); MOST];
            let count = processes(&mut list).unwrap_or(0);
            let elapsed = (last - before_ms).max(1) * TICKS / 1000 * cpus;
            let mut busy = [0u32; MOST];
            for (share, process) in busy.iter_mut().zip(&list[..count]) {
                let old = before.iter().find(|b| b.0 == process.pid);
                let used = old.map_or(0, |old| process.ticks.saturating_sub(old.1));
                *share = (used * 1000 / elapsed.max(1)).min(1000) as u32;
            }
            for (place, process) in before.iter_mut().zip(&list[..count]) {
                *place = (process.pid, process.ticks);
            }
            before_ms = last;
            history.add(&list[..count], &busy[..count]);

            let mut canvas = window.canvas();
            let (w, h) = (canvas.width(), canvas.height());
            canvas.fill(canvas.clip(), BG);
            canvas.text(&font::BOLD, 10, 8, &history.describe(kind), kind.color());
            graph(
                &mut canvas,
                Rect::new(10, 32, w - 20, h - 42),
                &history,
                kind,
                true,
            );
            window.present();
        }
        if let Some(Event::Key(KeyCode::Esc, _)) = window.event(250) {
            return Ok(());
        }
    }
}
