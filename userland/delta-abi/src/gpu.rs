//! GPU service (`svc.gpu`) protocol: packets and status codes shared with Hollow Star OS+.
//!
//! Only the wire protocol is mirrored. The VideoCore IV register map, control-list and QPU
//! encoders of the Plus `gpu.rs` are private to `drv-v3d` and have no PC counterpart, so a PC
//! without a GPU server simply reports `present = 0` / [`RENDERER_CPU`].

/// Request / reply: GPU identification and active renderer ([`GpuInfoPacket`]).
pub const MSG_GPU_INFO: u64 = 0x901;
/// Draws surfaces into the display framebuffer ([`GpuComposePacket`], reply: same packet with
/// `status`). The caller must have authorised `svc.gpu` on every surface (`ShmAllowPort`) and
/// cleaned the CPU cache over the pixels it changed (`libdelta::cache_clean_rect`).
pub const MSG_GPU_COMPOSE: u64 = 0x902;
/// Reply tag from `drv-v3d`.
pub const MSG_GPU_ACK: u64 = 0x9FF;

/// [`GpuInfoPacket::renderer`]: frames are composed by the CPU (NEON-friendly software path).
pub const RENDERER_CPU: u8 = 0;
/// [`GpuInfoPacket::renderer`]: frames are composed by the V3D GPU.
pub const RENDERER_V3D: u8 = 1;

/// Outcome of a GPU self-test stage ([`GpuInfoPacket::fill_status`] /
/// [`GpuInfoPacket::pipeline_status`]).
pub const GPU_TEST_NOT_RUN: u8 = 0;
pub const GPU_TEST_OK: u8 = 1;
/// Firmware could not allocate or the kernel could not map GPU memory.
pub const GPU_TEST_NO_MEMORY: u8 = 2;
/// The control-list thread did not finish in time (thread was reset).
pub const GPU_TEST_TIMEOUT: u8 = 3;
/// The control-list thread stopped with `CTERR`.
pub const GPU_TEST_CL_ERROR: u8 = 4;
/// The job finished but the memory does not match the CPU reference.
pub const GPU_TEST_MISMATCH: u8 = 5;

/// Short self-test outcome name for logs and diagnostics.
pub fn test_status_name(status: u8) -> &'static str {
    match status {
        GPU_TEST_OK => "OK",
        GPU_TEST_NO_MEMORY => "no GPU memory",
        GPU_TEST_TIMEOUT => "timeout",
        GPU_TEST_CL_ERROR => "control list error",
        GPU_TEST_MISMATCH => "mismatch vs CPU",
        _ => "not run",
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GpuInfoPacket {
    /// `1` when a V3D block answered with the expected `IDENT0`.
    pub present: u8,
    /// V3D technology version (`2` = VideoCore IV).
    pub tech_version: u8,
    /// V3D revision.
    pub revision: u8,
    pub slices: u8,
    pub qpus_per_slice: u8,
    pub tmus_per_slice: u8,
    pub semaphores: u8,
    /// `1` when the tile buffer supports HDR (64-bit colour).
    pub hdr: u8,
    /// Vertex pipe memory in KiB.
    pub vpm_kib: u16,
    /// V3D clock in MHz (`0` = unknown).
    pub clock_mhz: u16,
    /// Which path composes frames (`RENDERER_*`).
    pub renderer: u8,
    /// TBA-2.2 hardware rectangle fill (render-only "clear + store") result (`GPU_TEST_*`).
    pub fill_status: u8,
    /// TBA-2.2 binning + rendering pass result (`GPU_TEST_*`).
    pub pipeline_status: u8,
    /// TBA-2.3 textured quad (NV shader + QPU + TMU) opaque blit result (`GPU_TEST_*`).
    pub blit_status: u8,
    /// Average GPU fill time of the self-test surface in microseconds (`0` = not measured).
    pub fill_us: u32,
    /// CPU fill time of the same surface in microseconds, for comparison.
    pub cpu_fill_us: u32,
    /// VideoCore memory held by `drv-v3d` in KiB.
    pub gpu_mem_kib: u32,
    /// TBA-2.3 premultiplied-alpha blend of a textured quad over the frame (`GPU_TEST_*`).
    pub blend_status: u8,
    /// Which shader test failed first (`FAULT_TEST_*`, `0` = none).
    pub fault_test: u8,
    /// Where it failed (`FAULT_STAGE_*`).
    pub fault_stage: u8,
    pub _pad: u8,
    /// Bin / render faults: `CTnCS`, control-list offset reached, `PCS`, `ERRSTAT`, `DBGE`.
    /// Pixel faults: `x | y << 16`, value read, value expected.
    pub fault: [u32; 5],
}

pub const FAULT_TEST_FLAT: u8 = 1;
pub const FAULT_TEST_BLIT: u8 = 2;
pub const FAULT_TEST_BLEND: u8 = 3;
/// A frame composed for the desktop failed after the self-tests had passed.
pub const FAULT_TEST_COMPOSE: u8 = 4;
pub const FAULT_STAGE_BIN: u8 = 1;
pub const FAULT_STAGE_RENDER: u8 = 2;
pub const FAULT_STAGE_PIXELS: u8 = 3;

/// Short name of a `FAULT_TEST_*` value.
pub fn fault_test_name(test: u8) -> &'static str {
    match test {
        FAULT_TEST_FLAT => "flat",
        FAULT_TEST_BLIT => "blit",
        FAULT_TEST_BLEND => "blend",
        FAULT_TEST_COMPOSE => "compose",
        _ => "none",
    }
}

/// Short name of a `FAULT_STAGE_*` value.
pub fn fault_stage_name(stage: u8) -> &'static str {
    match stage {
        FAULT_STAGE_BIN => "bin",
        FAULT_STAGE_RENDER => "render",
        FAULT_STAGE_PIXELS => "pixels",
        _ => "-",
    }
}

/// Most surfaces one [`MSG_GPU_COMPOSE`] request draws.
pub const GPU_MAX_LAYERS: usize = 4;
/// [`GpuLayer::flags`]: premultiplied-alpha blending (otherwise the layer is opaque).
pub const GPU_LAYER_BLEND: u8 = 1;

/// One surface (tightly packed 32-bit pixels, `w` × `h`) drawn 1:1 at `(x, y)`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GpuLayer {
    pub shm_id: u32,
    pub x: i16,
    pub y: i16,
    pub w: u16,
    pub h: u16,
    /// `255` = fully visible (only used with [`GPU_LAYER_BLEND`]).
    pub opacity: u8,
    pub flags: u8,
    pub _pad: u16,
}

/// [`MSG_GPU_COMPOSE`] request: layers are drawn bottom to top over black.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GpuComposePacket {
    /// Frame size the caller expects (must match the display mode).
    pub width: u16,
    pub height: u16,
    /// Damage `[x, y, w, h]`; empty = all.
    pub dirty: [u16; 4],
    /// Percent, as `FbPacket::brightness`.
    pub brightness: u8,
    pub count: u8,
    /// Reply: `0` or a negative errno.
    pub status: i16,
    pub layers: [GpuLayer; GPU_MAX_LAYERS],
}

impl GpuInfoPacket {
    /// Total QPU (shader core) count.
    pub fn qpus(&self) -> u32 {
        u32::from(self.slices) * u32::from(self.qpus_per_slice)
    }
}

/// Short renderer name for logs and diagnostics.
pub fn renderer_name(renderer: u8) -> &'static str {
    match renderer {
        RENDERER_V3D => "V3D",
        _ => "CPU",
    }
}
