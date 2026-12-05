//! Shared by the build scripts of the kernel and of Ring-3 programs.

use std::path::{Path, PathBuf};
use std::{env, fs};

/// Links the program at its fixed user address.
#[allow(dead_code)]
pub fn link_program() {
    if env::var("CARGO_CFG_TARGET_OS").unwrap_or_default() == "none" {
        // Programs lie at different depths below the workspace.
        let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap_or_default());
        let script = manifest
            .ancestors()
            .map(|dir| dir.join("userland/user.ld"))
            .find(|script| script.exists())
            .expect("userland/user.ld is above the program");
        let script = script.display();
        println!("cargo:rerun-if-changed={script}");
        println!("cargo:rustc-link-arg=-T{script}");
        println!("cargo:rustc-link-arg=-zmax-page-size=0x1000");
    }
}

/// Provides other programs to `include_bytes!(env!("PROGRAM_<NAME>"))`. `delta.sh` builds them
/// first and passes their directory. Without it (editors, clippy) they are empty.
#[allow(dead_code)]
pub fn embed(names: &[&str]) {
    println!("cargo:rerun-if-env-changed=PROGRAM_DIR");
    let built = env::var("PROGRAM_DIR").unwrap_or_default();
    for name in names {
        let mut path = Path::new(&built).join(name);
        println!("cargo:rerun-if-changed={}", path.display());
        if !path.is_absolute() || !path.exists() {
            path = PathBuf::from(env::var("OUT_DIR").expect("set by Cargo")).join(name);
            fs::write(&path, []).expect("OUT_DIR is writable");
        }
        let variable = name.to_uppercase().replace('-', "_");
        println!("cargo:rustc-env=PROGRAM_{variable}={}", path.display());
    }
}
