//! ACPI Root System Description Pointer (RSDP) discovery for PC / netbooks.

const RSDP_SIGNATURE: &[u8; 8] = b"RSD PTR ";

/// Validates an ACPI v1 (20-byte) or v2 (36-byte) RSDP candidate in physical memory.
///
/// # Safety
///
/// `phys` must point to at least 36 bytes of readable identity-mapped memory.
pub unsafe fn validate_rsdp_at(phys: usize) -> bool {
    // SAFETY: Caller guarantees `phys..phys+36` is readable BIOS/ACPI memory.
    let bytes = unsafe { core::slice::from_raw_parts(phys as *const u8, 36) };
    if &bytes[0..8] != RSDP_SIGNATURE {
        return false;
    }
    let sum_v1 = bytes[0..20].iter().fold(0u8, |acc, &b| acc.wrapping_add(b));
    if sum_v1 != 0 {
        return false;
    }
    let revision = bytes[15];
    if revision >= 2 {
        let sum_v2 = bytes[0..36].iter().fold(0u8, |acc, &b| acc.wrapping_add(b));
        return sum_v2 == 0;
    }
    true
}

/// Scans standard BIOS regions (EBDA + `0xE0000..=0xFFFFF`) for an ACPI RSDP.
pub fn find_rsdp(boot_hint: Option<u64>) -> Option<u64> {
    if let Some(hint) = boot_hint
        && hint != 0
        && hint < 0x1_0000_0000
    {
        // SAFETY: Bootloader-reported RSDP hint is within low 4 GiB identity-mapped RAM.
        if unsafe { validate_rsdp_at(hint as usize) } {
            return Some(hint);
        }
    }

    // Check 1 KiB of Extended BIOS Data Area pointed to by BDA word at 0x040E.
    // SAFETY: Physical address `0x040E` is the standard BIOS Data Area EBDA segment word.
    let ebda_seg = unsafe { core::ptr::read_unaligned(0x040E as *const u16) };
    let ebda_base = usize::from(ebda_seg) << 4;
    if (0x80000..0xA0000).contains(&ebda_base) {
        for off in (0..1024).step_by(16) {
            // SAFETY: EBDA 1 KiB range is low conventional BIOS memory.
            if unsafe { validate_rsdp_at(ebda_base + off) } {
                return Some((ebda_base + off) as u64);
            }
        }
    }

    // Scan main BIOS ROM area `0xE0000 .. 0x100000` on 16-byte boundaries.
    for addr in (0x000E_0000usize..0x0010_0000usize).step_by(16) {
        // SAFETY: `0xE0000..0xFFFFF` is standard BIOS ROM memory below 1 MiB.
        if unsafe { validate_rsdp_at(addr) } {
            return Some(addr as u64);
        }
    }

    None
}
