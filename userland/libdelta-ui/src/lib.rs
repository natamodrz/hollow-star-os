#![cfg_attr(not(test), no_std)]

//! Shared UI design system for Hollow Star OS (Standard Edition).
//!
//! Implements the modernized desktop visual language defined in `FEATURES_AND_UX.md`:
//! - Lightened deep-slate dark theme (`BG #131926`, `PANEL #1B2336`)
//! - **Light Blue (`#5CE1E6`)** + **Magenta (`#F72585`)** accent palette
//! - **Arc-Sharp** geometry (rounded arcs meeting at crisp sharp cusp points, matching the new logo)
//! - Fast integer frosted glass **blur** and fixed-point **easing animations**

pub mod fx;
pub mod theme;

pub use fx::{
    Rect, SurfaceMut, blur_tinted_panel, box_blur_region, draw_arc_sharp_panel, draw_arc_star,
    ease_in_out_quad, ease_out_cubic, lerp_color,
};
pub use theme::{
    ACCENT_BLUE, ACCENT_BLUE_DIM, ACCENT_MAGENTA, ACCENT_MAGENTA_DIM, ArcSharpStyle, BG, BORDER,
    CornerStyle, MUTED, OK_GREEN, PANEL, PANEL_ALT, TEXT, WARN_RED,
};
