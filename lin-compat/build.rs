#[path = "../userland/build_support.rs"]
mod build_support;

fn main() {
    // Programs for Linux are made for 0x400000, where ours usually lie. `src/linux.h` knows it too.
    build_support::link_program_at("0x1F000000");
    build_support::compile_c(&[
        "src/main.c",
        "src/calls.c",
        "src/memory.c",
        "src/files.c",
        "src/events.c",
        "src/simple.c",
        "src/terminals.c",
        "src/names.c",
        "src/threads.c",
        "src/graphics.c",
        "src/sound.c",
        "src/drawing.c",
        "src/vulkan.c",
        "src/vdso.c",
    ]);
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("x86_64") {
        println!("cargo:rerun-if-changed=libs/calls.h");
        build_support::compile_library("gles2", &["glsl", "shade", "raster", "host", "gles2"]);
        build_support::compile_with_library("gles2", &["src/virgl/virgl.c", "src/virgl/tgsi.c"]);
        build_support::compile_library("cl", &["clc", "run", "host", "cl"]);
    }
}
