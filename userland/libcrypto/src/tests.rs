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
fn md4_md5_and_hmac() {
    use crate::legacy::{hmac_md5, md4, md5};
    // RFC 1320 and RFC 1321, appendix A.5.
    assert_eq!(md4(b""), hex("31d6cfe0d16ae931b73c59d7e0c089c0"));
    assert_eq!(md4(b"abc"), hex("a448017aaf21d8525fc10ae87aa6729d"));
    let long = b"12345678901234567890123456789012345678901234567890123456789012345678901234567890";
    assert_eq!(md4(long), hex("e33b4ddc9c38f2199c3e7b164fcc0536"));
    assert_eq!(md5(b""), hex("d41d8cd98f00b204e9800998ecf8427e"));
    assert_eq!(md5(b"abc"), hex("900150983cd24fb0d6963f7d28e17f72"));
    assert_eq!(md5(long), hex("57edf4a22be3c955ac49da2e2107b67a"));
    // RFC 2202, cases 2 and 6.
    assert_eq!(
        hmac_md5(b"Jefe", &[b"what do ya want ", b"for nothing?"]),
        hex("750c783e6ab0b503eaa86e310a5db738")
    );
    assert_eq!(
        hmac_md5(
            &[0xaa; 80],
            &[b"Test Using Larger Than Block-Size Key - Hash Key First"]
        ),
        hex("6b1ab7fe4bd7bf8f0b62e6ce61b9d0cd")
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

#[test]
fn tls_key_schedule() {
    use crate::tls::derive_secret;
    // RFC 8448, 3 (a simple 1-RTT handshake).
    let zeros = [0u8; 32];
    let early = hkdf_extract(&zeros, &zeros);
    assert_eq!(
        early,
        hex("33ad0a1c607ec03b09e6cd9893680ce210adf300aa1f2660e1b22e10f170f92a")
    );
    let derived = derive_secret(&early, b"derived", &sha256(b""));
    assert_eq!(
        derived,
        hex("6f2615a108c702c5678f54fc9dbab69716c076189c48250cebeac3576c3611ba")
    );
    let shared: [u8; 32] = hex("8bd4054fb55b9d63fdfbacf9f04b9f0d35e6d63f537563efd46272900f89492d");
    let handshake = hkdf_extract(&derived, &shared);
    assert_eq!(
        handshake,
        hex("1dc826e93606aa6fdc0aadc12f741b01046aa6b99f691ed221a9f0ca043fbeac")
    );
    let hello_hash: [u8; 32] =
        hex("860c06edc07858ee8e78f0e7428c58edd6b43f2ca3e6e95f02ed063cf0e1cad8");
    assert_eq!(
        derive_secret(&handshake, b"c hs traffic", &hello_hash),
        hex("b3eddb126e067f35a780b3abf45e2d8f3b1a950738f52e9600746a0e27a55a21")
    );
}

#[test]
fn random_bytes_differ() {
    let mut random = crate::Random::new(b"seed");
    let (mut a, mut b) = ([0u8; 100], [0u8; 100]);
    random.fill(&mut a);
    random.fill(&mut b);
    assert_ne!(a, b);
    assert_ne!(a, [0; 100]);
}

/// Connects to `TLS_TEST` (such as `127.0.0.1:4433` of `openssl s_server -www`) as the name
/// `TLS_NAME`, and checks its certificate with the roots in the DER file `TLS_ROOTS` if given.
#[test]
#[ignore]
fn tls_with_a_real_server() {
    use std::io::{Read, Write};
    struct Std(std::net::TcpStream);
    impl crate::tls::Wire for Std {
        fn send(&mut self, data: &[u8]) -> Result<(), crate::tls::Error> {
            self.0.write_all(data).map_err(|_| crate::tls::Error::Wire)
        }
        fn recv(&mut self, out: &mut [u8]) -> Result<usize, crate::tls::Error> {
            self.0.read(out).map_err(|_| crate::tls::Error::Wire)
        }
    }
    let address = std::env::var("TLS_TEST").unwrap();
    let name = std::env::var("TLS_NAME").unwrap_or("localhost".into());
    let roots = std::env::var("TLS_ROOTS").map(|f| std::fs::read(f).unwrap());
    let stream = std::net::TcpStream::connect(&address).unwrap();
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
        .to_le_bytes();
    let mut random = crate::Random::new(&seed);
    let trust = crate::tls::Trust {
        roots: roots.as_deref().unwrap_or(&[]),
        now: Some(now_utc()),
        check: roots.is_ok(),
    };
    let start = std::time::Instant::now();
    let mut tls = crate::tls::Tls::connect(Std(stream), &name, &mut random, trust).unwrap();
    println!("handshake: {:?}", start.elapsed());
    let request = format!("GET / HTTP/1.1\r\nHost: {name}\r\nConnection: close\r\n\r\n");
    tls.write(request.as_bytes()).unwrap();
    let mut all = Vec::new();
    let mut buffer = [0u8; 4096];
    loop {
        let got = tls.read(&mut buffer).unwrap();
        if got == 0 {
            break;
        }
        all.extend_from_slice(&buffer[..got]);
    }
    println!("{}", String::from_utf8_lossy(&all[..all.len().min(200)]));
    assert!(all.starts_with(b"HTTP/1."));
}

/// Now as YYYYMMDDHHMMSS in UTC.
fn now_utc() -> u64 {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let (days, rest) = ((seconds / 86400) as i64, seconds % 86400);
    // Days to a date (H. Hinnant's algorithm).
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let date = (year * 10000 + month * 100 + day) as u64;
    date * 1_000_000 + rest / 3600 * 10000 + rest % 3600 / 60 * 100 + rest % 60
}

#[test]
fn sha384_and_sha512() {
    use crate::sha512::Hash;
    assert_eq!(
        Hash::Sha512.of(&[b"abc"]),
        hex::<64>(
            "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a
             2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"
        )
    );
    assert_eq!(
        Hash::Sha384.of(&[b"a", b"bc"])[..48],
        hex::<48>(
            "cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed
             8086072ba1e7cc2358baeca134c825a7"
        )
    );
    let long = [b'q'; 300];
    assert_eq!(
        Hash::Sha512.of(&[&long]),
        Hash::Sha512.of(&[&long[..111], &long[111..]])
    );
}

#[test]
fn curves() {
    use crate::bignum::Big;
    use crate::ecc::{Curve, Field};
    for curve in [Curve::P256, Curve::P384] {
        let field = Field::new(curve).unwrap();
        assert!(field.on_curve(&field.g));
        // n·G is the point at infinity, (n−1)·G is −G with the same x.
        let none = field.twice_mul(&field.n.n, &field.g, &Big::ZERO, &field.g);
        assert!(Field::is_infinity(&none));
        let mut less = field.n.n;
        less.0[0] -= 1;
        let minus = field.twice_mul(&less, &field.g, &Big::ZERO, &field.g);
        assert!(field.affine_x(&minus) == field.affine_x(&field.g));
        // 2·G + 3·G = 5·G.
        let five = field.twice_mul(&Big::small(2), &field.g, &Big::small(3), &field.g);
        let again = field.twice_mul(&Big::small(5), &field.g, &Big::ZERO, &field.g);
        assert!(field.affine_x(&five) == field.affine_x(&again));
    }
}

#[test]
fn big_numbers() {
    use crate::bignum::{Big, Modulus};
    // 4^13 mod 497 = 445.
    let m = Modulus::new(&Big::small(497)).unwrap();
    let out = m.from(&m.pow(&m.to(&Big::small(4)), &Big::small(13)));
    assert!(out == Big::small(445));
    // 1/3 mod 7 = 5.
    let m = Modulus::new(&Big::small(7)).unwrap();
    assert!(m.from(&m.invert(&m.to(&Big::small(3)))) == Big::small(5));
}
