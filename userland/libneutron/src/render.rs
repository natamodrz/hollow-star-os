//! Draws a laid-out Neutron [`Tree`] onto [`libdelta_ui::Canvas`].

use libdelta_ui::{ACCENT, BG, BORDER, Canvas, OK_GREEN, PANEL, Rect, TEXT, font};

use crate::layout::{Node, Tree, Widget};
use crate::style::{Align, FontSize, lerp_color};

/// Renders every node in `tree` in paint order (parents before children).
pub fn draw<const N: usize>(
    canvas: &mut Canvas,
    tree: &Tree<N>,
    hovered: Option<usize>,
    hover_alpha: u8,
) {
    for (i, node) in tree.nodes().iter().enumerate() {
        let is_hover = hovered == Some(i);
        draw_node(canvas, node, is_hover, hover_alpha);
    }
}

fn draw_node(canvas: &mut Canvas, node: &Node, hovered: bool, hover_alpha: u8) {
    let r = node.rect;
    if r.is_empty() {
        return;
    }
    let st = node.style;
    let hst = if hovered { node.hover_style } else { None };

    let bg = match (
        st.background.resolve(),
        hst.and_then(|s| s.background.resolve()),
    ) {
        (Some(a), Some(b)) => Some(lerp_color(a, b, hover_alpha)),
        (None, Some(b)) => Some(b),
        (Some(a), None) => Some(a),
        (None, None) => None,
    };
    if let Some(bg) = bg {
        if st.border_radius > 0 {
            canvas.rounded(r, st.border_radius, bg, 255);
        } else {
            canvas.fill(r, bg);
        }
    }

    let border = match (
        st.border_color.resolve(),
        hst.and_then(|s| s.border_color.resolve()),
    ) {
        (Some(a), Some(b)) => Some(lerp_color(a, b, hover_alpha)),
        (None, Some(b)) => Some(b),
        (Some(a), None) => Some(a),
        (None, None) => None,
    };
    if let Some(border) = border {
        canvas.outline(r, st.border_radius, border);
    }

    let fg = hst
        .and_then(|s| s.color.resolve())
        .or_else(|| st.color.resolve())
        .unwrap_or(TEXT);
    let f = match st.font {
        FontSize::Text => &font::TEXT,
        FontSize::Bold => &font::BOLD,
        FontSize::Title => &font::TITLE,
        FontSize::Mono => &font::MONO,
    };

    match &node.widget {
        Widget::Container => {}
        Widget::Label(text) => {
            draw_text_aligned(canvas, f, r, st.padding, st.align_items, text, fg)
        }
        Widget::Button { label, .. } => {
            canvas.text_centered(f, r, label, fg);
        }
        Widget::Toggle { label, checked, .. } => {
            let pill = Rect::new(r.x + r.w - 44, r.y + (r.h - 22) / 2, 38, 22);
            let pill_bg = if *checked { ACCENT } else { PANEL };
            canvas.rounded(pill, 11, pill_bg, 255);
            canvas.outline(pill, 11, BORDER);
            let knob_x = if *checked {
                pill.x + pill.w - 19
            } else {
                pill.x + 3
            };
            canvas.rounded(Rect::new(knob_x, pill.y + 3, 16, 16), 8, TEXT, 255);
            let text_rect = Rect::new(r.x + 8, r.y, (r.w - 56).max(0), r.h);
            draw_text_aligned(canvas, f, text_rect, 0, Align::Start, label, fg);
        }
        Widget::Progress { percent } => {
            let radius = st.border_radius.max(4);
            canvas.rounded(r, radius, PANEL, 255);
            canvas.outline(r, radius, BORDER);
            let fill_w = (r.w - 4) * i32::from((*percent).min(100)) / 100;
            if fill_w > 0 {
                let fill = Rect::new(r.x + 2, r.y + 2, fill_w, (r.h - 4).max(1));
                canvas.rounded(fill, (radius - 2).max(1), OK_GREEN, 255);
            }
        }
        Widget::ListItem {
            label, selected, ..
        } => {
            if *selected {
                canvas.rounded(r, st.border_radius.max(6), ACCENT, 50);
                canvas.outline(r, st.border_radius.max(6), ACCENT);
            }
            let text_rect = Rect::new(r.x + 10, r.y, (r.w - 20).max(0), r.h);
            draw_text_aligned(canvas, f, text_rect, 0, Align::Start, label, fg);
        }
    }
}

fn draw_text_aligned(
    canvas: &mut Canvas,
    f: &font::Font,
    r: Rect,
    pad: i32,
    align: Align,
    text: &str,
    color: u32,
) {
    let inner = Rect::new(r.x + pad, r.y, (r.w - 2 * pad).max(0), r.h);
    let y = inner.y + (inner.h + f.capitals) / 2;
    match align {
        Align::Center => canvas.text_centered(f, inner, text, color),
        Align::End => {
            let x = (inner.x + inner.w - f.width(text)).max(inner.x);
            let _ = canvas.text(f, x, y, text, color);
        }
        _ => {
            let _ = canvas.text(f, inner.x, y, text, color);
        }
    }
}

/// Draws a modal dialog box centered over `viewport`.
pub fn draw_dialog(
    canvas: &mut Canvas,
    viewport: Rect,
    title: &str,
    body: &str,
    ok_label: &str,
) -> Rect {
    canvas.tint(viewport, BG, 160);
    let w = (viewport.w - 40).clamp(200, 340);
    let h = 148;
    let box_r = Rect::new(
        viewport.x + (viewport.w - w) / 2,
        viewport.y + (viewport.h - h) / 2,
        w,
        h,
    );
    canvas.rounded(box_r, 10, PANEL, 255);
    canvas.outline(box_r, 10, ACCENT);
    canvas.text(&font::BOLD, box_r.x + 16, box_r.y + 16, title, ACCENT);
    canvas.text_wrapped(
        &font::TEXT,
        Rect::new(box_r.x + 16, box_r.y + 42, w - 32, 54),
        body,
        TEXT,
        libdelta_ui::Align::Left,
    );
    let ok = Rect::new(box_r.x + w - 96, box_r.y + h - 42, 80, 30);
    canvas.rounded(ok, 6, ACCENT, 255);
    canvas.text_centered(&font::BOLD, ok, ok_label, BG);
    ok
}
