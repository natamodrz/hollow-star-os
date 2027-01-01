//! Clean-room LGPL-2.1 C bridge for Intel HD Haswell 3D GPU (`RCS0`) submission via `svc.fb`.
//!
//! Exposes `delta_gpu_available()` and `delta_gpu_draw_triangles()` for `libGLESv1_CM` (`gles1.c`).

use core::ptr::copy_nonoverlapping;
use core::sync::atomic::{AtomicI32, Ordering};

use libdelta::delta_abi::{
    FB_FLIP_3D, FbPacket, GPU3D_MAGIC, GPU3D_VERTEX_OFFSET, Gpu3dHeader, MSG_FB_GET_INFO,
    MSG_FB_GPU_3D_DRAW, SVC_FB, SVC_HOST, pack_msg, unpack_msg,
};
use libdelta::delta_abi::{SHM_AREA, host_3d::VULKAN as VULKAN_FEATURE};
use libdelta::host3d::{Host3d, HostShared};
use libdelta::{Shm, port_call, service_lookup};

use crate::Global;

/// Cached availability: `-1` = unchecked, `0` = CPU only, `1` = Haswell 3D `RCS0` active.
static GPU_STATE: AtomicI32 = AtomicI32::new(-1);

/// Returns `1` when `svc.fb` reports `FB_FLIP_3D` (Haswell 3D `RCS0` active), `0` otherwise.
#[unsafe(no_mangle)]
pub extern "C" fn delta_gpu_available() -> i32 {
    let cached = GPU_STATE.load(Ordering::Relaxed);
    if cached >= 0 {
        return cached;
    }
    let avail = (|| -> Option<i32> {
        let port = service_lookup(SVC_FB).ok()?;
        let reply = port_call(port, &pack_msg(MSG_FB_GET_INFO, &FbPacket::empty())).ok()?;
        let info: FbPacket = unpack_msg(&reply)?;
        Some(i32::from(info.hw_active == FB_FLIP_3D))
    })()
    .unwrap_or(0);
    GPU_STATE.store(avail, Ordering::Relaxed);
    avail
}

/// Submits an interleaved `[x, y, z, w, r, g, b, a]` vertex batch to `svc.fb` (`MSG_FB_GPU_3D_DRAW`).
/// Returns `0` on hardware render success, or `-1` so `libGLESv1_CM` falls back to CPU rasterization.
///
/// # Safety
/// `pixels` must point to at least `width * height` `u32` pixels, `verts` to `vertex_count * 8`
/// `f32` values, and `solid_rgba` to 4 `f32` values.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn delta_gpu_draw_triangles(
    width: u32,
    height: u32,
    pixels: *mut u32,
    verts: *const f32,
    vertex_count: u32,
    topology: u32,
    flags: u32,
    clear_color: u32,
    solid_rgba: *const f32,
) -> i32 {
    if delta_gpu_available() == 0
        || pixels.is_null()
        || verts.is_null()
        || solid_rgba.is_null()
        || width == 0
        || height == 0
        || vertex_count == 0
        || vertex_count > 512
    {
        return -1;
    }
    let Ok(port) = service_lookup(SVC_FB) else {
        return -1;
    };
    let vert_bytes = vertex_count as usize * 32;
    let pixels_off = (GPU3D_VERTEX_OFFSET + vert_bytes).next_multiple_of(64);
    let pixels_bytes = match (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
    {
        Some(n) if n > 0 => n,
        _ => return -1,
    };
    let total = match pixels_off.checked_add(pixels_bytes) {
        Some(n) => n,
        None => return -1,
    };
    let Ok(mut shm) = Shm::new(total) else {
        return -1;
    };
    if shm.allow(port).is_err() {
        return -1;
    }
    // SAFETY: `solid_rgba` points to 4 `f32` floats as required by caller contract.
    let rgba = unsafe {
        [
            *solid_rgba,
            *solid_rgba.add(1),
            *solid_rgba.add(2),
            *solid_rgba.add(3),
        ]
    };
    let header = Gpu3dHeader {
        magic: GPU3D_MAGIC,
        width,
        height,
        vertex_count,
        topology,
        flags,
        clear_color,
        solid_rgba: rgba,
    };
    // SAFETY: `shm` has `total >= pixels_off + pixels_bytes`, `verts` has `vert_bytes`, and
    // `pixels` has `pixels_bytes`.
    unsafe {
        core::ptr::write_unaligned(shm.as_mut_ptr() as *mut Gpu3dHeader, header);
        copy_nonoverlapping(
            verts as *const u8,
            shm.as_mut_ptr().add(GPU3D_VERTEX_OFFSET),
            vert_bytes,
        );
        copy_nonoverlapping(
            pixels as *const u8,
            shm.as_mut_ptr().add(pixels_off),
            pixels_bytes,
        );
    }
    let mut req = FbPacket::empty();
    req.shm_id = shm.id() as u64;
    let Ok(reply) = port_call(port, &pack_msg(MSG_FB_GPU_3D_DRAW, &req)) else {
        return -1;
    };
    let Some(ack) = unpack_msg::<FbPacket>(&reply) else {
        return -1;
    };
    if ack.status != 0 {
        if ack.hw_active != FB_FLIP_3D {
            GPU_STATE.store(0, Ordering::Relaxed);
        }
        return -1;
    }
    // SAFETY: `pixels` has `pixels_bytes` writable bytes and `shm` has `pixels_off + pixels_bytes`.
    unsafe {
        copy_nonoverlapping(
            shm.as_ptr().add(pixels_off),
            pixels as *mut u8,
            pixels_bytes,
        );
    }
    0
}

/// Drawing by the computer of this virtual machine, for the one thread that uses OpenGL.
static HOST: Global<Option<Host3d>> = Global::new(None);
static FINISH: Global<Option<extern "C" fn()>> = Global::new(None);

fn host() -> &'static mut Option<Host3d> {
    // SAFETY: OpenGL belongs to one thread, and nobody keeps the result.
    unsafe { &mut *HOST.get() }
}

/// Returns 1 if there may be such a computer, without asking it.
#[unsafe(no_mangle)]
pub extern "C" fn delta_host3d_known() -> i32 {
    service_lookup(SVC_HOST).is_ok().into()
}

/// Returns 1 if that computer draws pictures of at most `pixels` pixels from now on.
#[unsafe(no_mangle)]
pub extern "C" fn delta_host3d_open(pixels: u32) -> i32 {
    *host() = None;
    *host() = Host3d::open(pixels as usize);
    host().is_some().into()
}

#[unsafe(no_mangle)]
pub extern "C" fn delta_host3d_close() {
    *host() = None;
}

/// What the other side can do, as [`delta_abi::host_3d::FEATURES`].
#[unsafe(no_mangle)]
pub extern "C" fn delta_host3d_features() -> u32 {
    host().as_ref().map_or(0, Host3d::features)
}

/// Room for the `words` words of a command, which must be filled before the next call, or null.
#[unsafe(no_mangle)]
pub extern "C" fn delta_host3d_command(kind: u32, words: u32) -> *mut u32 {
    let room = host()
        .as_mut()
        .and_then(|host| host.command(kind, words as usize));
    room.map_or(core::ptr::null_mut(), |room| room.as_mut_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn delta_host3d_submit() -> i32 {
    host().as_mut().is_some_and(Host3d::submit).into()
}

/// Waits for the picture. It is valid until the next command, or null after an error.
#[unsafe(no_mangle)]
pub extern "C" fn delta_host3d_picture(pixels: u32) -> *const u32 {
    let picture = host()
        .as_mut()
        .and_then(|host| host.picture(pixels as usize));
    picture.map_or(core::ptr::null(), <[u32]>::as_ptr)
}

/// Waits for a part of what is drawn into now. It is valid until the next command, or null.
#[unsafe(no_mangle)]
pub extern "C" fn delta_host3d_read(x: u32, y: u32, w: u32, h: u32) -> *const u32 {
    let part = host().as_mut().and_then(|host| host.part([x, y, w, h]));
    part.map_or(core::ptr::null(), <[u32]>::as_ptr)
}

/// Waits for all commands, and gives the `bytes` bytes that a [`delta_abi::host_3d::VIRGL_HEAR`] has put
/// where pictures begin. They are valid until the next command. Null after an error.
#[unsafe(no_mangle)]
pub extern "C" fn delta_host3d_answer(bytes: u32) -> *const u8 {
    let answer = host().as_mut().and_then(|host| host.answer(bytes as usize));
    answer.map_or(core::ptr::null(), <[u8]>::as_ptr)
}

/// `finish` runs before each `delta_window_present`.
#[unsafe(no_mangle)]
pub extern "C" fn delta_host3d_before_present(finish: Option<extern "C" fn()>) {
    // SAFETY: as for `host`.
    unsafe { *FINISH.get() = finish };
}

/// Puts what OpenGL has drawn into the memory of the program.
pub fn before_present() {
    // SAFETY: as for `host`.
    if let Some(finish) = unsafe { *FINISH.get() } {
        finish();
    }
}

/// Computing by that computer. `cl.c` calls these functions only while it holds its lock.
static COMPUTER: Global<Option<Host3d>> = Global::new(None);

fn computer() -> &'static mut Option<Host3d> {
    // SAFETY: the lock of `cl.c` lets in one thread, and nobody keeps the result.
    unsafe { &mut *COMPUTER.get() }
}

/// Returns 1 if there is another computer. It gives at most `bytes` bytes at once.
#[unsafe(no_mangle)]
pub extern "C" fn delta_hostcl_open(bytes: u32) -> i32 {
    *computer() = Host3d::open(bytes.div_ceil(4) as usize);
    computer().is_some().into()
}

#[unsafe(no_mangle)]
pub extern "C" fn delta_hostcl_close() {
    *computer() = None;
}

/// One of the words that it tells, as [`delta_abi::host_3d::FEATURES`].
#[unsafe(no_mangle)]
pub extern "C" fn delta_hostcl_word(place: u32) -> u32 {
    match computer() {
        Some(host) if place < 32 => host.told(place as usize),
        _ => 0,
    }
}

/// As [`delta_host3d_command`].
#[unsafe(no_mangle)]
pub extern "C" fn delta_hostcl_command(kind: u32, words: u32) -> *mut u32 {
    let room = computer()
        .as_mut()
        .and_then(|host| host.command(kind, words as usize));
    room.map_or(core::ptr::null_mut(), |room| room.as_mut_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn delta_hostcl_submit() -> i32 {
    computer().as_mut().is_some_and(Host3d::submit).into()
}

/// Waits until all kernels have ended.
#[unsafe(no_mangle)]
pub extern "C" fn delta_hostcl_finish() -> i32 {
    let end = computer().as_mut().and_then(|host| host.computed(0, 0));
    end.is_some().into()
}

/// Waits too, and gives a part of the memory, which is valid until the next command, or null.
#[unsafe(no_mangle)]
pub extern "C" fn delta_hostcl_read(first: u32, bytes: u32) -> *const u8 {
    let part = computer()
        .as_mut()
        .and_then(|host| host.computed(first, bytes as usize));
    part.map_or(core::ptr::null(), <[u8]>::as_ptr)
}

/// Vulkan by that computer. `vulkan.c` of lin-compat lets in one thread at a time.
static VULKAN: Global<Option<Host3d>> = Global::new(None);
fn vulkan() -> &'static mut Option<Host3d> {
    // SAFETY: as above, and nobody keeps the result.
    unsafe { &mut *VULKAN.get() }
}

/// Returns 1 if that computer does calls of Vulkan, with at most `bytes` bytes for an answer.
#[unsafe(no_mangle)]
pub extern "C" fn delta_hostvk_open(bytes: u32) -> i32 {
    let host = Host3d::open(bytes.div_ceil(4) as usize);
    *vulkan() = host.filter(|host| host.features() & VULKAN_FEATURE != 0);
    vulkan().is_some().into()
}

/// As [`delta_host3d_command`].
#[unsafe(no_mangle)]
pub extern "C" fn delta_hostvk_command(kind: u32, words: u32) -> *mut u32 {
    let room = vulkan()
        .as_mut()
        .and_then(|host| host.command(kind, words as usize));
    room.map_or(core::ptr::null_mut(), |room| room.as_mut_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn delta_hostvk_submit() -> i32 {
    vulkan().as_mut().is_some_and(Host3d::submit).into()
}

/// As [`delta_host3d_answer`].
#[unsafe(no_mangle)]
pub extern "C" fn delta_hostvk_answer(bytes: u32) -> *const u8 {
    let answer = vulkan()
        .as_mut()
        .and_then(|host| host.answer(bytes as usize));
    answer.map_or(core::ptr::null(), <[u8]>::as_ptr)
}

/// Makes memory with `bytes` bytes, a multiple of 4096, that this computer and the one around it share,
/// until the program ends. It has parts of `part` bytes with a name each, which go to `names`. Null if
/// that is impossible.
///
/// # Safety
///
/// `names` has room for four words for each part.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn delta_hostvk_memory(bytes: u32, part: u32, names: *mut u32) -> *mut u8 {
    let (bytes, part) = (bytes as usize, part as usize);
    let size = |i: usize| part.min(bytes - i * part);
    let mut parts = [const { None }; 8];
    let count = bytes.div_ceil(part);
    if count > parts.len() {
        return core::ptr::null_mut();
    }
    for (i, place) in parts[..count].iter_mut().enumerate() {
        let Some(memory) = HostShared::new(size(i)) else {
            return core::ptr::null_mut();
        };
        // SAFETY: the caller gives room for four words for each part.
        unsafe { copy_nonoverlapping(memory.name.as_ptr(), names.add(i * 4), 4) };
        *place = Some(memory);
    }
    if count == 1 {
        let start = parts[0].as_mut().map(HostShared::start);
        core::mem::forget(parts);
        return start.unwrap_or(core::ptr::null_mut());
    }
    // Once more, one behind the other.
    const STEP: usize = 1 << 20;
    for start in SHM_AREA.step_by(STEP) {
        let mut there = 0;
        for (i, memory) in parts.iter().flatten().enumerate() {
            let at = start + i * part;
            if libdelta::shm_map_at(memory.id(), at, size(i) / 4096).is_err() {
                break;
            }
            there += 1;
        }
        if there == count {
            for memory in parts.iter_mut().flatten() {
                // SAFETY: nobody has used this mapping either.
                let _ = unsafe { libdelta::shm_unmap_at(memory.id(), memory.start()) };
            }
            core::mem::forget(parts);
            return start as *mut u8;
        }
        for (i, memory) in parts.iter().flatten().take(there).enumerate() {
            let at = (start + i * part) as *mut u8;
            // SAFETY: nobody has used this mapping.
            let _ = unsafe { libdelta::shm_unmap_at(memory.id(), at) };
        }
    }
    core::ptr::null_mut()
}
