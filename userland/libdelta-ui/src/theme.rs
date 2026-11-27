//! Color palette and clean convex-rounded / sharp-edge container descriptors.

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
