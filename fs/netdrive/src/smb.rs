//! SMB 2.0.2 and 2.1 (MS-SMB2), which Windows, Samba and macOS understand. One request at a time;
//! signed when the server asks for it.

use delta_abi::errno;
use libcrypto::hash;

use crate::ntlm::{self, Login, Writer};
use crate::text::{Text, join};
use crate::{
    Address, Drive, EXISTS, Entry, FULL, IS_DIR, Link, NOT_EMPTY, Network, PATH, READ_ONLY, Result,
    Visit, is_lost,
};

pub const PORT: u16 = 445;
/// Most bytes in one request; more need another way of counting credits.
const BLOCK: usize = 64 * 1024;
const HEADER: usize = 64;
/// Length of the packet, in front of every packet.
const FRAME: usize = 4;
/// Memory for packets, see [`Smb::new`].
pub const BUFFER: usize = BLOCK + 2048;

const NEGOTIATE: u16 = 0;
const SESSION_SETUP: u16 = 1;
const TREE_CONNECT: u16 = 3;
const CREATE: u16 = 5;
const CLOSE: u16 = 6;
const READ: u16 = 8;
const WRITE: u16 = 9;
const QUERY_DIRECTORY: u16 = 14;
const QUERY_INFO: u16 = 16;
const SET_INFO: u16 = 17;

const PENDING: u32 = 0x0000_0103;
const NO_MORE_FILES: u32 = 0x8000_0006;
const END_OF_FILE: u32 = 0xc000_0011;
const MORE_PROCESSING: u32 = 0xc000_0016;

const ACCESS_READ: u32 = 0x0012_0089;
const ACCESS_WRITE: u32 = 0x0012_0116;
const ACCESS_ATTRIBUTES: u32 = 0x0010_0080;
const ACCESS_DELETE: u32 = 0x0011_0080;

const OPEN: u32 = 1;
const NEW: u32 = 2;
const REPLACE: u32 = 5;
const ONLY_DIR: u32 = 0x01;
const ONLY_FILE: u32 = 0x40;
const ATTRIBUTE_DIR: u32 = 0x10;

type Path = Text<PATH>;
type Handle = [u8; 16];

struct Session<L> {
    link: L,
    /// Number of the next request.
    message: u64,
    id: u64,
    tree: u32,
    modern: bool,
    /// Signs all requests, if the server wants that.
    key: Option<[u8; 16]>,
    most_read: usize,
    most_write: usize,
}

struct Open {
    path: Path,
    handle: Handle,
    size: u64,
}

pub struct Smb<'a, N: Network> {
    net: N,
    address: Address,
    session: Option<Session<N::Link>>,
    reading: Option<Open>,
    writing: Option<Open>,
    buffer: &'a mut [u8],
}

fn error(status: u32) -> isize {
    match status {
        0xc000_0022
        | 0xc000_0043
        | 0xc000_0056
        | 0xc000_0061
        | 0xc000_0064
        | 0xc000_006a
        | 0xc000_006d..=0xc000_0072
        | 0xc000_0193
        | 0xc000_0234
        | 0xc000_0224
        | 0xc000_015b => errno::EACCES,
        0xc000_000f | 0xc000_0034 | 0xc000_003a | 0xc000_00cc => errno::ENOENT,
        0xc000_0033 | 0xc000_0103 | 0xc000_000d => errno::EINVAL,
        0xc000_0035 => EXISTS,
        0xc000_007f => FULL,
        0xc000_00a2 => READ_ONLY,
        0xc000_00ba => IS_DIR,
        0xc000_0101 => NOT_EMPTY,
        0xc000_009a | 0xc000_0017 => errno::ENOMEM,
        // The session or its share has ended.
        0xc000_0203 | 0xc000_035c | 0xc000_00c9 | 0xc000_020c => errno::ECONNRESET,
        0xc000_00bb | 0xc000_0002 => errno::EOPNOTSUPP,
        _ => errno::EIO,
    }
}

fn number<const N: usize>(data: &[u8], at: usize) -> Result<[u8; N]> {
    let part = data.get(at..).and_then(|rest| rest.get(..N));
    part.and_then(|part| part.try_into().ok()).ok_or(errno::EIO)
}

fn u16_at(data: &[u8], at: usize) -> Result<usize> {
    number(data, at).map(|n| u16::from_le_bytes(n).into())
}

fn u32_at(data: &[u8], at: usize) -> Result<u32> {
    number(data, at).map(u32::from_le_bytes)
}

fn u64_at(data: &[u8], at: usize) -> Result<u64> {
    number(data, at).map(u64::from_le_bytes)
}

/// The part of a packet that its fields at `at` (offset, 2 bytes) and `len` point to.
fn part(packet: &[u8], offset: usize, len: usize) -> Result<&[u8]> {
    let rest = packet.get(offset..).ok_or(errno::EIO)?;
    rest.get(..len).ok_or(errno::EIO)
}

fn receive_all<L: Link>(link: &mut L, mut out: &mut [u8]) -> Result<()> {
    while !out.is_empty() {
        match link.receive(out)? {
            0 => return Err(errno::ECONNRESET),
            count => out = &mut out[count..],
        }
    }
    Ok(())
}

impl<L: Link> Session<L> {
    fn signature(key: &[u8; 16], packet: &mut [u8]) -> [u8; 16] {
        packet[48..HEADER].fill(0);
        let mut out = [0; 16];
        out.copy_from_slice(&hash::hmac(key, packet)[..16]);
        out
    }

    /// Sends the request whose body `write` makes, and waits for its answer, which is then at the
    /// start of the buffer. Returns the status and the length.
    fn ask(
        &mut self,
        buffer: &mut [u8],
        command: u16,
        write: impl FnOnce(&mut Writer) -> Result<()>,
    ) -> Result<(u32, usize)> {
        let mut out = Writer::new(buffer);
        out.put(&[0; FRAME + HEADER])?;
        write(&mut out)?;
        let len = out.len - FRAME;
        buffer[..FRAME].copy_from_slice(&(len as u32).to_be_bytes());
        let packet = &mut buffer[FRAME..FRAME + len];
        packet[..4].copy_from_slice(b"\xfeSMB");
        packet[4] = HEADER as u8;
        packet[6] = self.modern.into();
        packet[12..14].copy_from_slice(&command.to_le_bytes());
        // Room for more requests; one is enough here.
        packet[14] = 8;
        packet[24..32].copy_from_slice(&self.message.to_le_bytes());
        packet[36..40].copy_from_slice(&self.tree.to_le_bytes());
        packet[40..48].copy_from_slice(&self.id.to_le_bytes());
        if let Some(key) = &self.key {
            packet[16] = 8;
            let signature = Self::signature(key, packet);
            packet[48..HEADER].copy_from_slice(&signature);
        }
        self.link.send(&buffer[..FRAME + len])?;
        let message = self.message;
        self.message += 1;

        loop {
            let mut frame = [0; FRAME];
            receive_all(&mut self.link, &mut frame)?;
            let len = u32::from_be_bytes(frame) as usize;
            if !(HEADER..=buffer.len()).contains(&len) {
                return Err(errno::ECONNRESET);
            }
            let packet = &mut buffer[..len];
            receive_all(&mut self.link, packet)?;
            if packet[..4] != *b"\xfeSMB" {
                return Err(errno::EPROTONOSUPPORT);
            }
            let status = u32_at(packet, 8)?;
            // Something else, or only a sign that it takes longer.
            if u64_at(packet, 24)? != message || status == PENDING {
                continue;
            }
            if let Some(key) = &self.key {
                let sent: [u8; 16] = number(packet, 48)?;
                if !libcrypto::same(&Self::signature(key, packet), &sent) {
                    return Err(errno::ECONNRESET);
                }
            }
            return Ok((status, len));
        }
    }

    /// Like `ask`, for requests that must succeed. Returns the answer.
    fn get<'b>(
        &mut self,
        buffer: &'b mut [u8],
        command: u16,
        write: impl FnOnce(&mut Writer) -> Result<()>,
    ) -> Result<&'b [u8]> {
        match self.ask(buffer, command, write)? {
            (0, len) => Ok(&buffer[..len]),
            (status, _) => Err(error(status)),
        }
    }

    fn open<N: Network<Link = L>>(
        net: &mut N,
        address: &Address,
        buffer: &mut [u8],
    ) -> Result<Self> {
        let mut session = Self {
            link: net.connect(&address.host, address.port)?,
            message: 0,
            id: 0,
            tree: 0,
            modern: false,
            key: None,
            most_read: BLOCK,
            most_write: BLOCK,
        };
        let mut id = [0; 16];
        net.random(&mut id);
        let reply = session.get(buffer, NEGOTIATE, |out| {
            for value in [36, 2, 1, 0, 0, 0] {
                out.put16(value)?;
            }
            out.put(&id)?;
            out.put64(0)?;
            out.put16(0x0202)?;
            out.put16(0x0210)
        })?;
        let must_sign = u16_at(reply, HEADER + 2)? & 2 != 0;
        session.modern = match u16_at(reply, HEADER + 4)? {
            0x0202 => false,
            0x0210 => true,
            _ => return Err(errno::EPROTONOSUPPORT),
        };
        let most = |at| u32_at(reply, HEADER + at).map(|most| (most as usize).clamp(1024, BLOCK));
        (session.most_read, session.most_write) = (most(32)?, most(36)?);

        let setup = |out: &mut Writer, blob: &[u8]| {
            out.put16(25)?;
            out.put(&[0, 1])?;
            out.put32(0)?;
            out.put32(0)?;
            out.put16(HEADER as u16 + 24)?;
            out.put16(blob.len() as u16)?;
            out.put64(0)?;
            out.put(blob)
        };
        let mut memory = [0; 2048];
        let mut blob = Writer::new(&mut memory);
        ntlm::hello(&mut blob)?;
        let (status, len) = session.ask(buffer, SESSION_SETUP, |out| {
            setup(out, &blob.bytes[..blob.len])
        })?;
        if status != MORE_PROCESSING {
            return Err(if status == 0 {
                errno::EPROTONOSUPPORT
            } else {
                error(status)
            });
        }
        let reply = &buffer[..len];
        session.id = u64_at(reply, 40)?;
        let question = part(
            reply,
            u16_at(reply, HEADER + 4)?,
            u16_at(reply, HEADER + 6)?,
        )?;
        let mut random = [0; 8];
        net.random(&mut random);
        let login = Login {
            user: if address.user.is_empty() {
                "guest"
            } else {
                &address.user
            },
            password: &address.password,
            random,
            date: net.date(),
        };
        blob.len = 0;
        let key = ntlm::answer(question, &login, &mut blob)?;
        let reply = session.get(buffer, SESSION_SETUP, |out| {
            setup(out, &blob.bytes[..blob.len])
        })?;
        // Guests and those without a name have no key.
        let nobody = u16_at(reply, HEADER + 2)? & 3 != 0;
        if must_sign {
            if nobody {
                return Err(errno::EACCES);
            }
            session.key = Some(key);
        }

        let share = address.folder.split('/').next().unwrap_or("");
        if share.is_empty() {
            return Err(errno::ENOENT);
        }
        let reply = session.get(buffer, TREE_CONNECT, |out| {
            out.put16(9)?;
            out.put16(0)?;
            out.put16(HEADER as u16 + 8)?;
            let at = out.len;
            out.put16(0)?;
            let name = ["\\\\", &address.host, "\\", share];
            let len = out.utf16(name.iter().flat_map(|part| part.chars()))?;
            out.bytes[at..at + 2].copy_from_slice(&(len as u16).to_le_bytes());
            Ok(())
        })?;
        session.tree = u32_at(reply, 36)?;
        Ok(session)
    }

    /// Opens or makes a file or folder. Its handle, size and whether it is a folder.
    fn create(
        &mut self,
        buffer: &mut [u8],
        path: &str,
        access: u32,
        how: u32,
        options: u32,
    ) -> Result<(Handle, Entry)> {
        let reply = self.get(buffer, CREATE, |out| {
            out.put16(57)?;
            out.put16(0)?;
            out.put32(2)?;
            out.put64(0)?;
            out.put64(0)?;
            out.put32(access)?;
            out.put32(0)?;
            // Others may read, write and delete it meanwhile.
            out.put32(7)?;
            out.put32(how)?;
            out.put32(options)?;
            out.put16(HEADER as u16 + 56)?;
            let at = out.len;
            out.put16(0)?;
            out.put64(0)?;
            let name = path.chars().map(|c| if c == '/' { '\\' } else { c });
            let len = out.utf16(name)?;
            out.bytes[at..at + 2].copy_from_slice(&(len as u16).to_le_bytes());
            // There is always one byte.
            out.put(&[0])
        })?;
        let is_dir = u32_at(reply, HEADER + 56)? & ATTRIBUTE_DIR != 0;
        let size = if is_dir {
            0
        } else {
            u64_at(reply, HEADER + 48)?
        };
        Ok((number(reply, HEADER + 64)?, Entry { size, is_dir }))
    }

    fn close(&mut self, buffer: &mut [u8], handle: &Handle) -> Result<()> {
        self.get(buffer, CLOSE, |out| {
            out.put16(24)?;
            out.put(&[0; 6])?;
            out.put(handle)
        })
        .map(drop)
    }

    /// Changes something about an open file: `class` says what.
    fn set(
        &mut self,
        buffer: &mut [u8],
        handle: &Handle,
        class: u8,
        write: impl FnOnce(&mut Writer) -> Result<()>,
    ) -> Result<()> {
        self.get(buffer, SET_INFO, |out| {
            out.put16(33)?;
            out.put(&[1, class])?;
            let at = out.len;
            out.put32(0)?;
            out.put16(HEADER as u16 + 32)?;
            out.put16(0)?;
            out.put32(0)?;
            out.put(handle)?;
            let start = out.len;
            write(out)?;
            let len = (out.len - start) as u32;
            out.bytes[at..at + 4].copy_from_slice(&len.to_le_bytes());
            Ok(())
        })
        .map(drop)
    }

    /// Opens something, changes it and closes it.
    fn change(
        &mut self,
        buffer: &mut [u8],
        path: &str,
        class: u8,
        write: impl FnOnce(&mut Writer) -> Result<()>,
    ) -> Result<()> {
        let (handle, _) = self.create(buffer, path, ACCESS_DELETE, OPEN, 0)?;
        let result = self.set(buffer, &handle, class, write);
        self.close(buffer, &handle)?;
        result
    }
}

/// Calls `visit` for each entry in a part of a list.
pub(crate) fn entries(mut list: &[u8], visit: Visit) -> Result<()> {
    loop {
        let next = u32_at(list, 0)? as usize;
        let size = u64_at(list, 40)?;
        let is_dir = u32_at(list, 56)? & ATTRIBUTE_DIR != 0;
        let name = part(list, 64, u32_at(list, 60)? as usize)?;
        let units = name.as_chunks::<2>().0.iter().copied();
        let mut text = Text::<{ 3 * 256 }>::default();
        let fits = char::decode_utf16(units.map(u16::from_le_bytes))
            .try_for_each(|c| text.push(c.unwrap_or(char::REPLACEMENT_CHARACTER)))
            .is_ok();
        if fits && !matches!(&*text, "." | "..") {
            let size = if is_dir { 0 } else { size };
            visit(&text, Entry { size, is_dir });
        }
        if next == 0 {
            return Ok(());
        }
        list = list.get(next..).ok_or(errno::EIO)?;
    }
}

impl<'a, N: Network> Smb<'a, N> {
    /// `buffer` has [`BUFFER`] bytes.
    pub fn new(net: N, address: Address, buffer: &'a mut [u8]) -> Self {
        Self {
            net,
            address,
            session: None,
            reading: None,
            writing: None,
            buffer,
        }
    }

    /// Where something is in the share.
    fn place(&self, path: &str) -> Result<Path> {
        // They would be parts of the path, or have a meaning.
        if path.contains(['\\', ':', '*', '?', '"', '<', '>', '|'])
            || path.chars().any(char::is_control)
        {
            return Err(errno::EINVAL);
        }
        let root = self.address.folder.split_once('/').map_or("", |p| p.1);
        join(root, path)
    }

    /// Does something with the session, and again with a new one if the old one is gone.
    fn again<T>(
        &mut self,
        mut action: impl FnMut(&mut Session<N::Link>, &mut [u8]) -> Result<T>,
    ) -> Result<T> {
        loop {
            let old = self.session.is_some();
            if !old {
                let session = Session::open(&mut self.net, &self.address, self.buffer);
                self.session = Some(session.map_err(late)?);
            }
            let session = self.session.as_mut().ok_or(errno::ENOTCONN)?;
            match action(session, self.buffer) {
                Err(code) if is_lost(code) => {
                    self.forget();
                    if !old {
                        return Err(code);
                    }
                }
                Err(code @ (errno::EAGAIN | errno::ETIMEDOUT)) => {
                    // An answer may still come, for the wrong question.
                    self.forget();
                    return Err(late(code));
                }
                result => return result,
            }
        }
    }

    fn forget(&mut self) {
        (self.session, self.reading, self.writing) = (None, None, None);
    }

    fn end(&mut self, open: Option<Open>) -> Result<()> {
        let (Some(open), Some(session)) = (open, self.session.as_mut()) else {
            return Ok(());
        };
        session.close(self.buffer, &open.handle)
    }

    /// The file that is being written, or another one instead.
    fn open_to_write(&mut self, path: &str) -> Result<Open> {
        match self.writing.take() {
            Some(open) if *open.path == *path => return Ok(open),
            other => {
                let _ = self.end(other);
            }
        }
        let place = self.place(path)?;
        let (handle, entry) = self.again(|session, buffer| {
            session.create(buffer, &place, ACCESS_WRITE, OPEN, ONLY_FILE)
        })?;
        Ok(Open {
            path: Path::new(path)?,
            handle,
            size: entry.size,
        })
    }

    fn end_all(&mut self) {
        let (reading, writing) = (self.reading.take(), self.writing.take());
        let _ = self.end(reading);
        let _ = self.end(writing);
    }

    fn send(&mut self, handle: &Handle, mut offset: u64, data: &[u8]) -> Result<()> {
        let session = self.session.as_mut().ok_or(errno::ENOTCONN)?;
        for block in data.chunks(session.most_write) {
            let reply = session.get(self.buffer, WRITE, |out| {
                out.put16(49)?;
                out.put16(HEADER as u16 + 48)?;
                out.put32(block.len() as u32)?;
                out.put64(offset)?;
                out.put(handle)?;
                out.put(&[0; 16])?;
                out.put(block)
            })?;
            if u32_at(reply, HEADER + 4)? as usize != block.len() {
                return Err(FULL);
            }
            offset += block.len() as u64;
        }
        Ok(())
    }
}

fn late(code: isize) -> isize {
    match code {
        errno::EAGAIN => errno::ETIMEDOUT,
        code => code,
    }
}

impl<N: Network> Drive for Smb<'_, N> {
    fn open(&mut self) -> Result<()> {
        let root = self.place("")?;
        self.again(|session, buffer| {
            let (handle, _) = session.create(buffer, &root, ACCESS_READ, OPEN, ONLY_DIR)?;
            session.close(buffer, &handle)
        })
    }

    fn stat(&mut self, path: &str) -> Result<Entry> {
        if path.is_empty() {
            return Ok(Entry::DIR);
        }
        let place = self.place(path)?;
        self.again(|session, buffer| {
            let (handle, entry) = session.create(buffer, &place, ACCESS_ATTRIBUTES, OPEN, 0)?;
            session.close(buffer, &handle)?;
            Ok(entry)
        })
    }

    fn list(&mut self, path: &str, visit: Visit) -> Result<()> {
        let place = self.place(path)?;
        let mut visited = false;
        self.again(|session, buffer| {
            // With a new connection, everything would come again.
            if visited {
                return Err(errno::EIO);
            }
            let (handle, _) = session.create(buffer, &place, ACCESS_READ, OPEN, ONLY_DIR)?;
            let result = loop {
                let asked = session.ask(buffer, QUERY_DIRECTORY, |out| {
                    out.put16(33)?;
                    out.put(&[1, 0])?;
                    out.put32(0)?;
                    out.put(&handle)?;
                    out.put16(HEADER as u16 + 32)?;
                    out.put16(2)?;
                    out.put32(BLOCK as u32)?;
                    out.put(b"*\0")
                })?;
                let (status, len) = asked;
                match status {
                    0 => {}
                    NO_MORE_FILES => break Ok(()),
                    status => break Err(error(status)),
                }
                visited = true;
                let reply = &buffer[..len];
                let len = u32_at(reply, HEADER + 4)? as usize;
                entries(part(reply, u16_at(reply, HEADER + 2)?, len)?, &mut *visit)?;
            };
            session.close(buffer, &handle)?;
            result
        })
    }

    fn read(&mut self, path: &str, offset: u64, out: &mut [u8]) -> Result<usize> {
        let place = self.place(path)?;
        if self
            .reading
            .as_ref()
            .is_some_and(|open| *open.path != *path)
        {
            let old = self.reading.take();
            let _ = self.end(old);
        }
        let mut open = self.reading.take();
        let mut fresh = self.session.is_none();
        let done = self.again(|session, buffer| {
            // Handles end with their session.
            if core::mem::replace(&mut fresh, true) {
                open = None;
            }
            let handle = match &open {
                Some(open) => open.handle,
                None => {
                    let (handle, entry) =
                        session.create(buffer, &place, ACCESS_READ, OPEN, ONLY_FILE)?;
                    open = Some(Open {
                        path: Path::new(path)?,
                        handle,
                        size: entry.size,
                    });
                    handle
                }
            };
            let mut done = 0;
            while done < out.len() {
                let most = (out.len() - done).min(session.most_read);
                let (status, len) = session.ask(buffer, READ, |out| {
                    out.put16(49)?;
                    out.put(&[0x50, 0])?;
                    out.put32(most as u32)?;
                    out.put64(offset + done as u64)?;
                    out.put(&handle)?;
                    out.put(&[0; 17])
                })?;
                match status {
                    0 => {}
                    END_OF_FILE => break,
                    status => return Err(error(status)),
                }
                let reply = &buffer[..len];
                let at = usize::from(*reply.get(HEADER + 2).ok_or(errno::EIO)?);
                let data = part(reply, at, u32_at(reply, HEADER + 4)? as usize)?;
                if data.is_empty() {
                    break;
                }
                let place = out.get_mut(done..done + data.len()).ok_or(errno::EIO)?;
                place.copy_from_slice(data);
                done += data.len();
            }
            Ok(done)
        });
        let more = done.is_ok_and(|done| {
            open.as_ref()
                .is_some_and(|open| offset + (done as u64) < open.size)
        });
        if more {
            self.reading = open;
        } else {
            // The file is not in use any more.
            let _ = self.end(open);
        }
        done
    }

    fn write(&mut self, path: &str, data: &[u8]) -> Result<()> {
        self.create(path, data.len() as u64)?;
        if data.is_empty() {
            return Ok(());
        }
        self.write_at(path, 0, data)
    }

    fn create(&mut self, path: &str, size: u64) -> Result<()> {
        let place = self.place(path)?;
        self.end_all();
        let handle = self.again(|session, buffer| {
            let (handle, _) = session.create(buffer, &place, ACCESS_WRITE, REPLACE, ONLY_FILE)?;
            // Finds out early whether there is room.
            let result = session.set(buffer, &handle, 20, |out| out.put64(size));
            if result.is_err() || size == 0 {
                session.close(buffer, &handle)?;
            }
            result.map(|()| handle)
        })?;
        if size > 0 {
            self.writing = Some(Open {
                path: Path::new(path)?,
                handle,
                size,
            });
        }
        Ok(())
    }

    fn write_at(&mut self, path: &str, offset: u64, data: &[u8]) -> Result<()> {
        let open = self.open_to_write(path)?;
        let end = offset + data.len() as u64;
        let result = match end > open.size {
            true => Err(errno::EINVAL),
            false => self.send(&open.handle, offset, data),
        };
        match result {
            Ok(()) if end < open.size => self.writing = Some(open),
            // Some servers say only now that the disk is full.
            Ok(()) => return self.end(Some(open)),
            Err(code) if is_lost(code) || code == errno::EAGAIN => {
                self.forget();
                return Err(late(code));
            }
            Err(_) => {
                let _ = self.end(Some(open));
            }
        }
        result
    }

    fn modify(&mut self, path: &str, offset: u64, data: &[u8]) -> Result<()> {
        let mut open = self.open_to_write(path)?;
        let end = offset + data.len() as u64;
        let result = match offset > open.size {
            true => Err(errno::EINVAL),
            false => self.send(&open.handle, offset, data),
        };
        match result {
            Ok(()) => {
                open.size = open.size.max(end);
                self.writing = Some(open);
            }
            Err(code) if is_lost(code) || code == errno::EAGAIN => {
                self.forget();
                return Err(late(code));
            }
            Err(_) => {
                let _ = self.end(Some(open));
            }
        }
        result
    }

    fn shorten(&mut self, path: &str, size: u64) -> Result<()> {
        let open = self.open_to_write(path)?;
        let mut result = Ok(());
        if size < open.size {
            let session = self.session.as_mut().ok_or(errno::ENOTCONN)?;
            result = session.set(self.buffer, &open.handle, 20, |out| out.put64(size));
        }
        // Some servers say only now that the disk is full.
        result.and(self.end(Some(open)))
    }

    fn make_dir(&mut self, path: &str) -> Result<()> {
        let place = self.place(path)?;
        let made = self.again(|session, buffer| {
            let (handle, _) = session.create(buffer, &place, ACCESS_ATTRIBUTES, NEW, ONLY_DIR)?;
            session.close(buffer, &handle)
        });
        match made {
            Err(EXISTS) if self.stat(path)?.is_dir => Ok(()),
            made => made,
        }
    }

    fn remove(&mut self, path: &str) -> Result<()> {
        let place = self.place(path)?;
        self.end_all();
        self.again(|session, buffer| session.change(buffer, &place, 13, |out| out.put(&[1])))
    }

    fn rename(&mut self, from: &str, to: &str) -> Result<()> {
        let (from, to) = (self.place(from)?, self.place(to)?);
        self.end_all();
        self.again(|session, buffer| {
            session.change(buffer, &from, 10, |out| {
                out.put(&[0; 16])?;
                let at = out.len;
                out.put32(0)?;
                let len = out.utf16(to.chars().map(|c| if c == '/' { '\\' } else { c }))?;
                out.bytes[at..at + 4].copy_from_slice(&(len as u32).to_le_bytes());
                Ok(())
            })
        })
    }

    fn space(&mut self) -> Result<(u64, u64)> {
        let root = self.place("")?;
        self.again(|session, buffer| {
            let (handle, _) = session.create(buffer, &root, ACCESS_ATTRIBUTES, OPEN, 0)?;
            let reply = session.get(buffer, QUERY_INFO, |out| {
                out.put16(41)?;
                out.put(&[2, 3])?;
                out.put32(24)?;
                out.put(&[0; 16])?;
                out.put(&handle)?;
                out.put(&[0])
            });
            let found = reply.and_then(|reply| {
                let info = part(reply, u16_at(reply, HEADER + 2)?, 24)?;
                let unit = u64::from(u32_at(info, 16)?) * u64::from(u32_at(info, 20)?);
                let bytes = |at| u64_at(info, at).map(|units| units.saturating_mul(unit));
                Ok((bytes(0)?, bytes(8)?))
            });
            session.close(buffer, &handle)?;
            found
        })
    }

    fn close(&mut self) {
        self.end_all();
        self.forget();
    }
}
