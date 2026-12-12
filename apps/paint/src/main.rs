#![no_std]
#![no_main]

//! Draws pictures. Saves them as PNG files.

mod picture;

use core::fmt::Write;

use libdelta::delta_abi::{KeyCode, LAUNCH_FOLDER, pointer_btn};
use libdelta::{Result, fs, println};
use libdelta_ui::client::{self, Event, MenuBar, Pointer, Window};
use libdelta_ui::i18n::tr;
use libdelta_ui::icons::{self, Icon};
use libdelta_ui::{
    ACCENT, ACCENT_DIM, BG, BORDER, Canvas, MUTED, PANEL, PANEL_ALT, Rect, TEXT, Text, font,
};
use libvector::{ONE, Point};
use picture::{NOTHING, Picture, WHITE};

const WIDTH: usize = 760;
const HEIGHT: usize = 440;
/// Tools at the left side.
const SIDE: i32 = 52;
const BUTTON: i32 = 36;
/// Colors below the picture.
const BOTTOM: i32 = 56;
/// Around the picture.
const EDGE: i32 = 8;

const COLORS: [u32; 20] = [
    0x0014_1414,
    0x006B_7280,
    0x008A_4B12,
    0x00D6_2828,
    0x00F2_7A1A,
    0x00FA_C51C,
    0x0034_A853,
    0x0012_9C93,
    0x0023_6FE0,
    0x007A_3FD6,
    0x00FF_FFFF,
    0x00C3_CAD5,
    0x00D9_A066,
    0x00FF_8A8A,
    0x00FF_C08A,
    0x00FF_EC99,
    0x009B_E3A8,
    0x008A_E0E6,
    0x0096_C2FF,
    0x00F0_8ACB,
];
const COLOR: i32 = 18;
const COLORS_START: i32 = SIDE + 48;
const SIZES: [i32; 2] = [1, 60];
const KNOB: i32 = 18;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tool {
    Brush,
    Eraser,
    Line,
    Rectangle,
    Ellipse,
    Fill,
    Undo,
    Redo,
}

use Tool::{Brush, Ellipse, Eraser, Fill, Line, Rectangle, Redo, Undo};

const TOOLS: [(Tool, &Icon); 8] = [
    (Brush, &icons::BRUSH),
    (Eraser, &icons::ERASER),
    (Line, &icons::STROKE),
    (Rectangle, &icons::SQUARE),
    (Ellipse, &icons::RING),
    (Fill, &icons::BUCKET),
    (Undo, &icons::UNDO),
    (Redo, &icons::REDO),
];

impl Tool {
    fn name(self) -> &'static str {
        match self {
            Brush => tr("Brush", "Pędzel"),
            Eraser => tr("Eraser", "Gumka"),
            Line => tr("Line", "Linia"),
            Rectangle => tr("Rectangle", "Prostokąt"),
            Ellipse => tr("Ellipse", "Elipsa"),
            Fill => tr("Fill", "Wypełnienie"),
            Undo => tr("Undo", "Cofnij"),
            Redo => tr("Redo", "Ponów"),
        }
    }
}

// Items of the menus that have no key.
const OPEN: char = 'o';

fn menus(bar: &mut MenuBar) {
    bar.menu(tr("File", "Plik"))
        .item(
            tr("New picture\tCtrl+N", "Nowy obrazek\tCtrl+N"),
            KeyCode::CtrlN,
            '\0',
        )
        .item(tr("Open…", "Otwórz…"), KeyCode::MenuAction, OPEN)
        .item(tr("Save\tCtrl+S", "Zapisz\tCtrl+S"), KeyCode::CtrlS, '\0');
    bar.menu(tr("Edit", "Edycja"))
        .item(tr("Undo\tCtrl+Z", "Cofnij\tCtrl+Z"), KeyCode::CtrlZ, '\0')
        .item(tr("Redo\tCtrl+Y", "Ponów\tCtrl+Y"), KeyCode::CtrlY, '\0');
}

enum Held {
    Nothing,
    /// The last two points of a line that is drawn by hand.
    Hand([Point; 2]),
    /// Start of a shape, and where it is now.
    Shape(Point, Rect),
    Size,
}

struct Paint {
    /// Size of the window.
    width: i32,
    height: i32,
    picture: Picture,
    path: Text<64>,
    /// The file was opened and not made here, so it only changes if the user saves it.
    foreign: bool,
    changed: bool,
    status: Text<40>,
    tool: Tool,
    color: u32,
    size: i32,
    held: Held,
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    match run() {
        Ok(()) => 0,
        Err(code) => {
            println!("Paint ended: error {code}");
            1
        }
    }
}

fn run() -> Result<()> {
    let path = Window::argument()?;
    let mut window = Window::growable("Paint", WIDTH, HEIGHT)?;
    window.reports_close = true;
    window.set_menus(menus);
    let (width, height) = (window.canvas().width(), window.canvas().height());
    let room = room(width, height);
    let mut paint = Paint {
        width,
        height,
        picture: Picture::new(room.w as usize, room.h as usize)?,
        path: Text::default(),
        foreign: false,
        changed: false,
        status: Text::default(),
        tool: Brush,
        color: COLORS[0],
        size: 6,
        held: Held::Nothing,
    };
    if !path.is_empty() {
        paint.open(&path);
    }
    let mut change = Rect::new(0, 0, width, height);
    loop {
        if !change.is_empty() {
            let mut canvas = window.canvas();
            canvas.set_clip(change);
            paint.draw(&mut canvas);
            window.present_part(change);
        }
        let event = window.event_over(1000, |x, y| Pointer::hand(paint.is_button(x, y)));
        change = match event {
            Some(Event::Close) => {
                paint.keep();
                return Ok(());
            }
            Some(event) => paint.react(event),
            None => NOTHING,
        };
    }
}

/// For the picture.
fn room(width: i32, height: i32) -> Rect {
    let (w, h) = (width - SIDE - 2 * EDGE, height - BOTTOM - 2 * EDGE);
    Rect::new(SIDE + EDGE, EDGE, w, h)
}

fn middle(a: Point, b: Point) -> Point {
    Point::new((a.x + b.x) / 2, (a.y + b.y) / 2)
}

fn tool_area(index: usize) -> Rect {
    Rect::new(
        (SIDE - BUTTON) / 2,
        EDGE + index as i32 * (BUTTON + 4),
        BUTTON,
        BUTTON,
    )
}

impl Paint {
    /// Where the picture is, and smaller if there is not enough room.
    fn area(&self) -> Rect {
        let room = room(self.width, self.height);
        let (w, h) = (self.picture.width, self.picture.height);
        let (mut shown, mut high) = (w, h);
        if w > room.w || h > room.h {
            (shown, high) = match w * room.h > room.w * h {
                true => (room.w, (h * room.w / w).max(1)),
                false => ((w * room.h / h).max(1), room.h),
            };
        }
        let (x, y) = ((room.w - shown) / 2, (room.h - high) / 2);
        Rect::new(room.x + x, room.y + y, shown, high)
    }

    fn whole(&self) -> Rect {
        Rect::new(0, 0, self.width, self.height)
    }

    fn bottom(&self) -> Rect {
        Rect::new(0, self.height - BOTTOM, self.width, BOTTOM)
    }

    fn color_area(&self, index: usize) -> Rect {
        let (column, row) = ((index % 10) as i32, (index / 10) as i32);
        let y = self.height - BOTTOM + 8 + row * (COLOR + 4);
        Rect::new(COLORS_START + column * (COLOR + 5), y, COLOR, COLOR)
    }

    fn slider(&self) -> Rect {
        let x = COLORS_START + 10 * (COLOR + 5) + 20;
        Rect::new(x, self.height - BOTTOM + 14, 150, 28)
    }

    fn is_button(&self, x: i32, y: i32) -> bool {
        (0..TOOLS.len()).any(|i| tool_area(i).contains(x, y))
            || (0..COLORS.len()).any(|i| self.color_area(i).grow(2).contains(x, y))
            || self.slider().contains(x, y)
    }

    /// Point of the picture at a place in the window.
    fn point(&self, x: i32, y: i32) -> Point {
        let area = self.area();
        let part = |at: i32, size: i32, of: i32| {
            (i64::from(at * ONE + ONE / 2) * i64::from(of) / i64::from(size)) as i32
        };
        Point::new(
            part(x - area.x, area.w, self.picture.width),
            part(y - area.y, area.h, self.picture.height),
        )
    }

    /// Where a part of the picture is in the window.
    fn shown(&self, part: Rect) -> Rect {
        let area = self.area();
        let (w, h) = (self.picture.width, self.picture.height);
        let part = part.intersect(self.picture.area());
        if part.is_empty() {
            return NOTHING;
        }
        let (x, y) = (part.x * area.w / w, part.y * area.h / h);
        let right = ((part.x + part.w) * area.w + w - 1) / w;
        let bottom = ((part.y + part.h) * area.h + h - 1) / h;
        Rect::new(area.x + x, area.y + y, right - x, bottom - y)
    }

    fn say(&mut self, text: &str) -> Rect {
        self.status = Text::from(text);
        self.bottom()
    }

    /// Saves changes before something else happens. Opened files stay as they were.
    fn keep(&mut self) -> bool {
        if self.changed && self.foreign {
            self.path = Text::default();
        }
        !self.changed || self.save()
    }

    fn save(&mut self) -> bool {
        // Only PNG can be written.
        let is_png = self.path.ends_with(".png") || self.path.ends_with(".PNG");
        if !is_png {
            let name = tr("Picture", "Obrazek");
            let free = (1..1000).find_map(|number| {
                let mut path = Text::<64>::default();
                let _ = write!(path, "/user/desktop/{name} {number}.png");
                fs::stat(&path).is_err().then_some(path)
            });
            self.path = free.unwrap_or_default();
        }
        let result = self.picture.save(&self.path);
        if let Err(code) = result {
            let _ = client::show_error(&self.path, code);
        }
        let saved = result.is_ok();
        self.changed &= !saved;
        self.foreign &= !saved;
        self.say(match saved {
            true => tr("Saved", "Zapisano"),
            false => tr("Cannot be saved here", "Tu nie można zapisać"),
        });
        saved
    }

    fn open(&mut self, path: &str) {
        if !self.keep() {
            return;
        }
        match Picture::open(path) {
            Ok(picture) => {
                self.picture = picture;
                self.path = Text::from(path);
                (self.foreign, self.changed) = (true, false);
                self.status = Text::default();
            }
            Err(_) => {
                self.say(tr(
                    "No PNG or JPEG picture, or too large",
                    "To nie obrazek PNG ani JPEG albo jest za duży",
                ));
            }
        }
    }

    /// Starts an empty picture.
    fn start_new(&mut self) {
        let room = room(self.width, self.height);
        if self.keep()
            && let Ok(picture) = Picture::new(room.w as usize, room.h as usize)
        {
            self.picture = picture;
            (self.path, self.status) = Default::default();
            self.foreign = false;
        }
    }

    fn choose(&mut self, tool: Tool) {
        let moved = match tool {
            Undo => self.picture.undo(),
            Redo => self.picture.redo(),
            _ => {
                self.tool = tool;
                false
            }
        };
        self.changed |= moved;
        self.status = Text::from(tool.name());
    }

    /// Returns what has to be drawn again.
    fn react(&mut self, event: Event) -> Rect {
        match event {
            Event::Resize { width, height } => {
                (self.width, self.height) = (width, height);
                if self.path.is_empty() && !self.changed {
                    self.start_new();
                }
            }
            Event::Drop { path, .. } => self.open(&path),
            Event::Settings => {}
            Event::Key(KeyCode::MenuAction, OPEN) => {
                let _ = client::open_path(LAUNCH_FOLDER, "/user/desktop");
                return NOTHING;
            }
            Event::Key(KeyCode::CtrlN, _) => self.start_new(),
            Event::Key(KeyCode::CtrlS, _) => {
                self.save();
            }
            Event::Key(KeyCode::CtrlZ, _) => self.choose(Undo),
            Event::Key(KeyCode::CtrlY, _) => self.choose(Redo),
            Event::Click { x, y, buttons } => return self.click(x, y, buttons),
            Event::Drag { x, y, .. } => return self.drag(x, y),
            Event::Release { x, y, .. } => {
                let last = match self.held {
                    // The line ends exactly at the pointer.
                    Held::Hand([before, last]) => {
                        self.stroke(&[middle(before, last), last, self.point(x, y)])
                    }
                    _ => NOTHING,
                };
                self.held = Held::Nothing;
                return last;
            }
            _ => return NOTHING,
        }
        self.whole()
    }

    fn click(&mut self, x: i32, y: i32, buttons: u8) -> Rect {
        if let Some(index) = (0..TOOLS.len()).find(|i| tool_area(*i).contains(x, y)) {
            self.choose(TOOLS[index].0);
            return self.whole();
        }
        let colors = (0..COLORS.len()).find(|i| self.color_area(*i).grow(2).contains(x, y));
        if let Some(index) = colors {
            self.color = COLORS[index];
            return self.bottom();
        }
        if self.slider().contains(x, y) {
            self.held = Held::Size;
            return self.drag(x, y);
        }
        if !self.area().contains(x, y) {
            return NOTHING;
        }
        let point = self.point(x, y);
        let (column, row) = (point.x / ONE, point.y / ONE);
        if buttons & pointer_btn::RIGHT != 0 {
            self.color = self.picture.color(column, row).unwrap_or(self.color);
            return self.bottom();
        }
        if self.picture.begin().is_err() {
            return self.say(tr("Not enough memory", "Za mało pamięci"));
        }
        self.changed = true;
        match self.tool {
            Fill => {
                self.picture.fill(column, row, self.color);
                self.area()
            }
            Brush | Eraser => {
                self.held = Held::Hand([point; 2]);
                self.stroke(&[point])
            }
            _ => {
                self.held = Held::Shape(point, NOTHING);
                NOTHING
            }
        }
    }

    fn drag(&mut self, x: i32, y: i32) -> Rect {
        let point = self.point(x, y);
        match self.held {
            Held::Nothing => NOTHING,
            Held::Size => {
                let area = self.slider();
                let way = (x - area.x - KNOB / 2).clamp(0, area.w - KNOB);
                let [min, max] = SIZES;
                // Small sizes get more room.
                self.size = min + (max - min) * way * way / (area.w - KNOB).pow(2);
                self.bottom()
            }
            Held::Hand([before, last]) => {
                self.held = Held::Hand([last, point]);
                // Round curves instead of corners.
                let (from, to) = (middle(before, last), middle(last, point));
                const STEPS: i32 = 8;
                let points: [Point; STEPS as usize + 1] = core::array::from_fn(|i| {
                    let i = i as i32;
                    let mix = |a: i32, b: i32, c: i32| {
                        let rest = STEPS - i;
                        // Relative to the middle point, so that the numbers stay small.
                        b + ((a - b) * rest * rest + (c - b) * i * i) / (STEPS * STEPS)
                    };
                    Point::new(mix(from.x, last.x, to.x), mix(from.y, last.y, to.y))
                });
                self.stroke(&points)
            }
            Held::Shape(start, old) => {
                self.picture.clear(old);
                let (ends, width, color) = ([start, point], self.size * ONE, self.color);
                let new = match self.tool {
                    Rectangle => self.picture.rectangle(ends, width, color),
                    Ellipse => self.picture.ellipse(ends, width, color),
                    _ => self.picture.line(&ends, width, color),
                };
                self.held = Held::Shape(start, new);
                self.shown(old.union(new))
            }
        }
    }

    fn stroke(&mut self, points: &[Point]) -> Rect {
        let (color, size) = match self.tool {
            Eraser => (WHITE, self.size * 3),
            _ => (self.color, self.size),
        };
        let part = self.picture.line(points, size * ONE, color);
        self.shown(part)
    }

    fn draw(&mut self, canvas: &mut Canvas) {
        let visible = canvas.clip();
        let area = self.area();
        if visible.intersect(area) != visible {
            canvas.fill(self.whole(), BG);
            self.draw_tools(canvas);
            self.draw_bottom(canvas);
        }
        self.draw_picture(canvas, area, visible.intersect(area));
    }

    fn draw_tools(&self, canvas: &mut Canvas) {
        canvas.fill(Rect::new(0, 0, SIDE, self.height - BOTTOM), PANEL);
        for (i, (tool, icon)) in TOOLS.iter().enumerate() {
            let area = tool_area(i);
            if *tool == self.tool {
                canvas.rounded(area, 8, ACCENT_DIM, 255);
                canvas.outline(area, 8, ACCENT);
            }
            canvas.icon(icon, area.x + 6, area.y + 6, 24);
        }
    }

    fn draw_bottom(&self, canvas: &mut Canvas) {
        let area = self.bottom();
        canvas.fill(area, PANEL);
        canvas.fill(Rect::new(0, area.y, area.w, 1), BORDER);
        // A frame makes dark and bright colors visible.
        let mut dot = |area: Rect, color: u32| {
            canvas.rounded(area, area.w / 2, BORDER, 255);
            canvas.rounded(area.grow(-1), area.w / 2 - 1, color, 255);
        };
        dot(Rect::new(SIDE - 4, area.y + 11, 34, 34), self.color);
        for (i, color) in COLORS.iter().enumerate() {
            dot(self.color_area(i), *color);
        }
        let track = self.slider();
        let [min, max] = SIZES;
        let square = ((self.size - min) * (track.w - KNOB).pow(2) / (max - min)).max(0);
        let way = square.unsigned_abs().isqrt() as i32;
        let line = Rect::new(track.x, track.y + track.h / 2 - 3, track.w, 6);
        canvas.rounded(line, 3, PANEL_ALT, 255);
        canvas.rounded(Rect::new(line.x, line.y, way + KNOB / 2, 6), 3, ACCENT, 255);
        let knob = Rect::new(track.x + way, track.y + (track.h - KNOB) / 2, KNOB, KNOB);
        canvas.rounded(knob, KNOB / 2, TEXT, 255);
        let mut size = Text::<16>::default();
        let _ = write!(size, "{} px", self.size);
        let x = track.x + track.w + 10;
        canvas.text(&font::TEXT, x, track.y + 9, &size, TEXT);

        let name = self.path.rsplit_once('/').map_or("", |path| path.1);
        for (text, y, color) in [(name, 12, MUTED), (&self.status, 32, ACCENT)] {
            let x = (area.w - 14 - font::TEXT.width(text)).max(x + 50);
            canvas.text(&font::TEXT, x, area.y + y, text, color);
        }
    }

    /// `part` is what can be seen of `area`.
    fn draw_picture(&mut self, canvas: &mut Canvas, area: Rect, part: Rect) {
        if part.is_empty() {
            return;
        }
        let (w, h) = (self.picture.width, self.picture.height);
        let pixels = self.picture.pixels();
        if (w, h) == (area.w, area.h) {
            return canvas.image(area.x, area.y, pixels, w as usize);
        }
        // Each point is the average of all that it stands for.
        let range = |at: i32, size: i32, of: i32| {
            let start = at * of / size;
            start as usize..((at + 1) * of / size).max(start + 1) as usize
        };
        for y in part.y..part.y + part.h {
            let rows = range(y - area.y, area.h, h);
            for x in part.x..part.x + part.w {
                let columns = range(x - area.x, area.w, w);
                let mut sums = [0; 3];
                for row in rows.clone() {
                    let start = row * w as usize;
                    for pixel in &pixels[start + columns.start..start + columns.end] {
                        sums[0] += pixel >> 16 & 0xFF;
                        sums[1] += pixel >> 8 & 0xFF;
                        sums[2] += pixel & 0xFF;
                    }
                }
                let count = (rows.len() * columns.len()) as u32;
                let [r, g, b] = sums.map(|sum| (sum + count / 2) / count);
                canvas.image(x, y, &[r << 16 | g << 8 | b], 1);
            }
        }
    }
}
