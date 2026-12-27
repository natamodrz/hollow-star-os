//! Picture of the whole screen, and which parts of it have changed.

use core::sync::atomic::{AtomicU32, Ordering};

use libdelta::delta_abi::{
    FB_FLIP, FB_FLIP_3D, FB_FLIP_COPY, FB_MORE, FbPacket, HOST_POINTER_HIDDEN, HOST_POINTER_IMAGE,
    HOST_POINTER_LOCKED, HOST_POINTER_WORDS, MSG_FB_CURSOR_IMAGE, MSG_FB_CURSOR_MOVE,
    MSG_FB_GET_INFO, MSG_FB_PRESENT, MSG_FB_SET_MODE, MSG_FB_SET_POSITION, SVC_FB, errno,
};
use libdelta::delta_abi::{pack_msg, unpack_msg};
use libdelta::{Result, Shm, port_call, service_lookup, sleep, uptime_ms};
use libdelta_ui::client::pixels;
use libdelta_ui::{Canvas, Rect, host};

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
    /// The computer that runs this virtual machine draws the pointer from this memory.
    host: Option<HostPointer>,
}

/// See [`MSG_DESKTOP_SET_MODE`](libdelta::delta_abi::MSG_DESKTOP_SET_MODE).
struct HostPointer(Shm);

impl HostPointer {
    /// Changes the words after the number, which is odd meanwhile.
    fn change(&mut self, change: impl FnOnce(&mut [u32])) {
        let (number, rest) = pixels(&mut self.0).split_at_mut(1);
        // SAFETY: the memory lives as long as `self`, and the driver only reads this word.
        let number = unsafe { AtomicU32::from_ptr(&raw mut number[0]) };
        number.fetch_add(1, Ordering::AcqRel);
        change(rest);
        number.fetch_add(1, Ordering::AcqRel);
    }

    fn set_kind(&mut self, kind: u32) {
        if pixels(&mut self.0)[1] != kind {
            self.change(|words| words[0] = kind);
        }
    }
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
            host: None,
        })
    }

    /// Changes the size, if the adapter can. Everything must be drawn again.
    pub fn set_size(&mut self, width: i32, height: i32) -> Result<()> {
        let frame = Shm::new((width * height * 4) as usize)?;
        frame.allow(self.port)?;
        let mut request = FbPacket::empty();
        (request.width, request.height) = (width as u32, height as u32);
        let reply = port_call(self.port, &pack_msg(MSG_FB_SET_MODE, &request))?;
        let info: FbPacket = unpack_msg(&reply).ok_or(errno::EIO)?;
        if info.status != 0 {
            return Err(info.status as isize);
        }
        self.area = Rect::new(0, 0, info.width as i32, info.height as i32);
        self.frame = frame;
        self.take_below();
        self.take_changes();
        self.change(self.area);
        Ok(())
    }

    /// Lets the process behind `port` draw the pointer. Returns the number of the memory with its
    /// look.
    pub fn use_host_pointer(&mut self, port: usize) -> Result<usize> {
        let memory = Shm::new(HOST_POINTER_WORDS * 4)?;
        memory.allow(port)?;
        let id = memory.id();
        self.host = Some(HostPointer(memory));
        Ok(id)
    }

    pub fn canvas(&mut self) -> Canvas<'_> {
        // The last picture may still be on its way to the window.
        host::wait();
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

    /// Whether something must be drawn.
    pub fn changed(&self) -> bool {
        self.changes.iter().any(|area| !area.is_empty())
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

    /// Shows areas that were drawn.
    pub fn show(&self, areas: &[Rect; 4]) {
        let mut shown = [Rect::new(0, 0, 0, 0); 4];
        let mut count = 0;
        for area in areas.iter().filter(|area| !area.is_empty()) {
            shown[count] = *area;
            count += 1;
        }
        let size = (self.area.w, self.area.h);
        if count == 0 || host::show(&self.frame, size, &shown[..count]) {
            return;
        }
        for (i, area) in shown[..count].iter().enumerate() {
            let mut request = FbPacket::empty();
            request.shm_id = self.frame.id() as u64;
            request.dirty = [area.x, area.y, area.w, area.h].map(|v| v as u16);
            // Other areas of the same picture follow.
            request._pad[0] = if i + 1 < count { FB_MORE } else { 0 };
            let _ = port_call(self.port, &pack_msg(MSG_FB_PRESENT, &request));
        }
    }

    pub fn frame(&self) -> &Shm {
        &self.frame
    }

    pub fn has_hw_cursor(&self) -> bool {
        self.cursor.is_some() || self.host.is_some()
    }

    /// Uploads a 64×64 ARGB32 cursor bitmap (`0xAARRGGBB`) to the hardware cursor plane.
    /// Falls back permanently to software cursor if the display driver rejects it.
    pub fn set_cursor_image(&mut self, argb: &[u32; 64 * 64], hot: (i32, i32)) -> bool {
        if let Some(host) = &mut self.host {
            host.change(|words| {
                words[..3].copy_from_slice(&[HOST_POINTER_IMAGE, hot.0 as u32, hot.1 as u32]);
                words[3..3 + argb.len()].copy_from_slice(argb);
            });
            return true;
        }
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

    /// Hides the pointer. `locked`: a program uses its movements.
    pub fn hide_cursor(&mut self, locked: bool) {
        match &mut self.host {
            Some(host) if locked => host.set_kind(HOST_POINTER_LOCKED),
            Some(host) => host.set_kind(HOST_POINTER_HIDDEN),
            None => self.move_cursor(0, 0, false),
        }
    }

    /// Moves or hides the hardware cursor plane without redrawing the screen.
    pub fn move_cursor(&mut self, x: i32, y: i32, visible: bool) {
        // That one knows where it is.
        if let Some(host) = &mut self.host {
            return host.set_kind(HOST_POINTER_IMAGE);
        }
        if self.cursor.is_none() {
            return;
        }
        let mut request = FbPacket::empty();
        request.dirty = [x as i16 as u16, y as i16 as u16, u16::from(visible), 0];
        let _ = port_call(self.port, &pack_msg(MSG_FB_CURSOR_MOVE, &request));
    }
}
