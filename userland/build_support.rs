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

/// As [`link_program`], for programs that must lie at `address`, a hexadecimal number.
#[allow(dead_code)]
pub fn link_program_at(address: &str) {
    if env::var("CARGO_CFG_TARGET_OS").unwrap_or_default() == "none" {
        let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap_or_default());
        let usual = manifest
            .ancestors()
            .map(|dir| dir.join("userland/user.ld"))
            .find(|script| script.exists())
            .expect("userland/user.ld is above the program");
        println!("cargo:rerun-if-changed={}", usual.display());
        let text = fs::read_to_string(usual).expect("a readable script");
        assert!(text.contains(USUAL_ADDRESS));
        let script = PathBuf::from(env::var("OUT_DIR").expect("set by Cargo")).join("user.ld");
        fs::write(&script, text.replace(USUAL_ADDRESS, address)).expect("OUT_DIR is writable");
        println!("cargo:rustc-link-arg=-T{}", script.display());
        println!("cargo:rustc-link-arg=-zmax-page-size=0x1000");
    }
}

/// Where `user.ld` puts programs.
#[allow(dead_code)]
const USUAL_ADDRESS: &str = "0x00400000";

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

/// Compiles a program written in C, with the C part of `libdelta-posix`, and links it in.
/// `sources` lie next to `Cargo.toml`. Hardware x87/SSE floating point is enabled for C programs.
#[allow(dead_code)]
pub fn compile_c(sources: &[&str]) {
    if env::var("CARGO_CFG_TARGET_OS").unwrap_or_default() != "none" {
        return;
    }
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap_or_default());
    let posix = manifest
        .ancestors()
        .map(|dir| dir.join("userland/libdelta-posix"))
        .find(|dir| dir.exists())
        .expect("userland/libdelta-posix is above the program");
    let include = posix.join("include");
    let library = fs::read_dir(posix.join("src/c"))
        .expect("the C part of libdelta-posix")
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|e| e == "c"));
    let mut all: Vec<PathBuf> = sources.iter().map(|s| manifest.join(s)).collect();
    all.extend(library);
    all.extend(
        fs::read_dir(&include)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path()),
    );
    for source in all
        .iter()
        .filter(|p| p.extension().is_some_and(|e| e == "c"))
    {
        let stem = source.file_stem().expect("a file").to_string_lossy();
        compile_object(source, &stem, &include, &["-std=c11", "-O2"]);
    }
}

/// Links in a part of `libdelta-posix` that programs in C get as a library of its own, such as
/// OpenGL ES: the files `names` of `src/<folder>`.
#[allow(dead_code)]
pub fn compile_library(folder: &str, names: &[&str]) {
    if env::var("CARGO_CFG_TARGET_OS").unwrap_or_default() != "none" {
        return;
    }
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap_or_default());
    let posix = manifest
        .ancestors()
        .map(|dir| dir.join("userland/libdelta-posix"))
        .find(|dir| dir.exists())
        .expect("userland/libdelta-posix is above the program");
    let sources = posix.join("src").join(folder);
    println!("cargo:rerun-if-changed={}", sources.display());
    for name in names {
        let source = sources.join(format!("{name}.c"));
        // As in tools/delta-sysroot.sh.
        let flags = ["-std=gnu11", "-O3", "-fno-math-errno", "-Wno-psabi"];
        let object = format!("{folder}-{name}");
        compile_object(&source, &object, &posix.join("include"), &flags);
    }
}

/// Compiles sources next to `Cargo.toml` that use the inner headers of `src/<folder>` of
/// `libdelta-posix`.
#[allow(dead_code)]
pub fn compile_with_library(folder: &str, sources: &[&str]) {
    if env::var("CARGO_CFG_TARGET_OS").unwrap_or_default() != "none" {
        return;
    }
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap_or_default());
    let posix = manifest
        .ancestors()
        .map(|dir| dir.join("userland/libdelta-posix"))
        .find(|dir| dir.exists())
        .expect("userland/libdelta-posix is above the program");
    let inner = format!("-iquote{}", posix.join("src").join(folder).display());
    for source in sources.iter().map(|s| manifest.join(s)) {
        println!(
            "cargo:rerun-if-changed={}",
            source.parent().expect("a folder").display()
        );
        let stem = source.file_stem().expect("a file").to_string_lossy();
        let flags = ["-std=gnu11", "-O2", "-Wno-psabi", &inner];
        compile_object(&source, &stem, &posix.join("include"), &flags);
    }
}

#[allow(dead_code)]
fn compile_object(source: &Path, name: &str, include: &Path, flags: &[&str]) {
    let target = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("x86") => ["--target=i686-unknown-none-elf", "-march=i686"],
        _ => ["--target=x86_64-unknown-none-elf", "-mno-red-zone"],
    };
    println!("cargo:rerun-if-changed={}", source.display());
    println!("cargo:rerun-if-env-changed=DELTA_CC");
    let compiler = env::var("DELTA_CC").unwrap_or_else(|_| "clang".into());
    let object =
        PathBuf::from(env::var("OUT_DIR").expect("set by Cargo")).join(name.to_owned() + ".o");
    let status = std::process::Command::new(&compiler)
        .args(target)
        .args(flags)
        .args([
            "-ffreestanding",
            "-nostdlibinc",
            "-fPIE",
            "-fno-stack-protector",
            "-fno-asynchronous-unwind-tables",
            "-ffunction-sections",
            "-Wall",
            "-Wextra",
            "-c",
        ])
        .arg("-I")
        .arg(include)
        .arg(source)
        .arg("-o")
        .arg(&object)
        .status()
        .expect("clang is installed (or DELTA_CC names a C compiler)");
    assert!(status.success(), "{} does not compile", source.display());
    println!("cargo:rustc-link-arg={}", object.display());
}
