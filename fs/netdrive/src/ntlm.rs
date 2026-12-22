//! Login with a name and a password on Windows file servers: NTLMv2 (MS-NLMP) inside SPNEGO
//! (RFC 4178). The password itself is never sent.

use delta_abi::errno;
use libcrypto::legacy::{hmac_md5, md4};

use crate::Result;

const SIGNATURE: &[u8; 8] = b"NTLMSSP\0";
/// Unicode, target, signing, NTLM, always sign, extended security, target information, 128 bits.
const FLAGS: u32 = 0x2088_8215;
/// Length of the fixed part of the last message.
const HEAD: usize = 72;
const MOST_INFO: usize = 1024;

/// Bytes that are written one after another into memory of a fixed size.
pub struct Writer<'a> {
    pub bytes: &'a mut [u8],
    pub len: usize,
}

impl<'a> Writer<'a> {
    pub fn new(bytes: &'a mut [u8]) -> Self {
        Self { bytes, len: 0 }
    }

    pub fn put(&mut self, data: &[u8]) -> Result<()> {
        let end = self.len + data.len();
        let place = self.bytes.get_mut(self.len..end).ok_or(errno::EINVAL)?;
        place.copy_from_slice(data);
        self.len = end;
        Ok(())
    }

    pub fn put16(&mut self, value: u16) -> Result<()> {
        self.put(&value.to_le_bytes())
    }

    pub fn put32(&mut self, value: u32) -> Result<()> {
        self.put(&value.to_le_bytes())
    }

    pub fn put64(&mut self, value: u64) -> Result<()> {
        self.put(&value.to_le_bytes())
    }

    /// The text as Windows writes it. Returns how many bytes it has.
    pub fn utf16(&mut self, text: impl Iterator<Item = char>) -> Result<usize> {
        let start = self.len;
        for character in text {
            for unit in character.encode_utf16(&mut [0; 2]) {
                self.put(&unit.to_le_bytes())?;
            }
        }
        Ok(self.len - start)
    }

    /// Puts an ASN.1 header in front of everything from `start` on.
    fn wrap(&mut self, start: usize, tag: u8) -> Result<()> {
        let len = self.len - start;
        let long = [tag, 0x82, (len >> 8) as u8, len as u8];
        let short = [tag, len as u8];
        let middle = [tag, 0x81, len as u8];
        let head: &[u8] = match len {
            0..0x80 => &short,
            0x80..0x100 => &middle,
            0x100..0x1_0000 => &long,
            _ => return Err(errno::EINVAL),
        };
        let end = self.len + head.len();
        if end > self.bytes.len() {
            return Err(errno::EINVAL);
        }
        self.bytes.copy_within(start..self.len, start + head.len());
        self.bytes[start..start + head.len()].copy_from_slice(head);
        self.len = end;
        Ok(())
    }
}

fn number<const N: usize>(data: &[u8], at: usize) -> Result<[u8; N]> {
    let part = data.get(at..at + N).ok_or(errno::EIO)?;
    part.try_into().map_err(|_| errno::EIO)
}

/// The first message, which offers NTLM.
pub fn hello(out: &mut Writer) -> Result<()> {
    let start = out.len;
    out.put(SIGNATURE)?;
    out.put32(1)?;
    out.put32(FLAGS)?;
    out.put(&[0; 16])?;
    out.wrap(start, 0x04)?;
    out.wrap(start, 0xa2)?;
    let token = out.len;
    // The only mechanism: NTLM.
    out.put(&[0x2b, 0x06, 0x01, 0x04, 0x01, 0x82, 0x37, 0x02, 0x02, 0x0a])?;
    out.wrap(token, 0x06)?;
    out.wrap(token, 0x30)?;
    out.wrap(token, 0xa0)?;
    // The list of mechanisms comes first.
    out.bytes[start..out.len].rotate_left(token - start);
    out.wrap(start, 0x30)?;
    out.wrap(start, 0xa0)?;
    // SPNEGO.
    let end = out.len;
    out.put(&[0x06, 0x06, 0x2b, 0x06, 0x01, 0x05, 0x05, 0x02])?;
    out.bytes[start..out.len].rotate_right(out.len - end);
    out.wrap(start, 0x60)
}

/// Who logs in, and what must not repeat.
pub struct Login<'a> {
    /// Also `domain/name`.
    pub user: &'a str,
    pub password: &'a str,
    pub random: [u8; 8],
    /// Now, if the server does not tell the time.
    pub date: u64,
}

/// The proof that the password is known, and the key that signs messages from now on.
pub(crate) fn prove(
    key: &[u8; 16],
    challenge: &[u8; 8],
    login: &Login,
    info: &[u8],
) -> ([u8; 16], [u8; 28], [u8; 16]) {
    let mut time = login.date.to_le_bytes();
    // The information is a list of kind, length and value; kind 7 is the time.
    let mut at = 0;
    while let (Ok(kind), Ok(len)) = (number(info, at), number(info, at + 2)) {
        let len = usize::from(u16::from_le_bytes(len));
        match u16::from_le_bytes(kind) {
            0 => break,
            7 => time = number(info, at + 4).unwrap_or(time),
            _ => {}
        }
        at += 4 + len;
    }
    let mut head = [0; 28];
    head[..2].copy_from_slice(&[1, 1]);
    head[8..16].copy_from_slice(&time);
    head[16..24].copy_from_slice(&login.random);
    let proof = hmac_md5(key, &[challenge, &head, info, &[0; 4]]);
    (proof, head, hmac_md5(key, &[&proof]))
}

/// The key made from the name and the password.
pub(crate) fn user_key(domain: &str, user: &str, password: &str) -> Result<[u8; 16]> {
    let mut memory = [0; 512];
    let mut text = Writer::new(&mut memory);
    text.utf16(password.chars())?;
    let hash = md4(&text.bytes[..text.len]);
    text.len = 0;
    text.utf16(user.chars().flat_map(char::to_uppercase))?;
    text.utf16(domain.chars())?;
    let key = hmac_md5(&hash, &[&text.bytes[..text.len]]);
    memory.fill(0);
    Ok(key)
}

/// Answers the server's challenge in `question`. Returns the key for signatures.
pub fn answer(question: &[u8], login: &Login, out: &mut Writer) -> Result<[u8; 16]> {
    let start = question.windows(8).position(|part| part == SIGNATURE);
    let question = &question[start.ok_or(errno::EPROTONOSUPPORT)?..];
    if number(question, 8)? != 2u32.to_le_bytes() {
        return Err(errno::EPROTONOSUPPORT);
    }
    let challenge = number::<8>(question, 24)?;
    let len = usize::from(u16::from_le_bytes(number(question, 40)?));
    let at = u32::from_le_bytes(number(question, 44)?) as usize;
    let info = question.get(at..).and_then(|rest| rest.get(..len));
    let info = info.filter(|info| info.len() <= MOST_INFO);
    let info = info.ok_or(errno::EPROTONOSUPPORT)?;

    let (domain, user) = login.user.split_once('/').unwrap_or(("", login.user));
    let key = user_key(domain, user, login.password)?;
    let (proof, head, session) = prove(&key, &challenge, login, info);

    let start = out.len;
    out.put(&[0; HEAD])?;
    let mut fields = [(0usize, 0usize); 5];
    let mut place =
        |field: usize, from: usize, to: usize| fields[field] = (from - start, to - from);
    // An old answer (LM), which nobody needs any more.
    let mut from = out.len;
    out.put(&[0; 24])?;
    place(0, from, out.len);
    from = out.len;
    for part in [&proof[..], &head, info, &[0; 4]] {
        out.put(part)?;
    }
    place(1, from, out.len);
    from = out.len;
    // Text starts at an even place.
    if (from - start) % 2 == 1 {
        out.put(&[0])?;
        from += 1;
    }
    out.utf16(domain.chars())?;
    place(2, from, out.len);
    from = out.len;
    out.utf16(user.chars())?;
    place(3, from, out.len);
    from = out.len;
    out.utf16("HOLLOWSTAR".chars())?;
    place(4, from, out.len);

    let message = &mut out.bytes[start..out.len];
    message[..8].copy_from_slice(SIGNATURE);
    message[8..12].copy_from_slice(&3u32.to_le_bytes());
    for (field, (at, len)) in fields.into_iter().enumerate() {
        let place = &mut message[12 + 8 * field..][..8];
        place[..2].copy_from_slice(&(len as u16).to_le_bytes());
        place[2..4].copy_from_slice(&(len as u16).to_le_bytes());
        place[4..].copy_from_slice(&(at as u32).to_le_bytes());
    }
    message[60..64].copy_from_slice(&FLAGS.to_le_bytes());
    for tag in [0x04, 0xa2, 0x30, 0xa1] {
        out.wrap(start, tag)?;
    }
    Ok(session)
}
