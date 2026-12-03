//! What the controllers have in common.

use core::ptr::{read_volatile, write_volatile};

use libdelta::{Result, sleep, uptime_ms};

/// Transfers that can wait at the same time. Number 0 is for commands.
pub const SLOTS: usize = 9;
pub const MAX_PACKET: usize = 64;

#[derive(Clone, Copy)]
pub struct Endpoint {
    pub address: u8,
    pub number: u8,
    pub low_speed: bool,
    /// Largest number of bytes at once.
    pub packet: u8,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Token {
    Setup,
    Out,
    In,
}

pub struct Port {
    pub connected: bool,
    /// Something was plugged in or out.
    pub changed: bool,
    pub low_speed: bool,
}

pub trait Host {
    fn ports(&self) -> u8;
    /// Also forgets the change.
    fn port(&self, port: u8) -> Port;
    fn reset(&self, port: u8);
    /// Memory for the data of a slot.
    fn buffer(&self, slot: usize) -> *mut u8;
    /// Starts to transfer one packet.
    fn start(&mut self, slot: usize, to: &Endpoint, token: Token, toggle: bool, bytes: usize);
    /// Number of bytes once the transfer has ended.
    fn done(&self, slot: usize) -> Option<Result<usize>>;
    /// Afterwards, the controller does not use the slot.
    fn stop(&mut self, slot: usize);

    fn write(&self, slot: usize, data: &[u8]) {
        for (i, byte) in data.iter().take(MAX_PACKET).enumerate() {
            // SAFETY: inside the buffer.
            unsafe { write_volatile(self.buffer(slot).add(i), *byte) };
        }
    }

    fn read(&self, slot: usize, data: &mut [u8]) {
        for (i, byte) in data.iter_mut().take(MAX_PACKET).enumerate() {
            // SAFETY: inside the buffer.
            *byte = unsafe { read_volatile(self.buffer(slot).add(i)) };
        }
    }
}

/// Waits until `check` succeeds. Most answers arrive within a few milliseconds.
pub fn wait(limit_ms: u64, mut check: impl FnMut() -> bool) -> bool {
    const SPINS: usize = 3000;
    let start = uptime_ms();
    loop {
        if (0..SPINS).any(|_| check()) {
            return true;
        }
        if uptime_ms() - start > limit_ms {
            return false;
        }
        sleep(1);
    }
}
