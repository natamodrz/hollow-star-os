//! FTP (RFC 959) with passive connections. One connection is for lists and reading, another one for
//! writing, because a transfer keeps its connection busy.

use core::fmt::Write;

use delta_abi::errno;

use crate::text::{Text, join, split};
use crate::{
    Address, Drive, EXISTS, Entry, FULL, Link, NOT_EMPTY, Network, PATH, Result, Visit, is_lost,
};

pub const PORT: u16 = 21;
/// Memory for the last list, see [`Ftp::new`].
pub const LIST: usize = 64 * 1024;
/// How long the last list answers questions about files.
const FRESH_MS: u64 = 5000;
/// Links in one folder that are followed to find out whether they are folders.
const MOST_LINKS: usize = 20;

type Path = Text<PATH>;
type Reply = Text<200>;

/// Connection for commands, after the login.
struct Session<L> {
    link: L,
    pending: [u8; 1024],
    len: usize,
}

impl<L: Link> Session<L> {
    fn open<N: Network<Link = L>>(net: &mut N, address: &Address) -> Result<Self> {
        let mut session = Self {
            link: net.connect(&address.host, address.port)?,
            pending: [0; 1024],
            len: 0,
        };
        let mut reply = Reply::default();
        // 120: ready in some minutes.
        while session.reply(&mut reply)? == 120 {}
        if !reply.starts_with("220") {
            return Err(errno::ECONNREFUSED);
        }
        let (user, password) = match &*address.user {
            "" => ("anonymous", "anonymous@"),
            user => (user, &*address.password),
        };
        let code = match session.command("USER", user)? {
            331 => session.command("PASS", password)?,
            code => code,
        };
        if !matches!(code, 230 | 202) {
            return Err(errno::EACCES);
        }
        if session.command("TYPE", "I")? != 200 {
            return Err(errno::EPROTONOSUPPORT);
        }
        // Old servers do not know it.
        session.command("OPTS", "UTF8 ON")?;
        Ok(session)
    }

    fn line(&mut self, out: &mut Reply) -> Result<()> {
        loop {
            if let Some(end) = self.pending[..self.len].iter().position(|b| *b == b'\n') {
                *out = Reply::default();
                let line = core::str::from_utf8(&self.pending[..end]).unwrap_or("");
                // The end of a long line does not matter.
                for character in line.trim_end().chars() {
                    if out.push(character).is_err() {
                        break;
                    }
                }
                self.pending.copy_within(end + 1..self.len, 0);
                self.len -= end + 1;
                return Ok(());
            }
            if self.len == self.pending.len() {
                // Only the start of a line has the code.
                self.len = 200;
            }
            let count = self.link.receive(&mut self.pending[self.len..])?;
            if count == 0 {
                return Err(errno::ECONNRESET);
            }
            self.len += count;
        }
    }

    /// Waits for an answer, whose last line is left in `line`. Returns its code.
    fn reply(&mut self, line: &mut Reply) -> Result<u16> {
        let code = |line: &str| line.get(..3).and_then(|c| c.parse::<u16>().ok());
        self.line(line)?;
        let first = code(line).ok_or(errno::EPROTONOSUPPORT)?;
        if line.as_bytes().get(3) == Some(&b'-') {
            while code(line) != Some(first) || line.as_bytes().get(3) == Some(&b'-') {
                self.line(line)?;
            }
        }
        match first {
            // The server ends the connection, usually because nothing was asked for a while.
            421 => Err(errno::ECONNRESET),
            code => Ok(code),
        }
    }

    fn command(&mut self, command: &str, argument: &str) -> Result<u16> {
        self.ask(command, argument, &mut Reply::default())
    }

    fn ask(&mut self, command: &str, argument: &str, reply: &mut Reply) -> Result<u16> {
        // Such a name could contain another command.
        if argument.chars().any(char::is_control) {
            return Err(errno::EINVAL);
        }
        let mut line = Text::<{ PATH + 16 }>::new(command)?;
        if !argument.is_empty() {
            line.add(" ")?;
            line.add(argument)?;
        }
        line.add("\r\n")?;
        self.link.send(line.as_bytes())?;
        self.reply(reply)
    }

    /// Starts a transfer from byte `offset` on.
    fn transfer<N: Network<Link = L>>(
        &mut self,
        net: &mut N,
        host: &str,
        command: &str,
        path: &str,
        offset: u64,
    ) -> Result<L> {
        let mut reply = Reply::default();
        if self.ask("PASV", "", &mut reply)? != 227 {
            return Err(errno::EPROTONOSUPPORT);
        }
        let port = passive_port(&reply).ok_or(errno::EPROTONOSUPPORT)?;
        // The address in the answer is often wrong behind a router, and could be anybody's.
        let data = net.connect(host, port)?;
        if offset > 0 {
            let mut number = Text::<24>::default();
            let _ = write!(number, "{offset}");
            if self.command("REST", &number)? != 350 {
                return Err(errno::EOPNOTSUPP);
            }
        }
        match self.command(command, path)? {
            125 | 150 => Ok(data),
            code => Err(refused(code)),
        }
    }
}

/// Error for a code that says no.
fn refused(code: u16) -> isize {
    match code {
        450 | 550 => errno::ENOENT,
        452 | 552 => FULL,
        530 | 532 => errno::EACCES,
        500..=504 => errno::EOPNOTSUPP,
        553 => errno::EINVAL,
        _ => errno::EIO,
    }
}

/// The same for commands that change something: 550 then means that it is not allowed.
fn forbidden(code: u16) -> isize {
    match code {
        450 | 550 => errno::EACCES,
        code => refused(code),
    }
}

pub(crate) fn passive_port(reply: &str) -> Option<u16> {
    // The numbers can be in brackets or not.
    let start = reply.get(4..)?.find(|c: char| c.is_ascii_digit())? + 4;
    let numbers = reply[start..].split(|c: char| c != ',' && !c.is_ascii_digit());
    let mut numbers = numbers.into_iter().next()?.split(',').skip(4);
    let mut next = || numbers.next()?.parse::<u8>().ok();
    Some(u16::from_be_bytes([next()?, next()?]))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    File,
    Dir,
    Link,
}

/// Name, kind and size from a line of a list, as `ls -l` or Windows write it.
pub(crate) fn parse_line(line: &str) -> Option<(&str, Kind, u64)> {
    let line = line.trim_end_matches(['\r', '\n']);
    /// The word at the start and what follows.
    fn word(text: &str) -> Option<(&str, &str)> {
        let text = text.trim_start();
        let end = text.find(' ')?;
        Some((&text[..end], &text[end..]))
    }
    let first = line.chars().next()?;
    if first.is_ascii_digit() {
        // 12-16-26  03:00PM  <DIR>  Name
        let (_, rest) = word(line)?;
        let (_, rest) = word(rest)?;
        let (size, name) = word(rest)?;
        let name = name.trim_start();
        let kind = if size == "<DIR>" {
            Kind::Dir
        } else {
            Kind::File
        };
        let size = match kind {
            Kind::Dir => 0,
            _ => size.parse().ok()?,
        };
        return (!name.is_empty()).then_some((name, kind, size));
    }
    // drwxr-xr-x 2 user group 4096 Dec 16 15:00 name
    let kind = match first {
        'd' => Kind::Dir,
        '-' => Kind::File,
        'l' => Kind::Link,
        _ => return None,
    };
    let (mut rest, mut size, mut month) = (line, 0, false);
    // Some servers leave the group out, so the size is the number before the month.
    for _ in 0..7 {
        let (text, after) = word(rest)?;
        rest = after;
        month = text.len() == 3 && text.bytes().all(|b| b.is_ascii_alphabetic());
        if month && size != u64::MAX {
            break;
        }
        size = text.parse().unwrap_or(u64::MAX);
    }
    if !month {
        return None;
    }
    let (_, after) = word(rest)?;
    let (_, after) = word(after)?;
    // Only one space, because names can start with some.
    let mut name = after.strip_prefix(' ')?;
    if kind == Kind::Link {
        name = name.split_once(" -> ").map_or(name, |n| n.0);
    }
    (!name.is_empty()).then_some((name, kind, size))
}

/// A file that is being read or written.
struct Stream<L> {
    data: L,
    path: Path,
    offset: u64,
    /// Of a file that is written.
    size: u64,
}

pub struct Ftp<'a, N: Network> {
    net: N,
    address: Address,
    /// Folder of the server that is the drive.
    root: Path,
    main: Option<Session<N::Link>>,
    reading: Option<Stream<N::Link>>,
    second: Option<Session<N::Link>>,
    writing: Option<Stream<N::Link>>,
    /// Entries of the folder `listed`: kind, size, length of the name, and name.
    list: &'a mut [u8],
    len: usize,
    listed: Option<(Path, u64)>,
}

const HEAD: usize = 10;

impl<'a, N: Network> Ftp<'a, N> {
    /// `list` has [`LIST`] bytes.
    pub fn new(net: N, address: Address, list: &'a mut [u8]) -> Self {
        Self {
            net,
            address,
            root: Path::default(),
            main: None,
            reading: None,
            second: None,
            writing: None,
            list,
            len: 0,
            listed: None,
        }
    }

    /// Where something is on the server.
    fn place(&self, path: &str) -> Result<Path> {
        join(&self.root, path)
    }

    /// The first connection, ready for a command.
    fn main(&mut self) -> Result<&mut Session<N::Link>> {
        self.stop_reading();
        if self.main.is_none() {
            let mut session = Session::open(&mut self.net, &self.address)?;
            let mut root = Path::new("/")?;
            root.add(&self.address.folder)?;
            if self.address.folder.is_empty() {
                // Where the login leads.
                let mut reply = Reply::default();
                if session.ask("PWD", "", &mut reply)? == 257
                    && let Some(home) = reply.split('"').nth(1)
                    && home.starts_with('/')
                {
                    root = Path::new(home)?;
                }
            } else if session.command("CWD", &root)? != 250 {
                return Err(errno::ENOENT);
            }
            self.root = root;
            self.main = Some(session);
        }
        self.main.as_mut().ok_or(errno::ENOTCONN)
    }

    /// Does something with the first connection, and again with a new one if the old one is gone.
    fn again<T>(&mut self, mut action: impl FnMut(&mut Self) -> Result<T>) -> Result<T> {
        let old = self.main.is_some();
        let result = action(self);
        match result {
            Err(code) if is_lost(code) => {
                self.drop_main();
                if old { action(self) } else { result }
            }
            // An answer may still come, for the wrong question.
            Err(errno::EAGAIN | errno::ETIMEDOUT) => {
                self.drop_main();
                Err(errno::ETIMEDOUT)
            }
            result => result,
        }
    }

    fn drop_main(&mut self) {
        (self.main, self.reading) = (None, None);
    }

    fn drop_second(&mut self) {
        (self.second, self.writing) = (None, None);
    }

    /// Ends reading before the end of the file.
    fn stop_reading(&mut self) {
        if let Some(stream) = self.reading.take() {
            drop(stream);
            let done = self
                .main
                .as_mut()
                .is_some_and(|main| main.reply(&mut Reply::default()).is_ok());
            if !done {
                self.main = None;
            }
        }
    }

    fn changed(&mut self) {
        self.listed = None;
    }

    /// A command that changes something, with the codes of success.
    fn change(&mut self, command: &str, path: &str) -> Result<u16> {
        self.changed();
        self.again(|ftp| {
            ftp.main()?;
            let place = ftp.place(path)?;
            ftp.main()?.command(command, &place)
        })
    }

    fn read_list(&mut self, path: &str) -> Result<()> {
        self.changed();
        self.again(|ftp| {
            ftp.main()?;
            let place = ftp.place(path)?;
            let host = ftp.address.host;
            let main = ftp.main.as_mut().ok_or(errno::ENOTCONN)?;
            // Names with spaces or a dash confuse `LIST` on some servers.
            if main.command("CWD", &place)? != 250 {
                return Err(errno::ENOENT);
            }
            let mut data = main.transfer(&mut ftp.net, &host, "LIST", "", 0)?;
            ftp.len = 0;
            let mut line = [0u8; 600];
            let mut filled = 0;
            let mut block = [0u8; 2048];
            loop {
                let count = data.receive(&mut block)?;
                for byte in block[..count].iter().copied() {
                    if byte == b'\n' {
                        let text = core::str::from_utf8(&line[..filled]).unwrap_or("");
                        if let Some((name, kind, size)) = parse_line(text) {
                            add(ftp.list, &mut ftp.len, name, kind, size);
                        }
                        filled = 0;
                    } else if filled < line.len() {
                        line[filled] = byte;
                        filled += 1;
                    }
                }
                if count == 0 {
                    break;
                }
            }
            drop(data);
            let main = ftp.main.as_mut().ok_or(errno::ENOTCONN)?;
            if !matches!(main.reply(&mut Reply::default())?, 226 | 250) {
                return Err(errno::EIO);
            }
            // Links to folders are opened like folders.
            let (mut at, mut links) = (0, 0);
            while let Some((name, kind, _, next)) = entry(&ftp.list[..ftp.len], at) {
                if kind == Kind::Link && links < MOST_LINKS {
                    links += 1;
                    let target = join::<PATH>(&place, name)?;
                    let is_dir = main.command("CWD", &target)? == 250;
                    ftp.list[at] = if is_dir { b'd' } else { b'-' };
                }
                at = next;
            }
            Ok(())
        })?;
        self.listed = Some((Path::new(path)?, self.net.now()));
        Ok(())
    }

    /// Lets the server finish a file that was written.
    fn end_writing(&mut self) -> Result<()> {
        let Some(mut stream) = self.writing.take() else {
            return Ok(());
        };
        stream.data.finish();
        drop(stream);
        self.changed();
        let second = self.second.as_mut().ok_or(errno::ENOTCONN)?;
        let code = second.reply(&mut Reply::default());
        match code {
            Ok(226 | 250) => Ok(()),
            Ok(code) => Err(forbidden(code)),
            Err(code) => {
                self.drop_second();
                Err(code)
            }
        }
    }

    /// Begins to send a file with `STOR`, or the rest of one with `APPE`.
    fn start_writing(&mut self, path: &str, command: &str, offset: u64, size: u64) -> Result<()> {
        // Finds the folder of the drive.
        self.again(|ftp| ftp.main().map(drop))?;
        // Another file that was not finished.
        let _ = self.end_writing();
        self.changed();
        let place = self.place(path)?;
        for attempt in 0..2 {
            let old = self.second.is_some();
            if !old {
                self.second = Some(Session::open(&mut self.net, &self.address)?);
            }
            let second = self.second.as_mut().ok_or(errno::ENOTCONN)?;
            match second.transfer(&mut self.net, &self.address.host, command, &place, 0) {
                Ok(data) => {
                    self.writing = Some(Stream {
                        data,
                        path: Path::new(path)?,
                        offset,
                        size,
                    });
                    return Ok(());
                }
                Err(code) if is_lost(code) => {
                    self.drop_second();
                    if !old || attempt > 0 {
                        return Err(code);
                    }
                }
                Err(errno::ENOENT) => return Err(errno::EACCES),
                Err(code) => return Err(code),
            }
        }
        Err(errno::ECONNRESET)
    }
}

/// Adds an entry to the list if there is room.
fn add(list: &mut [u8], len: &mut usize, name: &str, kind: Kind, size: u64) {
    if matches!(name, "." | "..") || name.len() > 255 || name.contains('/') {
        return;
    }
    let Some(place) = list.get_mut(*len..*len + HEAD + name.len()) else {
        return;
    };
    place[0] = match kind {
        Kind::File => b'-',
        Kind::Dir => b'd',
        Kind::Link => b'l',
    };
    place[1..9].copy_from_slice(&size.to_le_bytes());
    place[9] = name.len() as u8;
    place[HEAD..].copy_from_slice(name.as_bytes());
    *len += HEAD + name.len();
}

/// The entry at a place, and the place of the next one.
fn entry(list: &[u8], at: usize) -> Option<(&str, Kind, u64, usize)> {
    let head = list.get(at..at + HEAD)?;
    let end = at + HEAD + usize::from(head[9]);
    let name = core::str::from_utf8(list.get(at + HEAD..end)?).ok()?;
    let kind = match head[0] {
        b'd' => Kind::Dir,
        b'l' => Kind::Link,
        _ => Kind::File,
    };
    let size = head[1..9].try_into().map(u64::from_le_bytes).ok()?;
    Some((name, kind, size, end))
}

impl<N: Network> Drive for Ftp<'_, N> {
    fn open(&mut self) -> Result<()> {
        self.again(|ftp| ftp.main().map(drop))
    }

    fn stat(&mut self, path: &str) -> Result<Entry> {
        if path.is_empty() {
            return Ok(Entry::DIR);
        }
        let (folder, name) = split(path);
        let now = self.net.now();
        let fresh = |(listed, time): &(Path, u64)| **listed == *folder && now - time < FRESH_MS;
        if !self.listed.as_ref().is_some_and(fresh) {
            self.read_list(folder)?;
        }
        let mut at = 0;
        while let Some((found, kind, size, next)) = entry(&self.list[..self.len], at) {
            if found == name {
                return Ok(Entry {
                    size,
                    is_dir: kind == Kind::Dir,
                });
            }
            at = next;
        }
        Err(errno::ENOENT)
    }

    fn list(&mut self, path: &str, visit: Visit) -> Result<()> {
        self.read_list(path)?;
        let mut at = 0;
        while let Some((name, kind, size, next)) = entry(&self.list[..self.len], at) {
            let is_dir = kind == Kind::Dir;
            let size = if is_dir { 0 } else { size };
            visit(name, Entry { size, is_dir });
            at = next;
        }
        Ok(())
    }

    fn read(&mut self, path: &str, offset: u64, out: &mut [u8]) -> Result<usize> {
        self.again(|ftp| {
            let going = |s: &Stream<_>| *s.path == *path && s.offset == offset;
            if !ftp.reading.as_ref().is_some_and(going) {
                ftp.main()?;
                let place = ftp.place(path)?;
                let host = ftp.address.host;
                let main = ftp.main.as_mut().ok_or(errno::ENOTCONN)?;
                let data = match main.transfer(&mut ftp.net, &host, "RETR", &place, offset) {
                    // Behind the end of the file, on some servers.
                    Err(errno::EIO) if offset > 0 => return Ok(0),
                    data => data?,
                };
                ftp.reading = Some(Stream {
                    data,
                    path: Path::new(path)?,
                    offset,
                    size: 0,
                });
            }
            let stream = ftp.reading.as_mut().ok_or(errno::ENOTCONN)?;
            let mut done = 0;
            while done < out.len() {
                let count = stream.data.receive(&mut out[done..])?;
                if count == 0 {
                    ftp.reading = None;
                    let main = ftp.main.as_mut().ok_or(errno::ENOTCONN)?;
                    if !matches!(main.reply(&mut Reply::default())?, 226 | 250) {
                        return Err(errno::EIO);
                    }
                    return Ok(done);
                }
                done += count;
                stream.offset += count as u64;
            }
            Ok(done)
        })
    }

    fn write(&mut self, path: &str, data: &[u8]) -> Result<()> {
        self.create(path, data.len() as u64)?;
        if data.is_empty() {
            return Ok(());
        }
        self.write_at(path, 0, data)
    }

    fn create(&mut self, path: &str, size: u64) -> Result<()> {
        self.start_writing(path, "STOR", 0, size)?;
        if size == 0 {
            return self.end_writing();
        }
        Ok(())
    }

    fn write_at(&mut self, path: &str, offset: u64, data: &[u8]) -> Result<()> {
        let stream = self.writing.as_mut();
        let stream = stream.filter(|s| *s.path == *path && s.offset == offset);
        // FTP cannot change the middle of a file.
        let stream = stream.ok_or(errno::EOPNOTSUPP)?;
        if let Err(code) = stream.data.send(data) {
            // The server may say why, for example that its disk is full.
            return Err(self.end_writing().err().unwrap_or(code));
        }
        stream.offset += data.len() as u64;
        if stream.offset >= stream.size {
            return self.end_writing();
        }
        Ok(())
    }

    fn modify(&mut self, path: &str, offset: u64, data: &[u8]) -> Result<()> {
        let going = |s: &Stream<_>| *s.path == *path && s.offset == offset;
        if !self.writing.as_ref().is_some_and(going) {
            // FTP can only add to the end of a file.
            self.end_writing()?;
            if self.stat(path)?.size != offset {
                return Err(errno::EOPNOTSUPP);
            }
            match self.start_writing(path, "APPE", offset, u64::MAX) {
                Err(code) if !is_lost(code) => return Err(errno::EOPNOTSUPP),
                result => result?,
            }
        }
        self.write_at(path, offset, data)
    }

    fn shorten(&mut self, path: &str, size: u64) -> Result<()> {
        self.end_writing()?;
        match self.stat(path)?.size > size {
            true => Err(errno::EOPNOTSUPP),
            false => Ok(()),
        }
    }

    fn make_dir(&mut self, path: &str) -> Result<()> {
        match self.change("MKD", path)? {
            257 | 250 => Ok(()),
            _ if self.stat(path).is_ok_and(|entry| entry.is_dir) => Ok(()),
            code => Err(forbidden(code)),
        }
    }

    fn remove(&mut self, path: &str) -> Result<()> {
        if self.writing.as_ref().is_some_and(|s| *s.path == *path) {
            let _ = self.end_writing();
        }
        let is_dir = self.stat(path)?.is_dir;
        match self.change(if is_dir { "RMD" } else { "DELE" }, path)? {
            250 | 200 => Ok(()),
            550 if is_dir => Err(NOT_EMPTY),
            code => Err(forbidden(code)),
        }
    }

    fn rename(&mut self, from: &str, to: &str) -> Result<()> {
        // Many servers would replace it.
        if self.stat(to).is_ok() {
            return Err(EXISTS);
        }
        self.changed();
        self.again(|ftp| {
            ftp.main()?;
            let (from, to) = (ftp.place(from)?, ftp.place(to)?);
            let main = ftp.main()?;
            match main.command("RNFR", &from)? {
                350 => {}
                code => return Err(refused(code)),
            }
            match main.command("RNTO", &to)? {
                250 => Ok(()),
                code => Err(forbidden(code)),
            }
        })
    }

    fn space(&mut self) -> Result<(u64, u64)> {
        Ok((0, 0))
    }

    fn close(&mut self) {
        let _ = self.end_writing();
        self.drop_main();
        self.drop_second();
    }
}
