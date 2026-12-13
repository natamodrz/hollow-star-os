#[path = "../../../userland/build_support.rs"]
mod build_support;

fn main() {
    build_support::link_program();
    // The C part of libdelta-posix, which starts `main`.
    build_support::compile_c(&[]);
}
