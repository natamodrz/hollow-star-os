//! CD and DVD drives (ATAPI). They take SCSI commands in packets and read blocks of 2048 bytes;
//! the rest of the system sees 512-byte sectors that can only be read.

use libdelta::Result;
use libdelta::delta_abi::errno;

use crate::{MAX_SECTORS, SECTOR};

pub const BLOCK: usize = 2048;
const SECTORS_PER_BLOCK: u64 = (BLOCK / SECTOR) as u64;
/// Blocks that fit in the buffer of one command.
const MAX_BLOCKS: usize = MAX_SECTORS * SECTOR / BLOCK;

const READ_CAPACITY: u8 = 0x25;
pub const READ: u8 = 0x28;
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
    // Audio CDs report blocks of 2352 bytes, which hold no files.
    if size as usize == BLOCK {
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
        Ok((_, 0x3A)) => "no disc",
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
