//! What all SD cards understand ("Physical Layer Simplified Specification").

use libdelta::delta_abi::errno;
use libdelta::delta_abi::sd::{
    SD_INFO_CARD, SD_INFO_CSD_OK, SD_INFO_CSD_VERSION_SHIFT, SD_INFO_HIGH_CAPACITY,
};
use libdelta::{Result, sleep, uptime_ms};

use crate::SECTOR;

/// Longest transfer of one command.
pub const MOST_BYTES: usize = 64 * 1024;
/// How long a card may take to get ready after it got power, and to write.
const READY_MS: u64 = 1500;
const WRITE_MS: u64 = 3000;
const TRIES: usize = 3;

/// What a card answers to a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    None,
    /// 48 bits.
    Short,
    /// The same, and the card is busy for a while.
    Busy,
    /// The same as `Short` without a checksum.
    Plain,
    /// 136 bits.
    Long,
}

#[derive(Debug, Clone, Copy)]
pub struct Command {
    pub number: u8,
    pub argument: u32,
    pub answer: Answer,
}

pub trait Host {
    fn present(&mut self) -> bool;
    /// Whether the switch on the side of the card forbids writing.
    fn protected(&mut self) -> bool;
    /// Switches the card on or off. A card that is switched on has one data line.
    fn power(&mut self, on: bool) -> Result<()>;
    /// Changes the clock to at most this frequency. `fast`: the card uses the faster timing.
    fn clock(&mut self, khz: u32, fast: bool) -> Result<()>;
    /// Uses four data lines.
    fn widen(&mut self) -> Result<()>;
    /// Returns the answer. Short ones are in the first number, and long ones begin there with the
    /// highest bit, without their checksum.
    fn command(&mut self, command: Command) -> Result<[u32; 4]>;
    /// Sends a command with a short answer, and receives data in blocks of `block` bytes, at most
    /// [`MOST_BYTES`].
    fn read(&mut self, command: Command, block: usize, data: &mut [u8]) -> Result<()>;
    /// The same the other way around.
    fn write(&mut self, command: Command, block: usize, data: &[u8]) -> Result<()>;
    /// Makes the reader work again after an error.
    fn recover(&mut self);
}

fn short(number: u8, argument: u32) -> Command {
    Command {
        number,
        argument,
        answer: Answer::Short,
    }
}

pub struct Card {
    pub sectors: u64,
    pub name: [u8; 40],
    /// Address that the card has chosen, in the upper half.
    address: u32,
    /// Large cards count sectors, and small ones bytes.
    large: bool,
    /// Version of the card details (CSD), `0` or `1`.
    version: u8,
    protected: bool,
    /// It does not answer any more.
    pub lost: bool,
}

impl Card {
    /// Flags of the answer to `MSG_SD_INFO`, the same as those of Deck.
    pub fn flags(&self) -> u64 {
        let size = if self.large { SD_INFO_HIGH_CAPACITY } else { 0 };
        SD_INFO_CARD | SD_INFO_CSD_OK | size | u64::from(self.version) << SD_INFO_CSD_VERSION_SHIFT
    }

    /// Switches the card on and gets to know it.
    pub fn open(host: &mut dyn Host) -> Result<Self> {
        host.power(true)?;
        host.clock(400, false)?;
        sleep(5);
        host.command(Command {
            number: 0,
            argument: 0,
            answer: Answer::None,
        })?;
        sleep(2);
        // Only cards from version 2 on know this. They repeat the last byte.
        let modern = match host.command(short(8, 0x1AA)) {
            Ok(answer) => answer[0] & 0xFF == 0xAA,
            Err(_) => {
                host.recover();
                false
            }
        };
        // 3.2 to 3.4 V, and large cards are welcome.
        let wish = 0x0030_0000 | if modern { 1 << 30 } else { 0 };
        let end = uptime_ms() + READY_MS;
        let sd_conditions = loop {
            const READY: u32 = 1 << 31;
            if host.command(short(55, 0)).is_err() {
                break None;
            }
            let Ok(answer) = host.command(Command {
                number: 41,
                argument: wish,
                answer: Answer::Plain,
            }) else {
                break None;
            };
            if answer[0] & READY != 0 {
                break Some(answer[0]);
            }
            if uptime_ms() > end {
                break None;
            }
            sleep(10);
        };
        let Some(conditions) = sd_conditions else {
            // Not an SD card: retry as an eMMC / MMC device (JEDEC JESD84).
            host.recover();
            return Self::open_mmc(host);
        };
        let large = conditions & 1 << 30 != 0;
        let long = |number, argument| Command {
            number,
            argument,
            answer: Answer::Long,
        };
        let identity = host.command(long(2, 0))?;
        let address = host.command(short(3, 0))?[0] & 0xFFFF_0000;
        let details = host.command(long(9, address))?;
        let sectors = capacity(&details).ok_or(errno::EINVAL)?;
        // Chooses the card, which can use a higher clock from now on.
        host.command(Command {
            number: 7,
            argument: address,
            answer: Answer::Busy,
        })?;
        host.clock(25_000, false)?;
        host.command(short(55, address))?;
        host.command(short(6, 2))?;
        host.widen()?;
        if !large {
            host.command(short(16, SECTOR as u32))?;
        }
        let forbidden = bits(&details, 13, 12) != 0;
        let card = Self {
            sectors,
            name: name(&identity),
            address,
            large,
            version: bits(&details, 127, 126) as u8,
            protected: forbidden || host.protected(),
            lost: false,
        };
        if modern {
            // Asks for the timing for 50 MHz. The card tells which one it uses now.
            let mut answer = [0; 64];
            match host.read(short(6, 0x80FF_FFF1), answer.len(), &mut answer) {
                Ok(()) if answer[16] & 0xF == 1 => {
                    sleep(1);
                    host.clock(50_000, true)?;
                }
                Ok(()) => {}
                Err(_) => host.recover(),
            }
        }
        // A card that cannot be read is no disk.
        let mut first = [0; SECTOR];
        if card.transfer(host, 0, Data::In(&mut first)).is_err() {
            host.recover();
            host.clock(25_000, false)?;
            card.transfer(host, 0, Data::In(&mut first))?;
        }
        Ok(card)
    }

    /// Initializes an eMMC / MMC device (CMD1, host-assigned RCA, EXT_CSD, 4-bit / HS timing).
    fn open_mmc(host: &mut dyn Host) -> Result<Self> {
        host.command(Command {
            number: 0,
            argument: 0,
            answer: Answer::None,
        })?;
        sleep(2);
        // Sector addressing (bit 30) + 2.7–3.6 V window.
        const MMC_OCR_WISH: u32 = 0x40FF_8000;
        const READY: u32 = 1 << 31;
        let end = uptime_ms() + READY_MS;
        let ocr = loop {
            let answer = host.command(Command {
                number: 1,
                argument: MMC_OCR_WISH,
                answer: Answer::Plain,
            })?;
            if answer[0] & READY != 0 {
                break answer[0];
            }
            if uptime_ms() > end {
                return Err(errno::EIO);
            }
            sleep(10);
        };
        let large = ocr & (1 << 30) != 0;
        let long = |number, argument| Command {
            number,
            argument,
            answer: Answer::Long,
        };
        let identity = host.command(long(2, 0))?;
        // For MMC, CMD3 assigns the host-chosen RCA (in bits 31..16).
        let address = 1u32 << 16;
        host.command(short(3, address))?;
        let details = host.command(long(9, address))?;
        let mut sectors = mmc_csd_capacity(&details).unwrap_or(0);
        host.command(Command {
            number: 7,
            argument: address,
            answer: Answer::Busy,
        })?;
        host.clock(25_000, false)?;
        if !large {
            host.command(short(16, SECTOR as u32))?;
        }

        let mut card = Self {
            sectors,
            name: mmc_name(&identity),
            address,
            large,
            version: bits(&details, 127, 126) as u8,
            protected: bits(&details, 13, 12) != 0 || host.protected(),
            lost: false,
        };

        // Read 512-byte Extended CSD (CMD8) for exact >2 GiB capacity, High-Speed & 4-bit width.
        let mut ext_csd = [0u8; SECTOR];
        if host.read(short(8, 0), SECTOR, &mut ext_csd).is_ok() {
            let sec_count =
                u32::from_le_bytes([ext_csd[212], ext_csd[213], ext_csd[214], ext_csd[215]]);
            if sec_count > 0 {
                sectors = u64::from(sec_count);
                card.sectors = sectors;
            }
            // Switch to 4-bit bus width (EXT_CSD[183] = 1).
            let width_ok = host
                .command(Command {
                    number: 6,
                    argument: 0x03B7_0100,
                    answer: Answer::Busy,
                })
                .is_ok()
                && card.settle(host).is_ok();
            if width_ok {
                let _ = host.widen();
            } else {
                host.recover();
            }
            // Switch to High-Speed 52 MHz if supported (EXT_CSD[196] bit 1).
            if ext_csd[196] & 0x02 != 0 {
                let hs_ok = host
                    .command(Command {
                        number: 6,
                        argument: 0x03B9_0100,
                        answer: Answer::Busy,
                    })
                    .is_ok()
                    && card.settle(host).is_ok();
                if hs_ok {
                    let _ = host.clock(52_000, true);
                } else {
                    host.recover();
                }
            }
        } else {
            host.recover();
        }

        if card.sectors == 0 {
            return Err(errno::EINVAL);
        }
        let mut first = [0; SECTOR];
        if card.transfer(host, 0, Data::In(&mut first)).is_err() {
            host.recover();
            host.clock(25_000, false)?;
            card.transfer(host, 0, Data::In(&mut first))?;
        }
        Ok(card)
    }

    /// Reads sectors, which must exist.
    pub fn read(&mut self, host: &mut dyn Host, lba: u64, data: &mut [u8]) -> Result<()> {
        for (part, lba) in data.chunks_mut(MOST_BYTES).zip(steps(lba)) {
            self.repeat(host, |card, host| {
                card.transfer(host, lba, Data::In(&mut *part))
            })?;
        }
        Ok(())
    }

    /// Writes sectors, which must exist.
    pub fn write(&mut self, host: &mut dyn Host, lba: u64, data: &[u8]) -> Result<()> {
        if self.protected {
            return Err(errno::EPERM);
        }
        for (part, lba) in data.chunks(MOST_BYTES).zip(steps(lba)) {
            self.repeat(host, |card, host| card.transfer(host, lba, Data::Out(part)))?;
        }
        Ok(())
    }

    fn repeat(
        &mut self,
        host: &mut dyn Host,
        mut action: impl FnMut(&Self, &mut dyn Host) -> Result<()>,
    ) -> Result<()> {
        for _ in 0..TRIES {
            if action(self, host).is_ok() {
                return Ok(());
            }
            host.recover();
            if !host.present() {
                break;
            }
            let _ = self.settle(host);
        }
        // It is opened again at the next look, if it is still there.
        self.lost = host.command(short(13, self.address)).is_err();
        Err(errno::EIO)
    }

    fn transfer(&self, host: &mut dyn Host, lba: u64, data: Data) -> Result<()> {
        let place = match self.large {
            true => u32::try_from(lba),
            false => u32::try_from(lba * SECTOR as u64),
        };
        let place = place.map_err(|_| errno::EINVAL)?;
        let many = match data {
            Data::In(data) => {
                let many = data.len() > SECTOR;
                let number = if many { 18 } else { 17 };
                host.read(short(number, place), SECTOR, data)?;
                many
            }
            Data::Out(data) => {
                let many = data.len() > SECTOR;
                let number = if many { 25 } else { 24 };
                host.write(short(number, place), SECTOR, data)?;
                many
            }
        };
        if many {
            self.stop(host)?;
        }
        self.settle(host)
    }

    /// Ends a transfer of several sectors.
    fn stop(&self, host: &mut dyn Host) -> Result<()> {
        let stop = Command {
            number: 12,
            argument: 0,
            answer: Answer::Busy,
        };
        host.command(stop).map(drop)
    }

    /// Waits until the card has written everything and takes new commands.
    fn settle(&self, host: &mut dyn Host) -> Result<()> {
        const READY: u32 = 1 << 8;
        const WAITING: u32 = 4;
        /// Wrong place, protected, broken, and other reasons why data was not written.
        const ERRORS: u32 = 0xFDF8_0000 & !(1 << 25);
        let end = uptime_ms() + WRITE_MS;
        for round in 0.. {
            let status = host.command(short(13, self.address))?[0];
            if status & ERRORS != 0 {
                return Err(errno::EIO);
            }
            match status >> 9 & 0xF {
                WAITING if status & READY != 0 => return Ok(()),
                // It still sends or receives after an error.
                5 | 6 if round > 0 => {
                    let _ = self.stop(host);
                }
                _ => {}
            }
            if uptime_ms() > end {
                break;
            }
            if round > 20 {
                sleep(1);
            }
        }
        Err(errno::EIO)
    }
}

enum Data<'a> {
    In(&'a mut [u8]),
    Out(&'a [u8]),
}

/// First sectors of the parts of a transfer.
fn steps(lba: u64) -> impl Iterator<Item = u64> {
    (lba..).step_by(MOST_BYTES / SECTOR)
}

/// Some bits of a long answer, whose first number has the bits 127 to 96.
fn bits(answer: &[u32; 4], high: usize, low: usize) -> u32 {
    let bit = |i: usize| answer[3 - i / 32] >> (i % 32) & 1;
    (low..=high).rev().fold(0, |value, i| value << 1 | bit(i))
}

/// Sectors of a card with these details.
fn capacity(details: &[u32; 4]) -> Option<u64> {
    let sectors = match bits(details, 127, 126) {
        0 => {
            let size = u64::from(bits(details, 73, 62)) + 1;
            let shift = bits(details, 49, 47) + 2 + bits(details, 83, 80);
            size << shift >> 9
        }
        1 => (u64::from(bits(details, 69, 48)) + 1) * 1024,
        _ => return None,
    };
    (sectors > 0).then_some(sectors)
}

fn name(identity: &[u32; 4]) -> [u8; 40] {
    let mut name = [b' '; 40];
    name[..3].copy_from_slice(b"SD ");
    for (i, letter) in name[3..8].iter_mut().enumerate() {
        let high = 103 - i * 8;
        *letter = (bits(identity, high, high - 7) as u8).clamp(b' ', b'~');
    }
    name
}

/// Legacy MMC CSD capacity (for cards <= 2 GiB before EXT_CSD `SEC_COUNT`).
fn mmc_csd_capacity(details: &[u32; 4]) -> Option<u64> {
    let c_size = u64::from(bits(details, 73, 62));
    if c_size == 0xFFF {
        return None;
    }
    let mult = bits(details, 49, 47) + 2;
    let bl_len = bits(details, 83, 80);
    let sectors = ((c_size + 1) << (mult + bl_len)) >> 9;
    (sectors > 0).then_some(sectors)
}

/// eMMC CID product name (6 ASCII bytes in bits 103..56).
fn mmc_name(identity: &[u32; 4]) -> [u8; 40] {
    let mut name = [b' '; 40];
    name[..5].copy_from_slice(b"eMMC ");
    for (i, letter) in name[5..11].iter_mut().enumerate() {
        let high = 103 - i * 8;
        *letter = (bits(identity, high, high - 7) as u8).clamp(b' ', b'~');
    }
    name
}
