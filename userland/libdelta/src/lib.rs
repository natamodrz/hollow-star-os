#![cfg_attr(not(test), no_std)]

//! Userspace library wrapping `delta-abi` IPC, Shm, and syscall interfaces.
//!
//! Syscall trap entry (`INT 0x80` / `SYSENTER` on `x86` and `SYSCALL` on `x86_64`)
//! is wired up in Milestone M4 alongside Ring-3 process isolation.

pub use delta_abi::*;
