//! How fast the interpreter is: `cargo test --release -p compat-arm64 --test speed -- --ignored`.

use compat_arm64::cpu::{Cpu, Memory, Stop};

struct Flat(Vec<u8>);

impl Memory for Flat {
    fn bytes(&mut self, address: u64, len: usize) -> Option<&mut [u8]> {
        let start = usize::try_from(address).ok()?;
        self.0.get_mut(start..start.checked_add(len)?)
    }
}

#[test]
#[ignore]
fn instructions_per_second() {
    // mov x0, #0; loop: ldrb w2, [x3, x0]; add x0, x0, #1; cmp x0, x1; b.ne loop; brk #0
    let code = [
        0xD2800000u32,
        0x38606862,
        0x91000400,
        0xEB01001F,
        0x54FFFFA1,
        0xD4200000,
    ];
    let mut memory = Flat(vec![0; 1 << 20]);
    for (i, word) in code.iter().enumerate() {
        memory.0[i * 4..i * 4 + 4].copy_from_slice(&word.to_le_bytes());
    }
    let mut cpu = Cpu::new(0, 0x10000);
    cpu.x[1] = 20_000_000;
    cpu.x[3] = 0x1000;
    memory.0.truncate(0x1000 + 20_000_000 + 1);
    memory.0.resize(0x1000 + 20_000_000 + 1, 0);
    let start = std::time::Instant::now();
    assert_eq!(cpu.run(&mut memory, u64::MAX), Stop::Break(0));
    let seconds = start.elapsed().as_secs_f64();
    eprintln!(
        "{:.0} million instructions per second",
        cpu.steps as f64 / seconds / 1e6
    );
}
