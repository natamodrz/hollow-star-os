use std::env;
use std::path::PathBuf;

fn main() {
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "none" {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let workspace_root = manifest_dir.join("..");
    let arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();

    let linker_name = match arch.as_str() {
        "x86" => "linker-x86.ld",
        "x86_64" => "linker-x86_64.ld",
        other => panic!("unsupported kernel target_arch: {other}"),
    };

    let linker_script = workspace_root
        .join("hal")
        .join("board-pc")
        .join(linker_name);

    println!("cargo:rerun-if-changed={}", linker_script.display());
    println!("cargo:rustc-link-arg=-T{}", linker_script.display());
    println!("cargo:rustc-link-arg=-z");
    println!("cargo:rustc-link-arg=max-page-size=0x1000");
}
