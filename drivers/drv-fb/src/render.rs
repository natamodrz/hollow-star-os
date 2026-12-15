//! Intel Gen7.5 (Haswell) 3D Render Command Streamer (`RCS0`) live driver inside `drv-fb`.
//!
//! Uses the upper 64 KiB of `BLITTER_EXTRA` (`+64..+128 KiB`) for the 16 KiB `RCS0` command ring,
//! 4 KiB `PIPE_CONTROL` fence page, and 44 KiB 3D state/batch heap, and bit 1 of Haswell
//! Multi-Threaded Forcewake (`0xA188` / `0x130044`) so it never conflicts with the BCS blitter
//! (which uses bit 0).

use core::hint::spin_loop;
use core::ptr::{read_volatile, write_volatile};

use libdelta::delta_abi::ScreenInfo;
use libgma::RING;
use libgma::rcs::Rcs;

use crate::engine::EXTRA;
use crate::gma::{Registers, wait};

/// Offset inside `EXTRA` (128 KiB) where the `RCS0` 3D region begins.
const RCS_OFFSET: usize = 64 << 10;
const RCS_FENCE_OFFSET: usize = RCS_OFFSET + RING as usize;

/// Haswell Multi-Threaded Forcewake registers (same pages as `engine.rs`, independent bit 1).
const WAKE: usize = 0x188;
const AWAKE: usize = 0x44;
const US_3D: u32 = 1 << 1;

pub struct Render3d {
    rcs: Rcs<Registers>,
    wake: usize,
    awake: usize,
    fence_cpu: usize,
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
