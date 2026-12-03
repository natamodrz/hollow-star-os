//! Night sky with the Hollow Star.

use crate::{ACCENT_AMBER, Canvas, Rect, TEXT, font, lerp_color};

const TOP: u32 = 0x000B_1020;
const BOTTOM: u32 = 0x0020_2F50;
const STARS: u32 = 90;

pub fn draw(canvas: &mut Canvas, screen: Rect) {
    let clip = canvas.clip();
    let color = |y: i32| lerp_color(TOP, BOTTOM, (y * 255 / screen.h.max(1)) as u8);
    for y in clip.y..clip.y + clip.h {
        canvas.fill(Rect::new(clip.x, y, clip.w, 1), color(y));
    }
    let mut random = 0x02F6_E2B1u32;
    let mut next = |limit: i32| {
        random = random.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (random >> 16) as i32 % limit.max(1)
    };
    for i in 0..STARS {
        let (x, y, light) = (next(screen.w), next(screen.h), next(90) as u8 + 30);
        let color = if i % 3 == 0 { ACCENT_AMBER } else { TEXT };
        canvas.tint(Rect::new(x, y, 1, 1), color, light + 60);
        canvas.tint(Rect::new(x - 1, y, 3, 1), color, light / 3);
        canvas.tint(Rect::new(x, y - 1, 1, 3), color, light / 3);
    }
    let emblem = Rect::new(0, screen.h / 2 - 60, screen.w, 120);
    let faint = lerp_color(color(screen.h / 2), TEXT, 34);
    canvas.text_centered(&font::EMBLEM, emblem, "★", faint);
}
