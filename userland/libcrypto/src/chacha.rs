//! ChaCha20, Poly1305 and their combination for sealed messages (RFC 8439).

use crate::same;

pub const KEY: usize = 32;
pub const NONCE: usize = 12;
pub const TAG: usize = 16;

fn quarter(s: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize) {
    s[a] = s[a].wrapping_add(s[b]);
    s[d] = (s[d] ^ s[a]).rotate_left(16);
    s[c] = s[c].wrapping_add(s[d]);
    s[b] = (s[b] ^ s[c]).rotate_left(12);
    s[a] = s[a].wrapping_add(s[b]);
    s[d] = (s[d] ^ s[a]).rotate_left(8);
    s[c] = s[c].wrapping_add(s[d]);
    s[b] = (s[b] ^ s[c]).rotate_left(7);
}

fn word(bytes: &[u8]) -> u32 {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

/// 64 bytes of key stream for block `counter`.
pub fn block(key: &[u8; KEY], counter: u32, nonce: &[u8; NONCE]) -> [u8; 64] {
    let mut state = [0u32; 16];
    state[..4].copy_from_slice(&[0x6170_7865, 0x3320_646e, 0x7962_2d32, 0x6b20_6574]);
    for i in 0..8 {
        state[4 + i] = word(&key[4 * i..]);
    }
    state[12] = counter;
    for i in 0..3 {
        state[13 + i] = word(&nonce[4 * i..]);
    }
    let mut work = state;
    for _ in 0..10 {
        quarter(&mut work, 0, 4, 8, 12);
        quarter(&mut work, 1, 5, 9, 13);
        quarter(&mut work, 2, 6, 10, 14);
        quarter(&mut work, 3, 7, 11, 15);
        quarter(&mut work, 0, 5, 10, 15);
        quarter(&mut work, 1, 6, 11, 12);
        quarter(&mut work, 2, 7, 8, 13);
        quarter(&mut work, 3, 4, 9, 14);
    }
    let mut out = [0; 64];
    for (i, part) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        *part = work[i].wrapping_add(state[i]).to_le_bytes();
    }
    out
}

/// Encrypts or decrypts `data` in place, starting with block `counter`.
pub fn chacha20(key: &[u8; KEY], counter: u32, nonce: &[u8; NONCE], data: &mut [u8]) {
    for (i, part) in data.chunks_mut(64).enumerate() {
        let stream = block(key, counter.wrapping_add(i as u32), nonce);
        for (byte, key) in part.iter_mut().zip(stream) {
            *byte ^= key;
        }
    }
}

/// The message authenticator Poly1305, with numbers in five parts of 26 bits.
pub struct Poly1305 {
    r: [u32; 5],
    h: [u32; 5],
    pad: [u32; 4],
    rest: [u8; 16],
    filled: usize,
}

impl Poly1305 {
    pub fn new(key: &[u8; 32]) -> Self {
        let r = [
            word(&key[0..]) & 0x3ff_ffff,
            (word(&key[3..]) >> 2) & 0x3ff_ff03,
            (word(&key[6..]) >> 4) & 0x3ff_c0ff,
            (word(&key[9..]) >> 6) & 0x3f0_3fff,
            (word(&key[12..]) >> 8) & 0x00f_ffff,
        ];
        let pad = core::array::from_fn(|i| word(&key[16 + 4 * i..]));
        Self {
            r,
            h: [0; 5],
            pad,
            rest: [0; 16],
            filled: 0,
        }
    }

    fn blocks(&mut self, block: &[u8; 16], high: u32) {
        const MASK: u32 = 0x3ff_ffff;
        let [r0, r1, r2, r3, r4] = self.r.map(u64::from);
        let [s1, s2, s3, s4] = [r1 * 5, r2 * 5, r3 * 5, r4 * 5];
        let h = &mut self.h;
        h[0] += word(&block[0..]) & MASK;
        h[1] += (word(&block[3..]) >> 2) & MASK;
        h[2] += (word(&block[6..]) >> 4) & MASK;
        h[3] += (word(&block[9..]) >> 6) & MASK;
        h[4] += (word(&block[12..]) >> 8) | high;
        let [h0, h1, h2, h3, h4] = h.map(u64::from);
        let d0 = h0 * r0 + h1 * s4 + h2 * s3 + h3 * s2 + h4 * s1;
        let mut d1 = h0 * r1 + h1 * r0 + h2 * s4 + h3 * s3 + h4 * s2;
        let mut d2 = h0 * r2 + h1 * r1 + h2 * r0 + h3 * s4 + h4 * s3;
        let mut d3 = h0 * r3 + h1 * r2 + h2 * r1 + h3 * r0 + h4 * s4;
        let mut d4 = h0 * r4 + h1 * r3 + h2 * r2 + h3 * r1 + h4 * r0;
        let mut c = d0 >> 26;
        h[0] = d0 as u32 & MASK;
        d1 += c;
        c = d1 >> 26;
        h[1] = d1 as u32 & MASK;
        d2 += c;
        c = d2 >> 26;
        h[2] = d2 as u32 & MASK;
        d3 += c;
        c = d3 >> 26;
        h[3] = d3 as u32 & MASK;
        d4 += c;
        c = d4 >> 26;
        h[4] = d4 as u32 & MASK;
        h[0] += c as u32 * 5;
        let c = h[0] >> 26;
        h[0] &= MASK;
        h[1] += c;
    }

    pub fn update(&mut self, mut data: &[u8]) {
        while !data.is_empty() {
            let take = (16 - self.filled).min(data.len());
            self.rest[self.filled..self.filled + take].copy_from_slice(&data[..take]);
            self.filled += take;
            data = &data[take..];
            if self.filled == 16 {
                let block = self.rest;
                self.blocks(&block, 1 << 24);
                self.filled = 0;
            }
        }
    }

    pub fn finish(mut self) -> [u8; TAG] {
        const MASK: u32 = 0x3ff_ffff;
        if self.filled > 0 {
            let mut block = [0u8; 16];
            block[..self.filled].copy_from_slice(&self.rest[..self.filled]);
            block[self.filled] = 1;
            self.blocks(&block, 0);
        }
        let h = &mut self.h;
        let mut c;
        for i in 1..5 {
            c = h[i] >> 26;
            h[i] &= MASK;
            if i < 4 {
                h[i + 1] += c;
            } else {
                h[0] += c * 5;
            }
        }
        c = h[0] >> 26;
        h[0] &= MASK;
        h[1] += c;
        // h - p, taken if it is not below zero.
        let mut g = [0u32; 5];
        let mut carry = 5;
        for i in 0..5 {
            g[i] = h[i].wrapping_add(carry);
            carry = g[i] >> 26;
            g[i] &= MASK;
        }
        g[4] = g[4].wrapping_sub(1 << 26).wrapping_add(carry << 26);
        let keep_g = (g[4] >> 31).wrapping_sub(1);
        for i in 0..5 {
            h[i] = (h[i] & !keep_g) | (g[i] & keep_g);
        }
        let words = [
            h[0] | (h[1] << 26),
            (h[1] >> 6) | (h[2] << 20),
            (h[2] >> 12) | (h[3] << 14),
            (h[3] >> 18) | (h[4] << 8),
        ];
        let mut out = [0; TAG];
        let mut f = 0u64;
        for i in 0..4 {
            f = u64::from(words[i]) + u64::from(self.pad[i]) + (f >> 32);
            out[4 * i..4 * i + 4].copy_from_slice(&(f as u32).to_le_bytes());
        }
        out
    }
}

fn tag(key: &[u8; KEY], nonce: &[u8; NONCE], aad: &[u8], sealed: &[u8]) -> [u8; TAG] {
    let mut one_time = [0u8; 32];
    one_time.copy_from_slice(&block(key, 0, nonce)[..32]);
    let mut mac = Poly1305::new(&one_time);
    let zeros = [0u8; 16];
    mac.update(aad);
    mac.update(&zeros[..(16 - aad.len() % 16) % 16]);
    mac.update(sealed);
    mac.update(&zeros[..(16 - sealed.len() % 16) % 16]);
    mac.update(&(aad.len() as u64).to_le_bytes());
    mac.update(&(sealed.len() as u64).to_le_bytes());
    mac.finish()
}

/// Encrypts `data` in place and returns the tag that proves it unchanged together with `aad`.
pub fn seal(key: &[u8; KEY], nonce: &[u8; NONCE], aad: &[u8], data: &mut [u8]) -> [u8; TAG] {
    chacha20(key, 1, nonce, data);
    tag(key, nonce, aad, data)
}

/// Checks the tag and decrypts `data` in place. Returns `false` and leaves the data encrypted if
/// anything was changed.
pub fn open(
    key: &[u8; KEY],
    nonce: &[u8; NONCE],
    aad: &[u8],
    data: &mut [u8],
    expected: &[u8; TAG],
) -> bool {
    if !same(&tag(key, nonce, aad, data), expected) {
        return false;
    }
    chacha20(key, 1, nonce, data);
    true
}
