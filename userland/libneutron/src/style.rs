//! CSS-like declarative styles and stylesheet parser for Neutron (`#![no_std]`).

use libdelta_ui::{
    ACCENT, ACCENT_AMBER, ACCENT_DIM, BG, BORDER, MUTED, OK_GREEN, PANEL, PANEL_ALT, TEXT, Text,
    WARN_RED,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Display {
    #[default]
    Flex,
    Grid,
    Block,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Direction {
    #[default]
    Column,
    Row,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Align {
    Start,
    Center,
    End,
    #[default]
    Stretch,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum FontSize {
    #[default]
    Text,
    Bold,
    Title,
    Mono,
}

/// Theme-aware or explicit RGB color (`0x00RRGGBB`).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Color {
    #[default]
    None,
    Bg,
    Panel,
    PanelAlt,
    Border,
    Text,
    Muted,
    Accent,
    AccentDim,
    AccentAmber,
    OkGreen,
    WarnRed,
    Rgb(u32),
}

impl Color {
    pub fn resolve(self) -> Option<u32> {
        match self {
            Self::None => None,
            Self::Bg => Some(BG),
            Self::Panel => Some(PANEL),
            Self::PanelAlt => Some(PANEL_ALT),
            Self::Border => Some(BORDER),
            Self::Text => Some(TEXT),
            Self::Muted => Some(MUTED),
            Self::Accent => Some(ACCENT),
            Self::AccentDim => Some(ACCENT_DIM),
            Self::AccentAmber => Some(ACCENT_AMBER),
            Self::OkGreen => Some(OK_GREEN),
            Self::WarnRed => Some(WARN_RED),
            Self::Rgb(c) => Some(c & 0x00FF_FFFF),
        }
    }
}

/// Visual and layout properties for a Neutron widget node.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Style {
    pub display: Display,
    pub direction: Direction,
    pub grid_columns: usize,
    pub padding: i32,
    pub margin: i32,
    pub gap: i32,
    pub width: i32,
    pub height: i32,
    pub flex_grow: i32,
    pub align_items: Align,
    pub background: Color,
    pub color: Color,
    pub border_color: Color,
    pub border_radius: i32,
    pub font: FontSize,
    pub transition_ms: u32,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            display: Display::Flex,
            direction: Direction::Column,
            grid_columns: 1,
            padding: 0,
            margin: 0,
            gap: 0,
            width: 0,
            height: 0,
            flex_grow: 0,
            align_items: Align::Stretch,
            background: Color::None,
            color: Color::Text,
            border_color: Color::None,
            border_radius: 0,
            font: FontSize::Text,
            transition_ms: 0,
        }
    }
}

/// Single CSS rule (`selector { decl; ... }`).
#[derive(Clone, Copy, Default)]
pub struct Rule {
    pub selector: Text<32>,
    pub style: Style,
    pub mask: u32,
}

const BIT_DISPLAY: u32 = 1 << 0;
const BIT_DIRECTION: u32 = 1 << 1;
const BIT_GRID_COLS: u32 = 1 << 2;
const BIT_PADDING: u32 = 1 << 3;
const BIT_MARGIN: u32 = 1 << 4;
const BIT_GAP: u32 = 1 << 5;
const BIT_WIDTH: u32 = 1 << 6;
const BIT_HEIGHT: u32 = 1 << 7;
const BIT_FLEX_GROW: u32 = 1 << 8;
const BIT_ALIGN: u32 = 1 << 9;
const BIT_BG: u32 = 1 << 10;
const BIT_COLOR: u32 = 1 << 11;
const BIT_BORDER_COLOR: u32 = 1 << 12;
const BIT_RADIUS: u32 = 1 << 13;
const BIT_FONT: u32 = 1 << 14;
const BIT_TRANSITION: u32 = 1 << 15;

pub const MAX_RULES: usize = 32;

/// Parsed CSS-like stylesheet stored without heap allocation.
#[derive(Clone, Copy)]
pub struct StyleSheet {
    rules: [Rule; MAX_RULES],
    count: usize,
}

impl Default for StyleSheet {
    fn default() -> Self {
        Self::new()
    }
}

impl StyleSheet {
    pub fn new() -> Self {
        Self {
            rules: [Rule::default(); MAX_RULES],
            count: 0,
        }
    }

    /// Parses a CSS-like stylesheet string into rules.
    pub fn parse(css: &str) -> Self {
        let mut sheet = Self::new();
        let mut rest = css;
        while let Some(open) = rest.find('{') {
            let selector_raw = strip_comments(rest[..open].trim());
            let after_open = &rest[open + 1..];
            let Some(close) = after_open.find('}') else {
                break;
            };
            let body = &after_open[..close];
            rest = &after_open[close + 1..];
            for sel in selector_raw.split(',') {
                let sel = sel.trim();
                if sel.is_empty() || sheet.count >= MAX_RULES {
                    continue;
                }
                let mut rule = Rule {
                    selector: Text::from(sel),
                    ..Rule::default()
                };
                parse_declarations(body, &mut rule);
                sheet.rules[sheet.count] = rule;
                sheet.count += 1;
            }
        }
        sheet
    }

    pub fn len(&self) -> usize {
        self.count
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Computes a [`Style`] by applying all rules matching any of `selectors` in declaration order.
    pub fn resolve(&self, base: Style, selectors: &[&str]) -> Style {
        let mut out = base;
        for rule in &self.rules[..self.count] {
            if selectors.iter().any(|s| *s == &*rule.selector) {
                apply_rule(&mut out, rule);
            }
        }
        out
    }
}

fn apply_rule(dst: &mut Style, rule: &Rule) {
    let m = rule.mask;
    if m & BIT_DISPLAY != 0 {
        dst.display = rule.style.display;
    }
    if m & BIT_DIRECTION != 0 {
        dst.direction = rule.style.direction;
    }
    if m & BIT_GRID_COLS != 0 {
        dst.grid_columns = rule.style.grid_columns;
    }
    if m & BIT_PADDING != 0 {
        dst.padding = rule.style.padding;
    }
    if m & BIT_MARGIN != 0 {
        dst.margin = rule.style.margin;
    }
    if m & BIT_GAP != 0 {
        dst.gap = rule.style.gap;
    }
    if m & BIT_WIDTH != 0 {
        dst.width = rule.style.width;
    }
    if m & BIT_HEIGHT != 0 {
        dst.height = rule.style.height;
    }
    if m & BIT_FLEX_GROW != 0 {
        dst.flex_grow = rule.style.flex_grow;
    }
    if m & BIT_ALIGN != 0 {
        dst.align_items = rule.style.align_items;
    }
    if m & BIT_BG != 0 {
        dst.background = rule.style.background;
    }
    if m & BIT_COLOR != 0 {
        dst.color = rule.style.color;
    }
    if m & BIT_BORDER_COLOR != 0 {
        dst.border_color = rule.style.border_color;
    }
    if m & BIT_RADIUS != 0 {
        dst.border_radius = rule.style.border_radius;
    }
    if m & BIT_FONT != 0 {
        dst.font = rule.style.font;
    }
    if m & BIT_TRANSITION != 0 {
        dst.transition_ms = rule.style.transition_ms;
    }
}

fn strip_comments(s: &str) -> &str {
    let mut out = s.trim();
    while let Some(rest) = out.strip_prefix("/*") {
        let Some(end) = rest.find("*/") else {
            return "";
        };
        out = rest[end + 2..].trim();
    }
    out
}

fn parse_declarations(body: &str, rule: &mut Rule) {
    for decl in body.split(';') {
        let decl = strip_comments(decl);
        let Some((key, val)) = decl.split_once(':') else {
            continue;
        };
        let key = key.trim();
        let val = val.trim();
        match key {
            "display" => {
                rule.style.display = match val {
                    "grid" => Display::Grid,
                    "block" => Display::Block,
                    _ => Display::Flex,
                };
                rule.mask |= BIT_DISPLAY;
            }
            "flex-direction" => {
                rule.style.direction = match val {
                    "row" => Direction::Row,
                    _ => Direction::Column,
                };
                rule.mask |= BIT_DIRECTION;
            }
            "grid-template-columns" => {
                if let Some(n) = parse_px(val) {
                    rule.style.grid_columns = (n as usize).max(1);
                    rule.mask |= BIT_GRID_COLS;
                }
            }
            "padding" => {
                if let Some(v) = parse_px(val) {
                    rule.style.padding = v;
                    rule.mask |= BIT_PADDING;
                }
            }
            "margin" => {
                if let Some(v) = parse_px(val) {
                    rule.style.margin = v;
                    rule.mask |= BIT_MARGIN;
                }
            }
            "gap" => {
                if let Some(v) = parse_px(val) {
                    rule.style.gap = v;
                    rule.mask |= BIT_GAP;
                }
            }
            "width" => {
                if let Some(v) = parse_px(val) {
                    rule.style.width = v;
                    rule.mask |= BIT_WIDTH;
                }
            }
            "height" => {
                if let Some(v) = parse_px(val) {
                    rule.style.height = v;
                    rule.mask |= BIT_HEIGHT;
                }
            }
            "flex-grow" | "flex" => {
                if let Some(v) = parse_px(val) {
                    rule.style.flex_grow = v.max(0);
                    rule.mask |= BIT_FLEX_GROW;
                }
            }
            "align-items" | "text-align" => {
                rule.style.align_items = match val {
                    "start" | "left" => Align::Start,
                    "center" => Align::Center,
                    "end" | "right" => Align::End,
                    _ => Align::Stretch,
                };
                rule.mask |= BIT_ALIGN;
            }
            "background" | "background-color" => {
                if let Some(c) = parse_color(val) {
                    rule.style.background = c;
                    rule.mask |= BIT_BG;
                }
            }
            "color" => {
                if let Some(c) = parse_color(val) {
                    rule.style.color = c;
                    rule.mask |= BIT_COLOR;
                }
            }
            "border-color" => {
                if let Some(c) = parse_color(val) {
                    rule.style.border_color = c;
                    rule.mask |= BIT_BORDER_COLOR;
                }
            }
            "border-radius" => {
                if let Some(v) = parse_px(val) {
                    rule.style.border_radius = v.max(0);
                    rule.mask |= BIT_RADIUS;
                }
            }
            "font-size" | "font" => {
                rule.style.font = match val {
                    "title" | "large" => FontSize::Title,
                    "bold" => FontSize::Bold,
                    "mono" => FontSize::Mono,
                    _ => FontSize::Text,
                };
                rule.mask |= BIT_FONT;
            }
            "transition" => {
                if let Some(ms) = parse_ms(val) {
                    rule.style.transition_ms = ms;
                    rule.mask |= BIT_TRANSITION;
                }
            }
            _ => {}
        }
    }
}

fn parse_px(val: &str) -> Option<i32> {
    let val = val.trim().strip_suffix("px").unwrap_or(val.trim());
    val.parse::<i32>().ok()
}

fn parse_ms(val: &str) -> Option<u32> {
    let val = val.trim();
    let val = val.strip_suffix("ms").unwrap_or(val);
    val.parse::<u32>().ok()
}

fn parse_color(val: &str) -> Option<Color> {
    match val.trim() {
        "none" | "transparent" => Some(Color::None),
        "var(--bg)" => Some(Color::Bg),
        "var(--panel)" => Some(Color::Panel),
        "var(--panel-alt)" => Some(Color::PanelAlt),
        "var(--border)" => Some(Color::Border),
        "var(--text)" => Some(Color::Text),
        "var(--muted)" => Some(Color::Muted),
        "var(--accent)" => Some(Color::Accent),
        "var(--accent-dim)" => Some(Color::AccentDim),
        "var(--accent-amber)" => Some(Color::AccentAmber),
        "var(--ok)" => Some(Color::OkGreen),
        "var(--warn)" => Some(Color::WarnRed),
        hex => {
            let hex = hex.strip_prefix('#')?;
            u32::from_str_radix(hex, 16).ok().map(Color::Rgb)
        }
    }
}

/// Linearly blends two `0x00RRGGBB` colors (`t` in `0..=255`).
pub fn lerp_color(a: u32, b: u32, t: u8) -> u32 {
    let t = u32::from(t);
    let inv = 255 - t;
    let r = (((a >> 16) & 0xFF) * inv + ((b >> 16) & 0xFF) * t) / 255;
    let g = (((a >> 8) & 0xFF) * inv + ((b >> 8) & 0xFF) * t) / 255;
    let bl = ((a & 0xFF) * inv + (b & 0xFF) * t) / 255;
    (r << 16) | (g << 8) | bl
}
