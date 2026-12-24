//! Dynamic system-tray applets registered by independent Ring-3 daemons or apps.

use libdelta::delta_abi::{
    DESKTOP_POLL_WAIT, DesktopPacket, IpcMessage, KeyCode, MSG_DESKTOP_ACK, errno, pack_msg,
};
use libdelta::{Result, Shm, port_reply};
use libdelta_ui::{ACCENT_DIM, Canvas, Rect, TEXT, Text, font};

use crate::shell::TOPBAR_HEIGHT;

/// Maximum number of tray applets active at once.
pub const MAX_TRAY: usize = 16;
const TRAY_GAP: i32 = 9;
const MAX_ICON_W: i32 = 64;
const MAX_ICON_H: i32 = 22;
const MAX_MENU_BYTES: usize = 1024;

#[derive(Clone, Copy)]
struct AppletEvent {
    code: KeyCode,
    ch: u32,
    arg: u64,
}

const EVENT_CAP: usize = 16;

struct TraySlot {
    pid: u64,
    user: u32,
    order: u64,
    visible: bool,
    label: Text<64>,
    icon_w: i32,
    icon_h: i32,
    shm_id: u64,
    shm: Option<Shm>,
    menu_len: usize,
    events: [AppletEvent; EVENT_CAP],
    ev_head: usize,
    ev_count: usize,
    reader: Option<(IpcMessage, u64)>,
}

impl TraySlot {
    fn new(pid: u64, user: u32) -> Self {
        Self {
            pid,
            user,
            order: 100,
            visible: false,
            label: Text::default(),
            icon_w: 0,
            icon_h: 0,
            shm_id: 0,
            shm: None,
            menu_len: 0,
            events: [AppletEvent {
                code: KeyCode::None,
                ch: 0,
                arg: 0,
            }; EVENT_CAP],
            ev_head: 0,
            ev_count: 0,
            reader: None,
        }
    }

    fn content_width(&self) -> i32 {
        let text_w = font::BOLD.width(&self.label);
        let gap = if self.icon_w > 0 && text_w > 0 { 4 } else { 0 };
        self.icon_w + gap + text_w
    }

    fn push_event(&mut self, event: AppletEvent) {
        if let Some((req, _)) = self.reader.take() {
            reply_event(&req, event);
        } else if self.ev_count < EVENT_CAP {
            let idx = (self.ev_head + self.ev_count) % EVENT_CAP;
            self.events[idx] = event;
            self.ev_count += 1;
        }
    }

    fn pop_event(&mut self) -> Option<AppletEvent> {
        if self.ev_count == 0 {
            return None;
        }
        let ev = self.events[self.ev_head];
        self.ev_head = (self.ev_head + 1) % EVENT_CAP;
        self.ev_count -= 1;
        Some(ev)
    }

    fn menu_text(&self) -> &str {
        let Some(shm) = &self.shm else {
            return "";
        };
        let len = self.menu_len.min(shm.len());
        core::str::from_utf8(&shm[..len]).unwrap_or("")
    }

    fn draw_icon(&self, canvas: &mut Canvas, x: i32, y: i32) {
        if self.icon_w <= 0 || self.icon_h <= 0 {
            return;
        }
        let Some(shm) = &self.shm else {
            return;
        };
        let offset = (self.menu_len + 3) & !3;
        let count = (self.icon_w * self.icon_h) as usize;
        let end = offset.saturating_add(count * 4);
        if end > shm.len() {
            return;
        }
        let mut pixels = [0u32; (MAX_ICON_W * MAX_ICON_H) as usize];
        for (dst, chunk) in pixels[..count]
            .iter_mut()
            .zip(shm[offset..end].as_chunks::<4>().0)
        {
            *dst = u32::from_le_bytes(*chunk);
        }
        canvas.argb(x, y, self.icon_w, self.icon_h, &pixels[..count]);
    }
}

fn reply_event(request: &IpcMessage, event: AppletEvent) {
    let mut packet = DesktopPacket::empty();
    packet.width = event.code as u32;
    packet.height = event.ch;
    packet.arg = event.arg;
    let _ = port_reply(request, &pack_msg(MSG_DESKTOP_ACK, &packet));
}

pub struct TrayStore {
    slots: [Option<TraySlot>; MAX_TRAY],
}

impl TrayStore {
    pub fn new() -> Self {
        Self {
            slots: [const { None }; MAX_TRAY],
        }
    }

    fn find_or_insert(&mut self, pid: u64, user: u32) -> Result<&mut TraySlot> {
        if let Some(idx) = self
            .slots
            .iter()
            .position(|s| s.as_ref().is_some_and(|t| t.pid == pid))
        {
            return Ok(self.slots[idx].as_mut().unwrap());
        }
        let free = self
            .slots
            .iter()
            .position(Option::is_none)
            .ok_or(errno::ENOMEM)?;
        self.slots[free] = Some(TraySlot::new(pid, user));
        Ok(self.slots[free].as_mut().unwrap())
    }

    /// Registers or updates an applet for `pid`.
    pub fn set(&mut self, pid: u64, user: u32, flags: u32, packet: &DesktopPacket) -> Result<()> {
        let slot = self.find_or_insert(pid, user)?;
        slot.user = user;
        slot.order = packet.arg;
        slot.label = Text::from(packet.text_str());
        slot.icon_w = (packet.width as i32).clamp(0, MAX_ICON_W);
        slot.icon_h = (packet.height as i32).clamp(0, MAX_ICON_H);
        slot.menu_len = (flags as usize & 0xFFFF).min(MAX_MENU_BYTES);
        if packet.shm_id == 0 {
            slot.shm_id = 0;
            slot.shm = None;
            slot.menu_len = 0;
            slot.icon_w = 0;
            slot.icon_h = 0;
        } else if slot.shm_id != packet.shm_id {
            slot.shm = Some(Shm::open(packet.shm_id as usize)?);
            slot.shm_id = packet.shm_id;
        }
        slot.visible = true;
        Ok(())
    }

    /// Hides the applet without dropping its event channel. Returns whether it was visible.
    pub fn hide(&mut self, pid: u64) -> bool {
        if let Some(slot) = self.slots.iter_mut().flatten().find(|slot| slot.pid == pid) {
            let was = slot.visible;
            slot.visible = false;
            return was;
        }
        false
    }

    /// Removes the applet completely (called when its process ends). Returns whether it was visible.
    pub fn remove(&mut self, pid: u64) -> bool {
        for slot in &mut self.slots {
            if slot.as_ref().is_some_and(|s| s.pid == pid) {
                let old = slot.take().unwrap();
                if let Some((req, _)) = old.reader {
                    reply_event(
                        &req,
                        AppletEvent {
                            code: KeyCode::None,
                            ch: 0,
                            arg: 0,
                        },
                    );
                }
                return old.visible;
            }
        }
        false
    }

    /// Handles `MSG_DESKTOP_TRAY_POLL` from `pid`.
    pub fn poll(&mut self, pid: u64, user: u32, msg: IpcMessage, packet: &DesktopPacket, now: u64) {
        let Ok(slot) = self.find_or_insert(pid, user) else {
            reply_event(
                &msg,
                AppletEvent {
                    code: KeyCode::None,
                    ch: 0,
                    arg: 0,
                },
            );
            return;
        };
        if let Some(event) = slot.pop_event() {
            reply_event(&msg, event);
            return;
        }
        if msg.flags & DESKTOP_POLL_WAIT != 0 {
            if let Some((prev, _)) = slot.reader.replace((msg, now.saturating_add(packet.arg))) {
                reply_event(
                    &prev,
                    AppletEvent {
                        code: KeyCode::None,
                        ch: 0,
                        arg: 0,
                    },
                );
            }
        } else {
            reply_event(
                &msg,
                AppletEvent {
                    code: KeyCode::None,
                    ch: 0,
                    arg: 0,
                },
            );
        }
    }

    pub fn wake_expired(&mut self, now: u64) {
        for slot in self.slots.iter_mut().flatten() {
            if slot.reader.is_some_and(|(_, until)| now >= until)
                && let Some((req, _)) = slot.reader.take()
            {
                reply_event(
                    &req,
                    AppletEvent {
                        code: KeyCode::None,
                        ch: 0,
                        arg: 0,
                    },
                );
            }
        }
    }

    pub fn send(&mut self, pid: u64, code: KeyCode, ch: u32, arg: u64) {
        if let Some(slot) = self.slots.iter_mut().flatten().find(|slot| slot.pid == pid) {
            slot.push_event(AppletEvent { code, ch, arg });
        }
    }

    pub fn broadcast(&mut self, user: Option<u32>, code: KeyCode, ch: u32, arg: u64) {
        for slot in self.slots.iter_mut().flatten() {
            if user.is_none_or(|u| slot.user == u || slot.user == 0) {
                slot.push_event(AppletEvent { code, ch, arg });
            }
        }
    }

    pub fn pids(&self) -> ([u64; MAX_TRAY], usize) {
        let mut out = [0; MAX_TRAY];
        let mut count = 0;
        for slot in self.slots.iter().flatten() {
            out[count] = slot.pid;
            count += 1;
        }
        (out, count)
    }

    /// Visible tray applets for `user`, sorted by `(order, pid)` from the bell on.
    pub fn items(&self, screen: Rect, user: u32) -> ([Option<(u64, Rect)>; MAX_TRAY], usize) {
        let mut indices = [0usize; MAX_TRAY];
        let mut count = 0;
        for (i, slot) in self.slots.iter().enumerate() {
            if let Some(slot) = slot
                && slot.visible
                && (slot.user == user || slot.user == 0)
            {
                indices[count] = i;
                count += 1;
            }
        }
        indices[..count].sort_unstable_by_key(|&i| {
            let slot = self.slots[i].as_ref().unwrap();
            (slot.order, slot.pid)
        });
        let mut list = [None; MAX_TRAY];
        let mut right = crate::notify::bell_area(screen).x;
        for (out_i, &slot_i) in indices[..count].iter().enumerate() {
            let slot = self.slots[slot_i].as_ref().unwrap();
            let width = slot.content_width().max(8);
            let area = Rect::new(
                right - width - TRAY_GAP,
                3,
                width + 2 * TRAY_GAP,
                TOPBAR_HEIGHT - 7,
            );
            list[out_i] = Some((slot.pid, area));
            right = area.x;
        }
        (list, count)
    }

    pub fn at(&self, screen: Rect, user: u32, x: i32, y: i32) -> Option<(u64, Rect)> {
        if !(0..TOPBAR_HEIGHT).contains(&y) {
            return None;
        }
        let (items, _) = self.items(screen, user);
        items
            .into_iter()
            .flatten()
            .find(|(_, area)| x >= area.x && x < area.x + area.w)
    }

    pub fn has_menu(&self, pid: u64) -> bool {
        self.slots
            .iter()
            .flatten()
            .find(|s| s.pid == pid && s.visible)
            .is_some_and(|s| !s.menu_text().is_empty())
    }

    pub fn menu_items<F: FnMut(&str)>(&self, pid: u64, mut add: F) {
        let Some(slot) = self
            .slots
            .iter()
            .flatten()
            .find(|s| s.pid == pid && s.visible)
        else {
            return;
        };
        for line in slot.menu_text().split('\n') {
            if !line.is_empty() {
                add(line);
            }
        }
    }

    pub fn draw(&self, canvas: &mut Canvas, screen: Rect, user: u32, open: Option<u64>) {
        let (items, _) = self.items(screen, user);
        for (pid, area) in items.into_iter().flatten() {
            let Some(slot) = self.slots.iter().flatten().find(|s| s.pid == pid) else {
                continue;
            };
            if open == Some(pid) {
                canvas.rounded(area, 6, ACCENT_DIM, 255);
            }
            let mut x = area.x + TRAY_GAP;
            if slot.icon_w > 0 && slot.icon_h > 0 {
                let icon_y = area.y + (area.h - slot.icon_h) / 2;
                slot.draw_icon(canvas, x, icon_y);
                x += slot.icon_w + 4;
            }
            if !slot.label.is_empty() {
                canvas.text(&font::BOLD, x, 10, &slot.label, TEXT);
            }
        }
    }
}
