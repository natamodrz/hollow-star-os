//! Controllers for high speed. They leave their ports to the slower controllers beside them.

use core::ptr::{read_volatile, write_volatile};

use crate::host::wait;

const COMMAND: usize = 0x00;
const STATUS: usize = 0x04;
const RUN: u32 = 1 << 0;
const RESET: u32 = 1 << 1;
const HALTED: u32 = 1 << 12;

/// After a reset, all ports belong to the other controllers.
pub fn give_ports_away(registers: usize) {
    // SAFETY: the kernel mapped all registers of the controller.
    let start = registers + usize::from(unsafe { read_volatile(registers as *const u8) });
    // SAFETY: as above.
    let read = |offset: usize| unsafe { read_volatile((start + offset) as *const u32) };
    // SAFETY: as above. A stopped controller uses no memory.
    let write =
        |offset: usize, value| unsafe { write_volatile((start + offset) as *mut u32, value) };
    write(COMMAND, read(COMMAND) & !RUN);
    wait(50, || read(STATUS) & HALTED != 0);
    write(COMMAND, RESET);
    wait(250, || read(COMMAND) & RESET == 0);
}
