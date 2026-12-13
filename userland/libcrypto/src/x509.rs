//! Certificates (X.509, RFC 5280): reading the parts that matter, checking signatures, the
//! chain up to a trusted root, the dates and the name of the server.

use crate::ecc::{self, Curve};
use crate::rsa;
use crate::sha512::Hash;

/// One element of DER: its tag, its content, and all of it.
#[derive(Clone, Copy)]
pub struct Der<'a> {
    data: &'a [u8],
}

impl<'a> Der<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data }
    }

    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    /// The next element: (tag, content, whole element).
    pub fn element(&mut self) -> Option<(u8, &'a [u8], &'a [u8])> {
        let tag = *self.data.first()?;
        let first = usize::from(*self.data.get(1)?);
        let (len, head) = match first {
            0..=0x7F => (first, 2),
            0x81..=0x83 => {
                let count = first - 0x80;
                let bytes = self.data.get(2..2 + count)?;
                (
                    bytes.iter().fold(0, |v, b| v << 8 | usize::from(*b)),
                    2 + count,
                )
            }
            _ => return None,
        };
        let whole = self.data.get(..head + len)?;
        self.data = &self.data[head + len..];
        Some((tag, &whole[head..], whole))
    }

    /// The content of the next element if it has this tag.
    pub fn expect(&mut self, tag: u8) -> Option<&'a [u8]> {
        let (found, content, _) = self.element()?;
        (found == tag).then_some(content)
    }
}

const SEQUENCE: u8 = 0x30;
const OID: u8 = 0x06;
const INTEGER: u8 = 0x02;
const BIT_STRING: u8 = 0x03;
const OCTET_STRING: u8 = 0x04;
const BOOLEAN: u8 = 0x01;

const RSA_KEY: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01];
const EC_KEY: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01];
const P256: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07];
const P384: &[u8] = &[0x2b, 0x81, 0x04, 0x00, 0x22];
const NAMES: &[u8] = &[0x55, 0x1d, 0x11];
const BASIC: &[u8] = &[0x55, 0x1d, 0x13];

/// A public key.
#[derive(Clone, Copy)]
pub enum Key<'a> {
    Rsa { n: &'a [u8], e: &'a [u8] },
    Ec { curve: Curve, point: &'a [u8] },
    Other,
}

/// How something is signed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scheme {
    Pkcs1(Hash),
    Pss(Hash),
    Ecdsa(Hash),
}

impl Scheme {
    /// From the OID of the signature of a certificate.
    fn of_certificate(oid: &[u8]) -> Option<Scheme> {
        let rsa = [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01];
        let ecdsa = [0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03];
        let hash = |last: u8, base: u8| match last.wrapping_sub(base) {
            0 => Some(Hash::Sha256),
            1 => Some(Hash::Sha384),
            2 => Some(Hash::Sha512),
            _ => None,
        };
        match oid.split_last()? {
            (last, rest) if rest == rsa => hash(*last, 0x0b).map(Scheme::Pkcs1),
            (last, rest) if rest == ecdsa => hash(*last, 2).map(Scheme::Ecdsa),
            _ => None,
        }
    }

    /// From the number of a signature in TLS 1.3 (CertificateVerify).
    pub fn of_tls(number: u16) -> Option<Scheme> {
        match number {
            0x0403 => Some(Scheme::Ecdsa(Hash::Sha256)),
            0x0503 => Some(Scheme::Ecdsa(Hash::Sha384)),
            0x0804 => Some(Scheme::Pss(Hash::Sha256)),
            0x0805 => Some(Scheme::Pss(Hash::Sha384)),
            0x0806 => Some(Scheme::Pss(Hash::Sha512)),
            _ => None,
        }
    }

    fn hash(self) -> Hash {
        match self {
            Scheme::Pkcs1(hash) | Scheme::Pss(hash) | Scheme::Ecdsa(hash) => hash,
        }
    }
}

/// Whether `signature` signs the parts of a message, one after another, with `key`.
pub fn verify(key: &Key, scheme: Scheme, message: &[&[u8]], signature: &[u8]) -> bool {
    let hash = scheme.hash();
    let digest = hash.of(message);
    let digest = &digest[..hash.size()];
    match (key, scheme) {
        (Key::Rsa { n, e }, Scheme::Pkcs1(hash)) => {
            rsa::verify_pkcs1(n, e, signature, hash, digest)
        }
        (Key::Rsa { n, e }, Scheme::Pss(hash)) => rsa::verify_pss(n, e, signature, hash, digest),
        (Key::Ec { curve, point }, Scheme::Ecdsa(_)) => {
            let mut parts = Der::new(signature);
            let Some(inner) = parts.expect(SEQUENCE) else {
                return false;
            };
            let mut inner = Der::new(inner);
            match (inner.expect(INTEGER), inner.expect(INTEGER)) {
                (Some(r), Some(s)) => ecc::verify(*curve, point, digest, r, s),
                _ => false,
            }
        }
        _ => false,
    }
}

/// Without the zero in front that DER puts before numbers with the highest bit set.
fn unsigned(number: &[u8]) -> &[u8] {
    let start = number.iter().position(|b| *b != 0).unwrap_or(number.len());
    &number[start..]
}

/// The parts of a certificate.
#[derive(Clone, Copy)]
pub struct Certificate<'a> {
    pub der: &'a [u8],
    tbs: &'a [u8],
    scheme: Option<Scheme>,
    signature: &'a [u8],
    pub issuer: &'a [u8],
    pub subject: &'a [u8],
    /// YYYYMMDDHHMMSS.
    pub not_before: u64,
    pub not_after: u64,
    pub key: Key<'a>,
    pub authority: bool,
    /// The content of subjectAltName.
    names: &'a [u8],
}

/// A time of a certificate as the number YYYYMMDDHHMMSS.
fn time(tag: u8, text: &[u8]) -> Option<u64> {
    let digits = text.strip_suffix(b"Z")?;
    let mut value = 0u64;
    for digit in digits {
        value = value * 10 + u64::from(digit.checked_sub(b'0').filter(|d| *d < 10)?);
    }
    match (tag, digits.len()) {
        (0x17, 12) => {
            let century: u64 = if value / 10_000_000_000 >= 50 { 19 } else { 20 };
            Some(century * 1_000_000_000_000 + value)
        }
        (0x18, 14) => Some(value),
        _ => None,
    }
}

impl<'a> Certificate<'a> {
    pub fn parse(der: &'a [u8]) -> Option<Self> {
        let mut outer = Der::new(der);
        let mut parts = Der::new(outer.expect(SEQUENCE)?);
        let (_, tbs_content, tbs) = parts.element()?;
        let mut algorithm = Der::new(parts.expect(SEQUENCE)?);
        let scheme = Scheme::of_certificate(algorithm.expect(OID)?);
        let signature = parts.expect(BIT_STRING)?.get(1..)?;

        let mut fields = Der::new(tbs_content);
        let (mut tag, mut content, _) = fields.element()?;
        if tag == 0xA0 {
            (tag, content, _) = fields.element()?;
        }
        let _serial = (tag == INTEGER).then_some(content)?;
        fields.expect(SEQUENCE)?;
        let (_, _, issuer) = fields.element()?;
        let mut validity = Der::new(fields.expect(SEQUENCE)?);
        let (tag, text, _) = validity.element()?;
        let not_before = time(tag, text)?;
        let (tag, text, _) = validity.element()?;
        let not_after = time(tag, text)?;
        let (_, _, subject) = fields.element()?;
        let mut info = Der::new(fields.expect(SEQUENCE)?);
        let mut algorithm = Der::new(info.expect(SEQUENCE)?);
        let kind = algorithm.expect(OID)?;
        let bits = info.expect(BIT_STRING)?.get(1..)?;
        let key = if kind == RSA_KEY {
            let mut numbers = Der::new(Der::new(bits).expect(SEQUENCE)?);
            let n = unsigned(numbers.expect(INTEGER)?);
            let e = unsigned(numbers.expect(INTEGER)?);
            Key::Rsa { n, e }
        } else if kind == EC_KEY {
            match algorithm.expect(OID) {
                Some(P256) => Key::Ec {
                    curve: Curve::P256,
                    point: bits,
                },
                Some(P384) => Key::Ec {
                    curve: Curve::P384,
                    point: bits,
                },
                _ => Key::Other,
            }
        } else {
            Key::Other
        };
        let (mut authority, mut names) = (false, &[][..]);
        while let Some((tag, content, _)) = fields.element() {
            if tag != 0xA3 {
                continue;
            }
            let mut list = Der::new(Der::new(content).expect(SEQUENCE)?);
            while let Some(extension) = list.expect(SEQUENCE) {
                let mut extension = Der::new(extension);
                let id = extension.expect(OID)?;
                let (mut tag, mut value, _) = extension.element()?;
                if tag == BOOLEAN {
                    (tag, value, _) = extension.element()?;
                }
                if tag != OCTET_STRING {
                    continue;
                }
                if id == NAMES {
                    names = Der::new(value).expect(SEQUENCE)?;
                } else if id == BASIC {
                    let mut basic = Der::new(Der::new(value).expect(SEQUENCE)?);
                    authority = basic
                        .element()
                        .is_some_and(|(tag, v, _)| tag == BOOLEAN && v == [0xFF]);
                }
            }
        }
        Some(Self {
            der,
            tbs,
            scheme,
            signature,
            issuer,
            subject,
            not_before,
            not_after,
            key,
            authority,
            names,
        })
    }

    /// Whether `issuer` has signed this certificate.
    pub fn signed_by(&self, issuer: &Certificate) -> bool {
        self.issuer == issuer.subject
            && self
                .scheme
                .is_some_and(|scheme| verify(&issuer.key, scheme, &[self.tbs], self.signature))
    }

    /// Whether the certificate names this server (a name or four numbers).
    pub fn names(&self, host: &str) -> bool {
        let address = parse_ip(host);
        let mut names = Der::new(self.names);
        while let Some((tag, value, _)) = names.element() {
            match (tag, address) {
                (0x82, None) => {
                    if core::str::from_utf8(value).is_ok_and(|name| name_matches(name, host)) {
                        return true;
                    }
                }
                (0x87, Some(address)) if value == address => return true,
                _ => {}
            }
        }
        false
    }

    pub fn valid_at(&self, now: u64) -> bool {
        self.not_before <= now && now <= self.not_after
    }
}

fn parse_ip(host: &str) -> Option<[u8; 4]> {
    let mut out = [0u8; 4];
    let mut parts = host.split('.');
    for byte in &mut out {
        *byte = parts.next()?.parse().ok()?;
    }
    parts.next().is_none().then_some(out)
}

/// A name of a certificate, perhaps with `*.` in front, against the name of the server.
fn name_matches(pattern: &str, host: &str) -> bool {
    let host = host.trim_end_matches('.');
    if let Some(rest) = pattern.strip_prefix("*.") {
        // The star stands for exactly one whole label.
        return host
            .split_once('.')
            .is_some_and(|(first, tail)| !first.is_empty() && tail.eq_ignore_ascii_case(rest));
    }
    pattern.eq_ignore_ascii_case(host)
}

/// Why a server was not trusted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    /// The server has sent no certificate, or one that cannot be read.
    Unreadable,
    /// The certificate is for another name.
    WrongName,
    /// Too old or not yet valid.
    Expired,
    /// No trusted root has signed the chain.
    UnknownIssuer,
    /// The proof that the server has the key is wrong.
    BadSignature,
    /// No root certificates were given.
    NoRoots,
}

/// Root certificates one after another in DER.
pub fn roots(all: &[u8]) -> impl Iterator<Item = Certificate<'_>> {
    let mut rest = Der::new(all);
    core::iter::from_fn(move || {
        loop {
            let (_, _, whole) = rest.element()?;
            if let Some(certificate) = Certificate::parse(whole) {
                return Some(certificate);
            }
        }
    })
}

/// Checks the chain that a server has sent, the leaf first. `now` is YYYYMMDDHHMMSS, if known.
pub fn check_chain(
    chain: &[Certificate],
    host: &str,
    roots_der: &[u8],
    now: Option<u64>,
) -> Result<(), Problem> {
    let leaf = chain.first().ok_or(Problem::Unreadable)?;
    if roots_der.is_empty() {
        return Err(Problem::NoRoots);
    }
    if !leaf.names(host) {
        return Err(Problem::WrongName);
    }
    let mut current = *leaf;
    for _ in 0..8 {
        if now.is_some_and(|now| !current.valid_at(now)) {
            return Err(Problem::Expired);
        }
        let trusted = |root: &Certificate| root.der == current.der || current.signed_by(root);
        if roots(roots_der).any(|root| trusted(&root)) {
            return Ok(());
        }
        let next = chain[1..]
            .iter()
            .find(|issuer| issuer.authority && current.signed_by(issuer));
        match next {
            Some(issuer) if issuer.der != current.der => current = *issuer,
            _ => return Err(Problem::UnknownIssuer),
        }
    }
    Err(Problem::UnknownIssuer)
}
