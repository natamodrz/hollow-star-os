//! Color palette and clean convex-rounded / sharp-edge container descriptors.

use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use crate::aurora::{self, recolor};

/// Lightened deep-slate canvas background (`#131926`, replacing near-black `#0A0E14`).
pub const BG: u32 = 0x0013_1926;
/// Primary elevated desktop window / card surface (`#1B2336`).
pub const PANEL: u32 = 0x001B_2336;
/// Secondary / frosted glass hover surface (`#222C42`).
pub const PANEL_ALT: u32 = 0x0022_2C42;
/// Subtle structural border color (`#384766`).
pub const BORDER: u32 = 0x0038_4766;

/// Primary Golden Yellow accent (`#F4B41A`).
pub const ACCENT_YELLOW: u32 = 0x00F4_B41A;
/// Warm Amber highlight (`#FFD166`) paired with Golden Yellow gradients.
pub const ACCENT_AMBER: u32 = 0x00FF_D166;
/// Muted warm Gold border / inactive track accent (`#8A6210`).
pub const ACCENT_GOLD_DIM: u32 = 0x008A_6210;

/// Canonical primary accent alias (Golden Yellow).
pub const ACCENT: u32 = ACCENT_YELLOW;
/// Canonical dim accent alias (Warm Gold).
pub const ACCENT_DIM: u32 = ACCENT_GOLD_DIM;
/// Secondary slate-cyan reserved strictly for filesystem paths/telemetry metadata (`#5CE1E6`).
pub const CYAN: u32 = 0x005C_E1E6;

/// Primary crisp text foreground (`#EDF2FA`).
pub const TEXT: u32 = 0x00ED_F2FA;
/// Secondary muted text (`#94A3B8`).
pub const MUTED: u32 = 0x0094_A3B8;

pub const OK_GREEN: u32 = 0x003F_B950;
pub const WARN_RED: u32 = 0x00FF_5370;

/// Accent colors that the user can choose. The first six are the same as in Deck.
pub struct Scheme {
    pub name: &'static str,
    pub polish: &'static str,
    pub primary: u32,
    light: u32,
    dim: u32,
}

pub static SCHEMES: [Scheme; 10] = [
    Scheme {
        name: "Amber",
        polish: "Bursztyn",
        primary: ACCENT_YELLOW,
        light: ACCENT_AMBER,
        dim: ACCENT_GOLD_DIM,
    },
    Scheme {
        name: "Sky Blue",
        polish: "Niebieski",
        primary: 0x003A_8EF6,
        light: 0x0083_BCFF,
        dim: 0x001F_4E8C,
    },
    Scheme {
        name: "Emerald",
        polish: "Szmaragd",
        primary: 0x0029_C26E,
        light: 0x0080_E6AB,
        dim: 0x0017_6B3F,
    },
    Scheme {
        name: "Crimson",
        polish: "Karmazyn",
        primary: 0x00E8_4A55,
        light: 0x00FF_8F96,
        dim: 0x007F_2229,
    },
    Scheme {
        name: "Violet",
        polish: "Fiolet",
        primary: 0x009D_6BFF,
        light: 0x00C6_A9FF,
        dim: 0x0054_398A,
    },
    Scheme {
        name: "Teal",
        polish: "Morski",
        primary: 0x0018_B8B2,
        light: 0x0070_E2DC,
        dim: 0x0010_6460,
    },
    Scheme {
        name: "Orange",
        polish: "Pomarańcz",
        primary: 0x00F2_7B2E,
        light: 0x00FF_B27F,
        dim: 0x0086_3F12,
    },
    Scheme {
        name: "Pink",
        polish: "Różowy",
        primary: 0x00F0_5FA8,
        light: 0x00FF_A3CF,
        dim: 0x008A_2A5B,
    },
    Scheme {
        name: "Indigo",
        polish: "Indygo",
        primary: 0x005B_6CF0,
        light: 0x00A3_AEFF,
        dim: 0x002E_388A,
    },
    Scheme {
        name: "Graphite",
        polish: "Grafit",
        primary: 0x008C_98AE,
        light: 0x00C3_CCDC,
        dim: 0x004A_5468,
    },
];

static SCHEME: AtomicUsize = AtomicUsize::new(0);

/// Index of the color scheme in [`SCHEMES`].
pub fn scheme() -> usize {
    SCHEME.load(Ordering::Relaxed)
}

pub fn set_scheme(index: usize) {
    SCHEME.store(
        if index < SCHEMES.len() { index } else { 0 },
        Ordering::Relaxed,
    );
}

/// Number of the violet scheme, which belongs to the Aurora theme.
pub const VIOLET: usize = 4;

static AURORA: AtomicBool = AtomicBool::new(false);

/// Whether the Aurora theme is used: violet colors, and panels and windows of clear glass.
pub fn aurora() -> bool {
    AURORA.load(Ordering::Relaxed)
}

pub fn set_aurora(on: bool) {
    AURORA.store(on, Ordering::Relaxed);
}

/// Place in [`aurora::COLORS`].
static AURORA_COLOR: AtomicUsize = AtomicUsize::new(0);

/// Number of the color scheme that belongs to each color of the Aurora.
pub const AURORA_SCHEMES: [usize; aurora::COLORS.len()] = [VIOLET, 1, 2, 7, 6, 5, 3, 0, 8, 9];

pub fn aurora_color() -> usize {
    AURORA_COLOR.load(Ordering::Relaxed)
}

pub fn set_aurora_color(color: usize) {
    let known = color < aurora::COLORS.len();
    AURORA_COLOR.store(if known { color } else { 0 }, Ordering::Relaxed);
}

/// A violet color of the Aurora theme in the color that the user has chosen.
pub fn tinted(color: u32) -> u32 {
    recolor(color, aurora_color())
}

/// Replaces the accent colors by those of the chosen scheme, and the others by those of the theme.
pub fn chosen(color: u32) -> u32 {
    if aurora() {
        match color {
            BG => return tinted(0x001A_1238),
            PANEL => return tinted(0x0026_1B54),
            PANEL_ALT => return tinted(0x0038_2A76),
            BORDER => return tinted(0x005C_4A9E),
            MUTED => return tinted(0x00AD_A3D2),
            _ => {}
        }
    }
    let scheme = &SCHEMES[scheme()];
    match color {
        ACCENT_YELLOW => scheme.primary,
        ACCENT_AMBER => scheme.light,
        ACCENT_GOLD_DIM => scheme.dim,
        _ => color,
    }
}

/// Corner shape for UI containers (windows, cards, tiles, badges).
///
/// Per `FEATURES_AND_UX.md`, concave inward arcs with sharp tips belong strictly to the
/// Hollow Star emblem (`draw_arc_star`); UI panels use gentle convex rounding or crisp 90° edges.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CornerStyle {
    /// Subtle convex outer rounding of `radius` pixels (no inward corner bites).
    Rounded(u16),
    /// Crisp 90-degree sharp corner for technical badges and terminal panels.
    Sharp,
}

/// 4-corner descriptor for desktop windows, dock pills, cards, and modals.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArcSharpStyle {
    pub top_left: CornerStyle,
    pub top_right: CornerStyle,
    pub bottom_right: CornerStyle,
    pub bottom_left: CornerStyle,
}

impl ArcSharpStyle {
    /// Standard desktop window with gentle convex rounding (`radius = 8`) on top corners
    /// and crisp `6px` bottom rounding (no concave bites).
    pub const fn desktop_window() -> Self {
        Self {
            top_left: CornerStyle::Rounded(8),
            top_right: CornerStyle::Rounded(8),
            bottom_right: CornerStyle::Rounded(6),
            bottom_left: CornerStyle::Rounded(6),
        }
    }

    /// Dock / taskbar pill with subtle `6px` convex rounding.
    pub const fn dock_pill() -> Self {
        Self {
            top_left: CornerStyle::Rounded(6),
            top_right: CornerStyle::Rounded(6),
            bottom_right: CornerStyle::Rounded(6),
            bottom_left: CornerStyle::Rounded(6),
        }
    }

    /// Crisp 90-degree sharp-edged badge or terminal well.
    pub const fn sharp() -> Self {
        Self {
            top_left: CornerStyle::Sharp,
            top_right: CornerStyle::Sharp,
            bottom_right: CornerStyle::Sharp,
            bottom_left: CornerStyle::Sharp,
        }
    }

    /// Modal dialog style with smooth convex rounding (`radius = 8`).
    pub const fn modal() -> Self {
        Self {
            top_left: CornerStyle::Rounded(8),
            top_right: CornerStyle::Rounded(8),
            bottom_right: CornerStyle::Rounded(8),
            bottom_left: CornerStyle::Rounded(8),
        }
    }
}
