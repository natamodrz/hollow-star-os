//! Pictures behind the windows, and what moves in them.

use core::sync::atomic::{AtomicU32, Ordering};

use crate::aurora::{self, Look, NOWHERE};
use crate::{ACCENT_AMBER, Canvas, Rect, TEXT, font, lerp_color, settings};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Picture {
    /// Night sky with the Hollow Star.
    Night,
    /// The light behind the login screen.
    Aurora(Look),
    /// A picture of the user. The number changes with it.
    File(u32),
}

/// Color of the Aurora that the user has chosen.
pub fn color(settings: &str) -> u8 {
    let color = settings::get(settings, "aurora_color").and_then(|color| color.parse().ok());
    color
        .filter(|c| usize::from(*c) < aurora::COLORS.len())
        .unwrap_or(0)
}

/// The Aurora as the user wants it at this time of the day.
pub fn look(settings: &str, curtains: bool) -> Look {
    let dark = match settings::get(settings, "aurora_time") {
        Some("light") => 0,
        Some("dark") => 16,
        _ => darkness_now(settings),
    };
    Look {
        color: color(settings),
        dark,
        curtains,
    }
}

#[cfg(target_os = "none")]
fn darkness_now(settings: &str) -> u8 {
    let tz = settings::timezone(settings);
    libdelta::clock().map_or(0, |time| {
        let local = settings::local_time(time, tz);
        aurora::darkness(local.hour, local.minute)
    })
}

#[cfg(not(target_os = "none"))]
fn darkness_now(_settings: &str) -> u8 {
    0
}

impl Picture {
    /// The choice of the user.
    pub fn new(settings: &str) -> Self {
        match settings::get(settings, "picture") {
            Some(name @ ("aurora" | "curtains")) => {
                Self::Aurora(look(settings, name == "curtains"))
            }
            Some(name) if name.starts_with("file") => {
                let number = name.split_once(':').and_then(|part| part.1.parse().ok());
                Self::File(number.unwrap_or(0) & !FILE)
            }
            _ => Self::Night,
        }
    }

    /// What is behind the login screen of someone with these settings.
    pub fn of_login(settings: &str) -> Self {
        match settings::get(settings, "theme") {
            Some("aurora") => Self::Aurora(Look::default()),
            _ => Self::Night,
        }
    }

    /// Fills `area`, which may be a small preview. Only the clip is drawn.
    pub fn draw(self, canvas: &mut Canvas, area: Rect) {
        match self {
            Self::Night => night(canvas, area),
            Self::Aurora(look) => {
                aurora::paint(canvas, area, look);
                aurora::rays(canvas, area, 0, look, NOWHERE);
            }
            Self::File(_) => {
                #[cfg(target_os = "none")]
                if file::draw(file::PATH, canvas, area).is_ok() {
                    return;
                }
                night(canvas, area);
            }
        }
    }
}

/// In [`PICTURE`]: the rest is the number of a [`Picture::File`].
const FILE: u32 = 1 << 31;
/// In [`PICTURE`]: the Aurora has curtains.
const CURTAINS: u32 = 1 << 24;

static PICTURE: AtomicU32 = AtomicU32::new(0);

/// The picture that this program uses.
pub fn picture() -> Picture {
    match PICTURE.load(Ordering::Relaxed) {
        0 => Picture::Night,
        file if file & FILE != 0 => Picture::File(file & !FILE),
        number => Picture::Aurora(Look {
            color: (number >> 8) as u8,
            dark: (number >> 16) as u8,
            curtains: number & CURTAINS != 0,
        }),
    }
}

pub fn use_picture(picture: Picture) {
    let number = match picture {
        Picture::Night => 0,
        Picture::Aurora(look) => {
            let curtains = if look.curtains { CURTAINS } else { 0 };
            1 | u32::from(look.color) << 8 | u32::from(look.dark) << 16 | curtains
        }
        Picture::File(number) => number | FILE,
    };
    PICTURE.store(number, Ordering::Relaxed);
}

/// The picture of the user: a copy in the size of the screen, and a small one for Settings.
#[cfg(target_os = "none")]
pub mod file {
    use libdelta::delta_abi::errno;
    use libdelta::{Result, Shm, fs};
    use libmedia::photo::fill;

    use crate::client::pixels;
    use crate::{Canvas, Rect};

    pub const PATH: &str = "/user/config/wallpaper";
    const MAGIC: &[u8] = b"HSWALL1\0";
    const HEADER: usize = 16;
    const SMALL: (usize, usize) = (256, 144);
    const SMALL_END: usize = HEADER + SMALL.0 * SMALL.1 * 3;
    /// Points of the largest copy, as many as a 4K screen has.
    const MOST: usize = 3840 * 2160;

    fn pack(points: &[u32], out: &mut [u8]) {
        for (point, bytes) in points.iter().zip(out.as_chunks_mut::<3>().0) {
            *bytes = [(point >> 16) as u8, (point >> 8) as u8, *point as u8];
        }
    }

    fn unpack(bytes: &[u8], points: &mut [u32]) {
        for (point, [red, green, blue]) in points.iter_mut().zip(bytes.as_chunks::<3>().0) {
            *point = u32::from(*red) << 16 | u32::from(*green) << 8 | u32::from(*blue);
        }
    }

    /// Saves a picture for a screen of this size.
    pub fn save(picture: &[u32], size: (usize, usize), mut screen: (usize, usize)) -> Result<()> {
        while screen.0 * screen.1 > MOST {
            screen = (screen.0 / 2, screen.1 / 2);
        }
        let count = screen.0 * screen.1;
        let mut points = Shm::new(count.max(SMALL.0 * SMALL.1) * 4)?;
        let mut data = Shm::new(SMALL_END + count * 3)?;
        data[..8].copy_from_slice(MAGIC);
        data[8..12].copy_from_slice(&(screen.0 as u32).to_le_bytes());
        data[12..16].copy_from_slice(&(screen.1 as u32).to_le_bytes());
        let small = &mut pixels(&mut points)[..SMALL.0 * SMALL.1];
        fill(picture, size, small, SMALL.0);
        pack(small, &mut data[HEADER..SMALL_END]);
        let large = &mut pixels(&mut points)[..count];
        fill(picture, size, large, screen.0);
        pack(large, &mut data[SMALL_END..]);
        let _ = fs::make_dir("/user/config");
        let data = &data[..SMALL_END + count * 3];
        fs::create(PATH, data.len() as u64)?;
        for (part, offset) in data.chunks(fs::PART).zip((0..).step_by(fs::PART)) {
            fs::write_part(PATH, offset, part)?;
        }
        Ok(())
    }

    /// Fills `area` with the copy in the file `path`.
    pub fn draw(path: &str, canvas: &mut Canvas, area: Rect) -> Result<()> {
        if area.is_empty() {
            return Ok(());
        }
        let (width, height) = (area.w as usize, area.h as usize);
        let is_small = width <= SMALL.0 && height <= SMALL.1;
        let start = fs::read_part(path, 0, SMALL_END)?;
        if start.len() < SMALL_END || !start.starts_with(MAGIC) {
            return Err(errno::EINVAL);
        }
        let number = |at: usize| {
            let bytes = [start[at], start[at + 1], start[at + 2], start[at + 3]];
            u32::from_le_bytes(bytes) as usize
        };
        let size = match is_small {
            true => SMALL,
            false => (number(8), number(12)),
        };
        let count = size.0.checked_mul(size.1);
        let count = count.filter(|count| (1..=MOST).contains(count));
        let count = count.ok_or(errno::EINVAL)?;
        let mut points = Shm::new(count * 4)?;
        let points = &mut pixels(&mut points)[..count];
        if is_small {
            unpack(&start[HEADER..SMALL_END], points);
        } else {
            // Whole points in each part.
            const PART: usize = fs::PART / 4;
            for (place, part) in points.chunks_mut(PART).enumerate() {
                let offset = (SMALL_END + place * PART * 3) as u64;
                let bytes = fs::read_part(path, offset, part.len() * 3)?;
                if bytes.len() < part.len() * 3 {
                    return Err(errno::EINVAL);
                }
                unpack(&bytes, part);
            }
        }
        if size == (width, height) {
            canvas.image(area.x, area.y, points, width);
        } else {
            let mut fitting = Shm::new(width * height * 4)?;
            let fitting = &mut pixels(&mut fitting)[..width * height];
            fill(points, size, fitting, width);
            canvas.image(area.x, area.y, fitting, width);
        }
        Ok(())
    }
}

/// A copy of the picture, if it would take long to paint it each time.
#[cfg(target_os = "none")]
#[derive(Default)]
pub struct Painted {
    copy: Option<libdelta::Shm>,
    /// What it shows, how large, and whether the rays of the Aurora are left out.
    content: Option<(Picture, Rect, bool)>,
}

#[cfg(target_os = "none")]
impl Painted {
    /// Paints the picture that is used now. Without memory for it, it is painted each time.
    /// `moves`: the rays of the Aurora are drawn later.
    pub fn renew(&mut self, screen: Rect, moves: bool) {
        let content = (picture(), screen, moves);
        if self.content == Some(content) {
            return;
        }
        *self = Self::default();
        if content.0 == Picture::Night {
            return;
        }
        let size = (screen.w * screen.h) as usize;
        if let Ok(mut copy) = libdelta::Shm::new(size * 4) {
            let pixels = &mut crate::client::pixels(&mut copy)[..size];
            let mut canvas = Canvas::new(pixels, screen.w as usize);
            match content.0 {
                Picture::Aurora(look) if moves => aurora::paint(&mut canvas, screen, look),
                picture => picture.draw(&mut canvas, screen),
            }
            (self.copy, self.content) = (Some(copy), Some(content));
        }
    }

    /// `rays`: time and calm rows of the rays, if they move.
    pub fn draw(&mut self, canvas: &mut Canvas, screen: Rect, rays: Option<(u64, i32)>) {
        match (&mut self.copy, picture()) {
            (Some(copy), _) => {
                canvas.image(0, 0, crate::client::pixels(copy), screen.w as usize);
            }
            (None, Picture::Aurora(look)) if rays.is_some() => aurora::paint(canvas, screen, look),
            // Reading the file each time would be too slow.
            (None, Picture::File(_)) => night(canvas, screen),
            (None, picture) => picture.draw(canvas, screen),
        }
        if let (Some((ms, calm)), Picture::Aurora(look)) = (rays, picture()) {
            aurora::rays(canvas, screen, ms, look, calm);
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
    /// The ribbons of the Aurora sway.
    Rays,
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
    /// How long the rays have moved.
    time: u64,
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
        time: 0,
    };

    /// Uses the choice of the user. Everything stays inside `area`.
    pub fn new(settings: &str, area: Rect) -> Self {
        let kind = match settings::get(settings, "wallpaper") {
            _ if settings::get(settings, "effects") == Some("0") => Kind::Still,
            _ if settings::game_mode(settings) => Kind::Still,
            Some("rays") if matches!(Picture::new(settings), Picture::Aurora(_)) => Kind::Rays,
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
        if kind == Kind::Rays {
            // Below the top bar too, which lets the light through.
            (new.area.y, new.area.h) = (0, area.y + area.h);
        }
        if new.exists() && kind != Kind::Rays {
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

    /// Goes on where `old` was.
    /// Goes on where `old` was. With the same kind in the same place nothing jumps: the stars,
    /// snow and fireflies stay where they are.
    pub fn after(mut self, old: &Self) -> Self {
        if (self.kind, self.area) == (old.kind, old.area) {
            (self.dots, self.random) = (old.dots, old.random);
        }
        (self.time, self.last) = (old.time, old.last);
        self
    }

    /// Time of the rays and the first row that is still, for [`Painted::draw`].
    pub fn rays(&self) -> Option<(u64, i32)> {
        (self.kind == Kind::Rays && self.exists()).then_some((self.time, self.area.y + self.area.h))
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
        if self.kind == Kind::Rays {
            self.time += ms as u64;
            let mut areas = [Rect::new(0, 0, 0, 0); DOTS];
            areas[0] = self.area;
            return areas;
        }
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
        if self.kind == Kind::Rays {
            return;
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_are_kept() {
        let look = Look {
            color: 3,
            dark: 16,
            curtains: false,
        };
        let curtains = Look {
            curtains: true,
            ..look
        };
        for picture in [
            Picture::Night,
            Picture::Aurora(Look::default()),
            Picture::Aurora(look),
            Picture::Aurora(curtains),
            Picture::File(0),
            Picture::File(1234),
        ] {
            use_picture(picture);
            assert_eq!(super::picture(), picture);
        }
        let new = Picture::new;
        assert_eq!(new("picture=file:1234\n"), Picture::File(1234));
        assert_eq!(new("picture=file\n"), Picture::File(0));
        assert_eq!(
            new("picture=aurora\naurora_color=10\n"),
            Picture::Aurora(Look::default())
        );
        let dark = "picture=aurora\naurora_color=3\naurora_time=dark\n";
        assert_eq!(new(dark), Picture::Aurora(look));
        let dark = "picture=curtains\naurora_color=3\naurora_time=dark\n";
        assert_eq!(new(dark), Picture::Aurora(curtains));
    }
}
