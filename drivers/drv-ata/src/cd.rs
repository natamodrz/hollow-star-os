//! CD and DVD drives (ATAPI). They take SCSI commands in packets and read blocks of 2048 bytes;
//! the rest of the system sees 512-byte sectors that can only be read.

use libdelta::delta_abi::errno;
use libdelta::{Result, vm_allocate};
use vfs_core::audio;

use crate::{MAX_SECTORS, SECTOR};

pub const BLOCK: usize = 2048;
const SECTORS_PER_BLOCK: u64 = (BLOCK / SECTOR) as u64;
/// Blocks that fit in the buffer of one command.
const MAX_BLOCKS: usize = MAX_SECTORS * SECTOR / BLOCK;

const READ_CAPACITY: u8 = 0x25;
pub const READ: u8 = 0x28;
/// For the samples of audio CDs, which have no error correction of their own.
pub const READ_SOUND: u8 = 0xBE;
const READ_CONTENTS: u8 = 0x43;
const START_STOP: u8 = 0x1B;
const ALLOW_REMOVAL: u8 = 0x1E;
const REQUEST_SENSE: u8 = 0x03;
/// The first commands after a disc was inserted or a reset fail ("unit attention", "not ready").
const TRIES: usize = 3;

/// A drive that runs SCSI commands of 12 bytes and returns up to 64 KiB of data.
pub trait Packet {
    fn packet(&mut self, command: &[u8; 12], data: &mut [u8]) -> Result<()>;

    /// Runs a command again after errors. Each error waits in the drive until it is asked for.
    fn packet_again(&mut self, command: &[u8; 12], data: &mut [u8]) -> Result<()> {
        let mut result = Err(errno::EIO);
        for _ in 0..TRIES {
            result = self.packet(command, data);
            if result.is_ok() {
                break;
            }
            let _ = self.sense();
        }
        result
    }

    /// Sense key and additional sense code of the last error.
    fn sense(&mut self) -> Result<(u8, u8)> {
        let mut command = [0; 12];
        command[0] = REQUEST_SENSE;
        command[4] = 18;
        let mut data = [0; 18];
        self.packet(&command, &mut data)?;
        Ok((data[2] & 0xF, data[12]))
    }
}

/// What is in a drive.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Disc {
    None,
    /// Number of 512-byte sectors.
    Files(u64),
    /// The file server sees a list of the tracks and after it all samples in a row.
    Sound(u64),
}

/// A disc and the part of it that was read last, because playing needs small pieces in a row.
pub struct Contents {
    disc: Disc,
    /// What the drive said about its size. The list is only read again after it changes.
    size: u64,
    /// The list for the file server and the frames that were read last.
    memory: Option<&'static mut [u8]>,
    /// First frame in the memory.
    first: Option<u32>,
}

impl Contents {
    pub const EMPTY: Self = Self {
        disc: Disc::None,
        size: 0,
        memory: None,
        first: None,
    };

    pub fn sectors(&self) -> u64 {
        match self.disc {
            Disc::None => 0,
            Disc::Files(sectors) | Disc::Sound(sectors) => sectors,
        }
    }

    /// After the drive was opened: there is no disc, without asking the drive, which may be busy
    /// for seconds while its tray moves.
    pub fn forget(&mut self) {
        (self.disc, self.size, self.first) = (Disc::None, 0, None);
    }

    /// Looks at the drive again.
    pub fn refresh(&mut self, drive: &mut dyn Packet) {
        let size = sectors(drive);
        if size == self.size && size != 0 {
            return;
        }
        (self.size, self.first) = (size, None);
        let sound = match size {
            0 => Ok(0),
            _ => self.read_list(drive),
        };
        self.disc = match sound {
            _ if size == 0 => Disc::None,
            // The first track decides, as the second part of such discs is only an extra.
            Err(_) | Ok(0) => Disc::Files(size),
            Ok(bytes) => Disc::Sound((audio::LIST as u64 + bytes).div_ceil(SECTOR as u64)),
        };
    }

    /// Memory for the list and for the frames, allocated for the first disc.
    fn memory(&mut self) -> Result<(&mut [u8], &mut [u8])> {
        const BYTES: usize = audio::LIST + FRAMES as usize * audio::FRAME;
        if self.memory.is_none() {
            let start = vm_allocate(BYTES.div_ceil(4096))?;
            // SAFETY: fresh memory of at least this size, used nowhere else and never freed.
            self.memory = Some(unsafe { core::slice::from_raw_parts_mut(start, BYTES) });
        }
        let memory = self.memory.as_deref_mut().ok_or(errno::ENOMEM)?;
        Ok(memory.split_at_mut(audio::LIST))
    }

    /// Asks for the tracks and their names. Returns the bytes of sound.
    fn read_list(&mut self, drive: &mut dyn Packet) -> Result<u64> {
        const TRACKS: u8 = 0;
        const CD_TEXT: u8 = 5;
        let mut tracks = [0; 4 + 100 * 8];
        read_contents(drive, TRACKS, &mut tracks)?;
        let mut text = [0; audio::TEXT];
        // Many discs and some drives know no texts.
        if read_contents(drive, CD_TEXT, &mut text).is_err() {
            text.fill(0);
        }
        Ok(audio::make_list(&tracks, &text, self.memory()?.0))
    }

    pub fn read(&mut self, drive: &mut dyn Packet, lba: u64, data: &mut [u8]) -> Result<()> {
        if !matches!(self.disc, Disc::Sound(_)) {
            return read(drive, lba, data);
        }
        let mut at = lba * SECTOR as u64;
        let mut data = data;
        while !data.is_empty() {
            let part;
            if at < audio::LIST as u64 {
                let list = &self.memory()?.0[at as usize..];
                part = list.len().min(data.len());
                data[..part].copy_from_slice(&list[..part]);
            } else {
                let place = at - audio::LIST as u64;
                let frame = (place / audio::FRAME as u64) as u32;
                let first = frame / FRAMES * FRAMES;
                let skip = (place - u64::from(first) * audio::FRAME as u64) as usize;
                let sound = &self.frames(drive, first)?[skip..];
                part = sound.len().min(data.len());
                data[..part].copy_from_slice(&sound[..part]);
            }
            data = &mut data[part..];
            at += part as u64;
        }
        Ok(())
    }

    /// The samples of [`FRAMES`] frames.
    fn frames(&mut self, drive: &mut dyn Packet, first: u32) -> Result<&[u8]> {
        let known = self.first == Some(first);
        self.first = None;
        let memory = self.memory()?.1;
        if !known {
            let mut command = [0; 12];
            command[0] = READ_SOUND;
            // Only samples, of which each frame has 2352 bytes.
            command[1] = 1 << 2;
            command[2..6].copy_from_slice(&first.to_be_bytes());
            command[6..9].copy_from_slice(&FRAMES.to_be_bytes()[1..]);
            command[9] = 0xF8;
            if drive.packet_again(&command, memory).is_err() {
                // The end of the disc, or a scratch: what can be read, and silence for the rest.
                for (i, frame) in memory.chunks_mut(audio::FRAME).enumerate() {
                    command[2..6].copy_from_slice(&(first + i as u32).to_be_bytes());
                    command[8] = 1;
                    if drive.packet(&command, frame).is_err() {
                        let (_, code) = drive.sense()?;
                        if code == NO_DISC {
                            return Err(errno::EIO);
                        }
                        frame.fill(0);
                    }
                }
            }
        }
        self.first = Some(first);
        Ok(self.memory()?.1)
    }
}

/// Frames of sound that are read at once: the most that fit in the buffer of one command.
const FRAMES: u32 = (MAX_SECTORS * SECTOR / audio::FRAME) as u32;
/// Additional sense code of an empty drive.
const NO_DISC: u8 = 0x3A;

/// Asks for the list of contents of a disc in one of its forms.
fn read_contents(drive: &mut dyn Packet, form: u8, data: &mut [u8]) -> Result<()> {
    let mut command = [0; 12];
    command[0] = READ_CONTENTS;
    command[2] = form;
    command[7..9].copy_from_slice(&(data.len() as u16).to_be_bytes());
    drive.packet_again(&command, data)
}

/// Opens the drive.
pub fn eject(drive: &mut dyn Packet) -> Result<()> {
    let mut command = [0; 12];
    command[0] = ALLOW_REMOVAL;
    let _ = drive.packet_again(&command, &mut []);
    command[0] = START_STOP;
    command[4] = 2;
    drive.packet_again(&command, &mut [])
}

/// Size of the disc in 512-byte sectors, or `0` without a readable disc.
pub fn sectors(drive: &mut dyn Packet) -> u64 {
    let mut command = [0; 12];
    command[0] = READ_CAPACITY;
    let mut data = [0; 8];
    if drive.packet_again(&command, &mut data).is_err() {
        return 0;
    }
    let last = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
    let size = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
    // Some drives report blocks of 2352 bytes for audio CDs.
    if size as usize == BLOCK || size as usize == audio::FRAME {
        (u64::from(last) + 1) * SECTORS_PER_BLOCK
    } else {
        0
    }
}

/// Why a drive has no readable disc.
pub fn why_empty(drive: &mut dyn Packet) -> &'static str {
    let mut command = [0; 12];
    command[0] = READ_CAPACITY;
    if drive.packet(&command, &mut [0; 8]).is_ok() {
        return "audio or unknown disc";
    }
    match drive.sense() {
        Err(_) => "no answer",
        Ok((_, NO_DISC)) => "no disc",
        Ok((2, 4)) => "disc not ready yet",
        Ok(_) => "disc unreadable",
    }
}

fn read_blocks(drive: &mut dyn Packet, block: u64, data: &mut [u8]) -> Result<()> {
    let count = (data.len() / BLOCK) as u16;
    let block = u32::try_from(block).map_err(|_| errno::EINVAL)?;
    let mut command = [0; 12];
    command[0] = READ;
    command[2..6].copy_from_slice(&block.to_be_bytes());
    command[7..9].copy_from_slice(&count.to_be_bytes());
    drive.packet_again(&command, data)
}

/// Reads 512-byte sectors from `lba`. `data` is at most [`MAX_SECTORS`] long.
pub fn read(drive: &mut dyn Packet, lba: u64, data: &mut [u8]) -> Result<()> {
    let mut done = 0;
    while done < data.len() {
        let at = lba * SECTOR as u64 + done as u64;
        let (block, skip) = (at / BLOCK as u64, (at % BLOCK as u64) as usize);
        let left = data.len() - done;
        if skip == 0 && left >= BLOCK {
            let blocks = (left / BLOCK).min(MAX_BLOCKS);
            read_blocks(drive, block, &mut data[done..][..blocks * BLOCK])?;
            done += blocks * BLOCK;
        } else {
            // Only part of this block is wanted.
            let mut whole = [0; BLOCK];
            read_blocks(drive, block, &mut whole)?;
            let part = (BLOCK - skip).min(left);
            data[done..][..part].copy_from_slice(&whole[skip..][..part]);
            done += part;
        }
    }
    Ok(())
}
