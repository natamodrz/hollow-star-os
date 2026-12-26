//! The question of Guardian (`svc.guardian`), above everything else.
//!
//! Only a program of the system can open it. While it is there, the rest of the screen is dark, and
//! no other window, menu or notification can cover it. Only it gets keys and clicks, so no program
//! can answer in the place of the user or read the password. It closes when the screen is locked or
//! the account leaves.
//!
//! No program can be stopped from drawing a picture that looks the same in its own window. But then
//! Ctrl+Alt+Del still opens its menu, which it does not above the real question.

use libdelta::delta_abi::{
    DESKTOP_POLL_HAND, DESKTOP_POLL_TEXT, DESKTOP_POLL_WAIT, DesktopPacket, IpcMessage, KeyCode,
    MSG_DESKTOP_POLL_KEY, MSG_DESKTOP_PRESENT, errno, pointer_btn,
};
use libdelta::{Result, Shm, process_user, uptime_ms};
use libdelta_ui::client::Pointer;
use libdelta_ui::shadow::Shadow;
use libdelta_ui::sound::{self, Sound};
use libdelta_ui::{ACCENT, Canvas, PANEL, Rect};

use crate::queue::Event;
use crate::shell::Shape;
use crate::window::Window;
use crate::{Desktop, Grab, Leaving, Menu};

/// The frame around the picture of Guardian, and its round corners.
const FRAME: i32 = 10;
const RADIUS: i32 = 14;
const SHADOW: Shadow = Shadow {
    reach: 24,
    down: 8,
    strength: 210,
};
/// How dark the rest of the screen gets, of 255.
const DARK: u8 = 150;
/// How long it takes to appear and to vanish.
const FADE_MS: u64 = 160;

pub struct Guard {
    pub window: Window,
    /// A button was pressed in it, and is still held.
    held: bool,
    /// Since when it appears.
    appears: Option<u64>,
    /// Since when it vanishes. It gets no more keys then.
    vanishes: Option<u64>,
}

impl Guard {
    fn outer(&self) -> Rect {
        self.window.content.grow(FRAME)
    }

    /// Draws it above what `canvas` has, all of it in `area`. `flight` has room for the screen.
    pub fn draw(&mut self, canvas: &mut Canvas, area: Rect, now: u64, flight: &mut [u32]) {
        if !self.window.ready {
            return;
        }
        let part = |start: u64| now.saturating_sub(start).min(FADE_MS) * 255 / FADE_MS;
        let seen = match (self.vanishes, self.appears) {
            (Some(start), _) => 255 - part(start),
            (None, Some(start)) => part(start),
            (None, None) => 255,
        };
        if seen < 255 {
            canvas.save(area, flight);
        }
        canvas.tint(area, 0, DARK);
        let outer = self.outer();
        SHADOW.draw(canvas, outer, RADIUS);
        canvas.rounded(outer, RADIUS, PANEL, 255);
        canvas.outline(outer, RADIUS, ACCENT);
        self.window.draw_content(canvas, 0, &mut [], &mut []);
        if seen < 255 {
            canvas.fade(area, flight, seen as u8);
        }
    }
}

impl Desktop {
    /// The question that waits for an answer.
    fn guard(&self) -> Option<&Guard> {
        self.guard.as_ref().filter(|guard| guard.vanishes.is_none())
    }

    pub fn is_guarded(&self) -> bool {
        self.guard().is_some()
    }

    pub fn is_guard(&self, pid: u64) -> bool {
        self.guard().is_some_and(|guard| guard.window.pid == pid)
    }

    /// Opens the window of Guardian, in two steps as for others. `arg` of the request is the user
    /// number of the account that shall answer.
    pub fn connect_guard(&mut self, pid: u64, request: &DesktopPacket) -> Result<DesktopPacket> {
        if process_user(pid as usize) != Ok(0) {
            return Err(errno::EPERM);
        }
        let ends = self.end.is_some() || self.ends.is_some();
        let here = self.user() != 0 && request.arg == u64::from(self.user());
        if !self.running || self.locked() || ends || !here {
            return Err(errno::EACCES);
        }
        let room = self.screen.area.grow(-FRAME - 2);
        let fit = |wanted: u32, most: i32| wanted.clamp(1, most.max(1) as u32) as i32;
        let (w, h) = (fit(request.width, room.w), fit(request.height, room.h));
        let mut reply = DesktopPacket::empty();
        (reply.width, reply.height) = (w as u32, h as u32);
        if request.shm_id == 0 {
            return Ok(reply);
        }
        let frame = Shm::open(request.shm_id as usize)?;
        if frame.len() < (w * h * 4) as usize {
            return Err(errno::EINVAL);
        }
        self.close_guard();
        // What was going on ends here, as its window gets nothing more.
        self.set_menu(Menu::None);
        self.release_raw_keys();
        self.snap = None;
        if let Grab::Content(number) = core::mem::replace(&mut self.grab, Grab::None)
            && let Some((x, y)) = self.pointer
        {
            let held = self.buttons | pointer_btn::LEFT;
            self.send_pointer_to(number, KeyCode::PointerRelease, held, x, y);
        }
        (self.hovered, self.slot) = (None, None);
        let content = Rect::new(room.x + (room.w - w) / 2, room.y + (room.h - h) / 2, w, h);
        self.guard = Some(Guard {
            window: Window::new(pid, 0, request, frame, content),
            held: false,
            appears: None,
            vanishes: None,
        });
        Ok(reply)
    }

    /// Requests of Guardian about its window.
    pub fn guard_request(&mut self, msg: &IpcMessage, packet: &DesktopPacket) {
        let now = uptime_ms();
        let effects = self.effects;
        let screen = self.screen.area;
        let Some(guard) = self.guard.as_mut() else {
            return;
        };
        let window = &mut guard.window;
        match msg.tag {
            MSG_DESKTOP_PRESENT => {
                let Rect { x, y, w, h } = window.content;
                let all = Rect::new(x, y, w, h);
                let changed = packet.damage().map_or(all, |(left, top, width, height)| {
                    let [left, top, width, height] =
                        [left, top, width, height].map(|v| v.min(1 << 16) as i32);
                    Rect::new(x + left, y + top, width, height).intersect(all)
                });
                window.presenter = Some(*msg);
                if core::mem::replace(&mut window.ready, true) {
                    return self.screen.change_top(changed);
                }
                guard.appears = effects.then_some(now);
                self.now = now;
                self.screen.change_top(screen);
                sound::play(Sound::Exclamation);
            }
            MSG_DESKTOP_POLL_KEY => {
                let wait = match msg.flags & DESKTOP_POLL_WAIT {
                    0 => 0,
                    _ => packet.arg,
                };
                window.pointer = Shape::Program(match msg.flags {
                    flags if flags & DESKTOP_POLL_TEXT != 0 => Pointer::Text,
                    flags => Pointer::hand(flags & DESKTOP_POLL_HAND != 0),
                });
                window.read(*msg, now + wait);
                window.answer_reader(now);
            }
            _ => {
                self.close_guard();
                crate::answer(msg, Ok(DesktopPacket::empty()));
            }
        }
    }

    /// Takes the question away. Guardian hears that when it next asks for a key.
    pub fn close_guard(&mut self) {
        let effects = self.effects;
        let Some(guard) = self.guard.as_mut().filter(|guard| guard.vanishes.is_none()) else {
            return;
        };
        let window = &mut guard.window;
        window.close();
        if let Some(request) = window.presenter.take() {
            crate::answer(&request, Ok(DesktopPacket::empty()));
        }
        guard.vanishes = Some(uptime_ms());
        if !effects || !guard.window.ready {
            self.guard = None;
        }
        self.screen.change_top(self.screen.area);
    }

    /// The next picture while it appears or vanishes.
    pub fn animate_guard(&mut self, now: u64) {
        let Some(guard) = &mut self.guard else {
            return;
        };
        let Some(start) = guard.vanishes.or(guard.appears) else {
            return;
        };
        self.screen.change_top(self.screen.area);
        if now >= start + FADE_MS {
            guard.appears = None;
            if guard.vanishes.is_some() {
                self.guard = None;
            }
        }
    }

    /// Puts it into the middle of a screen that has changed its size.
    pub fn center_guard(&mut self) {
        let room = self.screen.area;
        if let Some(guard) = &mut self.guard {
            guard.window.fit(room, true);
        }
    }

    pub fn guard_key(&mut self, key: KeyCode, ch: u8) {
        match key {
            // Leaving the computer is always possible. The question goes away with it.
            KeyCode::SuperLetter if ch == b'l' => self.leave(Leaving::Lock),
            KeyCode::Super | KeyCode::SuperLetter | KeyCode::AltTab => {}
            // The menu would cover it.
            KeyCode::CtrlAltDel => {}
            key => {
                if let Some(guard) = &mut self.guard {
                    guard.window.send(Event::key(key, ch));
                }
            }
        }
    }

    /// The pointer is at `x` and `y`. `changes`: buttons that were pressed and released.
    pub fn guard_pointer(&mut self, (x, y): (i32, i32), changes: (u8, u8), wheel: i8, moved: bool) {
        let ((pressed, released), buttons) = (changes, self.buttons);
        let Some(guard) = &mut self.guard else {
            return;
        };
        let content = guard.window.content;
        let inside = content.contains(x, y);
        let (x, y) = (x - content.x, y - content.y);
        let mut send = |kind, ch| guard.window.send(Event { kind, ch, x, y });
        if moved && (guard.held || (inside && buttons == 0)) {
            send(KeyCode::PointerDrag, buttons);
        }
        if released != 0 && guard.held {
            send(KeyCode::PointerRelease, released);
            guard.held = buttons != 0;
        }
        if pressed != 0 && inside {
            send(KeyCode::PointerClick, pressed);
            guard.held = true;
        }
        if wheel != 0 && inside {
            send(KeyCode::Scroll, wheel as u8);
        }
    }

    /// What the pointer looks like while the question is there.
    pub fn guard_shape(&self) -> Option<Shape> {
        let guard = self.guard()?;
        let (x, y) = self.pointer?;
        Some(match guard.window.content.contains(x, y) {
            true => guard.window.pointer,
            false => Shape::Program(Pointer::Arrow),
        })
    }
}
