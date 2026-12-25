#![cfg_attr(not(test), no_std)]

//! Shared UI design system for Hollow Star OS (Standard Edition).
//!
//! Synchronized with `FEATURES_AND_UX.md` and `hollow-star-os-deck/userland/libdelta-ui`:
//! - Lightened deep-slate dark theme (`BG #131926`, `PANEL #1B2336`, `PANEL_ALT #222C42`)
//! - **Golden Yellow (`#F4B41A`)** + **Warm Amber (`#FFD166`)** primary accents
//! - Concave-arc sharp-tip **Hollow Star** logo (`draw_arc_star`) + clean subtle convex
//!   rounded (or crisp 90°) desktop window/card containers without inward corner bites
//! - Fast integer frosted glass **blur** and fixed-point **easing animations**

pub mod accounts;
pub mod aurora;
mod canvas;
#[cfg(target_os = "none")]
pub mod client;
pub mod field;
pub mod flight;
pub mod font;
pub mod fx;
pub mod glass;
#[cfg(target_os = "none")]
pub mod host;
pub mod i18n;
pub mod icons;
pub mod linux;
pub mod menu;
pub mod motion;
pub mod network;
pub mod pages;
#[cfg(target_os = "none")]
pub mod photo;
pub mod press;
pub mod scroll;
pub mod settings;
pub mod shadow;
pub mod sidebar;
pub mod sound;
mod text;
pub mod theme;
pub mod ttf;
pub mod wallpaper;

pub use canvas::{Align, Canvas};
pub use fx::{
    Rect, SurfaceMut, blur, draw_arc_sharp_panel, draw_arc_star, ease_in_out_quad, ease_out_cubic,
    lerp_color,
};
pub use text::Text;
pub use theme::{
    ACCENT, ACCENT_AMBER, ACCENT_DIM, ACCENT_GOLD_DIM, ACCENT_YELLOW, ArcSharpStyle, BG, BORDER,
    CYAN, CornerStyle, MUTED, OK_GREEN, PANEL, PANEL_ALT, TEXT, WARN_RED,
};
