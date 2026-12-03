#[path = "../build_support.rs"]
mod build_support;

fn main() {
    build_support::link_program();
    build_support::embed(&[
        "terminal", "files", "notes", "settings", "setup", "sounds", "system",
    ]);
}
