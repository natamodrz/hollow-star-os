//! Zero-allocation Multiboot1 and Multiboot2 BootInfo parser.

use crate::mem::{MemoryKind, MemoryRegion, PhysAddr};

/// Magic value passed in `EAX` by Multiboot1 bootloaders (`qemu -kernel`, GRUB Legacy).
pub const MULTIBOOT1_BOOTLOADER_MAGIC: u32 = 0x2BAD_B002;
/// Magic value passed in `EAX` by Multiboot2 bootloaders (GRUB2).
pub const MULTIBOOT2_BOOTLOADER_MAGIC: u32 = 0x36D7_6289;

const MAX_MEMORY_REGIONS: usize = 64;
const MAX_STR_LEN: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BootProtocol {
    Unknown,
    Multiboot1,
    Multiboot2,
    Uefi,
}

impl BootProtocol {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "Unknown",
            Self::Multiboot1 => "Multiboot1",
            Self::Multiboot2 => "Multiboot2",
            Self::Uefi => "UEFI",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BootParseError {
    InvalidMagic,
    NullPointer,
    MalformedStructure,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FramebufferInfo {
    pub addr: u64,
    pub pitch: u32,
    pub width: u32,
    pub height: u32,
    pub bpp: u8,
    /// Lowest bit and number of bits of red, green and blue.
    pub colors: [(u8, u8); 3],
}

impl FramebufferInfo {
    /// Size of the pixel memory.
    pub const fn bytes(&self) -> usize {
        self.pitch as usize * self.height as usize
    }

    /// Reads the fields that both Multiboot versions store in the same order, with the color
    /// format at `colors`. `None` for text and palette modes.
    fn parse(fields: &[u8], colors: usize) -> Option<Self> {
        const RGB: u8 = 1;
        let color = |i: usize| {
            let at = colors + i * 2;
            Some((*fields.get(at)?, *fields.get(at + 1)?))
        };
        let screen = Self {
            addr: read_u64(fields, 0)?,
            pitch: read_u32(fields, 8)?,
            width: read_u32(fields, 12)?,
            height: read_u32(fields, 16)?,
            bpp: *fields.get(20)?,
            colors: [color(0)?, color(1)?, color(2)?],
        };
        let usable = screen.addr != 0 && screen.width > 0 && screen.height > 0;
        (usable && fields.get(21) == Some(&RGB)).then_some(screen)
    }
}

/// Hardware-independent boot metadata extracted from Multiboot1, Multiboot2, or UEFI.
#[derive(Clone, Copy)]
pub struct BootInfo {
    pub protocol: BootProtocol,
    pub mem_lower_kb: u32,
    pub mem_upper_kb: u32,
    pub region_count: usize,
    pub regions: [MemoryRegion; MAX_MEMORY_REGIONS],
    pub framebuffer: Option<FramebufferInfo>,
    pub rsdp_phys: Option<u64>,
    /// Start and size of the disk image that the bootloader put into memory.
    pub ramdisk: Option<(u64, u64)>,
    loader_name: [u8; MAX_STR_LEN],
    loader_name_len: u8,
    cmdline: [u8; MAX_STR_LEN],
    cmdline_len: u8,
}

impl BootInfo {
    pub const fn empty(protocol: BootProtocol) -> Self {
        Self {
            protocol,
            mem_lower_kb: 0,
            mem_upper_kb: 0,
            region_count: 0,
            regions: [MemoryRegion::EMPTY; MAX_MEMORY_REGIONS],
            framebuffer: None,
            rsdp_phys: None,
            ramdisk: None,
            loader_name: [0; MAX_STR_LEN],
            loader_name_len: 0,
            cmdline: [0; MAX_STR_LEN],
            cmdline_len: 0,
        }
    }

    pub fn regions(&self) -> &[MemoryRegion] {
        &self.regions[..self.region_count]
    }

    pub fn total_usable_ram_bytes(&self) -> u64 {
        let mut total = 0u64;
        for r in self.regions() {
            if r.kind == MemoryKind::UsableRam {
                total = total.saturating_add(r.size);
            }
        }
        if total == 0 && self.mem_upper_kb > 0 {
            total = (u64::from(self.mem_lower_kb) + u64::from(self.mem_upper_kb)) * 1024;
        }
        total
    }

    pub fn loader_name_str(&self) -> &str {
        let len = (self.loader_name_len as usize).min(MAX_STR_LEN);
        core::str::from_utf8(&self.loader_name[..len]).unwrap_or("")
    }

    pub fn cmdline_str(&self) -> &str {
        let len = (self.cmdline_len as usize).min(MAX_STR_LEN);
        core::str::from_utf8(&self.cmdline[..len]).unwrap_or("")
    }

    fn push_region(&mut self, region: MemoryRegion) {
        if region.size == 0 || self.region_count >= MAX_MEMORY_REGIONS {
            return;
        }
        self.regions[self.region_count] = region;
        self.region_count += 1;
    }

    /// Reads the first and the last address of a module.
    fn set_ramdisk(&mut self, bytes: &[u8], at: usize) {
        if let (Some(start), Some(end)) = (read_u32(bytes, at), read_u32(bytes, at + 4))
            && end > start
        {
            self.ramdisk = Some((start.into(), (end - start).into()));
        }
    }

    fn set_loader_name(&mut self, bytes: &[u8]) {
        let n = trim_nul(bytes).len().min(MAX_STR_LEN);
        self.loader_name[..n].copy_from_slice(&bytes[..n]);
        self.loader_name_len = n as u8;
    }

    fn set_cmdline(&mut self, bytes: &[u8]) {
        let n = trim_nul(bytes).len().min(MAX_STR_LEN);
        self.cmdline[..n].copy_from_slice(&bytes[..n]);
        self.cmdline_len = n as u8;
    }

    /// Parses raw Multiboot1 or Multiboot2 information given `magic` and physical pointer `addr`.
    ///
    /// # Safety
    ///
    /// `addr` must point to a valid identity-mapped Multiboot1 or Multiboot2 info structure
    /// supplied by the bootloader, and any referenced mmap/string pointers must be readable.
    pub unsafe fn from_multiboot(magic: u32, addr: usize) -> Result<Self, BootParseError> {
        if addr == 0 {
            return Err(BootParseError::NullPointer);
        }
        match magic {
            MULTIBOOT1_BOOTLOADER_MAGIC => {
                // SAFETY: Caller guarantees `addr` points to a valid Multiboot1 info structure (116 B).
                let hdr = unsafe { core::slice::from_raw_parts(addr as *const u8, 116) };
                let mut info = Self::empty(BootProtocol::Multiboot1);
                let flags = read_u32(hdr, 0x00).ok_or(BootParseError::MalformedStructure)?;

                if (flags & (1 << 0)) != 0 {
                    info.mem_lower_kb = read_u32(hdr, 0x04).unwrap_or(0);
                    info.mem_upper_kb = read_u32(hdr, 0x08).unwrap_or(0);
                }

                if (flags & (1 << 2)) != 0
                    && let Some(ptr) = read_u32(hdr, 0x10)
                    && ptr != 0
                {
                    // SAFETY: Bootloader provided a NUL-terminated ASCII cmdline string.
                    let s = unsafe { read_cstr_bounded(ptr as usize, MAX_STR_LEN) };
                    info.set_cmdline(s);
                }

                if (flags & (1 << 6)) != 0
                    && let (Some(mmap_len), Some(mmap_addr)) =
                        (read_u32(hdr, 0x2C), read_u32(hdr, 0x30))
                    && mmap_addr != 0
                    && mmap_len > 0
                {
                    let capped_len = (mmap_len as usize).min(16 * 1024);
                    // SAFETY: `mmap_addr..mmap_addr+mmap_len` is bootloader-mapped memory map data.
                    let mmap =
                        unsafe { core::slice::from_raw_parts(mmap_addr as *const u8, capped_len) };
                    parse_multiboot1_mmap(mmap, &mut info);
                }

                if (flags & (1 << 9)) != 0
                    && let Some(ptr) = read_u32(hdr, 0x40)
                    && ptr != 0
                {
                    // SAFETY: Bootloader provided a NUL-terminated ASCII bootloader name.
                    let s = unsafe { read_cstr_bounded(ptr as usize, MAX_STR_LEN) };
                    info.set_loader_name(s);
                }

                if (flags & (1 << 3)) != 0
                    && read_u32(hdr, 0x14).is_some_and(|count| count > 0)
                    && let Some(list) = read_u32(hdr, 0x18)
                {
                    // SAFETY: the list has at least one entry of 16 bytes.
                    let first =
                        unsafe { core::slice::from_raw_parts(list as usize as *const u8, 16) };
                    info.set_ramdisk(first, 0);
                }

                if (flags & (1 << 12)) != 0 {
                    info.framebuffer = FramebufferInfo::parse(&hdr[0x58..], 0x16);
                }

                if info.region_count == 0 && info.mem_upper_kb > 0 {
                    info.push_region(MemoryRegion {
                        base: PhysAddr(0),
                        size: u64::from(info.mem_lower_kb) * 1024,
                        kind: MemoryKind::UsableRam,
                    });
                    info.push_region(MemoryRegion {
                        base: PhysAddr(0x0010_0000),
                        size: u64::from(info.mem_upper_kb) * 1024,
                        kind: MemoryKind::UsableRam,
                    });
                }

                Ok(info)
            }
            MULTIBOOT2_BOOTLOADER_MAGIC => {
                // SAFETY: Multiboot2 header begins with `(total_size: u32, reserved: u32)`.
                let total_size = unsafe { core::ptr::read_unaligned(addr as *const u32) } as usize;
                if !(8..=256 * 1024).contains(&total_size) {
                    return Err(BootParseError::MalformedStructure);
                }
                // SAFETY: `addr..addr+total_size` is the contiguous Multiboot2 information table.
                let bytes = unsafe { core::slice::from_raw_parts(addr as *const u8, total_size) };
                Self::parse_multiboot2_bytes(bytes, Some(addr as u64))
            }
            _ => Err(BootParseError::InvalidMagic),
        }
    }

    /// Parses an in-memory Multiboot2 info byte slice (also usable in host unit tests).
    pub fn parse_multiboot2_bytes(
        bytes: &[u8],
        base_phys: Option<u64>,
    ) -> Result<Self, BootParseError> {
        let total_size = read_u32(bytes, 0).ok_or(BootParseError::MalformedStructure)? as usize;
        if total_size < 8 || total_size > bytes.len() {
            return Err(BootParseError::MalformedStructure);
        }

        let mut info = Self::empty(BootProtocol::Multiboot2);
        let mut offset = 8usize;

        while offset + 8 <= total_size {
            let tag_type = read_u32(bytes, offset).ok_or(BootParseError::MalformedStructure)?;
            let tag_size =
                read_u32(bytes, offset + 4).ok_or(BootParseError::MalformedStructure)? as usize;

            if tag_type == 0 {
                break;
            }
            if tag_size < 8 || offset.saturating_add(tag_size) > total_size {
                return Err(BootParseError::MalformedStructure);
            }

            let tag = &bytes[offset..offset + tag_size];
            match tag_type {
                1 => info.set_cmdline(&tag[8..]),
                2 => info.set_loader_name(&tag[8..]),
                4 => {
                    info.mem_lower_kb = read_u32(tag, 8).unwrap_or(0);
                    info.mem_upper_kb = read_u32(tag, 12).unwrap_or(0);
                }
                6 => {
                    if let Some(entry_size) = read_u32(tag, 8) {
                        let es = entry_size as usize;
                        if es >= 24 {
                            let mut pos = 16usize;
                            while pos + 24 <= tag.len() {
                                if let (Some(base), Some(len), Some(kind)) = (
                                    read_u64(tag, pos),
                                    read_u64(tag, pos + 8),
                                    read_u32(tag, pos + 16),
                                ) {
                                    info.push_region(MemoryRegion {
                                        base: PhysAddr(base),
                                        size: len,
                                        kind: map_e820_kind(kind),
                                    });
                                }
                                pos += es;
                            }
                        }
                    }
                }
                3 if info.ramdisk.is_none() => info.set_ramdisk(tag, 8),
                8 => info.framebuffer = FramebufferInfo::parse(&tag[8..], 24),
                14 | 15 => {
                    if tag.len() >= 28
                        && &tag[8..16] == b"RSD PTR "
                        && let Some(base) = base_phys
                    {
                        info.rsdp_phys = Some(base + offset as u64 + 8);
                    }
                }
                _ => {}
            }

            let aligned = (tag_size + 7) & !7;
            offset = offset.saturating_add(aligned);
        }

        Ok(info)
    }

    /// Parses a Multiboot1 `mmap` buffer directly (exposed for unit tests).
    pub fn parse_multiboot1_mmap_bytes(mmap: &[u8]) -> Self {
        let mut info = Self::empty(BootProtocol::Multiboot1);
        parse_multiboot1_mmap(mmap, &mut info);
        info
    }
}

fn parse_multiboot1_mmap(mmap: &[u8], info: &mut BootInfo) {
    let mut off = 0usize;
    while off + 24 <= mmap.len() {
        let entry_size = match read_u32(mmap, off) {
            Some(s) if s >= 20 => s as usize,
            _ => break,
        };
        if off + 4 + entry_size > mmap.len() {
            break;
        }
        if let (Some(base), Some(len), Some(kind)) = (
            read_u64(mmap, off + 4),
            read_u64(mmap, off + 12),
            read_u32(mmap, off + 20),
        ) {
            info.push_region(MemoryRegion {
                base: PhysAddr(base),
                size: len,
                kind: map_e820_kind(kind),
            });
        }
        off += 4 + entry_size;
    }
}

const fn map_e820_kind(raw: u32) -> MemoryKind {
    match raw {
        1 => MemoryKind::UsableRam,
        3 => MemoryKind::AcpiReclaimable,
        4 => MemoryKind::AcpiNvs,
        5 => MemoryKind::BadMemory,
        _ => MemoryKind::Reserved,
    }
}

fn trim_nul(bytes: &[u8]) -> &[u8] {
    match bytes.iter().position(|&b| b == 0) {
        Some(idx) => &bytes[..idx],
        None => bytes,
    }
}

/// # Safety
/// `addr` must point to readable memory containing up to `max_len` bytes or a NUL byte.
unsafe fn read_cstr_bounded(addr: usize, max_len: usize) -> &'static [u8] {
    let ptr = addr as *const u8;
    let mut len = 0usize;
    while len < max_len {
        // SAFETY: Caller guarantees string memory up to NUL is mapped and readable.
        let b = unsafe { core::ptr::read_volatile(ptr.add(len)) };
        if b == 0 {
            break;
        }
        len += 1;
    }
    // SAFETY: `len <= max_len` bytes before NUL are valid and static during early boot.
    unsafe { core::slice::from_raw_parts(ptr, len) }
}

fn read_u32(buf: &[u8], off: usize) -> Option<u32> {
    let s = buf.get(off..off + 4)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn read_u64(buf: &[u8], off: usize) -> Option<u64> {
    let s = buf.get(off..off + 8)?;
    Some(u64::from_le_bytes([
        s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_multiboot1_mmap_extracts_regions() {
        let mut buf = [0u8; 48];
        // Entry 0: size=20, base=0, len=640 KiB, type=1 (UsableRam)
        buf[0..4].copy_from_slice(&20u32.to_le_bytes());
        buf[4..12].copy_from_slice(&0u64.to_le_bytes());
        buf[12..20].copy_from_slice(&(640 * 1024u64).to_le_bytes());
        buf[20..24].copy_from_slice(&1u32.to_le_bytes());
        // Entry 1: size=20, base=1 MiB, len=255 MiB, type=1 (UsableRam)
        buf[24..28].copy_from_slice(&20u32.to_le_bytes());
        buf[28..36].copy_from_slice(&0x10_0000u64.to_le_bytes());
        buf[36..44].copy_from_slice(&(255 * 1024 * 1024u64).to_le_bytes());
        buf[44..48].copy_from_slice(&1u32.to_le_bytes());

        let info = BootInfo::parse_multiboot1_mmap_bytes(&buf);
        assert_eq!(info.protocol, BootProtocol::Multiboot1);
        assert_eq!(info.regions().len(), 2);
        assert_eq!(
            info.total_usable_ram_bytes(),
            (640 * 1024) + (255 * 1024 * 1024)
        );
    }

    #[test]
    fn parse_multiboot2_tags_extracts_name_mmap_and_rsdp() {
        let mut mb2 = [0u8; 128];
        // Header: total_size = 112, reserved = 0
        mb2[0..4].copy_from_slice(&112u32.to_le_bytes());

        // Tag 2 (bootloader name = "GRUB2\0") at off=8, size=14 -> padded to 16 (next=24)
        mb2[8..12].copy_from_slice(&2u32.to_le_bytes());
        mb2[12..16].copy_from_slice(&14u32.to_le_bytes());
        mb2[16..22].copy_from_slice(b"GRUB2\0");

        // Tag 6 (mmap, 1 entry) at off=24, size=40 -> next=64
        mb2[24..28].copy_from_slice(&6u32.to_le_bytes());
        mb2[28..32].copy_from_slice(&40u32.to_le_bytes());
        mb2[32..36].copy_from_slice(&24u32.to_le_bytes()); // entry_size
        mb2[40..48].copy_from_slice(&0x10_0000u64.to_le_bytes());
        mb2[48..56].copy_from_slice(&(512 * 1024 * 1024u64).to_le_bytes());
        mb2[56..60].copy_from_slice(&1u32.to_le_bytes());

        // Tag 14 (ACPI old RSDP) at off=64, size=28 -> padded to 32 (next=96)
        mb2[64..68].copy_from_slice(&14u32.to_le_bytes());
        mb2[68..72].copy_from_slice(&28u32.to_le_bytes());
        mb2[72..80].copy_from_slice(b"RSD PTR ");

        // End tag at off=96, size=8 -> total=104 (fits within 112)
        mb2[96..100].copy_from_slice(&0u32.to_le_bytes());
        mb2[100..104].copy_from_slice(&8u32.to_le_bytes());

        let info = BootInfo::parse_multiboot2_bytes(&mb2, Some(0x2000)).expect("valid mb2");
        assert_eq!(info.loader_name_str(), "GRUB2");
        assert_eq!(info.regions().len(), 1);
        assert_eq!(info.total_usable_ram_bytes(), 512 * 1024 * 1024);
        assert_eq!(info.rsdp_phys, Some(0x2000 + 64 + 8));
    }

    #[test]
    fn parse_multiboot2_screen_and_ramdisk() {
        let mut mb2 = [0u8; 80];
        mb2[0..4].copy_from_slice(&80u32.to_le_bytes());

        // Tag 3 (module without a name) at off=8, size=17 -> next=32
        mb2[8..12].copy_from_slice(&3u32.to_le_bytes());
        mb2[12..16].copy_from_slice(&17u32.to_le_bytes());
        mb2[16..20].copy_from_slice(&0x20_0000u32.to_le_bytes());
        mb2[20..24].copy_from_slice(&0x30_0000u32.to_le_bytes());

        // Tag 8 (1024x600, 32 bits, blue in the lowest byte) at off=32, size=38 -> next=72
        mb2[32..36].copy_from_slice(&8u32.to_le_bytes());
        mb2[36..40].copy_from_slice(&38u32.to_le_bytes());
        mb2[40..48].copy_from_slice(&0xE000_0000u64.to_le_bytes());
        mb2[48..52].copy_from_slice(&4096u32.to_le_bytes());
        mb2[52..56].copy_from_slice(&1024u32.to_le_bytes());
        mb2[56..60].copy_from_slice(&600u32.to_le_bytes());
        mb2[60..62].copy_from_slice(&[32, 1]);
        mb2[64..70].copy_from_slice(&[16, 8, 8, 8, 0, 8]);

        let info = BootInfo::parse_multiboot2_bytes(&mb2, None).expect("valid mb2");
        assert_eq!(info.ramdisk, Some((0x20_0000, 0x10_0000)));
        let screen = info.framebuffer.expect("a screen");
        assert_eq!((screen.width, screen.height, screen.bpp), (1024, 600, 32));
        assert_eq!(screen.colors, [(16, 8), (8, 8), (0, 8)]);
        assert_eq!(screen.bytes(), 4096 * 600);

        // Text mode is not a screen.
        mb2[61] = 2;
        let info = BootInfo::parse_multiboot2_bytes(&mb2, None).expect("valid mb2");
        assert_eq!(info.framebuffer, None);
    }
}
