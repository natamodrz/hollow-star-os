#[path = "../build_support.rs"]
mod build_support;

use std::fmt::Write;
use std::path::PathBuf;
use std::{env, fs};

use vfs_core::package::EXTENSIONS;
use vfs_core::sha256;

fn main() {
    build_support::link_program();
    build_support::embed(&[
        "selftest", "shell", "vfsd", "netfs", "swapd", "pipes", "guardian",
    ]);
    own_drivers();
}

/// Writes the digests of the drivers that belong to the system: `(bundle, Info, exec)`. They come from
/// the same build, so `init` knows them without a signature.
fn own_drivers() {
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("set by Cargo")).join("../..");
    let programs = PathBuf::from(env::var("PROGRAM_DIR").unwrap_or_default());
    let list = root.join("apps/disk-apps.txt");
    println!("cargo:rerun-if-changed={}", list.display());
    let mut out = String::from("&[");
    for line in fs::read_to_string(list).expect("a list").lines() {
        let Some((package, path)) = line.split_once(' ') else {
            continue;
        };
        let bundle = path.strip_prefix(EXTENSIONS);
        let Some(bundle) = bundle.and_then(|path| path.strip_suffix("/exec")) else {
            continue;
        };
        let info = root.join("drivers").join(package).join("Info");
        let program = programs.join(package);
        for file in [&info, &program] {
            println!("cargo:rerun-if-changed={}", file.display());
        }
        // Editors and clippy have no programs.
        let (Ok(info), Ok(program)) = (fs::read(info), fs::read(program)) else {
            continue;
        };
        let (info, program) = (sha256::digest(&info), sha256::digest(&program));
        write!(out, "({bundle:?}, {info:?}, {program:?}),").expect("memory");
    }
    out.push(']');
    let place = PathBuf::from(env::var("OUT_DIR").expect("set by Cargo")).join("drivers.rs");
    fs::write(place, out).expect("OUT_DIR is writable");
}
