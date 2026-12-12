//! USB sticks and other disks (SCSI commands over "bulk-only transport").

use libdelta::delta_abi::errno;
use libdelta::{Result, uptime_ms};

use crate::host::{Endpoint, Host, Token};

const SECTOR: usize = 512;
/// Longest transfer of one command.
const MAX_SECTORS: usize = 128;
/// How often disks with exchangeable cards are asked for one.
const CHECK_MS: u64 = 2000;
const FIRST_CHECKS_MS: u64 = 300;
/// Cheap sticks do not answer correctly right after they were plugged in.
const START_MS: u64 = 700;

// Commands of SCSI.
const TEST_READY: u8 = 0x00;
const EXPLAIN: u8 = 0x03;
const INQUIRY: u8 = 0x12;
const CAPACITY: u8 = 0x25;
const READ: u8 = 0x28;
const WRITE: u8 = 0x2A;
const FLUSH: u8 = 0x35;

pub struct Storage {
    /// For commands, and the interface that they are about.
    control: Endpoint,
    interface: u8,
    /// Where data comes from and goes to.
    from: Endpoint,
    to: Endpoint,
    from_toggle: bool,
    to_toggle: bool,
    tag: u32,
    pub name: [u8; 40],
    exchangeable: bool,
    /// `0` if there is no card in the reader.
    pub sectors: u64,
    /// Number of the disk for programs. New cards have new ones.
    pub number: u32,
    next_check: u64,
    checks: u32,
}

impl Storage {
    pub fn new(control: Endpoint, interface: u8, from: Endpoint, to: Endpoint) -> Self {
        Self {
            control,
            interface,
            from,
            to,
            from_toggle: false,
            to_toggle: false,
            tag: 0,
            name: [b' '; 40],
            exchangeable: false,
            sectors: 0,
            number: 0,
            next_check: uptime_ms() + START_MS,
            checks: 0,
        }
    }

    pub fn address(&self) -> u8 {
        self.control.address
    }

    /// Asks the disk what it is called.
    pub fn identify(&mut self, host: &mut impl Host) -> Result<()> {
        let mut data = [0; 36];
        self.receive(host, &[INQUIRY, 0, 0, 0, 36, 0], &mut data)?;
        self.exchangeable = data[1] & 0x80 != 0;
        // Vendor and product, with one space between them.
        let mut place = 0;
        for letter in data[8..32].iter().map(|c| c.clamp(&b' ', &b'~')) {
            if *letter != b' ' || (place > 0 && self.name[place - 1] != b' ') {
                self.name[place] = *letter;
                place += 1;
            }
        }
        Ok(())
    }

    /// Whether this is a reader for memory cards, by its name.
    pub fn is_reader(&self) -> bool {
        const NAMES: [&[u8]; 8] = [
            b"CARD",
            b"READER",
            b"SD/MMC",
            b"SD-MMC",
            b"STORAGE DEVICE",
            b"MICROSD",
            b"USB SD",
            b"CRW",
        ];
        let has = |name: &&[u8]| {
            let mut parts = self.name.windows(name.len());
            parts.any(|part| part.eq_ignore_ascii_case(name))
        };
        self.exchangeable && NAMES.iter().any(has)
    }

    /// Looks for a card from time to time. Returns whether there is a new one.
    pub fn check(&mut self, host: &mut impl Host) -> bool {
        if uptime_ms() < self.next_check {
            return false;
        }
        self.checks += 1;
        let soon = self.sectors == 0 && self.checks < 10;
        self.next_check = uptime_ms() + if soon { FIRST_CHECKS_MS } else { CHECK_MS };
        if self.sectors > 0 {
            if self.exchangeable {
                let _ = self.receive(host, &[TEST_READY, 0, 0, 0, 0, 0], &mut []);
            }
            return false;
        }
        let mut data = [0; 8];
        let command = [CAPACITY, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        if self
            .receive(host, &[TEST_READY, 0, 0, 0, 0, 0], &mut [])
            .is_err()
            || self.receive(host, &command, &mut data).is_err()
        {
            return false;
        }
        let [a, b, c, d, e, f, g, h] = data;
        if u32::from_be_bytes([e, f, g, h]) as usize == SECTOR {
            self.sectors = u64::from(u32::from_be_bytes([a, b, c, d])) + 1;
        }
        self.sectors > 0
    }

    /// Reads sectors into `data`. They must exist.
    pub fn read(&mut self, host: &mut impl Host, mut lba: u64, data: &mut [u8]) -> Result<()> {
        for part in data.chunks_mut(MAX_SECTORS * SECTOR) {
            self.receive(host, &sectors(READ, lba, part.len()), part)?;
            lba += MAX_SECTORS as u64;
        }
        Ok(())
    }

    /// Writes sectors from `data`. They must exist.
    pub fn write(&mut self, host: &mut impl Host, mut lba: u64, data: &mut [u8]) -> Result<()> {
        for part in data.chunks_mut(MAX_SECTORS * SECTOR) {
            let command = sectors(WRITE, lba, part.len());
            self.command(host, &command, Token::Out, part)?;
            lba += MAX_SECTORS as u64;
        }
        Ok(())
    }

    /// Disks without a cache do not know this command.
    pub fn flush(&mut self, host: &mut impl Host) {
        let _ = self.receive(host, &[FLUSH, 0, 0, 0, 0, 0, 0, 0, 0, 0], &mut []);
    }

    fn receive(&mut self, host: &mut impl Host, command: &[u8], data: &mut [u8]) -> Result<()> {
        self.command(host, command, Token::In, data)
    }

    fn command(
        &mut self,
        host: &mut impl Host,
        command: &[u8],
        direction: Token,
        data: &mut [u8],
    ) -> Result<()> {
        match self.exchange(host, command, direction, data) {
            Ok(true) => return Ok(()),
            Ok(false) => {}
            Err(_) => {
                self.reset(host);
                return Err(errno::EIO);
            }
        }
        // The disk wants to be asked for the reason before it goes on.
        let mut reason = [0; 18];
        let explain = [EXPLAIN, 0, 0, 0, 18, 0];
        match self.exchange(host, &explain, Token::In, &mut reason) {
            Ok(_) => {
                const NO_CARD: u8 = 0x3A;
                const NEW_CARD: u8 = 0x28;
                if matches!(reason[12], NO_CARD | NEW_CARD) {
                    self.sectors = 0;
                }
            }
            Err(_) => self.reset(host),
        }
        Err(errno::EIO)
    }

    /// Returns whether the disk did what it should. Errors mean that it does not understand us.
    fn exchange(
        &mut self,
        host: &mut impl Host,
        command: &[u8],
        direction: Token,
        data: &mut [u8],
    ) -> Result<bool> {
        self.tag += 1;
        let mut request = [0; 31];
        request[..4].copy_from_slice(b"USBC");
        request[4..8].copy_from_slice(&self.tag.to_le_bytes());
        request[8..12].copy_from_slice(&(data.len() as u32).to_le_bytes());
        request[12] = if direction == Token::In { 0x80 } else { 0 };
        request[14] = command.len() as u8;
        request[15..15 + command.len()].copy_from_slice(command);
        host.transfer(&self.to, Token::Out, &mut self.to_toggle, &mut request)?;

        let expected = data.len();
        let mut moved = 0;
        if expected > 0 {
            let (endpoint, toggle) = match direction {
                Token::In => (&self.from, &mut self.from_toggle),
                _ => (&self.to, &mut self.to_toggle),
            };
            match host.transfer(endpoint, direction, toggle, data) {
                Ok(bytes) => moved = bytes,
                // The disk has no more data. It still tells the result.
                Err(_) => self.restart(host, direction)?,
            }
        }

        let mut answer = [0; 13];
        let mut receive = |disk: &mut Self| {
            let toggle = &mut disk.from_toggle;
            host.transfer(&disk.from, Token::In, toggle, &mut answer)
        };
        if receive(self).is_err() {
            self.restart(host, Token::In)?;
            let toggle = &mut self.from_toggle;
            host.transfer(&self.from, Token::In, toggle, &mut answer)?;
        }
        if !answer.starts_with(b"USBS") || answer[4..8] != self.tag.to_le_bytes() {
            return Err(errno::EIO);
        }
        match answer[12] {
            0 => Ok(moved == expected || command[0] == EXPLAIN || command[0] == INQUIRY),
            1 => Ok(false),
            _ => Err(errno::EIO),
        }
    }

    /// Makes an endpoint work again after an error.
    fn restart(&mut self, host: &mut impl Host, direction: Token) -> Result<()> {
        const TO_ENDPOINT: u8 = 2;
        const CLEAR: u8 = 1;
        let endpoint = match direction {
            Token::In => {
                self.from_toggle = false;
                self.from.number | 0x80
            }
            _ => {
                self.to_toggle = false;
                self.to.number
            }
        };
        let request = [TO_ENDPOINT, CLEAR, 0, 0, endpoint, 0, 0, 0];
        host.request(&self.control, request, &mut [])
    }

    fn reset(&mut self, host: &mut impl Host) {
        const RESET: u8 = 0xFF;
        let request = [0x21, RESET, 0, 0, self.interface, 0, 0, 0];
        let _ = host.request(&self.control, request, &mut []);
        let _ = self.restart(host, Token::In);
        let _ = self.restart(host, Token::Out);
    }
}

/// Command for a number of sectors.
fn sectors(command: u8, lba: u64, bytes: usize) -> [u8; 10] {
    let [a, b, c, d] = (lba as u32).to_be_bytes();
    let [high, low] = ((bytes / SECTOR) as u16).to_be_bytes();
    [command, 0, a, b, c, d, 0, high, low, 0]
}
