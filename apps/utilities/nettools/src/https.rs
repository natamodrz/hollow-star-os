//! HTTP/1.1 over TLS 1.3 from libcrypto, with redirects and chunked bodies. Used by `wget` and
//! by Update, so it needs nothing of either program.

use core::fmt::{self, Write};

use libcrypto::Random;
use libcrypto::tls::{self, Tls, Trust, Wire};
use libdelta::delta_abi::errno;
use libdelta::net::{self, Socket};

/// Root certificates that the system trusts, one after another in DER.
pub const ROOTS: &str = "/system/config/roots.der";

/// What to do about certificates.
#[derive(Clone, Copy)]
pub struct Options<'a> {
    /// `false` with `wget --no-check-certificate`.
    pub check: bool,
    /// File with root certificates, DER one after another.
    pub roots: &'a str,
}

/// Takes the body of an answer.
pub trait Sink {
    /// Its length, if the server says it, before the first part.
    fn begin(&mut self, length: Option<usize>) -> Result<(), isize>;
    fn save(&mut self, data: &[u8]) -> Result<(), isize>;
}

/// Why a download failed.
#[derive(Clone, Copy, Debug)]
pub enum Failure {
    /// An error number of the system.
    Code(isize),
    Secure(tls::Error),
    /// An answer other than 200, such as 404.
    Status(u16),
    /// No root certificates in the file of [`Options::roots`].
    NoRoots,
    TooManyRedirects,
}

impl From<isize> for Failure {
    fn from(code: isize) -> Self {
        Self::Code(code)
    }
}

/// Collects text in a buffer.
pub struct Writer<'a> {
    pub out: &'a mut [u8],
    pub len: usize,
}

impl Write for Writer<'_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let room = self.out.len() - self.len;
        if text.len() > room {
            return Err(fmt::Error);
        }
        self.out[self.len..self.len + text.len()].copy_from_slice(text.as_bytes());
        self.len += text.len();
        Ok(())
    }
}

/// How long the server may take to answer.
const WAIT_MS: u64 = 20_000;
const MOST_REDIRECTS: usize = 5;

struct Tcp(Socket);

impl Wire for Tcp {
    fn send(&mut self, data: &[u8]) -> Result<(), tls::Error> {
        self.0.send_all(data).map_err(|_| tls::Error::Wire)
    }

    fn recv(&mut self, out: &mut [u8]) -> Result<usize, tls::Error> {
        self.0
            .recv_timeout(out, WAIT_MS)
            .map_err(|_| tls::Error::Wire)
    }
}

/// Keys from what cannot be guessed.
fn random() -> Random {
    let mut numbers = [0u64; 48];
    libdelta::entropy(&mut numbers);
    let mut seed = [0u8; 48 * 8];
    for (part, number) in seed.chunks_mut(8).zip(numbers) {
        part.copy_from_slice(&number.to_le_bytes());
    }
    Random::new(&seed)
}

/// Now as YYYYMMDDHHMMSS from the clock of the computer.
fn now() -> Option<u64> {
    let clock = libdelta::clock()?;
    let date = u64::from(clock.year) * 10_000 + u64::from(clock.month) * 100 + u64::from(clock.day);
    let time =
        u64::from(clock.hour) * 10_000 + u64::from(clock.minute) * 100 + u64::from(clock.second);
    (clock.year >= 2024).then_some(date * 1_000_000 + time)
}

/// Whether dates of certificates can be checked.
pub fn clock_known() -> bool {
    now().is_some()
}

/// Longest address, also of a redirect (those of GitHub downloads are long).
const LONGEST_URL: usize = 2048;

/// Downloads `url` into `sink`. Returns the size. `moved` hears of each redirect, and whether the
/// new address is without encryption.
pub fn fetch(
    url: &str,
    options: Options,
    sink: &mut dyn Sink,
    moved: &mut dyn FnMut(&str, bool),
) -> Result<usize, Failure> {
    let roots = match options.check {
        true => match libdelta::fs::read(options.roots) {
            Ok(roots) => Some(roots),
            Err(_) => return Err(Failure::NoRoots),
        },
        false => None,
    };
    let trust = Trust {
        roots: roots.as_deref().unwrap_or(&[]),
        now: now(),
        check: options.check,
    };
    let mut place = [0u8; LONGEST_URL];
    let mut place_len = url.len().min(place.len());
    place[..place_len].copy_from_slice(&url.as_bytes()[..place_len]);
    let mut random = random();
    let mut next = [0u8; LONGEST_URL];
    for _ in 0..=MOST_REDIRECTS {
        let url = core::str::from_utf8(&place[..place_len]).map_err(|_| errno::EINVAL)?;
        match get(url, sink, &mut random, trust, &mut next)? {
            Answer::Saved(size) => return Ok(size),
            Answer::Elsewhere(len) => {
                let next = core::str::from_utf8(&next[..len]).map_err(|_| errno::EINVAL)?;
                let mut joined = [0u8; LONGEST_URL];
                let mut out = Writer {
                    out: &mut joined[..],
                    len: 0,
                };
                if next.starts_with("http://") {
                    moved(next, true);
                    let mut started = false;
                    return net::http_get(next, |length, part| {
                        if !core::mem::replace(&mut started, true) {
                            sink.begin(length)?;
                        }
                        sink.save(part)
                    })
                    .map_err(Failure::Code);
                }
                let written = if next.starts_with("https://") {
                    write!(out, "{next}")
                } else {
                    // A path on the same server.
                    let rest = url.strip_prefix("https://").unwrap_or(url);
                    let host = rest.split('/').next().unwrap_or("");
                    write!(out, "https://{host}{next}")
                };
                written.map_err(|_| errno::EINVAL)?;
                place_len = out.len;
                place[..place_len].copy_from_slice(&joined[..place_len]);
                moved(
                    core::str::from_utf8(&place[..place_len]).unwrap_or(""),
                    false,
                );
            }
        }
    }
    Err(Failure::TooManyRedirects)
}

enum Answer {
    Saved(usize),
    /// Another address (`Location`), of this length.
    Elsewhere(usize),
}

/// Asks for `url`. Gives the body to `sink`, or puts the address it has moved to in `next`.
fn get(
    url: &str,
    sink: &mut dyn Sink,
    random: &mut Random,
    trust: Trust,
    next: &mut [u8; LONGEST_URL],
) -> Result<Answer, Failure> {
    let rest = url.strip_prefix("https://").ok_or(errno::EINVAL)?;
    let (place, file) = match rest.find('/') {
        Some(at) => (&rest[..at], &rest[at..]),
        None => (rest, "/"),
    };
    let (host, port) = match place.rsplit_once(':') {
        Some((host, port)) => (host, port.parse().map_err(|_| errno::EINVAL)?),
        None => (place, 443),
    };
    let address = net::resolve(host)?;
    let socket = Socket::tcp()?;
    socket.connect(address, port)?;
    let mut tls = Tls::connect(Tcp(socket), host, random, trust).map_err(Failure::Secure)?;
    let mut request = [0u8; LONGEST_URL + 200];
    let mut out = Writer {
        out: &mut request[..],
        len: 0,
    };
    write!(
        out,
        "GET {file} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: HollowStarOS\r\n\
         Accept: */*\r\nConnection: close\r\n\r\n"
    )
    .map_err(|_| errno::EINVAL)?;
    let len = out.len;
    tls.write(&request[..len]).map_err(Failure::Secure)?;

    // The head of the answer.
    let mut head = [0u8; 8192];
    let mut filled = 0;
    let end = loop {
        if let Some(at) = head[..filled].windows(4).position(|w| w == b"\r\n\r\n") {
            break at + 4;
        }
        if filled == head.len() {
            return Err(Failure::Code(errno::EIO));
        }
        let got = tls.read(&mut head[filled..]).map_err(Failure::Secure)?;
        if got == 0 {
            return Err(Failure::Code(errno::ECONNRESET));
        }
        filled += got;
    };
    let text = core::str::from_utf8(&head[..end]).map_err(|_| errno::EIO)?;
    let mut lines = text.split("\r\n");
    let status = lines.next().unwrap_or("");
    let code: u16 = status
        .split(' ')
        .nth(1)
        .and_then(|c| c.parse().ok())
        .ok_or(errno::EIO)?;
    let (mut chunked, mut location, mut length) = (false, None, None);
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        if name.eq_ignore_ascii_case("transfer-encoding") {
            chunked = value.eq_ignore_ascii_case("chunked");
        } else if name.eq_ignore_ascii_case("location") {
            location = Some(value);
        } else if name.eq_ignore_ascii_case("content-length") {
            length = Some(net::body_length(value)?);
        }
    }
    if matches!(code, 301 | 302 | 303 | 307 | 308)
        && let Some(location) = location
    {
        let len = location.len();
        next.get_mut(..len)
            .ok_or(errno::EINVAL)?
            .copy_from_slice(location.as_bytes());
        tls.close();
        return Ok(Answer::Elsewhere(len));
    }
    if code != 200 {
        tls.close();
        return Err(Failure::Status(code));
    }
    sink.begin(if chunked { None } else { length })?;
    let mut body = Body {
        chunked,
        state: match (chunked, length) {
            (true, _) => State::Size(0),
            (false, Some(0)) => State::Done,
            (false, Some(length)) => State::Data(length),
            (false, None) => State::Data(usize::MAX),
        },
        sink,
        saved: 0,
    };
    let mut result = body.take(&head[end..filled]);
    let mut buffer = [0u8; 4096];
    while result.is_ok() && !matches!(body.state, State::Done) {
        match tls.read(&mut buffer) {
            Ok(0) if !body.chunked && length.is_none() => break,
            Ok(0) => result = Err(Failure::Code(errno::ECONNRESET)),
            Ok(got) => result = body.take(&buffer[..got]),
            Err(error) => result = Err(Failure::Secure(error)),
        }
    }
    tls.close();
    result.map(|()| Answer::Saved(body.saved))
}

/// Where the reader of a chunked body is (RFC 9112, 7.1).
enum State {
    /// Reading the hexadecimal size of the next chunk.
    Size(usize),
    /// After the size, until the end of its line.
    SizeLine(usize),
    /// Bytes of the chunk that are left.
    Data(usize),
    /// The line end after a chunk: bytes that are left.
    DataEnd(u8),
    Done,
}

struct Body<'a> {
    chunked: bool,
    state: State,
    sink: &'a mut dyn Sink,
    saved: usize,
}

impl Body<'_> {
    fn save(&mut self, data: &[u8]) -> Result<(), Failure> {
        if data.is_empty() {
            return Ok(());
        }
        self.sink.save(data)?;
        self.saved += data.len();
        Ok(())
    }

    fn take(&mut self, mut data: &[u8]) -> Result<(), Failure> {
        while !data.is_empty() {
            match self.state {
                State::Data(left) => {
                    let count = left.min(data.len());
                    self.save(&data[..count])?;
                    data = &data[count..];
                    self.state = match left - count {
                        0 if !self.chunked => State::Done,
                        _ if !self.chunked => State::Data(left - count),
                        0 => State::DataEnd(2),
                        left => State::Data(left),
                    };
                }
                State::DataEnd(left) => {
                    data = &data[1..];
                    self.state = match left {
                        1 => State::Size(0),
                        left => State::DataEnd(left - 1),
                    };
                }
                State::Size(size) => {
                    let byte = data[0];
                    data = &data[1..];
                    self.state = match (byte as char).to_digit(16) {
                        Some(digit) => {
                            State::Size(size.checked_mul(16).ok_or(errno::EIO)? + digit as usize)
                        }
                        None if byte == b'\n' => Self::after_size(size),
                        None => State::SizeLine(size),
                    };
                }
                State::SizeLine(size) => {
                    let byte = data[0];
                    data = &data[1..];
                    if byte == b'\n' {
                        self.state = Self::after_size(size);
                    }
                }
                // What follows the last chunk (trailers) is not needed.
                State::Done => return Ok(()),
            }
        }
        Ok(())
    }

    fn after_size(size: usize) -> State {
        match size {
            0 => State::Done,
            size => State::Data(size),
        }
    }
}
