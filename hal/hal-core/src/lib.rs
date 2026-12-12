#![cfg_attr(not(test), no_std)]
#![deny(unsafe_op_in_unsafe_fn)]

//! Hardware-agnostic traits and boot metadata parsers for the Delta Kernel.
//!
//! Board crates (e.g. `hal/board-pc`) implement [`Board`], [`SerialConsole`],
//! [`InterruptController`], and [`Timer`] so that `kernel/` never hardcodes
//! chipset I/O ports or MMIO addresses.

pub mod board;
pub mod boot;
pub mod console;
pub mod irq;
pub mod mem;
pub mod smp;
pub mod timer;

pub use board::{
    ArchKind, BLITTER_EXTRA, BlitterInfo, Board, BoardInfo, Device, DeviceKind, DeviceList,
    OTHER_DEVICES, PciId, PortRange,
};
pub use boot::{BootInfo, BootParseError, BootProtocol, FramebufferInfo};
pub use console::{ConsoleWriter, SerialConsole};
pub use irq::InterruptController;
pub use mem::{MemoryKind, MemoryRegion, PAGE_SHIFT, PAGE_SIZE, PhysAddr, VirtAddr};
pub use smp::{CpuTopology, LocalIrq, MAX_CPUS};
pub use timer::Timer;
