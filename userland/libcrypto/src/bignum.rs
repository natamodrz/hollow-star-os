//! Numbers of up to 4160 bits and arithmetic modulo an odd number with Montgomery
//! multiplication, for RSA and elliptic curves. Only public values are used here (signatures
//! are checked, never made), so the time may depend on them.

use core::cmp::Ordering;

/// Words of 32 bits.
pub const LIMBS: usize = 130;

/// A number, the lowest word first.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Big(pub [u32; LIMBS]);

impl Big {
    pub const ZERO: Big = Big([0; LIMBS]);

    pub fn small(value: u32) -> Big {
        let mut big = Big::ZERO;
        big.0[0] = value;
        big
    }

    /// From bytes with the highest first. `None` if the number is too large.
    pub fn from_be(bytes: &[u8]) -> Option<Big> {
        let start = bytes.iter().position(|b| *b != 0).unwrap_or(bytes.len());
        let bytes = &bytes[start..];
        if bytes.len() > LIMBS * 4 {
            return None;
        }
        let mut big = Big::ZERO;
        for (i, byte) in bytes.iter().rev().enumerate() {
            big.0[i / 4] |= u32::from(*byte) << (8 * (i % 4));
        }
        Some(big)
    }

    /// Fills `out` with the lowest bytes, the highest first.
    pub fn to_be(&self, out: &mut [u8]) {
        let len = out.len();
        for (i, byte) in out.iter_mut().enumerate() {
            let at = len - 1 - i;
            *byte = self
                .0
                .get(at / 4)
                .map_or(0, |word| (word >> (8 * (at % 4))) as u8);
        }
    }

    pub fn is_zero(&self) -> bool {
        self.0.iter().all(|w| *w == 0)
    }

    /// Number of bits up to the highest one.
    pub fn bits(&self) -> usize {
        match self.0.iter().rposition(|w| *w != 0) {
            Some(i) => i * 32 + 32 - self.0[i].leading_zeros() as usize,
            None => 0,
        }
    }

    pub fn bit(&self, i: usize) -> bool {
        self.0.get(i / 32).is_some_and(|w| w >> (i % 32) & 1 != 0)
    }

    fn compare(&self, other: &Big, len: usize) -> Ordering {
        for i in (0..len).rev() {
            match self.0[i].cmp(&other.0[i]) {
                Ordering::Equal => {}
                order => return order,
            }
        }
        Ordering::Equal
    }

    /// Subtracts in the lowest `len` words and returns the borrow.
    fn sub_in(&mut self, other: &Big, len: usize) -> bool {
        let mut borrow = 0u64;
        for i in 0..len {
            let value = u64::from(self.0[i])
                .wrapping_sub(u64::from(other.0[i]))
                .wrapping_sub(borrow);
            self.0[i] = value as u32;
            borrow = (value >> 63) & 1;
        }
        borrow != 0
    }

    /// Adds in the lowest `len` words and returns the carry.
    fn add_in(&mut self, other: &Big, len: usize) -> bool {
        let mut carry = 0u64;
        for i in 0..len {
            let value = u64::from(self.0[i]) + u64::from(other.0[i]) + carry;
            self.0[i] = value as u32;
            carry = value >> 32;
        }
        carry != 0
    }
}

impl PartialOrd for Big {
    fn partial_cmp(&self, other: &Big) -> Option<Ordering> {
        Some(self.compare(other, LIMBS))
    }
}

/// An odd modulus and what Montgomery multiplication needs for it.
pub struct Modulus {
    pub n: Big,
    /// Words of the modulus.
    pub len: usize,
    /// -1/n modulo 2^32.
    n0: u32,
    /// R² mod n, R = 2^(32·len).
    r2: Big,
}

impl Modulus {
    pub fn new(n: &Big) -> Option<Modulus> {
        if n.0[0] & 1 == 0 || n.bits() < 2 {
            return None;
        }
        let len = n.bits().div_ceil(32);
        let mut inverse = 1u32;
        for _ in 0..5 {
            inverse = inverse.wrapping_mul(2u32.wrapping_sub(n.0[0].wrapping_mul(inverse)));
        }
        // 2^(64·len) mod n, by doubling 1.
        let mut r2 = Big::small(1);
        for _ in 0..64 * len {
            let mut carry = false;
            for word in &mut r2.0[..len] {
                let next = *word >> 31 != 0;
                *word = *word << 1 | u32::from(carry);
                carry = next;
            }
            if carry || r2.compare(n, len) != Ordering::Less {
                r2.sub_in(n, len);
            }
        }
        Some(Modulus {
            n: *n,
            len,
            n0: inverse.wrapping_neg(),
            r2,
        })
    }

    /// Bytes of the modulus.
    pub fn bytes(&self) -> usize {
        self.n.bits().div_ceil(8)
    }

    /// `a` mod n for any `a` that is not much larger than n.
    pub fn reduce(&self, a: &Big) -> Big {
        let mut a = *a;
        while a.compare(&self.n, LIMBS) != Ordering::Less {
            a.sub_in(&self.n, LIMBS);
        }
        a
    }

    /// a·b/R mod n, for a and b below n.
    pub fn mul(&self, a: &Big, b: &Big) -> Big {
        let len = self.len;
        let n = &self.n.0;
        let mut t = [0u32; LIMBS + 2];
        for &word in &b.0[..len] {
            let mut carry = 0u64;
            for j in 0..len {
                let x = u64::from(t[j]) + u64::from(a.0[j]) * u64::from(word) + carry;
                t[j] = x as u32;
                carry = x >> 32;
            }
            let x = u64::from(t[len]) + carry;
            t[len] = x as u32;
            t[len + 1] = (x >> 32) as u32;
            let m = t[0].wrapping_mul(self.n0);
            let mut carry = (u64::from(t[0]) + u64::from(m) * u64::from(n[0])) >> 32;
            for j in 1..len {
                let x = u64::from(t[j]) + u64::from(m) * u64::from(n[j]) + carry;
                t[j - 1] = x as u32;
                carry = x >> 32;
            }
            let x = u64::from(t[len]) + carry;
            t[len - 1] = x as u32;
            t[len] = t[len + 1] + (x >> 32) as u32;
            t[len + 1] = 0;
        }
        let mut out = Big::ZERO;
        out.0[..len].copy_from_slice(&t[..len]);
        if t[len] != 0 || out.compare(&self.n, len) != Ordering::Less {
            out.sub_in(&self.n, len);
        }
        out
    }

    /// Into the Montgomery form.
    pub fn to(&self, a: &Big) -> Big {
        self.mul(&self.reduce(a), &self.r2)
    }

    /// Out of the Montgomery form.
    pub fn from(&self, a: &Big) -> Big {
        self.mul(a, &Big::small(1))
    }

    /// 1 in the Montgomery form.
    pub fn one(&self) -> Big {
        self.to(&Big::small(1))
    }

    pub fn add(&self, a: &Big, b: &Big) -> Big {
        let mut out = *a;
        if out.add_in(b, self.len) || out.compare(&self.n, self.len) != Ordering::Less {
            out.sub_in(&self.n, self.len);
        }
        out
    }

    pub fn sub(&self, a: &Big, b: &Big) -> Big {
        let mut out = *a;
        if out.sub_in(b, self.len) {
            out.add_in(&self.n, self.len);
        }
        out
    }

    /// base^exponent, both in and out in the Montgomery form.
    pub fn pow(&self, base: &Big, exponent: &Big) -> Big {
        let mut out = self.one();
        for i in (0..exponent.bits()).rev() {
            out = self.mul(&out, &out);
            if exponent.bit(i) {
                out = self.mul(&out, base);
            }
        }
        out
    }

    /// 1/a for a prime modulus (Fermat), in the Montgomery form.
    pub fn invert(&self, a: &Big) -> Big {
        let mut exponent = self.n;
        exponent.sub_in(&Big::small(2), LIMBS);
        self.pow(a, &exponent)
    }
}
