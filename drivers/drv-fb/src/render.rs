//! Intel Gen7.5 (Haswell) 3D Render Command Streamer (`RCS0`) live driver inside `drv-fb`.
//!
//! Uses the upper 64 KiB of `BLITTER_EXTRA` (`+64..+128 KiB`) for the 16 KiB `RCS0` command ring,
//! 4 KiB `PIPE_CONTROL` fence page, and 44 KiB 3D state/batch heap, and bit 1 of Haswell
//! Multi-Threaded Forcewake (`0xA188` / `0x130044`) so it never conflicts with the BCS blitter
//! (which uses bit 0).

use core::hint::spin_loop;
use core::ptr::{copy_nonoverlapping, read_volatile, write_volatile};
use core::sync::atomic::{Ordering, fence};

use libdelta::delta_abi::{
    GPU3D_FLAG_ALPHA_BLEND, GPU3D_FLAG_VIEWPORT_NDC, Gpu3dHeader, ScreenInfo,
};
use libgma::gen75::{
    BatchBuilder, HeapLayout, RenderTarget, Vertex, encode_blend_state, encode_cc_state,
    encode_cc_viewport, encode_depth_stencil_state, encode_ps_solid_rgba,
    encode_render_surface_state, encode_sf_clip_viewport,
};
use libgma::rcs::{Rcs, Topology};
use libgma::{Area, RING};

use crate::engine::EXTRA;
use crate::gma::{Registers, wait};

/// Offset inside `EXTRA` (128 KiB) where the `RCS0` 3D region begins.
const RCS_OFFSET: usize = 64 << 10;
const RCS_FENCE_OFFSET: usize = RCS_OFFSET + RING as usize;
const RCS_HEAP_OFFSET: usize = RCS_FENCE_OFFSET + 4096;

/// Haswell Multi-Threaded Forcewake registers (same pages as `engine.rs`, independent bit 1).
const WAKE: usize = 0x188;
const AWAKE: usize = 0x44;
const US_3D: u32 = 1 << 1;

pub struct Render3d {
    rcs: Rcs<Registers>,
    wake: usize,
    awake: usize,
    fence_cpu: usize,
    heap_cpu: usize,
    heap_ggtt: u32,
}

impl Render3d {
    /// Initializes `RCS0` and runs a `PIPELINE_SELECT(3D)` + `PIPE_CONTROL` fence self-test.
    /// Returns `None` cleanly if `RCS0` is unavailable or fails to respond.
    pub fn open(screen: &ScreenInfo) -> Option<Self> {
        let info = screen.blitter;
        let [_, wake, awake] = info.engine;
        let rcs_regs = info.rcs;
        let extra_start = info.bytes.checked_sub(EXTRA)?;
        if rcs_regs == 0 || wake == 0 || awake == 0 {
            return None;
        }
        let ring_cpu = info.memory + extra_start + RCS_OFFSET;
        let ring_ggtt = info.place + (extra_start + RCS_OFFSET) as u32;
        let fence_cpu = info.memory + extra_start + RCS_FENCE_OFFSET;
        let fence_ggtt = info.place + (extra_start + RCS_FENCE_OFFSET) as u32;
        let heap_cpu = info.memory + extra_start + RCS_HEAP_OFFSET;
        let heap_ggtt = info.place + (extra_start + RCS_HEAP_OFFSET) as u32;

        // SAFETY: `fence_cpu` lies inside the kernel-mapped `info.memory` region.
        unsafe { write_volatile(fence_cpu as *mut u32, 0) };

        set_awake(wake, true);
        // SAFETY: the kernel mapped the Haswell Forcewake ack page.
        let answered =
            wait(|| unsafe { read_volatile((awake + AWAKE) as *const u32) } & US_3D != 0);
        let hardware = Registers {
            registers: rcs_regs,
            ring: ring_cpu,
        };
        let rcs = answered
            .then(|| Rcs::new(hardware, ring_ggtt, fence_ggtt))
            .flatten();
        let Some(rcs) = rcs else {
            set_awake(wake, false);
            return None;
        };
        let mut render = Self {
            rcs,
            wake,
            awake,
            fence_cpu,
            heap_cpu,
            heap_ggtt,
        };
        let seqno = render.rcs.select_3d_and_fence();
        let ok = render.wait_fence(seqno);
        set_awake(wake, false);
        if ok {
            Some(render)
        } else {
            render.stop();
            None
        }
    }

    /// Runs a live `PIPELINE_SELECT(3D)` + `PIPE_CONTROL` fence round-trip on `RCS0`.
    pub fn ping(&mut self) -> bool {
        set_awake(self.wake, true);
        // SAFETY: the kernel mapped the Haswell Forcewake ack page.
        let awake =
            wait(|| unsafe { read_volatile((self.awake + AWAKE) as *const u32) } & US_3D != 0);
        if !awake {
            set_awake(self.wake, false);
            return false;
        }
        let seqno = self.rcs.select_3d_and_fence();
        let ok = self.wait_fence(seqno);
        set_awake(self.wake, false);
        ok
    }

    /// Submits a Gen7.5 3D triangle batch to `RCS0`, rendering into linear `B8G8R8X8_UNORM`
    /// render target `rt` and waiting for the `PIPE_CONTROL` completion fence.
    #[allow(dead_code)]
    pub fn draw_batch(&mut self, rt: RenderTarget, header: &Gpu3dHeader, verts: &[u8]) -> bool {
        let count = (header.vertex_count as usize).min(HeapLayout::MAX_VERTICES);
        let vert_bytes = count * core::mem::size_of::<Vertex>();
        if count == 0 || verts.len() < vert_bytes {
            return false;
        }
        let topology = match header.topology {
            1 => Topology::PointList,
            2 => Topology::LineList,
            3 => Topology::LineStrip,
            5 => Topology::TriStrip,
            6 => Topology::TriFan,
            15 => Topology::RectList,
            _ => Topology::TriList,
        };

        // 1. Write Surface State + PS Binding Table (`+0x0000`).
        let surf = encode_render_surface_state(rt);
        self.write_u32s(HeapLayout::SURFACE_OFF, &surf);
        self.write_u32s(
            HeapLayout::SURFACE_OFF + HeapLayout::BINDING_TABLE_REL as usize,
            &[0u32],
        );

        // 2. Write Dynamic State (`+0x1000`): BLEND, CC, DS, VP_CC, VP_SF_CLIP.
        let alpha = header.flags & GPU3D_FLAG_ALPHA_BLEND != 0;
        let ndc = header.flags & GPU3D_FLAG_VIEWPORT_NDC != 0;
        self.write_u32s(
            HeapLayout::DYNAMIC_OFF + HeapLayout::BLEND_REL as usize,
            &encode_blend_state(alpha),
        );
        self.write_u32s(
            HeapLayout::DYNAMIC_OFF + HeapLayout::CC_REL as usize,
            &encode_cc_state(),
        );
        self.write_u32s(
            HeapLayout::DYNAMIC_OFF + HeapLayout::DS_REL as usize,
            &encode_depth_stencil_state(),
        );
        self.write_u32s(
            HeapLayout::DYNAMIC_OFF + HeapLayout::VP_CC_REL as usize,
            &encode_cc_viewport(),
        );
        self.write_u32s(
            HeapLayout::DYNAMIC_OFF + HeapLayout::VP_SF_CLIP_REL as usize,
            &encode_sf_clip_viewport(rt.width, rt.height),
        );

        // 3. Write Gen7.5 EU SIMD8 Pixel Shader (`+0x2000`, 64-byte aligned).
        let ps_kernel = encode_ps_solid_rgba(header.solid_rgba);
        self.write_u32s(HeapLayout::INSTRUCTION_OFF, &ps_kernel);

        // 4. Copy interleaved vertex buffer (`+0x3000`).
        // SAFETY: `vert_bytes <= HeapLayout::VERTEX_BYTES` inside the kernel-mapped 44 KiB heap.
        unsafe {
            copy_nonoverlapping(
                verts.as_ptr(),
                (self.heap_cpu + HeapLayout::VERTEX_OFF) as *mut u8,
                vert_bytes,
            );
        }

        // 5. Build primary 3D batch buffer (`+0x7000`).
        let batch_ptr = (self.heap_cpu + HeapLayout::BATCH_OFF) as *mut u32;
        // SAFETY: `HeapLayout::BATCH_DWORDS` (4096 dwords = 16 KiB) lies inside the 44 KiB heap.
        let batch_slice =
            unsafe { core::slice::from_raw_parts_mut(batch_ptr, HeapLayout::BATCH_DWORDS) };
        let mut b = BatchBuilder::new(batch_slice);
        b.pipeline_select_3d()
            .state_base_address(HeapLayout::state_bases(self.heap_ggtt))
            .urb_config_vs_only()
            .disable_unused_stages()
            .clip_sf_sbe(ndc, 1)
            .wm_ps(0, 32)
            .null_depth_stencil()
            .state_pointers(HeapLayout::state_pointers())
            .vertex_buffer_pos_color(
                self.heap_ggtt + HeapLayout::VERTEX_OFF as u32,
                vert_bytes as u32,
            )
            .drawing_rectangle(Area {
                x: 0,
                y: 0,
                w: rt.width,
                h: rt.height,
            })
            .primitive(topology, count as u32, 0);
        if b.finish().is_none() {
            return false;
        }
        fence(Ordering::SeqCst);

        // 6. Wake Haswell Forcewake bit 1, execute batch on RCS0, and wait for PIPE_CONTROL fence.
        set_awake(self.wake, true);
        // SAFETY: the kernel mapped the Haswell Forcewake ack page.
        let awake =
            wait(|| unsafe { read_volatile((self.awake + AWAKE) as *const u32) } & US_3D != 0);
        if !awake {
            set_awake(self.wake, false);
            return false;
        }
        let seqno = self
            .rcs
            .exec_batch(self.heap_ggtt + HeapLayout::BATCH_OFF as u32);
        let ok = self.wait_fence(seqno);
        set_awake(self.wake, false);
        ok
    }

    fn write_u32s(&self, offset: usize, words: &[u32]) {
        for (i, &w) in words.iter().enumerate() {
            // SAFETY: callers stay strictly within `HeapLayout::TOTAL_BYTES` (44 KiB).
            unsafe { write_volatile((self.heap_cpu + offset + i * 4) as *mut u32, w) };
        }
    }

    fn wait_fence(&self, expected: u32) -> bool {
        // SAFETY: `fence_cpu` is the kernel-mapped 4 KiB fence page written by `PIPE_CONTROL`.
        let done = || unsafe { read_volatile(self.fence_cpu as *const u32) } == expected;
        for _ in 0..20_000 {
            if done() {
                return true;
            }
            spin_loop();
        }
        wait(done)
    }

    pub fn stop(&mut self) {
        self.rcs.stop();
        set_awake(self.wake, false);
    }
}

fn set_awake(page: usize, on: bool) {
    // SAFETY: the kernel mapped the Haswell Forcewake request page.
    unsafe {
        write_volatile(
            (page + WAKE) as *mut u32,
            (US_3D << 16) | if on { US_3D } else { 0 },
        )
    };
}
