#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

//! Cryptography for secure connections (TLS 1.3 for HTTPS, SSH for SFTP), written for Hollow
//! Star OS without a heap: SHA-256, HMAC, HKDF, ChaCha20-Poly1305 (RFC 8439) and X25519
//! (RFC 7748). Every part is checked against the examples of its standard.
//!
//! The code takes the same time for every secret, as far as the language allows: no branches
//! or table lookups depend on keys.

pub mod chacha;
pub mod hash;
pub mod x25519;

#[cfg(test)]
mod tests;

/// Whether two secrets are equal, in a time that does not depend on where they differ.
pub fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |d, (x, y)| d | (x ^ y)) == 0
}
