//! Safe CPUID vendor and processor brand probing for x86 / x86_64.

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
use core::arch::asm;

#[derive(Debug, Clone, Copy, Default)]
pub struct CpuidResult {
    pub eax: u32,
    pub ebx: u32,
    pub ecx: u32,
    pub edx: u32,
}

#[cfg(target_arch = "x86")]
pub fn cpuid(leaf: u32, subleaf: u32) -> CpuidResult {
    let eax: u32;
    let mut ebx_tmp: u32 = 0;
    let ecx: u32;
    let edx: u32;
    // SAFETY: `i686` processors support `CPUID`. Preserving `ebx` via `xchg` satisfies LLVM register rules.
    unsafe {
        asm!(
            "xchg ebx, {ebx_tmp}",
            "cpuid",
            "xchg ebx, {ebx_tmp}",
            ebx_tmp = inout(reg) ebx_tmp,
            inout("eax") leaf => eax,
            inout("ecx") subleaf => ecx,
            out("edx") edx,
            options(nomem, nostack)
        );
    }
    CpuidResult {
        eax,
        ebx: ebx_tmp,
        ecx,
        edx,
    }
}

#[cfg(target_arch = "x86_64")]
pub fn cpuid(leaf: u32, subleaf: u32) -> CpuidResult {
    let eax: u32;
    let mut ebx_tmp: u64 = 0;
    let ecx: u32;
    let edx: u32;
    // SAFETY: All `x86_64` processors support `CPUID`. Preserving `rbx` via `xchg` satisfies LLVM register rules.
    unsafe {
        asm!(
            "xchg rbx, {ebx_tmp}",
            "cpuid",
            "xchg rbx, {ebx_tmp}",
            ebx_tmp = inout(reg) ebx_tmp,
            inout("eax") leaf => eax,
            inout("ecx") subleaf => ecx,
            out("edx") edx,
            options(nomem, nostack)
        );
    }
    CpuidResult {
        eax,
        ebx: ebx_tmp as u32,
        ecx,
        edx,
    }
}

#[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
pub fn cpuid(_leaf: u32, _subleaf: u32) -> CpuidResult {
    CpuidResult::default()
}

pub fn probe_cpu_identity() -> ([u8; 12], [u8; 48], u8) {
    let leaf0 = cpuid(0, 0);
    let mut vendor = [0u8; 12];
    vendor[0..4].copy_from_slice(&leaf0.ebx.to_le_bytes());
    vendor[4..8].copy_from_slice(&leaf0.edx.to_le_bytes());
    vendor[8..12].copy_from_slice(&leaf0.ecx.to_le_bytes());

    let mut brand = [0u8; 48];
    let mut brand_len = 0u8;
    let max_ext = cpuid(0x8000_0000, 0).eax;
    if max_ext >= 0x8000_0004 {
        for i in 0..3 {
            let r = cpuid(0x8000_0002 + i, 0);
            let off = (i as usize) * 16;
            brand[off..off + 4].copy_from_slice(&r.eax.to_le_bytes());
            brand[off + 4..off + 8].copy_from_slice(&r.ebx.to_le_bytes());
            brand[off + 8..off + 12].copy_from_slice(&r.ecx.to_le_bytes());
            brand[off + 12..off + 16].copy_from_slice(&r.edx.to_le_bytes());
        }
        brand_len = brand.iter().position(|&b| b == 0).unwrap_or(48) as u8;
    }

    (vendor, brand, brand_len)
}

/// Local APIC ID of the calling CPU.
pub fn boot_apic_id() -> u32 {
    cpuid(1, 0).ebx >> 24
}

/// `true` when the Local APIC exists, is enabled by the firmware and uses MMIO (not x2APIC).
pub fn has_usable_lapic() -> bool {
    const FEATURE_MSR: u32 = 1 << 5;
    const FEATURE_APIC: u32 = 1 << 9;
    const APIC_BASE_X2APIC: u32 = 1 << 10;
    const APIC_BASE_ENABLED: u32 = 1 << 11;

    let needed = FEATURE_MSR | FEATURE_APIC;
    cpuid(1, 0).edx & needed == needed
        && read_apic_base() & (APIC_BASE_X2APIC | APIC_BASE_ENABLED) == APIC_BASE_ENABLED
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
fn read_apic_base() -> u32 {
    const IA32_APIC_BASE: u32 = 0x1B;
    let low: u32;
    // SAFETY: CPUID reported MSR and APIC support, so `IA32_APIC_BASE` exists (P6 and later).
    unsafe {
        asm!("rdmsr", in("ecx") IA32_APIC_BASE, out("eax") low, out("edx") _,
             options(nomem, nostack, preserves_flags));
    }
    low
}

#[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
fn read_apic_base() -> u32 {
    0
}
