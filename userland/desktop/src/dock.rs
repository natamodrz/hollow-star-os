//! The dock: where its icons are, and how they come, go and jump.

use libdelta_ui::icons::{self, Icon};
use libdelta_ui::{ACCENT, ACCENT_AMBER, BORDER, Canvas, PANEL, Rect, TEXT, ease_out_cubic, font};

use crate::MAX_WINDOWS;
use crate::shell::{self, APPS, Glass};

const GAP: i32 = 10;
const EDGE: i32 = 12;
/// Between the dock and the edges of the screen.
const MARGIN: i32 = 6;
/// Above and below the icons.
const FRAME: i32 = 18;
const DIVIDER: i32 = 14;
const RADIUS: i32 = 12;

/// Place of the dock and its icons when nothing moves.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Dock {
    screen: Rect,
    /// Size of the icons.
    icon: i32,
    /// Slots after Start.
    pub count: usize,
    pub hidden: bool,
}

impl Dock {
    /// The icons get smaller than `icon` if there are too many.
    pub fn new(screen: Rect, icon: i32, count: usize) -> Self {
        let slots = count as i32 + 1;
        let room = screen.w - 2 * MARGIN - 2 * EDGE - DIVIDER;
        Self {
            screen,
            icon: icon.min((room + GAP) / slots - GAP),
            count,
            hidden: false,
        }
    }

    fn height(&self) -> i32 {
        self.icon + FRAME
    }

    fn top(&self) -> i32 {
        self.screen.h - self.height() - MARGIN
    }

    /// Height with the space around it.
    pub fn space(&self) -> i32 {
        self.height() + GAP
    }

    /// Empty while the dock is hidden.
    pub fn area(&self) -> Rect {
        if self.hidden {
            return Rect::new(0, 0, 0, 0);
        }
        let last = self.slot(self.count);
        let width = last.x + last.w + EDGE - MARGIN;
        Rect::new(MARGIN, self.top(), width, self.height())
    }

    /// Slot 0 opens Start. Programs follow, and then other open windows.
    pub fn slot(&self, slot: usize) -> Rect {
        let gap = if slot > 0 { DIVIDER } else { 0 };
        let x = MARGIN + EDGE + slot as i32 * (self.icon + GAP) + gap;
        Rect::new(x, self.top() + FRAME / 2, self.icon, self.icon)
    }

    /// Slot at a point.
    pub fn hit(&self, x: i32, y: i32) -> Option<usize> {
        let mut slots = 0..=self.count;
        slots.find(|slot| !self.hidden && self.slot(*slot).grow(5).contains(x, y))
    }

    /// Place of the name above a slot.
    pub fn label_area(&self, slot: usize, name: &str) -> Rect {
        let x = self.slot(slot).x - 8;
        Rect::new(x, self.top() - 28, font::TEXT.width(name) + 20, 24)
    }

    /// Name above a slot.
    pub fn draw_label(&self, canvas: &mut Canvas, slot: usize, name: &str) {
        let area = self.label_area(slot, name);
        canvas.rounded(area, 6, PANEL, 255);
        canvas.outline(area, 6, ACCENT);
        canvas.text_centered(&font::TEXT, area, name, ACCENT_AMBER);
    }
}

/// What a slot stands for, wherever it is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    Start,
    /// A program that stays in the dock, as a place in [`APPS`].
    App(usize),
    /// The number of another window.
    Window(u32),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Item {
    pub owner: Owner,
    /// Of the program, as a place in [`APPS`].
    pub app: Option<usize>,
    pub linux: bool,
    /// It has an open window.
    pub open: bool,
}

impl Item {
    pub const START: Self = Self {
        owner: Owner::Start,
        app: None,
        linux: false,
        open: false,
    };

    fn icon(&self) -> &'static Icon {
        match (self.owner, self.app) {
            (Owner::Start, _) => &icons::START,
            (_, Some(app)) => APPS[app].icon,
            _ => &icons::APP,
        }
    }
}

/// How long icons take to come and go, and the dock to move away from a window.
const MOVE_MS: u64 = 240;
/// One jump of the icon of a program that starts.
const JUMP_MS: u64 = 440;
const FULL: i32 = 256;

/// From 0 to [`FULL`], or back.
#[derive(Clone, Copy)]
struct Way {
    from: i32,
    to: i32,
    start: u64,
}

impl Way {
    const fn at(place: i32) -> Self {
        Self {
            from: place,
            to: place,
            start: 0,
        }
    }

    fn place(&self, now: u64) -> i32 {
        let part = now.saturating_sub(self.start).min(MOVE_MS) * 65_536 / MOVE_MS;
        self.from + (((self.to - self.from) * ease_out_cubic(part as u32) as i32) >> 16)
    }

    fn ended(&self, now: u64) -> bool {
        self.from == self.to || now >= self.start + MOVE_MS
    }

    /// Goes to the other end, from where it is now.
    fn turn(&mut self, to: i32, now: u64) {
        if self.to != to {
            (self.from, self.to, self.start) = (self.place(now), to, now);
        }
    }
}

#[derive(Clone, Copy)]
struct Shown {
    item: Item,
    size: Way,
    /// The dot below a program that is open.
    dot: Way,
}

impl Shown {
    fn new(item: Item, now: u64) -> Self {
        let mut new = Self {
            item,
            size: Way::at(0),
            dot: Way::at(if item.open { FULL } else { 0 }),
        };
        new.size.turn(FULL, now);
        new
    }

    fn ended(&self, now: u64) -> bool {
        self.size.ended(now) && self.dot.ended(now)
    }
}

/// Start, the programs and the windows.
pub const SLOTS: usize = 1 + APPS.len() + MAX_WINDOWS;
/// With those that are on their way out.
const MOST: usize = SLOTS + MAX_WINDOWS;

/// What is on the screen now.
pub struct Moving {
    dock: Dock,
    shown: [Option<Shown>; MOST],
    /// How far the dock is below its place.
    down: Way,
    /// The program that starts, and since when its icon jumps. It ends the last jump.
    jumps: Option<(Owner, u64)>,
    last_jump: Option<u64>,
    now: u64,
    moved: bool,
}

impl Moving {
    pub fn new(dock: Dock) -> Self {
        Self {
            dock,
            shown: [None; MOST],
            down: Way::at(0),
            jumps: None,
            last_jump: None,
            now: 0,
            moved: false,
        }
    }

    /// Whether [`Self::follow`] has something to do although nothing on the screen has changed.
    pub fn waits(&self, starting: Option<Owner>) -> bool {
        self.moved || self.jumps.map(|jump| jump.0) != starting
    }

    /// Goes on to `now`. `items` are the slots of `dock`, and `starting` is the program that has no
    /// window yet. Without `slowly` everything is in its place at once. Returns what must be drawn
    /// again.
    pub fn follow(
        &mut self,
        dock: Dock,
        items: &[Item],
        starting: Option<Owner>,
        now: u64,
        slowly: bool,
    ) -> Rect {
        let before = self.covered();
        let same = dock == self.dock
            && !self.waits(starting)
            && self
                .shown()
                .map(|shown| shown.item)
                .eq(items.iter().copied());
        if same {
            return Rect::new(0, 0, 0, 0);
        }
        self.now = now;
        self.dock = dock;
        self.down.turn(if dock.hidden { FULL } else { 0 }, now);
        self.merge(items, now);
        self.jump(starting, now);
        if !slowly {
            self.down = Way::at(self.down.to);
            self.jumps = None;
            for shown in self.shown.iter_mut().flatten() {
                shown.size = Way::at(shown.size.to);
                shown.dot = Way::at(shown.dot.to);
            }
        }
        for place in &mut self.shown {
            place.take_if(|shown| shown.size.to == 0 && shown.size.ended(now));
        }
        self.moved = self.jumps.is_some()
            || !self.down.ended(now)
            || self.shown().any(|shown| !shown.ended(now));
        before.union(self.covered())
    }

    fn shown(&self) -> impl Iterator<Item = &Shown> {
        self.shown.iter().flatten()
    }

    /// Puts new slots where they belong. Those that are gone keep their neighbors while they shrink.
    fn merge(&mut self, items: &[Item], now: u64) {
        // At the first picture everything is there already.
        let first = self.shown().next().is_none();
        let old = core::mem::replace(&mut self.shown, [None; MOST]);
        let mut count = 0;
        let mut add = |shown: Shown| {
            if let Some(place) = self.shown.get_mut(count) {
                *place = Some(shown);
                count += 1;
            }
        };
        let find = |item: &Item| {
            let mut old = old.iter().flatten();
            old.find(|shown| shown.item.owner == item.owner)
        };
        let mut rest = items.iter();
        let mut added = 0;
        let add_new = |item: &Item| {
            let mut shown = match find(item) {
                Some(shown) => *shown,
                None => Shown::new(*item, now),
            };
            if first {
                shown.size = Way::at(FULL);
            }
            shown.item = *item;
            shown.size.turn(FULL, now);
            shown.dot.turn(if item.open { FULL } else { 0 }, now);
            shown
        };
        for shown in old.iter().flatten() {
            let owner = shown.item.owner;
            match items.iter().position(|item| item.owner == owner) {
                Some(place) => {
                    for item in rest.by_ref().take((place + 1).saturating_sub(added)) {
                        add(add_new(item));
                        added += 1;
                    }
                }
                None => {
                    let mut leaving = *shown;
                    leaving.size.turn(0, now);
                    add(leaving);
                }
            }
        }
        for item in rest {
            add(add_new(item));
        }
    }

    fn jump(&mut self, starting: Option<Owner>, now: u64) {
        match (self.jumps, starting) {
            (Some((owner, start)), next) if next != Some(owner) => {
                // It comes down before it stops.
                let end = *self
                    .last_jump
                    .get_or_insert(start + (now - start).div_ceil(JUMP_MS) * JUMP_MS);
                if now >= end || next.is_some() {
                    self.jumps = next.map(|owner| (owner, now));
                    self.last_jump = None;
                }
            }
            (Some(_), _) => self.last_jump = None,
            (None, next) => self.jumps = next.map(|owner| (owner, now)),
        }
    }

    /// How far an icon is above its place.
    fn lift(&self, owner: Owner) -> i32 {
        match self.jumps {
            Some((jumps, start)) if jumps == owner => {
                let part = ((self.now - start) % JUMP_MS) as i32;
                let length = JUMP_MS as i32;
                self.highest() * 4 * part / length * (length - part) / length
            }
            _ => 0,
        }
    }

    fn highest(&self) -> i32 {
        self.dock.icon / 3
    }

    fn below(&self) -> i32 {
        (self.dock.height() + MARGIN) * self.down.place(self.now) / FULL
    }

    /// The panel when it is not below its place: its glass is made from what lies there.
    pub fn rest(&self) -> Rect {
        let (slot, now) = (self.dock.icon + GAP, self.now);
        let mut widths = self
            .shown()
            .map(|shown| shown.size.place(now) * slot / FULL);
        let start = widths.next().unwrap_or(slot);
        let icons = start + widths.sum::<i32>() + self.divider();
        let width = (icons - GAP + 2 * EDGE).min(self.dock.screen.w - 2 * MARGIN);
        Rect::new(MARGIN, self.dock.top(), width, self.dock.height())
    }

    /// Between Start and the programs, if there are any.
    fn divider(&self) -> i32 {
        let others = self.shown().skip(1);
        let most = others.map(|shown| shown.size.place(self.now)).max();
        DIVIDER * most.unwrap_or(0) / FULL
    }

    /// The panel as it is on the screen, or nothing.
    pub fn area(&self) -> Rect {
        let Rect { x, y, w, h } = self.rest();
        let y = y + self.below();
        Rect::new(x, y, w, h).intersect(self.dock.screen)
    }

    /// Everything that is drawn here.
    fn covered(&self) -> Rect {
        let area = self.area();
        if area.is_empty() {
            return area;
        }
        let above = if self.jumps.is_some() {
            self.highest()
        } else {
            0
        };
        Rect::new(area.x, area.y - above, area.w, area.h + above)
    }

    /// `hovered` is the slot under the pointer, and `start` is whether Start is open.
    pub fn draw(
        &self,
        canvas: &mut Canvas,
        hovered: Option<Owner>,
        start: bool,
        glass: &mut Glass,
        scratch: &mut [u32],
    ) {
        if self.covered().intersect(canvas.clip()).is_empty() {
            return;
        }
        let (now, below) = (self.now, self.below());
        let rest = self.rest();
        shell::panel_below(canvas, rest, below, RADIUS, glass, scratch);
        let mut x = rest.x + EDGE;
        for (index, shown) in self.shown().enumerate() {
            let owner = shown.item.owner;
            let size = shown.size.place(now);
            if index == 1 {
                let divider = x + (self.divider() - GAP) / 2;
                canvas.fill(
                    Rect::new(divider, rest.y + below + 12, 1, rest.h - 24),
                    BORDER,
                );
                x += self.divider();
            }
            // It grows from the middle of its place.
            let side = self.dock.icon * size / FULL;
            let y = rest.y + below + (rest.h - side) / 2;
            let place = Rect::new(x, y - self.lift(owner), side, side);
            x += (self.dock.icon + GAP) * size / FULL;
            if side < 2 {
                continue;
            }
            if hovered == Some(owner) {
                canvas.rounded(place.grow(4), 9, TEXT, 30);
            }
            canvas.scaled_icon(shown.item.icon(), place);
            if shown.item.linux && size > FULL * 3 / 4 {
                shell::linux_mark(canvas, place);
            }
            let foot = rest.y + below + (rest.h + self.dock.icon) / 2;
            let light = (shown.dot.place(now) * size / FULL).min(255);
            if light > 0 {
                let dot = Rect::new(place.x + side / 2 - 2, foot + 3, 4, 4);
                canvas.rounded(dot, 2, TEXT, light as u8);
            }
            if start && owner == Owner::Start {
                let line = Rect::new(place.x + 6, foot + 4, place.w - 12, 3);
                canvas.rounded(line, 1, ACCENT, 255);
            }
        }
    }
}
