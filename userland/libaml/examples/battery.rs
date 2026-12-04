//! Writes a table with a battery at 75%, for QEMU: `-acpitable file=...`. It charges if there is a
//! second argument.

#[path = "../src/sample.rs"]
mod sample;

fn main() {
    let path = std::env::args().nth(1).expect("file");
    let flags = if std::env::args().nth(2).is_some() {
        0b111
    } else {
        0b101
    };
    let table = sample::table(Some([3000, 11_100, flags]));
    std::fs::write(path, table).expect("write");
}
