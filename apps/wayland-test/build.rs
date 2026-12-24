#[path = "../../userland/build_support.rs"]
mod build_support;

fn main() {
    build_support::link_program();
    build_support::compile_c(&["wayland-test.c"]);
}
