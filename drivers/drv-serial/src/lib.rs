#![cfg_attr(not(test), no_std)]

//! Ring-3 `drv-serial` (`svc.uart`) server scaffolding.
//!
//! In Milestone M4, this module becomes the isolated Ring-3 server binary
//! accepting `MSG_UART_WRITE` / `MSG_UART_READ` messages via `delta-abi` IPC.

use delta_abi::SVC_UART;

/// Canonical IPC service name registered by `drv-serial`.
pub const SERVICE_NAME: &str = SVC_UART;
