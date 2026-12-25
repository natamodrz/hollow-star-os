#[path = "../build_support.rs"]
mod build_support;

fn main() {
    build_support::link_program();
    build_support::embed(&[
        "terminal",
        "files",
        "help",
        "notes",
        "settings",
        "setup",
        "login",
        "sounds",
        "calculator",
        "player",
        "mines",
        "paint",
        "system",
        "disks",
        "tasks",
        "network",
        "fonts",
        "update",
        "packages",
        "linux-tool",
    ]);
}
