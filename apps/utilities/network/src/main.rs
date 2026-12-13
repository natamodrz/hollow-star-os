#![no_std]
#![no_main]

//! Network tools: the state of the card, ping, names from the DNS server, whether a port answers,
//! and the speed of a download. Everybody may use them; only administrators change the settings
//! of the network, in Settings.

use core::fmt::Write;

use libdelta::delta_abi::{KeyCode, NET_NONBLOCK, NetStatus, errno};
use libdelta::net::{self, Socket};
use libdelta::{println, uptime_ms};
use libdelta_ui::client::{self, Event, Pointer, Window};
use libdelta_ui::field::{self, Field};
use libdelta_ui::i18n::tr;
use libdelta_ui::{
    ACCENT, ACCENT_AMBER, BG, BORDER, Canvas, MUTED, OK_GREEN, PANEL, PANEL_ALT, Rect, TEXT, Text,
    WARN_RED, font, network,
};

const WIDTH: i32 = 640;
const HEIGHT: i32 = 450;
const MARGIN: i32 = 16;
/// Height of the tabs of the tools.
const TABS: i32 = 40;
const LINE: i32 = 20;
/// Lines of results that are kept.
const LINES: usize = 14;
const PINGS: u16 = 4;
/// Longest download of the speed test.
const SPEED_MS: u64 = 15_000;
/// What `poll.h` calls `POLLOUT`.
const WRITABLE: u16 = 0x004;
const NAME_KEYS: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789.-";
const URL_KEYS: &str =
    "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789.-_~:/?#[]@!$&'()*+,;=%";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tool {
    Status,
    Ping,
    Names,
    Port,
    Speed,
}

const TOOLS: [Tool; 5] = [
    Tool::Status,
    Tool::Ping,
    Tool::Names,
    Tool::Port,
    Tool::Speed,
];

impl Tool {
    fn index(self) -> usize {
        TOOLS.iter().position(|tool| *tool == self).unwrap_or(0)
    }

    fn label(self) -> &'static str {
        match self {
            Self::Status => tr("Status", "Stan"),
            Self::Ping => "Ping",
            Self::Names => tr("Names (DNS)", "Nazwy (DNS)"),
            Self::Port => tr("Port", "Port"),
            Self::Speed => tr("Speed", "Prędkość"),
        }
    }

    /// Names of the fields and what is shown in them while they are empty.
    fn fields(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Status => &[],
            Self::Ping => &[("Computer", "gateway")],
            Self::Names => &[("Name", "example.org")],
            Self::Port => &[("Computer", "example.org"), ("Port", "80")],
            Self::Speed => &[("Address", "http://example.org/")],
        }
    }

    fn button(self) -> &'static str {
        match self {
            Self::Status => tr("Network settings", "Ustawienia sieci"),
            Self::Ping => tr("Send", "Wyślij"),
            Self::Names => tr("Ask", "Zapytaj"),
            Self::Port => tr("Try", "Sprawdź"),
            Self::Speed => tr("Download", "Pobierz"),
        }
    }
}

/// Polish names of the fields.
fn field_name(name: &'static str) -> &'static str {
    match name {
        "Computer" => tr("Computer", "Komputer"),
        "Name" => tr("Name", "Nazwa"),
        "Address" => tr("Address", "Adres"),
        other => other,
    }
}

#[derive(Clone, Copy, Default)]
struct Line {
    text: Text<96>,
    color: u32,
}

/// Work that goes on between pictures.
enum Job {
    Ping {
        socket: Socket,
        address: [u8; 4],
        sent: u16,
        got: u16,
        times: (u64, u64, u64),
    },
    /// Starts in the next turn, after "Asking..." is seen.
    Names,
    Port,
    Speed,
}

struct App {
    tool: Tool,
    fields: [[Field; 2]; TOOLS.len()],
    active: usize,
    lines: [Line; LINES],
    count: usize,
    job: Option<Job>,
    status: Option<NetStatus>,
    size: (i32, i32),
}

impl App {
    fn new() -> Self {
        let keys = |tool: Tool| match tool {
            Tool::Port => [Some(NAME_KEYS), Some("0123456789")],
            Tool::Speed => [Some(URL_KEYS), None],
            Tool::Ping => [Some(NAME_KEYS), None],
            _ => [Some(NAME_KEYS), None],
        };
        Self {
            tool: Tool::Status,
            fields: TOOLS.map(|tool| keys(tool).map(|only| Field::new("", only))),
            active: 0,
            lines: [Line::default(); LINES],
            count: 0,
            job: None,
            status: net::status().ok(),
            size: (WIDTH, HEIGHT),
        }
    }

    fn field(&self, index: usize) -> &str {
        &self.fields[self.tool.index()][index].text
    }

    /// The text of a field, or what it shows while it is empty.
    fn value(&self, index: usize) -> Text<96> {
        let typed = self.field(index);
        if !typed.is_empty() {
            return Text::from(typed);
        }
        match self.tool.fields().get(index) {
            // Without a name, ping asks the gateway, which always is near.
            Some(("Computer", "gateway")) => {
                let gateway = self.status.map_or([0; 4], |status| status.gateway);
                Text::from(&*network::address(gateway))
            }
            Some((_, hint)) => Text::from(*hint),
            None => Text::default(),
        }
    }

    fn say(&mut self, color: u32, text: core::fmt::Arguments) {
        if self.count == LINES {
            self.lines.rotate_left(1);
            self.count -= 1;
        }
        let line = &mut self.lines[self.count];
        line.text = Text::default();
        let _ = line.text.write_fmt(text);
        line.color = color;
        self.count += 1;
    }

    fn clear(&mut self) {
        self.count = 0;
    }

    fn choose(&mut self, tool: Tool) {
        if tool != self.tool {
            self.tool = tool;
            self.active = 0;
            self.job = None;
            self.clear();
        }
    }

    fn button(&self) -> Rect {
        let y = TABS + 18 + self.tool.fields().len() as i32 * (field::HEIGHT + 10);
        let y = if self.tool == Tool::Status {
            self.size.1 - MARGIN - 34
        } else {
            y
        };
        Rect::new(self.size.0 - MARGIN - 150, y, 150, 34)
    }

    fn field_place(&self, index: usize) -> Rect {
        let x = MARGIN + 110;
        let y = TABS + 14 + index as i32 * (field::HEIGHT + 10);
        Rect::new(x, y, self.size.0 - x - MARGIN, field::HEIGHT)
    }

    /// Starts the tool of the page.
    fn start(&mut self) {
        if self.tool == Tool::Status {
            let _ = client::open_path(0, "Settings:Network");
            return;
        }
        self.clear();
        self.status = net::status().ok();
        if self.status.is_none() {
            let text = tr(
                "There is no network card that the system knows.",
                "Nie ma karty sieciowej, którą zna system.",
            );
            self.say(WARN_RED, format_args!("{text}"));
            return;
        }
        let asking = tr("Asking...", "Pytam...");
        self.job = match self.tool {
            Tool::Ping => match self.resolve(0) {
                Some(address) => match Socket::icmp() {
                    Ok(socket) => {
                        let shown = network::address(address);
                        let text = tr("Ping to", "Ping do");
                        self.say(ACCENT_AMBER, format_args!("{text} {}", &*shown));
                        Some(Job::Ping {
                            socket,
                            address,
                            sent: 0,
                            got: 0,
                            times: (u64::MAX, 0, 0),
                        })
                    }
                    Err(code) => {
                        self.failed(code);
                        None
                    }
                },
                None => None,
            },
            Tool::Names => {
                self.say(MUTED, format_args!("{asking}"));
                Some(Job::Names)
            }
            Tool::Port => {
                self.say(MUTED, format_args!("{asking}"));
                Some(Job::Port)
            }
            Tool::Speed => {
                let text = tr("Downloading...", "Pobieram...");
                self.say(MUTED, format_args!("{text}"));
                Some(Job::Speed)
            }
            Tool::Status => None,
        };
    }

    /// The address of the computer in field `index`.
    fn resolve(&mut self, index: usize) -> Option<[u8; 4]> {
        let name = self.value(index);
        match net::resolve(&name) {
            Ok(address) => Some(address),
            Err(code) => {
                let text = tr("Cannot find", "Nie można znaleźć");
                self.say(
                    WARN_RED,
                    format_args!("{text} {}: {}", &*name, problem(code)),
                );
                None
            }
        }
    }

    fn failed(&mut self, code: isize) {
        self.say(WARN_RED, format_args!("{}", problem(code)));
    }

    /// Does one part of the job. The window is drawn between parts.
    fn work(&mut self, window: &mut Window) {
        let Some(job) = self.job.take() else { return };
        match job {
            Job::Ping {
                socket,
                address,
                sent,
                got,
                times,
            } => self.ping(socket, address, sent, got, times),
            Job::Names => {
                let name = self.value(0);
                let start = uptime_ms();
                if let Some(address) = self.resolve(0) {
                    let ms = uptime_ms() - start;
                    let shown = network::address(address);
                    self.say(OK_GREEN, format_args!("{} → {} ({ms} ms)", &*name, &*shown));
                }
            }
            Job::Port => self.port(),
            Job::Speed => self.speed(window),
        }
    }

    fn ping(
        &mut self,
        socket: Socket,
        address: [u8; 4],
        sent: u16,
        mut got: u16,
        (mut best, mut worst, mut total): (u64, u64, u64),
    ) {
        let shown = network::address(address);
        match net::ping(&socket, address, sent + 1, 2000) {
            Ok(ms) => {
                got += 1;
                (best, worst, total) = (best.min(ms), worst.max(ms), total + ms);
                let text = tr("Answer from", "Odpowiedź od");
                self.say(TEXT, format_args!("{text} {}: {ms} ms", &*shown));
            }
            Err(errno::ETIMEDOUT) => {
                let text = tr("No answer in 2 s", "Brak odpowiedzi w 2 s");
                self.say(WARN_RED, format_args!("{text}"));
            }
            Err(code) => {
                self.failed(code);
                return;
            }
        }
        let sent = sent + 1;
        if sent < PINGS {
            self.job = Some(Job::Ping {
                socket,
                address,
                sent,
                got,
                times: (best, worst, total),
            });
            return;
        }
        let lost = (sent - got) * 100 / sent;
        let text = tr("Sent", "Wysłano");
        let back = tr("answers", "odpowiedzi");
        let loss = tr("lost", "strata");
        let color = if got == sent { OK_GREEN } else { WARN_RED };
        self.say(
            color,
            format_args!("{text} {sent}, {back} {got}, {loss} {lost}%"),
        );
        if got > 0 {
            let average = total / u64::from(got);
            let text = tr(
                "Time: least / average / most",
                "Czas: najkrótszy / średni / najdłuższy",
            );
            self.say(
                MUTED,
                format_args!("{text}: {best} / {average} / {worst} ms"),
            );
        }
    }

    fn port(&mut self) {
        let Some(address) = self.resolve(0) else {
            return;
        };
        let port = self.value(1);
        let Some(number) = port.parse::<u16>().ok().filter(|port| *port > 0) else {
            let text = tr(
                "Ports are numbers from 1 to 65535.",
                "Porty to liczby od 1 do 65535.",
            );
            self.say(WARN_RED, format_args!("{text}"));
            return;
        };
        let start = uptime_ms();
        let result = Socket::tcp().and_then(|socket| {
            match net::connect_raw(socket.raw(), address, number, NET_NONBLOCK) {
                Ok(()) | Err(errno::EINPROGRESS) => {}
                Err(code) => return Err(code),
            }
            let mut ready = [0];
            if net::poll(&[(socket.raw(), WRITABLE)], &mut ready, Some(4000))? == 0 {
                return Err(errno::ETIMEDOUT);
            }
            match net::name(socket.raw(), true)?.result {
                0 => Ok(()),
                code => Err(-code as isize),
            }
        });
        let ms = uptime_ms() - start;
        let shown = network::address(address);
        let at = tr("Port", "Port");
        match result {
            Ok(()) => {
                let open = tr("answers", "odpowiada");
                self.say(
                    OK_GREEN,
                    format_args!("{at} {number} ({}) {open}: {ms} ms", &*shown),
                );
            }
            Err(errno::ECONNREFUSED) => {
                let closed = tr("is closed", "jest zamknięty");
                self.say(
                    WARN_RED,
                    format_args!("{at} {number} ({}) {closed}", &*shown),
                );
            }
            Err(code) => self.failed(code),
        }
    }

    fn speed(&mut self, window: &mut Window) {
        let url = self.value(0);
        let start = uptime_ms();
        let (mut bytes, mut shown_at, mut stopped) = (0usize, start, false);
        let result = {
            let app = &*self;
            net::http_get(&url, |_, part| {
                bytes += part.len();
                let now = uptime_ms();
                if now - shown_at >= 250 {
                    shown_at = now;
                    draw(&mut window.canvas(), app, Some((bytes, now - start)));
                    window.present();
                    if matches!(window.event(0), Some(Event::Key(KeyCode::Esc, _))) {
                        stopped = true;
                        return Err(errno::EINTR);
                    }
                }
                if now - start > SPEED_MS {
                    return Err(errno::EINTR);
                }
                Ok(())
            })
        };
        let ms = (uptime_ms() - start).max(1);
        match result {
            Err(errno::EINTR) | Ok(_) if bytes > 0 => {
                let speed = bytes as u64 * 1000 / ms;
                let text = tr("Downloaded", "Pobrano");
                let mut line = Text::<96>::default();
                let _ = write!(line, "{text} {} {} ", &*size(bytes as u64), tr("in", "w"));
                let _ = write!(
                    line,
                    "{}{}{} s: {}/s",
                    ms / 1000,
                    tr('.', ','),
                    ms % 1000 / 100,
                    &*size(speed)
                );
                self.say(OK_GREEN, format_args!("{}", &*line));
                if stopped {
                    let text = tr("Stopped with Esc.", "Zatrzymane klawiszem Esc.");
                    self.say(MUTED, format_args!("{text}"));
                }
            }
            Ok(_) => {
                let text = tr("The file is empty.", "Plik jest pusty.");
                self.say(WARN_RED, format_args!("{text}"));
            }
            Err(code) => self.failed(code),
        }
    }
}

/// Bytes as kB or MB, with one decimal.
fn size(bytes: u64) -> Text<24> {
    let mut text = Text::default();
    let (whole, tenth, unit) = match bytes {
        0..1000 => (bytes, None, "B"),
        1000..1_000_000 => (bytes / 1000, Some(bytes / 100 % 10), "kB"),
        _ => (bytes / 1_000_000, Some(bytes / 100_000 % 10), "MB"),
    };
    let _ = match tenth {
        Some(tenth) => write!(text, "{whole}{}{tenth} {unit}", tr('.', ',')),
        None => write!(text, "{whole} {unit}"),
    };
    text
}

/// What went wrong, in words.
fn problem(code: isize) -> &'static str {
    match code {
        errno::ETIMEDOUT => tr("No answer.", "Brak odpowiedzi."),
        errno::ENETUNREACH => tr(
            "The computer has no address in the network.",
            "Komputer nie ma adresu w sieci.",
        ),
        errno::EHOSTUNREACH => tr(
            "The computer cannot be reached.",
            "Nie można dotrzeć do komputera.",
        ),
        errno::ECONNREFUSED => tr(
            "The connection was refused.",
            "Połączenie zostało odrzucone.",
        ),
        errno::ENOENT => tr("There is no such name.", "Nie ma takiej nazwy."),
        errno::EINVAL => tr("This address is not right.", "Ten adres jest niepoprawny."),
        errno::ENODEV => tr("There is no network card.", "Nie ma karty sieciowej."),
        _ => tr("It did not work.", "Nie udało się."),
    }
}

fn tab_area(i: usize) -> Rect {
    Rect::new(MARGIN + i as i32 * 120, 8, 114, 28)
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    let title = tr("Network", "Sieć");
    let mut window = match Window::growable(title, WIDTH as usize, HEIGHT as usize) {
        Ok(window) => window,
        Err(code) => {
            println!("No window: error {code}");
            return 1;
        }
    };
    let mut app = App::new();
    let mut looked = uptime_ms();
    loop {
        if app.tool == Tool::Status && uptime_ms() - looked >= 1000 {
            app.status = net::status().ok();
            looked = uptime_ms();
        }
        draw(&mut window.canvas(), &app, None);
        window.present();
        if app.job.is_some() {
            app.work(&mut window);
            // Keys that came meanwhile are taken below without waiting.
        }
        let wait = if app.job.is_some() { 0 } else { 1000 };
        let event = window.event_over(wait, |x, y| {
            let on_tab = (0..TOOLS.len()).any(|i| tab_area(i).contains(x, y));
            Pointer::hand(on_tab || app.button().contains(x, y))
        });
        let Some(event) = event else { continue };
        let count = app.tool.fields().len();
        match event {
            Event::Key(KeyCode::Esc, _) if app.job.is_some() => app.job = None,
            Event::Key(KeyCode::Esc, _) => return 0,
            Event::Key(KeyCode::Tab | KeyCode::Down, _) if count > 1 => {
                app.active = (app.active + 1) % count;
            }
            Event::Key(KeyCode::Up, _) if count > 1 => {
                app.active = (app.active + count - 1) % count
            }
            Event::Key(KeyCode::Right, _) | Event::Key(KeyCode::Tab, _) => {
                app.choose(TOOLS[(app.tool.index() + 1) % TOOLS.len()]);
            }
            Event::Key(KeyCode::Left, _) => {
                app.choose(TOOLS[(app.tool.index() + TOOLS.len() - 1) % TOOLS.len()]);
            }
            Event::Key(KeyCode::Enter, _) if app.job.is_none() => app.start(),
            Event::Key(key, character) if count > 0 && app.job.is_none() => {
                let tool = app.tool.index();
                app.fields[tool][app.active].key(key, character);
            }
            Event::Click { x, y, .. } => {
                if let Some(i) = (0..TOOLS.len()).find(|i| tab_area(*i).contains(x, y)) {
                    app.choose(TOOLS[i]);
                } else if app.button().contains(x, y) && app.job.is_none() {
                    app.start();
                } else if let Some(i) = (0..count).find(|i| app.field_place(*i).contains(x, y)) {
                    app.active = i;
                }
            }
            Event::Resize { width, height } => app.size = (width, height),
            _ => {}
        }
    }
}

fn draw(canvas: &mut Canvas, app: &App, progress: Option<(usize, u64)>) {
    canvas.fill(canvas.clip(), BG);
    for (i, tool) in TOOLS.into_iter().enumerate() {
        let area = tab_area(i);
        let chosen = app.tool == tool;
        canvas.rounded(area, 8, if chosen { PANEL_ALT } else { BG }, 255);
        if chosen {
            canvas.outline(area, 8, ACCENT);
        }
        let color = if chosen { ACCENT_AMBER } else { MUTED };
        canvas.text_centered(&font::BOLD, area, tool.label(), color);
    }
    let (w, h) = app.size;
    canvas.fill(Rect::new(MARGIN, TABS + 2, w - 2 * MARGIN, 1), BORDER);
    if app.tool == Tool::Status {
        draw_status(canvas, app);
    } else {
        for (i, (name, hint)) in app.tool.fields().iter().enumerate() {
            let place = app.field_place(i);
            let active = i == app.active;
            let color = if active { ACCENT_AMBER } else { TEXT };
            canvas.text(&font::BOLD, MARGIN, place.y + 7, field_name(name), color);
            let hint = if *hint == "gateway" {
                tr("the gateway", "brama")
            } else {
                hint
            };
            app.fields[app.tool.index()][i].draw(canvas, place, active, hint);
        }
        let top = app.button().y + 48;
        let panel = Rect::new(MARGIN, top, w - 2 * MARGIN, h - top - 44);
        canvas.rounded(panel, 10, PANEL, 255);
        canvas.outline(panel, 10, BORDER);
        let fits = ((panel.h - 16) / LINE).max(0) as usize;
        let first = app.count.saturating_sub(fits);
        for (i, line) in (0..).zip(&app.lines[first..app.count]) {
            let text = font::TEXT.shorten(&line.text, panel.w - 24);
            let y = panel.y + 10 + i * LINE;
            canvas.text(&font::TEXT, panel.x + 12, y, &text, line.color);
        }
        if let Some((bytes, ms)) = progress {
            let mut text = Text::<64>::default();
            let speed = bytes as u64 * 1000 / ms.max(1);
            let _ = write!(text, "{}  ·  {}/s", &*size(bytes as u64), &*size(speed));
            let y = panel.y + 10 + (app.count.min(fits) as i32) * LINE;
            canvas.text(&font::TEXT, panel.x + 12, y, &text, ACCENT_AMBER);
        }
    }
    let button = app.button();
    let busy = app.job.is_some();
    canvas.rounded(button, 8, if busy { PANEL_ALT } else { ACCENT }, 255);
    canvas.text_centered(
        &font::BOLD,
        button,
        app.tool.button(),
        if busy { MUTED } else { BG },
    );
    let hint = match (busy, app.tool) {
        (true, _) => tr("[Esc] Stop", "[Esc] Zatrzymaj"),
        (false, Tool::Status) => tr(
            "[Left, Right] Tool   [Enter] Settings   [Esc] Close",
            "[Lewo, Prawo] Narzędzie   [Enter] Ustawienia   [Esc] Zamknij",
        ),
        (false, _) => tr(
            "[Enter] Start   [Left, Right] Tool   [Esc] Close",
            "[Enter] Start   [Lewo, Prawo] Narzędzie   [Esc] Zamknij",
        ),
    };
    let y = if app.tool == Tool::Status {
        button.y + 10
    } else {
        h - 28
    };
    canvas.text(&font::TEXT, MARGIN, y, hint, MUTED);
}

fn draw_status(canvas: &mut Canvas, app: &App) {
    let (w, _) = app.size;
    let Some(status) = app.status else {
        let text = tr(
            "There is no network card that the system knows.",
            "Nie ma karty sieciowej, którą zna system.",
        );
        canvas.text(&font::TEXT, MARGIN, TABS + 20, text, MUTED);
        return;
    };
    let panel = Rect::new(MARGIN, TABS + 14, w - 2 * MARGIN, 9 * 26 + 16);
    canvas.rounded(panel, 10, PANEL, 255);
    canvas.outline(panel, 10, BORDER);
    for (i, (name, value)) in (0..).zip(network::rows(&status)) {
        let y = panel.y + 10 + i * 26;
        canvas.text(&font::TEXT, panel.x + 14, y, name, MUTED);
        let color = match i {
            1 if status.link == 0 => WARN_RED,
            1 => OK_GREEN,
            _ => TEXT,
        };
        canvas.text(&font::BOLD, panel.x + 220, y, &value, color);
    }
    let note = tr(
        "Only administrators change the settings of the network.",
        "Ustawienia sieci zmieniają tylko administratorzy.",
    );
    canvas.text(&font::TEXT, MARGIN, panel.y + panel.h + 12, note, MUTED);
}
