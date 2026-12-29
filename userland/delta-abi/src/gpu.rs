//! GPU service (`svc.gpu`) protocol: packets and status codes shared with Hollow Star OS+.
//!
//! Only the wire protocol is mirrored. The VideoCore IV register map, control-list and QPU
//! encoders of the Deck `gpu.rs` are private to `drv-v3d` and have no PC counterpart, so a PC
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

// ============================================================================
// Standard-edition external GPU driver protocol (`svc.gpu`, `0x910..=0x91F`).
// Deck-compatible `0x901`/`0x902`/`0x9FF` packets above remain untouched.
// ============================================================================

/// Queries static adapter identification and capability flags ([`GpuAdapterPacket`]).
pub const MSG_GPU_ADAPTER: u64 = 0x910;
/// Queries live GPU telemetry: utilisation, VRAM, temperature, clocks, fan ([`GpuTelemetryPacket`]).
pub const MSG_GPU_TELEMETRY: u64 = 0x911;
/// Lists supported display modes starting at [`GpuModeListPacket::start`].
pub const MSG_GPU_MODES: u64 = 0x912;
/// Sets the active display mode ([`GpuModePacket`]). System/compositor (`drv-fb`) only.
pub const MSG_GPU_SET_MODE: u64 = 0x913;
/// Presents a 32-bit `0x00RRGGBB` shared-memory frame ([`GpuPresentPacket`]). `drv-fb` only.
pub const MSG_GPU_PRESENT: u64 = 0x914;
/// Updates or moves the hardware cursor plane ([`GpuCursorPacket`]). `drv-fb` only.
pub const MSG_GPU_CURSOR: u64 = 0x915;
/// Adjusts power profile, fan target, VSync override, or clock offsets ([`GpuControlPacket`]).
/// Administrator / system (`process_user == 0`) only.
pub const MSG_GPU_CONTROL: u64 = 0x916;
/// Creates a per-client 3D/compute context on `svc.gpu` ([`GpuContextPacket`]).
/// When [`GPU_CTX_HOST3D`] is set, `shm_id` carries a `delta_abi::host_3d` command ring.
pub const MSG_GPU_CTX_CREATE: u64 = 0x917;
/// Destroys a previously created context ([`GpuContextPacket`]). Driver checks `sender_pid`.
pub const MSG_GPU_CTX_DESTROY: u64 = 0x918;
/// Submits a raw command buffer in `Shm` to `svc.gpu` ([`GpuSubmitPacket`]).
pub const MSG_GPU_SUBMIT: u64 = 0x919;
/// Polls or waits for a submitted fence to complete ([`GpuFencePacket`]).
pub const MSG_GPU_WAIT_FENCE: u64 = 0x91A;
/// Allocates, imports from `Shm`, or frees a GPU buffer object ([`GpuBoPacket`]).
pub const MSG_GPU_BO: u64 = 0x91B;

/// [`GpuAdapterPacket::caps`] bitmask: driver supports display mode setting (`MSG_GPU_SET_MODE`).
pub const GPU_CAP_MODES: u32 = 1 << 0;
/// Driver supports `MSG_GPU_PRESENT` (and VSync page flipping).
pub const GPU_CAP_VSYNC: u32 = 1 << 1;
/// Driver supports a hardware cursor plane (`MSG_GPU_CURSOR`).
pub const GPU_CAP_CURSOR: u32 = 1 << 2;
/// Driver reports live hardware telemetry (`MSG_GPU_TELEMETRY`).
pub const GPU_CAP_TELEMETRY: u32 = 1 << 3;
/// Driver supports power/fan/clock management (`MSG_GPU_CONTROL`).
pub const GPU_CAP_POWER: u32 = 1 << 4;
/// Driver provides 3D/compute acceleration.
pub const GPU_CAP_3D: u32 = 1 << 5;

/// [`GpuTelemetryPacket::flags`] bitmask: which sensor fields are valid.
pub const GPU_TELEM_VRAM: u32 = 1 << 0;
pub const GPU_TELEM_TEMP: u32 = 1 << 1;
pub const GPU_TELEM_CLOCKS: u32 = 1 << 2;
pub const GPU_TELEM_FAN: u32 = 1 << 3;
pub const GPU_TELEM_POWER: u32 = 1 << 4;

/// Sentinel for unknown temperature in [`GpuTelemetryPacket::temp_c`].
pub const GPU_TEMP_UNKNOWN: i16 = i16::MIN;
/// Sentinel for automatic / unknown fan duty in [`GpuTelemetryPacket::fan_percent`] and
/// [`GpuControlPacket::fan_percent`].
pub const GPU_FAN_AUTO: u8 = 255;

/// [`GpuTelemetryPacket::power_profile`] and [`GpuControlPacket::power_profile`] values.
pub const GPU_POWER_AUTO: u8 = 0;
pub const GPU_POWER_SAVE: u8 = 1;
pub const GPU_POWER_BALANCED: u8 = 2;
pub const GPU_POWER_PERF: u8 = 3;

/// [`GpuDisplayMode::flags`] bits.
pub const GPU_MODE_PREFERRED: u16 = 1 << 0;
pub const GPU_MODE_CURRENT: u16 = 1 << 1;

/// [`GpuModePacket::flags`] bits.
pub const GPU_MODE_VSYNC: u16 = 1 << 0;

/// [`GpuPresentPacket::flags`] bits.
pub const GPU_PRESENT_VSYNC: u32 = 1 << 0;
/// More dirty rectangles of the same frame follow; defer flip until cleared.
pub const GPU_PRESENT_MORE: u32 = 1 << 1;

/// [`GpuCursorPacket::op`] values.
pub const GPU_CURSOR_IMAGE: u8 = 1;
pub const GPU_CURSOR_MOVE: u8 = 2;

/// [`GpuControlPacket::mask`] bits indicating which fields to apply.
pub const GPU_CTRL_POWER_PROFILE: u32 = 1 << 0;
pub const GPU_CTRL_FAN: u32 = 1 << 1;
pub const GPU_CTRL_VSYNC: u32 = 1 << 2;
pub const GPU_CTRL_CLOCK_OFFSET: u32 = 1 << 3;

/// Maximum modes returned in a single [`GpuModeListPacket`].
pub const GPU_MODES_PER_PACKET: usize = 8;

/// Static identification and capabilities of an external `svc.gpu` driver ([`MSG_GPU_ADAPTER`]).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GpuAdapterPacket {
    pub vendor_id: u16,
    pub device_id: u16,
    /// Total dedicated VRAM in MiB (`0` if shared system RAM or unknown).
    pub vram_mib: u32,
    /// Capability bitmask (`GPU_CAP_*`).
    pub caps: u32,
    pub driver_len: u8,
    pub name_len: u8,
    pub _pad: [u8; 2],
    /// Short driver identifier (UTF-8, e.g. `"virtio-gpu"`, `"nouveau"`).
    pub driver: [u8; 16],
    /// Human-readable adapter name (UTF-8, e.g. `"NVIDIA GeForce GTX 1060"`).
    pub name: [u8; 48],
}

impl Default for GpuAdapterPacket {
    fn default() -> Self {
        Self {
            vendor_id: 0,
            device_id: 0,
            vram_mib: 0,
            caps: 0,
            driver_len: 0,
            name_len: 0,
            _pad: [0; 2],
            driver: [0; 16],
            name: [0; 48],
        }
    }
}

impl GpuAdapterPacket {
    pub fn driver_str(&self) -> &str {
        let len = usize::from(self.driver_len).min(self.driver.len());
        core::str::from_utf8(&self.driver[..len]).unwrap_or("")
    }

    pub fn name_str(&self) -> &str {
        let len = usize::from(self.name_len).min(self.name.len());
        core::str::from_utf8(&self.name[..len]).unwrap_or("")
    }

    pub fn set_driver(&mut self, text: &str) {
        self.driver = [0; 16];
        let bytes = text.as_bytes();
        let len = bytes.len().min(self.driver.len());
        self.driver[..len].copy_from_slice(&bytes[..len]);
        self.driver_len = len as u8;
    }

    pub fn set_name(&mut self, text: &str) {
        self.name = [0; 48];
        let bytes = text.as_bytes();
        let len = bytes.len().min(self.name.len());
        self.name[..len].copy_from_slice(&bytes[..len]);
        self.name_len = len as u8;
    }
}

/// Live GPU telemetry snapshot ([`MSG_GPU_TELEMETRY`]).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GpuTelemetryPacket {
    /// GPU engine utilisation in tenths of a percent (`0..=1000`).
    pub gpu_busy_permille: u16,
    /// Core temperature in degrees Celsius ([`GPU_TEMP_UNKNOWN`] when unavailable).
    pub temp_c: i16,
    /// Used VRAM in MiB.
    pub vram_used_mib: u32,
    /// Total VRAM in MiB.
    pub vram_total_mib: u32,
    /// Active core/engine clock in MHz (`0` = unknown).
    pub core_mhz: u16,
    /// Active memory clock in MHz (`0` = unknown).
    pub mem_mhz: u16,
    /// Fan speed in RPM (`0` = passive / unknown).
    pub fan_rpm: u16,
    /// Fan duty cycle `0..=100` ([`GPU_FAN_AUTO`] = automatic/unknown).
    pub fan_percent: u8,
    /// Active power profile (`GPU_POWER_*`).
    pub power_profile: u8,
    /// Board power draw in milliwatts (`0` = unknown).
    pub power_mw: u32,
    /// Valid-field bitmask (`GPU_TELEM_*`).
    pub flags: u32,
    /// `0` on success, or negative errno.
    pub status: i32,
}

impl Default for GpuTelemetryPacket {
    fn default() -> Self {
        Self {
            gpu_busy_permille: 0,
            temp_c: GPU_TEMP_UNKNOWN,
            vram_used_mib: 0,
            vram_total_mib: 0,
            core_mhz: 0,
            mem_mhz: 0,
            fan_rpm: 0,
            fan_percent: GPU_FAN_AUTO,
            power_profile: GPU_POWER_AUTO,
            power_mw: 0,
            flags: 0,
            status: 0,
        }
    }
}

/// One display mode entry inside [`GpuModeListPacket`].
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GpuDisplayMode {
    pub width: u16,
    pub height: u16,
    pub refresh_hz: u16,
    pub flags: u16,
}

/// Request/reply for [`MSG_GPU_MODES`].
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GpuModeListPacket {
    pub start: u16,
    pub total: u16,
    pub count: u8,
    pub _pad: [u8; 3],
    pub status: i32,
    pub modes: [GpuDisplayMode; GPU_MODES_PER_PACKET],
}

/// Request/reply for [`MSG_GPU_SET_MODE`].
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GpuModePacket {
    pub width: u32,
    pub height: u32,
    pub refresh_hz: u16,
    pub flags: u16,
    pub pitch: u32,
    pub status: i32,
}

/// Request/reply for [`MSG_GPU_PRESENT`].
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GpuPresentPacket {
    pub shm_id: u32,
    pub width: u16,
    pub height: u16,
    pub dirty: [u16; 4],
    pub flags: u32,
    pub shift: [i16; 2],
    pub status: i32,
}

/// Request/reply for [`MSG_GPU_CURSOR`].
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GpuCursorPacket {
    pub op: u8,
    pub visible: u8,
    pub hotspot_x: u8,
    pub hotspot_y: u8,
    pub shm_id: u32,
    pub x: i32,
    pub y: i32,
    pub status: i32,
}

/// Request/reply for [`MSG_GPU_CONTROL`] (administrator / system only).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GpuControlPacket {
    pub mask: u32,
    pub power_profile: u8,
    pub fan_percent: u8,
    pub vsync_override: u8,
    pub _pad: u8,
    pub core_offset_mhz: i16,
    pub mem_offset_mhz: i16,
    pub status: i32,
}

/// [`GpuContextPacket::flags`] bits.
/// Context uses a `delta_abi::host_3d` ring buffer in `shm_id` (GLES1/GLES2/OpenCL/virgl).
pub const GPU_CTX_HOST3D: u32 = 1 << 0;
/// Context submits raw vendor/Gallium 3D command buffers via [`MSG_GPU_SUBMIT`].
pub const GPU_CTX_RAW_3D: u32 = 1 << 1;
/// Context submits compute command buffers via [`MSG_GPU_SUBMIT`].
pub const GPU_CTX_COMPUTE: u32 = 1 << 2;

/// [`GpuSubmitPacket::flags`] bits.
/// Block until the GPU finishes this submission before replying.
pub const GPU_SUBMIT_SYNC: u32 = 1 << 0;
/// Route command buffer to the compute queue/ring.
pub const GPU_SUBMIT_COMPUTE: u32 = 1 << 1;

/// [`GpuBoPacket::op`] values.
pub const GPU_BO_ALLOC: u8 = 1;
pub const GPU_BO_IMPORT_SHM: u8 = 2;
pub const GPU_BO_FREE: u8 = 3;

/// [`GpuBoPacket::usage`] bitmask.
pub const GPU_BO_VERTEX: u8 = 1 << 0;
pub const GPU_BO_TEXTURE: u8 = 1 << 1;
pub const GPU_BO_RENDER_TARGET: u8 = 1 << 2;
pub const GPU_BO_COMPUTE: u8 = 1 << 3;

/// Request/reply for [`MSG_GPU_CTX_CREATE`] and [`MSG_GPU_CTX_DESTROY`].
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GpuContextPacket {
    /// Context handle assigned by the driver (`> 0`).
    pub ctx_id: u32,
    /// Shared memory ID for [`GPU_CTX_HOST3D`] ring (`0` if unused).
    pub shm_id: u32,
    /// Context flags (`GPU_CTX_*`).
    pub flags: u32,
    /// Reply: supported feature bits (`host_3d::FEATURES` or driver-defined).
    pub features: u32,
    /// `0` on success, or negative errno.
    pub status: i32,
}

/// Request/reply for [`MSG_GPU_SUBMIT`].
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GpuSubmitPacket {
    pub ctx_id: u32,
    /// Shared memory containing the command stream (authorised via `shm_allow_port`).
    pub cmd_shm_id: u32,
    pub cmd_offset: u32,
    pub cmd_bytes: u32,
    /// Optional render-target / output `Shm` ID (`0` if none).
    pub target_shm_id: u32,
    /// Submission flags (`GPU_SUBMIT_*`).
    pub flags: u32,
    /// Reply: fence token to pass to [`MSG_GPU_WAIT_FENCE`].
    pub fence_id: u32,
    /// `0` on success, or negative errno.
    pub status: i32,
}

/// Request/reply for [`MSG_GPU_WAIT_FENCE`].
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GpuFencePacket {
    pub ctx_id: u32,
    pub fence_id: u32,
    /// `0` = non-blocking poll (`-EAGAIN` if busy), `u32::MAX` = wait indefinitely.
    pub timeout_ms: u32,
    /// `0` = signaled, `-EAGAIN` = still busy / timed out, negative errno on fault.
    pub status: i32,
}

/// Request/reply for [`MSG_GPU_BO`].
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GpuBoPacket {
    /// Operation (`GPU_BO_*`).
    pub op: u8,
    /// Usage hints (`GPU_BO_VERTEX | ...`).
    pub usage: u8,
    pub _pad: u16,
    pub ctx_id: u32,
    /// Driver-assigned buffer object handle (`> 0`).
    pub handle: u32,
    /// Backing `Shm` ID (for `GPU_BO_IMPORT_SHM`, or CPU-mappable `Shm` returned by `ALLOC`).
    pub shm_id: u32,
    /// Size in bytes.
    pub size: u32,
    /// `0` on success, or negative errno.
    pub status: i32,
}
