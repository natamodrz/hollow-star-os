#![no_std]
#![no_main]

//! `Drivers.hsapp`: discovers hardware (PCI + USB), fetches the signed `hollow-star-drivers`
//! catalog, and downloads/installs/removes signed `.hspkg` hardware drivers.

#[path = "../../nettools/src/https.rs"]
#[allow(dead_code, reason = "shared with nettools and update")]
mod https;
#[path = "../../packages/src/install.rs"]
#[allow(dead_code, reason = "shared with Packages and hspkg")]
mod install;

mod engine;

use core::fmt::Write;

use engine::{
    CatalogTrust, DriverItem, Hardware, InstalledDriver, MAX_ENTRIES, MAX_INSTALLED, ProgressSink,
};
use libdelta::delta_abi::{KeyCode, MSG_DESKTOP_POWER, POWER_CMD_REBOOT, SVC_DESKTOP, pack_msg};
use libdelta::{Result, port_call, println, service_lookup};
use libdelta_ui::client::{Event, Window};
use libdelta_ui::i18n::tr;
use libdelta_ui::theme::{CYAN, OK_GREEN, WARN_RED};
use libdelta_ui::{
    ACCENT, ACCENT_AMBER, BG, Canvas, MUTED, PANEL, PANEL_ALT, Rect, TEXT, Text, font,
};
use vfs_core::drivers::Category;

const W: usize = 660;
const H: usize = 460;
const ROW_H: i32 = 54;
const LIST_TOP: i32 = 96;
const VISIBLE_ROWS: usize = 5;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Detected,
    Catalog,
    Installed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Filter {
    All,
    Cat(Category),
}

impl Filter {
    const ALL: [Self; 6] = [
        Self::All,
        Self::Cat(Category::Gpu),
        Self::Cat(Category::Wifi),
        Self::Cat(Category::Modem),
        Self::Cat(Category::Bluetooth),
        Self::Cat(Category::Other),
    ];

    fn label(self) -> &'static str {
        match self {
            Self::All => tr("All", "Wszystkie"),
            Self::Cat(c) => {
                let (en, pl) = c.labels();
                tr(en, pl)
            }
        }
    }

    fn matches(self, cat: Category) -> bool {
        match self {
            Self::All => true,
            Self::Cat(c) => c == cat,
        }
    }
}

struct App {
    tab: Tab,
    filter: Filter,
    hardware: Hardware,
    catalog: [Option<DriverItem>; MAX_ENTRIES],
    catalog_count: usize,
    trust: Option<CatalogTrust>,
    installed: [Option<InstalledDriver>; MAX_INSTALLED],
    installed_count: usize,
    selected: usize,
    scroll: usize,
    status: Option<(Text<120>, u32)>,
    restart_needed: bool,
    busy_text: Option<(Text<96>, usize)>,
}

impl App {
    fn new() -> Self {
        let hardware = Hardware::scan();
        let mut app = Self {
            tab: Tab::Detected,
            filter: Filter::All,
            hardware,
            catalog: [const { None }; MAX_ENTRIES],
            catalog_count: 0,
            trust: None,
            installed: [const { None }; MAX_INSTALLED],
            installed_count: 0,
            selected: 0,
            scroll: 0,
            status: None,
            restart_needed: false,
            busy_text: None,
        };
        app.installed_count = engine::scan_installed(&app.hardware, &mut app.installed);
        app
    }

    fn refresh(&mut self, window: &mut Window) {
        self.busy_text = Some((
            Text::from(tr(
                "Scanning hardware and fetching driver catalog…",
                "Skanowanie sprzętu i pobieranie katalogu sterowników…",
            )),
            20,
        ));
        self.draw(window);

        self.hardware = Hardware::scan();
        self.installed_count = engine::scan_installed(&self.hardware, &mut self.installed);
        match engine::load_catalog(None, &self.hardware, &mut self.catalog) {
            Ok((count, trust)) => {
                self.catalog_count = count;
                self.trust = Some(trust);
                let mut msg = Text::<120>::default();
                let detected = self.detected_count();
                let _ = write!(
                    msg,
                    "{} ({} {})",
                    trust.label(),
                    detected,
                    tr("matching this PC", "pasuje do tego PC")
                );
                let color = match trust {
                    CatalogTrust::System => OK_GREEN,
                    CatalogTrust::Developer => CYAN,
                    CatalogTrust::UnsignedDev => ACCENT_AMBER,
                };
                self.status = Some((msg, color));
            }
            Err(err) => {
                self.catalog_count = 0;
                self.trust = None;
                self.status = Some((Text::from(err), WARN_RED));
            }
        }
        self.busy_text = None;
        self.clamp_selection();
    }

    fn detected_count(&self) -> usize {
        self.catalog[..self.catalog_count]
            .iter()
            .flatten()
            .filter(|d| d.matched_device.is_some())
            .count()
    }

    fn visible_catalog_indices(&self, out: &mut [usize; MAX_ENTRIES]) -> usize {
        let mut n = 0;
        for (idx, item) in self.catalog[..self.catalog_count].iter().enumerate() {
            let Some(item) = item else { continue };
            let include = match self.tab {
                Tab::Detected => item.matched_device.is_some(),
                Tab::Catalog => self.filter.matches(item.category),
                Tab::Installed => false,
            };
            if include && n < out.len() {
                out[n] = idx;
                n += 1;
            }
        }
        n
    }

    fn row_count(&self) -> usize {
        match self.tab {
            Tab::Detected | Tab::Catalog => {
                let mut tmp = [0; MAX_ENTRIES];
                self.visible_catalog_indices(&mut tmp)
            }
            Tab::Installed => self.installed_count,
        }
    }

    fn clamp_selection(&mut self) {
        let count = self.row_count();
        if count == 0 {
            self.selected = 0;
            self.scroll = 0;
        } else {
            if self.selected >= count {
                self.selected = count - 1;
            }
            if self.selected < self.scroll {
                self.scroll = self.selected;
            } else if self.selected >= self.scroll + VISIBLE_ROWS {
                self.scroll = self.selected + 1 - VISIBLE_ROWS;
            }
        }
    }

    fn selected_catalog_item(&self) -> Option<DriverItem> {
        let mut indices = [0; MAX_ENTRIES];
        let count = self.visible_catalog_indices(&mut indices);
        if self.selected < count {
            self.catalog[indices[self.selected]].clone()
        } else {
            None
        }
    }

    fn selected_installed_item(&self) -> Option<InstalledDriver> {
        if self.tab == Tab::Installed && self.selected < self.installed_count {
            self.installed[self.selected].clone()
        } else {
            None
        }
    }

    fn install_selected(&mut self, window: &mut Window) {
        let Some(item) = self.selected_catalog_item() else {
            return;
        };
        let mut progress = WindowProgress { app: self, window };
        let res = engine::install_driver(&item, &mut progress);
        self.busy_text = None;
        match res {
            Ok(()) => {
                self.restart_needed = true;
                self.status = Some((
                    Text::from(tr(
                        "Driver installed. Restart to load it.",
                        "Sterownik zainstalowany. Uruchom ponownie, aby go załadować.",
                    )),
                    OK_GREEN,
                ));
                self.installed_count = engine::scan_installed(&self.hardware, &mut self.installed);
                for slot in self.catalog[..self.catalog_count].iter_mut().flatten() {
                    if slot.id == item.id {
                        slot.installed_version = Some(Text::from(&*slot.version));
                    }
                }
            }
            Err(err) => {
                self.status = Some((Text::from(err), WARN_RED));
            }
        }
    }

    fn remove_selected(&mut self) {
        let Some(inst) = self.selected_installed_item() else {
            return;
        };
        let Some(pkg) = inst.package_name.as_deref() else {
            self.status = Some((
                Text::from(tr(
                    "Built-in or unpackaged extension cannot be removed here.",
                    "Wbudowanego lub niepakietowanego sterownika nie można tu usunąć.",
                )),
                ACCENT_AMBER,
            ));
            return;
        };
        match engine::remove_driver(pkg) {
            Ok(()) => {
                self.restart_needed = true;
                self.status = Some((
                    Text::from(tr(
                        "Driver removed. Restart to apply.",
                        "Sterownik usunięty. Uruchom ponownie, aby zastosować.",
                    )),
                    OK_GREEN,
                ));
                self.installed_count = engine::scan_installed(&self.hardware, &mut self.installed);
                for slot in self.catalog[..self.catalog_count].iter_mut().flatten() {
                    if &*slot.package == pkg {
                        slot.installed_version = None;
                    }
                }
                self.clamp_selection();
            }
            Err(err) => {
                self.status = Some((Text::from(err), WARN_RED));
            }
        }
    }

    fn draw(&self, window: &mut Window) {
        let mut c = window.canvas();
        c.fill(Rect::new(0, 0, W as i32, H as i32), BG);

        let tabs = [
            (Tab::Detected, tr("Detected", "Wykryte")),
            (Tab::Catalog, tr("Catalog", "Katalog")),
            (Tab::Installed, tr("Installed", "Zainstalowane")),
        ];
        let mut tx = 16i32;
        for (tab, label) in tabs {
            let w = 122;
            let r = Rect::new(tx, 14, w, 28);
            let active = self.tab == tab;
            c.rounded(r, 6, if active { ACCENT } else { PANEL }, 255);
            c.text_centered(&font::BOLD, r, label, if active { BG } else { TEXT });
            tx += w + 8;
        }
        let refresh_r = Rect::new(W as i32 - 122, 14, 106, 28);
        c.rounded(refresh_r, 6, PANEL_ALT, 255);
        c.text_centered(&font::BOLD, refresh_r, tr("Refresh", "Odśwież"), TEXT);

        match self.tab {
            Tab::Detected => {
                let mut info = Text::<96>::default();
                let _ = write!(
                    info,
                    "PCI: {}  •  USB: {}  •  {}",
                    self.hardware.pci_count,
                    self.hardware.usb_count,
                    tr(
                        "Showing drivers matching detected hardware",
                        "Sterowniki pasujące do wykrytego sprzętu"
                    )
                );
                c.text(&font::TEXT, 16, 56, &info, MUTED);
            }
            Tab::Catalog => {
                let mut fx = 16i32;
                for f in Filter::ALL {
                    let w = 96;
                    let r = Rect::new(fx, 52, w, 24);
                    let active = self.filter == f;
                    c.rounded(r, 5, if active { PANEL_ALT } else { PANEL }, 255);
                    if active {
                        c.outline(r, 5, ACCENT);
                    }
                    c.text_centered(
                        &font::TEXT,
                        r,
                        f.label(),
                        if active { ACCENT_AMBER } else { TEXT },
                    );
                    fx += w + 6;
                }
            }
            Tab::Installed => {
                c.text(
                    &font::TEXT,
                    16,
                    56,
                    tr(
                        "Extensions in /system/Library/Extensions/ (loaded at boot)",
                        "Sterowniki w /system/Library/Extensions/ (ładowane przy starcie)",
                    ),
                    MUTED,
                );
            }
        }

        let list_rect = Rect::new(
            16,
            LIST_TOP - 6,
            W as i32 - 32,
            VISIBLE_ROWS as i32 * ROW_H + 12,
        );
        c.rounded(list_rect, 8, PANEL, 255);

        match self.tab {
            Tab::Detected | Tab::Catalog => self.draw_catalog_list(&mut c),
            Tab::Installed => self.draw_installed_list(&mut c),
        }

        let footer_y = H as i32 - 80;
        if let Some((ref text, pct)) = self.busy_text {
            c.text(&font::TEXT, 16, footer_y, text, ACCENT_AMBER);
            let bar = Rect::new(16, footer_y + 20, W as i32 - 32, 10);
            c.rounded(bar, 5, PANEL_ALT, 255);
            let fill_w = ((W as i32 - 32) * pct.min(100) as i32) / 100;
            if fill_w > 0 {
                c.rounded(Rect::new(16, footer_y + 20, fill_w, 10), 5, ACCENT, 255);
            }
        } else {
            if let Some((ref msg, color)) = self.status {
                c.text(&font::TEXT, 16, footer_y, msg, color);
            }
            let action_r = Rect::new(W as i32 - 156, footer_y + 24, 140, 32);
            match self.tab {
                Tab::Detected | Tab::Catalog => {
                    if let Some(item) = self.selected_catalog_item() {
                        let label = if item.has_update() {
                            tr("Update", "Aktualizuj")
                        } else if item.is_installed() {
                            tr("Reinstall", "Przeinstaluj")
                        } else {
                            tr("Install", "Zainstaluj")
                        };
                        c.rounded(action_r, 6, ACCENT, 255);
                        c.text_centered(&font::BOLD, action_r, label, BG);
                    }
                }
                Tab::Installed => {
                    if self
                        .selected_installed_item()
                        .and_then(|i| i.package_name)
                        .is_some()
                    {
                        c.rounded(action_r, 6, WARN_RED, 255);
                        c.text_centered(&font::BOLD, action_r, tr("Remove", "Usuń"), TEXT);
                    }
                }
            }
            if self.restart_needed {
                let reboot_r = Rect::new(16, footer_y + 24, 170, 32);
                c.rounded(reboot_r, 6, PANEL_ALT, 255);
                c.outline(reboot_r, 6, ACCENT_AMBER);
                c.text_centered(
                    &font::BOLD,
                    reboot_r,
                    tr("Restart now", "Uruchom ponownie"),
                    ACCENT_AMBER,
                );
            } else {
                c.text(
                    &font::TEXT,
                    16,
                    footer_y + 34,
                    tr(
                        "[Up/Down] Select  [Enter] Install/Remove  [R] Refresh  [Esc] Close",
                        "[Góra/Dół] Wybierz  [Enter] Instaluj/Usuń  [R] Odśwież  [Esc] Zamknij",
                    ),
                    MUTED,
                );
            }
        }

        window.present();
    }

    fn draw_catalog_list(&self, c: &mut Canvas) {
        let mut indices = [0; MAX_ENTRIES];
        let count = self.visible_catalog_indices(&mut indices);
        if count == 0 {
            let empty = if self.tab == Tab::Detected {
                tr(
                    "No extra drivers needed for detected hardware (or catalog offline).",
                    "Brak dodatkowych sterowników dla wykrytego sprzętu (lub brak sieci).",
                )
            } else {
                tr(
                    "No drivers in this category.",
                    "Brak sterowników w tej kategorii.",
                )
            };
            c.text(&font::TEXT, 32, LIST_TOP + 24, empty, MUTED);
            return;
        }
        for row in 0..VISIBLE_ROWS {
            let pos = self.scroll + row;
            if pos >= count {
                break;
            }
            let Some(item) = &self.catalog[indices[pos]] else {
                continue;
            };
            let y = LIST_TOP + row as i32 * ROW_H;
            let r = Rect::new(22, y, W as i32 - 44, ROW_H - 6);
            let selected = pos == self.selected;
            c.rounded(r, 6, if selected { PANEL_ALT } else { BG }, 255);
            if selected {
                c.outline(r, 6, ACCENT);
            }

            let mut title = Text::<96>::default();
            let _ = write!(title, "{}  v{}", &*item.name, &*item.version);
            c.text(&font::BOLD, r.x + 10, r.y + 6, &title, TEXT);

            let mut sub = Text::<120>::default();
            let _ = write!(sub, "{}", &*item.description);
            if let Some(dev) = &item.matched_device {
                let _ = write!(sub, "  [{}]", &**dev);
            }
            c.text(&font::TEXT, r.x + 10, r.y + 27, &sub, MUTED);

            let badge_r = Rect::new(r.x + r.w - 130, r.y + 11, 120, 24);
            if item.has_update() {
                c.rounded(badge_r, 5, ACCENT_AMBER, 255);
                c.text_centered(&font::TEXT, badge_r, tr("Update", "Aktualizacja"), BG);
            } else if item.is_installed() {
                c.rounded(badge_r, 5, OK_GREEN, 255);
                c.text_centered(&font::TEXT, badge_r, tr("Installed", "Zainstalowany"), BG);
            } else {
                let mut sz = Text::<24>::default();
                let _ = write!(sz, "{} KiB", item.size.div_ceil(1024));
                c.text_centered(&font::TEXT, badge_r, &sz, CYAN);
            }
        }
    }

    fn draw_installed_list(&self, c: &mut Canvas) {
        if self.installed_count == 0 {
            c.text(
                &font::TEXT,
                32,
                LIST_TOP + 24,
                tr(
                    "No external .dkex drivers installed.",
                    "Brak zainstalowanych zewnętrznych sterowników .dkex.",
                ),
                MUTED,
            );
            return;
        }
        for row in 0..VISIBLE_ROWS {
            let pos = self.scroll + row;
            if pos >= self.installed_count {
                break;
            }
            let Some(item) = &self.installed[pos] else {
                continue;
            };
            let y = LIST_TOP + row as i32 * ROW_H;
            let r = Rect::new(22, y, W as i32 - 44, ROW_H - 6);
            let selected = pos == self.selected;
            c.rounded(r, 6, if selected { PANEL_ALT } else { BG }, 255);
            if selected {
                c.outline(r, 6, ACCENT);
            }

            let mut title = Text::<80>::default();
            let _ = write!(title, "{}.dkex", &*item.dkex_name);
            if let Some(ver) = &item.version {
                let _ = write!(title, "  v{}", &**ver);
            }
            c.text(&font::BOLD, r.x + 10, r.y + 6, &title, TEXT);

            let mut sub = Text::<120>::default();
            let _ = write!(sub, "{}", &*item.description);
            if !item.match_spec.is_empty() {
                let _ = write!(sub, "  ({})", &*item.match_spec);
            }
            c.text(&font::TEXT, r.x + 10, r.y + 27, &sub, MUTED);

            let badge_r = Rect::new(r.x + r.w - 110, r.y + 11, 100, 24);
            if item.active {
                c.rounded(badge_r, 5, OK_GREEN, 255);
                c.text_centered(&font::TEXT, badge_r, tr("Active", "Aktywny"), BG);
            } else {
                c.text_centered(&font::TEXT, badge_r, tr("Standby", "Gotowy"), MUTED);
            }
        }
    }

    fn handle_click(&mut self, x: i32, y: i32, window: &mut Window) {
        if (14..=42).contains(&y) {
            let tabs = [Tab::Detected, Tab::Catalog, Tab::Installed];
            for (i, tab) in tabs.iter().enumerate() {
                let tx = 16 + i as i32 * 130;
                if (tx..=tx + 122).contains(&x) {
                    self.tab = *tab;
                    self.selected = 0;
                    self.scroll = 0;
                    self.clamp_selection();
                    return;
                }
            }
            if x >= W as i32 - 122 && x <= W as i32 - 16 {
                self.refresh(window);
                return;
            }
        }
        if self.tab == Tab::Catalog && (52..=76).contains(&y) {
            for (i, f) in Filter::ALL.iter().enumerate() {
                let fx = 16 + i as i32 * 102;
                if (fx..=fx + 96).contains(&x) {
                    self.filter = *f;
                    self.selected = 0;
                    self.scroll = 0;
                    self.clamp_selection();
                    return;
                }
            }
        }
        if y >= LIST_TOP && y < LIST_TOP + VISIBLE_ROWS as i32 * ROW_H {
            let row = ((y - LIST_TOP) / ROW_H) as usize;
            let idx = self.scroll + row;
            if idx < self.row_count() {
                self.selected = idx;
            }
            return;
        }
        let footer_y = H as i32 - 80;
        if (footer_y + 24..=footer_y + 56).contains(&y) {
            if x >= W as i32 - 156 && x <= W as i32 - 16 {
                match self.tab {
                    Tab::Detected | Tab::Catalog => self.install_selected(window),
                    Tab::Installed => self.remove_selected(),
                }
            } else if self.restart_needed && (16..=186).contains(&x) {
                request_reboot();
            }
        }
    }
}

struct WindowProgress<'a> {
    app: &'a mut App,
    window: &'a mut Window,
}

impl ProgressSink for WindowProgress<'_> {
    fn update(&mut self, status: &str, percent: usize) {
        self.app.busy_text = Some((Text::from(status), percent));
        self.app.draw(self.window);
    }
}

fn request_reboot() {
    if let Ok(port) = service_lookup(SVC_DESKTOP) {
        let mut pkt = libdelta::delta_abi::DesktopPacket::empty();
        pkt.arg = POWER_CMD_REBOOT as u64;
        let _ = port_call(port, &pack_msg(MSG_DESKTOP_POWER, &pkt));
    }
}

fn run() -> Result<()> {
    libdelta_ui::settings::load();
    let mut window = Window::open(tr("Drivers", "Sterowniki"), W, H)?;
    let mut app = App::new();
    app.refresh(&mut window);

    loop {
        app.draw(&mut window);
        match window.event(60_000) {
            Some(Event::Key(KeyCode::Esc, _)) => return Ok(()),
            Some(Event::Key(KeyCode::Up, _)) => {
                app.selected = app.selected.saturating_sub(1);
                app.clamp_selection();
            }
            Some(Event::Key(KeyCode::Down, _)) => {
                if app.selected + 1 < app.row_count() {
                    app.selected += 1;
                    app.clamp_selection();
                }
            }
            Some(Event::Key(KeyCode::Enter, _)) => match app.tab {
                Tab::Detected | Tab::Catalog => app.install_selected(&mut window),
                Tab::Installed => app.remove_selected(),
            },
            Some(Event::Key(_, ch)) if ch == 'r' || ch == 'R' => {
                app.refresh(&mut window);
            }
            Some(Event::Click { x, y, .. }) => {
                app.handle_click(x, y, &mut window);
            }
            _ => {}
        }
    }
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    match run() {
        Ok(()) => 0,
        Err(code) => {
            println!("[drivers] error {code}");
            1
        }
    }
}
