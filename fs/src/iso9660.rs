//! Read-only ISO 9660, the file system of CDs and DVDs, with long names from Joliet (Windows
//! and macOS discs) or Rock Ridge (Unix discs).

use crate::disk::{Disk, Error, Result, SECTOR, u32_at};
use crate::{Entry, FileSystem, Visit};

const BLOCK: usize = 2048;
const SECTORS_PER_BLOCK: u64 = (BLOCK / SECTOR) as u64;
/// Volume descriptors start after 32 KiB that are left for booting.
const FIRST_DESCRIPTOR: u32 = 16;
const MAX_DESCRIPTORS: u32 = 16;

const PRIMARY: u8 = 1;
const SUPPLEMENTARY: u8 = 2;
const LAST: u8 = 255;

const DIR: u8 = 1 << 1;
const ASSOCIATED: u8 = 1 << 2;
const NAME_BYTES: usize = 255 * 3;

#[derive(Clone, Copy)]
struct Record {
    block: u32,
    size: u32,
    is_dir: bool,
}

impl Record {
    /// A directory record: length, extended length, block, size, date, flags, ..., name.
    fn parse(data: &[u8]) -> Result<Self> {
        if data.len() < 34 {
            return Err(Error::Damaged);
        }
        Ok(Self {
            block: u32_at(data, 2),
            size: u32_at(data, 10),
            is_dir: data[25] & DIR != 0,
        })
    }

    fn entry(self) -> Entry {
        Entry {
            size: if self.is_dir { 0 } else { self.size.into() },
            is_dir: self.is_dir,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Names {
    /// Short upper-case names, shown in lower case.
    Plain,
    /// `NM` entries in the system use area, after `skip` bytes.
    RockRidge { skip: usize },
    /// UCS-2 names of the supplementary tree.
    Joliet,
}

#[derive(Clone, Copy)]
pub struct Iso9660 {
    root: Record,
    names: Names,
    /// Name of the disc, filled up with spaces.
    label: [u8; 32],
}

/// A name as UTF-8.
struct Name {
    bytes: [u8; NAME_BYTES],
    len: usize,
}

impl Name {
    fn new() -> Self {
        Self {
            bytes: [0; NAME_BYTES],
            len: 0,
        }
    }

    fn push(&mut self, text: &[u8]) {
        let free = NAME_BYTES - self.len;
        let part = &text[..text.len().min(free)];
        self.bytes[self.len..][..part.len()].copy_from_slice(part);
        self.len += part.len();
    }

    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap_or("?")
    }
}

fn read_block(disk: &mut dyn Disk, block: u32, data: &mut [u8; BLOCK]) -> Result<()> {
    disk.read(u64::from(block) * SECTORS_PER_BLOCK, data)
}

impl Iso9660 {
    pub fn mount(disk: &mut dyn Disk) -> Result<Self> {
        let mut data = [0; BLOCK];
        let (mut primary, mut joliet) = (None, None);
        let mut label = [b' '; 32];
        for block in FIRST_DESCRIPTOR..FIRST_DESCRIPTOR + MAX_DESCRIPTORS {
            if u64::from(block + 1) * SECTORS_PER_BLOCK > disk.sectors() {
                break;
            }
            read_block(disk, block, &mut data)?;
            if &data[1..6] != b"CD001" {
                break;
            }
            let root = Record::parse(&data[156..190]);
            match data[0] {
                PRIMARY => {
                    primary = Some(root?);
                    label.copy_from_slice(&data[40..72]);
                }
                // Joliet marks itself with an escape sequence for UCS-2.
                SUPPLEMENTARY if data[88..90] == [0x25, 0x2F] => joliet = Some(root?),
                LAST => break,
                _ => {}
            }
        }
        let root = primary.ok_or(Error::Damaged)?;
        if !root.is_dir {
            return Err(Error::Damaged);
        }
        // Rock Ridge begins with an `SP` entry in the first record of the root.
        read_block(disk, root.block, &mut data)?;
        let first = &data[..usize::from(data[0]).clamp(34, BLOCK)];
        let use_area = system_use(first);
        let rock_ridge =
            use_area.len() >= 7 && &use_area[..2] == b"SP" && use_area[4..6] == [0xBE, 0xEF];
        // Joliet first: some discs (from macOS) have Rock Ridge without long names.
        Ok(match (joliet, rock_ridge) {
            (Some(root), _) if root.is_dir => Self {
                root,
                label,
                names: Names::Joliet,
            },
            (_, true) => Self {
                root,
                label,
                names: Names::RockRidge {
                    skip: usize::from(use_area[6]),
                },
            },
            _ => Self {
                root,
                label,
                names: Names::Plain,
            },
        })
    }

    /// Calls `visit` with the name and record of each entry of a directory until it returns
    /// `true`.
    fn each(
        &self,
        disk: &mut dyn Disk,
        dir: Record,
        visit: &mut dyn FnMut(&Name, Record) -> bool,
    ) -> Result<()> {
        if !dir.is_dir {
            return Err(Error::NotDir);
        }
        let mut data = [0; BLOCK];
        for i in 0..(dir.size as usize).div_ceil(BLOCK) {
            read_block(disk, dir.block + i as u32, &mut data)?;
            let mut at = 0;
            // Records do not cross blocks; the rest of a block is zero.
            while at < BLOCK && data[at] != 0 {
                let len = usize::from(data[at]);
                let record = data.get(at..at + len).ok_or(Error::Damaged)?;
                at += len;
                let name_len = usize::from(*record.get(32).ok_or(Error::Damaged)?);
                let raw = record.get(33..33 + name_len).ok_or(Error::Damaged)?;
                // The directory itself and its parent, and extra data of files.
                if raw == [0] || raw == [1] || record[25] & ASSOCIATED != 0 {
                    continue;
                }
                let name = self.name(record, raw);
                if name.len > 0 && visit(&name, Record::parse(record)?) {
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    fn name(&self, record: &[u8], raw: &[u8]) -> Name {
        let mut name = Name::new();
        if let Names::RockRidge { skip } = self.names {
            let mut area = system_use(record).get(skip..).unwrap_or(&[]);
            while area.len() >= 4 {
                let len = usize::from(area[2]);
                let Some(entry) = area.get(..len).filter(|_| len >= 4) else {
                    break;
                };
                // Flags 2 and 4 mean `.` and `..`, which are not listed.
                if &entry[..2] == b"NM" && len >= 5 && entry[4] & 0b110 == 0 {
                    name.push(&entry[5..]);
                }
                area = &area[len..];
            }
            if name.len > 0 {
                return name;
            }
        }
        // Without the version (`;1`).
        let end = |len| raw[..len].iter().rposition(|&b| b == b';').unwrap_or(len);
        if self.names == Names::Joliet {
            let units = raw
                .as_chunks::<2>()
                .0
                .iter()
                .map(|p| u16::from_be_bytes(*p));
            let mut text = [0; 4];
            for c in char::decode_utf16(units) {
                let c = c.unwrap_or(char::REPLACEMENT_CHARACTER);
                if c == ';' {
                    break;
                }
                name.push(c.encode_utf8(&mut text).as_bytes());
            }
        } else {
            let raw = &raw[..end(raw.len())];
            // Files without an extension keep the dot.
            let raw = raw.strip_suffix(b".").unwrap_or(raw);
            for &b in raw {
                name.push(&[b.to_ascii_lowercase()]);
            }
        }
        name
    }

    /// Record of the file or directory at `path`.
    fn find(&self, disk: &mut dyn Disk, path: &str) -> Result<Record> {
        let mut record = self.root;
        for part in path.split('/').filter(|p| !p.is_empty()) {
            let mut found = None;
            self.each(disk, record, &mut |name, entry| {
                let same = name.as_str().eq_ignore_ascii_case(part);
                if same {
                    found = Some(entry);
                }
                same
            })?;
            record = found.ok_or(Error::NotFound)?;
        }
        Ok(record)
    }
}

/// System use area of a directory record: after the name, which is padded to an even length.
fn system_use(record: &[u8]) -> &[u8] {
    let Some(&name_len) = record.get(32) else {
        return &[];
    };
    let start = 33 + usize::from(name_len) + usize::from(name_len % 2 == 0);
    record.get(start..).unwrap_or(&[])
}

impl FileSystem for Iso9660 {
    fn name(&self) -> &'static str {
        "ISO9660"
    }

    fn label(&self) -> &str {
        let label = core::str::from_utf8(&self.label).unwrap_or("");
        let label = label.trim_matches([' ', '\0']);
        // It becomes part of a line of text.
        if label.contains(char::is_control) {
            ""
        } else {
            label
        }
    }

    fn writable(&self) -> bool {
        false
    }

    fn free_bytes(&mut self, _: &mut dyn Disk) -> Result<u64> {
        Ok(0)
    }

    fn stat(&mut self, disk: &mut dyn Disk, path: &str) -> Result<Entry> {
        self.find(disk, path).map(Record::entry)
    }

    fn list(&mut self, disk: &mut dyn Disk, path: &str, visit: Visit) -> Result<()> {
        let dir = self.find(disk, path)?;
        self.each(disk, dir, &mut |name, entry| {
            visit(name.as_str(), entry.entry());
            false
        })
    }

    fn read(
        &mut self,
        disk: &mut dyn Disk,
        path: &str,
        offset: u64,
        out: &mut [u8],
    ) -> Result<usize> {
        let file = self.find(disk, path)?;
        if file.is_dir {
            return Err(Error::IsDir);
        }
        let left = u64::from(file.size).saturating_sub(offset);
        let len = out.len().min(left as usize);
        let start = u64::from(file.block) * BLOCK as u64 + offset;
        let mut done = 0;
        while done < len {
            let at = start + done as u64;
            let (lba, skip) = (at / SECTOR as u64, (at % SECTOR as u64) as usize);
            if skip == 0 && len - done >= SECTOR {
                let bytes = (len - done) / SECTOR * SECTOR;
                disk.read(lba, &mut out[done..done + bytes])?;
                done += bytes;
            } else {
                let mut sector = [0; SECTOR];
                disk.read(lba, &mut sector)?;
                let part = (SECTOR - skip).min(len - done);
                out[done..done + part].copy_from_slice(&sector[skip..skip + part]);
                done += part;
            }
        }
        Ok(len)
    }
}
