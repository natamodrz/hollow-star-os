#[path = "../userland/build_support.rs"]
mod build_support;

use std::env;
use std::path::PathBuf;

fn main() {
    build_support::embed(&[
        "drv-serial",
        "drv-ata",
        "drv-audio",
        "drv-usb",
        "drv-net",
        "drv-fb",
        "drv-ps2",
        "drv-rtc",
        "drv-power",
        "desktop",
        "init",
        "arm64-runner",
    ]);

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "none" {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let workspace_root = manifest_dir.join("..");
    let arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();

    // Must match `KERNEL_BASE` in `src/mem/mod.rs`.
    let kernel_base = match arch.as_str() {
        "x86" => "0xC0000000",
        "x86_64" => "0xFFFFFFFF80000000",
        other => panic!("unsupported kernel target_arch: {other}"),
    };

    let linker_script = workspace_root
        .join("hal")
        .join("board-pc")
        .join("linker.ld");

    println!("cargo:rerun-if-changed={}", linker_script.display());
    println!("cargo:rustc-link-arg=-T{}", linker_script.display());
    println!("cargo:rustc-link-arg=--defsym=KERNEL_BASE={kernel_base}");
    println!("cargo:rustc-link-arg=-z");
    println!("cargo:rustc-link-arg=max-page-size=0x1000");
}
