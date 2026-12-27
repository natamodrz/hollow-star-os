#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

//! Reads AAC music, texts of WAV files, JPEG and PNG pictures, and writes PNG. Works without a heap and with whole numbers only.

pub mod aac;
mod bits;
#[rustfmt::skip]
mod codes;
pub mod icon;
pub mod jpeg;
pub mod mp3;
mod mp3_tables;
pub mod mp4;
pub mod photo;
pub mod png;
pub mod sixel;
mod transform;
pub mod wav;

#[allow(clippy::unreadable_literal)]
mod tables {
    include!(concat!(env!("OUT_DIR"), "/tables.rs"));
}
