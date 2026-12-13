//! Checking RSA signatures (RFC 8017): PKCS #1 v1.5 for certificates and PSS for TLS 1.3.

use crate::bignum::{Big, Modulus};
use crate::sha512::Hash;

/// The largest key, in bytes.
const MOST: usize = 512;

/// DigestInfo in front of the hash in PKCS #1 v1.5.
fn digest_info(hash: Hash) -> &'static [u8] {
    match hash {
        Hash::Sha256 => &[
            0x30, 0x31, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02,
            0x01, 0x05, 0x00, 0x04, 0x20,
        ],
        Hash::Sha384 => &[
            0x30, 0x41, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02,
            0x02, 0x05, 0x00, 0x04, 0x30,
        ],
        Hash::Sha512 => &[
            0x30, 0x51, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02,
            0x03, 0x05, 0x00, 0x04, 0x40,
        ],
    }
}

/// signature^e mod n, as many bytes as n has. `None` if anything is out of range.
fn open(n: &[u8], e: &[u8], signature: &[u8], out: &mut [u8; MOST]) -> Option<usize> {
    let n = Big::from_be(n)?;
    let e = Big::from_be(e)?;
    let modulus = Modulus::new(&n)?;
    let size = modulus.bytes();
    let s = Big::from_be(signature)?;
    if !(128..=MOST).contains(&size) || signature.len() != size || s >= n || e.is_zero() {
        return None;
    }
    let m = modulus.from(&modulus.pow(&modulus.to(&s), &e));
    m.to_be(&mut out[..size]);
    Some(size)
}

/// PKCS #1 v1.5: whether `signature` signs the message with this `hash` of it.
pub fn verify_pkcs1(n: &[u8], e: &[u8], signature: &[u8], hash: Hash, digest: &[u8]) -> bool {
    let mut em = [0u8; MOST];
    let Some(size) = open(n, e, signature, &mut em) else {
        return false;
    };
    let info = digest_info(hash);
    let tail = info.len() + hash.size();
    if size < tail + 11 {
        return false;
    }
    let pad = size - tail - 3;
    em[0] == 0
        && em[1] == 1
        && em[2..2 + pad].iter().all(|b| *b == 0xFF)
        && em[2 + pad] == 0
        && em[3 + pad..3 + pad + info.len()] == *info
        && em[size - hash.size()..size] == digest[..hash.size()]
}

/// RSASSA-PSS with MGF1 of the same hash and a salt as long as the hash, as TLS 1.3 wants.
pub fn verify_pss(n: &[u8], e: &[u8], signature: &[u8], hash: Hash, digest: &[u8]) -> bool {
    let mut em = [0u8; MOST];
    let Some(size) = open(n, e, signature, &mut em) else {
        return false;
    };
    let bits = Big::from_be(n).map_or(0, |n| n.bits()) - 1;
    let em_len = bits.div_ceil(8);
    let h = hash.size();
    // A key with a multiple of 8 bits leaves the first byte empty.
    if (size > em_len && em[0] != 0) || em_len < 2 * h + 2 {
        return false;
    }
    let em = &mut em[size - em_len..size];
    if em[em_len - 1] != 0xBC {
        return false;
    }
    let db_len = em_len - h - 1;
    let (db, rest) = em.split_at_mut(db_len);
    let mut seed = [0u8; 64];
    seed[..h].copy_from_slice(&rest[..h]);
    // MGF1.
    for (counter, part) in db.chunks_mut(h).enumerate() {
        let mask = hash.of(&[&seed[..h], &(counter as u32).to_be_bytes()]);
        for (byte, m) in part.iter_mut().zip(mask) {
            *byte ^= m;
        }
    }
    let unused = 8 * em_len - bits;
    db[0] &= 0xFF >> unused;
    let salt_at = db_len - h;
    if db[..salt_at - 1].iter().any(|b| *b != 0) || db[salt_at - 1] != 1 {
        return false;
    }
    let again = hash.of(&[&[0; 8], &digest[..h], &db[salt_at..]]);
    again[..h] == seed[..h]
}
