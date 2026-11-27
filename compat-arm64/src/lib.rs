#![cfg_attr(not(test), no_std)]

//! Transparent ARM64 (`.hsapp`) binary compatibility layer for Hollow Star OS.
//!
//! Dispatches native `EM_386` / `EM_X86_64` executables directly in Ring 3
//! while preparing `EM_AARCH64` binaries from `hollow-star-os-plus` for
//! software translation and `svc #0` -> `delta-abi` syscall bridging in M7.

use delta_abi::elf_machine::{EM_386, EM_AARCH64, EM_X86_64};

/// Target execution mode selected by inspecting an `.hsapp/exec` ELF header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecArch {
    NativeX86,
    NativeX86_64,
    Arm64Translated,
    Unsupported(u16),
}

/// Inspects an ELF header (`e_ident[0..4] == "\x7FELF"`) and classifies its execution path.
pub fn classify_elf_exec(elf_bytes: &[u8]) -> Option<ExecArch> {
    if elf_bytes.len() < 20 || &elf_bytes[0..4] != b"\x7FELF" {
        return None;
    }
    let machine = u16::from_le_bytes([elf_bytes[18], elf_bytes[19]]);
    Some(match machine {
        EM_386 => ExecArch::NativeX86,
        EM_X86_64 => ExecArch::NativeX86_64,
        EM_AARCH64 => ExecArch::Arm64Translated,
        other => ExecArch::Unsupported(other),
    })
}

/// Virtual AArch64 guest register file used by the M7 ARM64 interpreter/DBT runtime.
#[derive(Debug, Clone, Copy, Default)]
#[repr(C)]
pub struct AArch64State {
    pub x: [u64; 31],
    pub sp: u64,
    pub pc: u64,
    pub nzcv: u32,
    pub tpidr_el0: u64,
}

impl AArch64State {
    pub const fn new(entry_pc: u64, stack_sp: u64) -> Self {
        Self {
            x: [0; 31],
            sp: stack_sp,
            pc: entry_pc,
            nzcv: 0,
            tpidr_el0: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_native_and_arm64_elf_headers() {
        let mut elf = [0u8; 64];
        elf[0..4].copy_from_slice(b"\x7FELF");

        elf[18..20].copy_from_slice(&EM_386.to_le_bytes());
        assert_eq!(classify_elf_exec(&elf), Some(ExecArch::NativeX86));

        elf[18..20].copy_from_slice(&EM_X86_64.to_le_bytes());
        assert_eq!(classify_elf_exec(&elf), Some(ExecArch::NativeX86_64));

        elf[18..20].copy_from_slice(&EM_AARCH64.to_le_bytes());
        assert_eq!(classify_elf_exec(&elf), Some(ExecArch::Arm64Translated));
    }
}
