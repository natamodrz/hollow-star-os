#[path = "../build_support.rs"]
mod build_support;

fn main() {
    build_support::link_program();
    build_support::embed(&[
        "selftest", "shell", "vfsd", "netfs", "swapd", "pipes", "guardian",
    ]);
}
