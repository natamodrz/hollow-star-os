//! What `/proc` shows about programs and the computer, from the kernel.

use core::sync::atomic::{AtomicU32, Ordering};

use libdelta::delta_abi::{ClockPacket, ProcessInfo, ProcessStatus, SysCaps};
use vfs_core::proc::{DiskUse, FileUse, Kernel, Machine, Processor};

use crate::counters;

pub struct System;

/// Most programs that run at once.
pub const PROGRAMS: usize = 64;

/// When the system started, in seconds since 1970. Kept, because the clock only counts seconds.
static STARTED: AtomicU32 = AtomicU32::new(0);

/// Seconds since 1970.
fn seconds(clock: &ClockPacket) -> i64 {
    let (year, month) = (i64::from(clock.year), i64::from(clock.month));
    // Years that start in March, so that the day of leap years is their last one.
    let (year, month) = match month {
        ..=2 => (year - 1, month + 9),
        _ => (year, month - 3),
    };
    let leap_days = year / 4 - year / 100 + year / 400;
    let days = year * 365 + leap_days + (153 * month + 2) / 5 + i64::from(clock.day) - 719_469;
    days * 86_400
        + i64::from(clock.hour) * 3600
        + i64::from(clock.minute) * 60
        + i64::from(clock.second)
}

fn started(uptime_ms: u64) -> i64 {
    let now = libdelta::clock().map_or(0, |clock| seconds(&clock));
    let found = u32::try_from(now - (uptime_ms / 1000) as i64).unwrap_or(0);
    let old = STARTED.load(Ordering::Relaxed);
    if found.abs_diff(old) <= 2 {
        return old.into();
    }
    STARTED.store(found, Ordering::Relaxed);
    found.into()
}

impl Kernel for System {
    fn programs(&self, visit: &mut dyn FnMut(u32)) {
        let mut all = [ProcessInfo::default(); PROGRAMS];
        let count = libdelta::processes(&mut all).unwrap_or(0);
        all[..count].iter().for_each(|program| visit(program.pid));
    }

    fn program(&self, pid: u32, start: &mut [u8]) -> Option<(ProcessStatus, usize)> {
        // 0 would be the caller, which is the file server.
        (pid != 0)
            .then(|| libdelta::process_status(pid as usize, start).ok())
            .flatten()
    }

    fn machine(&self) -> Machine {
        let caps = libdelta::sys_caps().unwrap_or(SysCaps::empty());
        let (busy, cpus) = libdelta::cpu_times().unwrap_or_default();
        let [swap_total, swap_free, ..] =
            libdelta::swap_info().map(|pages| u64::from(pages) * 4096);
        Machine {
            ram_total: caps.ram_total_bytes,
            ram_free: caps.ram_free_bytes,
            swap_total,
            swap_free,
            uptime_ms: caps.uptime_ms,
            started: started(caps.uptime_ms),
            cpus,
            busy,
            load: libdelta::load().unwrap_or_default(),
        }
    }

    fn files(&self, pid: u32) -> FileUse {
        counters::of_program(pid)
    }

    fn disks(&self, visit: &mut dyn FnMut(DiskUse)) {
        counters::disks(visit);
    }

    fn processor(&self) -> Processor {
        processor()
    }
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
fn processor() -> Processor {
    #[cfg(target_arch = "x86")]
    use core::arch::x86::__cpuid;
    #[cfg(target_arch = "x86_64")]
    use core::arch::x86_64::__cpuid;

    const NAME: u32 = 0x8000_0002;
    let mut found = Processor::default();
    let maker = __cpuid(0);
    let parts = [maker.ebx, maker.edx, maker.ecx];
    for (place, part) in found.maker.chunks_mut(4).zip(parts) {
        place.copy_from_slice(&part.to_le_bytes());
    }
    let version = __cpuid(1).eax;
    let bits = |from: u32, count: u32| version >> from & ((1 << count) - 1);
    found.family = bits(8, 4);
    found.model = bits(4, 4);
    found.stepping = bits(0, 4);
    if matches!(found.family, 6 | 15) {
        found.model |= bits(16, 4) << 4;
    }
    if found.family == 15 {
        found.family += bits(20, 8);
    }
    if __cpuid(0x8000_0000).eax >= NAME + 2 {
        for (place, leaf) in found.name.chunks_mut(16).zip(NAME..) {
            let part = __cpuid(leaf);
            let parts = [part.eax, part.ebx, part.ecx, part.edx];
            for (place, part) in place.chunks_mut(4).zip(parts) {
                place.copy_from_slice(&part.to_le_bytes());
            }
        }
    }
    found
}

#[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
fn processor() -> Processor {
    Processor::default()
}
