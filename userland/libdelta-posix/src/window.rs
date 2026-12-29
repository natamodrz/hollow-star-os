//! Desktop window, partial present, Game Mode & Pointer Lock C API (`<delta/window.h>`,
//! LGPL-2.1-or-later).

use core::ffi::{CStr, c_char, c_int};
use core::ptr::null_mut;

use libdelta::delta_abi::{
    DESKTOP_POLL_HOVER, DESKTOP_POLL_LOCK, DESKTOP_POLL_RAW, DESKTOP_POLL_WAIT, DesktopPacket,
    KeyCode, MSG_DESKTOP_CONNECT, MSG_DESKTOP_EXIT_TO_SHELL, MSG_DESKTOP_POLL_KEY,
    MSG_DESKTOP_PRESENT, SVC_DESKTOP, decode_key_char, errno as code, pack_msg, unpack_msg,
};
use libdelta::{Shm, port_call, service_lookup};

use crate::{Global, fail};

const MAX_WINDOWS: usize = 4;

#[repr(C)]
pub struct DeltaEvent {
    pub kind: u8,
    pub ch: u8,
    pub x: i32,
    pub y: i32,
}

struct CWindow {
    port: usize,
    frame: Shm,
    width: u32,
    height: u32,
    flags: u32,
    pointer_locked: bool,
    raw_keys: bool,
}

static WINDOWS: Global<[Option<CWindow>; MAX_WINDOWS]> = Global::new([const { None }; MAX_WINDOWS]);

fn desktop_call(
    port: usize,
    tag: u64,
    flags: u32,
    pkt: &DesktopPacket,
) -> Result<DesktopPacket, isize> {
    let mut msg = pack_msg(tag, pkt);
    msg.flags = flags;
    let reply = port_call(port, &msg)?;
    let ans = unpack_msg::<DesktopPacket>(&reply).ok_or(code::EIO)?;
    if ans.status < 0 {
        Err(ans.status as isize)
    } else {
        Ok(ans)
    }
}

/// # Safety
/// `title` is null or a NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn delta_window_open(
    title: *const c_char,
    width: u32,
    height: u32,
    flags: u32,
) -> c_int {
    let Ok(port) = service_lookup(SVC_DESKTOP) else {
        return fail(code::ENOENT);
    };
    let name = if title.is_null() {
        "Window"
    } else {
        // SAFETY: caller passes a NUL-terminated C string.
        unsafe { CStr::from_ptr(title) }
            .to_str()
            .unwrap_or("Window")
    };
    let mut req = DesktopPacket::with_text(name.as_bytes());
    req.width = width;
    req.height = height;
    let Ok(asked) = desktop_call(port, MSG_DESKTOP_CONNECT, flags, &req) else {
        return fail(code::EIO);
    };
    let (w, h) = (asked.width.max(1), asked.height.max(1));
    let Some(bytes) = (w as usize)
        .checked_mul(h as usize)
        .and_then(|n| n.checked_mul(4))
    else {
        return fail(code::ENOMEM);
    };
    let Ok(frame) = Shm::new(bytes) else {
        return fail(code::ENOMEM);
    };
    if frame.allow(port).is_err() {
        return fail(code::EPERM);
    }
    req.width = w;
    req.height = h;
    req.shm_id = frame.id() as u64;
    if desktop_call(port, MSG_DESKTOP_CONNECT, flags, &req).is_err() {
        return fail(code::EIO);
    }
    // SAFETY: single-process POSIX window table.
    let table = unsafe { &mut *WINDOWS.get() };
    let Some(idx) = table.iter().position(Option::is_none) else {
        return fail(code::ENOMEM);
    };
    table[idx] = Some(CWindow {
        port,
        frame,
        width: w,
        height: h,
        flags,
        pointer_locked: false,
        raw_keys: false,
    });
    idx as c_int
}

/// # Safety
/// `width` and `height` may be null or writable `u32` pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn delta_window_pixels(
    handle: c_int,
    width: *mut u32,
    height: *mut u32,
) -> *mut u32 {
    if handle < 0 || (handle as usize) >= MAX_WINDOWS {
        fail(code::EINVAL);
        return null_mut();
    }
    // SAFETY: single-process POSIX window table.
    let table = unsafe { &mut *WINDOWS.get() };
    let Some(win) = table[handle as usize].as_mut() else {
        fail(code::EINVAL);
        return null_mut();
    };
    if !width.is_null() {
        // SAFETY: caller provides writable `u32`.
        unsafe { width.write(win.width) };
    }
    if !height.is_null() {
        // SAFETY: caller provides writable `u32`.
        unsafe { height.write(win.height) };
    }
    win.frame.as_mut_ptr().cast()
}

#[unsafe(no_mangle)]
pub extern "C" fn delta_window_present(handle: c_int, x: u32, y: u32, w: u32, h: u32) -> c_int {
    crate::gpu::before_present();
    if handle < 0 || (handle as usize) >= MAX_WINDOWS {
        return fail(code::EINVAL);
    }
    // SAFETY: single-process POSIX window table.
    let table = unsafe { &*WINDOWS.get() };
    let Some(win) = table[handle as usize].as_ref() else {
        return fail(code::EINVAL);
    };
    let mut req = DesktopPacket::empty();
    req.shm_id = win.frame.id() as u64;
    if w > 0 && h > 0 {
        req.set_damage(x, y, w, h);
    }
    match desktop_call(win.port, MSG_DESKTOP_PRESENT, 0, &req) {
        Ok(_) => 0,
        Err(e) => fail(e),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn delta_window_set_pointer_lock(handle: c_int, locked: c_int) -> c_int {
    if handle < 0 || (handle as usize) >= MAX_WINDOWS {
        return fail(code::EINVAL);
    }
    // SAFETY: single-process POSIX window table.
    let table = unsafe { &mut *WINDOWS.get() };
    let Some(win) = table[handle as usize].as_mut() else {
        return fail(code::EINVAL);
    };
    win.pointer_locked = locked != 0;
    0
}

/// Asks for `KeyDown` / `KeyUp` events with USB HID usages (games).
#[unsafe(no_mangle)]
pub extern "C" fn delta_window_set_raw_keys(handle: c_int, on: c_int) -> c_int {
    if handle < 0 || (handle as usize) >= MAX_WINDOWS {
        return fail(code::EINVAL);
    }
    // SAFETY: single-process POSIX window table.
    let table = unsafe { &mut *WINDOWS.get() };
    let Some(win) = table[handle as usize].as_mut() else {
        return fail(code::EINVAL);
    };
    win.raw_keys = on != 0;
    0
}

/// # Safety
/// `out` must point to a writable [`DeltaEvent`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn delta_window_poll(
    handle: c_int,
    timeout_ms: u32,
    out: *mut DeltaEvent,
) -> c_int {
    if handle < 0 || (handle as usize) >= MAX_WINDOWS || out.is_null() {
        return fail(code::EINVAL);
    }
    // SAFETY: single-process POSIX window table.
    let table = unsafe { &mut *WINDOWS.get() };
    let Some(win) = table[handle as usize].as_mut() else {
        return fail(code::EINVAL);
    };
    let mut req = DesktopPacket::empty();
    req.arg = u64::from(timeout_ms);
    let mut flags = DESKTOP_POLL_HOVER;
    if timeout_ms > 0 {
        flags |= DESKTOP_POLL_WAIT;
    }
    if win.pointer_locked {
        flags |= DESKTOP_POLL_LOCK;
    }
    if win.raw_keys {
        flags |= DESKTOP_POLL_RAW;
    }
    let Ok(reply) = desktop_call(win.port, MSG_DESKTOP_POLL_KEY, flags, &req) else {
        return -1;
    };
    if reply.key_kind == KeyCode::None as u8 {
        return 0;
    }
    if reply.key_kind == KeyCode::Esc as u8 && win.pointer_locked {
        win.pointer_locked = false;
    }
    let (mut x, mut y) = reply.pointer_xy();
    if reply.key_kind == KeyCode::Resize as u8 {
        let mut ask = DesktopPacket::empty();
        ask.width = x.max(64);
        ask.height = y.max(64);
        if let Ok(granted) = desktop_call(win.port, MSG_DESKTOP_CONNECT, win.flags, &ask) {
            let new_w = granted.width.max(64);
            let new_h = granted.height.max(64);
            if let Some(bytes) = (new_w as usize)
                .checked_mul(new_h as usize)
                .and_then(|n| n.checked_mul(4))
                && let Ok(new_frame) = Shm::new(bytes)
                && new_frame.allow(win.port).is_ok()
            {
                let mut r = DesktopPacket::empty();
                r.width = new_w;
                r.height = new_h;
                r.shm_id = new_frame.id() as u64;
                if desktop_call(win.port, MSG_DESKTOP_CONNECT, win.flags, &r).is_ok() {
                    win.frame = new_frame;
                    win.width = new_w;
                    win.height = new_h;
                    x = new_w;
                    y = new_h;
                }
            }
        }
    }
    // SAFETY: caller provides a writable `DeltaEvent`.
    unsafe {
        out.write(DeltaEvent {
            kind: reply.key_kind,
            ch: reply.key_ch,
            x: x as i32,
            y: y as i32,
        });
    }
    if reply.key_kind == KeyCode::SessionEnd as u8 {
        return -1;
    }
    1
}

#[unsafe(no_mangle)]
pub extern "C" fn delta_window_close(handle: c_int) {
    if handle < 0 || (handle as usize) >= MAX_WINDOWS {
        return;
    }
    // SAFETY: single-process POSIX window table.
    let table = unsafe { &mut *WINDOWS.get() };
    if let Some(win) = table[handle as usize].take() {
        let _ = desktop_call(
            win.port,
            MSG_DESKTOP_EXIT_TO_SHELL,
            0,
            &DesktopPacket::empty(),
        );
    }
}

/// Writes the character of `ch` of a `DELTA_KEY_CHAR` event as UTF-8 with a closing NUL into
/// `out` (at least 5 bytes) and returns its length in bytes, or 0 for no character.
///
/// # Safety
/// `out` must point to at least 5 writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn delta_key_char_utf8(ch: u8, out: *mut c_char) -> c_int {
    if out.is_null() {
        return 0;
    }
    let mut bytes = [0u8; 5];
    let len = match decode_key_char(ch) {
        '\0' => 0,
        c => c.encode_utf8(&mut bytes).len(),
    };
    // SAFETY: the caller gives at least 5 writable bytes; `len` is at most 4.
    unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr().cast(), out, len + 1) };
    len as c_int
}
