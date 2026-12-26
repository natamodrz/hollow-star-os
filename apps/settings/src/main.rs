#![no_std]
#![no_main]

//! Changes the settings of the user. Every change is visible and saved at once. Programs can add
//! pages (see `libdelta_ui::pages`).

mod accounts;
mod guardian;
mod network;
#[path = "../../utilities/nettools/src/ntp.rs"]
mod ntp;

use core::fmt::Write;

use libdelta::delta_abi::{
    AudioPacket, ClockPacket, DesktopPacket, IpcMessage, KeyCode, MSG_AUDIO_SET_VOL,
    MSG_DESKTOP_GAME_STATE, SVC_AUDIO, SVC_DESKTOP, errno, pack_msg, unpack_msg,
};
use libdelta::{Result, fs, last_clock_sync, port_call, println, service_lookup};
use libdelta_ui::client::{self, Event, Pointer, Window};
use libdelta_ui::field::{self, Field};
use libdelta_ui::i18n::{self, tr};
use libdelta_ui::scroll::{self, ScrollBar, View};
use libdelta_ui::sidebar::{self, Sidebar};
use libdelta_ui::sound::{self, Sound};
use libdelta_ui::theme::{self, SCHEMES};
use libdelta_ui::wallpaper::{self, Picture};
use libdelta_ui::{
    ACCENT, ACCENT_AMBER, Align, BG, BORDER, Canvas, MUTED, OK_GREEN, PANEL, PANEL_ALT, Rect, TEXT,
    Text, WARN_RED, aurora, font, glass, pages, settings,
};

const WIDTH: i32 = 740;
const HEIGHT: i32 = 426;
const LEFT: i32 = sidebar::WIDTH + 24;
/// Wider rows would be hard to read.
const WIDEST: i32 = 680;
const TOP: i32 = 56;
const GAP: i32 = 10;
const MAX_ROWS: usize = 8;
const MAX_CHOICES: usize = Sound::ALL.len();
const SERVER_CHARS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789.-:";
const KNOB: i32 = 18;
/// Width of the number right of a slider.
const VALUE: i32 = 64;
/// Width of the part of a sound that turns it on and off.
const DOT: i32 = 28;
const DIGITS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];

/// One thing that can be changed.
#[derive(Clone, Copy)]
struct Row<'a> {
    key: &'a str,
    title: &'a str,
    /// Values and their names.
    choices: [(Text<32>, Text<48>); MAX_CHOICES],
    count: usize,
    slider: Option<Slider<'a>>,
    y: i32,
    width: i32,
}

#[derive(Clone, Copy)]
struct Slider<'a> {
    min: i32,
    max: i32,
    unit: &'a str,
    /// Used until the user chooses a value, and given back by the button above the slider.
    standard: i32,
    /// Whether the file with the defaults has it, so that it is shown.
    known: bool,
}

impl<'a> Slider<'a> {
    /// Reads text like `0..100 %`. The default comes from the file with the defaults, else from a
    /// third word that a program's page may have, else it is the smallest value.
    fn new(text: &'a str, key: &str, defaults: &str) -> Option<Self> {
        let mut words = text.split(' ');
        let range = words.next()?;
        let unit = words.next().unwrap_or("");
        let from_page = words.next().and_then(|word| word.parse().ok());
        let (min, max) = range.split_once("..")?;
        let (min, max): (i32, i32) = (min.parse().ok()?, max.parse().ok()?);
        let from_file = settings::get(defaults, key).and_then(|value| value.parse().ok());
        let standard = from_file.or(from_page).unwrap_or(min).clamp(min, max);
        (min < max).then_some(Self {
            min,
            max,
            unit,
            standard,
            known: from_file.or(from_page).is_some(),
        })
    }
}

impl<'a> Row<'a> {
    fn new(key: &'a str, text: &'a str, y: i32, width: i32, defaults: &str) -> Self {
        let (title, choices) = text.split_once(';').unwrap_or((text, ""));
        let mut row = Self {
            key,
            title,
            choices: Default::default(),
            count: 0,
            slider: Slider::new(choices.trim(), key, defaults),
            y,
            width,
        };
        match key {
            "accent" => {
                for (scheme, number) in SCHEMES.iter().zip(DIGITS) {
                    row.add(number, tr(scheme.name, scheme.polish));
                }
            }
            "sounds" => {
                for name in settings::sound_choices().iter().flatten() {
                    row.add(name, name);
                }
                row.add("off", tr("Off", "Wyłączone"));
            }
            "aurora_color" => {
                for ((name, polish), number) in aurora::COLORS.into_iter().zip(DIGITS) {
                    row.add(number, tr(name, polish));
                }
            }
            _ => {
                for choice in choices.split(';') {
                    if let Some((value, name)) = choice.trim().split_once(' ')
                        && (value != "rays" || Self::useful("aurora_time"))
                    {
                        row.add(value, pages::local(name));
                    }
                }
                if key == "picture" && fs::stat(wallpaper::file::PATH).is_ok() {
                    row.add("file", tr("Your own", "Własna"));
                }
            }
        }
        row
    }

    /// Whether it changes something now. Only the Aurora has colors and times of the day.
    fn useful(key: &str) -> bool {
        let shown = matches!(wallpaper::picture(), Picture::Aurora(_));
        match key {
            "aurora_color" => shown || theme::aurora(),
            "aurora_time" => shown,
            _ => true,
        }
    }

    fn add(&mut self, value: &str, name: &str) {
        if let Some(choice) = self.choices.get_mut(self.count) {
            *choice = (Text::from(value), Text::from(name));
            self.count += 1;
        }
    }

    /// Does something instead of changing a setting.
    fn acts(&self) -> bool {
        self.key == "open" || self.key == "ntp_sync" || self.lists_sounds()
    }

    /// Whether the choices are sounds. A click on the name plays one, and a click on the dot before
    /// it turns it on or off.
    fn lists_sounds(&self) -> bool {
        self.key == "sounds_off"
    }

    /// Value of a slider.
    fn level(&self, all: &str, slider: &Slider) -> i32 {
        let value = settings::get(all, self.key).and_then(|value| value.parse().ok());
        value
            .unwrap_or(slider.standard)
            .clamp(slider.min, slider.max)
    }

    /// Value of a slider at a point.
    fn level_at(&self, slider: &Slider, x: i32) -> i32 {
        let way = self.track().w - KNOB;
        let x = (x - LEFT - KNOB / 2).clamp(0, way);
        slider.min + (x * (slider.max - slider.min) + way / 2) / way
    }

    fn track(&self) -> Rect {
        Rect::new(LEFT, self.y + 24, self.width - VALUE - 8, 30)
    }

    /// The number right of the slider, which a click lets the user type.
    fn value_area(&self) -> Rect {
        let track = self.track();
        Rect::new(LEFT + self.width - VALUE, track.y, VALUE, track.h)
    }

    /// The button above the slider that gives back the default value.
    fn reset_area(&self) -> Rect {
        let text = tr("Default", "Domyślne");
        let width = font::TEXT.width(text) + 20;
        Rect::new(LEFT + self.width - width, self.y - 4, width, 24)
    }

    /// Number of the current value. The first one is used if nothing was chosen yet, and the count
    /// if another row has the value.
    fn chosen(&self, all: &str) -> usize {
        let mut value = Text::<32>::from(settings::get(all, self.key).unwrap_or(""));
        match self.key {
            "sounds" => value = settings::sounds(all),
            "accent" => return theme::scheme(),
            "aurora_color" => return theme::aurora_color(),
            "sounds_off" => return self.count,
            // The number behind it only says when it was chosen.
            "picture" if value.starts_with("file") => value = Text::from("file"),
            "lang" => return usize::from(i18n::polish()),
            "game" => return usize::from(settings::game_mode(all) || game_mode_active()),
            _ => {}
        }
        let choices = self.choices[..self.count].iter();
        let found = choices.map(|c| c.0).position(|c| c == value);
        // Two rows share this one, and only one of them has the value.
        let other = self.key == "cursor" && !(value.is_empty() && &*self.choices[0].0 == "0");
        found.unwrap_or(if other { self.count } else { 0 })
    }

    /// Whether this row edits a text value with a [`Field`].
    fn is_text(&self) -> bool {
        self.key == "ntp_server"
    }

    fn field_area(&self) -> Rect {
        Rect::new(
            LEFT,
            self.y + 24,
            (self.width - 110).max(160),
            field::HEIGHT,
        )
    }

    fn save_area(&self) -> Rect {
        let f = self.field_area();
        Rect::new(f.x + f.w + 10, f.y, 100, f.h)
    }

    /// Place of a choice.
    fn area(&self, choice: usize) -> Rect {
        if self.is_text() {
            return self.field_area();
        }
        if self.key == "ntp_sync" {
            let width = (self.width / 2).min(190);
            return Rect::new(LEFT, self.y + 24, width, self.choice_height());
        }
        let mut columns = match self.count {
            5.. if self.key == "sounds" || self.lists_sounds() || self.key == "tz" => 3,
            6.. => 5,
            _ => self.count.max(1),
        };
        if !matches!(self.key, "accent" | "aurora_color" | "theme" | "picture") && self.count > 1 {
            let pad = if self.lists_sounds() { DOT + 20 } else { 22 };
            let widest = self.choices[..self.count]
                .iter()
                .map(|(_, name)| font::TEXT.width(name) + pad)
                .max()
                .unwrap_or(80);
            let fit = ((self.width + GAP) / (widest.min(220) + GAP)).max(1) as usize;
            columns = columns.min(fit);
        }
        let step = (self.width + GAP) / columns as i32;
        let height = self.choice_height();
        let x = LEFT + (choice % columns) as i32 * step;
        let y = self.y + 24 + (choice / columns) as i32 * (height + GAP);
        Rect::new(x, y, step - GAP, height)
    }

    fn choice_height(&self) -> i32 {
        match self.key {
            "accent" | "aurora_color" => 62,
            "theme" | "picture" => 118,
            "tz" => 38,
            _ => 34,
        }
    }

    /// Where the next row starts.
    fn end(&self) -> i32 {
        let last = self.area(self.count.max(1) - 1);
        last.y + last.h + 20
    }

    fn contains(&self, x: i32, y: i32) -> bool {
        let slider = [self.track(), self.value_area(), self.reset_area()];
        (self.is_text() && (self.field_area().contains(x, y) || self.save_area().contains(x, y)))
            || (self.slider.is_some_and(|s| s.known) && self.reset_area().contains(x, y))
            || (self.slider.is_some() && slider[..2].iter().any(|area| area.contains(x, y)))
            || (0..self.count).any(|choice| self.area(choice).contains(x, y))
    }

    fn choose(&self, value: &str) -> Result<()> {
        if self.key == "open" {
            return client::open_path(0, value);
        }
        let mut new = settings::set(&settings::load(), self.key, value);
        if self.key == "theme" {
            // A theme brings its color and its wallpaper, which can be changed afterwards.
            let (accent, picture) = match value {
                "aurora" => (theme::AURORA_SCHEMES[theme::aurora_color()], "aurora"),
                _ => (0, "night"),
            };
            new = settings::set(&new, "accent", DIGITS[accent]);
            new = settings::set(&new, "picture", picture);
        }
        if self.key == "aurora_color" && theme::aurora() {
            let color = DIGITS.iter().position(|digit| *digit == value).unwrap_or(0);
            new = settings::set(&new, "accent", DIGITS[theme::AURORA_SCHEMES[color]]);
        }
        settings::save(&new)?;
        if self.key == "vol" {
            // Nothing on the screen changes, so only the sounds must know.
            sound::settings_changed();
        } else {
            settings::load();
            client::settings_changed()?;
        }
        if matches!(self.key, "sounds" | "vol") {
            sound::play(Sound::Notice);
        }
        Ok(())
    }

    /// `typing`: the number that is being typed instead of the one of the slider.
    fn draw_slider(
        &self,
        canvas: &mut Canvas,
        slider: &Slider,
        level: i32,
        typing: Option<&Field>,
    ) {
        let area = self.track();
        let way = (area.w - KNOB) * (level - slider.min) / (slider.max - slider.min);
        let line = Rect::new(area.x, area.y + area.h / 2 - 3, area.w, 6);
        canvas.rounded(line, 3, PANEL_ALT, 255);
        let filled = Rect::new(line.x, line.y, way + KNOB / 2, line.h);
        canvas.rounded(filled, 3, ACCENT, 255);
        let knob = Rect::new(area.x + way, area.y + (area.h - KNOB) / 2, KNOB, KNOB);
        canvas.rounded(knob, KNOB / 2, TEXT, 255);
        let value = self.value_area();
        match typing {
            Some(field) => field.draw(canvas, value, true, ""),
            None => {
                let mut text = Text::<24>::default();
                let _ = write!(text, "{level}{}", slider.unit);
                let x = value.x + value.w - font::TEXT.width(&text);
                canvas.text(&font::TEXT, x, area.y + 7, &text, TEXT);
                // A line under it says that it can be clicked and typed.
                let line = Rect::new(x, area.y + 25, value.x + value.w - x, 1);
                canvas.fill(line, BORDER);
            }
        }
        if slider.known {
            // The default above the slider, and the button that gives it back.
            let button = self.reset_area();
            let same = level == slider.standard;
            canvas.rounded(button, 6, if same { PANEL } else { PANEL_ALT }, 255);
            canvas.outline(button, 6, if same { BORDER } else { ACCENT });
            let name = tr("Default", "Domyślne");
            canvas.text_centered(&font::TEXT, button, name, if same { MUTED } else { TEXT });
            let mut text = Text::<40>::default();
            let label = tr("Default:", "Domyślnie:");
            let _ = write!(text, "{label} {}{}", slider.standard, slider.unit);
            let x = button.x - 10 - font::TEXT.width(&text);
            canvas.text(&font::TEXT, x, self.y, &text, MUTED);
        }
    }

    /// `level` is the value of a slider that is being dragged, or the last sound that was tested.
    fn draw(
        &self,
        canvas: &mut Canvas,
        all: &str,
        active: bool,
        level: Option<i32>,
        typing: Option<&Field>,
        last_sync: Option<ClockPacket>,
    ) {
        let color = if active { ACCENT_AMBER } else { MUTED };
        canvas.text(&font::BOLD, LEFT, self.y, pages::local(self.title), color);
        if self.is_text() {
            let field_rect = self.field_area();
            match typing {
                Some(field) => field.draw(canvas, field_rect, true, settings::DEFAULT_NTP_SERVER),
                None => <Field>::new(settings::ntp_server(all), None).draw(
                    canvas,
                    field_rect,
                    false,
                    settings::DEFAULT_NTP_SERVER,
                ),
            }
            let save = self.save_area();
            let editing = typing.is_some();
            canvas.rounded(save, 8, if editing { ACCENT } else { PANEL_ALT }, 255);
            if !editing {
                canvas.outline(save, 8, if active { ACCENT } else { BORDER });
            }
            canvas.text_centered(
                &font::TEXT,
                save,
                tr("Save", "Zapisz"),
                if editing { BG } else { TEXT },
            );
            return;
        }
        if let Some(slider) = &self.slider {
            let level = level.unwrap_or(self.level(all, slider));
            return self.draw_slider(canvas, slider, level, typing);
        }
        let silent = settings::get(all, "sounds_off").unwrap_or("");
        let chosen = match level {
            Some(tested) => tested as usize,
            None => self.chosen(all),
        };
        for (i, (_, name)) in self.choices[..self.count].iter().enumerate() {
            let area = self.area(i);
            let filled = if self.key == "open" || self.key == "ntp_sync" {
                active
            } else {
                i == chosen
            };
            canvas.rounded(area, 8, if filled { PANEL_ALT } else { PANEL }, 255);
            canvas.outline(area, 8, if filled { ACCENT } else { BORDER });
            let mut place = area;
            let mut color = TEXT;
            if self.lists_sounds() {
                // A dot that is lit while the sound is on.
                let found = Sound::ALL.iter().find(|s| *s.1 == *self.choices[i].0);
                let on = found.is_none_or(|sound| sound::is_on(silent, sound.0));
                let dot = Rect::new(area.x + 11, area.y + area.h / 2 - 5, 10, 10);
                if on {
                    canvas.rounded(dot, 5, ACCENT, 255);
                } else {
                    canvas.outline(dot, 5, MUTED);
                    color = MUTED;
                }
                place = Rect::new(area.x + DOT, area.y, area.w - DOT - 4, area.h);
            }
            if matches!(self.key, "accent" | "aurora_color") {
                let dot = Rect::new(area.x + area.w / 2 - 12, area.y + 10, 24, 24);
                // One bit off, because the canvas replaces exact accent colors.
                let color = match self.key {
                    "accent" => SCHEMES[i].primary,
                    _ => aurora::recolor(0x008A_5CF0, i),
                };
                canvas.rounded(dot, 12, color ^ 1, 255);
                place = Rect::new(area.x, area.y + 40, area.w, 18);
            }
            if matches!(self.key, "theme" | "picture") {
                let preview = Rect::new(area.x + 5, area.y + 5, area.w - 10, 84);
                draw_preview(
                    canvas,
                    preview,
                    &self.choices[i].0,
                    all,
                    self.key == "theme",
                );
                place = Rect::new(area.x, area.y + 94, area.w, 18);
            }
            canvas.text_centered(&font::TEXT, place, name, color);
            if self.key == "ntp_sync" {
                let x = area.x + area.w + 14;
                let label = tr("Last synced:", "Ostatnia synchronizacja:");
                canvas.text(&font::TEXT, x, area.y, label, MUTED);
                let mut stamp = Text::<40>::default();
                let tz = settings::timezone(all);
                match last_sync {
                    Some(t) => {
                        let local = settings::local_time(t, tz);
                        let tz_name = settings::tz_label(t, tz);
                        let _ = write!(
                            stamp,
                            "{:04}-{:02}-{:02} {:02}:{:02}:{:02} {}",
                            local.year,
                            local.month,
                            local.day,
                            local.hour,
                            local.minute,
                            local.second,
                            &*tz_name
                        );
                    }
                    None => stamp.push_str(tr("Never", "Nigdy")),
                }
                canvas.text(&font::TEXT, x, area.y + 17, &stamp, TEXT);
            }
        }
    }
}

/// Turns a sound on or off, and plays it if it is on now.
fn switch_sound(name: &str) -> Result<()> {
    let all = settings::load();
    let silent = settings::get(&all, "sounds_off").unwrap_or("");
    let others = silent
        .split(',')
        .filter(|other| !other.is_empty() && *other != name);
    let mut new = Text::<256>::default();
    let was_on = !silent.split(',').any(|other| other == name);
    for other in others.chain(was_on.then_some(name)) {
        if !new.is_empty() {
            new.push(',');
        }
        new.push_str(other);
    }
    settings::save(&settings::set(&all, "sounds_off", &new))?;
    sound::settings_changed();
    let found = Sound::ALL.iter().find(|sound| sound.1 == name);
    if let Some((sound, _)) = found.filter(|_| !was_on) {
        sound::play(*sound);
    }
    Ok(())
}

/// Small picture of a wallpaper, and for a theme of a window and the dock in front of it.
fn draw_preview(canvas: &mut Canvas, area: Rect, value: &str, all: &str, with_window: bool) {
    let clip = canvas.clip();
    canvas.set_clip(clip.intersect(area));
    let aurora = value == "aurora";
    let picture = match value {
        "aurora" | "curtains" => Picture::Aurora(wallpaper::look(all, value == "curtains")),
        "file" => Picture::File(0),
        _ => Picture::Night,
    };
    picture.draw(canvas, area);
    if with_window {
        let outer = Rect::new(area.x + area.w / 2 - 50, area.y + 12, 100, 50);
        let dock = Rect::new(area.x + 6, area.y + area.h - 15, 56, 11);
        // Fixed colors, because this is not always the theme that is used now.
        if aurora {
            for (part, radius) in [(outer, 5), (dock, 4)] {
                canvas.rounded(part, radius, theme::tinted(0x0026_1B55), 140);
                glass::shine(canvas, part, radius, 230);
                glass::rim(canvas, part, radius);
            }
            let buttons = Rect::new(outer.x + outer.w - 25, outer.y + 3, 20, 6);
            canvas.rounded(buttons, 2, theme::tinted(0x006A_52C8), 255);
            canvas.outline(buttons, 2, theme::tinted(0x00D8_CCFF));
            let content = Rect::new(outer.x + 4, outer.y + 12, outer.w - 8, outer.h - 16);
            canvas.fill(content, theme::tinted(0x001A_1239));
        } else {
            canvas.fill(outer, 0x0046_5370);
            let bar = Rect::new(outer.x + 1, outer.y + 1, outer.w - 2, 10);
            canvas.fill(bar, 0x002C_364E);
            canvas.fill(Rect::new(bar.x + 4, bar.y + 4, 26, 2), 0x00FF_FFFF);
            canvas.fill(Rect::new(bar.x + bar.w - 22, bar.y, 21, 7), 0x0046_5370);
            let content = Rect::new(outer.x + 1, outer.y + 11, outer.w - 2, outer.h - 12);
            canvas.fill(content, 0x0013_1927);
            canvas.rounded(dock, 4, 0x001B_2337, 255);
            canvas.outline(dock, 4, 0x00F4_B41B);
        }
        let color = match aurora {
            true => SCHEMES[theme::AURORA_SCHEMES[theme::aurora_color()]].primary ^ 1,
            false => 0x00F4_B41B,
        };
        let line = Rect::new(outer.x + 12, outer.y + 20, 34, 4);
        canvas.rounded(line, 2, color, 255);
        let line = Rect::new(line.x, line.y + 10, 62, 4);
        canvas.rounded(line, 2, 0x0090_98B0, 255);
    }
    canvas.set_clip(clip);
}

/// Changes the volume at once, before it is saved.
fn set_volume(volume: i32) {
    let mut request = AudioPacket::EMPTY;
    request.volume = volume as u8;
    if let Ok(audio) = service_lookup(SVC_AUDIO) {
        let _ = port_call(audio, &pack_msg(MSG_AUDIO_SET_VOL, &request));
    }
}

/// Everything that can be changed on a page, moved up by `scrolled` pixels.
fn rows<'a>(
    bar: &Sidebar<'a>,
    width: i32,
    scrolled: i32,
    defaults: &str,
) -> [Option<Row<'a>>; MAX_ROWS] {
    let mut rows = [None; MAX_ROWS];
    let width = (width - LEFT - 24).min(WIDEST);
    let mut y = TOP - scrolled;
    let entries = pages::visible(bar.pages, bar.page()).filter(|entry| Row::useful(entry.0));
    for (row, (key, text)) in rows.iter_mut().zip(entries) {
        let new = Row::new(key, text, y, width, defaults);
        y = new.end();
        *row = Some(new);
    }
    rows
}

/// A page that is drawn by its own code. There is no heap, and only one lives at a time.
#[allow(clippy::large_enum_variant)]
enum Special {
    Accounts(accounts::Page),
    Network(network::Page),
    Guardian(guardian::Page),
}

impl Special {
    fn for_page(title: &str) -> Option<Self> {
        if pages::same(title, accounts::TITLE) {
            Some(Self::Accounts(accounts::Page::new()))
        } else if pages::same(title, network::TITLE) {
            Some(Self::Network(network::Page::new()))
        } else if pages::same(title, guardian::TITLE) {
            Some(Self::Guardian(guardian::Page::new()))
        } else {
            None
        }
    }

    fn typing(&self) -> bool {
        match self {
            Self::Accounts(page) => page.typing(),
            Self::Network(page) => page.typing(),
            Self::Guardian(_) => false,
        }
    }

    fn clickable(&self, area: Rect, x: i32, y: i32) -> bool {
        match self {
            Self::Accounts(page) => page.clickable(area, x, y),
            Self::Network(page) => page.clickable(area, x, y),
            Self::Guardian(page) => page.clickable(area, x, y),
        }
    }

    fn handle(&mut self, event: Event, area: Rect) {
        match self {
            Self::Accounts(page) => page.handle(event, area),
            Self::Network(page) => page.handle(event, area),
            Self::Guardian(page) => page.handle(event, area),
        }
    }

    fn hint(&self) -> (&str, u32) {
        match self {
            Self::Accounts(page) => page.hint(),
            Self::Network(page) => page.hint(),
            Self::Guardian(page) => page.hint(),
        }
    }

    fn draw(&mut self, canvas: &mut Canvas, area: Rect) {
        match self {
            Self::Accounts(page) => page.draw(canvas, area),
            Self::Network(page) => {
                page.refresh();
                page.draw(canvas, area);
            }
            Self::Guardian(page) => {
                page.refresh();
                page.draw(canvas, area);
            }
        }
    }
}

fn game_mode_active() -> bool {
    let Ok(port) = service_lookup(SVC_DESKTOP) else {
        return false;
    };
    let Ok(reply) = port_call(port, &IpcMessage::new(MSG_DESKTOP_GAME_STATE)) else {
        return false;
    };
    unpack_msg::<DesktopPacket>(&reply).is_some_and(|pkt| pkt.arg & 1 != 0)
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    let wanted = Window::argument().unwrap_or_default();
    let mut window =
        match Window::with_side("Settings", WIDTH as usize, HEIGHT as usize, sidebar::WIDTH) {
            Ok(window) => window,
            Err(code) => {
                println!("No window: error {code}");
                return 1;
            }
        };
    let text: Text<8192> = pages::load(pages::SETTINGS, include_str!("pages.txt"));
    let defaults = settings::defaults();
    let mut bar = Sidebar {
        pages: &text,
        // Some pages need a device.
        shown: |text, page| {
            let needs = pages::property(text, page, "needs");
            needs.is_none_or(|service| service_lookup(service).is_ok())
        },
        selected: 0,
        height: window.canvas().height(),
        scrolled: 0,
    };
    let found = bar.titles().position(|page| pages::same(page, &wanted));
    bar.selected = found.unwrap_or(0);
    bar.follow();
    // The bar of the list of pages.
    let mut list_bar = ScrollBar::default();
    let (mut active, mut saved) = (0, true);
    let mut all = settings::load();
    let mut rows = rows(&bar, window.canvas().width(), 0, &defaults);
    // The number of the active slider while it is typed.
    let mut typing: Option<Field> = None;
    // Pixels of the page above the window, and the bar that shows them.
    let (mut scrolled, mut scroll_bar) = (0, ScrollBar::default());
    // The active row must be visible after Up and Down.
    let mut follow = false;
    // Value of the active slider while it is dragged.
    let mut level = None;
    // Last sound that was tested.
    let mut tested = 0;
    // Last volume given to the driver.
    let mut sent_volume = None;
    // The page with the accounts, the network or Guardian, while it is shown.
    let mut special: Option<Special> = None;
    let mut ntp_notice: Option<(Text<80>, u32)> = None;
    loop {
        let last_sync = last_clock_sync();
        bar.height = window.canvas().height();
        if special.is_none() {
            special = Special::for_page(bar.page());
        }
        if let Some(page) = &mut special {
            let (width, height) = (window.canvas().width(), window.canvas().height());
            let area = Rect::new(
                LEFT,
                TOP,
                (width - LEFT - 24).min(WIDEST),
                height - TOP - 44,
            );
            {
                let mut canvas = window.canvas();
                canvas.fill(canvas.clip(), BG);
                bar.draw(&mut canvas, list_bar.held());
                canvas.text(&font::TITLE, LEFT, 18, pages::local(bar.page()), TEXT);
                page.draw(&mut canvas, area);
                let (hint, color) = page.hint();
                canvas.text_wrapped(
                    &font::TEXT,
                    Rect::new(LEFT, height - 28, width - LEFT - 12, 24),
                    hint,
                    color,
                    Align::Left,
                );
            }
            window.present();
            let event = window.event_over(1000, |x, y| {
                Pointer::hand(bar.hit(x, y).is_some() || page.clickable(area, x, y))
            });
            let Some(event) = event else { continue };
            if let Some(first) = list_bar.react(&event, &bar.view()) {
                bar.scrolled = first;
                continue;
            }
            let mut next = bar.selected;
            match event {
                Event::Key(KeyCode::Tab, _) if !page.typing() => next = (next + 1) % bar.count(),
                Event::Key(KeyCode::Esc, _) if !page.typing() => return 0,
                Event::Click { x, y, .. } if bar.hit(x, y).is_some() => {
                    next = bar.hit(x, y).unwrap_or(next)
                }
                Event::Scroll(steps) if window.place.0 < sidebar::WIDTH => {
                    bar.scroll(-40 * i32::from(steps));
                }
                event => page.handle(event, area),
            }
            if next != bar.selected {
                (bar.selected, active, saved, scrolled) = (next, 0, true, 0);
                bar.follow();
                special = None;
            }
            continue;
        }
        // The disk would be too slow for every movement.
        let (width, height) = (window.canvas().width(), window.canvas().height());
        let view = page_view(&bar, width, height, scrolled);
        scrolled = scrolled.clamp(0, view.last());
        if follow && let Some(row) = self::rows(&bar, width, 0, &defaults)[active] {
            // Rows start at `TOP` when nothing is scrolled.
            let (top, end) = (row.y - TOP, row.end() - TOP);
            if top < scrolled {
                scrolled = top;
            } else if end > scrolled + view.visible {
                scrolled = (end - view.visible).min(top);
            }
            follow = false;
        }
        let view = View {
            first: scrolled,
            ..view
        };
        if level.is_none() {
            all = settings::load();
            rows = self::rows(&bar, width, scrolled, &defaults);
        }
        let row = rows[active];
        let test = row.is_some_and(|row| row.lists_sounds());
        tested = tested.min(row.map_or(0, |row| row.count.max(1) - 1));
        // A sound is turned on or off instead of played.
        let mut switch = false;
        let shown = if test { Some(tested as i32) } else { level };
        draw(
            &mut window.canvas(),
            &bar,
            &rows,
            &all,
            (active, shown, typing.as_ref()),
            (saved, last_sync, ntp_notice.as_ref()),
            (&view, scroll_bar.held(), list_bar.held()),
        );
        window.present();
        let count = rows.iter().flatten().count();
        let choices = row.map_or(0, |row| row.count);
        let chosen = match row {
            _ if test => tested,
            Some(row) => row.chosen(&all),
            None => 0,
        };
        let acts = row.is_some_and(|row| row.acts());
        let slider = row.and_then(|row| Some((row, row.slider?)));
        // New value of the active slider.
        let mut new = None;
        let mut page = bar.selected;
        let event = window.event_over(1000, |x, y| {
            let mut rows = rows.iter().flatten();
            let on_rows = rows.any(|row| row.contains(x, y)) && page_area(&view).contains(x, y);
            Pointer::hand(bar.hit(x, y).is_some() || on_rows)
        });
        if level.is_none()
            && let Some(event) = &event
            && let Some(first) = list_bar.react(event, &bar.view())
        {
            bar.scrolled = first;
            continue;
        }
        if level.is_none()
            && let Some(event) = &event
            && let Some(first) = scroll_bar.react(event, &view)
        {
            scrolled = first;
            continue;
        }
        // While a text setting (such as the NTP server) is typed, keys and its Save button go to it.
        if let (Some(field), Some(text_row)) = (&mut typing, row.filter(|r| r.is_text())) {
            let mut commit = false;
            match &event {
                Some(Event::Key(KeyCode::Enter, _)) => commit = true,
                Some(Event::Key(KeyCode::Esc, _)) => {
                    typing = None;
                    continue;
                }
                Some(Event::Key(key, letter)) => {
                    field.key(*key, *letter);
                    continue;
                }
                Some(Event::Click { x, y, .. }) if text_row.save_area().contains(*x, *y) => {
                    commit = true;
                }
                Some(Event::Click { x, y, .. }) if text_row.field_area().contains(*x, *y) => {
                    continue;
                }
                _ => {}
            }
            if commit {
                let raw = field.text.trim();
                let addr = if raw.is_empty() {
                    settings::DEFAULT_NTP_SERVER
                } else {
                    raw
                };
                saved = text_row.choose(addr).is_ok();
                if saved {
                    ntp_notice = Some((
                        Text::from(tr("Server address saved.", "Zapisano adres serwera.")),
                        OK_GREEN,
                    ));
                }
                typing = None;
                continue;
            }
        }
        // While a number is typed, keys belong to it.
        if let (Some(field), Some(Event::Key(key, letter)), Some((_, slider))) =
            (&mut typing, &event, slider)
        {
            match key {
                KeyCode::Enter => {
                    let number = field.text.trim().parse::<i32>().ok();
                    new = number.map(|n| n.clamp(slider.min, slider.max));
                    typing = None;
                    if new.is_none() {
                        sound::play(Sound::Exclamation);
                    }
                }
                KeyCode::Esc => typing = None,
                _ => {
                    field.key(*key, *letter);
                }
            }
            if new.is_none() {
                continue;
            }
        }
        if typing.is_some() && matches!(event, Some(Event::Click { .. })) {
            typing = None;
        }
        let choice = match event {
            _ if new.is_some() => None,
            Some(Event::Key(key, letter)) => match key {
                KeyCode::Tab => {
                    page = (page + 1) % bar.count();
                    None
                }
                KeyCode::Up => {
                    (active, follow) = (active.saturating_sub(1), true);
                    None
                }
                KeyCode::Down => {
                    (active, follow) = ((active + 1).min(count.max(1) - 1), true);
                    None
                }
                KeyCode::PageUp | KeyCode::PageDown => {
                    let step = if key == KeyCode::PageUp { -1 } else { 1 } * view.visible;
                    scrolled = (scrolled + step).clamp(0, view.last());
                    None
                }
                KeyCode::Left | KeyCode::Right if slider.is_some() => {
                    new = slider.map(|(row, slider)| {
                        let step = ((slider.max - slider.min) / 20).max(1);
                        let step = if key == KeyCode::Left { -step } else { step };
                        (row.level(&all, &slider) + step).clamp(slider.min, slider.max)
                    });
                    None
                }
                // Only Enter and Space do something with a sound.
                KeyCode::Left | KeyCode::Right if test => {
                    let step = if key == KeyCode::Left { choices - 1 } else { 1 };
                    tested = (tested + step) % choices.max(1);
                    None
                }
                KeyCode::Left if choices > 1 => Some((chosen + choices - 1) % choices),
                KeyCode::Right if choices > 1 && chosen == choices => Some(0),
                KeyCode::Right if choices > 1 => Some((chosen + 1) % choices),
                KeyCode::Enter if acts && choices > 0 => Some(chosen),
                // Enter on a slider lets the number be typed; on a text row edits the field.
                KeyCode::Enter if row.is_some_and(|r| r.is_text()) => {
                    typing = Some(Field::new(settings::ntp_server(&all), Some(SERVER_CHARS)));
                    None
                }
                KeyCode::Enter if slider.is_some() => {
                    typing = slider.map(|(row, slider)| typed(row.level(&all, &slider)));
                    None
                }
                KeyCode::Char if test && letter == ' ' => {
                    switch = true;
                    Some(chosen)
                }
                KeyCode::Esc => return 0,
                _ => None,
            },
            Some(Event::Scroll(steps)) if window.place.0 < sidebar::WIDTH => {
                bar.scroll(-40 * i32::from(steps));
                None
            }
            Some(Event::Scroll(steps)) => {
                scrolled = (scrolled - 40 * i32::from(steps)).clamp(0, view.last());
                None
            }
            // Rows hidden above or below the page do not take clicks.
            Some(Event::Click { x, y, .. }) if x >= LEFT && !page_area(&view).contains(x, y) => {
                None
            }
            Some(Event::Click { x, y, .. }) => {
                page = bar.hit(x, y).unwrap_or(page);
                for (i, row) in rows.iter().flatten().enumerate() {
                    if row.is_text()
                        && (row.field_area().contains(x, y) || row.save_area().contains(x, y))
                    {
                        active = i;
                        typing = Some(Field::new(settings::ntp_server(&all), Some(SERVER_CHARS)));
                        continue;
                    }
                    let Some(slider) = &row.slider else { continue };
                    if row.track().contains(x, y) {
                        // A click alone is a change too, even if no release follows (touchpads).
                        (active, level) = (i, Some(row.level_at(slider, x)));
                        new = level;
                    } else if row.value_area().contains(x, y) {
                        active = i;
                        typing = Some(typed(row.level(&all, slider)));
                    } else if slider.known && row.reset_area().contains(x, y) {
                        active = i;
                        new = Some(slider.standard);
                    }
                }
                rows.iter().flatten().enumerate().find_map(|(i, row)| {
                    let hit = (0..row.count).find(|c| row.area(*c).contains(x, y))?;
                    active = i;
                    switch = row.lists_sounds() && x < row.area(hit).x + DOT;
                    Some(hit)
                })
            }
            Some(Event::Drag { x, .. }) if level.is_some() => {
                level = slider.map(|(row, slider)| row.level_at(&slider, x));
                None
            }
            Some(Event::Release { .. }) => {
                new = level.take();
                None
            }
            _ => None,
        };
        if page != bar.selected {
            (bar.selected, active, saved, scrolled) = (page, 0, true, 0);
            bar.follow();
            (level, typing, ntp_notice) = (None, None, None);
            continue;
        }
        if matches!(event, Some(Event::Key(..) | Event::Click { .. })) {
            ntp_notice = None;
        }
        let Some(row) = rows[active] else { continue };
        // Only real changes reach the driver, so that a click changes the volume once.
        if let Some(volume) = level.or(new).filter(|_| row.key == "vol")
            && sent_volume != Some(volume)
        {
            set_volume(volume);
            sent_volume = Some(volume);
        }
        let mut value = choice.map(|choice| row.choices[choice].0);
        // The row that was clicked may be another one than the active one before.
        if let Some(new) = new
            && row
                .slider
                .is_none_or(|slider| new != row.level(&all, &slider))
        {
            let mut text = Text::default();
            let _ = write!(text, "{new}");
            value = Some(text);
        }
        if let Some(value) = value {
            if row.key == "ntp_sync" {
                let busy = Some((
                    Text::from(tr("Synchronizing...", "Synchronizuję...")),
                    MUTED,
                ));
                draw(
                    &mut window.canvas(),
                    &bar,
                    &rows,
                    &all,
                    (active, shown, typing.as_ref()),
                    (true, last_sync, busy.as_ref()),
                    (&view, scroll_bar.held(), list_bar.held()),
                );
                window.present();
                let server = settings::ntp_server(&all);
                match ntp::sync(server) {
                    Ok(_) => {
                        let mut msg = Text::<80>::default();
                        let _ = write!(
                            msg,
                            "{} {server}.",
                            tr("Synchronized with", "Zsynchronizowano z")
                        );
                        ntp_notice = Some((msg, OK_GREEN));
                        let _ = client::settings_changed();
                    }
                    Err(errno::ENETUNREACH) => {
                        ntp_notice = Some((
                            Text::from(tr("Network is unreachable.", "Sieć jest niedostępna.")),
                            WARN_RED,
                        ));
                        sound::play(Sound::Exclamation);
                    }
                    Err(errno::ETIMEDOUT) => {
                        ntp_notice = Some((
                            Text::from(tr(
                                "No answer from time server.",
                                "Serwer czasu nie odpowiedział.",
                            )),
                            WARN_RED,
                        ));
                        sound::play(Sound::Exclamation);
                    }
                    Err(_) => {
                        ntp_notice = Some((
                            Text::from(tr(
                                "Synchronization failed.",
                                "Synchronizacja nie powiodła się.",
                            )),
                            WARN_RED,
                        ));
                        sound::play(Sound::Exclamation);
                    }
                }
                saved = true;
                continue;
            }
            saved = match row.lists_sounds() {
                true => {
                    tested = choice.unwrap_or(0);
                    let found = Sound::ALL.iter().find(|sound| *sound.1 == *value);
                    match found {
                        Some(sound) if !switch => {
                            sound::test(sound.0);
                            true
                        }
                        _ => switch_sound(&value).is_ok(),
                    }
                }
                false => row.choose(&value).is_ok(),
            };
            // The release after a click must not save the same value again.
            all = settings::load();
            if !saved {
                sound::play(Sound::Exclamation);
            }
        }
    }
}

/// A field with the number of a slider, to be typed over.
fn typed(level: i32) -> Field {
    let mut text = Text::<16>::default();
    let _ = write!(text, "{level}");
    Field::new(&text, Some("-0123456789"))
}

/// What part of the page fits into the window: rows from `TOP` to above the hint.
fn page_view(bar: &Sidebar, width: i32, height: i32, scrolled: i32) -> View {
    // Defaults do not change the height of rows.
    let rows = rows(bar, width, 0, "");
    let total = rows
        .iter()
        .flatten()
        .last()
        .map_or(0, |row| row.end() - TOP);
    let visible = (height - TOP - 44).max(1);
    View {
        area: Rect::new(width - scroll::WIDTH - 4, TOP, scroll::WIDTH, visible),
        total,
        visible,
        first: scrolled,
    }
}

/// Where rows are visible.
fn page_area(view: &View) -> Rect {
    Rect::new(
        sidebar::WIDTH,
        TOP - 6,
        view.area.x + view.area.w - sidebar::WIDTH,
        view.visible + 6,
    )
}

fn draw(
    canvas: &mut Canvas,
    bar: &Sidebar,
    rows: &[Option<Row>; MAX_ROWS],
    all: &str,
    (active, level, typing): (usize, Option<i32>, Option<&Field>),
    (saved, last_sync, ntp_notice): (bool, Option<ClockPacket>, Option<&(Text<80>, u32)>),
    (view, held, list_held): (&View, bool, bool),
) {
    canvas.fill(canvas.clip(), BG);
    bar.draw(canvas, list_held);
    canvas.text(&font::TITLE, LEFT, 18, pages::local(bar.page()), TEXT);
    let whole = canvas.clip();
    canvas.set_clip(page_area(view));
    for (i, row) in rows.iter().flatten().enumerate() {
        let active = i == active;
        let typing = typing.filter(|_| active);
        row.draw(
            canvas,
            all,
            active,
            level.filter(|_| active),
            typing,
            last_sync,
        );
    }
    canvas.set_clip(whole);
    view.draw(canvas, held);
    let hint_area = Rect::new(LEFT, canvas.height() - 28, canvas.width() - LEFT - 12, 24);
    if let Some((notice, color)) = ntp_notice {
        canvas.text_wrapped(&font::TEXT, hint_area, notice, *color, Align::Left);
        return;
    }
    let sounds = rows[active].is_some_and(|row| row.lists_sounds());
    let editing_text = typing.is_some() && rows[active].is_some_and(|row| row.is_text());
    let hint = match saved {
        true if editing_text => tr(
            "Type the server address   [Enter] Save   [Esc] Cancel",
            "Wpisz adres serwera   [Enter] Zapisz   [Esc] Anuluj",
        ),
        true if typing.is_some() => tr(
            "Type the number   [Enter] Save   [Esc] Cancel",
            "Wpisz liczbę   [Enter] Zapisz   [Esc] Anuluj",
        ),
        true if sounds => tr(
            "Name or [Enter]: listen   Dot or [Space]: on or off",
            "Nazwa lub [Enter]: posłuchaj   Kropka lub [Spacja]: włącz, wyłącz",
        ),
        true => tr(
            "[Tab] Page   [Up, Down] Setting   [Left, Right] Change",
            "[Tab] Strona   [Góra, Dół] Ustawienie   [Lewo, Prawo] Zmiana",
        ),
        false => tr(
            "This did not work. Is there a disk with /user?",
            "To się nie udało. Czy jest dysk z /user?",
        ),
    };
    canvas.text_wrapped(&font::TEXT, hint_area, hint, MUTED, Align::Left);
}
