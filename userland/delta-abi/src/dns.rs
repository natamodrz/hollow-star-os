//! DNS messages (RFC 1035) for the resolver of `libdelta::net` (Standard edition): one question
//! for an IPv4 address, and the first address in the answer.

/// Writes a question for the A record of `name` into `out` and returns its length, or `None` if
/// the name is not valid.
pub fn question(id: u16, name: &str, out: &mut [u8; 300]) -> Option<usize> {
    let name = name.trim_end_matches('.');
    if name.is_empty() || name.len() > 253 {
        return None;
    }
    out[..12].fill(0);
    out[..2].copy_from_slice(&id.to_be_bytes());
    // A normal question that the server may pass on (recursion desired); one question.
    out[2] = 1;
    out[5] = 1;
    let mut at = 12;
    for label in name.split('.') {
        if label.is_empty() || label.len() > 63 {
            return None;
        }
        out[at] = label.len() as u8;
        out[at + 1..at + 1 + label.len()].copy_from_slice(label.as_bytes());
        at += 1 + label.len();
    }
    // End of the name, type A, class IN.
    out[at..at + 5].copy_from_slice(&[0, 0, 1, 0, 1]);
    Some(at + 5)
}

/// Why an answer has no address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// Not an answer to our question.
    Foreign,
    /// The name does not exist, or has no IPv4 address.
    NoName,
    /// The server failed.
    Server,
}

/// The first IPv4 address in the answer to question `id`.
pub fn answer(id: u16, message: &[u8]) -> Result<[u8; 4], Failure> {
    if message.len() < 12 || u16::from_be_bytes([message[0], message[1]]) != id {
        return Err(Failure::Foreign);
    }
    if message[2] & 0x80 == 0 {
        return Err(Failure::Foreign);
    }
    match message[3] & 0xF {
        0 => {}
        3 => return Err(Failure::NoName),
        _ => return Err(Failure::Server),
    }
    let questions = u16::from_be_bytes([message[4], message[5]]);
    let answers = u16::from_be_bytes([message[6], message[7]]);
    let mut at = 12;
    for _ in 0..questions {
        at = skip_name(message, at).ok_or(Failure::Server)? + 4;
    }
    for _ in 0..answers {
        at = skip_name(message, at).ok_or(Failure::Server)?;
        let field = message.get(at..at + 10).ok_or(Failure::Server)?;
        let kind = u16::from_be_bytes([field[0], field[1]]);
        let size = usize::from(u16::from_be_bytes([field[8], field[9]]));
        let data = message
            .get(at + 10..at + 10 + size)
            .ok_or(Failure::Server)?;
        if kind == 1 && size == 4 {
            return Ok([data[0], data[1], data[2], data[3]]);
        }
        // CNAME and others: the A record follows.
        at += 10 + size;
    }
    Err(Failure::NoName)
}

/// Skips a name, which may end with a pointer.
fn skip_name(message: &[u8], mut at: usize) -> Option<usize> {
    loop {
        let len = *message.get(at)?;
        if len == 0 {
            return Some(at + 1);
        }
        if len & 0xC0 == 0xC0 {
            return Some(at + 2);
        }
        at += 1 + usize::from(len);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn question_and_answer() {
        let mut out = [0; 300];
        let len = question(0x1234, "www.example.org", &mut out).unwrap();
        assert_eq!(&out[12..16], b"\x03www");
        assert_eq!(&out[len - 5..len], &[0, 0, 1, 0, 1]);
        // The server's answer: the question, a CNAME, then an A record, with name pointers.
        let mut reply = out[..len].to_vec();
        reply[2] = 0x81;
        reply[3] = 0x80;
        reply[7] = 2;
        reply.extend_from_slice(&[0xC0, 12, 0, 5, 0, 1, 0, 0, 0, 60, 0, 2, 0xC0, 16]);
        reply.extend_from_slice(&[0xC0, 16, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 93, 184, 215, 14]);
        assert_eq!(answer(0x1234, &reply), Ok([93, 184, 215, 14]));
        assert_eq!(answer(0x1235, &reply), Err(Failure::Foreign));
        reply[3] = 0x83;
        assert_eq!(answer(0x1234, &reply), Err(Failure::NoName));
        assert_eq!(question(1, "bad..name", &mut out), None);
    }
}
