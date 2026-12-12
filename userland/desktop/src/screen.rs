//! Picture of the whole screen, and which parts of it have changed.

use libdelta::delta_abi::{
    FB_MORE, FbPacket, MSG_FB_GET_INFO, MSG_FB_PRESENT, MSG_FB_SET_POSITION, SVC_FB, errno,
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
        Ok(Self {
            port,
            frame,
            area: Rect::new(0, 0, info.width as i32, info.height as i32),
            changes: [Rect::new(0, 0, 0, 0); 4],
            below: Rect::new(0, 0, 0, 0),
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
}
