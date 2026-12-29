//! The Performance page: graphs of the last minute, and graphs in windows of their own.

use core::fmt::Write;

use libdelta::delta_abi::gpu::{
    GPU_TELEM_CLOCKS, GPU_TELEM_FAN, GPU_TELEM_TEMP, GPU_TELEM_VRAM, GPU_TEMP_UNKNOWN,
    GpuTelemetryPacket,
};
use libdelta::delta_abi::{KeyCode, ProcessInfo};
use libdelta::{Result, cpu_times, gpu, net, processes, sys_caps, uptime_ms};
use libdelta_ui::client::{self, Event, Window};
use libdelta_ui::i18n::tr;
use libdelta_ui::theme::{CYAN, OK_GREEN};
use libdelta_ui::{
    ACCENT, ACCENT_AMBER, Align, BG, BORDER, Canvas, MUTED, PANEL, PANEL_ALT, Rect, TEXT, Text,
    font,
};

use crate::{MARGIN, TABS, TICKS};

/// Seconds that a graph shows.
pub const SECONDS: usize = 60;
const MOST: usize = 64;
/// Programs that draw the screen. Without a driver for the graphics chip they do its work.
const DRAWING: [&str; 2] = ["display driver", "desktop"];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Processor,
    Memory,
    Graphics,
    Network,
}

pub const KINDS: [Kind; 4] = [Kind::Processor, Kind::Memory, Kind::Graphics, Kind::Network];

impl Kind {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "graph:cpu" => Some(Self::Processor),
            "graph:memory" => Some(Self::Memory),
            "graph:gpu" => Some(Self::Graphics),
            "graph:net" => Some(Self::Network),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Processor => "graph:cpu",
            Self::Memory => "graph:memory",
            Self::Graphics => "graph:gpu",
            Self::Network => "graph:net",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Processor => tr("Processor", "Procesor"),
            Self::Memory => tr("Memory", "Pamięć"),
            Self::Graphics => "GPU",
            Self::Network => tr("Network", "Sieć"),
        }
    }

    fn color(self) -> u32 {
        match self {
            Self::Processor => ACCENT,
            Self::Memory => CYAN,
            Self::Graphics => OK_GREEN,
            Self::Network => ACCENT_AMBER,
        }
    }

    fn index(self) -> usize {
        KINDS.iter().position(|k| *k == self).unwrap_or(0)
    }

    pub fn step(self, by: i32) -> Self {
        KINDS[(self.index() as i32 + by).rem_euclid(KINDS.len() as i32) as usize]
    }
}

/// The last minute, in tenths of a percent (the network: frames a second), oldest first.
pub struct History {
    values: [[u16; SECONDS]; KINDS.len()],
    len: usize,
    memory_used: u64,
    memory_total: u64,
    cpus: u8,
    /// Busy ticks of each processor at the last look, and when that was.
    cpu_before: ([u64; 8], u64),
    /// Share of each processor, in tenths of a percent.
    cpu_now: [u16; 8],
    uptime_ms: u64,
    programs: usize,
    /// The program that keeps the processors busiest, and its share.
    busiest: (Text<24>, u32),
    /// The program with the most memory, and its KiB.
    largest: (Text<24>, u32),
    /// Memory of all programs together, in KiB.
    programs_kib: u64,
    /// Frames received and sent: totals at the last look, and a second.
    frames: Option<(u32, u32)>,
    rate: (u32, u32),
    address: Option<[u8; 4]>,
    /// External `svc.gpu` adapter name and live telemetry when an external GPU driver is running.
    gpu_name: Text<48>,
    gpu_telem: Option<GpuTelemetryPacket>,
}

impl Default for History {
    fn default() -> Self {
        Self {
            values: [[0; SECONDS]; KINDS.len()],
            len: 0,
            memory_used: 0,
            memory_total: 0,
            cpus: 1,
            cpu_before: ([0; 8], 0),
            cpu_now: [0; 8],
            uptime_ms: 0,
            programs: 0,
            busiest: (Text::default(), 0),
            largest: (Text::default(), 0),
            programs_kib: 0,
            frames: None,
            rate: (0, 0),
            address: None,
            gpu_name: Text::default(),
            gpu_telem: None,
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
        let gpu_busy = match gpu::telemetry() {
            Ok(telem) => {
                if self.gpu_name.is_empty()
                    && let Ok(adapter) = gpu::adapter()
                    && !adapter.name_str().is_empty()
                {
                    self.gpu_name = Text::from(adapter.name_str());
                }
                self.gpu_telem = Some(telem);
                u32::from(telem.gpu_busy_permille)
            }
            Err(_) => {
                self.gpu_telem = None;
                self.gpu_name = Text::default();
                drawing
            }
        };
        let caps = sys_caps().ok();
        let (total, free) = caps.map_or((0, 0), |c| (c.ram_total_bytes, c.ram_free_bytes));
        self.memory_total = total;
        self.memory_used = total.saturating_sub(free);
        self.cpus = caps.map_or(1, |c| c.cpu_count.max(1));
        self.uptime_ms = caps.map_or(0, |c| c.uptime_ms);
        let memory = (self.memory_used * 1000).checked_div(total).unwrap_or(0);
        self.look_at_processors();
        self.look_at_programs(list, busy);
        let network = self.look_at_network();
        let now = [
            processor.min(1000),
            memory.min(1000) as u32,
            gpu_busy.min(1000),
            network.min(u32::from(u16::MAX)),
        ];
        for (values, now) in self.values.iter_mut().zip(now) {
            values.copy_within(1.., 0);
            values[SECONDS - 1] = now as u16;
        }
        self.len = (self.len + 1).min(SECONDS);
    }

    fn look_at_processors(&mut self) {
        let now = uptime_ms();
        let Ok((times, count)) = cpu_times() else {
            return;
        };
        let (before, then) = self.cpu_before;
        // Timer ticks of one processor in that time.
        let ticks = (now - then).max(1) * TICKS / 1000;
        for i in 0..count.min(8) {
            let used = times[i].saturating_sub(before[i]);
            self.cpu_now[i] = match then {
                0 => 0,
                _ => (used * 1000 / ticks.max(1)).min(1000) as u16,
            };
        }
        self.cpu_before = (times, now);
    }

    fn look_at_programs(&mut self, list: &[ProcessInfo], busy: &[u32]) {
        self.programs = list.len();
        self.programs_kib = list.iter().map(|p| u64::from(p.memory_kib)).sum();
        let busiest = list.iter().zip(busy).max_by_key(|(_, busy)| **busy);
        self.busiest = busiest.map_or((Text::default(), 0), |(p, busy)| (p.name().into(), *busy));
        let largest = list.iter().max_by_key(|p| p.memory_kib);
        self.largest = largest.map_or((Text::default(), 0), |p| (p.name().into(), p.memory_kib));
    }

    /// Frames a second, received and sent together.
    fn look_at_network(&mut self) -> u32 {
        let Ok(status) = net::status() else {
            self.address = None;
            return 0;
        };
        self.address = Some(status.address);
        let now = (status.received, status.sent);
        let (received, sent) = self.frames.map_or((0, 0), |(r, s)| {
            (now.0.wrapping_sub(r), now.1.wrapping_sub(s))
        });
        self.frames = Some(now);
        self.rate = (received, sent);
        received + sent
    }

    /// Rows of names and values under the large graph.
    fn facts(&self, kind: Kind) -> [(&'static str, Text<40>); 4] {
        let mut facts: [(&'static str, Text<40>); 4] = Default::default();
        let percent = |tenths: u32| {
            let mut text = Text::<40>::default();
            let _ = write!(text, "{}{}{}%", tenths / 10, tr('.', ','), tenths % 10);
            text
        };
        let mib = |kib: u64| {
            let mut text = Text::<40>::default();
            let _ = write!(text, "{} MiB", kib / 1024);
            text
        };
        let named = |name: &str, value: &str| {
            let mut text = Text::<40>::default();
            let _ = write!(text, "{name}  {value}");
            text
        };
        match kind {
            Kind::Processor => {
                let mut count = Text::<40>::default();
                let _ = write!(count, "{}", self.cpus);
                facts[0] = (tr("Processors", "Procesory"), count);
                let up = crate::duration(self.uptime_ms / 1000);
                facts[1] = (tr("Running for", "Działa od"), Text::from(&*up));
                let mut programs = Text::<40>::default();
                let _ = write!(programs, "{}", self.programs);
                facts[2] = (tr("Programs", "Programy"), programs);
                let (name, busy) = &self.busiest;
                facts[3] = (
                    tr("Busiest", "Najbardziej zajęty"),
                    named(name, &percent(*busy)),
                );
            }
            Kind::Memory => {
                let free = self.memory_total.saturating_sub(self.memory_used);
                facts[0] = (tr("In use", "W użyciu"), mib(self.memory_used >> 10));
                facts[1] = (tr("Free", "Wolna"), mib(free >> 10));
                facts[2] = (tr("Programs", "Programy"), mib(self.programs_kib));
                let (name, kib) = &self.largest;
                let size = mib(u64::from(*kib));
                facts[3] = (tr("Largest", "Największy"), named(name, &size));
            }
            Kind::Graphics => {
                if let Some(telem) = self.gpu_telem {
                    let adapter = if self.gpu_name.is_empty() {
                        Text::from(crate::info::graphics())
                    } else {
                        Text::from(&*self.gpu_name)
                    };
                    facts[0] = (tr("Adapter", "Karta"), adapter);
                    if telem.flags & GPU_TELEM_VRAM != 0 && telem.vram_total_mib > 0 {
                        let mut vram = Text::<40>::default();
                        let _ = write!(
                            vram,
                            "{} / {} MiB",
                            telem.vram_used_mib, telem.vram_total_mib
                        );
                        facts[1] = ("VRAM", vram);
                    } else {
                        facts[1] = (
                            tr("GPU load", "Obciążenie GPU"),
                            percent(u32::from(self.last(kind))),
                        );
                    }
                    if telem.flags & GPU_TELEM_TEMP != 0 && telem.temp_c != GPU_TEMP_UNKNOWN {
                        let mut temp = Text::<40>::default();
                        if telem.flags & GPU_TELEM_FAN != 0 && telem.fan_percent <= 100 {
                            let _ = write!(temp, "{} C  ({}%)", telem.temp_c, telem.fan_percent);
                        } else {
                            let _ = write!(temp, "{} C", telem.temp_c);
                        }
                        facts[2] = (tr("Temperature", "Temperatura"), temp);
                    }
                    if telem.flags & GPU_TELEM_CLOCKS != 0 && telem.core_mhz > 0 {
                        let mut clocks = Text::<40>::default();
                        if telem.mem_mhz > 0 {
                            let _ = write!(clocks, "{} / {} MHz", telem.core_mhz, telem.mem_mhz);
                        } else {
                            let _ = write!(clocks, "{} MHz", telem.core_mhz);
                        }
                        facts[3] = (tr("Clocks", "Taktowanie"), clocks);
                    }
                } else {
                    facts[0] = (
                        tr("Pictures", "Obrazy"),
                        Text::from(crate::info::graphics()),
                    );
                    let share = percent(u32::from(self.last(kind)));
                    facts[1] = (tr("Drawing programs", "Programy rysujące"), share);
                    let (name, busy) = &self.busiest;
                    facts[2] = (
                        tr("Busiest", "Najbardziej zajęty"),
                        named(name, &percent(*busy)),
                    );
                }
            }
            Kind::Network => {
                let address = match self.address {
                    None => Text::from(tr("no card", "brak karty")),
                    Some(ip) => Text::from(&*libdelta_ui::network::address(ip)),
                };
                facts[0] = (tr("Address", "Adres"), address);
                let mut rate = Text::<40>::default();
                let _ = write!(rate, "{} / {}", self.rate.0, self.rate.1);
                facts[1] = (tr("Per second, in/out", "Na sekundę, we/wy"), rate);
                let (received, sent) = self.frames.unwrap_or_default();
                let mut total = Text::<40>::default();
                let _ = write!(total, "{received} / {sent}");
                facts[2] = (tr("Since the start", "Od uruchomienia"), total);
            }
        }
        facts
    }

    /// The value at the top of the graph: the network has no upper limit, so its highest value
    /// fills the graph.
    fn highest(&self, kind: Kind) -> u32 {
        match kind {
            Kind::Network => {
                let values = self.values[kind.index()].iter();
                values.map(|v| u32::from(*v)).max().unwrap_or(0).max(10)
            }
            _ => 1000,
        }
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
            Kind::Network => write!(text, "{value} {}", tr("frames/s", "ramek/s")),
            _ => write!(text, "{}{}{}%", value / 10, tr('.', ','), value % 10),
        };
        text
    }

    fn details(&self, kind: Kind) -> &str {
        match kind {
            Kind::Processor if self.cpus > 1 => {
                tr("All processors together", "Wszystkie procesory razem")
            }
            Kind::Processor => tr("One processor", "Jeden procesor"),
            Kind::Memory => tr("Memory in use", "Używana pamięć"),
            Kind::Graphics if !self.gpu_name.is_empty() => &self.gpu_name,
            Kind::Graphics => crate::info::graphics(),
            Kind::Network => tr(
                "Frames received and sent each second",
                "Ramki odebrane i wysłane w każdej sekundzie",
            ),
        }
    }
}

/// Places on the Performance page.
pub struct Layout {
    list: [Rect; KINDS.len()],
    graph: Rect,
    /// Numbers under the graph.
    facts: Rect,
    pub detach: Rect,
}

/// Height of the numbers under the graph.
const FACTS: i32 = 78;

impl Layout {
    pub fn new((w, h): (i32, i32)) -> Self {
        let top = TABS + 14;
        let list = core::array::from_fn(|i| Rect::new(MARGIN, top + i as i32 * 64, 150, 58));
        let left = MARGIN + 166;
        let detach = Rect::new(w - MARGIN - 130, h - MARGIN - 32, 130, 32);
        let graph_h = (detach.y - top - 46 - 30 - FACTS).max(40);
        let graph = Rect::new(left, top + 46, w - left - MARGIN, graph_h);
        Self {
            list,
            graph,
            facts: Rect::new(left, graph.y + graph.h + 26, graph.w, FACTS - 8),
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
        canvas.text(&font::BOLD, area.x + 58, area.y + 8, kind.title(), TEXT);
        canvas.text_wrapped(
            &font::TEXT,
            Rect::new(area.x + 58, area.y + 28, area.w - 64, area.h - 30),
            &history.describe(kind),
            MUTED,
            Align::Left,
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
    let mut most = Text::<24>::default();
    let _ = match shown {
        Kind::Network => write!(most, "{}/s", history.highest(shown)),
        _ => write!(most, "100%"),
    };
    let top = area.x + area.w - font::TEXT.width(&most);
    canvas.text(&font::TEXT, top, area.y - 18, &most, MUTED);
    let bottom = area.x + area.w - font::TEXT.width("0");
    canvas.text(&font::TEXT, bottom, area.y + area.h + 6, "0", MUTED);
    draw_facts(canvas, layout.facts, history, shown);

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

/// Numbers about `kind`, in two columns, and for the processor a bar for each one.
fn draw_facts(canvas: &mut Canvas, area: Rect, history: &History, kind: Kind) {
    canvas.rounded(area, 8, PANEL, 255);
    let half = area.w / 2;
    let facts = history.facts(kind);
    let shown = facts.iter().filter(|(name, _)| !name.is_empty());
    for (i, (name, value)) in (0..).zip(shown) {
        let x = area.x + 10 + (i % 2) * half;
        let y = area.y + 6 + (i / 2) * 20;
        let end = canvas.text(&font::TEXT, x, y, name, MUTED);
        let room = half - (end - x) - 26;
        let value = font::TEXT.shorten(value, room);
        canvas.text(&font::BOLD, end + 8, y, &value, TEXT);
    }
    if kind != Kind::Processor {
        return;
    }
    // One bar for each processor.
    let count = i32::from(history.cpus.clamp(1, 8));
    let y = area.y + 48;
    let width = (area.w - 20) / count;
    for i in 0..count {
        let x = area.x + 10 + i * width;
        let share = i32::from(history.cpu_now[i as usize]);
        let mut label = Text::<16>::default();
        let _ = write!(label, "{} {}%", i + 1, share / 10);
        let end = canvas.text(&font::TEXT, x, y, &label, MUTED);
        let bar = Rect::new(end + 6, y + 5, (x + width - end - 16).max(8), 8);
        canvas.rounded(bar, 4, PANEL_ALT, 255);
        let filled = bar.w * share / 1000;
        if filled > 0 {
            canvas.rounded(Rect::new(bar.x, bar.y, filled.max(4), 8), 4, ACCENT, 255);
        }
    }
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
    // The network has no upper limit: the highest value fills the graph.
    let top = history.highest(kind) as i32;
    let height = |value: i32| (value * (area.h - 2) / top).clamp(0, area.h - 2);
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
