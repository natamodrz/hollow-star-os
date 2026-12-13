//! Checking ECDSA signatures (FIPS 186-4) on the curves P-256 and P-384, which certificates and
//! TLS servers use most.

use crate::bignum::{Big, Modulus};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Curve {
    P256,
    P384,
}

struct Params {
    p: &'static str,
    n: &'static str,
    b: &'static str,
    gx: &'static str,
    gy: &'static str,
}

const P256: Params = Params {
    p: "ffffffff00000001000000000000000000000000ffffffffffffffffffffffff",
    n: "ffffffff00000000ffffffffffffffffbce6faada7179e84f3b9cac2fc632551",
    b: "5ac635d8aa3a93e7b3ebbd55769886bc651d06b0cc53b0f63bce3c3e27d2604b",
    gx: "6b17d1f2e12c4247f8bce6e563a440f277037d812deb33a0f4a13945d898c296",
    gy: "4fe342e2fe1a7f9b8ee7eb4a7c0f9e162bce33576b315ececbb6406837bf51f5",
};

const P384: Params = Params {
    p: "fffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffeffffffff0000000000000000ffffffff",
    n: "ffffffffffffffffffffffffffffffffffffffffffffffffc7634d81f4372ddf581a0db248b0a77aecec196accc52973",
    b: "b3312fa7e23ee7e4988e056be3f82d19181d9c6efe8141120314088f5013875ac656398d8a2ed19d2a85c8edd3ec2aef",
    gx: "aa87ca22be8b05378eb1c71ef320ad746e1d3b628ba79b9859f741e082542a385502f25dbf55296c3a545e3872760ab7",
    gy: "3617de4a96262c6f5d9e98bf9292dc29f8f41dbd289a147ce9da3113b5f0b8c00a60b1ce1d7e819d7a431d7c90ea0e5f",
};

fn number(hex: &str) -> Big {
    let mut bytes = [0u8; 48];
    let len = hex.len() / 2;
    for (i, byte) in bytes[..len].iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap_or(0);
    }
    Big::from_be(&bytes[..len]).unwrap_or(Big::ZERO)
}

impl Curve {
    fn params(self) -> &'static Params {
        match self {
            Curve::P256 => &P256,
            Curve::P384 => &P384,
        }
    }

    /// Bytes of one coordinate.
    pub fn size(self) -> usize {
        match self {
            Curve::P256 => 32,
            Curve::P384 => 48,
        }
    }
}

/// A point in Jacobian coordinates, in the Montgomery form; Z = 0 is the point at infinity.
#[derive(Clone, Copy)]
pub struct Point {
    x: Big,
    y: Big,
    z: Big,
}

/// The field of a curve with its constants.
pub struct Field {
    pub curve: Curve,
    pub p: Modulus,
    pub n: Modulus,
    b: Big,
    pub g: Point,
}

impl Field {
    pub fn new(curve: Curve) -> Option<Field> {
        let params = curve.params();
        let p = Modulus::new(&number(params.p))?;
        let n = Modulus::new(&number(params.n))?;
        let b = p.to(&number(params.b));
        let g = Point {
            x: p.to(&number(params.gx)),
            y: p.to(&number(params.gy)),
            z: p.one(),
        };
        Some(Field { curve, p, n, b, g })
    }

    /// The point of `x` and `y` (normal numbers), if it is on the curve.
    pub fn point(&self, x: &Big, y: &Big) -> Option<Point> {
        if *x >= self.p.n || *y >= self.p.n {
            return None;
        }
        let point = Point {
            x: self.p.to(x),
            y: self.p.to(y),
            z: self.p.one(),
        };
        self.on_curve(&point).then_some(point)
    }

    /// y² = x³ − 3x + b, for a point with Z = 1.
    pub fn on_curve(&self, point: &Point) -> bool {
        let p = &self.p;
        let y2 = p.mul(&point.y, &point.y);
        let x3 = p.mul(&p.mul(&point.x, &point.x), &point.x);
        let three_x = p.add(&p.add(&point.x, &point.x), &point.x);
        y2 == p.add(&p.sub(&x3, &three_x), &self.b)
    }

    pub fn is_infinity(point: &Point) -> bool {
        point.z.is_zero()
    }

    pub fn double(&self, a: &Point) -> Point {
        let p = &self.p;
        if a.z.is_zero() || a.y.is_zero() {
            return Point { z: Big::ZERO, ..*a };
        }
        let delta = p.mul(&a.z, &a.z);
        let gamma = p.mul(&a.y, &a.y);
        let beta = p.mul(&a.x, &gamma);
        let t = p.mul(&p.sub(&a.x, &delta), &p.add(&a.x, &delta));
        let alpha = p.add(&p.add(&t, &t), &t);
        let beta2 = p.add(&beta, &beta);
        let beta4 = p.add(&beta2, &beta2);
        let beta8 = p.add(&beta4, &beta4);
        let x = p.sub(&p.mul(&alpha, &alpha), &beta8);
        let yz = p.add(&a.y, &a.z);
        let z = p.sub(&p.sub(&p.mul(&yz, &yz), &gamma), &delta);
        let gamma2 = p.mul(&gamma, &gamma);
        let g2 = p.add(&gamma2, &gamma2);
        let g4 = p.add(&g2, &g2);
        let g8 = p.add(&g4, &g4);
        let y = p.sub(&p.mul(&alpha, &p.sub(&beta4, &x)), &g8);
        Point { x, y, z }
    }

    pub fn add(&self, a: &Point, b: &Point) -> Point {
        if a.z.is_zero() {
            return *b;
        }
        if b.z.is_zero() {
            return *a;
        }
        let p = &self.p;
        let z1z1 = p.mul(&a.z, &a.z);
        let z2z2 = p.mul(&b.z, &b.z);
        let u1 = p.mul(&a.x, &z2z2);
        let u2 = p.mul(&b.x, &z1z1);
        let s1 = p.mul(&p.mul(&a.y, &b.z), &z2z2);
        let s2 = p.mul(&p.mul(&b.y, &a.z), &z1z1);
        let h = p.sub(&u2, &u1);
        let r = p.sub(&s2, &s1);
        if h.is_zero() {
            return match r.is_zero() {
                true => self.double(a),
                false => Point { z: Big::ZERO, ..*a },
            };
        }
        let h2 = p.add(&h, &h);
        let i = p.mul(&h2, &h2);
        let j = p.mul(&h, &i);
        let r = p.add(&r, &r);
        let v = p.mul(&u1, &i);
        let x = p.sub(&p.sub(&p.mul(&r, &r), &j), &p.add(&v, &v));
        let s1j = p.mul(&s1, &j);
        let y = p.sub(&p.mul(&r, &p.sub(&v, &x)), &p.add(&s1j, &s1j));
        let zz = p.add(&a.z, &b.z);
        let z = p.mul(&p.sub(&p.sub(&p.mul(&zz, &zz), &z1z1), &z2z2), &h);
        Point { x, y, z }
    }

    /// k·a + l·b (Shamir's trick).
    pub fn twice_mul(&self, k: &Big, a: &Point, l: &Big, b: &Point) -> Point {
        let both = self.add(a, b);
        let mut out = Point {
            x: Big::ZERO,
            y: Big::ZERO,
            z: Big::ZERO,
        };
        for i in (0..k.bits().max(l.bits())).rev() {
            out = self.double(&out);
            out = match (k.bit(i), l.bit(i)) {
                (true, true) => self.add(&out, &both),
                (true, false) => self.add(&out, a),
                (false, true) => self.add(&out, b),
                (false, false) => out,
            };
        }
        out
    }

    /// The x coordinate as a normal number.
    pub fn affine_x(&self, point: &Point) -> Big {
        let p = &self.p;
        let z_inverse = p.invert(&point.z);
        p.from(&p.mul(&point.x, &p.mul(&z_inverse, &z_inverse)))
    }
}

/// Whether (r, s) signs a message with this hash for the public key `key` (0x04, x, y).
pub fn verify(curve: Curve, key: &[u8], digest: &[u8], r: &[u8], s: &[u8]) -> bool {
    let Some(field) = Field::new(curve) else {
        return false;
    };
    let size = curve.size();
    if key.len() != 1 + 2 * size || key[0] != 4 {
        return false;
    }
    let (Some(x), Some(y), Some(r), Some(s)) = (
        Big::from_be(&key[1..1 + size]),
        Big::from_be(&key[1 + size..]),
        Big::from_be(r),
        Big::from_be(s),
    ) else {
        return false;
    };
    let Some(q) = field.point(&x, &y) else {
        return false;
    };
    let n = &field.n;
    if r.is_zero() || s.is_zero() || r >= n.n || s >= n.n {
        return false;
    }
    // The leftmost bits of the hash, as many as the order has.
    let Some(e) = Big::from_be(&digest[..digest.len().min(size)]) else {
        return false;
    };
    let w = n.invert(&n.to(&s));
    let u1 = n.from(&n.mul(&n.to(&e), &w));
    let u2 = n.from(&n.mul(&n.to(&r), &w));
    let point = field.twice_mul(&u1, &field.g, &u2, &q);
    if Field::is_infinity(&point) {
        return false;
    }
    n.reduce(&field.affine_x(&point)) == r
}
