//! TLS 1.3 client (RFC 8446) for HTTPS, without a heap: X25519 for the keys and
//! TLS_CHACHA20_POLY1305_SHA256 for the records.
//!
//! The server proves who it is with its certificates: [`Trust`] gives the root certificates and
//! the time, and [`crate::x509::check_chain`] checks the chain, the dates and the name. The key
//! of the certificate must sign the handshake (CertificateVerify).

use crate::chacha::{self, NONCE, TAG};
use crate::hash::{DIGEST, Hmac, Sha256, hkdf_expand, hkdf_extract, sha256};
use crate::x509::{self, Certificate, Problem, Scheme};
use crate::x25519::{public_key, x25519};
use crate::{Random, same};

/// Largest content of one record, and room for its header, type, padding and tag.
const MAX_PLAIN: usize = 1 << 14;
const RECORD: usize = 5 + MAX_PLAIN + 256;
/// Handshake messages other than certificates longer than this are only hashed, not kept.
const KEPT: usize = 2048;
/// The largest message with certificates that can be checked.
const CHAIN: usize = 16 * 1024;
/// The most certificates in a chain.
const MOST_CERTIFICATES: usize = 8;
/// Pieces of data that [`Tls::write`] puts into one record.
const PIECE: usize = 2048;

const HANDSHAKE: u8 = 22;
const APPLICATION: u8 = 23;
const ALERT: u8 = 21;
const CHANGE_CIPHER: u8 = 20;

const CHACHA_SUITE: u16 = 0x1303;
const X25519_GROUP: u16 = 0x001D;
/// The random value of a server that asks for another key (HelloRetryRequest).
const RETRY: [u8; 32] = [
    0xCF, 0x21, 0xAD, 0x74, 0xE5, 0x9A, 0x61, 0x11, 0xBE, 0x1D, 0x8C, 0x02, 0x1E, 0x65, 0xB8, 0x91,
    0xC2, 0xA2, 0x11, 0x16, 0x7A, 0xBB, 0x8C, 0x5E, 0x07, 0x9E, 0x09, 0xE2, 0xC8, 0xA8, 0x33, 0x9C,
];

/// What carries the bytes, usually a TCP connection.
pub trait Wire {
    /// Sends everything.
    fn send(&mut self, data: &[u8]) -> Result<(), Error>;
    /// Receives at least one byte, or 0 when the other side has closed the connection.
    fn recv(&mut self, out: &mut [u8]) -> Result<usize, Error>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// The connection below failed.
    Wire,
    /// The connection ended in the middle.
    Closed,
    /// The server has ended the connection with this alert (RFC 8446, 6).
    Alert(u8),
    /// The server has sent something that TLS 1.3 does not allow, or a record was changed.
    Protocol,
    /// The server wants what this client cannot do: another cipher or group of keys.
    Unsupported,
    /// The server could not prove that it is the one asked for.
    Certificate(Problem),
}

/// Whom to believe.
#[derive(Clone, Copy)]
pub struct Trust<'a> {
    /// Root certificates one after another in DER.
    pub roots: &'a [u8],
    /// Now as YYYYMMDDHHMMSS (UTC), if the clock is known.
    pub now: Option<u64>,
    /// `false` accepts any server; the connection is then still encrypted, but a machine in the
    /// middle is not noticed.
    pub check: bool,
}

/// Key, IV and number of the next record of one direction.
struct Keys {
    key: [u8; 32],
    iv: [u8; NONCE],
    sequence: u64,
}

impl Keys {
    fn from(secret: &[u8; DIGEST]) -> Self {
        let mut key = [0; 32];
        let mut iv = [0; NONCE];
        expand_label(secret, b"key", b"", &mut key);
        expand_label(secret, b"iv", b"", &mut iv);
        Self {
            key,
            iv,
            sequence: 0,
        }
    }

    fn nonce(&mut self) -> [u8; NONCE] {
        let mut nonce = self.iv;
        for (byte, number) in nonce[4..].iter_mut().zip(self.sequence.to_be_bytes()) {
            *byte ^= number;
        }
        self.sequence += 1;
        nonce
    }
}

/// HKDF-Expand-Label of TLS 1.3.
pub fn expand_label(secret: &[u8; DIGEST], label: &[u8], context: &[u8], out: &mut [u8]) {
    let mut info = [0u8; 2 + 1 + 6 + 32 + 1 + DIGEST];
    let mut len = 0;
    let mut put = |bytes: &[u8]| {
        info[len..len + bytes.len()].copy_from_slice(bytes);
        len += bytes.len();
    };
    put(&(out.len() as u16).to_be_bytes());
    put(&[6 + label.len() as u8]);
    put(b"tls13 ");
    put(label);
    put(&[context.len() as u8]);
    put(context);
    hkdf_expand(secret, &info[..len], out);
}

/// Derive-Secret of TLS 1.3, with the hash of the messages so far.
pub fn derive_secret(secret: &[u8; DIGEST], label: &[u8], hash: &[u8; DIGEST]) -> [u8; DIGEST] {
    let mut out = [0; DIGEST];
    expand_label(secret, label, hash, &mut out);
    out
}

/// The proof of a side that it has seen the same handshake.
fn finished(secret: &[u8; DIGEST], hash: &[u8; DIGEST]) -> [u8; DIGEST] {
    let mut key = [0; DIGEST];
    expand_label(secret, b"finished", b"", &mut key);
    let mut mac = Hmac::new(&key);
    mac.update(hash);
    mac.finish()
}

pub struct Tls<W: Wire> {
    wire: W,
    record: [u8; RECORD],
    /// Bytes of [`Self::record`] that were received.
    filled: usize,
    /// Content of the last record that was not used yet.
    start: usize,
    end: usize,
    /// Content type of the last record.
    kind: u8,
    read: Keys,
    write: Keys,
    /// After the handshake.
    encrypted: bool,
    closed: bool,
}

impl<W: Wire> Tls<W> {
    /// Makes a secure connection to `host` over `wire`.
    pub fn connect(wire: W, host: &str, random: &mut Random, trust: Trust) -> Result<Self, Error> {
        let mut tls = Self {
            wire,
            record: [0; RECORD],
            filled: 0,
            start: 0,
            end: 0,
            kind: 0,
            read: Keys::from(&[0; DIGEST]),
            write: Keys::from(&[0; DIGEST]),
            encrypted: false,
            closed: false,
        };
        let mut secret = [0u8; 32];
        random.fill(&mut secret);
        let mut transcript = Sha256::new();
        let mut hello = [0u8; 512];
        let len = client_hello(&mut hello, host, &public_key(&secret), random)?;
        transcript.update(&hello[..len]);
        tls.send_record(HANDSHAKE, &hello[..len])?;

        // ServerHello: the key of the server.
        let mut message = [0u8; KEPT];
        let (kind, len, _) = tls.message(&mut message, &mut transcript)?;
        if kind != 2 {
            return Err(Error::Protocol);
        }
        let shared = x25519(&secret, &server_key(&message[..len])?);
        if shared == [0; 32] {
            return Err(Error::Protocol);
        }
        let zeros = [0u8; DIGEST];
        let early = hkdf_extract(&zeros, &zeros);
        let derived = derive_secret(&early, b"derived", &sha256(b""));
        let handshake = hkdf_extract(&derived, &shared);
        let hash = transcript.clone().finish();
        let client_handshake = derive_secret(&handshake, b"c hs traffic", &hash);
        let server_handshake = derive_secret(&handshake, b"s hs traffic", &hash);
        tls.read = Keys::from(&server_handshake);
        tls.write = Keys::from(&client_handshake);
        tls.encrypted = true;

        // Encrypted extensions, certificate and its proof, then Finished.
        let mut chain = [0u8; CHAIN];
        let mut chain_len = None;
        let mut proven = false;
        loop {
            let (kind, len, before) = match chain_len {
                None => tls.message(&mut chain, &mut transcript)?,
                Some(_) => tls.message(&mut message, &mut transcript)?,
            };
            match kind {
                8 => {}
                11 if chain_len.is_none() => {
                    if len == 0 && trust.check {
                        return Err(Error::Certificate(Problem::Unreadable));
                    }
                    chain_len = Some(len);
                }
                15 if !trust.check => proven = true,
                15 => {
                    let chain = &chain[..chain_len.ok_or(Error::Protocol)?];
                    check(chain, &message[..len], &before, host, &trust)?;
                    proven = true;
                }
                // A client certificate is not offered.
                13 => return Err(Error::Unsupported),
                20 => {
                    if !proven {
                        return Err(Error::Certificate(Problem::Unreadable));
                    }
                    let wanted = finished(&server_handshake, &before);
                    if len != DIGEST || !same(&message[..len], &wanted) {
                        return Err(Error::Protocol);
                    }
                    break;
                }
                _ => return Err(Error::Protocol),
            }
        }
        let hash = transcript.clone().finish();
        let derived = derive_secret(&handshake, b"derived", &sha256(b""));
        let master = hkdf_extract(&derived, &zeros);
        let client_traffic = derive_secret(&master, b"c ap traffic", &hash);
        let server_traffic = derive_secret(&master, b"s ap traffic", &hash);
        // Some boxes on the way expect this record of TLS 1.2 (RFC 8446, D.4).
        tls.wire.send(&[CHANGE_CIPHER, 3, 3, 0, 1, 1])?;
        let mut done = [0u8; 4 + DIGEST];
        done[..4].copy_from_slice(&[20, 0, 0, DIGEST as u8]);
        done[4..].copy_from_slice(&finished(&client_handshake, &hash));
        tls.send_record(HANDSHAKE, &done)?;
        tls.read = Keys::from(&server_traffic);
        tls.write = Keys::from(&client_traffic);
        Ok(tls)
    }

    /// Sends data.
    pub fn write(&mut self, data: &[u8]) -> Result<(), Error> {
        for piece in data.chunks(PIECE) {
            self.send_record(APPLICATION, piece)?;
        }
        Ok(())
    }

    /// Receives data; 0 when the server has ended the connection.
    pub fn read(&mut self, out: &mut [u8]) -> Result<usize, Error> {
        loop {
            if self.closed {
                return Ok(0);
            }
            if self.start < self.end && self.kind == APPLICATION {
                let count = (self.end - self.start).min(out.len());
                out[..count].copy_from_slice(&self.record[self.start..self.start + count]);
                self.start += count;
                return Ok(count);
            }
            match self.next_record() {
                Ok(()) => {}
                // Many servers end without an alert.
                Err(Error::Closed) => {
                    self.closed = true;
                    return Ok(0);
                }
                Err(error) => return Err(error),
            }
            match self.kind {
                APPLICATION => {}
                // New tickets for later connections, which this client does not keep.
                HANDSHAKE => self.start = self.end,
                _ => return Err(Error::Protocol),
            }
        }
    }

    /// Tells the server that nothing more comes.
    pub fn close(&mut self) {
        let _ = self.send_record(ALERT, &[1, 0]);
    }

    /// Gives back what carries the bytes.
    pub fn into_wire(self) -> W {
        self.wire
    }

    /// Sends one record, encrypted after the ServerHello.
    fn send_record(&mut self, kind: u8, data: &[u8]) -> Result<(), Error> {
        let mut out = [0u8; 5 + PIECE + 1 + TAG];
        if data.len() > PIECE {
            return Err(Error::Protocol);
        }
        if !self.encrypted {
            out[0] = kind;
            out[1..3].copy_from_slice(&[3, 1]);
            out[3..5].copy_from_slice(&(data.len() as u16).to_be_bytes());
            out[5..5 + data.len()].copy_from_slice(data);
            return self.wire.send(&out[..5 + data.len()]);
        }
        let len = data.len() + 1 + TAG;
        out[..3].copy_from_slice(&[APPLICATION, 3, 3]);
        out[3..5].copy_from_slice(&(len as u16).to_be_bytes());
        out[5..5 + data.len()].copy_from_slice(data);
        out[5 + data.len()] = kind;
        let nonce = self.write.nonce();
        let (header, body) = out.split_at_mut(5);
        let tag = chacha::seal(&self.write.key, &nonce, header, &mut body[..data.len() + 1]);
        body[data.len() + 1..data.len() + 1 + TAG].copy_from_slice(&tag);
        self.wire.send(&out[..5 + len])
    }

    /// Receives one whole record into [`Self::record`] and decrypts it.
    fn next_record(&mut self) -> Result<(), Error> {
        // What follows the last record moves to the start.
        let used = self.record_len().filter(|len| *len <= self.filled);
        if let Some(used) = used {
            self.record.copy_within(used..self.filled, 0);
            self.filled -= used;
        }
        self.start = 0;
        self.end = 0;
        loop {
            while self.filled < 5 || self.record_len().is_some_and(|len| self.filled < len) {
                let got = self.wire.recv(&mut self.record[self.filled..])?;
                if got == 0 {
                    return Err(Error::Closed);
                }
                self.filled += got;
            }
            let len = self.record_len().ok_or(Error::Protocol)?;
            let kind = self.record[0];
            if kind == CHANGE_CIPHER {
                self.record.copy_within(len..self.filled, 0);
                self.filled -= len;
                continue;
            }
            if kind == ALERT && !self.encrypted {
                return Err(Error::Alert(self.record[6]));
            }
            if !self.encrypted {
                (self.kind, self.start, self.end) = (kind, 5, len);
                return Ok(());
            }
            if kind != APPLICATION || len < 5 + TAG + 1 {
                return Err(Error::Protocol);
            }
            let nonce = self.read.nonce();
            let (header, body) = self.record.split_at_mut(5);
            let (sealed, rest) = body.split_at_mut(len - 5 - TAG);
            let tag: [u8; TAG] = rest[..TAG].try_into().map_err(|_| Error::Protocol)?;
            if !chacha::open(&self.read.key, &nonce, header, sealed, &tag) {
                return Err(Error::Protocol);
            }
            // The real type is the last byte that is not zero.
            let end = sealed
                .iter()
                .rposition(|b| *b != 0)
                .ok_or(Error::Protocol)?;
            self.kind = sealed[end];
            (self.start, self.end) = (5, 5 + end);
            if self.kind == ALERT {
                let alert = self.record.get(6).copied().unwrap_or(0);
                return match alert {
                    0 => Err(Error::Closed),
                    alert => Err(Error::Alert(alert)),
                };
            }
            return Ok(());
        }
    }

    /// Length of the record at the start of the buffer, with its header.
    fn record_len(&self) -> Option<usize> {
        (self.filled >= 5)
            .then(|| 5 + usize::from(u16::from_be_bytes([self.record[3], self.record[4]])))
            .filter(|len| *len <= RECORD)
    }

    /// The next byte of the handshake.
    fn handshake_bytes(&mut self, out: &mut [u8]) -> Result<(), Error> {
        let mut done = 0;
        while done < out.len() {
            if self.start == self.end {
                self.next_record()?;
                if self.kind != HANDSHAKE {
                    return Err(Error::Protocol);
                }
                continue;
            }
            let count = (self.end - self.start).min(out.len() - done);
            out[done..done + count].copy_from_slice(&self.record[self.start..self.start + count]);
            self.start += count;
            done += count;
        }
        Ok(())
    }

    /// The next handshake message: its type, the length of what was kept in `out` (0 for long
    /// ones), and the hash of the messages before it.
    fn message(
        &mut self,
        out: &mut [u8],
        transcript: &mut Sha256,
    ) -> Result<(u8, usize, [u8; DIGEST]), Error> {
        let before = transcript.clone().finish();
        let mut header = [0u8; 4];
        self.handshake_bytes(&mut header)?;
        transcript.update(&header);
        let len = u32::from_be_bytes([0, header[1], header[2], header[3]]) as usize;
        if len <= out.len() {
            self.handshake_bytes(&mut out[..len])?;
            transcript.update(&out[..len]);
            return Ok((header[0], len, before));
        }
        let mut left = len;
        while left > 0 {
            let count = left.min(out.len());
            self.handshake_bytes(&mut out[..count])?;
            transcript.update(&out[..count]);
            left -= count;
        }
        Ok((header[0], 0, before))
    }
}

/// Checks the certificates of the server (the Certificate message) and that their key has
/// signed the handshake so far (the CertificateVerify message, `before` is the hash before it).
fn check(
    message: &[u8],
    proof: &[u8],
    before: &[u8; DIGEST],
    host: &str,
    trust: &Trust,
) -> Result<(), Error> {
    let unreadable = Error::Certificate(Problem::Unreadable);
    let get = |at: usize, len: usize| message.get(at..at + len).ok_or(unreadable);
    let length = |bytes: &[u8]| bytes.iter().fold(0, |v, b| v << 8 | usize::from(*b));
    let mut at = 1 + usize::from(*message.first().ok_or(unreadable)?);
    let end = at + 3 + length(get(at, 3)?);
    at += 3;
    let mut certificates: [Option<Certificate>; MOST_CERTIFICATES] = [None; MOST_CERTIFICATES];
    let mut count = 0;
    while at < end && count < MOST_CERTIFICATES {
        let len = length(get(at, 3)?);
        certificates[count] = Some(Certificate::parse(get(at + 3, len)?).ok_or(unreadable)?);
        count += 1;
        at += 3 + len;
        at += 2 + length(get(at, 2)?);
    }
    let mut chain = [certificates[0].ok_or(unreadable)?; MOST_CERTIFICATES];
    for (place, certificate) in chain.iter_mut().zip(&certificates[..count]) {
        *place = certificate.ok_or(unreadable)?;
    }
    x509::check_chain(&chain[..count], host, trust.roots, trust.now).map_err(Error::Certificate)?;
    // The signature covers 64 spaces, the context and the hash (RFC 8446, 4.4.3).
    let scheme = proof
        .get(..2)
        .and_then(|n| Scheme::of_tls(u16::from_be_bytes([n[0], n[1]])))
        .ok_or(Error::Certificate(Problem::BadSignature))?;
    let signature = proof.get(4..).ok_or(Error::Protocol)?;
    let context = b"TLS 1.3, server CertificateVerify\0";
    let signed = x509::verify(
        &chain[0].key,
        scheme,
        &[&[0x20; 64], context, before],
        signature,
    );
    match signed {
        true => Ok(()),
        false => Err(Error::Certificate(Problem::BadSignature)),
    }
}

/// Writes the ClientHello and returns its length.
fn client_hello(
    out: &mut [u8; 512],
    host: &str,
    key: &[u8; 32],
    random: &mut Random,
) -> Result<usize, Error> {
    if host.len() > 253 {
        return Err(Error::Unsupported);
    }
    let mut len = 0;
    let mut put = |bytes: &[u8]| {
        out[len..len + bytes.len()].copy_from_slice(bytes);
        len += bytes.len();
    };
    put(&[1, 0, 0, 0]);
    put(&[3, 3]);
    let mut nonce = [0u8; 64];
    random.fill(&mut nonce);
    put(&nonce[..32]);
    put(&[32]);
    put(&nonce[32..]);
    put(&[0, 2]);
    put(&CHACHA_SUITE.to_be_bytes());
    put(&[1, 0]);
    let mut extensions = [0u8; 400];
    let mut size = 0;
    let mut add = |kind: u16, parts: &[&[u8]]| {
        let body: usize = parts.iter().map(|p| p.len()).sum();
        extensions[size..size + 2].copy_from_slice(&kind.to_be_bytes());
        extensions[size + 2..size + 4].copy_from_slice(&(body as u16).to_be_bytes());
        size += 4;
        for part in parts {
            extensions[size..size + part.len()].copy_from_slice(part);
            size += part.len();
        }
    };
    let name = host.as_bytes();
    let list = (name.len() as u16 + 3).to_be_bytes();
    let name_len = (name.len() as u16).to_be_bytes();
    if !name.is_empty() && !name.iter().all(|b| b.is_ascii_digit() || *b == b'.') {
        add(0, &[&list, &[0], &name_len, name]);
    }
    add(10, &[&[0, 2], &X25519_GROUP.to_be_bytes()]);
    // ECDSA P-256 and P-384, RSA-PSS, and RSA PKCS #1 (for certificates only).
    let schemes = [4, 3, 5, 3, 8, 4, 8, 5, 8, 6, 4, 1, 5, 1, 6, 1];
    add(13, &[&(schemes.len() as u16).to_be_bytes(), &schemes]);
    add(43, &[&[2, 3, 4]]);
    add(45, &[&[1, 1]]);
    add(51, &[&[0, 36], &X25519_GROUP.to_be_bytes(), &[0, 32], key]);
    put(&(size as u16).to_be_bytes());
    put(&extensions[..size]);
    let body = (len - 4) as u32;
    out[1..4].copy_from_slice(&body.to_be_bytes()[1..]);
    Ok(len)
}

/// The X25519 key of the server from its ServerHello.
fn server_key(hello: &[u8]) -> Result<[u8; 32], Error> {
    let get = |at: usize, len: usize| hello.get(at..at + len).ok_or(Error::Protocol);
    if get(2, 32)? == RETRY {
        return Err(Error::Unsupported);
    }
    let session = usize::from(get(34, 1)?[0]);
    let mut at = 35 + session;
    if get(at, 2)? != CHACHA_SUITE.to_be_bytes() {
        return Err(Error::Unsupported);
    }
    at += 3;
    let total = usize::from(u16::from_be_bytes(get(at, 2)?.try_into().unwrap_or([0; 2])));
    at += 2;
    let end = at + total;
    let (mut version, mut key) = (false, None);
    while at + 4 <= end {
        let kind = u16::from_be_bytes([hello[at], hello[at + 1]]);
        let len = usize::from(u16::from_be_bytes([hello[at + 2], hello[at + 3]]));
        let body = get(at + 4, len)?;
        match kind {
            43 => version = body == [3, 4],
            51 if body.len() == 36 && body[..4] == [0, 0x1D, 0, 32] => {
                key = body[4..].try_into().ok();
            }
            51 => return Err(Error::Unsupported),
            _ => {}
        }
        at += 4 + len;
    }
    match (version, key) {
        (true, Some(key)) => Ok(key),
        (false, _) => Err(Error::Unsupported),
        _ => Err(Error::Protocol),
    }
}
