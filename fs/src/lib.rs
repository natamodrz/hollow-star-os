#![cfg_attr(not(test), no_std)]

//! DeltaFS v1 and VFS core definitions aligned with `hollow-star-os-plus/fs/src/deltafs.rs`.
//!
//! Provides CRC32 verification and superblock parsing so `/system` and `/user`
//! DeltaFS partitions created for `Hollow Star OS+` mount cleanly on `x86` and `x86_64`.

use delta_abi::SVC_VFS;

pub const VFS_SERVICE_NAME: &str = SVC_VFS;
pub const DELTAFS_MAGIC: &[u8; 8] = b"DELTAFS1";
pub const DELTAFS_BLOCK_SIZE: usize = 4096;
pub const JOURNAL_MAGIC: &[u8; 4] = b"DLTX";

pub const ROLE_GENERIC: u32 = 0;
pub const ROLE_SYSTEM: u32 = 1;
pub const ROLE_USER: u32 = 2;

pub const KIND_UNUSED: u8 = 0;
pub const KIND_FILE: u8 = 1;
pub const KIND_DIR: u8 = 2;
pub const KIND_HSAPP: u8 = 3;

/// Computes IEEE 802.3 CRC32 (used by DeltaFS superblock and WAL transactions).
pub const fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    let mut i = 0usize;
    while i < data.len() {
        crc ^= data[i] as u32;
        let mut bit = 0;
        while bit < 8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            bit += 1;
        }
        i += 1;
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc32_matches_ieee_test_vector() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(DELTAFS_MAGIC, b"DELTAFS1");
    }
}
