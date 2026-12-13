use crate::chacha::{self, Poly1305};
use crate::hash::{hkdf_expand, hkdf_extract, hmac, sha256};
use crate::x25519::{public_key, x25519};

fn hex<const N: usize>(text: &str) -> [u8; N] {
    let text: String = text.split_whitespace().collect();
    core::array::from_fn(|i| u8::from_str_radix(&text[2 * i..2 * i + 2], 16).unwrap())
}

fn hex_vec(text: &str) -> Vec<u8> {
    let text: String = text.split_whitespace().collect();
    (0..text.len() / 2)
        .map(|i| u8::from_str_radix(&text[2 * i..2 * i + 2], 16).unwrap())
        .collect()
}

#[test]
fn sha256_and_hmac() {
    assert_eq!(
        sha256(b"abc"),
        hex("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
    );
    let long = [b'a'; 1000];
    let mut parts = crate::hash::Sha256::new();
    for part in long.chunks(7) {
        parts.update(part);
    }
    assert_eq!(parts.finish(), sha256(&long));
    // RFC 4231, case 2.
    assert_eq!(
        hmac(b"Jefe", b"what do ya want for nothing?"),
        hex("5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843")
    );
}

#[test]
fn hkdf() {
    // RFC 5869, case 1.
    let prk = hkdf_extract(&hex::<13>("000102030405060708090a0b0c"), &[0x0b; 22]);
    assert_eq!(
        prk,
        hex("077709362c2e32df0ddc3f0dc47bba6390b6c73bb50f9c3122ec844ad7c2b3e5")
    );
    let mut okm = [0; 42];
    hkdf_expand(&prk, &hex::<10>("f0f1f2f3f4f5f6f7f8f9"), &mut okm);
    assert_eq!(
        okm,
        hex("3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865")
    );
}

const SUNSCREEN: &[u8] = b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.";

#[test]
fn chacha20() {
    // RFC 8439, 2.4.2.
    let key = core::array::from_fn(|i| i as u8);
    let nonce = hex("000000000000004a00000000");
    let mut data = SUNSCREEN.to_vec();
    chacha::chacha20(&key, 1, &nonce, &mut data);
    assert_eq!(
        data,
        hex_vec(
            "6e2e359a2568f98041ba0728dd0d6981e97e7aec1d4360c20a27afccfd9fae0b
             f91b65c5524733ab8f593dabcd62b3571639d624e65152ab8f530c359f0861d8
             07ca0dbf500d6a6156a38e088a22b65e52bc514d16ccf806818ce91ab7793736
             5af90bbf74a35be6b40b8eedf2785e42874d"
        )
    );
}

#[test]
fn poly1305() {
    // RFC 8439, 2.5.2.
    let key = hex("85d6be7857556d337f4452fe42d506a80103808afb0db2fd4abff6af4149f51b");
    let mut mac = Poly1305::new(&key);
    mac.update(b"Cryptographic Forum Research Group");
    assert_eq!(mac.finish(), hex("a8061dc1305136c6c22b8baf0c0127a9"));
}

#[test]
fn sealed_messages() {
    // RFC 8439, 2.8.2.
    let key = core::array::from_fn(|i| 0x80 + i as u8);
    let nonce = hex("070000004041424344454647");
    let aad = hex::<12>("50515253c0c1c2c3c4c5c6c7");
    let mut data = SUNSCREEN.to_vec();
    let tag = chacha::seal(&key, &nonce, &aad, &mut data);
    assert_eq!(&data[..16], &hex::<16>("d31a8d34648e60db7b86afbc53ef7ec2"));
    assert_eq!(tag, hex("1ae10b594f09e26a7e902ecbd0600691"));
    let mut changed = data.clone();
    changed[5] ^= 1;
    assert!(!chacha::open(&key, &nonce, &aad, &mut changed, &tag));
    assert!(chacha::open(&key, &nonce, &aad, &mut data, &tag));
    assert_eq!(data, SUNSCREEN);
}

#[test]
fn key_agreement() {
    // RFC 7748, 5.2 and 6.1.
    assert_eq!(
        x25519(
            &hex("a546e36bf0527c9d3b16154b82465edd62144c0ac1fc5a18506a2244ba449ac4"),
            &hex("e6db6867583030db3594c1a424b15f7c726624ec26b3353b10a903a6d0ab1c4c")
        ),
        hex("c3da55379de9c6908e94ea4df28d084f32eccf03491c71f754b4075577a28552")
    );
    let alice = hex("77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a");
    let bob = hex("5dab087e624a8a4b79e17f8b83800ee66f3bb1292618b6fd1c2f8b27ff88e0eb");
    assert_eq!(
        public_key(&alice),
        hex("8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a")
    );
    let shared = hex("4a5d9d5ba4ce2de1728e3bf480350f25e07e21c947d19e3376f09b3c1e161742");
    assert_eq!(x25519(&alice, &public_key(&bob)), shared);
    assert_eq!(x25519(&bob, &public_key(&alice)), shared);
}
