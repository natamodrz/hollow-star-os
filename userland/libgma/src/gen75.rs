//! Intel Gen7.5 (Haswell) 3D Pipeline State & Batch Buffer Builder.
//!
//! Encodes the fixed-function and programmable 3D pipeline state packets and state descriptors
//! (`RENDER_SURFACE_STATE`, `BLEND_STATE`, `COLOR_CALC_STATE`, `DEPTH_STENCIL_STATE`, viewports,
//! `3DSTATE_URB_*`, `3DSTATE_CLIP/SF/SBE/WM/PS`, `3DSTATE_VERTEX_BUFFERS/ELEMENTS`, `3DPRIMITIVE`)
//! according to the Intel Open Source HD Graphics PRM (Haswell Vol. 2a, 2b, 7).
//!
//! Pure `#![no_std]` `#![forbid(unsafe_code)]`; produces dword streams for [`crate::rcs::Rcs`].

use crate::Area;
use crate::rcs::{MI_BATCH_BUFFER_END, StateBases, Topology};

// 3D Pipeline Command Headers (Haswell PRM Vol. 2a / 2b):
// Format: [31:29] = 3 (3D), [28:27] = 3 (3DSTATE_PIPELINED) or 2 (3DSTATE_NONPIPELINED),
// [26:24] = opcode, [23:16] = subopcode, [7:0] = DWord length - 2.
const PIPELINE_SELECT_3D: u32 = 0x6904_0000;
const STATE_BASE_ADDRESS: u32 = 0x6101_0008;
const STATE_VF_STATISTICS: u32 = 0x680B_0000;

const STATE_URB_VS: u32 = 0x7830_0000;
const STATE_URB_HS: u32 = 0x7831_0000;
const STATE_URB_DS: u32 = 0x7832_0000;
const STATE_URB_GS: u32 = 0x7833_0000;

const STATE_PUSH_CONST_VS: u32 = 0x7912_0000;
const STATE_PUSH_CONST_HS: u32 = 0x7913_0000;
const STATE_PUSH_CONST_DS: u32 = 0x7914_0000;
const STATE_PUSH_CONST_GS: u32 = 0x7915_0000;
const STATE_PUSH_CONST_PS: u32 = 0x7916_0000;

const STATE_VS: u32 = 0x7810_0004;
const STATE_HS: u32 = 0x781B_0005;
const STATE_TE: u32 = 0x781C_0002;
const STATE_DS: u32 = 0x781D_0004;
const STATE_GS: u32 = 0x7811_0005;
const STATE_STREAMOUT: u32 = 0x781E_0001;

const STATE_CLIP: u32 = 0x7812_0002;
const STATE_SF: u32 = 0x7813_0005;
const STATE_SBE: u32 = 0x781F_000C;
const STATE_WM: u32 = 0x7814_0001;
const STATE_PS: u32 = 0x7820_0006;
const STATE_MULTISAMPLE: u32 = 0x790D_0002;
const STATE_SAMPLE_MASK: u32 = 0x7918_0000;

const STATE_DEPTH_BUFFER: u32 = 0x7805_0005;
const STATE_STENCIL_BUFFER: u32 = 0x7806_0001;
const STATE_HIER_DEPTH_BUFFER: u32 = 0x7807_0001;
const STATE_CLEAR_PARAMS: u32 = 0x7804_0001;
const STATE_DRAWING_RECTANGLE: u32 = 0x7900_0002;

const STATE_BINDING_TABLE_PS: u32 = 0x782A_0000;
const STATE_BLEND_POINTERS: u32 = 0x7824_0000;
const STATE_CC_POINTERS: u32 = 0x780E_0000;
const STATE_DS_POINTERS: u32 = 0x7825_0000;
const STATE_VP_CC: u32 = 0x7823_0000;
const STATE_VP_SF_CLIP: u32 = 0x7821_0000;

const STATE_VERTEX_BUFFERS_1: u32 = 0x7808_0003;
const STATE_VERTEX_ELEMENTS_2: u32 = 0x7809_0003;
const PRIMITIVE_3D: u32 = 0x7B00_0005;

/// Surface format `B8G8R8X8_UNORM` (32-bit `0x00RRGGBB`, matching `drv-fb` framebuffer).
pub const FORMAT_B8G8R8X8_UNORM: u32 = 0x0C0;
/// Surface format `R32G32B32A32_FLOAT` (four 32-bit floats per vertex attribute).
pub const FORMAT_R32G32B32A32_FLOAT: u32 = 0x000;
/// `SURFTYPE_2D` (1) for `RENDER_SURFACE_STATE`.
const SURFTYPE_2D: u32 = 1 << 29;
/// `SURFTYPE_NULL` (7) for disabled depth buffer.
const SURFTYPE_NULL: u32 = 7 << 29;

/// Linear 32-bit render target descriptor (`B8G8R8X8_UNORM`).
#[derive(Debug, Clone, Copy)]
pub struct RenderTarget {
    pub ggtt_addr: u32,
    pub width: u32,
    pub height: u32,
    pub pitch: u32,
}

/// Dynamic state offsets (relative to `StateBases::dynamic` or `StateBases::surface`).
#[derive(Debug, Clone, Copy, Default)]
pub struct StatePointers {
    /// Offset of the PS binding table relative to `StateBases::surface` (32-byte aligned).
    pub binding_table_ps: u32,
    /// Offset of `BLEND_STATE` relative to `StateBases::dynamic` (64-byte aligned).
    pub blend_state: u32,
    /// Offset of `COLOR_CALC_STATE` relative to `StateBases::dynamic` (64-byte aligned).
    pub cc_state: u32,
    /// Offset of `DEPTH_STENCIL_STATE` relative to `StateBases::dynamic` (64-byte aligned).
    pub depth_stencil_state: u32,
    /// Offset of `CC_VIEWPORT` relative to `StateBases::dynamic` (32-byte aligned).
    pub viewport_cc: u32,
    /// Offset of `SF_CLIP_VIEWPORT` relative to `StateBases::dynamic` (64-byte aligned).
    pub viewport_sf_clip: u32,
}

/// Interleaved 32-byte vertex: `pos = [x, y, z, w]` + `color = [r, g, b, a]`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct Vertex {
    pub pos: [f32; 4],
    pub color: [f32; 4],
}

/// 44 KiB Gen7.5 3D state, shader, vertex, and batch heap layout inside `BLITTER_EXTRA`.
///
/// Relative to the start of the 44 KiB heap (`+84 KiB` inside the 128 KiB `BLITTER_EXTRA` tail):
/// - `+0x0000` (4 KiB): Surface State (`RENDER_SURFACE_STATE` at `+0x00`, PS Binding Table at `+0x40`)
/// - `+0x1000` (4 KiB): Dynamic State (`BLEND` `+0x00`, `CC` `+0x40`, `DS` `+0x80`, `VP_CC` `+0xC0`, `VP_SF_CLIP` `+0x100`)
/// - `+0x2000` (4 KiB): EU Instruction Heap (64-byte aligned Gen7.5 SIMD8 Pixel Shader at `+0x00`)
/// - `+0x3000` (16 KiB): Vertex Buffer (up to `MAX_VERTICES = 512` interleaved 32-byte vertices)
/// - `+0x7000` (16 KiB): Primary 3D Batch Buffer (`BatchBuilder` -> `MI_BATCH_BUFFER_END`)
pub struct HeapLayout;

impl HeapLayout {
    pub const TOTAL_BYTES: usize = 44 << 10;
    pub const SURFACE_OFF: usize = 0x0000;
    pub const BINDING_TABLE_REL: u32 = 0x0040;
    pub const DYNAMIC_OFF: usize = 0x1000;
    pub const BLEND_REL: u32 = 0x0000;
    pub const CC_REL: u32 = 0x0040;
    pub const DS_REL: u32 = 0x0080;
    pub const VP_CC_REL: u32 = 0x00C0;
    pub const VP_SF_CLIP_REL: u32 = 0x0100;
    pub const INSTRUCTION_OFF: usize = 0x2000;
    pub const VERTEX_OFF: usize = 0x3000;
    pub const VERTEX_BYTES: usize = 16 << 10;
    pub const MAX_VERTICES: usize = Self::VERTEX_BYTES / core::mem::size_of::<Vertex>();
    pub const BATCH_OFF: usize = 0x7000;
    pub const BATCH_DWORDS: usize = (16 << 10) / 4;

    pub const fn state_bases(heap_ggtt: u32) -> StateBases {
        StateBases {
            general: heap_ggtt,
            surface: heap_ggtt + Self::SURFACE_OFF as u32,
            dynamic: heap_ggtt + Self::DYNAMIC_OFF as u32,
            indirect: heap_ggtt,
            instruction: heap_ggtt + Self::INSTRUCTION_OFF as u32,
        }
    }

    pub const fn state_pointers() -> StatePointers {
        StatePointers {
            binding_table_ps: Self::BINDING_TABLE_REL,
            blend_state: Self::BLEND_REL,
            cc_state: Self::CC_REL,
            depth_stencil_state: Self::DS_REL,
            viewport_cc: Self::VP_CC_REL,
            viewport_sf_clip: Self::VP_SF_CLIP_REL,
        }
    }
}

/// Encodes a 6-instruction (96-byte, 24-dword) Intel Gen7.5 (Haswell) EU SIMD8 Pixel Shader
/// kernel that writes constant RGBA `[r, g, b, a]` to Render Target 0 (`B8G8R8X8_UNORM`) and
/// terminates with `EOT` (Haswell PRM Vol. 7 "Render Target Write" + Vol. 2a ISA).
pub fn encode_ps_solid_rgba(rgba: [f32; 4]) -> [u32; 24] {
    // Instruction 0: mov(8) g112<1>UD g0<8,8,1>UD { align1, nomask }
    let mov_hdr = [
        0x0060_0201,
        (112 << 16) | (1 << 10) | (1 << 5) | 1,
        (3 << 20) | (3 << 17) | (1 << 15),
        0,
    ];
    // Helper: mov(8) g{reg}<1>F imm_f32 { align1 }
    let mov_imm_f32 = |reg: u32, val: f32| -> [u32; 4] {
        [
            0x0060_0001,
            (reg << 16) | (1 << 10) | (7 << 7) | (3 << 5) | (7 << 2) | 1,
            0,
            val.to_bits(),
        ]
    };
    let mov_r = mov_imm_f32(113, rgba[0]);
    let mov_g = mov_imm_f32(114, rgba[1]);
    let mov_b = mov_imm_f32(115, rgba[2]);
    let mov_a = mov_imm_f32(116, rgba[3]);
    // Instruction 5: sendc(8) null g112<8,8,1>UD RenderCache(0x5) RTWrite SIMD8 EOT
    let sendc_eot = [
        (0x5 << 24) | (3 << 21) | 0x32,
        (1 << 10) | (1 << 5),
        (3 << 20) | (3 << 17) | (1 << 15) | (112 << 4),
        (1 << 31) | (5 << 25) | (1 << 19) | (0xC << 14) | (1 << 12) | 0x0C,
    ];
    let mut out = [0u32; 24];
    out[0..4].copy_from_slice(&mov_hdr);
    out[4..8].copy_from_slice(&mov_r);
    out[8..12].copy_from_slice(&mov_g);
    out[12..16].copy_from_slice(&mov_b);
    out[16..20].copy_from_slice(&mov_a);
    out[20..24].copy_from_slice(&sendc_eot);
    out
}

/// Encodes a Gen7.5 `RENDER_SURFACE_STATE` (8 dwords, 32-byte aligned) for a linear 32-bit RT.
pub fn encode_render_surface_state(rt: RenderTarget) -> [u32; 8] {
    let w = rt.width.saturating_sub(1) & 0x3FFF;
    let h = rt.height.saturating_sub(1) & 0x3FFF;
    let pitch = rt.pitch.saturating_sub(1) & 0x3_FFFF;
    // DW0: SurfaceType=2D, Format=B8G8R8X8_UNORM (bits 26:18), linear tiling (bits 13:12 = 0).
    let dw0 = SURFTYPE_2D | (FORMAT_B8G8R8X8_UNORM << 18);
    // DW1: Surface Base Address (GGTT).
    let dw1 = rt.ggtt_addr;
    // DW2: Height-1 [29:16] | Width-1 [13:0].
    let dw2 = (h << 16) | w;
    // DW3: Surface Pitch - 1 [17:0].
    let dw3 = pitch;
    // DW7: Shader Channel Select (RGBA = 4, 5, 6, 7 for Haswell).
    let dw7 = (4 << 25) | (5 << 22) | (6 << 19) | (7 << 16);
    [dw0, dw1, dw2, dw3, 0, 0, 0, dw7]
}

/// Encodes a Gen7.5 `BLEND_STATE` (2 dwords): RGBA write enabled, blending disabled (`alpha_blend=false`)
/// or standard `SRC_ALPHA / ONE_MINUS_SRC_ALPHA` (`alpha_blend=true`).
pub fn encode_blend_state(alpha_blend: bool) -> [u32; 2] {
    if !alpha_blend {
        [0, 0]
    } else {
        // DW0: ColorBufferBlendEnable (bit 31), SrcBlendFactor = SRC_ALPHA (2, bits 25:21),
        // DstBlendFactor = INV_SRC_ALPHA (3, bits 20:16), BlendFunc = ADD (0).
        let dw0 = (1 << 31) | (2 << 21) | (3 << 16);
        [dw0, 0]
    }
}

/// Encodes a Gen7.5 `COLOR_CALC_STATE` (6 dwords) with neutral constant color.
pub fn encode_cc_state() -> [u32; 6] {
    [
        0,
        0,
        1.0f32.to_bits(),
        1.0f32.to_bits(),
        1.0f32.to_bits(),
        1.0f32.to_bits(),
    ]
}

/// Encodes a Gen7.5 `DEPTH_STENCIL_STATE` (3 dwords) with depth & stencil test disabled.
pub fn encode_depth_stencil_state() -> [u32; 3] {
    [0, 0, 0]
}

/// Encodes a Gen7.5 `CC_VIEWPORT` (2 dwords): `min_depth = 0.0`, `max_depth = 1.0`.
pub fn encode_cc_viewport() -> [u32; 2] {
    [0.0f32.to_bits(), 1.0f32.to_bits()]
}

/// Encodes a Gen7.5 `SF_CLIP_VIEWPORT` (16 dwords) mapping NDC `[-1, 1]` to `[0..w, 0..h]`.
pub fn encode_sf_clip_viewport(width: u32, height: u32) -> [u32; 16] {
    let half_w = (width as f32) * 0.5;
    let half_h = (height as f32) * 0.5;
    [
        half_w.to_bits(),    // m00: X scale
        (-half_h).to_bits(), // m11: Y scale (flip NDC +Y up to screen +Y down)
        0.5f32.to_bits(),    // m22: Z scale
        half_w.to_bits(),    // m30: X translate
        half_h.to_bits(),    // m31: Y translate
        0.5f32.to_bits(),    // m32: Z translate
        0,
        0,
        (-1.0f32).to_bits(), // Guardband X min
        1.0f32.to_bits(),    // Guardband X max
        (-1.0f32).to_bits(), // Guardband Y min
        1.0f32.to_bits(),    // Guardband Y max
        0,
        0,
        0,
        0,
    ]
}

/// Safe, bounds-checked Gen7.5 3D batch buffer builder (`MI_BATCH_BUFFER_END`-terminated).
pub struct BatchBuilder<'a> {
    buf: &'a mut [u32],
    len: usize,
    overflow: bool,
}

impl<'a> BatchBuilder<'a> {
    pub fn new(buf: &'a mut [u32]) -> Self {
        Self {
            buf,
            len: 0,
            overflow: false,
        }
    }

    pub fn push(&mut self, words: &[u32]) -> &mut Self {
        if self.len + words.len() <= self.buf.len() {
            self.buf[self.len..self.len + words.len()].copy_from_slice(words);
            self.len += words.len();
        } else {
            self.overflow = true;
        }
        self
    }

    pub fn pipeline_select_3d(&mut self) -> &mut Self {
        self.push(&[PIPELINE_SELECT_3D])
    }

    pub fn state_base_address(&mut self, bases: StateBases) -> &mut Self {
        let m = |addr: u32| (addr & !0xFFF) | 1;
        self.push(&[
            STATE_BASE_ADDRESS,
            m(bases.general),
            m(bases.surface),
            m(bases.dynamic),
            m(bases.indirect),
            m(bases.instruction),
            1,
            1,
            1,
            1,
        ])
    }

    /// Configures a valid Haswell GT2 URB partition (VS-only: 64 entries of 64 bytes starting at 2).
    pub fn urb_config_vs_only(&mut self) -> &mut Self {
        // Push constant allocations = 0 KiB for all stages.
        self.push(&[STATE_PUSH_CONST_VS, 0]);
        self.push(&[STATE_PUSH_CONST_HS, 0]);
        self.push(&[STATE_PUSH_CONST_DS, 0]);
        self.push(&[STATE_PUSH_CONST_GS, 0]);
        self.push(&[STATE_PUSH_CONST_PS, 0]);
        // URB allocation: VS gets 64 entries, 1 x 512-bit row per entry (alloc_size = 0), start offset = 2.
        self.push(&[STATE_URB_VS, (2 << 25) | 64]);
        self.push(&[STATE_URB_HS, 2 << 25]);
        self.push(&[STATE_URB_DS, 2 << 25]);
        self.push(&[STATE_URB_GS, 2 << 25])
    }

    /// Disables unused geometry stages (VS passthrough, HS/TE/DS/GS/StreamOut disabled).
    pub fn disable_unused_stages(&mut self) -> &mut Self {
        self.push(&[STATE_VF_STATISTICS]);
        self.push(&[STATE_VS, 0, 0, 0, 0, 0]);
        self.push(&[STATE_HS, 0, 0, 0, 0, 0, 0]);
        self.push(&[STATE_TE, 0, 0, 0]);
        self.push(&[STATE_DS, 0, 0, 0, 0, 0]);
        self.push(&[STATE_GS, 0, 0, 0, 0, 0, 0]);
        self.push(&[STATE_STREAMOUT, 0, 0])
    }

    /// Configures `3DSTATE_CLIP`, `3DSTATE_SF`, and `3DSTATE_SBE` for `num_attrs` interpolated
    /// attributes (e.g. `1` for vertex color).
    pub fn clip_sf_sbe(&mut self, viewport_transform: bool, num_attrs: u32) -> &mut Self {
        let clip_dw1 = (1 << 31) | (1 << 27); // ClipEnable, GuardbandClipTestEnable
        let clip_dw2 = (1 << 26) | (1 << 24); // XYClipTestEnable, ZClipTestEnable
        self.push(&[STATE_CLIP, clip_dw1, clip_dw2, 0]);

        let sf_dw1 = if viewport_transform { 1 << 1 } else { 0 }; // ViewportTransformEnable
        let sf_dw2 = 1 << 29; // CullMode = NONE (bits 30:29 = 01)
        self.push(&[STATE_SF, sf_dw1, sf_dw2, 0, 0, 0, 0]);

        // SBE: NumberOfSFOutputAttributes [27:22], VertexURBEntryReadLength [15:11], ReadOffset [9:4].
        let attrs = num_attrs.min(16);
        let sbe_dw1 = (attrs << 22) | (1 << 11) | (1 << 4);
        self.push(&[STATE_SBE, sbe_dw1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])
    }

    /// Configures `3DSTATE_WM`, `3DSTATE_PS`, `3DSTATE_MULTISAMPLE`, and `3DSTATE_SAMPLE_MASK`.
    pub fn wm_ps(&mut self, ps_kernel_offset: u32, max_threads: u32) -> &mut Self {
        // WM DW1: ThreadDispatchEnable (bit 29), BarycentricInterpolationMode = PerspectivePixel (bit 11).
        let wm_dw1 = (1 << 29) | (1 << 11);
        self.push(&[STATE_WM, wm_dw1, 0]);

        // PS DW1: Kernel Start Pointer 0 (64-byte aligned offset from Instruction Base).
        // PS DW4: MaxNumberOfThreads [31:23], 8-pixel dispatch enable (bit 0).
        let threads = max_threads.saturating_sub(1).min(63);
        let ps_dw4 = (threads << 23) | 1;
        // PS DW5: Dispatch GRF Start Register 0 = 2 (bits 22:16).
        let ps_dw5 = 2 << 16;
        self.push(&[
            STATE_PS,
            ps_kernel_offset & !0x3F,
            0,
            0,
            ps_dw4,
            ps_dw5,
            0,
            0,
        ]);

        // 1x MSAA, sample mask = 1.
        self.push(&[STATE_MULTISAMPLE, 0, 0, 0]);
        self.push(&[STATE_SAMPLE_MASK, 1])
    }

    /// Disables depth/stencil buffers (`SURFTYPE_NULL`).
    pub fn null_depth_stencil(&mut self) -> &mut Self {
        self.push(&[STATE_DEPTH_BUFFER, SURFTYPE_NULL, 0, 0, 0, 0, 0]);
        self.push(&[STATE_STENCIL_BUFFER, 0, 0]);
        self.push(&[STATE_HIER_DEPTH_BUFFER, 0, 0]);
        self.push(&[STATE_CLEAR_PARAMS, 0, 0])
    }

    /// Binds dynamic/surface state pointers for PS, blend, CC, depth-stencil, and viewports.
    pub fn state_pointers(&mut self, ptrs: StatePointers) -> &mut Self {
        self.push(&[STATE_BINDING_TABLE_PS, ptrs.binding_table_ps & !0x1F]);
        self.push(&[STATE_BLEND_POINTERS, (ptrs.blend_state & !0x3F) | 1]);
        self.push(&[STATE_CC_POINTERS, (ptrs.cc_state & !0x3F) | 1]);
        self.push(&[STATE_DS_POINTERS, (ptrs.depth_stencil_state & !0x3F) | 1]);
        self.push(&[STATE_VP_CC, ptrs.viewport_cc & !0x1F]);
        self.push(&[STATE_VP_SF_CLIP, ptrs.viewport_sf_clip & !0x3F])
    }

    /// Binds vertex buffer 0 (`Vertex` = 32-byte stride) and 2 vertex elements (`pos` + `color`).
    pub fn vertex_buffer_pos_color(&mut self, vb_ggtt: u32, vb_bytes: u32) -> &mut Self {
        let stride = core::mem::size_of::<Vertex>() as u32;
        let end_addr = vb_ggtt.saturating_add(vb_bytes.saturating_sub(1));
        // DW1: BufferIndex=0 [31:26], AccessType=VERTEXDATA (0), Pitch=stride [11:0].
        self.push(&[STATE_VERTEX_BUFFERS_1, stride, vb_ggtt, end_addr, 0]);

        // Element 0: Position (offset 0, R32G32B32A32_FLOAT), Valid=1 (bit 26).
        let ve0_dw0 = (1 << 26) | (FORMAT_R32G32B32A32_FLOAT << 16);
        let ve0_dw1 = (1 << 28) | (1 << 24) | (1 << 20) | (1 << 16); // STORE_SRC x 4
        // Element 1: Color (offset 16, R32G32B32A32_FLOAT), Valid=1 (bit 26).
        let ve1_dw0 = (1 << 26) | (FORMAT_R32G32B32A32_FLOAT << 16) | 16;
        let ve1_dw1 = ve0_dw1;
        self.push(&[STATE_VERTEX_ELEMENTS_2, ve0_dw0, ve0_dw1, ve1_dw0, ve1_dw1])
    }

    pub fn drawing_rectangle(&mut self, area: Area) -> &mut Self {
        let min_xy = (area.y << 16) | (area.x & 0xFFFF);
        let max_x = area.x + area.w.saturating_sub(1);
        let max_y = area.y + area.h.saturating_sub(1);
        let max_xy = (max_y << 16) | (max_x & 0xFFFF);
        self.push(&[STATE_DRAWING_RECTANGLE, 0, min_xy, max_xy])
    }

    pub fn primitive(
        &mut self,
        topology: Topology,
        vertex_count: u32,
        start_vertex: u32,
    ) -> &mut Self {
        self.push(&[
            PRIMITIVE_3D,
            topology as u32,
            vertex_count,
            start_vertex,
            1,
            0,
            0,
        ])
    }

    /// Terminates the batch with `MI_BATCH_BUFFER_END` and 8-byte alignment padding.
    /// Returns `Some(dwords_written)` on success or `None` if the buffer overflowed.
    pub fn finish(mut self) -> Option<usize> {
        self.push(&[MI_BATCH_BUFFER_END]);
        if !self.len.is_multiple_of(2) {
            self.push(&[0]);
        }
        (!self.overflow).then_some(self.len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_surface_state_encodes_dimensions_and_format() {
        let st = encode_render_surface_state(RenderTarget {
            ggtt_addr: 0x0100_0000,
            width: 1366,
            height: 768,
            pitch: 1366 * 4,
        });
        assert_eq!(st[0], SURFTYPE_2D | (FORMAT_B8G8R8X8_UNORM << 18));
        assert_eq!(st[1], 0x0100_0000);
        assert_eq!(st[2], (767 << 16) | 1365);
        assert_eq!(st[3], 1366 * 4 - 1);
    }

    #[test]
    fn full_gen75_3d_batch_builds_and_terminates_cleanly() {
        let mut storage = [0u32; 256];
        let mut b = BatchBuilder::new(&mut storage);
        b.pipeline_select_3d()
            .state_base_address(StateBases {
                general: 0x20_0000,
                surface: 0x21_0000,
                dynamic: 0x22_0000,
                indirect: 0x23_0000,
                instruction: 0x24_0000,
            })
            .urb_config_vs_only()
            .disable_unused_stages()
            .clip_sf_sbe(true, 1)
            .wm_ps(0x100, 32)
            .null_depth_stencil()
            .state_pointers(StatePointers {
                binding_table_ps: 0x40,
                blend_state: 0x80,
                cc_state: 0xC0,
                depth_stencil_state: 0x100,
                viewport_cc: 0x140,
                viewport_sf_clip: 0x180,
            })
            .vertex_buffer_pos_color(0x25_0000, 96)
            .drawing_rectangle(Area {
                x: 0,
                y: 0,
                w: 1366,
                h: 768,
            })
            .primitive(Topology::TriList, 3, 0);
        let dwords = b.finish().expect("batch fits");
        assert!(dwords > 80);
        assert_eq!(dwords % 2, 0);
        assert_eq!(storage[0], PIPELINE_SELECT_3D);
        // MI_BATCH_BUFFER_END is at dwords - 1 or dwords - 2 (due to even padding).
        assert!(
            storage[dwords - 1] == MI_BATCH_BUFFER_END
                || storage[dwords - 2] == MI_BATCH_BUFFER_END
        );
    }

    #[test]
    fn eu_ps_solid_rgba_sets_eot_render_cache_and_color_bits() {
        let kernel = encode_ps_solid_rgba([1.0, 0.5, 0.25, 1.0]);
        assert_eq!(kernel[7], 1.0f32.to_bits());
        assert_eq!(kernel[11], 0.5f32.to_bits());
        assert_eq!(kernel[15], 0.25f32.to_bits());
        assert_eq!(kernel[19], 1.0f32.to_bits());
        // Last instruction is SENDC (0x32) to SFID 0x5 (Render Cache) with EOT (bit 31).
        assert_eq!(kernel[20] & 0x7F, 0x32);
        assert_eq!((kernel[20] >> 24) & 0xF, 0x5);
        assert_ne!(kernel[23] & (1 << 31), 0);
        assert_eq!(HeapLayout::MAX_VERTICES, 512);
    }
}
