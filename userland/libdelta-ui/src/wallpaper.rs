//! Pictures behind the windows, and what moves in them.

use core::sync::atomic::{AtomicBool, Ordering};

use crate::{ACCENT_AMBER, Canvas, Rect, TEXT, aurora, font, lerp_color, settings};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Picture {
    /// Night sky with the Hollow Star.
    Night,
    /// The light behind the login screen.
    Aurora,
}

impl Picture {
    /// The choice of the user.
    pub fn new(settings: &str) -> Self {
        match settings::get(settings, "picture") {
            Some("aurora") => Self::Aurora,
            _ => Self::Night,
        }
    }

    /// Fills `area`, which may be a small preview. Only the clip is drawn.
    pub fn draw(self, canvas: &mut Canvas, area: Rect) {
        match self {
            Self::Night => night(canvas, area),
            Self::Aurora => {
                aurora::paint(canvas, area);
                aurora::rays(canvas, area, 0);
            }
        }
    }
}

static AURORA: AtomicBool = AtomicBool::new(false);

/// The picture that this program uses.
pub fn picture() -> Picture {
    match AURORA.load(Ordering::Relaxed) {
        true => Picture::Aurora,
        false => Picture::Night,
    }
}

pub fn use_picture(picture: Picture) {
    AURORA.store(picture == Picture::Aurora, Ordering::Relaxed);
}

pub fn draw(canvas: &mut Canvas, screen: Rect) {
    picture().draw(canvas, screen);
}

/// A copy of the picture, if it would take long to paint it each time.
#[cfg(target_os = "none")]
#[derive(Default)]
pub struct Painted(Option<libdelta::Shm>);

#[cfg(target_os = "none")]
impl Painted {
    /// Paints the picture that is used now. Without memory for it, it is painted each time.
    pub fn renew(&mut self, screen: Rect) {
        if picture() == Picture::Night {
            self.0 = None;
        } else if self.0.is_none() {
            self.0 = libdelta::Shm::new((screen.w * screen.h * 4) as usize).ok();
            if let Some(copy) = &mut self.0 {
                let pixels = crate::client::pixels(copy);
                let size = (screen.w * screen.h) as usize;
                draw(
                    &mut Canvas::new(&mut pixels[..size], screen.w as usize),
                    screen,
                );
            }
        }
    }

    pub fn draw(&mut self, canvas: &mut Canvas, screen: Rect) {
        match &mut self.0 {
            Some(copy) => canvas.image(0, 0, crate::client::pixels(copy), screen.w as usize),
            None => draw(canvas, screen),
        }
    }
}

const TOP: u32 = 0x000B_1020;
const BOTTOM: u32 = 0x0020_2F50;
const STARS: i32 = 90;

fn night(canvas: &mut Canvas, area: Rect) {
    let clip = canvas.clip().intersect(area);
    let color = |y: i32| lerp_color(TOP, BOTTOM, (y * 255 / area.h.max(1)) as u8);
    for y in clip.y..clip.y + clip.h {
        canvas.fill(Rect::new(clip.x, y, clip.w, 1), color(y - area.y));
    }
    let mut random = 0x02F6_E2B1u32;
    let mut next = |limit: i32| {
        random = random.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (random >> 16) as i32 % limit.max(1)
    };
    let small = area.h < 240;
    for i in 0..if small { STARS / 4 } else { STARS } {
        let (x, y) = (area.x + next(area.w), area.y + next(area.h));
        let light = next(90) as u8 + 30;
        let color = if i % 3 == 0 { ACCENT_AMBER } else { TEXT };
        canvas.tint(Rect::new(x, y, 1, 1), color, light + 60);
        canvas.tint(Rect::new(x - 1, y, 3, 1), color, light / 3);
        canvas.tint(Rect::new(x, y - 1, 1, 3), color, light / 3);
    }
    let emblem = Rect::new(area.x, area.y + area.h / 2 - 60, area.w, 120);
    let faint = lerp_color(color(area.h / 2), TEXT, 34);
    let font = if small { &font::TITLE } else { &font::EMBLEM };
    canvas.text_centered(font, emblem, "★", faint);
}

const ONE: i32 = 256;
const DOTS: usize = 16;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Still,
    /// They appear and vanish, and one of them falls.
    Stars,
    Snow,
    Fireflies,
}

/// Something small that moves. Positions are in parts of a pixel.
#[derive(Clone, Copy)]
struct Dot {
    x: i32,
    y: i32,
    /// Per second.
    speed: [i32; 2],
    radius: i32,
    /// In milliseconds. It appears at 0.
    age: i32,
    life: i32,
    area: Rect,
}

/// Moving part of the wallpaper. Only small areas change, because computers may be slow.
pub struct Movement {
    kind: Kind,
    area: Rect,
    dots: [Dot; DOTS],
    random: u32,
    last: u64,
}

impl Movement {
    pub const NONE: Self = Self {
        kind: Kind::Still,
        area: Rect::new(0, 0, 0, 0),
        dots: [Dot {
            x: 0,
            y: 0,
            speed: [0; 2],
            radius: 0,
            age: 0,
            life: 1,
            area: Rect::new(0, 0, 0, 0),
        }; DOTS],
        random: 0x1357_9BDF,
        last: 0,
    };

    /// Uses the choice of the user. Everything stays inside `area`.
    pub fn new(settings: &str, area: Rect) -> Self {
        let kind = match settings::get(settings, "wallpaper") {
            _ if settings::get(settings, "effects") == Some("0") => Kind::Still,
            Some("stars") => Kind::Stars,
            Some("snow") => Kind::Snow,
            Some("fireflies") => Kind::Fireflies,
            _ => Kind::Still,
        };
        let mut new = Self {
            kind,
            area,
            ..Self::NONE
        };
        if new.exists() {
            for i in 0..DOTS {
                new.start(i);
                let dot = &mut new.dots[i];
                // They do not all begin together.
                dot.age = dot.life * i as i32 / DOTS as i32;
                if kind == Kind::Snow {
                    dot.y = area.y * ONE + area.h * ONE / DOTS as i32 * i as i32;
                }
            }
        }
        new
    }

    pub fn exists(&self) -> bool {
        self.kind != Kind::Still && !self.area.is_empty()
    }

    /// Random number from `min` to below `max`.
    fn any(&mut self, min: i32, max: i32) -> i32 {
        self.random = self.random.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        min + (self.random >> 8) as i32 % (max - min).max(1)
    }

    fn start(&mut self, index: usize) {
        let Rect { x, y, w, h } = self.area;
        let place = [self.any(x, x + w) * ONE, self.any(y, y + h) * ONE];
        let (speed, radius, life) = match self.kind {
            Kind::Stars if index == 0 => ([260 * ONE, 130 * ONE], 2 * ONE, 1100),
            Kind::Stars => ([0; 2], self.any(3 * ONE, 5 * ONE), self.any(2500, 5000)),
            Kind::Snow => {
                let radius = self.any(ONE, 5 * ONE / 2);
                (
                    [self.any(-5 * ONE, 5 * ONE), 10 * ONE + 8 * radius],
                    radius,
                    1,
                )
            }
            _ => {
                let mut way = || self.any(-14 * ONE, 14 * ONE);
                let speed = [way(), way()];
                (speed, self.any(7 * ONE, 12 * ONE), self.any(5000, 9000))
            }
        };
        let old = self.dots[index].area;
        self.dots[index] = Dot {
            x: place[0],
            y: if self.kind == Kind::Snow {
                y * ONE
            } else {
                place[1]
            },
            speed,
            radius,
            age: 0,
            life,
            area: old,
        };
        if self.kind == Kind::Stars && index == 0 {
            // It falls now and then.
            self.dots[0].age = -self.any(5000, 12_000);
            self.dots[0].y = (y + self.any(0, h / 2)) * ONE;
        }
    }

    /// How bright a dot is.
    fn light(&self, dot: &Dot) -> i32 {
        match self.kind {
            Kind::Snow => {
                let (top, bottom) = (self.area.y, self.area.y + self.area.h);
                let y = dot.y / ONE;
                ((y - top).min(bottom - y) * 6).clamp(0, 200)
            }
            _ if dot.age < 0 || dot.age > dot.life => 0,
            _ => {
                let part = i64::from(dot.age) * 256 / i64::from(dot.life);
                (part * (256 - part) * 230 / (128 * 128)) as i32
            }
        }
    }

    fn is_falling_star(&self, index: usize) -> bool {
        self.kind == Kind::Stars && index == 0
    }

    /// Moves everything. Returns the areas that have to be drawn again.
    pub fn step(&mut self, now: u64) -> [Rect; DOTS] {
        let ms = now.saturating_sub(self.last).min(200) as i32;
        self.last = now;
        core::array::from_fn(|i| {
            let mut dot = self.dots[i];
            dot.age += ms;
            if dot.age > 0 {
                dot.x += dot.speed[0] * ms / 1000;
                dot.y += dot.speed[1] * ms / 1000;
            }
            self.dots[i] = dot;
            let ended = match self.kind {
                Kind::Snow => dot.y / ONE >= self.area.y + self.area.h,
                _ => dot.age > dot.life,
            };
            if ended {
                self.start(i);
            }
            let dot = self.dots[i];
            let old = dot.area;
            let reach = dot.radius / ONE + 2;
            let (x, y) = (dot.x / ONE, dot.y / ONE);
            let new = if self.light(&dot) == 0 {
                Rect::new(0, 0, 0, 0)
            } else if self.is_falling_star(i) {
                Rect::new(x - TAIL, y - TAIL / 2 - 2, TAIL + 4, TAIL / 2 + 6)
            } else {
                Rect::new(x - reach, y - reach, 2 * reach + 1, 2 * reach + 1)
            };
            self.dots[i].area = new.intersect(self.area);
            match (old.is_empty(), self.dots[i].area.is_empty()) {
                (true, _) => self.dots[i].area,
                (_, true) => old,
                _ => old.union(self.dots[i].area),
            }
        })
    }

    pub fn draw(&self, canvas: &mut Canvas) {
        for (i, dot) in self.dots.iter().enumerate() {
            let area = dot.area.intersect(canvas.clip());
            let light = self.light(dot);
            let color = match self.kind {
                Kind::Fireflies => ACCENT_AMBER,
                Kind::Stars if i % 3 == 1 => ACCENT_AMBER,
                _ => TEXT,
            };
            for y in area.y..area.y + area.h {
                for x in area.x..area.x + area.w {
                    let across = x * ONE + ONE / 2 - dot.x;
                    let down = y * ONE + ONE / 2 - dot.y;
                    let part = if self.is_falling_star(i) {
                        tail(across, down)
                    } else {
                        round(across, down, dot.radius, self.kind == Kind::Snow)
                    };
                    let alpha = (part * light / 256) as u8;
                    if alpha > 0 {
                        canvas.tint(Rect::new(x, y, 1, 1), color, alpha);
                    }
                }
            }
        }
    }
}

/// Length of the tail of a falling star in pixels.
const TAIL: i32 = 70;

/// Coverage of a pixel, up to 256, at a distance from the center of a dot.
fn round(across: i32, down: i32, radius: i32, sharp: bool) -> i32 {
    let distance = (across * across + down * down).unsigned_abs();
    if sharp {
        return (radius + ONE / 2 - distance.isqrt() as i32).clamp(0, ONE);
    }
    // Brightest in the middle.
    let rest = ONE - (distance / (radius * radius / ONE).max(1).unsigned_abs()).min(256) as i32;
    rest * rest / ONE * rest / ONE
}

/// The same for a star that comes from the upper left.
fn tail(across: i32, down: i32) -> i32 {
    // Direction of the movement.
    const X: i32 = 229;
    const Y: i32 = 114;
    let behind = -(across * X + down * Y) / ONE;
    let aside = (across * Y - down * X).abs() / ONE;
    if behind < -ONE {
        return 0;
    }
    let rest = (TAIL * ONE - behind.max(0)).max(0) / TAIL;
    let edge = (ONE + ONE / 2 - aside - (-behind).max(0)).clamp(0, ONE);
    rest * edge / ONE * rest / ONE
}
