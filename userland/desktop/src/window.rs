//! One window of a program.

use core::sync::atomic::{AtomicBool, Ordering};

use libdelta::delta_abi::{
    DESKTOP_SIDE_SHIFT, DesktopPacket, IpcMessage, KeyCode, MSG_DESKTOP_ACK, pack_msg,
};
use libdelta::{Shm, port_reply};
use libdelta_ui::client::{Pointer, pixels};
use libdelta_ui::flight::Pose;
use libdelta_ui::shadow::Shadow;
use libdelta_ui::{
    Canvas, PANEL, Rect, TEXT, Text, ease_in_out_quad, ease_out_cubic, font, glass, linux, theme,
};

use crate::pictures::Look;
use crate::queue::{Event, Queue};
use crate::shell::Shape;

pub const TITLE_HEIGHT: i32 = 26;
const BUTTON_WIDTH: i32 = 27;
const BUTTON_HEIGHT: i32 = 20;
/// Between the close button and the edge of the window.
const BUTTON_GAP: i32 = 4;

// The title bar is dark, with a light text. Gradients run from top to bottom.
const EDGE: u32 = 0x0046_5370;
const HIGHLIGHT: u32 = 0x0054_6384;
const BAR: [u32; 2] = [0x0034_3F58, 0x0022_2B40];
const QUIET_BAR: [u32; 2] = [0x0026_2E42, 0x001D_2436];
const BUTTON: [u32; 2] = [0x0040_4D6A, 0x002C_3750];
const LIT: [u32; 2] = [0x005C_6C90, 0x0044_5272];
const LIGHT: u32 = 0x00FF_FFFF;
const FADED: u32 = 0x0096_A0B6;
/// The close button under the pointer, in all themes.
const CLOSE: [u32; 2] = [0x00F0_5064, 0x00C4_2238];

/// Shadow of the active window, and of the others.
const SHADOWS: [Shadow; 2] = [
    Shadow {
        reach: 18,
        down: 5,
        strength: 150,
    },
    Shadow {
        reach: 18,
        down: 4,
        strength: 90,
    },
];

/// Round corners of windows of glass, and how wide the glass is around their content.
const GLASS_RADIUS: i32 = 9;
const GLASS_BORDER: i32 = 8;

/// How much of the color of panels covers what is seen through a panel of glass, of 255.
const SIDE_TINT: u8 = 150;

/// Whether windows are of glass, as in the Aurora theme.
static GLASS: AtomicBool = AtomicBool::new(false);

pub fn glassy() -> bool {
    GLASS.load(Ordering::Relaxed)
}

pub fn set_glassy(on: bool) {
    GLASS.store(on, Ordering::Relaxed);
}

/// Width of the border at the sides of the content and below it.
pub fn border() -> i32 {
    if glassy() { GLASS_BORDER } else { 1 }
}

/// How much of its own color the glass of a title bar has, of 255, when the window is active and
/// when not, and without blur, when the text needs more of it.
const TINT: [u8; 2] = [96, 72];
const PLAIN_TINT: [u8; 2] = [165, 135];

/// More blur than this would make a low bar the same everywhere.
pub const MAX_BLUR: usize = 10;

/// Memory for the blurred background of title bars.
pub struct Frost<'a> {
    pub pixels: &'a mut [u32],
    pub scratch: &'a mut [u32],
    /// In pixels, or 0 without blur.
    pub radius: usize,
}

/// How far outside a window its edges can be held.
const GRIP: i32 = 7;
const CORNER: i32 = 18;

/// Movable edge or corner: `x` is -1 on the left and 1 on the right, `y` is 1 at the bottom.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Edge {
    pub x: i32,
    pub y: i32,
}

/// What lies under the pointer.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Title,
    Minimize,
    /// Fills the screen or goes back.
    Maximize,
    Close,
    Edge(Edge),
    Content,
}

/// How long menus take to appear.
pub const MOTION_MS: u64 = 170;

/// How long windows take to appear and to vanish.
const OPEN_MS: u64 = 250;
const CLOSE_MS: u64 = 200;

/// Windows that appear or vanish are this much smaller at first or at last, and lean back this
/// much (see [`Pose::tilt`]).
const SMALLER: f32 = 0.12;
const TILT: f32 = 0.14;

/// A window that appears or vanishes.
#[derive(Clone, Copy)]
pub struct Motion {
    start: u64,
    vanishes: bool,
    /// Its slot in the dock, when it is minimized or comes from there.
    slot: Option<Rect>,
}

impl Motion {
    pub fn new(now: u64, vanishes: bool, slot: Option<Rect>) -> Self {
        Self {
            start: now,
            vanishes,
            slot,
        }
    }

    fn length(&self) -> u64 {
        if self.vanishes && self.slot.is_none() {
            CLOSE_MS
        } else {
            OPEN_MS
        }
    }

    pub fn ended(&self, now: u64) -> bool {
        now >= self.start + self.length()
    }
}

/// Menu of a program in the top bar.
#[derive(Clone, Copy, Default)]
pub struct ProgramMenu {
    pub title: Text<20>,
    /// Their numbers for the program, and texts.
    pub items: [(u8, Text<40>); MAX_ITEMS],
    pub count: usize,
}

pub const MAX_ITEMS: usize = 8;
const MAX_MENUS: usize = 4;

pub struct Window {
    pub pid: u64,
    /// Which window of the program it is, or 0 if it has only one.
    pub sub: u8,
    /// Newer windows have higher numbers.
    pub number: u32,
    /// Windows that were active later have higher numbers.
    pub used: u32,
    title: [u8; 64],
    title_len: usize,
    frame: Shm,
    /// Where the picture is on the screen.
    pub content: Rect,
    /// The program has drawn something.
    pub ready: bool,
    pub minimized: bool,
    /// It belongs to an account that does not use the computer now.
    pub away: bool,
    /// The program was told to end.
    pub closing: bool,
    events: Queue,
    /// Request for the next event, and when to give up.
    reader: Option<(IpcMessage, u64)>,
    /// Program that waits until its picture is on the screen.
    pub presenter: Option<IpcMessage>,
    /// The program hears when its picture is on the screen, and it is now.
    pub tells: bool,
    pub shown: bool,
    /// The program has closed it, and it only vanishes.
    pub gone: bool,
    /// Also gets movements without a button.
    pub hovers: bool,
    /// Pointer is locked to the center of this window (hidden cursor, relative deltas).
    pub pointer_locked: bool,
    /// Also gets [`KeyCode::KeyDown`] and [`KeyCode::KeyUp`] (games, SDL).
    pub raw_keys: bool,
    /// Plays music, and wants the keys for it.
    pub media_keys: bool,
    /// Automatically activates Game Mode while this window is visible.
    pub game_mode: bool,
    /// The name of its program for people who look for an icon, as [`ICON_OF_WINDOW`] says, and the
    /// icon once it was found.
    ///
    /// [`ICON_OF_WINDOW`]: libdelta::delta_abi::ICON_OF_WINDOW
    pub program: Text<64>,
    pub look: Option<Look>,
    /// What the program is called, for all places but its title bar: as its title says, and from the
    /// list of programs. Both are empty for programs of our system.
    said: Text<40>,
    listed: Text<40>,
    /// What the program wants the pointer to look like.
    pub pointer: Shape,
    /// The window that this menu belongs to.
    pub parent: Option<u32>,
    pub resizable: bool,
    /// Stays above the others.
    pub on_top: bool,
    /// No title bar and no border.
    pub borderless: bool,
    /// Premultiplied ARGB8888 content alpha-blended onto what lies behind it.
    pub alpha: bool,
    /// What the program has asked for.
    pub flags: u32,
    /// Size that the user wants.
    wanted: (i32, i32),
    /// Size that the program was told and has not used yet.
    asked: Option<(i32, i32)>,
    /// The right edge stays where it is when the size changes.
    pub from_left: bool,
    /// Where the picture moves when the size changes.
    place: Option<(i32, i32)>,
    /// Picture of another size that is not finished, and whether it has no border.
    next: Option<(Shm, i32, i32, bool)>,
    /// Place before the window has filled the screen.
    restore: Option<Rect>,
    pub motion: Option<Motion>,
    /// Path for the next [`KeyCode::Drop`].
    pub dropped: Text<64>,
    pub menus: [ProgramMenu; MAX_MENUS],
}

impl Window {
    pub fn new(pid: u64, number: u32, request: &DesktopPacket, frame: Shm, content: Rect) -> Self {
        Self {
            pid,
            sub: request.key_ch,
            number,
            used: 0,
            title: request.text,
            title_len: usize::from(request.text_len).min(request.text.len()),
            frame,
            content,
            ready: false,
            minimized: false,
            away: false,
            closing: false,
            events: Queue::new(),
            reader: None,
            presenter: None,
            tells: false,
            shown: false,
            gone: false,
            hovers: request.key_ch > 0,
            pointer_locked: false,
            raw_keys: request.key_ch > 0,
            media_keys: false,
            game_mode: false,
            program: Text::default(),
            look: None,
            said: Text::default(),
            listed: Text::default(),
            pointer: Shape::Program(Pointer::Arrow),
            parent: None,
            resizable: false,
            on_top: false,
            borderless: false,
            alpha: false,
            flags: 0,
            wanted: (content.w, content.h),
            asked: None,
            from_left: false,
            place: None,
            next: None,
            restore: None,
            motion: None,
            dropped: Text::default(),
            menus: Default::default(),
        }
    }

    /// Whether requests of a program mean this window.
    pub fn is(&self, (pid, sub): (u64, u8)) -> bool {
        self.pid == pid && self.sub == sub && !self.gone
    }

    pub fn set_title(&mut self, request: &DesktopPacket) {
        self.title = request.text;
        self.title_len = usize::from(request.text_len).min(request.text.len());
        self.find_said();
    }

    /// Which program this window belongs to, as [`Self::program`] says.
    pub fn set_program(&mut self, program: &str) {
        if *self.program == *program {
            return;
        }
        self.program = Text::from(program);
        self.said = Text::default();
        self.listed = linux::name_in_menu(program)
            .unwrap_or_else(|| linux::name_of_class(program.lines().next().unwrap_or("")));
        self.find_said();
    }

    /// The first name stays: later titles may be too long to have it at their end.
    fn find_said(&mut self) {
        if self.said.is_empty() {
            let name = linux::name_in_title(self.name(), &self.program);
            self.said = Text::from(name.unwrap_or(""));
        }
    }

    /// Changes the menus as Deck does: removes all, starts one, or adds an item.
    pub fn set_menu(&mut self, packet: &DesktopPacket) {
        let Some(index) = packet.reserved.checked_sub(1) else {
            self.menus = Default::default();
            return;
        };
        let Some(menu) = self.menus.get_mut(usize::from(index)) else {
            return;
        };
        let text = packet.text_str();
        if packet.key_kind == 1 {
            *menu = ProgramMenu::default();
            menu.title = Text::from(text);
        } else if let Some(item) = menu.items.get_mut(menu.count) {
            *item = (packet.arg as u8, Text::from(text));
            menu.count += 1;
        }
    }

    /// Title as the program has given it.
    pub fn name(&self) -> &str {
        core::str::from_utf8(&self.title[..self.title_len]).unwrap_or("")
    }

    pub fn title(&self) -> &str {
        match core::str::from_utf8(&self.title[..self.title_len]) {
            Ok(title) if !title.is_empty() => crate::shell::translated(title),
            _ => "Program",
        }
    }

    /// The name of its program, which is shorter than the title of a page or file.
    pub fn program_name(&self) -> &str {
        let names = [&*self.said, &*self.listed];
        let name = names.into_iter().find(|name| !name.is_empty());
        name.unwrap_or_else(|| self.title())
    }

    pub fn open(&self) -> bool {
        self.ready && !self.closing && !self.away
    }

    pub fn visible(&self) -> bool {
        self.open() && !self.minimized
    }

    pub fn drawn(&self) -> bool {
        self.visible() || self.ready && !self.away && self.motion.is_some_and(|m| m.vanishes)
    }

    /// The window with its shadow.
    pub fn covered(&self) -> Rect {
        SHADOWS[0].area(self.outer())
    }

    /// Everything that a window covers while it moves.
    pub fn motion_area(&self) -> Rect {
        let slot = self.motion.and_then(|motion| motion.slot);
        let area = self.covered();
        slot.map_or(area, |slot| area.union(SHADOWS[0].area(slot)))
    }

    /// How the moving window looks.
    pub fn pose(&self, now: u64) -> Option<Pose> {
        let motion = self.motion?;
        let length = motion.length();
        let part = now.saturating_sub(motion.start).min(length) * 65_536 / length;
        let part = match (motion.slot, motion.vanishes) {
            (None, _) => ease_out_cubic(part as u32),
            (Some(_), _) => ease_in_out_quad(part as u32),
        };
        // 1 when nothing of it is left.
        let away = if motion.vanishes { part } else { 65_536 - part } as f32 / 65_536.0;
        let outer = self.outer();
        let Rect { x, y, w, h } = outer;
        let (size, middle, tilt) = match motion.slot {
            Some(slot) => {
                let size = 1.0 + (slot.w as f32 / w.max(1) as f32 - 1.0) * away;
                let way = |from: i32, to: i32| from + ((to - from) as f32 * away) as i32;
                let x = way(x + w / 2, slot.x + slot.w / 2);
                (size, (x, way(y + h / 2, slot.y + slot.h / 2)), 0.0)
            }
            None => (1.0 - SMALLER * away, (x + w / 2, y + h / 2), TILT * away),
        };
        let (w, h) = ((w as f32 * size) as i32, (h as f32 * size) as i32);
        Some(Pose {
            area: Rect::new(middle.0 - w / 2, middle.1 - h / 2, w, h),
            tilt,
            alpha: 255 - (away * 255.0) as u8,
        })
    }

    /// Content, border and title bar.
    pub fn outer(&self) -> Rect {
        if self.borderless {
            return self.content;
        }
        let Rect { x, y, w, h } = self.content;
        let border = border();
        Rect::new(
            x - border,
            y - TITLE_HEIGHT,
            w + 2 * border,
            h + TITLE_HEIGHT + border,
        )
    }

    /// What nothing below can be seen through.
    pub fn solid(&self) -> Rect {
        if self.alpha {
            return Rect::new(0, 0, 0, 0);
        }
        if !glassy() {
            return self.outer();
        }
        let side = self.side();
        let Rect { x, y, w, h } = self.content;
        Rect::new(x + side, y, w - side, h)
    }

    /// Width of the panel of glass at the left edge of the content.
    pub fn side(&self) -> i32 {
        match glassy() && !self.borderless {
            true => ((self.flags >> DESKTOP_SIDE_SHIFT) & 0xFFF).min(self.content.w as u32) as i32,
            false => 0,
        }
    }

    /// On-screen area of the glass sidebar (Settings, Help), if any.
    pub fn glass_side(&self, screen: Rect) -> Option<Rect> {
        let side = self.side();
        if side <= 0 {
            return None;
        }
        let strip =
            Rect::new(self.content.x, self.content.y, side, self.content.h).intersect(screen);
        (!strip.is_empty()).then_some(strip)
    }

    pub fn part(&self, x: i32, y: i32) -> Option<Part> {
        let outer = self.outer();
        if !outer.contains(x, y) {
            return self.edge(x, y).map(Part::Edge);
        }
        if y >= self.content.y {
            return Some(Part::Content);
        }
        let buttons = (1..).zip(self.buttons());
        // The whole height of the title bar counts.
        let mut buttons = buttons.filter(|(index, _)| x >= Self::button(outer, *index).x);
        Some(buttons.next().map_or(Part::Title, |button| button.1))
    }

    /// Buttons of the title bar, from the right. Windows of a fixed size cannot fill the screen.
    fn buttons(&self) -> impl Iterator<Item = Part> + use<> {
        let resizable = self.resizable;
        let all = [Part::Close, Part::Maximize, Part::Minimize];
        all.into_iter()
            .filter(move |part| resizable || *part != Part::Maximize)
    }

    /// Place of a button, counted from the right, beginning with 1. Neighbours touch.
    fn button(outer: Rect, index: i32) -> Rect {
        let x = outer.x + outer.w - BUTTON_GAP - index * BUTTON_WIDTH;
        Rect::new(x, outer.y + 1, BUTTON_WIDTH, BUTTON_HEIGHT)
    }

    /// Draws what is on a button.
    fn sign(&self, canvas: &mut Canvas, area: Rect, part: Part, color: u32) {
        let (x, y) = (area.x + area.w / 2, area.y + area.h / 2);
        match part {
            Part::Close => canvas.text_centered(&font::TITLE, area, "×", color),
            Part::Minimize => canvas.fill(Rect::new(x - 5, y + 3, 9, 2), color),
            Part::Maximize if self.restore.is_some() => {
                // Two windows, one behind the other.
                let sheet = Rect::new(x - 5, y - 2, 8, 7);
                frame(canvas, sheet, color);
                canvas.fill(Rect::new(x - 2, y - 5, 8, 2), color);
                canvas.fill(Rect::new(x + 5, y - 5, 1, 7), color);
                canvas.fill(Rect::new(x + 4, y + 1, 1, 1), color);
            }
            Part::Maximize => frame(canvas, Rect::new(x - 5, y - 5, 10, 10), color),
            _ => {}
        }
    }

    fn edge(&self, x: i32, y: i32) -> Option<Edge> {
        let outer = self.outer();
        if !self.resizable || !outer.grow(GRIP).contains(x, y) || y < outer.y {
            return None;
        }
        let (right, bottom) = (outer.x + outer.w, outer.y + outer.h);
        let reach = if y >= bottom { CORNER } else { 0 };
        let side = i32::from(x >= right - reach) - i32::from(x < outer.x + reach);
        let low = y >= bottom || (side != 0 && y >= bottom - CORNER);
        Some(Edge {
            x: side,
            y: low.into(),
        })
    }

    /// Shows or hides the title bar and the border. `full` is where windows fill the screen before
    /// and after that.
    pub fn toggle_border(&mut self, full: [Rect; 2]) {
        self.borderless = !self.borderless;
        if self.content == full[0] {
            self.refill(full[1]);
        }
        // The title bar needs its place below the top bar.
        for place in [Some(&mut self.content), self.restore.as_mut()]
            .into_iter()
            .flatten()
        {
            place.y = place.y.max(full[1].y);
        }
    }

    /// Asks the program for a picture of another size.
    pub fn resize(&mut self, width: i32, height: i32) {
        self.restore = None;
        self.wanted = (width, height);
        self.ask_size();
    }

    fn ask_size(&mut self) {
        let (x, y) = self.wanted;
        if self.asked.is_none() && (x, y) != (self.content.w, self.content.h) {
            self.asked = Some(self.wanted);
            let kind = KeyCode::Resize;
            self.send(Event { kind, ch: 0, x, y });
        }
    }

    /// Forgets a request that the program has not answered.
    pub fn start_resize(&mut self, from_left: bool) {
        self.asked = None;
        self.place = None;
        self.from_left = from_left;
    }

    /// Fills `room`, or goes back to the size before. Returns whether it is full now.
    pub fn toggle_full(&mut self, room: Rect) -> bool {
        self.start_resize(false);
        let old = self.restore;
        let new = old.unwrap_or(room);
        if (new.w, new.h) == (self.content.w, self.content.h) {
            return true;
        }
        let content = self.content;
        self.place = Some((new.x, new.y));
        self.resize(new.w, new.h);
        self.restore = old.is_none().then_some(content);
        old.is_none()
    }

    /// Goes on filling the screen, which has more or less room now.
    pub fn refill(&mut self, room: Rect) {
        let restore = self.restore;
        self.start_resize(false);
        self.place = Some((room.x, room.y));
        self.resize(room.w, room.h);
        self.restore = restore;
    }

    /// Comes back into `room` after the screen has changed its size, or to its middle.
    pub fn fit(&mut self, room: Rect, centered: bool) {
        let place = |area: Rect| {
            let at = |at: i32, start: i32, room: i32, size: i32| match centered {
                true => start + ((room - size) / 2).max(0),
                false => at.min(start + room - size).max(start),
            };
            let x = at(area.x, room.x, room.w, area.w);
            Rect::new(x, at(area.y, room.y, room.h, area.h), area.w, area.h)
        };
        self.restore = self.restore.map(place);
        self.content = place(self.content);
        let Rect { x, y, w, h } = self.content;
        if self.resizable && (w > room.w || h > room.h) {
            self.start_resize(false);
            self.place = Some((x, y));
            self.resize(w.min(room.w), h.min(room.h));
        }
    }

    /// `room` is where windows may be.
    pub fn set_next(
        &mut self,
        frame: Shm,
        (width, height): (i32, i32),
        room: Rect,
        borderless: bool,
    ) {
        if self.asked.is_none() {
            // The program itself wants another size.
            let place =
                |at: i32, start: i32, room: i32, size: i32| at.min(start + room - size).max(start);
            let x = place(self.content.x, room.x, room.w, width);
            let y = place(self.content.y, room.y, room.h, height);
            self.place = Some((x, y));
        }
        self.next = Some((frame, width, height, borderless));
    }

    /// Where the next picture of a menu goes, whatever its size.
    pub fn place_at(&mut self, x: i32, y: i32) {
        self.place = Some((x, y));
    }

    /// Whether it is higher than others of its kind: 0 is a usual window.
    pub fn level(&self) -> u8 {
        match self.parent {
            Some(_) => 2,
            None => self.on_top.into(),
        }
    }

    /// Shows the picture of another size if there is one. Returns whether there was.
    pub fn take_next(&mut self) -> bool {
        let Some((frame, w, h, borderless)) = self.next.take() else {
            return false;
        };
        let Rect { x, y, .. } = self.content;
        let x = if self.from_left {
            x + self.content.w - w
        } else {
            x
        };
        let (x, y) = self.place.take().unwrap_or((x, y));
        self.content = Rect::new(x, y, w, h);
        self.frame = frame;
        self.borderless = borderless;
        if self.asked.take().is_none_or(|asked| asked == self.wanted) {
            self.wanted = (w, h);
        }
        self.ask_size();
        true
    }

    /// Title bar of glass on a screen. What is below it is blurred, so it is drawn as a whole.
    pub fn glass_bar(&self, screen: Rect) -> Option<Rect> {
        let outer = self.outer();
        let bar = Rect::new(outer.x, outer.y, outer.w, TITLE_HEIGHT);
        let bar = bar.intersect(screen);
        (glassy() && !self.borderless && !bar.is_empty()).then_some(bar)
    }

    /// Radius of the corners.
    pub fn radius(&self) -> i32 {
        if glassy() && !self.borderless {
            GLASS_RADIUS
        } else {
            0
        }
    }

    /// Draws the shadow of the window at `area`, with `part` of 255 of its strength.
    pub fn draw_shadow(&self, canvas: &mut Canvas, focused: bool, area: Rect, part: u8) {
        if self.borderless && self.alpha {
            return;
        }
        let shadow = SHADOWS[usize::from(!focused)];
        let strength = (u32::from(shadow.strength) * u32::from(part) / 255) as u8;
        let shadow = Shadow { strength, ..shadow };
        shadow.draw(canvas, area, self.radius());
    }

    /// Draws the window without its shadow.
    pub fn draw(
        &mut self,
        canvas: &mut Canvas,
        focused: bool,
        hovered: Option<Part>,
        frost: Frost,
        side_buf: &mut [u32],
        side_scratch: &mut [u32],
    ) {
        let outer = self.outer();
        if self.borderless {
            return self.draw_content(canvas, 0, side_buf, side_scratch);
        }
        if glassy() {
            let blur = frost.radius;
            self.draw_glass(canvas, focused, hovered, frost);
            return self.draw_content(canvas, blur, side_buf, side_scratch);
        }
        canvas.fill(outer, EDGE);
        let bar = Rect::new(outer.x + 1, outer.y + 1, outer.w - 2, TITLE_HEIGHT - 2);
        gradient(canvas, bar, if focused { BAR } else { QUIET_BAR });
        canvas.fill(Rect::new(bar.x, bar.y, bar.w, 1), HIGHLIGHT);
        let color = if focused { LIGHT } else { FADED };
        let mut left = bar.x + bar.w;
        for (index, part) in (1..).zip(self.buttons()) {
            // Neighbouring buttons share an edge.
            let area = Self::button(outer, index);
            canvas.fill(Rect::new(area.x - 1, area.y, area.w + 1, area.h + 1), EDGE);
            let inner = Rect::new(area.x, area.y, area.w - 1, area.h);
            let lit = hovered == Some(part);
            let colors = match part {
                Part::Close if lit => CLOSE,
                _ if lit => LIT,
                _ if focused => BUTTON,
                _ => QUIET_BAR,
            };
            gradient(canvas, inner, colors);
            self.sign(canvas, inner, part, if lit { LIGHT } else { color });
            left = area.x;
        }
        let clip = canvas.clip();
        let room = Rect::new(bar.x + 6, bar.y, left - bar.x - 12, bar.h);
        canvas.set_clip(clip.intersect(room));
        canvas.text(&font::TEXT, room.x, outer.y + 8, self.title(), color);
        canvas.set_clip(clip);
        self.draw_content(canvas, 0, side_buf, side_scratch);
    }

    /// The frame of clear glass with the title. The content covers its middle.
    fn draw_glass(&self, canvas: &mut Canvas, focused: bool, hovered: Option<Part>, frost: Frost) {
        let outer = self.outer();
        let clip = canvas.clip();
        let sides = outer.h - TITLE_HEIGHT - GLASS_BORDER;
        let top = Rect::new(outer.x, outer.y, outer.w, TITLE_HEIGHT);
        let bottom = outer.y + outer.h - GLASS_BORDER;
        let right = outer.x + outer.w - GLASS_BORDER;
        let inactive = usize::from(!focused);
        let all = Rect::new(0, 0, canvas.width(), canvas.height());
        let bar = self.glass_bar(all).unwrap_or(top);
        // Only a whole bar can be blurred, because of what is next to the edge of a part.
        let Frost {
            pixels,
            scratch,
            radius,
        } = frost;
        let blurred = radius > 0
            && bar.intersect(clip) == bar
            && canvas.frost(bar, PANEL, (TINT[inactive], radius), pixels, scratch);
        for part in [
            top,
            Rect::new(outer.x, self.content.y, GLASS_BORDER, sides),
            Rect::new(right, self.content.y, GLASS_BORDER, sides),
            Rect::new(outer.x, bottom, outer.w, GLASS_BORDER),
        ] {
            canvas.set_clip(clip.intersect(part));
            let tint = if radius > 0 { TINT } else { PLAIN_TINT };
            if part == top && blurred {
                // Where the bar goes over the edge of the screen it has no corners.
                let corners = if bar == top { GLASS_RADIUS } else { 0 };
                canvas.glass_parts(bar, [corners, 0], pixels);
            } else {
                canvas.rounded(outer, GLASS_RADIUS, PANEL, tint[inactive]);
            }
            glass::shine(canvas, outer, GLASS_RADIUS, if focused { 256 } else { 150 });
            glass::rim(canvas, outer, GLASS_RADIUS);
        }
        canvas.set_clip(clip.intersect(top));
        // One piece of glass for all buttons, light at the top and with a bright edge.
        let count = self.buttons().count() as i32;
        let first = Self::button(outer, count);
        let all = Rect::new(
            first.x,
            outer.y + 4,
            count * BUTTON_WIDTH,
            BUTTON_HEIGHT - 2,
        );
        canvas.rounded(
            all,
            5,
            theme::tinted(0x006A_52C8),
            if focused { 225 } else { 90 },
        );
        for (index, part) in (1..).zip(self.buttons()) {
            let button = Self::button(outer, index);
            let area = Rect::new(button.x, all.y, button.w, all.h);
            if hovered == Some(part) {
                canvas.set_clip(clip.intersect(area));
                let (color, alpha) = match part {
                    Part::Close => (0x00E4_2A44, 255),
                    _ => (theme::tinted(0x00B4_A2FF), 130),
                };
                canvas.rounded(all, 5, color, alpha);
                canvas.set_clip(clip.intersect(top));
            }
            if index < count {
                canvas.tint(Rect::new(area.x, all.y + 1, 1, all.h - 2), 0x00FF_FFFF, 90);
            }
        }
        let half = Rect::new(all.x + 1, all.y + 1, all.w - 2, all.h / 2 - 1);
        canvas.rounded_parts(half, [4, 2], 0x00FF_FFFF, 62);
        let edge = if focused { 0x00D8_CCFF } else { 0x009C_8CD0 };
        canvas.outline(all, 5, theme::tinted(edge));
        for (index, part) in (1..).zip(self.buttons()) {
            let button = Self::button(outer, index);
            let area = Rect::new(button.x, all.y, button.w, all.h);
            self.sign(canvas, area, part, TEXT);
        }
        let room = Rect::new(outer.x + 10, outer.y, all.x - outer.x - 18, top.h);
        canvas.set_clip(clip.intersect(room));
        let color = if focused {
            0x00FF_FFFF
        } else {
            theme::tinted(0x00D0_C6EC)
        };
        canvas.shadowed(&font::TEXT, room.x, outer.y + 8, self.title(), color);
        canvas.set_clip(clip);
    }

    /// Draws only the picture from the program.
    pub fn draw_content(
        &mut self,
        canvas: &mut Canvas,
        blur: usize,
        buf: &mut [u32],
        scratch: &mut [u32],
    ) {
        let clip = canvas.clip();
        let side = self.side();
        let Rect { x, y, w, h } = self.content;
        let main = Rect::new(x + side, y, w - side, h);
        canvas.set_clip(clip.intersect(main));
        if self.alpha {
            let visible =
                main.intersect(clip)
                    .intersect(Rect::new(0, 0, canvas.width(), canvas.height()));
            let width = canvas.width();
            let source = pixels(&mut self.frame);
            let screen = canvas.pixels_mut();
            for row in visible.y..visible.y + visible.h {
                let from = ((row - y) * w + visible.x - x) as usize;
                let to = (row * width + visible.x) as usize;
                let count = visible.w as usize;
                let (Some(from), Some(to)) = (
                    source.get(from..from + count),
                    screen.get_mut(to..to + count),
                ) else {
                    continue;
                };
                for (dst, &src) in to.iter_mut().zip(from) {
                    let a = src >> 24;
                    if a == 255 {
                        *dst = src & 0x00FF_FFFF;
                    } else if a > 0 {
                        *dst = over_premul(src, *dst);
                    }
                }
            }
        } else {
            canvas.image(x, y, pixels(&mut self.frame), w as usize);
        }
        if side > 0 {
            // Glass where the program has left the color of panels, and its picture elsewhere.
            let strip = Rect::new(x, y, side, h);
            let screen = Rect::new(0, 0, canvas.width(), canvas.height());
            let vis = strip.intersect(screen);
            canvas.set_clip(clip.intersect(strip));
            if blur > 0
                && !vis.is_empty()
                && vis.intersect(clip) == vis
                && canvas.frost(vis, PANEL, (SIDE_TINT, blur), buf, scratch)
            {
                canvas.glass(vis, 0, buf);
            } else {
                canvas.tint(strip, PANEL, SIDE_TINT);
            }
            glass::shine(canvas, strip, 0, 150);
            let key = theme::chosen(PANEL);
            let visible = strip.intersect(clip);
            let width = canvas.width();
            let source = pixels(&mut self.frame);
            let screen = canvas.pixels_mut();
            for row in visible.y..visible.y + visible.h {
                let from = ((row - y) * w + visible.x - x) as usize;
                let to = (row * width + visible.x) as usize;
                let count = visible.w as usize;
                let (Some(from), Some(to)) = (
                    source.get(from..from + count),
                    screen.get_mut(to..to + count),
                ) else {
                    continue;
                };
                for (pixel, color) in to.iter_mut().zip(from) {
                    if *color != key {
                        *pixel = *color;
                    }
                }
            }
        }
        canvas.set_clip(clip);
    }

    /// Sends an event to the program.
    pub fn send(&mut self, event: Event) {
        self.events.push(event);
        self.answer_reader(0);
    }

    /// Answers when there is an event, or `wait_until` has passed.
    pub fn read(&mut self, request: IpcMessage, wait_until: u64) {
        self.reader = Some((request, wait_until));
    }

    pub fn answer_reader(&mut self, now: u64) {
        let Some((request, wait_until)) = self.reader else {
            return;
        };
        let event = self.events.pop();
        if event.is_some() || now >= wait_until {
            self.reader = None;
            let event = event.unwrap_or(Event::key(KeyCode::None, 0));
            let mut packet = event.packet();
            if event.kind == KeyCode::Drop {
                let path = self.dropped.as_bytes();
                packet.text[..path.len()].copy_from_slice(path);
                packet.text_len = path.len() as u8;
            }
            let _ = port_reply(&request, &pack_msg(MSG_DESKTOP_ACK, &packet));
        }
    }

    /// The next event for a program that asks for those of all its windows.
    pub fn next_event(&mut self) -> Option<DesktopPacket> {
        let mut packet = self.events.pop()?.packet();
        packet.width = self.sub.into();
        Some(packet)
    }

    pub fn close(&mut self) {
        self.closing = true;
        self.send(Event::key(KeyCode::SessionEnd, 0));
    }
}

/// Premultiplied `top` (`0xAARRGGBB`) over opaque `below` (`0x00RRGGBB`).
fn over_premul(top: u32, below: u32) -> u32 {
    let inv = 255 - (top >> 24);
    let mix = |shift: u32| {
        let s = (top >> shift) & 0xFF;
        let d = (below >> shift) & 0xFF;
        let bg = (d * inv + 128) >> 8;
        (s + bg).min(255) << shift
    };
    mix(16) | mix(8) | mix(0)
}

/// A little window: an empty rectangle with a thick upper edge.
fn frame(canvas: &mut Canvas, area: Rect, color: u32) {
    let Rect { x, y, w, h } = area;
    canvas.fill(Rect::new(x, y, w, 2), color);
    canvas.fill(Rect::new(x, y + h - 1, w, 1), color);
    canvas.fill(Rect::new(x, y, 1, h), color);
    canvas.fill(Rect::new(x + w - 1, y, 1, h), color);
}

fn gradient(canvas: &mut Canvas, area: Rect, [top, bottom]: [u32; 2]) {
    for row in 0..area.h {
        let part = |shift: u32| {
            let [from, to] = [top, bottom].map(|color| (color >> shift & 0xFF) as i32);
            ((from + (to - from) * row / (area.h - 1)) as u32) << shift
        };
        let line = Rect::new(area.x, area.y + row, area.w, 1);
        canvas.fill(line, part(16) | part(8) | part(0));
    }
}
