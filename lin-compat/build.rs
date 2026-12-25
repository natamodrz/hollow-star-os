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
        "src/names.c",
        "src/threads.c",
    ]);
}
