//! The Rust part of the C library for programs built outside Cargo, with `tools/delta-cc`.
//! `tools/delta-sysroot.sh` puts it together with the C part of `libdelta-posix` into `libc.a`.

#![no_std]

extern crate libdelta_posix;
