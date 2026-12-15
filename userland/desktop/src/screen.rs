//! Picture of the whole screen, and which parts of it have changed.

use libdelta::delta_abi::{
    FB_FLIP, FB_FLIP_3D, FB_FLIP_COPY, FB_MORE, FbPacket, MSG_FB_CURSOR_IMAGE, MSG_FB_CURSOR_MOVE,
    MSG_FB_GET_INFO, MSG_FB_PRESENT, MSG_FB_SET_POSITION, SVC_FB, errno,
};
use libdelta::delta_abi::{pack_msg, unpack_msg};
use libdelta::{Result, Shm, port_call, service_lookup, sleep, uptime_ms};
use libdelta_ui::client::pixels;
use libdelta_ui::{Canvas, Rect};

/// Longer than all tests of the display driver.
const DRIVER_MS: u64 = 10_000;

pub struct Screen {
    port: usize,
    frame: Shm,
    pub area: Rect,
    /// Only the rectangles with a size count.
    changes: [Rect; 4],
    /// Contains everything that changed below the dock and Start.
    below: Rect,
    /// 64×64 ARGB32 shared buffer for Intel HD hardware cursor (`None` when using software cursor).
    cursor: Option<Shm>,
}

/// Adds an area, together with others that are close.
pub fn add(areas: &mut [Rect; 4], area: Rect) {
    if area.is_empty() {
        return;
    }
    let touches = |c: &&mut Rect| !c.grow(8).intersect(area).is_empty() && !c.is_empty();
    if let Some(change) = areas.iter_mut().find(touches) {
        *change = change.union(area);
    } else if let Some(free) = areas.iter_mut().find(|c| c.is_empty()) {
        *free = area;
    } else {
        areas[0] = areas[0].union(area);
    }
}

impl Screen {
    pub fn open() -> Result<Self> {
        // The driver tests the graphics adapter first, which waits for several refreshes. It never
        // comes if it does not know the pixel format.
        let end = uptime_ms() + DRIVER_MS;
        let port = loop {
            if let Ok(port) = service_lookup(SVC_FB) {
                break port;
            }
            if uptime_ms() > end {
                return Err(errno::ENODEV);
            }
            sleep(1);
        };
        let reply = port_call(port, &pack_msg(MSG_FB_GET_INFO, &FbPacket::empty()))?;
        let info: FbPacket = unpack_msg(&reply).ok_or(errno::EIO)?;
        let frame = Shm::new((info.width * info.height * 4) as usize)?;
        frame.allow(port)?;
        let cursor = if matches!(info.hw_active, FB_FLIP | FB_FLIP_COPY | FB_FLIP_3D) {
            Shm::new(64 * 64 * 4)
                .ok()
                .filter(|buf| buf.allow(port).is_ok())
        } else {
            None
        };
        Ok(Self {
            port,
            frame,
            area: Rect::new(0, 0, info.width as i32, info.height as i32),
            changes: [Rect::new(0, 0, 0, 0); 4],
            below: Rect::new(0, 0, 0, 0),
            cursor,
        })
    }

    pub fn canvas(&mut self) -> Canvas<'_> {
        Canvas::new(pixels(&mut self.frame), self.area.w as usize)
    }

    /// Marks an area to be drawn again.
    pub fn change(&mut self, area: Rect) {
        self.below = self.below.union(area.intersect(self.area));
        self.change_top(area);
    }

    /// Like [`Self::change`], if only panels, menus and the pointer changed there.
    pub fn change_top(&mut self, area: Rect) {
        add(&mut self.changes, area.intersect(self.area));
    }

    pub fn take_below(&mut self) -> Rect {
        core::mem::replace(&mut self.below, Rect::new(0, 0, 0, 0))
    }

    pub fn take_changes(&mut self) -> [Rect; 4] {
        core::mem::replace(&mut self.changes, [Rect::new(0, 0, 0, 0); 4])
    }

    /// Moves everything on the screen to the right and down.
    pub fn set_position(&self, right: i32, down: i32) {
        let mut request = FbPacket::empty();
        request.dirty = [right as i16 as u16, down as i16 as u16, 0, 0];
        let _ = port_call(self.port, &pack_msg(MSG_FB_SET_POSITION, &request));
    }

    /// Shows an area that was drawn. `more`: other areas of the same picture follow.
    pub fn show(&self, area: Rect, more: bool) {
        let mut request = FbPacket::empty();
        request.shm_id = self.frame.id() as u64;
        request.dirty = [area.x, area.y, area.w, area.h].map(|v| v as u16);
        request._pad[0] = if more { FB_MORE } else { 0 };
        let _ = port_call(self.port, &pack_msg(MSG_FB_PRESENT, &request));
    }

    pub fn has_hw_cursor(&self) -> bool {
        self.cursor.is_some()
    }

    /// Uploads a 64×64 ARGB32 cursor bitmap (`0xAARRGGBB`) to the hardware cursor plane.
    /// Falls back permanently to software cursor if the display driver rejects it.
    pub fn set_cursor_image(&mut self, argb: &[u32; 64 * 64]) -> bool {
        let Some(buf) = &mut self.cursor else {
            return false;
        };
        pixels(buf)[..64 * 64].copy_from_slice(argb);
        let mut request = FbPacket::empty();
        request.shm_id = buf.id() as u64;
        let ok = port_call(self.port, &pack_msg(MSG_FB_CURSOR_IMAGE, &request))
            .ok()
            .and_then(|reply| unpack_msg::<FbPacket>(&reply))
            .is_some_and(|reply| reply.status == 0);
        if !ok {
            self.cursor = None;
        }
        ok
    }

    /// Moves or hides the hardware cursor plane without redrawing the screen.
    pub fn move_cursor(&self, x: i32, y: i32, visible: bool) {
        if self.cursor.is_none() {
            return;
        }
        let mut request = FbPacket::empty();
        request.dirty = [x as i16 as u16, y as i16 as u16, u16::from(visible), 0];
        let _ = port_call(self.port, &pack_msg(MSG_FB_CURSOR_MOVE, &request));
    }
}
