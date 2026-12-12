#[path = "../userland/build_support.rs"]
mod build_support;
#[path = "../userland/libdelta-ui/build_font.rs"]
mod font;

use std::path::{Path, PathBuf};
use std::{env, fs};

fn main() {
    build_support::embed(&[
        "drv-serial",
        "drv-ata",
        "drv-audio",
        "drv-usb",
        "drv-net",
        "drv-sd",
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

    draw_fonts(&workspace_root);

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

/// The fonts for the message of a kernel that had to stop.
fn draw_fonts(workspace_root: &Path) {
    let sizes = [
        font::Size {
            name: "TITLE",
            capitals: 24.0,
            small_letters: 17.0,
            pen: 2.6,
            cell: None,
        },
        font::Size {
            name: "MONO",
            capitals: 11.0,
            small_letters: 8.0,
            pen: 1.4,
            cell: Some(9.0),
        },
    ];
    let folder = workspace_root.join("userland/libdelta-ui");
    let glyphs = folder.join("src/glyphs.txt");
    println!("cargo:rerun-if-changed={}", glyphs.display());
    println!(
        "cargo:rerun-if-changed={}",
        folder.join("build_font.rs").display()
    );
    let source = fs::read_to_string(glyphs).expect("glyphs.txt");
    let target = Path::new(&env::var("OUT_DIR").expect("set by Cargo")).join("font.rs");
    fs::write(target, font::generate(&source, &sizes)).expect("OUT_DIR is writable");
}
