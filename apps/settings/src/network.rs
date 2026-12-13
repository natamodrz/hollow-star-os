//! The page with the network: everybody sees the state of the card, only administrators change
//! how the computer gets its address. The file server lets only administrators write
//! `NET_CONFIG`, so the rule holds for every program.

use libdelta::delta_abi::{
    IpcMessage, KeyCode, MSG_NET_RELOAD, NET_AUTO, NET_CONFIG, NET_MANUAL, NET_OFF, NetStatus,
    SVC_NET, errno,
};
use libdelta::fs::{self, Session};
use libdelta::{net, port_call, service_lookup, sleep};
use libdelta_ui::client::{self, Event};
use libdelta_ui::field::{self, Field};
use libdelta_ui::i18n::tr;
use libdelta_ui::sound::{self, Sound};
use libdelta_ui::{
    ACCENT, ACCENT_AMBER, Align, BG, BORDER, Canvas, MUTED, OK_GREEN, PANEL, PANEL_ALT, Rect, TEXT,
    Text, WARN_RED, font, network,
};
use netstack::config::{Config, parse_ip};

/// English title of the page in `pages.txt`.
pub const TITLE: &str = "Network";
const BUTTON: i32 = 34;
const ROW: i32 = 24;
const LABELS: i32 = 150;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Automatic,
    Fixed,
    Off,
    On,
    Tools,
}

// There is no heap, and only one page lives at a time.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Copy)]
enum Mode {
    Status,
    /// Address, mask, gateway and DNS server, and the field with the cursor.
    Fixed([Field; 4], usize),
}

pub struct Page {
    status: Option<NetStatus>,
    me: Option<Session>,
    mode: Mode,
    action: usize,
    message: Option<(&'static str, bool)>,
}

impl Page {
    pub fn new() -> Self {
        Self {
            status: net::status().ok(),
            me: fs::session(),
            mode: Mode::Status,
            action: 0,
            message: None,
        }
    }

    /// Looks at the card again, about once a second.
    pub fn refresh(&mut self) {
        if matches!(self.mode, Mode::Status) {
            self.status = net::status().ok();
        }
    }

    fn admin(&self) -> bool {
        // Before the first account, the system belongs to whoever sits at it.
        self.me.is_none_or(|me| me.admin)
    }

    /// Whether keys like Tab and Esc belong to the page.
    pub fn typing(&self) -> bool {
        matches!(self.mode, Mode::Fixed(..))
    }

    fn actions(&self) -> ([Option<Action>; 4], usize) {
        let mut list = [None; 4];
        let mut count = 0;
        let mut add = |action| {
            list[count] = Some(action);
            count += 1;
        };
        if self.admin() {
            let mode = self.status.map_or(NET_AUTO, |status| status.mode);
            match mode {
                NET_OFF => add(Action::On),
                _ => {
                    if mode != NET_AUTO {
                        add(Action::Automatic);
                    }
                    add(Action::Fixed);
                    add(Action::Off);
                }
            }
        }
        add(Action::Tools);
        (list, count)
    }

    fn label(action: Action) -> &'static str {
        match action {
            Action::Automatic => tr("Automatic", "Automatycznie"),
            Action::Fixed => tr("Fixed address", "Stały adres"),
            Action::Off => tr("Switch off", "Wyłącz"),
            Action::On => tr("Switch on", "Włącz"),
            Action::Tools => tr("Tools", "Narzędzia"),
        }
    }

    /// The buttons at the bottom and how many there are.
    fn buttons(&self, area: Rect) -> ([Option<(Rect, &'static str)>; 4], usize) {
        let mut list = [None; 4];
        let labels: [Option<&'static str>; 4] = match self.mode {
            Mode::Status => self.actions().0.map(|action| action.map(Self::label)),
            Mode::Fixed(..) => [
                Some(tr("Save", "Zapisz")),
                Some(tr("Cancel", "Anuluj")),
                None,
                None,
            ],
        };
        let mut x = area.x;
        let y = area.y + area.h - BUTTON;
        let mut count = 0;
        for (place, label) in list.iter_mut().zip(labels.into_iter().flatten()) {
            let width = font::TEXT.width(label) + 32;
            *place = Some((Rect::new(x, y, width, BUTTON), label));
            x += width + 10;
            count += 1;
        }
        (list, count)
    }

    fn field_place(area: Rect, index: usize) -> Rect {
        let y = area.y + 34 + index as i32 * (field::HEIGHT + 10);
        Rect::new(
            area.x + LABELS,
            y,
            (area.w - LABELS).min(260),
            field::HEIGHT,
        )
    }

    pub fn clickable(&self, area: Rect, x: i32, y: i32) -> bool {
        let (buttons, _) = self.buttons(area);
        let on_field = matches!(self.mode, Mode::Fixed(..))
            && (0..4).any(|i| Self::field_place(area, i).contains(x, y));
        on_field || buttons.iter().flatten().any(|(r, _)| r.contains(x, y))
    }

    pub fn handle(&mut self, event: Event, area: Rect) {
        if matches!(event, Event::Key(..) | Event::Click { .. }) {
            self.message = None;
        }
        let (buttons, count) = self.buttons(area);
        let pressed = match event {
            Event::Key(key, character) => match (&mut self.mode, key) {
                (Mode::Status, KeyCode::Left) if count > 0 => {
                    self.action = (self.action + count - 1) % count;
                    None
                }
                (Mode::Status, KeyCode::Right) if count > 0 => {
                    self.action = (self.action + 1) % count;
                    None
                }
                (Mode::Status, KeyCode::Enter) if count > 0 => Some(self.action.min(count - 1)),
                (Mode::Fixed(..), KeyCode::Enter) => Some(0),
                (Mode::Fixed(..), KeyCode::Esc) => Some(1),
                (Mode::Fixed(_, active), KeyCode::Tab | KeyCode::Down) => {
                    *active = (*active + 1) % 4;
                    None
                }
                (Mode::Fixed(_, active), KeyCode::Up) => {
                    *active = (*active + 3) % 4;
                    None
                }
                (Mode::Fixed(fields, active), key) => {
                    fields[*active].key(key, character);
                    None
                }
                _ => None,
            },
            Event::Click { x, y, .. } => {
                let hit = buttons.iter().flatten().position(|(r, _)| r.contains(x, y));
                if hit.is_none()
                    && let Mode::Fixed(_, active) = &mut self.mode
                    && let Some(i) = (0..4).find(|i| Self::field_place(area, *i).contains(x, y))
                {
                    *active = i;
                }
                hit
            }
            _ => None,
        };
        let Some(pressed) = pressed else { return };
        match self.mode {
            Mode::Status => {
                self.action = pressed;
                match self.actions().0[pressed] {
                    Some(Action::Automatic) | Some(Action::On) => self.save(&Config::default()),
                    Some(Action::Off) => self.save(&Config {
                        mode: NET_OFF,
                        ..Config::default()
                    }),
                    Some(Action::Fixed) => self.mode = Mode::Fixed(self.filled(), 0),
                    Some(Action::Tools) => {
                        let _ = client::open_path(0, "Network");
                    }
                    None => {}
                }
            }
            Mode::Fixed(fields, _) if pressed == 0 => {
                let ip = |i: usize| parse_ip(fields[i].text.trim());
                let config = Config {
                    mode: NET_MANUAL,
                    address: ip(0).unwrap_or_default(),
                    mask: ip(1).unwrap_or_default(),
                    gateway: ip(2).unwrap_or_default(),
                    dns: ip(3).unwrap_or_default(),
                };
                match check(&fields, &config) {
                    Some(problem) => {
                        self.message = Some((problem, false));
                        sound::play(Sound::Exclamation);
                    }
                    None => {
                        self.save(&config);
                        if self.message.is_some_and(|(_, good)| good) {
                            self.mode = Mode::Status;
                        }
                    }
                }
            }
            Mode::Fixed(..) => self.mode = Mode::Status,
        }
    }

    /// The fields for a fixed address, with what the card has now.
    fn filled(&self) -> [Field; 4] {
        let status = self.status.unwrap_or_default();
        let mask = match status.mask {
            [0, 0, 0, 0] => [255, 255, 255, 0],
            mask => mask,
        };
        let text = |ip: [u8; 4]| match ip {
            [0, 0, 0, 0] => Text::default(),
            ip => network::address(ip),
        };
        [status.address, mask, status.gateway, status.dns]
            .map(|ip| Field::new(&text(ip), Some("0123456789.")))
    }

    /// Writes the settings for the whole computer and tells `svc.net`.
    fn save(&mut self, config: &Config) {
        let mut text = [0; 128];
        let len = config.write(&mut text);
        let _ = fs::make_dir("/system/config");
        let result = fs::write(NET_CONFIG, &text[..len]).and_then(|()| reload());
        self.message = Some(match result {
            Ok(()) => (tr("Saved.", "Zapisano."), true),
            Err(errno::EACCES | errno::EPERM) => (
                tr(
                    "Only an administrator can change this.",
                    "Tylko administrator może to zmienić.",
                ),
                false,
            ),
            Err(_) => (tr("It did not work.", "Nie udało się."), false),
        });
        if self.message.is_some_and(|(_, good)| !good) {
            sound::play(Sound::Exclamation);
        }
        // The card answers with its new state at once.
        self.status = net::status().ok();
    }

    /// The hint at the bottom of the window.
    pub fn hint(&self) -> (&str, u32) {
        if let Some((text, good)) = self.message {
            return (text, if good { OK_GREEN } else { WARN_RED });
        }
        let keys = match self.mode {
            Mode::Status => tr(
                "[Left, Right] Button   [Enter] OK",
                "[Lewo, Prawo] Przycisk   [Enter] OK",
            ),
            Mode::Fixed(..) => tr(
                "[Tab] Next field   [Enter] Save   [Esc] Cancel",
                "[Tab] Następne pole   [Enter] Zapisz   [Esc] Anuluj",
            ),
        };
        (keys, MUTED)
    }

    pub fn draw(&self, canvas: &mut Canvas, area: Rect) {
        match &self.mode {
            Mode::Status => self.draw_status(canvas, area),
            Mode::Fixed(fields, active) => {
                let title = tr("Fixed address", "Stały adres");
                canvas.text(&font::BOLD, area.x, area.y + 4, title, ACCENT_AMBER);
                let names = [
                    tr("Address", "Adres"),
                    tr("Mask", "Maska"),
                    tr("Gateway", "Brama"),
                    tr("DNS server", "Serwer DNS"),
                ];
                for (i, (field, name)) in fields.iter().zip(names).enumerate() {
                    let place = Self::field_place(area, i);
                    let color = if i == *active { ACCENT_AMBER } else { TEXT };
                    canvas.text(&font::BOLD, area.x, place.y + 7, name, color);
                    let hint = match i {
                        0 => "192.168.1.20",
                        1 => "255.255.255.0",
                        _ => tr("none", "brak"),
                    };
                    field.draw(canvas, place, i == *active, hint);
                }
            }
        }
        let (buttons, _) = self.buttons(area);
        let active = match self.mode {
            Mode::Status => self.action,
            Mode::Fixed(..) => 0,
        };
        for (i, (rect, label)) in buttons.iter().flatten().enumerate() {
            let main = i == active;
            canvas.rounded(*rect, 8, if main { ACCENT } else { PANEL_ALT }, 255);
            if !main {
                canvas.outline(*rect, 8, BORDER);
            }
            canvas.text_centered(&font::TEXT, *rect, label, if main { BG } else { TEXT });
        }
    }

    fn draw_status(&self, canvas: &mut Canvas, area: Rect) {
        let Some(status) = self.status else {
            let text = tr(
                "There is no network card that the system knows.",
                "Nie ma karty sieciowej, którą zna system.",
            );
            canvas.text_wrapped(
                &font::TEXT,
                Rect::new(area.x, area.y + 4, area.w, 40),
                text,
                MUTED,
                Align::Left,
            );
            return;
        };
        let rows = network::rows(&status);
        // Card, cable, settings, address, mask, gateway and DNS server.
        let shown = &rows[..7];
        let panel = Rect::new(area.x, area.y, area.w, shown.len() as i32 * ROW + 14);
        canvas.rounded(panel, 10, PANEL, 255);
        canvas.outline(panel, 10, BORDER);
        for (i, (name, value)) in (0..).zip(shown) {
            let y = panel.y + 8 + i * ROW;
            canvas.text(&font::TEXT, panel.x + 14, y, name, MUTED);
            let color = match i {
                1 if status.link == 0 => WARN_RED,
                1 => OK_GREEN,
                _ => TEXT,
            };
            canvas.text(&font::BOLD, panel.x + LABELS + 10, y, value, color);
        }
        if !self.admin() {
            let note = tr(
                "Only an administrator can change these settings.",
                "Tylko administrator może zmienić te ustawienia.",
            );
            canvas.text(&font::TEXT, area.x, panel.y + panel.h + 10, note, MUTED);
        }
    }
}

/// Why a fixed address cannot be used.
fn check(fields: &[Field; 4], config: &Config) -> Option<&'static str> {
    let wrong = (0..4).any(|i| {
        let text = fields[i].text.trim();
        // The gateway and the DNS server may stay empty.
        !(text.is_empty() && i >= 2) && parse_ip(text).is_none()
    });
    if wrong {
        return Some(tr(
            "Addresses are four numbers from 0 to 255, like 192.168.1.20.",
            "Adresy to cztery liczby od 0 do 255, np. 192.168.1.20.",
        ));
    }
    if !config.usable() {
        return Some(tr(
            "This address does not fit this mask.",
            "Ten adres nie pasuje do tej maski.",
        ));
    }
    let near =
        |ip: [u8; 4]| (0..4).all(|i| ip[i] & config.mask[i] == config.address[i] & config.mask[i]);
    if config.gateway != [0; 4] && !near(config.gateway) {
        return Some(tr(
            "The gateway must be in the same network.",
            "Brama musi być w tej samej sieci.",
        ));
    }
    None
}

/// Asks `svc.net` to use the new settings.
fn reload() -> libdelta::Result<()> {
    let server = service_lookup(SVC_NET)?;
    for _ in 0..10 {
        let reply = port_call(server, &IpcMessage::new(MSG_NET_RELOAD))?;
        if reply.flags == 0 {
            return Ok(());
        }
        // The file server was busy.
        sleep(100);
    }
    Err(errno::EAGAIN)
}
