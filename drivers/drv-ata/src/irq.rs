//! Waiting for a controller.

use libdelta::delta_abi::errno;
use libdelta::{Result, irq_ack, irq_bind, port_create, port_recv_timeout, sys_caps};

/// Checks before going to sleep. Short operations finish meanwhile.
const SPINS: usize = 200;
/// Finds operations whose interrupt got lost or is not connected.
const POLL_MS: usize = 10;

#[derive(Clone, Copy)]
pub struct Irq {
    port: usize,
    line: u32,
}

impl Irq {
    pub fn new(line: u32) -> Result<Self> {
        let port = port_create(1)?;
        // Without a usable line only polling is left.
        let _ = irq_bind(port, line);
        Ok(Self { port, line })
    }

    /// Repeats `check` until it returns a value or `limit_ms` passed. `check` must also clear the
    /// controller's interrupt.
    pub fn wait<T>(&self, limit_ms: u64, mut check: impl FnMut() -> Option<T>) -> Result<T> {
        for _ in 0..SPINS {
            if let Some(value) = check() {
                return Ok(value);
            }
        }
        let start = sys_caps()?.uptime_ms;
        loop {
            let interrupted = port_recv_timeout(self.port, POLL_MS).is_ok();
            let value = check();
            if interrupted {
                let _ = irq_ack(self.line);
            }
            if let Some(value) = value {
                return Ok(value);
            }
            if sys_caps()?.uptime_ms - start > limit_ms {
                return Err(errno::EIO);
            }
        }
    }
}
