//! Checks Ed25519 signatures (RFC 8032). Signing happens on the computers that build the system
//! (`tools/sign.py`), so everything here is public and the time it takes tells nothing.

use crate::sha512::Sha512;
use crate::x25519::{Field, add, invert, mul, pack, square, sub, unpack};

pub const KEY: usize = 32;
pub const SIGNATURE: usize = 64;

const ONE: Field = {
    let mut one = [0; 16];
    one[0] = 1;
    one
};
/// The constant `d` of the curve, and twice as much.
const D: Field = [
    0x78a3, 0x1359, 0x4dca, 0x75eb, 0xd8ab, 0x4141, 0x0a4d, 0x0070, 0xe898, 0x7779, 0x4079, 0x8cc7,
    0xfe73, 0x2b6f, 0x6cee, 0x5203,
];
const D2: Field = [
    0xf159, 0x26b2, 0x9b94, 0xebd6, 0xb156, 0x8283, 0x149a, 0x00e0, 0xd130, 0xeef3, 0x80f2, 0x198e,
    0xfce7, 0x56df, 0xd9dc, 0x2406,
];
/// A square root of -1.
const ROOT: Field = [
    0xa0b0, 0x4a0e, 0x1b27, 0xc4ee, 0xe478, 0xad2f, 0x1806, 0x2f43, 0xd7a7, 0x3dfb, 0x0099, 0x2b4d,
    0xdf0b, 0x4fc1, 0x2480, 0x2b83,
];
/// The point that everybody starts from.
const BASE: Point = Point {
    x: [
        0xd51a, 0x8f25, 0x2d60, 0xc956, 0xa7b2, 0x9525, 0xc760, 0x692c, 0xdc5c, 0xfdd6, 0xe231,
        0xc0a4, 0x53fe, 0xcd6e, 0x36d3, 0x2169,
    ],
    y: [
        0x6658, 0x6666, 0x6666, 0x6666, 0x6666, 0x6666, 0x6666, 0x6666, 0x6666, 0x6666, 0x6666,
        0x6666, 0x6666, 0x6666, 0x6666, 0x6666,
    ],
    z: ONE,
    t: [
        0xdda3, 0xa5b7, 0x8ab3, 0x6dde, 0x52f5, 0x7751, 0x9f80, 0x20f0, 0xe37d, 0x64ab, 0x4e8e,
        0x66ea, 0x7665, 0xd78b, 0x5f0f, 0x6787,
    ],
};
/// How many different multiples of [`BASE`] there are, in parts of 32 bits, the lowest first.
const ORDER: [u32; 8] = [
    0x5cf5d3ed, 0x5812631a, 0xa2f79cd6, 0x14def9de, 0x00000000, 0x00000000, 0x00000000, 0x10000000,
];

/// A point `(x/z, y/z)`, with `t = x * y / z`.
#[derive(Clone, Copy)]
struct Point {
    x: Field,
    y: Field,
    z: Field,
    t: Field,
}

impl Point {
    const ZERO: Self = Self {
        x: [0; 16],
        y: ONE,
        z: ONE,
        t: [0; 16],
    };

    /// Also right if both are the same.
    fn plus(&self, other: &Self) -> Self {
        let a = mul(&sub(&self.y, &self.x), &sub(&other.y, &other.x));
        let b = mul(&add(&self.y, &self.x), &add(&other.y, &other.x));
        let c = mul(&mul(&self.t, &other.t), &D2);
        let d = mul(&self.z, &other.z);
        let d = add(&d, &d);
        let (e, f, g, h) = (sub(&b, &a), sub(&d, &c), add(&d, &c), add(&b, &a));
        Self {
            x: mul(&e, &f),
            y: mul(&g, &h),
            z: mul(&f, &g),
            t: mul(&e, &h),
        }
    }

    fn minus(&self) -> Self {
        Self {
            x: sub(&[0; 16], &self.x),
            t: sub(&[0; 16], &self.t),
            ..*self
        }
    }

    /// Reads a point from `y` and the lowest bit of `x`. `None` if it is not on the curve or
    /// written in another way than usual.
    fn read(bytes: &[u8; 32]) -> Option<Self> {
        let y = unpack(bytes);
        let odd = bytes[31] >> 7;
        let mut usual = pack(&y);
        usual[31] |= odd << 7;
        if usual != *bytes {
            return None;
        }
        let y2 = square(&y);
        let u = sub(&y2, &ONE);
        let v = add(&mul(&y2, &D), &ONE);
        let v3 = mul(&square(&v), &v);
        let v7 = mul(&square(&v3), &v);
        let mut x = mul(&mul(&u, &v3), &power(&mul(&u, &v7)));
        let result = mul(&square(&x), &v);
        if pack(&result) != pack(&u) {
            if pack(&result) != pack(&sub(&[0; 16], &u)) {
                return None;
            }
            x = mul(&x, &ROOT);
        }
        if pack(&x)[0] & 1 != odd {
            x = sub(&[0; 16], &x);
            if pack(&x) == [0; 32] {
                return None;
            }
        }
        Some(Self {
            x,
            y,
            z: ONE,
            t: mul(&x, &y),
        })
    }

    fn write(&self) -> [u8; 32] {
        let one = invert(&self.z);
        let mut out = pack(&mul(&self.y, &one));
        out[31] |= (pack(&mul(&self.x, &one))[0] & 1) << 7;
        out
    }
}

/// `a` to the power of `(2^255 - 19 - 5) / 8`, which is 2^252 - 3.
fn power(a: &Field) -> Field {
    let mut out = *a;
    for bit in (0..251).rev() {
        out = square(&out);
        if bit != 1 {
            out = mul(&out, a);
        }
    }
    out
}

/// Takes [`ORDER`] away if `number` is not smaller, and tells whether it did.
fn reduce(number: &mut [u32; 8]) -> bool {
    let mut less = [0; 8];
    let mut borrow = 0;
    for ((place, a), b) in less.iter_mut().zip(*number).zip(ORDER) {
        let left = i64::from(a) - i64::from(b) + borrow;
        *place = left as u32;
        borrow = left >> 32;
    }
    if borrow == 0 {
        *number = less;
    }
    borrow == 0
}

/// The rest of dividing a number of 64 bytes, the lowest first, by [`ORDER`].
fn rest(number: &[u8; 64]) -> [u32; 8] {
    let mut out = [0u32; 8];
    for bit in (0..512).rev() {
        // Twice as much still fits, as the order has 253 bits.
        let mut carry = u32::from(number[bit / 8] >> (bit % 8) & 1);
        for word in &mut out {
            (*word, carry) = (*word << 1 | carry, *word >> 31);
        }
        reduce(&mut out);
    }
    out
}

/// Whether `signature` belongs to `key` and the message, which is given in parts.
pub fn verify(key: &[u8; KEY], message: &[&[u8]], signature: &[u8; SIGNATURE]) -> bool {
    let Some(author) = Point::read(key) else {
        return false;
    };
    let (point, number) = signature.split_at(32);
    let mut s: [u32; 8] = core::array::from_fn(|i| {
        let part = &number[4 * i..4 * i + 4];
        u32::from_le_bytes([part[0], part[1], part[2], part[3]])
    });
    // Otherwise there would be more than one signature for the same.
    if reduce(&mut s) {
        return false;
    }
    let mut hash = Sha512::new();
    hash.update(point);
    hash.update(key);
    for part in message {
        hash.update(part);
    }
    let k = rest(&hash.finish());
    // s * BASE - k * author, both at once.
    let author = author.minus();
    let both = BASE.plus(&author);
    let mut sum = Point::ZERO;
    let bit = |n: &[u32; 8], i: usize| n[i / 32] >> (i % 32) & 1 != 0;
    for i in (0..253).rev() {
        sum = sum.plus(&sum);
        sum = match (bit(&s, i), bit(&k, i)) {
            (false, false) => continue,
            (true, false) => sum.plus(&BASE),
            (false, true) => sum.plus(&author),
            (true, true) => sum.plus(&both),
        };
    }
    sum.write() == point
}
