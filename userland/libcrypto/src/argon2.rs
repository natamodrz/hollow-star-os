//! Argon2id (RFC 9106): a hash of passwords that takes long and needs much memory on purpose, so
//! that guessing is expensive also with graphics cards.

use crate::blake2::{Blake2b, DIGEST};

/// KiB of memory.
pub type Block = [u64; 128];

const VERSION: u32 = 0x13;
/// Argon2id: the first half of the first pass does not depend on the password.
const KIND: u32 = 2;
/// Parts of a pass. Lanes only read finished parts of each other.
const SLICES: usize = 4;

/// What is hashed, and how much work that is.
#[derive(Clone, Copy, Default)]
pub struct Input<'a> {
    pub password: &'a [u8],
    pub salt: &'a [u8],
    /// A key that is not kept with the hash, and other data. Usually empty.
    pub secret: &'a [u8],
    pub data: &'a [u8],
    /// How many times the memory is filled, at least once.
    pub passes: u32,
    /// Lanes that could be computed at the same time. Here one follows the other.
    pub lanes: u32,
}

/// Writes the hash into `out` (4 bytes or more). `memory` is the memory that the hash needs: 8
/// blocks or more for each lane. What is in it before does not matter.
pub fn argon2id(input: &Input, memory: &mut [Block], out: &mut [u8]) {
    let lanes = input.lanes as usize;
    assert!(input.passes > 0 && lanes > 0 && out.len() >= 4);
    let part = memory.len() / (SLICES * lanes);
    assert!(part >= 2);
    let start = start(input, memory.len(), out.len());
    let lane_len = part * SLICES;
    let used = lane_len * lanes;
    let memory = &mut memory[..used];
    for lane in 0..lanes {
        for index in 0..2 {
            let mut bytes = [0; 1024];
            let place = [(index as u32).to_le_bytes(), (lane as u32).to_le_bytes()];
            long_hash(&[&start, place.as_flattened()], &mut bytes);
            let block = &mut memory[lane * lane_len + index];
            for (word, bytes) in block.iter_mut().zip(bytes.as_chunks().0) {
                *word = u64::from_le_bytes(*bytes);
            }
        }
    }
    for pass in 0..input.passes as usize {
        for slice in 0..SLICES {
            for lane in 0..lanes {
                let place = Place {
                    pass,
                    slice,
                    lane,
                    lanes,
                    part,
                    passes: input.passes,
                };
                fill(memory, &place);
            }
        }
    }
    let mut last = memory[lane_len - 1];
    for lane in 1..lanes {
        xor(&mut last, &memory[lane * lane_len + lane_len - 1]);
    }
    let mut bytes = [0; 1024];
    for (place, word) in bytes.as_chunks_mut().0.iter_mut().zip(last) {
        *place = word.to_le_bytes();
    }
    long_hash(&[&bytes], out);
}

/// The hash of everything that goes in.
fn start(input: &Input, blocks: usize, out: usize) -> [u8; DIGEST] {
    let mut sum = Blake2b::new(DIGEST);
    let numbers = [
        input.lanes,
        out as u32,
        blocks as u32,
        input.passes,
        VERSION,
        KIND,
    ];
    for number in numbers {
        sum.update(&number.to_le_bytes());
    }
    for part in [input.password, input.salt, input.secret, input.data] {
        sum.update(&(part.len() as u32).to_le_bytes());
        sum.update(part);
    }
    sum.finish()
}

/// Hash of any length.
fn long_hash(parts: &[&[u8]], out: &mut [u8]) {
    let mut sum = Blake2b::new(out.len().min(DIGEST));
    sum.update(&(out.len() as u32).to_le_bytes());
    for part in parts {
        sum.update(part);
    }
    let mut digest = sum.finish();
    let mut rest = out;
    while rest.len() > DIGEST {
        let (now, later) = rest.split_at_mut(DIGEST / 2);
        now.copy_from_slice(&digest[..DIGEST / 2]);
        rest = later;
        let mut sum = Blake2b::new(rest.len().min(DIGEST));
        sum.update(&digest);
        digest = sum.finish();
    }
    rest.copy_from_slice(&digest[..rest.len()]);
}

/// The part of the memory that is filled now.
struct Place {
    pass: usize,
    slice: usize,
    lane: usize,
    lanes: usize,
    /// Blocks in one slice of a lane.
    part: usize,
    passes: u32,
}

fn fill(memory: &mut [Block], place: &Place) {
    let Place {
        pass,
        slice,
        lane,
        lanes,
        part,
        ..
    } = *place;
    let lane_len = part * SLICES;
    let independent = pass == 0 && slice < SLICES / 2;
    let mut request = [0; 128];
    let numbers = [pass, lane, slice, memory.len(), place.passes as usize];
    for (word, number) in request.iter_mut().zip(numbers) {
        *word = number as u64;
    }
    request[5] = KIND.into();
    let mut addresses = [0; 128];
    // The first two blocks come from the input.
    let first = if pass == 0 && slice == 0 { 2 } else { 0 };
    for index in first..part {
        let column = slice * part + index;
        let now = lane * lane_len + column;
        let before = lane * lane_len + (column + lane_len - 1) % lane_len;
        let random = if independent {
            if index == first || index % 128 == 0 {
                request[6] += 1;
                let mut once = [0; 128];
                mix(&mut once, &request);
                addresses = [0; 128];
                mix(&mut addresses, &once);
            }
            addresses[index % 128]
        } else {
            memory[before][0]
        };
        let from = match pass == 0 && slice == 0 {
            true => lane,
            false => (random >> 32) as usize % lanes,
        };
        // Blocks that may be used: all finished ones, except the last one.
        let finished = match pass {
            0 => slice * part,
            _ => lane_len - part,
        };
        let area = match from == lane {
            true => finished + index - 1,
            false => finished - usize::from(index == 0),
        } as u64;
        let low = random & 0xFFFF_FFFF;
        let back = (area * ((low * low) >> 32)) >> 32;
        let oldest = if pass == 0 { 0 } else { (slice + 1) * part };
        let other = (oldest + (area - 1 - back) as usize) % lane_len;
        let mut input = memory[before];
        xor(&mut input, &memory[from * lane_len + other]);
        if pass == 0 {
            memory[now] = [0; 128];
        }
        permute(&mut memory[now], input);
    }
}

fn xor(to: &mut Block, from: &Block) {
    for (to, from) in to.iter_mut().zip(from) {
        *to ^= from;
    }
}

/// Mixes `input` into `to`.
fn mix(to: &mut Block, input: &Block) {
    permute(to, *input);
}

fn permute(to: &mut Block, input: Block) {
    let mut block = input;
    for row in block.as_chunks_mut::<16>().0 {
        round(row);
    }
    for column in 0..8 {
        let place = |i: usize| 16 * (i / 2) + 2 * column + i % 2;
        let mut words = core::array::from_fn(|i| block[place(i)]);
        round(&mut words);
        for (i, word) in words.into_iter().enumerate() {
            block[place(i)] = word;
        }
    }
    for ((to, a), b) in to.iter_mut().zip(input).zip(block) {
        *to ^= a ^ b;
    }
}

/// A round of BLAKE2b with multiplications instead of a message.
#[inline(always)]
fn round(v: &mut [u64; 16]) {
    #[inline(always)]
    fn add(a: u64, b: u64) -> u64 {
        let product = u64::from(a as u32) * u64::from(b as u32);
        a.wrapping_add(b).wrapping_add(product << 1)
    }
    let mut quarter = |a: usize, b: usize, c: usize, d: usize| {
        v[a] = add(v[a], v[b]);
        v[d] = (v[d] ^ v[a]).rotate_right(32);
        v[c] = add(v[c], v[d]);
        v[b] = (v[b] ^ v[c]).rotate_right(24);
        v[a] = add(v[a], v[b]);
        v[d] = (v[d] ^ v[a]).rotate_right(16);
        v[c] = add(v[c], v[d]);
        v[b] = (v[b] ^ v[c]).rotate_right(63);
    };
    quarter(0, 4, 8, 12);
    quarter(1, 5, 9, 13);
    quarter(2, 6, 10, 14);
    quarter(3, 7, 11, 15);
    quarter(0, 5, 10, 15);
    quarter(1, 6, 11, 12);
    quarter(2, 7, 8, 13);
    quarter(3, 4, 9, 14);
}
