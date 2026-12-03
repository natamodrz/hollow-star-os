//! One window of a program.

use libdelta::delta_abi::{DesktopPacket, IpcMessage, KeyCode, MSG_DESKTOP_ACK, pack_msg};
use libdelta::{Shm, port_reply};
use libdelta_ui::client::pixels;
use libdelta_ui::{Canvas, Rect, Text, font};

use crate::queue::{Event, Queue};

pub const TITLE_HEIGHT: i32 = 26;
const BUTTON_WIDTH: i32 = 27;
const BUTTON_HEIGHT: i32 = 20;
/// Between the close button and the edge of the window.
const BUTTON_GAP: i32 = 4;

// The title bar looks like the one of KolibriOS. Gradients run from top to bottom.
const EDGE: u32 = 0x005A_5A5A;
const HIGHLIGHT: u32 = 0x00E1_E1E1;
const BAR: [u32; 2] = [0x00CF_CFCF, 0x00B0_B0B0];
const BUTTON: [u32; 2] = [0x00D6_D6D6, 0x00BA_BABA];
const CLOSE: [u32; 2] = [0x00D0_9DA0, 0x00B8_696C];
const DARK: u32 = 0x0020_2020;
const FADED: u32 = 0x0070_7070;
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
    /// Newer windows have higher numbers.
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
    /// Also gets movements without a button.
    pub hovers: bool,
    /// Path for the next [`KeyCode::Drop`].
    pub dropped: Text<64>,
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
            hovers: false,
            dropped: Text::default(),
        }
    }

    pub fn title(&self) -> &str {
        match core::str::from_utf8(&self.title[..self.title_len]) {
            Ok(title) if !title.is_empty() => crate::shell::translated(title),
            _ => "Program",
        }
    }

    pub fn open(&self) -> bool {
        self.ready && !self.closing
    }

    pub fn visible(&self) -> bool {
        self.open() && !self.minimized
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
        } else if from_right <= BUTTON_GAP + BUTTON_WIDTH {
            Part::Close
        } else if from_right <= BUTTON_GAP + 2 * BUTTON_WIDTH {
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
        canvas.fill(outer, EDGE);
        let bar = Rect::new(outer.x + 1, outer.y + 1, outer.w - 2, TITLE_HEIGHT - 2);
        gradient(canvas, bar, BAR);
        canvas.fill(Rect::new(bar.x, bar.y, bar.w, 1), HIGHLIGHT);

        // Neighbouring buttons share an edge.
        let button = |index| {
            let x = outer.x + outer.w - BUTTON_GAP - index * BUTTON_WIDTH;
            Rect::new(x, bar.y, BUTTON_WIDTH - 1, BUTTON_HEIGHT)
        };
        let (close, minimize) = (button(1), button(2));
        canvas.fill(
            Rect::new(
                minimize.x - 1,
                bar.y,
                2 * BUTTON_WIDTH + 1,
                BUTTON_HEIGHT + 1,
            ),
            EDGE,
        );
        gradient(canvas, minimize, BUTTON);
        gradient(canvas, close, if focused { CLOSE } else { BUTTON });
        match hovered {
            Some(Part::Close) => canvas.tint(close, 0x00FF_0000, 70),
            Some(Part::Minimize) => canvas.tint(minimize, 0x00FF_FFFF, 110),
            _ => {}
        }
        let color = if focused { DARK } else { FADED };
        let cross = if focused { 0x00FF_FFFF } else { FADED };
        canvas.text_centered(&font::TITLE, close, "×", cross);
        let x = minimize.x + minimize.w / 2 - 4;
        canvas.fill(Rect::new(x, minimize.y + 12, 8, 2), color);

        let clip = canvas.clip();
        let room = Rect::new(bar.x + 6, bar.y, minimize.x - bar.x - 12, bar.h);
        canvas.set_clip(clip.intersect(room));
        canvas.text(&font::TEXT, room.x, outer.y + 8, self.title(), color);
        canvas.set_clip(clip);
        self.draw_content(canvas);
    }

    /// Draws only the picture from the program.
    pub fn draw_content(&mut self, canvas: &mut Canvas) {
        let clip = canvas.clip();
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
            let mut packet = event.packet();
            if event.kind == KeyCode::Drop {
                let path = self.dropped.as_bytes();
                packet.text[..path.len()].copy_from_slice(path);
                packet.text_len = path.len() as u8;
            }
            let _ = port_reply(&request, &pack_msg(MSG_DESKTOP_ACK, &packet));
        }
    }

    pub fn close(&mut self) {
        self.closing = true;
        self.send(Event::key(KeyCode::SessionEnd, 0));
    }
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

fn shadow_ring(canvas: &mut Canvas, area: Rect, alpha: u8) {
    let Rect { x, y, w, h } = area;
    canvas.tint(Rect::new(x + 2, y, w - 4, 1), 0, alpha);
    canvas.tint(Rect::new(x + 2, y + h - 1, w - 4, 1), 0, alpha);
    canvas.tint(Rect::new(x, y + 2, 1, h - 4), 0, alpha);
    canvas.tint(Rect::new(x + w - 1, y + 2, 1, h - 4), 0, alpha);
}
