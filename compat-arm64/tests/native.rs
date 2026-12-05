//! Compares the interpreter with the processor of this computer, when it is an ARM64 Mac: every
//! data-processing instruction of the Deck programs runs on both with random registers.

#![cfg(all(target_arch = "aarch64", target_os = "macos"))]

use compat_arm64::cpu::{Cpu, Memory, Stop};
use core::ffi::c_void;

#[repr(C, align(16))]
#[derive(Clone, Copy, Default, PartialEq, Debug)]
struct State {
    x: [u64; 31],
    sp: u64,
    nzcv: u64,
    real_sp: u64,
    q: [u128; 32],
}

unsafe extern "C" {
    fn mmap(
        at: *mut c_void,
        len: usize,
        prot: i32,
        flags: i32,
        fd: i32,
        offset: i64,
    ) -> *mut c_void;
    fn pthread_jit_write_protect_np(enabled: i32);
    fn sys_icache_invalidate(start: *mut c_void, len: usize);
    static stub_start: u32;
    static stub_slot: u32;
    static stub_end: u32;
}

core::arch::global_asm!(
    ".globl _stub_start",
    ".globl _stub_slot",
    ".globl _stub_end",
    ".p2align 2",
    "_stub_start:",
    "stp x29, x30, [sp, #-16]!",
    "stp x27, x28, [sp, #-16]!",
    "stp x25, x26, [sp, #-16]!",
    "stp x23, x24, [sp, #-16]!",
    "stp x21, x22, [sp, #-16]!",
    "stp x19, x20, [sp, #-16]!",
    "stp d8, d9, [sp, #-16]!",
    "stp d10, d11, [sp, #-16]!",
    "stp d12, d13, [sp, #-16]!",
    "stp d14, d15, [sp, #-16]!",
    "mov x28, x0",
    "mov x9, sp",
    "str x9, [x28, #264]",
    "add x9, x28, #272",
    "ld1 {{v0.16b-v3.16b}}, [x9], #64",
    "ld1 {{v4.16b-v7.16b}}, [x9], #64",
    "ld1 {{v8.16b-v11.16b}}, [x9], #64",
    "ld1 {{v12.16b-v15.16b}}, [x9], #64",
    "ld1 {{v16.16b-v19.16b}}, [x9], #64",
    "ld1 {{v20.16b-v23.16b}}, [x9], #64",
    "ld1 {{v24.16b-v27.16b}}, [x9], #64",
    "ld1 {{v28.16b-v31.16b}}, [x9], #64",
    "ldr x9, [x28, #256]",
    "msr nzcv, x9",
    "ldr x9, [x28, #248]",
    "mov sp, x9",
    "ldp x0, x1, [x28, #0]",
    "ldp x2, x3, [x28, #16]",
    "ldp x4, x5, [x28, #32]",
    "ldp x6, x7, [x28, #48]",
    "ldp x8, x9, [x28, #64]",
    "ldp x10, x11, [x28, #80]",
    "ldp x12, x13, [x28, #96]",
    "ldp x14, x15, [x28, #112]",
    "ldp x16, x17, [x28, #128]",
    "ldp x18, x19, [x28, #144]",
    "ldp x20, x21, [x28, #160]",
    "ldp x22, x23, [x28, #176]",
    "ldp x24, x25, [x28, #192]",
    "ldp x26, x27, [x28, #208]",
    "ldp x29, x30, [x28, #232]",
    "_stub_slot:",
    "nop",
    "stp x0, x1, [x28, #0]",
    "stp x2, x3, [x28, #16]",
    "stp x4, x5, [x28, #32]",
    "stp x6, x7, [x28, #48]",
    "stp x8, x9, [x28, #64]",
    "stp x10, x11, [x28, #80]",
    "stp x12, x13, [x28, #96]",
    "stp x14, x15, [x28, #112]",
    "stp x16, x17, [x28, #128]",
    "stp x18, x19, [x28, #144]",
    "stp x20, x21, [x28, #160]",
    "stp x22, x23, [x28, #176]",
    "stp x24, x25, [x28, #192]",
    "stp x26, x27, [x28, #208]",
    "stp x29, x30, [x28, #232]",
    "mov x9, sp",
    "str x9, [x28, #248]",
    "mrs x9, nzcv",
    "str x9, [x28, #256]",
    "add x9, x28, #272",
    "st1 {{v0.16b-v3.16b}}, [x9], #64",
    "st1 {{v4.16b-v7.16b}}, [x9], #64",
    "st1 {{v8.16b-v11.16b}}, [x9], #64",
    "st1 {{v12.16b-v15.16b}}, [x9], #64",
    "st1 {{v16.16b-v19.16b}}, [x9], #64",
    "st1 {{v20.16b-v23.16b}}, [x9], #64",
    "st1 {{v24.16b-v27.16b}}, [x9], #64",
    "st1 {{v28.16b-v31.16b}}, [x9], #64",
    "ldr x9, [x28, #264]",
    "mov sp, x9",
    "ldp d14, d15, [sp], #16",
    "ldp d12, d13, [sp], #16",
    "ldp d10, d11, [sp], #16",
    "ldp d8, d9, [sp], #16",
    "ldp x19, x20, [sp], #16",
    "ldp x21, x22, [sp], #16",
    "ldp x23, x24, [sp], #16",
    "ldp x25, x26, [sp], #16",
    "ldp x27, x28, [sp], #16",
    "ldp x29, x30, [sp], #16",
    "ret",
    "_stub_end:",
);

struct Jit {
    code: *mut u32,
    slot: usize,
}

impl Jit {
    fn new() -> Self {
        // SAFETY: the stub symbols are code of this test; mmap gives a fresh page.
        unsafe {
            let start = &raw const stub_start;
            let words = (&raw const stub_end).offset_from(start) as usize;
            let slot = (&raw const stub_slot).offset_from(start) as usize;
            let code = mmap(core::ptr::null_mut(), 16384, 7, 0x1802, -1, 0) as *mut u32;
            assert!(!code.is_null() && code as isize != -1, "no JIT memory");
            pthread_jit_write_protect_np(0);
            core::ptr::copy_nonoverlapping(start, code, words);
            pthread_jit_write_protect_np(1);
            Self { code, slot }
        }
    }

    fn run(&self, word: u32, state: &mut State) {
        // SAFETY: the slot lies inside the mapping; the stub saves what the calling convention
        // needs and only `word` runs between loading and storing the registers.
        unsafe {
            pthread_jit_write_protect_np(0);
            self.code.add(self.slot).write(word);
            pthread_jit_write_protect_np(1);
            sys_icache_invalidate(self.code.cast(), 16384);
            let function: extern "C" fn(*mut State) = core::mem::transmute(self.code);
            function(state);
        }
    }
}

struct Nothing;

impl Memory for Nothing {
    fn bytes(&mut self, _: u64, _: usize) -> Option<&mut [u8]> {
        None
    }
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn value(&mut self) -> u64 {
        match self.next() % 6 {
            0 => self.next() % 70,
            1 => self.next() & 0xFFFF_FFFF,
            2 => u64::MAX - self.next() % 3,
            3 => 0x8000_0000_0000_0000 ^ (self.next() % 2),
            4 => 0x7FFF_FFFF + self.next() % 3,
            _ => self.next(),
        }
    }
}

/// Data processing (immediate without ADR/ADRP, register, SIMD), with x28 kept for the stub.
fn testable(word: u32) -> Option<u32> {
    let group = (word >> 25) & 0xF;
    let simd = group & 0b0111 == 0b0111;
    let immediate = group & 0b1110 == 0b1000 && (word >> 23) & 0b111 > 0b001;
    let register = group & 0b0111 == 0b0101;
    if !(simd || immediate || register) {
        return None;
    }
    let mut word = word;
    for at in [0, 5, 10, 16] {
        if (word >> at) & 0x1F == 28 {
            word = (word & !(0x1F << at)) | (27 << at);
        }
    }
    Some(word)
}

#[test]
fn interpreter_matches_the_processor() {
    let folder = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../target/deck/aarch64-unknown-none/release"
    );
    let mut words = std::collections::BTreeSet::new();
    for name in [
        "hello",
        "terminal",
        "setup",
        "launcher",
        "hollow-star",
        "compositor",
    ] {
        let Ok(elf) = std::fs::read(format!("{folder}/{name}")) else {
            continue;
        };
        let program = elf_core::Program::parse(&elf, 183).unwrap();
        for segment in program
            .segments()
            .map(Result::unwrap)
            .filter(|s| s.executable)
        {
            for chunk in segment.data.chunks_exact(4) {
                words.extend(testable(u32::from_le_bytes(chunk.try_into().unwrap())));
            }
        }
    }
    let jit = Jit::new();
    let mut random = Random(0x9E37_79B9_7F4A_7C15);
    let mut wrong = Vec::new();
    for &word in &words {
        for _ in 0..8 {
            let mut state = State::default();
            for x in &mut state.x {
                *x = random.value();
            }
            for q in &mut state.q {
                *q = u128::from(random.value()) | (u128::from(random.value()) << 64);
            }
            state.sp = 0x1_0000_0000 + (random.next() % 0x1000) * 16;
            state.nzcv = (random.next() % 16) << 28;
            let mut cpu = Cpu::new(0x1000, state.sp);
            cpu.x = state.x;
            cpu.q = state.q;
            let flags = state.nzcv >> 28;
            (cpu.n, cpu.z, cpu.c, cpu.v) = (
                flags & 8 != 0,
                flags & 4 != 0,
                flags & 2 != 0,
                flags & 1 != 0,
            );
            match cpu.step(&mut Nothing, word) {
                Ok(()) => {}
                Err(Stop::Undefined(_)) => break,
                Err(stop) => panic!("{word:08x}: {stop:?}"),
            }
            let before = state;
            jit.run(word, &mut state);
            let nzcv = (u64::from(cpu.n) << 31)
                | (u64::from(cpu.z) << 30)
                | (u64::from(cpu.c) << 29)
                | (u64::from(cpu.v) << 28);
            let same =
                cpu.x == state.x && cpu.sp == state.sp && cpu.q == state.q && nzcv == state.nzcv;
            if !same {
                let register = (0..31).find(|&i| cpu.x[i] != state.x[i]);
                let vector = (0..32).find(|&i| cpu.q[i] != state.q[i]);
                wrong.push(format!(
                    "{word:08x}: x{register:?} {:x?} vs {:x?}, q{vector:?}, sp {:x}/{:x}, nzcv {nzcv:x}/{:x} (input nzcv {:x})",
                    register.map(|i| cpu.x[i]), register.map(|i| state.x[i]), cpu.sp, state.sp, state.nzcv, before.nzcv
                ));
                break;
            }
        }
    }
    for line in wrong.iter().take(60) {
        eprintln!("{line}");
    }
    eprintln!("{} instructions compared", words.len());
    assert!(wrong.is_empty(), "{} instructions differ", wrong.len());
}
