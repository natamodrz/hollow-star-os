//! Color palette and Arc-Sharp corner descriptors for Hollow Star OS.

/// Lightened deep-slate canvas background (replacing near-black `#0A0E14`).
pub const BG: u32 = 0x0013_1926;
/// Primary elevated desktop window / card surface.
pub const PANEL: u32 = 0x001B_2336;
/// Secondary / frosted glass hover surface.
pub const PANEL_ALT: u32 = 0x0022_2C42;
/// Subtle structural border color.
pub const BORDER: u32 = 0x0038_4766;

/// Primary Light Blue / Sky-Cyan accent (`#5CE1E6`).
pub const ACCENT_BLUE: u32 = 0x005C_E1E6;
/// Muted Light Blue border / inactive track accent.
pub const ACCENT_BLUE_DIM: u32 = 0x002B_6F80;

/// Secondary Magenta accent (`#F72585`).
pub const ACCENT_MAGENTA: u32 = 0x00F7_2585;
/// Muted Magenta gradient / shadow accent.
pub const ACCENT_MAGENTA_DIM: u32 = 0x007A_1D54;

/// Primary crisp text foreground (`#EDF2FA`).
pub const TEXT: u32 = 0x00ED_F2FA;
/// Secondary muted text (`#94A3B8`).
pub const MUTED: u32 = 0x0094_A3B8;

pub const OK_GREEN: u32 = 0x003F_B950;
pub const WARN_RED: u32 = 0x00FF_5370;

/// Corner shape combining rounded arcs and sharp pointed cusps (new Hollow Star logo style).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CornerStyle {
    /// Smoothly rounded convex outer arc of `radius` pixels.
    Rounded(u16),
    /// Concave inward arc terminating at a sharp pointed vertex (`depth` pixels).
    SharpCusp(u16),
}

/// Asymmetric 4-corner descriptor for desktop windows, dock pills, and cards.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArcSharpStyle {
    pub top_left: CornerStyle,
    pub top_right: CornerStyle,
    pub bottom_right: CornerStyle,
    pub bottom_left: CornerStyle,
}

impl ArcSharpStyle {
    /// Standard desktop window: rounded top-right/bottom-left balanced by sharp-cusp diagonals.
    pub const fn desktop_window() -> Self {
        Self {
            top_left: CornerStyle::SharpCusp(10),
            top_right: CornerStyle::Rounded(12),
            bottom_right: CornerStyle::SharpCusp(10),
            bottom_left: CornerStyle::Rounded(12),
        }
    }

    /// Dock / taskbar pill combining smooth rounded outer ends with crisp inner cusp corners.
    pub const fn dock_pill() -> Self {
        Self {
            top_left: CornerStyle::Rounded(8),
            top_right: CornerStyle::SharpCusp(7),
            bottom_right: CornerStyle::Rounded(8),
            bottom_left: CornerStyle::SharpCusp(7),
        }
    }
}
