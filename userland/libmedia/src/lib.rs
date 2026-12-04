#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

//! Reads AAC music, JPEG and PNG pictures, and writes PNG. Works without a heap and with whole numbers only.

pub mod aac;
mod bits;
#[rustfmt::skip]
mod codes;
pub mod jpeg;
pub mod mp4;
pub mod png;
mod transform;

#[allow(clippy::unreadable_literal)]
mod tables {
    include!(concat!(env!("OUT_DIR"), "/tables.rs"));
}
