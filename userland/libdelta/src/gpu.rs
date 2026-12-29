//! Client helpers for the Standard-edition external GPU service (`svc.gpu`).
//!
//! Licensed under LGPL-2.1-or-later as part of `libdelta`.

use delta_abi::gpu::{
    GPU_BO_ALLOC, GPU_BO_FREE, GPU_BO_IMPORT_SHM, GPU_CURSOR_IMAGE, GPU_CURSOR_MOVE,
    GpuAdapterPacket, GpuBoPacket, GpuContextPacket, GpuControlPacket, GpuCursorPacket,
    GpuDisplayMode, GpuFencePacket, GpuModeListPacket, GpuModePacket, GpuPresentPacket,
    GpuSubmitPacket, GpuTelemetryPacket, MSG_GPU_ADAPTER, MSG_GPU_BO, MSG_GPU_CONTROL,
    MSG_GPU_CTX_CREATE, MSG_GPU_CTX_DESTROY, MSG_GPU_CURSOR, MSG_GPU_MODES, MSG_GPU_PRESENT,
    MSG_GPU_SET_MODE, MSG_GPU_SUBMIT, MSG_GPU_TELEMETRY, MSG_GPU_WAIT_FENCE,
};
use delta_abi::{SVC_GPU, errno, pack_msg, unpack_msg};

use crate::{Result, port_call, service_lookup, shm_allow_port};

/// Looks up the active `svc.gpu` service port, if an external GPU driver is running.
pub fn port() -> Result<usize> {
    service_lookup(SVC_GPU)
}

/// Queries static adapter identification and capability flags from `svc.gpu`.
pub fn adapter() -> Result<GpuAdapterPacket> {
    adapter_on(port()?)
}

/// Same as [`adapter`], reusing an already looked-up `svc.gpu` port.
pub fn adapter_on(gpu_port: usize) -> Result<GpuAdapterPacket> {
    let reply = port_call(
        gpu_port,
        &pack_msg(MSG_GPU_ADAPTER, &GpuAdapterPacket::default()),
    )?;
    unpack_msg(&reply).ok_or(errno::ENOSYS)
}

/// Queries live GPU telemetry (utilisation, VRAM, temperature, clocks, fan).
pub fn telemetry() -> Result<GpuTelemetryPacket> {
    telemetry_on(port()?)
}

/// Same as [`telemetry`], reusing an already looked-up `svc.gpu` port.
pub fn telemetry_on(gpu_port: usize) -> Result<GpuTelemetryPacket> {
    let reply = port_call(
        gpu_port,
        &pack_msg(MSG_GPU_TELEMETRY, &GpuTelemetryPacket::default()),
    )?;
    let packet: GpuTelemetryPacket = unpack_msg(&reply).ok_or(errno::ENOSYS)?;
    if packet.status < 0 {
        return Err(packet.status as isize);
    }
    Ok(packet)
}

/// Reads supported display modes from `svc.gpu` into `out`, returning `(written, total)`.
pub fn modes(out: &mut [GpuDisplayMode]) -> Result<(usize, usize)> {
    modes_on(port()?, out)
}

/// Same as [`modes`], reusing an already looked-up `svc.gpu` port.
pub fn modes_on(gpu_port: usize, out: &mut [GpuDisplayMode]) -> Result<(usize, usize)> {
    let mut written = 0usize;
    let mut start = 0u16;
    let total = loop {
        let req = GpuModeListPacket {
            start,
            ..Default::default()
        };
        let reply = port_call(gpu_port, &pack_msg(MSG_GPU_MODES, &req))?;
        let pkt: GpuModeListPacket = unpack_msg(&reply).ok_or(errno::ENOSYS)?;
        if pkt.status < 0 {
            return Err(pkt.status as isize);
        }
        let total = usize::from(pkt.total);
        let count = usize::from(pkt.count).min(pkt.modes.len());
        if count == 0 {
            break total;
        }
        for mode in &pkt.modes[..count] {
            if written < out.len() {
                out[written] = *mode;
                written += 1;
            }
        }
        start = start.saturating_add(count as u16);
        if usize::from(start) >= total || written >= out.len() {
            break total;
        }
    };
    Ok((written, total))
}

/// Sets the display mode on `svc.gpu`. Intended for `drv-fb` / system display management.
pub fn set_mode_on(
    gpu_port: usize,
    width: u32,
    height: u32,
    refresh_hz: u16,
    flags: u16,
) -> Result<GpuModePacket> {
    let req = GpuModePacket {
        width,
        height,
        refresh_hz,
        flags,
        pitch: 0,
        status: 0,
    };
    let reply = port_call(gpu_port, &pack_msg(MSG_GPU_SET_MODE, &req))?;
    let pkt: GpuModePacket = unpack_msg(&reply).ok_or(errno::ENOSYS)?;
    if pkt.status < 0 {
        return Err(pkt.status as isize);
    }
    Ok(pkt)
}

/// Presents a shared-memory framebuffer (`shm_id`) to `svc.gpu`.
/// Automatically authorises `gpu_port` to map `shm_id` if needed.
pub fn present_on(gpu_port: usize, req: &GpuPresentPacket) -> Result<()> {
    let _ = shm_allow_port(req.shm_id as usize, gpu_port);
    let reply = port_call(gpu_port, &pack_msg(MSG_GPU_PRESENT, req))?;
    let pkt: GpuPresentPacket = unpack_msg(&reply).ok_or(errno::ENOSYS)?;
    if pkt.status < 0 {
        return Err(pkt.status as isize);
    }
    Ok(())
}

/// Uploads a 64×64 ARGB32 hardware cursor image from `shm_id` to `svc.gpu`.
pub fn set_cursor_image_on(
    gpu_port: usize,
    shm_id: u32,
    hotspot_x: u8,
    hotspot_y: u8,
) -> Result<()> {
    let _ = shm_allow_port(shm_id as usize, gpu_port);
    let req = GpuCursorPacket {
        op: GPU_CURSOR_IMAGE,
        visible: 1,
        hotspot_x,
        hotspot_y,
        shm_id,
        x: 0,
        y: 0,
        status: 0,
    };
    let reply = port_call(gpu_port, &pack_msg(MSG_GPU_CURSOR, &req))?;
    let pkt: GpuCursorPacket = unpack_msg(&reply).ok_or(errno::ENOSYS)?;
    if pkt.status < 0 {
        return Err(pkt.status as isize);
    }
    Ok(())
}

/// Moves or hides the hardware cursor on `svc.gpu`.
pub fn move_cursor_on(gpu_port: usize, x: i32, y: i32, visible: bool) -> Result<()> {
    let req = GpuCursorPacket {
        op: GPU_CURSOR_MOVE,
        visible: u8::from(visible),
        hotspot_x: 0,
        hotspot_y: 0,
        shm_id: 0,
        x,
        y,
        status: 0,
    };
    let reply = port_call(gpu_port, &pack_msg(MSG_GPU_CURSOR, &req))?;
    let pkt: GpuCursorPacket = unpack_msg(&reply).ok_or(errno::ENOSYS)?;
    if pkt.status < 0 {
        return Err(pkt.status as isize);
    }
    Ok(())
}

/// Sends a power/fan/clock control request to `svc.gpu` (administrator / system only).
pub fn control(req: &GpuControlPacket) -> Result<GpuControlPacket> {
    let reply = port_call(port()?, &pack_msg(MSG_GPU_CONTROL, req))?;
    let pkt: GpuControlPacket = unpack_msg(&reply).ok_or(errno::ENOSYS)?;
    if pkt.status < 0 {
        return Err(pkt.status as isize);
    }
    Ok(pkt)
}

/// Creates a 3D/compute context on `svc.gpu`. If `shm_id != 0` (e.g. `GPU_CTX_HOST3D`),
/// authorises `gpu_port` to map `shm_id` automatically.
pub fn ctx_create_on(gpu_port: usize, shm_id: u32, flags: u32) -> Result<GpuContextPacket> {
    if shm_id != 0 {
        let _ = shm_allow_port(shm_id as usize, gpu_port);
    }
    let req = GpuContextPacket {
        ctx_id: 0,
        shm_id,
        flags,
        features: 0,
        status: 0,
    };
    let reply = port_call(gpu_port, &pack_msg(MSG_GPU_CTX_CREATE, &req))?;
    let pkt: GpuContextPacket = unpack_msg(&reply).ok_or(errno::ENOSYS)?;
    if pkt.status < 0 {
        return Err(pkt.status as isize);
    }
    if pkt.ctx_id == 0 {
        return Err(errno::EINVAL);
    }
    Ok(pkt)
}

/// Destroys a previously created 3D/compute context on `svc.gpu`.
pub fn ctx_destroy_on(gpu_port: usize, ctx_id: u32) -> Result<()> {
    let req = GpuContextPacket {
        ctx_id,
        ..Default::default()
    };
    let reply = port_call(gpu_port, &pack_msg(MSG_GPU_CTX_DESTROY, &req))?;
    let pkt: GpuContextPacket = unpack_msg(&reply).ok_or(errno::ENOSYS)?;
    if pkt.status < 0 {
        return Err(pkt.status as isize);
    }
    Ok(())
}

/// Submits a raw command buffer in `req.cmd_shm_id` to `svc.gpu`, returning the fence token.
pub fn submit_on(gpu_port: usize, req: &GpuSubmitPacket) -> Result<u32> {
    let _ = shm_allow_port(req.cmd_shm_id as usize, gpu_port);
    if req.target_shm_id != 0 {
        let _ = shm_allow_port(req.target_shm_id as usize, gpu_port);
    }
    let reply = port_call(gpu_port, &pack_msg(MSG_GPU_SUBMIT, req))?;
    let pkt: GpuSubmitPacket = unpack_msg(&reply).ok_or(errno::ENOSYS)?;
    if pkt.status < 0 {
        return Err(pkt.status as isize);
    }
    Ok(pkt.fence_id)
}

/// Polls (`timeout_ms == 0`) or waits for `fence_id` on `ctx_id` to signal.
pub fn wait_fence_on(gpu_port: usize, ctx_id: u32, fence_id: u32, timeout_ms: u32) -> Result<()> {
    let req = GpuFencePacket {
        ctx_id,
        fence_id,
        timeout_ms,
        status: 0,
    };
    let reply = port_call(gpu_port, &pack_msg(MSG_GPU_WAIT_FENCE, &req))?;
    let pkt: GpuFencePacket = unpack_msg(&reply).ok_or(errno::ENOSYS)?;
    if pkt.status < 0 {
        return Err(pkt.status as isize);
    }
    Ok(())
}

/// Allocates a GPU buffer object of `size` bytes on `ctx_id`.
pub fn bo_alloc_on(gpu_port: usize, ctx_id: u32, size: u32, usage: u8) -> Result<GpuBoPacket> {
    let req = GpuBoPacket {
        op: GPU_BO_ALLOC,
        usage,
        _pad: 0,
        ctx_id,
        handle: 0,
        shm_id: 0,
        size,
        status: 0,
    };
    let reply = port_call(gpu_port, &pack_msg(MSG_GPU_BO, &req))?;
    let pkt: GpuBoPacket = unpack_msg(&reply).ok_or(errno::ENOSYS)?;
    if pkt.status < 0 {
        return Err(pkt.status as isize);
    }
    Ok(pkt)
}

/// Imports an existing `Shm` buffer (`shm_id`, `size` bytes) as a GPU buffer object on `ctx_id`.
pub fn bo_import_shm_on(
    gpu_port: usize,
    ctx_id: u32,
    shm_id: u32,
    size: u32,
    usage: u8,
) -> Result<GpuBoPacket> {
    let _ = shm_allow_port(shm_id as usize, gpu_port);
    let req = GpuBoPacket {
        op: GPU_BO_IMPORT_SHM,
        usage,
        _pad: 0,
        ctx_id,
        handle: 0,
        shm_id,
        size,
        status: 0,
    };
    let reply = port_call(gpu_port, &pack_msg(MSG_GPU_BO, &req))?;
    let pkt: GpuBoPacket = unpack_msg(&reply).ok_or(errno::ENOSYS)?;
    if pkt.status < 0 {
        return Err(pkt.status as isize);
    }
    Ok(pkt)
}

/// Frees a GPU buffer object `handle` on `ctx_id`.
pub fn bo_free_on(gpu_port: usize, ctx_id: u32, handle: u32) -> Result<()> {
    let req = GpuBoPacket {
        op: GPU_BO_FREE,
        usage: 0,
        _pad: 0,
        ctx_id,
        handle,
        shm_id: 0,
        size: 0,
        status: 0,
    };
    let reply = port_call(gpu_port, &pack_msg(MSG_GPU_BO, &req))?;
    let pkt: GpuBoPacket = unpack_msg(&reply).ok_or(errno::ENOSYS)?;
    if pkt.status < 0 {
        return Err(pkt.status as isize);
    }
    Ok(())
}
