//! Reading and writing numbers in packets, and the Internet checksum.

use crate::Ip;

/// Adds `data` as 16-bit big-endian words to `total`.
pub fn sum(data: &[u8], mut total: u32) -> u32 {
    for pair in data.chunks(2) {
        let low = pair.get(1).map_or(0, |b| u32::from(*b));
        total = total.wrapping_add(u32::from(pair[0]) << 8 | low);
    }
    total
}

/// Folds a sum into the final 16-bit checksum.
pub fn checksum(mut total: u32) -> u16 {
    while total >> 16 != 0 {
        total = (total & 0xFFFF) + (total >> 16);
    }
    !(total as u16)
}

/// Sum of the pseudo header that UDP and TCP checksums cover.
pub fn pseudo(from: Ip, to: Ip, protocol: u8, len: usize) -> u32 {
    let mut header = [0; 12];
    header[..4].copy_from_slice(&from);
    header[4..8].copy_from_slice(&to);
    header[9] = protocol;
    header[10..12].copy_from_slice(&(len as u16).to_be_bytes());
    sum(&header, 0)
}

pub fn be16(data: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([data[at], data[at + 1]])
}

pub fn be32(data: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]])
}

pub fn ip_at(data: &[u8], at: usize) -> Ip {
    [data[at], data[at + 1], data[at + 2], data[at + 3]]
}

pub fn put16(data: &mut [u8], at: usize, value: u16) {
    data[at..at + 2].copy_from_slice(&value.to_be_bytes());
}

pub fn put32(data: &mut [u8], at: usize, value: u32) {
    data[at..at + 4].copy_from_slice(&value.to_be_bytes());
}
