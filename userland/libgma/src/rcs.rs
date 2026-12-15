//! Intel Gen7.5 (Haswell) 3D Render Command Streamer (`RCS`, MMIO `0x02000`) foundation.
//!
//! Encodes ring-buffer commands, `PIPE_CONTROL` synchronization fences, `PIPELINE_SELECT(3D)`,
//! `STATE_BASE_ADDRESS`, `3DSTATE_DRAWING_RECTANGLE`, and `3DPRIMITIVE` packets according to the
//! Intel Open Source HD Graphics Programmer's Reference Manual (Haswell Vol. 2a/2b/7).
//!
//! Pure `#![no_std]` `#![forbid(unsafe_code)]`; hardware MMIO access goes through [`Hardware`].

use crate::{Area, Hardware, RING};

/// MMIO base offset of the Render Command Streamer (`RCS0`) inside BAR0.
pub const RCS_MMIO_OFFSET: u32 = 0x02000;

// Ring buffer control registers (same layout as BCS, relative to `RCS_MMIO_OFFSET`).
const TAIL: u32 = 0x30;
const HEAD: u32 = 0x34;
const START: u32 = 0x38;
const CONTROL: u32 = 0x3C;
const STATUS_MASK: u32 = 0x98;
const MODE: u32 = 0x9C;
const INTERRUPT_MASK: u32 = 0xA8;

const HEAD_PLACE: u32 = 0x1F_FFFC;
const VALID: u32 = 1;
/// Masked write enabling ring execution (`MI_MODE`: Stop Ring = 0).
const GO_ON: u32 = 1 << 8 << 16;

// MI (Memory Interface) commands.
const MI_NOOP: u32 = 0x0000_0000;
/// `MI_BATCH_BUFFER_END` terminator word for secondary batch buffers.
pub const MI_BATCH_BUFFER_END: u32 = 0x0A00_0000;
const MI_BATCH_BUFFER_START_GGTT: u32 = (0x31 << 23) | (1 << 8);

// 3D Pipeline commands (Intel Gen7.5 Haswell).
/// `PIPELINE_SELECT`: opcode `3DSTATE_PIPELINED` (3) | subop `0x01` | `0x04`, pipeline = 3D (0).
const PIPELINE_SELECT_3D: u32 = 0x6904_0000;
/// `STATE_BASE_ADDRESS` (10 dwords total: header + 9 payload dwords).
const STATE_BASE_ADDRESS: u32 = 0x6101_0008;
/// `3DSTATE_DRAWING_RECTANGLE` (4 dwords total: header + 3 payload dwords).
const STATE_DRAWING_RECTANGLE: u32 = 0x7900_0002;
/// `PIPE_CONTROL` (5 dwords total on Haswell: header + 4 payload dwords).
const PIPE_CONTROL: u32 = 0x7A00_0003;
/// `PIPE_CONTROL` flags: Render Target Cache Flush | Depth Cache Flush | CS Stall |
/// Post-Sync Operation = Write Immediate Data (bits 15:14 = 01) | Global GTT (bit 2).
const PC_FLUSH_AND_WRITE_IMM: u32 = (1 << 12) | (1 << 0) | (1 << 20) | (1 << 14) | (1 << 2);
/// `3DPRIMITIVE` (7 dwords total: header + 6 payload dwords).
const PRIMITIVE_3D: u32 = 0x7B00_0005;

/// Primitive topologies for `3DPRIMITIVE` (Haswell PRM Vol. 2b).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum Topology {
    PointList = 0x01,
    LineList = 0x02,
    LineStrip = 0x03,
    TriList = 0x04,
    TriStrip = 0x05,
    TriFan = 0x06,
    RectList = 0x0F,
}

/// Base addresses programmed into `STATE_BASE_ADDRESS` (4 KiB-aligned GGTT offsets).
#[derive(Debug, Clone, Copy, Default)]
pub struct StateBases {
    pub general: u32,
    pub surface: u32,
    pub dynamic: u32,
    pub indirect: u32,
    pub instruction: u32,
}

/// Render Command Streamer (`RCS0`) ring controller for Intel Gen7.5 (Haswell) 3D.
pub struct Rcs<H> {
    hardware: H,
    tail: u32,
    /// GGTT address of a 4-byte fence counter updated by `PIPE_CONTROL`.
    fence_addr: u32,
    seqno: u32,
}

impl<H: Hardware> Rcs<H> {
    /// Initializes the `RCS0` command ring at GGTT offset `ring` (`RING` bytes) and `fence_addr`
    /// (4 KiB-aligned GGTT address for `PIPE_CONTROL` completion writes).
    pub fn new(hardware: H, ring: u32, fence_addr: u32) -> Option<Self> {
        let mut rcs = Self {
            hardware,
            tail: 0,
            fence_addr: fence_addr & !3,
            seqno: 0,
        };
        rcs.stop();
        let hw = &mut rcs.hardware;
        if hw.read(HEAD) & HEAD_PLACE != 0 {
            return None;
        }
        hw.write(STATUS_MASK, u32::MAX);
        hw.write(INTERRUPT_MASK, u32::MAX);
        hw.write(START, ring);
        hw.write(HEAD, 0);
        hw.write(TAIL, 0);
        hw.read(TAIL);
        hw.write(CONTROL, (RING - 4096) | VALID);
        hw.write(MODE, GO_ON);
        (hw.read(CONTROL) & VALID != 0).then_some(rcs)
    }

    pub fn stop(&mut self) {
        let hw = &mut self.hardware;
        let tail = hw.read(TAIL);
        hw.write(HEAD, tail);
        hw.read(HEAD);
        hw.write(CONTROL, 0);
        hw.read(CONTROL);
        hw.write(HEAD, 0);
        hw.write(TAIL, 0);
    }

    pub fn seqno(&self) -> u32 {
        self.seqno
    }

    pub fn is_busy(&self) -> bool {
        (self.hardware.read(HEAD) & HEAD_PLACE) != self.tail
    }

    /// Selects the 3D pipeline (`PIPELINE_SELECT`) and emits a `PIPE_CONTROL` fence that writes
    /// the new [`Self::seqno`] to `fence_addr`. Used as a hardware bring-up self-test.
    pub fn select_3d_and_fence(&mut self) -> u32 {
        self.seqno = self.seqno.wrapping_add(1);
        let cmd = [
            PIPELINE_SELECT_3D,
            PIPE_CONTROL,
            PC_FLUSH_AND_WRITE_IMM,
            self.fence_addr,
            self.seqno,
            0,
        ];
        self.emit(&cmd);
        self.seqno
    }

    /// Programs `STATE_BASE_ADDRESS` for surface/dynamic/instruction heaps.
    pub fn set_state_bases(&mut self, bases: StateBases) {
        // Bit 0 = Modify Enable for each base address.
        let modify = |addr: u32| (addr & !0xFFF) | 1;
        let cmd = [
            STATE_BASE_ADDRESS,
            modify(bases.general),
            modify(bases.surface),
            modify(bases.dynamic),
            modify(bases.indirect),
            modify(bases.instruction),
            1, // General State Access Upper Bound (unbounded, modify=1)
            1, // Dynamic State Access Upper Bound
            1, // Indirect Object Access Upper Bound
            1, // Instruction Access Upper Bound
        ];
        self.emit(&cmd);
    }

    /// Sets the clipping rectangle (`3DSTATE_DRAWING_RECTANGLE`) for subsequent `3DPRIMITIVE` calls.
    pub fn set_drawing_rect(&mut self, area: Area) {
        let min_xy = (area.y << 16) | (area.x & 0xFFFF);
        let max_x = area.x + area.w.saturating_sub(1);
        let max_y = area.y + area.h.saturating_sub(1);
        let max_xy = (max_y << 16) | (max_x & 0xFFFF);
        let cmd = [STATE_DRAWING_RECTANGLE, 0, min_xy, max_xy, 0];
        // Note: 3DSTATE_DRAWING_RECTANGLE is 4 dwords (header + 3 payload); emit 4 dwords.
        self.emit(&cmd[..4]);
    }

    /// Emits a non-indexed `3DPRIMITIVE` draw call followed by a `PIPE_CONTROL` fence.
    pub fn draw_primitive(
        &mut self,
        topology: Topology,
        vertex_count: u32,
        start_vertex: u32,
    ) -> u32 {
        self.seqno = self.seqno.wrapping_add(1);
        let cmd = [
            PRIMITIVE_3D,
            topology as u32, // sequential vertex access (bit 8 = 0)
            vertex_count,
            start_vertex,
            1, // instance count = 1
            0, // start instance = 0
            0, // base vertex = 0
            PIPE_CONTROL,
            PC_FLUSH_AND_WRITE_IMM,
            self.fence_addr,
            self.seqno,
            0,
        ];
        self.emit(&cmd);
        self.seqno
    }

    /// Launches a secondary batch buffer at 4-byte-aligned GGTT address `batch_addr` and fences it.
    pub fn exec_batch(&mut self, batch_addr: u32) -> u32 {
        self.seqno = self.seqno.wrapping_add(1);
        let cmd = [
            MI_BATCH_BUFFER_START_GGTT,
            batch_addr & !3,
            PIPE_CONTROL,
            PC_FLUSH_AND_WRITE_IMM,
            self.fence_addr,
            self.seqno,
            0,
        ];
        self.emit(&cmd);
        self.seqno
    }

    /// Returns the `MI_BATCH_BUFFER_END` terminator word for callers constructing batch buffers.
    pub const fn batch_end() -> u32 {
        MI_BATCH_BUFFER_END
    }

    /// Appends `dwords` to the ring, padding to an 8-byte boundary (tail must stay 8-byte aligned).
    fn emit(&mut self, dwords: &[u32]) {
        let padded = (dwords.len() + 1).next_multiple_of(2);
        let bytes = (padded * 4) as u32;
        if RING - self.tail < bytes {
            for offset in (self.tail..RING).step_by(4) {
                self.hardware.put(offset, MI_NOOP);
            }
            self.tail = 0;
        }
        for (i, &word) in dwords.iter().enumerate() {
            self.hardware.put(self.tail + (i as u32) * 4, word);
        }
        for i in dwords.len()..padded {
            self.hardware.put(self.tail + (i as u32) * 4, MI_NOOP);
        }
        self.hardware.finish_writes();
        self.tail = (self.tail + bytes) % RING;
        self.hardware.write(TAIL, self.tail);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::rc::Rc;

    #[derive(Default)]
    struct MockRcs {
        regs: HashMap<u32, u32>,
        ring: Vec<u32>,
        fence: u32,
        selected_3d: bool,
        primitives: Vec<(u32, u32)>,
    }

    impl MockRcs {
        fn new() -> Rc<RefCell<Self>> {
            Rc::new(RefCell::new(Self {
                ring: vec![0; (RING / 4) as usize],
                ..Self::default()
            }))
        }

        fn reg(&self, r: u32) -> u32 {
            self.regs.get(&r).copied().unwrap_or(0)
        }

        fn next(&mut self) -> u32 {
            let h = self.reg(HEAD);
            let w = self.ring[(h / 4) as usize];
            self.regs.insert(HEAD, (h + 4) % RING);
            w
        }

        fn run(&mut self) {
            assert_eq!(self.reg(TAIL) % 8, 0);
            while self.reg(CONTROL) & VALID != 0 && self.reg(HEAD) != self.reg(TAIL) {
                match self.next() {
                    MI_NOOP => {}
                    PIPELINE_SELECT_3D => self.selected_3d = true,
                    STATE_BASE_ADDRESS => {
                        for _ in 0..9 {
                            let _ = self.next();
                        }
                    }
                    STATE_DRAWING_RECTANGLE => {
                        for _ in 0..3 {
                            let _ = self.next();
                        }
                    }
                    PRIMITIVE_3D => {
                        let topo = self.next();
                        let count = self.next();
                        for _ in 0..4 {
                            let _ = self.next();
                        }
                        self.primitives.push((topo, count));
                    }
                    PIPE_CONTROL => {
                        let flags = self.next();
                        let _addr = self.next();
                        let val = self.next();
                        let _hi = self.next();
                        assert_eq!(flags, PC_FLUSH_AND_WRITE_IMM);
                        self.fence = val;
                    }
                    other => panic!("unexpected RCS command {other:#x}"),
                }
            }
        }
    }

    struct Handle(Rc<RefCell<MockRcs>>);

    impl Hardware for Handle {
        fn read(&self, register: u32) -> u32 {
            self.0.borrow().reg(register)
        }
        fn write(&mut self, register: u32, value: u32) {
            let mut m = self.0.borrow_mut();
            m.regs.insert(register, value);
            if register == TAIL {
                m.run();
            }
        }
        fn put(&mut self, offset: u32, value: u32) {
            self.0.borrow_mut().ring[(offset / 4) as usize] = value;
        }
        fn finish_writes(&mut self) {}
    }

    #[test]
    fn rcs_selects_3d_draws_primitive_and_writes_pipe_control_fence() {
        let mock = MockRcs::new();
        let mut rcs = Rcs::new(Handle(mock.clone()), 0x10_0000, 0x10_4000).expect("rcs starts");
        let s1 = rcs.select_3d_and_fence();
        assert_eq!(s1, 1);
        assert!(mock.borrow().selected_3d);
        assert_eq!(mock.borrow().fence, 1);

        rcs.set_state_bases(StateBases {
            general: 0x20_0000,
            surface: 0x21_0000,
            dynamic: 0x22_0000,
            indirect: 0x23_0000,
            instruction: 0x24_0000,
        });
        rcs.set_drawing_rect(Area {
            x: 0,
            y: 0,
            w: 1366,
            h: 768,
        });
        let s2 = rcs.draw_primitive(Topology::TriList, 36, 0);
        assert_eq!(s2, 2);
        assert_eq!(mock.borrow().fence, 2);
        assert_eq!(
            mock.borrow().primitives,
            vec![(Topology::TriList as u32, 36)]
        );
        assert!(!rcs.is_busy());
    }
}
