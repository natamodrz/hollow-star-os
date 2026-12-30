#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

//! Reads the reports of USB mice, tablets and multimedia keys as their report descriptors say.

mod descriptor;
pub mod i2c;
pub mod media;
pub mod pointer;

/// Bits of one value in a report, after the report number.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Field {
    pub at: u16,
    /// Bits of the value, or the number of buttons. `0` = missing.
    pub size: u8,
}

impl Field {
    /// Its value in a report. Bits behind the end are 0.
    fn read(self, report: &[u8]) -> u32 {
        (0..u16::from(self.size.min(32))).fold(0, |all, bit| {
            let at = self.at + bit;
            let byte = report.get(usize::from(at / 8)).copied().unwrap_or(0);
            all | u32::from(byte >> (at % 8) & 1) << bit
        })
    }
}

/// The part of a report after its number. `None` if it has another number.
fn after_number(report: &[u8], id: u8) -> Option<&[u8]> {
    match id {
        0 => Some(report),
        id => report.strip_prefix(&[id]),
    }
}
