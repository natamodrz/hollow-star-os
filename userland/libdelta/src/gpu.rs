//! Client helpers for the Standard-edition external GPU service (`svc.gpu`).
//!
//! Licensed under LGPL-2.1-or-later as part of `libdelta`.

use delta_abi::gpu::{
    GPU_CURSOR_IMAGE, GPU_CURSOR_MOVE, GpuAdapterPacket, GpuControlPacket, GpuCursorPacket,
    GpuDisplayMode, GpuModeListPacket, GpuModePacket, GpuPresentPacket, GpuTelemetryPacket,
    MSG_GPU_ADAPTER, MSG_GPU_CONTROL, MSG_GPU_CURSOR, MSG_GPU_MODES, MSG_GPU_PRESENT,
    MSG_GPU_SET_MODE, MSG_GPU_TELEMETRY,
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
