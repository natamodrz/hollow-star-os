//! MD4 (RFC 1320), MD5 (RFC 1321) and HMAC-MD5 (RFC 2104). They are broken for anything new and are
//! here only because the logins of Windows file servers (NTLMv2) need them.

pub const DIGEST: usize = 16;
const BLOCK: usize = 64;
const START: [u32; 4] = [0x6745_2301, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476];

type Compress = fn(&mut [u32; 4], &[u8; BLOCK]);

/// A digest of data that comes in parts.
#[derive(Clone)]
struct Digest {
    compress: Compress,
    state: [u32; 4],
    block: [u8; BLOCK],
    filled: usize,
    total: u64,
}

impl Digest {
    fn new(compress: Compress) -> Self {
        Self {
            compress,
            state: START,
            block: [0; BLOCK],
            filled: 0,
            total: 0,
        }
    }

    fn update(&mut self, data: &[u8]) {
        self.total += data.len() as u64;
        for byte in data {
            self.block[self.filled] = *byte;
            self.filled += 1;
            if self.filled == BLOCK {
                (self.compress)(&mut self.state, &self.block);
                self.filled = 0;
            }
        }
    }

    fn finish(mut self) -> [u8; DIGEST] {
        let bits = self.total * 8;
        self.update(&[0x80]);
        while self.filled != BLOCK - 8 {
            self.update(&[0]);
        }
        self.update(&bits.to_le_bytes());
        let mut out = [0; DIGEST];
        for (place, word) in out.chunks_mut(4).zip(self.state) {
            place.copy_from_slice(&word.to_le_bytes());
        }
        out
    }
}

fn words(block: &[u8; BLOCK]) -> [u32; 16] {
    core::array::from_fn(|i| {
        u32::from_le_bytes([
            block[4 * i],
            block[4 * i + 1],
            block[4 * i + 2],
            block[4 * i + 3],
        ])
    })
}

fn add(state: &mut [u32; 4], new: [u32; 4]) {
    for (old, new) in state.iter_mut().zip(new) {
        *old = old.wrapping_add(new);
    }
}

fn md4_block(state: &mut [u32; 4], block: &[u8; BLOCK]) {
    const TURNS: [[u32; 4]; 3] = [[3, 7, 11, 19], [3, 5, 9, 13], [3, 9, 11, 15]];
    const THIRD: [usize; 16] = [0, 8, 4, 12, 2, 10, 6, 14, 1, 9, 5, 13, 3, 11, 7, 15];
    let x = words(block);
    let [mut a, mut b, mut c, mut d] = *state;
    for i in 0..48 {
        let (mixed, word, number) = match i / 16 {
            0 => ((b & c) | (!b & d), i, 0),
            1 => (
                (b & c) | (b & d) | (c & d),
                i % 4 * 4 + i % 16 / 4,
                0x5a82_7999,
            ),
            _ => (b ^ c ^ d, THIRD[i % 16], 0x6ed9_eba1),
        };
        let sum = a.wrapping_add(mixed).wrapping_add(x[word]);
        let new = sum.wrapping_add(number).rotate_left(TURNS[i / 16][i % 4]);
        (a, b, c, d) = (d, new, b, c);
    }
    add(state, [a, b, c, d]);
}

/// The first 32 bits after the point of |sin(i + 1)|.
const SINES: [u32; 64] = [
    0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613, 0xfd469501,
    0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821,
    0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d, 0x02441453, 0xd8a1e681, 0xe7d3fbc8,
    0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed, 0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a,
    0xfffa3942, 0x8771f681, 0x6d9d6122, 0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70,
    0x289b7ec6, 0xeaa127fa, 0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665,
    0xf4292244, 0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
    0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb, 0xeb86d391,
];

fn md5_block(state: &mut [u32; 4], block: &[u8; BLOCK]) {
    const TURNS: [[u32; 4]; 4] = [
        [7, 12, 17, 22],
        [5, 9, 14, 20],
        [4, 11, 16, 23],
        [6, 10, 15, 21],
    ];
    let x = words(block);
    let [mut a, mut b, mut c, mut d] = *state;
    for (i, sine) in SINES.iter().enumerate() {
        let (mixed, word) = match i / 16 {
            0 => ((b & c) | (!b & d), i),
            1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
            2 => (b ^ c ^ d, (3 * i + 5) % 16),
            _ => (c ^ (b | !d), 7 * i % 16),
        };
        let sum = a
            .wrapping_add(mixed)
            .wrapping_add(x[word])
            .wrapping_add(*sine);
        let new = b.wrapping_add(sum.rotate_left(TURNS[i / 16][i % 4]));
        (a, b, c, d) = (d, new, b, c);
    }
    add(state, [a, b, c, d]);
}

pub fn md4(data: &[u8]) -> [u8; DIGEST] {
    let mut digest = Digest::new(md4_block);
    digest.update(data);
    digest.finish()
}

pub fn md5(data: &[u8]) -> [u8; DIGEST] {
    let mut digest = Digest::new(md5_block);
    digest.update(data);
    digest.finish()
}

/// HMAC-MD5 of all `parts`, one after another.
pub fn hmac_md5(key: &[u8], parts: &[&[u8]]) -> [u8; DIGEST] {
    let mut block = [0u8; BLOCK];
    if key.len() > BLOCK {
        block[..DIGEST].copy_from_slice(&md5(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let mut inner = Digest::new(md5_block);
    inner.update(&block.map(|byte| byte ^ 0x36));
    for part in parts {
        inner.update(part);
    }
    let mut outer = Digest::new(md5_block);
    outer.update(&block.map(|byte| byte ^ 0x5c));
    outer.update(&inner.finish());
    outer.finish()
}
