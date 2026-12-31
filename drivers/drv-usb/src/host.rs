//! What the controllers have in common.

use core::ptr::{read_volatile, write_volatile};

use libdelta::delta_abi::errno;
use libdelta::{Result, sleep, uptime_ms};

/// Transfers that can wait at the same time. Number 0 is for commands.
pub const SLOTS: usize = 16;
pub const MAX_PACKET: usize = 64;
/// Room for one Bulk IN network transfer (fits coalesced RNDIS/NCM frames in one 4 KiB page).
pub const FRAME_ROOM: usize = 4096;
const COMMAND_MS: u64 = 500;
/// Disks may be busy for a while.
pub const DISK_MS: u64 = 5000;
/// Addresses of devices, of which 0 is for new ones.
pub const ADDRESSES: usize = 16;

/// Address of the hub, where 0 is the controller, and number of the port.
pub type Place = (u8, u8);

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Speed {
    Low,
    #[default]
    Full,
    High,
    /// Only newer controllers.
    Super,
}

#[derive(Clone, Copy)]
pub struct Endpoint {
    pub address: u8,
    pub number: u8,
    pub speed: Speed,
    /// Largest number of bytes at once.
    pub packet: u16,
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
    pub speed: Speed,
}

pub trait Host {
    /// Whether this controller supports asynchronous Bulk IN network receives.
    const NETWORK: bool = false;

    fn ports(&self) -> u8;
    /// Also forgets the change.
    fn port(&self, port: u8) -> Port;
    fn reset(&self, port: u8);
    /// Memory for the data of a slot.
    fn buffer(&self, slot: usize) -> *mut u8;
    /// Starts to transfer one packet.
    fn start(&mut self, slot: usize, to: &Endpoint, token: Token, toggle: bool, bytes: usize);
    /// Number of bytes once the transfer has ended.
    fn done(&mut self, slot: usize) -> Option<Result<usize>>;
    /// Afterwards, the controller does not use the slot.
    fn stop(&mut self, slot: usize);

    /// Gets ready for a new device, which then answers to address 0.
    fn prepare(&mut self, _address: u8, _place: Place, _speed: Speed) -> Result<()> {
        Ok(())
    }

    /// Gives the new device its address.
    fn set_address(&mut self, control: &Endpoint, address: u8) -> Result<()> {
        const SET_ADDRESS: u8 = 5;
        self.request(control, [0, SET_ADDRESS, address, 0, 0, 0, 0, 0], &mut [])
    }

    /// Gets ready for reports of a device, which is a hub if it has ports.
    fn open(&mut self, _endpoint: &Endpoint, _hub_ports: u8) -> Result<()> {
        Ok(())
    }

    /// Gets ready for a disk, which has an endpoint for each direction.
    fn open_disk(&mut self, _from: &Endpoint, _to: &Endpoint) -> Result<()> {
        Ok(())
    }

    /// Makes the controller ask for commands as often as it can.
    fn hurry(&mut self, _on: bool) {}

    /// Sends or receives data of a disk. Returns the number of bytes.
    fn transfer(
        &mut self,
        to: &Endpoint,
        token: Token,
        toggle: &mut bool,
        data: &mut [u8],
    ) -> Result<usize> {
        self.hurry(true);
        let mut done = 0;
        let mut result = Ok(());
        for part in data.chunks_mut(to.packet.into()) {
            if token == Token::Out {
                self.write(0, part);
            }
            match self.packet(to, token, *toggle, part.len(), DISK_MS) {
                Ok(bytes) => {
                    if token == Token::In {
                        self.read(0, &mut part[..bytes]);
                    }
                    *toggle = !*toggle;
                    done += bytes;
                    if bytes < part.len() {
                        break;
                    }
                }
                Err(code) => {
                    result = Err(code);
                    break;
                }
            }
        }
        self.hurry(false);
        result.map(|()| done)
    }

    /// Starts waiting for one Bulk IN network transfer (up to [`FRAME_ROOM`] bytes) without blocking.
    fn listen(&mut self, _from: &Endpoint, _toggle: bool) -> Result<()> {
        Err(errno::ENODEV)
    }

    /// Returns the finished asynchronous Bulk IN network transfer, copying it into `frame`.
    fn heard(&mut self, _frame: &mut [u8; FRAME_ROOM]) -> Option<Result<usize>> {
        None
    }

    /// Cancels any pending asynchronous Bulk IN network transfer.
    fn stop_listening(&mut self) {}

    /// Starts one asynchronous Bulk OUT network transfer (up to [`FRAME_ROOM`] bytes, or 0 for ZLP)
    /// without blocking the USB polling loop.
    fn start_send(&mut self, _to: &Endpoint, _toggle: bool, _data: &[u8]) -> Result<()> {
        Err(errno::ENODEV)
    }

    /// Returns the finished asynchronous Bulk OUT network transfer result, if complete.
    fn sent(&mut self) -> Option<Result<usize>> {
        None
    }

    /// Cancels any pending asynchronous Bulk OUT network transfer.
    fn stop_sending(&mut self) {}

    /// The device is gone.
    fn forget(&mut self, _address: u8) {}

    /// Sends a control command and transfers `data` in the direction given by `request[0]`.
    fn request(&mut self, control: &Endpoint, request: [u8; 8], data: &mut [u8]) -> Result<()> {
        self.request_timeout(control, request, data, COMMAND_MS)
    }

    /// Like [`Self::request`], bounded by `limit_ms` so polling queries cannot stall HID input.
    fn request_timeout(
        &mut self,
        control: &Endpoint,
        request: [u8; 8],
        data: &mut [u8],
        limit_ms: u64,
    ) -> Result<()> {
        const FROM_DEVICE: u8 = 1 << 7;
        let is_in = request[0] & FROM_DEVICE != 0;
        let (direction, end) = if !data.is_empty() && is_in {
            (Token::In, Token::Out)
        } else {
            (Token::Out, Token::In)
        };
        self.write(0, &request);
        self.packet(control, Token::Setup, false, 8, limit_ms)?;
        let mut toggle = true;
        for part in data.chunks_mut(control.packet.into()) {
            if direction == Token::Out {
                self.write(0, part);
            }
            let bytes = self.packet(control, direction, toggle, part.len(), limit_ms)?;
            if direction == Token::In {
                self.read(0, &mut part[..bytes]);
            }
            toggle = !toggle;
            if bytes < part.len() {
                break;
            }
        }
        self.packet(control, end, true, 0, limit_ms).map(drop)
    }

    fn packet(
        &mut self,
        to: &Endpoint,
        token: Token,
        toggle: bool,
        bytes: usize,
        limit_ms: u64,
    ) -> Result<usize> {
        self.start(0, to, token, toggle, bytes);
        let mut result = None;
        wait(limit_ms, || {
            result = self.done(0);
            result.is_some()
        });
        match result {
            Some(Ok(received)) => Ok(received.min(bytes)),
            Some(error) => error,
            None => {
                self.stop(0);
                Err(errno::EIO)
            }
        }
    }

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

/// Waits until `check` succeeds. Most answers arrive within a few milliseconds; keep spin count
/// small so `drv-usb` (Priority::URGENT) never starves the desktop compositor or input drivers.
pub fn wait(limit_ms: u64, mut check: impl FnMut() -> bool) -> bool {
    const SPINS: usize = 64;
    let start = uptime_ms();
    loop {
        if (0..SPINS).any(|_| check()) {
            return true;
        }
        if uptime_ms() - start >= limit_ms {
            return false;
        }
        sleep(1);
    }
}
