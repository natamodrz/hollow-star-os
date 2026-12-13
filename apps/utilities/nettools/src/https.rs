//! `wget https://...`: HTTP/1.1 over TLS 1.3 from libcrypto, with redirects and chunked bodies.

use core::fmt::Write;

use libcrypto::Random;
use libcrypto::tls::{self, Tls, Trust, Wire};
use libcrypto::x509::Problem;
use libdelta::delta_abi::errno;
use libdelta::net::{self, Socket};
use netstack::config::parse_ip;

use crate::{Out, Writer, c_path, close, creat, write};

/// Root certificates that the system trusts, one after another in DER.
pub const ROOTS: &str = "/system/config/roots.der";

/// What `wget` was told about certificates.
#[derive(Clone, Copy)]
pub struct Options<'a> {
    /// `false` with `--no-check-certificate`.
    pub check: bool,
    /// Root certificates, DER one after another.
    pub roots: &'a str,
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

fn shown(error: tls::Error) -> isize {
    let text = match error {
        tls::Error::Wire => "the connection failed",
        tls::Error::Closed => "the server has closed the connection",
        tls::Error::Alert(40) => "the server and this system have no cipher in common",
        tls::Error::Alert(_) => "the server has refused the secure connection",
        tls::Error::Protocol => "the server sent something wrong or changed on the way",
        tls::Error::Unsupported => "the server needs a cipher or key that is not written yet",
        tls::Error::Certificate(problem) => match problem {
            Problem::Unreadable => "the certificate of the server cannot be read or checked",
            Problem::WrongName => "the certificate of the server is for another name",
            Problem::Expired => "the certificate of the server is too old or not valid yet",
            Problem::UnknownIssuer => {
                "the certificate of the server comes from no trusted authority"
            }
            Problem::BadSignature => "the server has not proved that the certificate is its own",
            Problem::NoRoots => "no root certificates (use --ca-certificate)",
        },
    };
    let _ = writeln!(Out(2), "wget: {text}");
    errno::EIO
}

/// Now as YYYYMMDDHHMMSS from the clock of the computer.
fn now() -> Option<u64> {
    let clock = libdelta::clock()?;
    let date = u64::from(clock.year) * 10_000 + u64::from(clock.month) * 100 + u64::from(clock.day);
    let time =
        u64::from(clock.hour) * 10_000 + u64::from(clock.minute) * 100 + u64::from(clock.second);
    (clock.year >= 2024).then_some(date * 1_000_000 + time)
}

/// Downloads `url` into the file `path`. Returns the size.
pub fn download(url: &str, path: &str, options: Options) -> Result<usize, isize> {
    let roots = match options.check {
        true => match libdelta::fs::read(options.roots) {
            Ok(roots) => Some(roots),
            Err(_) => {
                let _ = writeln!(Out(2), "wget: no root certificates in {}", options.roots);
                return Err(errno::ENOENT);
            }
        },
        false => {
            let _ = writeln!(
                Out(2),
                "wget: the certificate is not checked: a machine in the middle would not be noticed"
            );
            None
        }
    };
    let now = now();
    if options.check && now.is_none() {
        let _ = writeln!(
            Out(2),
            "wget: the clock is not set, so dates of certificates are not checked"
        );
    }
    let trust = Trust {
        roots: roots.as_deref().unwrap_or(&[]),
        now,
        check: options.check,
    };
    let mut place = [0u8; 256];
    let mut place_len = url.len().min(place.len());
    place[..place_len].copy_from_slice(&url.as_bytes()[..place_len]);
    let mut random = random();
    for _ in 0..=MOST_REDIRECTS {
        let url = core::str::from_utf8(&place[..place_len]).map_err(|_| errno::EINVAL)?;
        let mut next = [0u8; 256];
        match get(url, path, &mut random, trust, &mut next)? {
            Answer::Saved(size) => return Ok(size),
            Answer::Elsewhere(len) => {
                let next = core::str::from_utf8(&next[..len]).map_err(|_| errno::EINVAL)?;
                let mut joined = [0u8; 256];
                let mut out = Writer {
                    out: &mut joined[..],
                    len: 0,
                };
                if next.starts_with("http://") {
                    let _ = writeln!(
                        Out(2),
                        "wget: moved to an address without encryption: {next}"
                    );
                    return net::download(next, path);
                } else if next.starts_with("https://") {
                    let _ = write!(out, "{next}");
                } else {
                    // A path on the same server.
                    let rest = url.strip_prefix("https://").unwrap_or(url);
                    let host = rest.split('/').next().unwrap_or("");
                    let _ = write!(out, "https://{host}{next}");
                }
                place_len = out.len;
                place[..place_len].copy_from_slice(&joined[..place_len]);
                let _ = writeln!(
                    Out(1),
                    "Moved to {}",
                    core::str::from_utf8(&place[..place_len]).unwrap_or("")
                );
            }
        }
    }
    let _ = writeln!(Out(2), "wget: too many redirects");
    Err(errno::EIO)
}

enum Answer {
    Saved(usize),
    /// Another address (`Location`), of this length.
    Elsewhere(usize),
}

/// Asks for `url`. Saves the file at `path`, or puts the address it has moved to in `next`.
fn get(
    url: &str,
    path: &str,
    random: &mut Random,
    trust: Trust,
    next: &mut [u8; 256],
) -> Result<Answer, isize> {
    let rest = url.strip_prefix("https://").ok_or(errno::EINVAL)?;
    let (place, file) = match rest.find('/') {
        Some(at) => (&rest[..at], &rest[at..]),
        None => (rest, "/"),
    };
    let (host, port) = match place.rsplit_once(':') {
        Some((host, port)) => (host, port.parse().map_err(|_| errno::EINVAL)?),
        None => (place, 443),
    };
    let address = match parse_ip(host) {
        Some(ip) => ip,
        None => net::resolve(host)?,
    };
    let socket = Socket::tcp()?;
    socket.connect(address, port)?;
    let mut tls = Tls::connect(Tcp(socket), host, random, trust).map_err(shown)?;
    let mut request = [0u8; 600];
    let mut out = Writer {
        out: &mut request[..],
        len: 0,
    };
    let _ = write!(
        out,
        "GET {file} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: HollowStar-wget\r\n\
         Accept: */*\r\nConnection: close\r\n\r\n"
    );
    let len = out.len;
    tls.write(&request[..len]).map_err(shown)?;

    // The head of the answer.
    let mut head = [0u8; 8192];
    let mut filled = 0;
    let end = loop {
        if let Some(at) = head[..filled].windows(4).position(|w| w == b"\r\n\r\n") {
            break at + 4;
        }
        if filled == head.len() {
            return Err(errno::EIO);
        }
        let got = tls.read(&mut head[filled..]).map_err(shown)?;
        if got == 0 {
            return Err(errno::ECONNRESET);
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
    let (mut chunked, mut location) = (false, None);
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        if name.eq_ignore_ascii_case("transfer-encoding") {
            chunked = value.eq_ignore_ascii_case("chunked");
        } else if name.eq_ignore_ascii_case("location") {
            location = Some(value);
        }
    }
    if matches!(code, 301 | 302 | 303 | 307 | 308)
        && let Some(location) = location
    {
        let len = location.len().min(next.len());
        next[..len].copy_from_slice(&location.as_bytes()[..len]);
        tls.close();
        return Ok(Answer::Elsewhere(len));
    }
    if code != 200 {
        let _ = writeln!(Out(2), "wget: {status}");
        return Err(errno::EIO);
    }

    let mut name = [0; 257];
    let name = c_path(path, &mut name).ok_or(errno::EINVAL)?;
    // SAFETY: the path ends with zero.
    let fd = unsafe { creat(name, 0o644) };
    if fd < 0 {
        return Err(errno::EACCES);
    }
    let mut body = Body {
        chunked,
        state: if chunked {
            State::Size(0)
        } else {
            State::Data(usize::MAX)
        },
        fd,
        saved: 0,
    };
    let mut result = body.take(&head[end..filled]);
    let mut buffer = [0u8; 4096];
    while result.is_ok() && !matches!(body.state, State::Done) {
        match tls.read(&mut buffer) {
            Ok(0) if !body.chunked => break,
            Ok(0) => result = Err(errno::ECONNRESET),
            Ok(got) => result = body.take(&buffer[..got]),
            Err(error) => result = Err(shown(error)),
        }
    }
    tls.close();
    // SAFETY: the file was opened above.
    unsafe { close(fd) };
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

struct Body {
    chunked: bool,
    state: State,
    fd: core::ffi::c_int,
    saved: usize,
}

impl Body {
    fn save(&mut self, data: &[u8]) -> Result<(), isize> {
        if data.is_empty() {
            return Ok(());
        }
        // SAFETY: the slice is valid for its length.
        if unsafe { write(self.fd, data.as_ptr().cast(), data.len()) } != data.len() as isize {
            return Err(errno::EIO);
        }
        self.saved += data.len();
        Ok(())
    }

    fn take(&mut self, mut data: &[u8]) -> Result<(), isize> {
        while !data.is_empty() {
            match self.state {
                State::Data(left) => {
                    let count = left.min(data.len());
                    self.save(&data[..count])?;
                    data = &data[count..];
                    self.state = match left - count {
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
