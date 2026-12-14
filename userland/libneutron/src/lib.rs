//! **Neutron Framework** (`libneutron`) — declarative UI toolkit for Hollow Star OS.
//!
//! Provides CSS-like stylesheets (`display: flex | grid`, `padding`, `gap`, `border-radius`,
//! `transition`, theme `var(--*)` colors), responsive window-resize layout, standard widgets,
//! top-bar menus, and modal dialogs — completely `#![no_std]` and portable across `x86`,
//! `x86_64`, and ARM64 (`hollow-star-os-deck`).

#![no_std]

#[cfg(target_os = "none")]
pub mod app;
pub mod layout;
pub mod render;
pub mod style;

#[cfg(target_os = "none")]
pub use app::{AppEvent, Dialog, NeutronApp};
pub use layout::{Node, Tree, Widget};
pub use style::{Align, Color, Direction, Display, FontSize, Style, StyleSheet, lerp_color};

#[cfg(test)]
mod tests {
    use libdelta_ui::{Rect, Text};

    use super::*;

    #[test]
    fn parses_css_rules_and_theme_vars() {
        let css = "
            /* Root container */
            .root { display: flex; flex-direction: column; padding: 12px; gap: 8px; background: var(--bg); }
            .keypad { display: grid; grid-template-columns: 4; gap: 6px; }
            .key { background: var(--panel); border-color: var(--border); border-radius: 8px; transition: 120ms; }
            .key:hover { background: var(--accent); color: #000000; }
        ";
        let sheet = StyleSheet::parse(css);
        assert_eq!(sheet.len(), 4);

        let root = sheet.resolve(Style::default(), &[".root"]);
        assert_eq!(root.display, Display::Flex);
        assert_eq!(root.direction, Direction::Column);
        assert_eq!(root.padding, 12);
        assert_eq!(root.gap, 8);
        assert_eq!(root.background, Color::Bg);

        let grid = sheet.resolve(Style::default(), &[".keypad"]);
        assert_eq!(grid.display, Display::Grid);
        assert_eq!(grid.grid_columns, 4);

        let hover = sheet.resolve(Style::default(), &[".key", ".key:hover"]);
        assert_eq!(hover.background, Color::Accent);
        assert_eq!(hover.color, Color::Rgb(0x000000));
        assert_eq!(hover.border_radius, 8);
        assert_eq!(hover.transition_ms, 120);
    }

    #[test]
    fn responsive_flex_and_grid_resize() {
        let sheet = StyleSheet::parse(
            "
            .root { display: flex; flex-direction: column; padding: 10px; gap: 10px; }
            .header { height: 50px; }
            .grid { display: grid; grid-template-columns: 2; gap: 8px; flex-grow: 1; }
            ",
        );
        let mut tree = Tree::<16>::new();
        let root = tree.add(
            None,
            Widget::Container,
            sheet.resolve(Style::default(), &[".root"]),
            None,
        );
        let header = tree.add(
            Some(root),
            Widget::Label(Text::from("0")),
            sheet.resolve(Style::default(), &[".header"]),
            None,
        );
        let grid = tree.add(
            Some(root),
            Widget::Container,
            sheet.resolve(Style::default(), &[".grid"]),
            None,
        );
        let b0 = tree.add(
            Some(grid),
            Widget::Button {
                label: Text::from("A"),
                action: 1,
            },
            Style::default(),
            None,
        );
        let b1 = tree.add(
            Some(grid),
            Widget::Button {
                label: Text::from("B"),
                action: 2,
            },
            Style::default(),
            None,
        );

        tree.layout(Rect::new(0, 0, 220, 200));
        assert_eq!(tree.get(header).unwrap().rect, Rect::new(10, 10, 200, 50));
        let r0_small = tree.get(b0).unwrap().rect;
        let r1_small = tree.get(b1).unwrap().rect;
        assert!(r1_small.x > r0_small.x);
        assert_eq!(tree.hit(r0_small.x + 5, r0_small.y + 5), Some(b0));

        // Resize larger: buttons automatically expand to fill the new width & height.
        tree.layout(Rect::new(0, 0, 420, 320));
        let r0_big = tree.get(b0).unwrap().rect;
        assert!(r0_big.w > r0_small.w);
        assert!(r0_big.h > r0_small.h);
    }

    #[test]
    fn lerp_color_endpoints_and_midpoint() {
        assert_eq!(lerp_color(0x0010_2030, 0x00F0_E0D0, 0), 0x0010_2030);
        assert_eq!(lerp_color(0x0010_2030, 0x00F0_E0D0, 255), 0x00F0_E0D0);
        assert_eq!(lerp_color(0x0000_0000, 0x00FF_FF00, 128), 0x0080_8000);
    }
}
