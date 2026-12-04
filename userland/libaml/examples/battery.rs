//! Writes a table with a battery at 75%, for QEMU: `-acpitable file=...`.

#[path = "../src/sample.rs"]
mod sample;

fn main() {
    let path = std::env::args().nth(1).expect("file");
    let table = sample::table(Some([3000, 11_100, 0b101]));
    std::fs::write(path, table).expect("write");
}
