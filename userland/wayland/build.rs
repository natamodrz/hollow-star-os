#[path = "../build_support.rs"]
mod build_support;

fn main() {
    println!("cargo:rerun-if-changed=src/keymap.xkb");
    build_support::link_program();
    // The C part of the library, which has `malloc`'s users and the environment.
    build_support::compile_c(&[]);
}
