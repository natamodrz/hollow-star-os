//! Hardware 64×64 ARGB32 cursor plane for Intel HD Graphics (Sandy Bridge, Ivy Bridge, Haswell).
//!
//! Uses the cursor registers inside the `0x70000` display-plane MMIO page (`0x080`..`0x088` per
//! pipe) so moving the mouse requires zero framebuffer redraws or page flips.

use crate::flip::{PLANES, Registers};

/// Bytes between the registers of two display pipes (`0x70000`, `0x71000`, `0x72000`).
const PLANE: u32 = 0x1000;
/// Cursor Control register offset inside each pipe's page.
const CURCNTR: u32 = 0x080;
/// Cursor Base Address register offset (4 KiB-aligned GGTT offset; writing arms the update).
const CURBASE: u32 = 0x084;
/// Cursor Position register offset (`[15:0]` X with sign bit 15, `[31:16]` Y with sign bit 31).
const CURPOS: u32 = 0x088;

/// 64×64 32-bit ARGB cursor with alpha blending (Intel Gen6/Gen7 `MCURSOR_MODE_64_ARGB_AX`).
const MODE_64_ARGB: u32 = 0x27;
/// Cursor disabled.
const MODE_OFF: u32 = 0;

/// Width and height of the hardware cursor bitmap in pixels.
pub const CURSOR_SIZE: usize = 64;
/// Byte size of the 64×64 ARGB32 hardware cursor buffer (16 KiB).
pub const CURSOR_BYTES: usize = CURSOR_SIZE * CURSOR_SIZE * 4;

/// Controls the hardware cursor plane across all active display pipes.
pub struct CursorPlane<R> {
    registers: R,
    /// Bitmask of active display pipes (bit 0 = Pipe A, bit 1 = Pipe B, bit 2 = Pipe C).
    planes: u32,
    /// 4 KiB-aligned GGTT offset of the 16 KiB 64×64 ARGB32 cursor image.
    base: u32,
    visible: bool,
}

impl<R: Registers> CursorPlane<R> {
    pub fn new(registers: R, planes: u32, base: u32) -> Self {
        Self {
            registers,
            planes,
            base: base & !0xFFF,
            visible: false,
        }
    }

    fn pipes(&self) -> impl Iterator<Item = u32> + use<R> {
        let planes = self.planes;
        (0..PLANES)
            .filter(move |p| (planes >> p) & 1 != 0)
            .map(|p| p * PLANE)
    }

    /// Encodes a signed screen coordinate into the 16-bit Intel cursor position field
    /// (bit 15 = negative sign, bits 14..0 = magnitude).
    pub fn encode_coord(v: i32) -> u32 {
        if v < 0 {
            0x8000 | ((-v).min(0x7FFF) as u32)
        } else {
            (v.min(0x7FFF)) as u32
        }
    }

    /// Encodes `(x, y)` into the 32-bit `CURPOS` register value.
    pub fn encode_pos(x: i32, y: i32) -> u32 {
        Self::encode_coord(x) | (Self::encode_coord(y) << 16)
    }

    /// Shows or moves the hardware cursor to `(x, y)` and arms the update via `CURBASE`.
    pub fn move_to(&mut self, x: i32, y: i32, visible: bool) {
        let pos = Self::encode_pos(x, y);
        let cntr = if visible { MODE_64_ARGB } else { MODE_OFF };
        let base = self.base;
        for pipe in self.pipes() {
            if !visible {
                self.registers.write(pipe + CURCNTR, MODE_OFF);
                self.registers.write(pipe + CURBASE, base);
            } else {
                if !self.visible {
                    self.registers.write(pipe + CURCNTR, cntr);
                }
                self.registers.write(pipe + CURPOS, pos);
                self.registers.write(pipe + CURBASE, base);
            }
        }
        self.visible = visible;
    }

    /// Refreshes the cursor image (caller already wrote 64×64 ARGB32 pixels to `base`).
    pub fn commit_image(&mut self) {
        if !self.visible {
            return;
        }
        let base = self.base;
        for pipe in self.pipes() {
            self.registers.write(pipe + CURCNTR, MODE_64_ARGB);
            self.registers.write(pipe + CURBASE, base);
        }
    }

    /// Disables the hardware cursor on all pipes.
    pub fn hide(&mut self) {
        self.move_to(0, 0, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[derive(Default)]
    struct MockRegs(HashMap<u32, u32>);

    impl Registers for MockRegs {
        fn read(&self, register: u32) -> u32 {
            self.0.get(&register).copied().unwrap_or(0)
        }
        fn write(&mut self, register: u32, value: u32) {
            self.0.insert(register, value);
        }
    }

    #[test]
    fn encodes_signed_coordinates_and_updates_active_pipes() {
        assert_eq!(CursorPlane::<MockRegs>::encode_coord(0), 0);
        assert_eq!(CursorPlane::<MockRegs>::encode_coord(120), 120);
        assert_eq!(CursorPlane::<MockRegs>::encode_coord(-5), 0x8005);
        assert_eq!(
            CursorPlane::<MockRegs>::encode_pos(10, -3),
            10 | (0x8003 << 16)
        );

        let mut cur = CursorPlane::new(MockRegs::default(), 0b011, 0x0040_8000);
        cur.move_to(200, 100, true);
        assert_eq!(cur.registers.read(CURCNTR), MODE_64_ARGB);
        assert_eq!(cur.registers.read(CURPOS), 200 | (100 << 16));
        assert_eq!(cur.registers.read(CURBASE), 0x0040_8000);
        assert_eq!(cur.registers.read(PLANE + CURCNTR), MODE_64_ARGB);
        assert_eq!(cur.registers.read(PLANE + CURPOS), 200 | (100 << 16));
        assert_eq!(cur.registers.read(2 * PLANE + CURCNTR), 0);

        cur.hide();
        assert_eq!(cur.registers.read(CURCNTR), MODE_OFF);
        assert_eq!(cur.registers.read(PLANE + CURCNTR), MODE_OFF);
    }
}
