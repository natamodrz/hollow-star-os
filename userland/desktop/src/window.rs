//! One window of a program.

use libdelta::delta_abi::{DesktopPacket, IpcMessage, KeyCode, MSG_DESKTOP_ACK, pack_msg};
use libdelta::{Shm, port_reply};
use libdelta_ui::client::pixels;
use libdelta_ui::{ACCENT, BORDER, Canvas, MUTED, PANEL, PANEL_ALT, Rect, TEXT, WARN_RED, font};

use crate::queue::{Event, Queue};

pub const TITLE_HEIGHT: i32 = 30;
const BUTTON_WIDTH: i32 = 34;
const RADIUS: i32 = 8;
pub const SHADOW: i32 = 7;

/// What lies under the pointer.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Title,
    Minimize,
    Close,
    Content,
}

pub struct Window {
    pub pid: u64,
    /// Windows appear in this order in the taskbar.
    pub number: u32,
    title: [u8; 64],
    title_len: usize,
    frame: Shm,
    /// Where the picture is on the screen.
    pub content: Rect,
    /// The program has drawn something.
    pub ready: bool,
    pub minimized: bool,
    /// The program was told to end.
    pub closing: bool,
    events: Queue,
    /// Request for the next event, and when to give up.
    reader: Option<(IpcMessage, u64)>,
    /// Program that waits until its picture is on the screen.
    pub presenter: Option<IpcMessage>,
}

impl Window {
    pub fn new(pid: u64, number: u32, request: &DesktopPacket, frame: Shm, content: Rect) -> Self {
        Self {
            pid,
            number,
            title: request.text,
            title_len: usize::from(request.text_len).min(request.text.len()),
            frame,
            content,
            ready: false,
            minimized: false,
            closing: false,
            events: Queue::new(),
            reader: None,
            presenter: None,
        }
    }

    pub fn title(&self) -> &str {
        match core::str::from_utf8(&self.title[..self.title_len]) {
            Ok(title) if !title.is_empty() => title,
            _ => "Program",
        }
    }

    pub fn visible(&self) -> bool {
        self.ready && !self.minimized && !self.closing
    }

    /// Content, border and title bar.
    pub fn outer(&self) -> Rect {
        let Rect { x, y, w, h } = self.content;
        Rect::new(x - 1, y - TITLE_HEIGHT, w + 2, h + TITLE_HEIGHT + 1)
    }

    pub fn part(&self, x: i32, y: i32) -> Option<Part> {
        let outer = self.outer();
        if !outer.contains(x, y) {
            return None;
        }
        let from_right = outer.x + outer.w - x;
        Some(if y >= self.content.y {
            Part::Content
        } else if from_right <= BUTTON_WIDTH {
            Part::Close
        } else if from_right <= 2 * BUTTON_WIDTH {
            Part::Minimize
        } else {
            Part::Title
        })
    }

    pub fn draw(&mut self, canvas: &mut Canvas, focused: bool, hovered: Option<Part>) {
        let outer = self.outer();
        for ring in 1..=SHADOW {
            let area = outer.grow(ring);
            let area = Rect::new(area.x, area.y + 2, area.w, area.h);
            shadow_ring(canvas, area, (SHADOW + 1 - ring) as u8 * 6);
        }
        let edge = if focused { ACCENT } else { BORDER };
        canvas.rounded_parts(outer, [RADIUS, 0], edge, 255);
        let inner = Rect::new(outer.x + 1, outer.y + 1, outer.w - 2, TITLE_HEIGHT - 1);
        let fill = if focused { PANEL_ALT } else { PANEL };
        canvas.rounded_parts(inner, [RADIUS - 1, 0], fill, 255);

        let right = outer.x + outer.w;
        let button = |index| {
            Rect::new(
                right - index * BUTTON_WIDTH,
                outer.y + 1,
                BUTTON_WIDTH - 1,
                TITLE_HEIGHT - 1,
            )
        };
        let (close, minimize) = (button(1), button(2));
        if hovered == Some(Part::Close) {
            canvas.rounded_parts(close, [RADIUS - 1, 0], WARN_RED, 200);
        }
        if hovered == Some(Part::Minimize) {
            canvas.tint(minimize, TEXT, 30);
        }
        let color = if focused { TEXT } else { MUTED };
        canvas.text_centered(&font::TITLE, close, "×", color);
        let (x, y) = (minimize.x + minimize.w / 2, minimize.y + minimize.h / 2);
        canvas.fill(Rect::new(x - 5, y, 10, 1), color);

        let clip = canvas.clip();
        let room = Rect::new(
            outer.x + 12,
            outer.y,
            minimize.x - outer.x - 16,
            TITLE_HEIGHT,
        );
        canvas.set_clip(clip.intersect(room));
        canvas.text(&font::BOLD, room.x, outer.y + 10, self.title(), color);
        canvas.set_clip(clip.intersect(self.content));
        let Rect { x, y, w, .. } = self.content;
        canvas.image(x, y, pixels(&mut self.frame), w as usize);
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
            let _ = port_reply(&request, &pack_msg(MSG_DESKTOP_ACK, &event.packet()));
        }
    }

    pub fn close(&mut self) {
        self.closing = true;
        self.send(Event::key(KeyCode::SessionEnd, 0));
    }
}

fn shadow_ring(canvas: &mut Canvas, area: Rect, alpha: u8) {
    let Rect { x, y, w, h } = area;
    canvas.tint(Rect::new(x + 2, y, w - 4, 1), 0, alpha);
    canvas.tint(Rect::new(x + 2, y + h - 1, w - 4, 1), 0, alpha);
    canvas.tint(Rect::new(x, y + 2, 1, h - 4), 0, alpha);
    canvas.tint(Rect::new(x + w - 1, y + 2, 1, h - 4), 0, alpha);
}
