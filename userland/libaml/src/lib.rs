#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

//! Runs AML, the code that the BIOS of a PC brings for its hardware.
//!
//! The caller provides all memory. Values of strings, buffers and packages live until
//! [`Aml::forget`]. Variables with them get their first value back then, numbers stay.

pub mod battery;
pub mod display;
mod names;
mod run;
#[cfg(test)]
mod sample;
mod value;

pub use names::Node;
pub use value::Value;

/// Access to the hardware, byte by byte.
pub trait Machine {
    fn read(&mut self, space: u8, address: u64) -> u8;
    fn write(&mut self, space: u8, address: u64, value: u8);
    fn sleep(&mut self, ms: u64);
    fn uptime_ms(&mut self) -> u64;
    /// How many writes have reached the hardware so far, and not only memory.
    fn reached(&self) -> u32;
}

pub const MEMORY: u8 = 0;
pub const PORTS: u8 = 1;
pub const EMBEDDED_CONTROLLER: u8 = 3;

/// The oldest ones that nobody has read are forgotten.
const NOTICES: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    /// The table ends too early or makes no sense.
    Broken,
    /// Operation that we do not know.
    Unknown,
    /// Object that does not exist.
    Missing,
    /// Value of a wrong kind.
    Kind,
    OutOfMemory,
    /// Too many steps or nested operations.
    Endless,
}

/// What went wrong, and where in the code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Error {
    pub problem: Problem,
    pub at: usize,
}

pub type Result<T> = core::result::Result<T, Error>;

/// Memory for the interpreter.
pub struct Memory<'a> {
    pub nodes: &'a mut [Node],
    pub bytes: &'a mut [u8],
    pub values: &'a mut [Value],
}

pub struct Aml<'a, M> {
    code: &'a [u8],
    nodes: &'a mut [Node],
    /// Number of nodes in use.
    count: usize,
    bytes: &'a mut [u8],
    used: usize,
    values: &'a mut [Value],
    top: usize,
    loading: bool,
    depth: u32,
    steps: u32,
    /// Milliseconds for one question, and the time when the current one must be answered.
    limit: u64,
    end: u64,
    /// Where the last problem was.
    trouble: usize,
    /// What the code has told about devices, the oldest first.
    notices: [(u16, u8); NOTICES],
    noticed: usize,
    /// Definitions that were left out while loading.
    pub skipped: u32,
    pub machine: M,
}
