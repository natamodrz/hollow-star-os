#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

//! Cryptography for secure connections (TLS 1.3 for HTTPS, SSH for SFTP), written for Hollow
//! Star OS without a heap: SHA-256, HMAC, HKDF, ChaCha20-Poly1305 (RFC 8439) and X25519
//! (RFC 7748), Ed25519 (RFC 8032) for signed drivers, packages and updates, and Argon2id (RFC 9106)
//! for passwords. Every part is checked against the examples of its standard.
//!
//! The code takes the same time for every secret, as far as the language allows: no branches
//! or table lookups depend on keys.

pub mod argon2;
pub mod bignum;
pub mod blake2;
pub mod chacha;
pub mod ecc;
pub mod ed25519;
pub mod hash;
pub mod legacy;
pub mod rsa;
pub mod sha512;
pub mod tls;
pub mod x25519;
pub mod x509;

#[cfg(test)]
mod tests;

/// Whether two secrets are equal, in a time that does not depend on where they differ.
pub fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |d, (x, y)| d | (x ^ y)) == 0
}

/// Random bytes for keys: ChaCha20 with a key made from unpredictable numbers (such as those of
/// `libdelta::entropy`).
pub struct Random {
    key: [u8; chacha::KEY],
    counter: u32,
}

impl Random {
    pub fn new(seed: &[u8]) -> Self {
        Self {
            key: hash::sha256(seed),
            counter: 0,
        }
    }

    pub fn fill(&mut self, out: &mut [u8]) {
        out.fill(0);
        for part in out.chunks_mut(64) {
            chacha::chacha20(&self.key, self.counter, &[0; chacha::NONCE], part);
            self.counter += 1;
        }
        // A new key, so that what was given out cannot be found again from it.
        let mut next = [0u8; chacha::KEY];
        chacha::chacha20(&self.key, self.counter, &[1; chacha::NONCE], &mut next);
        self.key = next;
        self.counter = 0;
    }
}
