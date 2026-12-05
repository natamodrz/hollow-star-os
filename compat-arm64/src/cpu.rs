//! An interpreter for the AArch64 instructions that Rust programs of the Deck edition use: the
//! integer instructions, loads and stores, and the part of Advanced SIMD that the compiler emits
//! for copying and searching memory. Floating-point arithmetic is not needed by those programs.

/// Guest memory, by guest address.
pub trait Memory {
    /// `len` bytes at `address`, or `None` if they are not all mapped.
    fn bytes(&mut self, address: u64, len: usize) -> Option<&mut [u8]>;
}

/// Why [`Cpu::run`] stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// `svc #imm`. The program counter is already past it.
    Svc(u16),
    /// `brk #imm`, which Rust uses for traps. The program counter points to it.
    Break(u16),
    /// An instruction this interpreter does not know, at the program counter.
    Undefined(u32),
    /// Memory that is not mapped.
    Fault(u64),
    /// The step budget is used up.
    Budget,
}

/// The registers of one guest thread.
#[derive(Clone, Debug)]
pub struct Cpu {
    pub x: [u64; 31],
    pub sp: u64,
    pub pc: u64,
    pub n: bool,
    pub z: bool,
    pub c: bool,
    pub v: bool,
    /// SIMD and floating-point registers.
    pub q: [u128; 32],
    pub tpidr: u64,
    pub fpcr: u64,
    pub fpsr: u64,
    /// Executed instructions, also the guest's counter timer.
    pub steps: u64,
    exclusive: Option<u64>,
}

pub type Step = Result<(), Stop>;

fn bits(word: u32, high: u32, low: u32) -> u32 {
    (word >> low) & ((1u32 << (high - low + 1)) - 1)
}

fn bit(word: u32, at: u32) -> bool {
    word >> at & 1 == 1
}

fn sign_extend(value: u64, width: u32) -> u64 {
    (((value << (64 - width)) as i64) >> (64 - width)) as u64
}

fn ones(count: u32) -> u64 {
    if count >= 64 {
        u64::MAX
    } else {
        (1u64 << count) - 1
    }
}

fn width(sf: bool) -> u32 {
    if sf { 64 } else { 32 }
}

fn fit(sf: bool, value: u64) -> u64 {
    if sf { value } else { value & 0xFFFF_FFFF }
}

fn rotate_right(value: u64, amount: u32, size: u32) -> u64 {
    let value = value & ones(size);
    let amount = amount % size;
    if amount == 0 {
        value
    } else {
        ((value >> amount) | (value << (size - amount))) & ones(size)
    }
}

fn replicate(element: u64, size: u32) -> u64 {
    let mut result = 0;
    let mut at = 0;
    while at < 64 {
        result |= (element & ones(size)) << at;
        at += size;
    }
    result
}

/// `DecodeBitMasks` of the Arm reference manual: the masks of logical immediates and bitfields.
fn bit_masks(n: bool, imms: u32, immr: u32, immediate: bool, size: u32) -> Option<(u64, u64)> {
    let combined = (u32::from(n) << 6) | (!imms & 0x3F);
    if combined == 0 {
        return None;
    }
    let length = 31 - combined.leading_zeros();
    if length < 1 {
        return None;
    }
    let levels = (1u32 << length) - 1;
    if immediate && imms & levels == levels {
        return None;
    }
    let s = imms & levels;
    let r = immr & levels;
    let diff = s.wrapping_sub(r) & 0x3F;
    let element = 1u32 << length;
    let d = diff & levels;
    let welem = ones(s + 1);
    let telem = ones(d + 1);
    let wmask = replicate(rotate_right(welem, r, element), element) & ones(size);
    let tmask = replicate(telem, element) & ones(size);
    Some((wmask, tmask))
}

fn lane(value: u128, size: u32, index: u32) -> u64 {
    (value >> (index * size)) as u64 & ones(size)
}

fn with_lane(value: u128, size: u32, index: u32, element: u64) -> u128 {
    let mask = u128::from(ones(size)) << (index * size);
    (value & !mask) | ((u128::from(element & ones(size)) << (index * size)) & mask)
}

fn lanes(q: bool, size: u32) -> u32 {
    if q { 128 / size } else { 64 / size }
}

fn signed(value: u64, size: u32) -> i64 {
    sign_extend(value, size) as i64
}

/// `VFPExpandImm`.
fn float_immediate(imm8: u32, double: bool) -> u64 {
    let sign = u64::from(imm8 >> 7);
    let b = u64::from(imm8 >> 6 & 1);
    let cd = u64::from(imm8 >> 4 & 3);
    let efgh = u64::from(imm8 & 0xF);
    if double {
        let exponent = ((b ^ 1) << 10) | (if b == 1 { 0xFF << 2 } else { 0 }) | cd;
        (sign << 63) | (exponent << 52) | (efgh << 48)
    } else {
        let exponent = ((b ^ 1) << 7) | (if b == 1 { 0x1F << 2 } else { 0 }) | cd;
        (sign << 31) | (exponent << 23) | (efgh << 19)
    }
}

/// `AdvSIMDExpandImm`.
fn simd_immediate(op: bool, cmode: u32, imm8: u32) -> u64 {
    let imm = u64::from(imm8);
    match cmode >> 1 {
        0 => replicate(imm, 32),
        1 => replicate(imm << 8, 32),
        2 => replicate(imm << 16, 32),
        3 => replicate(imm << 24, 32),
        4 => replicate(imm, 16),
        5 => replicate(imm << 8, 16),
        6 if cmode & 1 == 0 => replicate((imm << 8) | 0xFF, 32),
        6 => replicate((imm << 16) | 0xFFFF, 32),
        _ if cmode & 1 == 0 && !op => replicate(imm, 8),
        _ if cmode & 1 == 0 => (0..8).fold(0, |acc, i| {
            acc | if imm >> i & 1 == 1 {
                0xFF << (8 * i)
            } else {
                0
            }
        }),
        _ if !op => replicate(float_immediate(imm8, false), 32),
        _ => float_immediate(imm8, true),
    }
}

impl Cpu {
    pub fn new(entry: u64, stack: u64) -> Self {
        Self {
            x: [0; 31],
            sp: stack,
            pc: entry,
            n: false,
            z: false,
            c: false,
            v: false,
            q: [0; 32],
            tpidr: 0,
            fpcr: 0,
            fpsr: 0,
            steps: 0,
            exclusive: None,
        }
    }

    /// Runs until a system call, a trap, a fault or the end of `budget` instructions.
    pub fn run(&mut self, memory: &mut dyn Memory, budget: u64) -> Stop {
        for _ in 0..budget {
            let word = match memory.bytes(self.pc, 4) {
                Some(bytes) => u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
                None => return Stop::Fault(self.pc),
            };
            self.steps += 1;
            if let Err(stop) = self.step(memory, word) {
                return stop;
            }
        }
        Stop::Budget
    }

    /// Register `n`, where 31 is the zero register.
    fn r(&self, n: u32) -> u64 {
        if n == 31 { 0 } else { self.x[n as usize] }
    }

    /// Register `n`, where 31 is the stack pointer.
    fn rs(&self, n: u32) -> u64 {
        if n == 31 { self.sp } else { self.x[n as usize] }
    }

    fn set(&mut self, n: u32, value: u64) {
        if n != 31 {
            self.x[n as usize] = value;
        }
    }

    fn set_sp(&mut self, n: u32, value: u64) {
        if n == 31 {
            self.sp = value;
        } else {
            self.x[n as usize] = value;
        }
    }

    fn nzcv(&self) -> u64 {
        (u64::from(self.n) << 31)
            | (u64::from(self.z) << 30)
            | (u64::from(self.c) << 29)
            | (u64::from(self.v) << 28)
    }

    fn set_nzcv(&mut self, flags: u32) {
        self.n = flags & 8 != 0;
        self.z = flags & 4 != 0;
        self.c = flags & 2 != 0;
        self.v = flags & 1 != 0;
    }

    fn holds(&self, cond: u32) -> bool {
        let result = match cond >> 1 {
            0 => self.z,
            1 => self.c,
            2 => self.n,
            3 => self.v,
            4 => self.c && !self.z,
            5 => self.n == self.v,
            6 => self.n == self.v && !self.z,
            _ => true,
        };
        if cond & 1 == 1 && cond != 15 {
            !result
        } else {
            result
        }
    }

    /// `AddWithCarry`; sets the flags when `flags`.
    fn add(&mut self, sf: bool, x: u64, y: u64, carry: bool, flags: bool) -> u64 {
        let size = width(sf);
        let (x, y) = (fit(sf, x), fit(sf, y));
        let wide = u128::from(x) + u128::from(y) + u128::from(carry);
        let result = fit(sf, wide as u64);
        if flags {
            self.n = result >> (size - 1) & 1 == 1;
            self.z = result == 0;
            self.c = wide >> size != 0;
            self.v = ((x ^ result) & (y ^ result)) >> (size - 1) & 1 == 1;
        }
        result
    }

    fn logic_flags(&mut self, sf: bool, result: u64) {
        self.n = result >> (width(sf) - 1) & 1 == 1;
        self.z = result == 0;
        self.c = false;
        self.v = false;
    }

    fn shift(sf: bool, value: u64, kind: u32, amount: u32) -> u64 {
        let size = width(sf);
        let value = fit(sf, value);
        let amount = amount % size;
        match kind {
            0 => fit(sf, value << amount),
            1 => value >> amount,
            2 => fit(sf, (signed(value, size) >> amount) as u64),
            _ => rotate_right(value, amount, size),
        }
    }

    fn extend(value: u64, option: u32, amount: u32) -> u64 {
        let value = match option {
            0 => value & 0xFF,
            1 => value & 0xFFFF,
            2 => value & 0xFFFF_FFFF,
            3 => value,
            4 => sign_extend(value, 8),
            5 => sign_extend(value, 16),
            6 => sign_extend(value, 32),
            _ => value,
        };
        value << amount
    }

    fn load(memory: &mut dyn Memory, address: u64, size: usize) -> Result<u64, Stop> {
        let bytes = memory.bytes(address, size).ok_or(Stop::Fault(address))?;
        let mut value = [0u8; 8];
        value[..size].copy_from_slice(bytes);
        Ok(u64::from_le_bytes(value))
    }

    fn store(memory: &mut dyn Memory, address: u64, size: usize, value: u64) -> Step {
        let bytes = memory.bytes(address, size).ok_or(Stop::Fault(address))?;
        bytes.copy_from_slice(&value.to_le_bytes()[..size]);
        Ok(())
    }

    fn load_vector(memory: &mut dyn Memory, address: u64, size: usize) -> Result<u128, Stop> {
        let bytes = memory.bytes(address, size).ok_or(Stop::Fault(address))?;
        let mut value = [0u8; 16];
        value[..size].copy_from_slice(bytes);
        Ok(u128::from_le_bytes(value))
    }

    fn store_vector(memory: &mut dyn Memory, address: u64, size: usize, value: u128) -> Step {
        let bytes = memory.bytes(address, size).ok_or(Stop::Fault(address))?;
        bytes.copy_from_slice(&value.to_le_bytes()[..size]);
        Ok(())
    }

    /// Runs one instruction `word` as if it were at the program counter.
    pub fn step(&mut self, memory: &mut dyn Memory, word: u32) -> Step {
        let next = self.pc.wrapping_add(4);
        let jumped = match bits(word, 28, 25) {
            0b1000 | 0b1001 => {
                self.immediate(word)?;
                None
            }
            0b1010 | 0b1011 => self.branch(word)?,
            0b0101 | 0b1101 => {
                self.register(word)?;
                None
            }
            0b0111 | 0b1111 => {
                self.simd(word)?;
                None
            }
            group if group & 0b0101 == 0b0100 => {
                self.memory(memory, word)?;
                None
            }
            _ => return Err(Stop::Undefined(word)),
        };
        self.pc = jumped.unwrap_or(next);
        Ok(())
    }

    fn immediate(&mut self, word: u32) -> Step {
        let sf = bit(word, 31);
        let rd = bits(word, 4, 0);
        let rn = bits(word, 9, 5);
        match bits(word, 25, 23) {
            0b000 | 0b001 => {
                let imm = (bits(word, 23, 5) << 2) | bits(word, 30, 29);
                let offset = sign_extend(u64::from(imm), 21);
                let value = if sf {
                    (self.pc & !0xFFF).wrapping_add(offset << 12)
                } else {
                    self.pc.wrapping_add(offset)
                };
                self.set(rd, value);
            }
            0b010 => {
                let mut imm = u64::from(bits(word, 21, 10));
                if bit(word, 22) {
                    imm <<= 12;
                }
                let (sub, flags) = (bit(word, 30), bit(word, 29));
                let x = self.rs(rn);
                let result = if sub {
                    self.add(sf, x, !imm, true, flags)
                } else {
                    self.add(sf, x, imm, false, flags)
                };
                if flags {
                    self.set(rd, result);
                } else {
                    self.set_sp(rd, result);
                }
            }
            0b100 => {
                let size = width(sf);
                let (mask, _) = bit_masks(
                    bit(word, 22),
                    bits(word, 15, 10),
                    bits(word, 21, 16),
                    true,
                    size,
                )
                .ok_or(Stop::Undefined(word))?;
                let x = fit(sf, self.r(rn));
                match bits(word, 30, 29) {
                    0 => self.set_sp(rd, x & mask),
                    1 => self.set_sp(rd, x | mask),
                    2 => self.set_sp(rd, x ^ mask),
                    _ => {
                        let result = x & mask;
                        self.logic_flags(sf, result);
                        self.set(rd, result);
                    }
                }
            }
            0b101 => {
                let shift = bits(word, 22, 21) * 16;
                if !sf && shift >= 32 {
                    return Err(Stop::Undefined(word));
                }
                let imm = u64::from(bits(word, 20, 5)) << shift;
                let value = match bits(word, 30, 29) {
                    0 => fit(sf, !imm),
                    2 => imm,
                    3 => (self.r(rd) & !(0xFFFF << shift)) | imm,
                    _ => return Err(Stop::Undefined(word)),
                };
                self.set(rd, fit(sf, value));
            }
            0b110 => {
                let size = width(sf);
                let (immr, imms) = (bits(word, 21, 16), bits(word, 15, 10));
                let (wmask, tmask) = bit_masks(bit(word, 22), imms, immr, false, size)
                    .ok_or(Stop::Undefined(word))?;
                let source = fit(sf, self.r(rn));
                let rotated = rotate_right(source, immr, size);
                let result = match bits(word, 30, 29) {
                    0 => {
                        let top = if source >> imms & 1 == 1 {
                            ones(size)
                        } else {
                            0
                        };
                        (top & !tmask) | (rotated & wmask & tmask)
                    }
                    1 => {
                        let destination = fit(sf, self.r(rd));
                        let bottom = (destination & !wmask) | (rotated & wmask);
                        (destination & !tmask) | (bottom & tmask)
                    }
                    2 => rotated & wmask & tmask,
                    _ => return Err(Stop::Undefined(word)),
                };
                self.set(rd, fit(sf, result));
            }
            0b111 => {
                let size = width(sf);
                let lsb = bits(word, 15, 10);
                let (high, low) = (fit(sf, self.r(rn)), fit(sf, self.r(bits(word, 20, 16))));
                let value = if lsb == 0 {
                    low
                } else {
                    (low >> lsb) | (high << (size - lsb))
                };
                self.set(rd, fit(sf, value));
            }
            _ => return Err(Stop::Undefined(word)),
        }
        Ok(())
    }

    fn branch(&mut self, word: u32) -> Result<Option<u64>, Stop> {
        let relative = |imm: u32, width: u32| sign_extend(u64::from(imm) << 2, width + 2);
        if bits(word, 30, 26) == 0b00101 {
            let target = self.pc.wrapping_add(relative(bits(word, 25, 0), 26));
            if bit(word, 31) {
                self.x[30] = self.pc + 4;
            }
            return Ok(Some(target));
        }
        if bits(word, 31, 24) == 0b0101_0100 && !bit(word, 4) {
            let target = self.pc.wrapping_add(relative(bits(word, 23, 5), 19));
            return Ok(self.holds(bits(word, 3, 0)).then_some(target));
        }
        if bits(word, 30, 25) == 0b011010 {
            let value = fit(bit(word, 31), self.r(bits(word, 4, 0)));
            let target = self.pc.wrapping_add(relative(bits(word, 23, 5), 19));
            return Ok(((value == 0) != bit(word, 24)).then_some(target));
        }
        if bits(word, 30, 25) == 0b011011 {
            let at = (bits(word, 31, 31) << 5) | bits(word, 23, 19);
            let set = self.r(bits(word, 4, 0)) >> at & 1 == 1;
            let target = self.pc.wrapping_add(relative(bits(word, 18, 5), 14));
            return Ok((set == bit(word, 24)).then_some(target));
        }
        if bits(word, 31, 24) == 0b1101_0100 {
            let imm = bits(word, 20, 5) as u16;
            return match (bits(word, 23, 21), bits(word, 1, 0)) {
                (0b000, 0b01) => {
                    self.pc += 4;
                    Err(Stop::Svc(imm))
                }
                (0b001, 0b00) => Err(Stop::Break(imm)),
                _ => Err(Stop::Undefined(word)),
            };
        }
        if bits(word, 31, 22) == 0b11_0101_0100 {
            self.system(word)?;
            return Ok(None);
        }
        if bits(word, 31, 25) == 0b110_1011 && bits(word, 20, 16) == 0b11111 {
            let target = self.r(bits(word, 9, 5));
            return match bits(word, 24, 21) {
                0b0000 | 0b0010 => Ok(Some(target)),
                0b0001 => {
                    self.x[30] = self.pc + 4;
                    Ok(Some(target))
                }
                _ => Err(Stop::Undefined(word)),
            };
        }
        Err(Stop::Undefined(word))
    }

    fn system(&mut self, word: u32) -> Step {
        let read = bit(word, 21);
        let op0 = bits(word, 20, 19);
        let rt = bits(word, 4, 0);
        if op0 < 2 {
            // Hints, barriers, CLREX, PSTATE and cache maintenance: nothing to do for one guest
            // thread.
            if bits(word, 15, 12) == 0b0011 && bits(word, 7, 5) == 0b010 {
                self.exclusive = None;
            }
            return Ok(());
        }
        let register = (
            op0,
            bits(word, 18, 16),
            bits(word, 15, 12),
            bits(word, 11, 8),
            bits(word, 7, 5),
        );
        let value = self.r(rt);
        match (register, read) {
            ((3, 3, 13, 0, 2), true) => self.set(rt, self.tpidr),
            ((3, 3, 13, 0, 2), false) => self.tpidr = value,
            ((3, 3, 4, 4, 0), true) => self.set(rt, self.fpcr),
            ((3, 3, 4, 4, 0), false) => self.fpcr = value,
            ((3, 3, 4, 4, 1), true) => self.set(rt, self.fpsr),
            ((3, 3, 4, 4, 1), false) => self.fpsr = value,
            ((3, 3, 4, 2, 0), true) => self.set(rt, self.nzcv()),
            ((3, 3, 4, 2, 0), false) => self.set_nzcv((value >> 28) as u32),
            // CNTFRQ_EL0 and CNTVCT_EL0: one tick per instruction, said to be 100 MHz.
            ((3, 3, 14, 0, 0), true) => self.set(rt, 100_000_000),
            ((3, 3, 14, 0, 1 | 2), true) => self.set(rt, self.steps),
            // DCZID_EL0: no DC ZVA.
            ((3, 3, 0, 0, 7), true) => self.set(rt, 1 << 4),
            _ => return Err(Stop::Undefined(word)),
        }
        Ok(())
    }

    fn register(&mut self, word: u32) -> Step {
        let sf = bit(word, 31);
        let rd = bits(word, 4, 0);
        let rn = bits(word, 9, 5);
        let rm = bits(word, 20, 16);
        if !bit(word, 28) {
            let amount = bits(word, 15, 10);
            if !sf && amount >= 32 && !(bit(word, 24) && bit(word, 21)) {
                return Err(Stop::Undefined(word));
            }
            if !bit(word, 24) {
                let mut y = Self::shift(sf, self.r(rm), bits(word, 23, 22), amount);
                if bit(word, 21) {
                    y = fit(sf, !y);
                }
                let x = fit(sf, self.r(rn));
                let result = match bits(word, 30, 29) {
                    0 => x & y,
                    1 => x | y,
                    2 => x ^ y,
                    _ => {
                        let result = x & y;
                        self.logic_flags(sf, result);
                        result
                    }
                };
                self.set(rd, result);
                return Ok(());
            }
            let (sub, flags) = (bit(word, 30), bit(word, 29));
            let (x, y) = if bit(word, 21) {
                let shift = bits(word, 12, 10);
                if shift > 4 {
                    return Err(Stop::Undefined(word));
                }
                (
                    self.rs(rn),
                    Self::extend(self.r(rm), bits(word, 15, 13), shift),
                )
            } else {
                (
                    self.r(rn),
                    Self::shift(sf, self.r(rm), bits(word, 23, 22), amount),
                )
            };
            let result = if sub {
                self.add(sf, x, !y, true, flags)
            } else {
                self.add(sf, x, y, false, flags)
            };
            if bit(word, 21) && !flags {
                self.set_sp(rd, result);
            } else {
                self.set(rd, result);
            }
            return Ok(());
        }
        if bit(word, 24) {
            return self.multiply(word);
        }
        match bits(word, 23, 21) {
            0b000 => {
                let (x, y) = (self.r(rn), self.r(rm));
                let carry = self.c;
                let result = if bit(word, 30) {
                    self.add(sf, x, !y, carry, bit(word, 29))
                } else {
                    self.add(sf, x, y, carry, bit(word, 29))
                };
                self.set(rd, result);
            }
            0b010 => {
                if self.holds(bits(word, 15, 12)) {
                    let y = if bit(word, 11) {
                        u64::from(rm)
                    } else {
                        self.r(rm)
                    };
                    let x = self.r(rn);
                    if bit(word, 30) {
                        self.add(sf, x, !y, true, true);
                    } else {
                        self.add(sf, x, y, false, true);
                    }
                } else {
                    self.set_nzcv(bits(word, 3, 0));
                }
            }
            0b100 => {
                let result = if self.holds(bits(word, 15, 12)) {
                    self.r(rn)
                } else {
                    let y = self.r(rm);
                    match (bit(word, 30), bits(word, 11, 10)) {
                        (false, 0) => y,
                        (false, 1) => y.wrapping_add(1),
                        (true, 0) => !y,
                        (true, 1) => y.wrapping_neg(),
                        _ => return Err(Stop::Undefined(word)),
                    }
                };
                self.set(rd, fit(sf, result));
            }
            0b110 if bit(word, 30) => self.one_source(word)?,
            0b110 => self.two_sources(word)?,
            _ => return Err(Stop::Undefined(word)),
        }
        Ok(())
    }

    fn one_source(&mut self, word: u32) -> Step {
        let sf = bit(word, 31);
        let size = width(sf);
        let x = fit(sf, self.r(bits(word, 9, 5)));
        let swap = |value: u64, chunk: u32| {
            let mut result = 0u64;
            let mut at = 0;
            while at < size {
                let part = (value >> at) & ones(chunk);
                let reversed = part.swap_bytes() >> (64 - chunk);
                result |= reversed << at;
                at += chunk;
            }
            result
        };
        let result = match bits(word, 15, 10) {
            0 => x.reverse_bits() >> (64 - size),
            1 => swap(x, 16),
            2 if sf => swap(x, 32),
            2 | 3 => swap(x, size),
            4 => u64::from((x << (64 - size)).leading_zeros().min(size)),
            5 => {
                let sign = x >> (size - 1) & 1;
                let other = if sign == 1 { !x & ones(size) } else { x };
                u64::from((other << (64 - size)).leading_zeros().min(size) - 1)
            }
            _ => return Err(Stop::Undefined(word)),
        };
        self.set(bits(word, 4, 0), fit(sf, result));
        Ok(())
    }

    fn two_sources(&mut self, word: u32) -> Step {
        let sf = bit(word, 31);
        let size = width(sf);
        let x = fit(sf, self.r(bits(word, 9, 5)));
        let y = fit(sf, self.r(bits(word, 20, 16)));
        let result = match bits(word, 15, 10) {
            0b000010 => x.checked_div(y).unwrap_or(0),
            0b000011 => {
                let (x, y) = (signed(x, size), signed(y, size));
                if y == 0 { 0 } else { x.wrapping_div(y) as u64 }
            }
            kind @ 0b001000..=0b001011 => {
                Self::shift(sf, x, kind & 3, (y % u64::from(size)) as u32)
            }
            _ => return Err(Stop::Undefined(word)),
        };
        self.set(bits(word, 4, 0), fit(sf, result));
        Ok(())
    }

    fn multiply(&mut self, word: u32) -> Step {
        let sf = bit(word, 31);
        let (x, y) = (self.r(bits(word, 9, 5)), self.r(bits(word, 20, 16)));
        let a = self.r(bits(word, 14, 10));
        let sub = bit(word, 15);
        let combine = |product: u64| {
            if sub {
                a.wrapping_sub(product)
            } else {
                a.wrapping_add(product)
            }
        };
        let result = match bits(word, 23, 21) {
            0b000 => fit(sf, combine(x.wrapping_mul(y))),
            0b001 => {
                combine((sign_extend(x, 32) as i64).wrapping_mul(sign_extend(y, 32) as i64) as u64)
            }
            0b101 => combine((x & 0xFFFF_FFFF) * (y & 0xFFFF_FFFF)),
            0b010 if !sub => ((i128::from(x as i64) * i128::from(y as i64)) >> 64) as u64,
            0b110 if !sub => ((u128::from(x) * u128::from(y)) >> 64) as u64,
            _ => return Err(Stop::Undefined(word)),
        };
        self.set(bits(word, 4, 0), result);
        Ok(())
    }

    fn memory(&mut self, memory: &mut dyn Memory, word: u32) -> Step {
        let rt = bits(word, 4, 0);
        let rn = bits(word, 9, 5);
        let vector = bit(word, 26);
        match bits(word, 29, 27) {
            0b001 if !vector && bits(word, 25, 24) == 0 => self.exclusive_access(memory, word),
            0b001 if vector => self.structures(memory, word),
            0b011 if bits(word, 25, 24) == 0 => {
                let address = self
                    .pc
                    .wrapping_add(sign_extend(u64::from(bits(word, 23, 5)) << 2, 21));
                match (vector, bits(word, 31, 30)) {
                    (false, 0) => self.set(rt, Self::load(memory, address, 4)?),
                    (false, 1) => self.set(rt, Self::load(memory, address, 8)?),
                    (false, 2) => self.set(rt, sign_extend(Self::load(memory, address, 4)?, 32)),
                    (false, _) => {}
                    (true, opc @ 0..=2) => {
                        self.q[rt as usize] = Self::load_vector(memory, address, 4 << opc)?;
                    }
                    _ => return Err(Stop::Undefined(word)),
                }
                Ok(())
            }
            0b101 => self.pair(memory, word),
            0b111 => {
                let size = bits(word, 31, 30);
                let opc = bits(word, 23, 22);
                let scale = if vector && opc & 2 != 0 { 4 } else { size };
                let (address, writeback) = if bit(word, 24) {
                    let offset = u64::from(bits(word, 21, 10)) << scale;
                    (self.rs(rn).wrapping_add(offset), None)
                } else if bit(word, 21) {
                    if bits(word, 11, 10) != 0b10 {
                        return Err(Stop::Undefined(word));
                    }
                    let option = bits(word, 15, 13);
                    let amount = if bit(word, 12) { scale } else { 0 };
                    let offset = Self::extend(self.r(bits(word, 20, 16)), option, amount);
                    (self.rs(rn).wrapping_add(offset), None)
                } else {
                    let offset = sign_extend(u64::from(bits(word, 20, 12)), 9);
                    let base = self.rs(rn);
                    match bits(word, 11, 10) {
                        0b01 => (base, Some(base.wrapping_add(offset))),
                        0b11 => (base.wrapping_add(offset), Some(base.wrapping_add(offset))),
                        _ => (base.wrapping_add(offset), None),
                    }
                };
                if vector {
                    let bytes = 1usize << scale;
                    if opc & 1 == 1 {
                        self.q[rt as usize] = Self::load_vector(memory, address, bytes)?;
                    } else {
                        Self::store_vector(memory, address, bytes, self.q[rt as usize])?;
                    }
                } else {
                    let bytes = 1usize << size;
                    match opc {
                        0 => Self::store(memory, address, bytes, self.r(rt))?,
                        1 => self.set(rt, Self::load(memory, address, bytes)?),
                        2 if size == 3 => {} // PRFM
                        2 => self.set(
                            rt,
                            sign_extend(Self::load(memory, address, bytes)?, 8 << size),
                        ),
                        _ if size < 2 => {
                            let value = sign_extend(Self::load(memory, address, bytes)?, 8 << size);
                            self.set(rt, value & 0xFFFF_FFFF);
                        }
                        _ => return Err(Stop::Undefined(word)),
                    }
                }
                if let Some(base) = writeback {
                    self.set_sp(rn, base);
                }
                Ok(())
            }
            _ => Err(Stop::Undefined(word)),
        }
    }

    fn pair(&mut self, memory: &mut dyn Memory, word: u32) -> Step {
        let vector = bit(word, 26);
        let opc = bits(word, 31, 30);
        let load = bit(word, 22);
        let (rt, rt2, rn) = (bits(word, 4, 0), bits(word, 14, 10), bits(word, 9, 5));
        let scale = if vector { 2 + opc } else { 2 + (opc >> 1) };
        if opc == 3 || (!vector && opc == 1 && !load) {
            return Err(Stop::Undefined(word));
        }
        let offset = sign_extend(u64::from(bits(word, 21, 15)), 7) << scale;
        let base = self.rs(rn);
        let (address, writeback) = match bits(word, 25, 23) {
            0b001 => (base, true),
            0b000 | 0b010 => (base.wrapping_add(offset), false),
            0b011 => (base.wrapping_add(offset), true),
            _ => return Err(Stop::Undefined(word)),
        };
        let bytes = 1usize << scale;
        let second = address.wrapping_add(bytes as u64);
        match (vector, load) {
            (true, true) => {
                self.q[rt as usize] = Self::load_vector(memory, address, bytes)?;
                self.q[rt2 as usize] = Self::load_vector(memory, second, bytes)?;
            }
            (true, false) => {
                Self::store_vector(memory, address, bytes, self.q[rt as usize])?;
                Self::store_vector(memory, second, bytes, self.q[rt2 as usize])?;
            }
            (false, true) => {
                let (mut first, mut other) = (
                    Self::load(memory, address, bytes)?,
                    Self::load(memory, second, bytes)?,
                );
                if opc == 1 {
                    first = sign_extend(first, 32);
                    other = sign_extend(other, 32);
                }
                self.set(rt, first);
                self.set(rt2, other);
            }
            (false, false) => {
                Self::store(memory, address, bytes, self.r(rt))?;
                Self::store(memory, second, bytes, self.r(rt2))?;
            }
        }
        if writeback {
            let end = if bits(word, 25, 23) == 0b001 {
                base.wrapping_add(offset)
            } else {
                address
            };
            self.set_sp(rn, end);
        }
        Ok(())
    }

    /// Exclusive and ordered loads and stores. The guest has one thread, so they always succeed.
    fn exclusive_access(&mut self, memory: &mut dyn Memory, word: u32) -> Step {
        let bytes = 1usize << bits(word, 31, 30);
        let (rt, rn, rs) = (bits(word, 4, 0), bits(word, 9, 5), bits(word, 20, 16));
        let address = self.rs(rn);
        let load = bit(word, 22);
        match (bit(word, 23), bit(word, 21)) {
            (false, false) => {
                if load {
                    self.exclusive = Some(address);
                    self.set(rt, Self::load(memory, address, bytes)?);
                } else {
                    let ok = self.exclusive.take() == Some(address);
                    if ok {
                        Self::store(memory, address, bytes, self.r(rt))?;
                    }
                    self.set(rs, u64::from(!ok));
                }
            }
            (true, false) => {
                if load {
                    self.set(rt, Self::load(memory, address, bytes)?);
                } else {
                    Self::store(memory, address, bytes, self.r(rt))?;
                }
            }
            (true, true) if bits(word, 14, 10) == 0b11111 => {
                // CAS
                let old = Self::load(memory, address, bytes)?;
                if old == self.r(rs) & ones(8 * bytes as u32) {
                    Self::store(memory, address, bytes, self.r(rt))?;
                }
                self.set(rs, old);
            }
            _ => return Err(Stop::Undefined(word)),
        }
        Ok(())
    }

    /// LD1 and ST1 with one to four registers.
    fn structures(&mut self, memory: &mut dyn Memory, word: u32) -> Step {
        if bit(word, 31) || bits(word, 29, 24) != 0b001100 || bit(word, 21) {
            return Err(Stop::Undefined(word));
        }
        let count = match bits(word, 15, 12) {
            0b0111 => 1,
            0b1010 => 2,
            0b0110 => 3,
            0b0010 => 4,
            _ => return Err(Stop::Undefined(word)),
        };
        let bytes = if bit(word, 30) { 16 } else { 8 };
        let (rt, rn, rm) = (bits(word, 4, 0), bits(word, 9, 5), bits(word, 20, 16));
        let base = self.rs(rn);
        for index in 0..count {
            let register = ((rt + index) % 32) as usize;
            let address = base.wrapping_add(u64::from(index) * bytes as u64);
            if bit(word, 22) {
                self.q[register] = Self::load_vector(memory, address, bytes)?;
            } else {
                Self::store_vector(memory, address, bytes, self.q[register])?;
            }
        }
        if bit(word, 23) {
            let step = if rm == 31 {
                u64::from(count) * bytes as u64
            } else {
                self.r(rm)
            };
            self.set_sp(rn, base.wrapping_add(step));
        }
        Ok(())
    }

    fn write_vector(&mut self, rd: u32, q: bool, value: u128) {
        self.q[rd as usize] = if q {
            value
        } else {
            value & u128::from(u64::MAX)
        };
    }

    fn simd(&mut self, word: u32) -> Step {
        let rd = bits(word, 4, 0);
        let rn = bits(word, 9, 5);
        // FMOV between general and SIMD registers.
        if bits(word, 30, 24) == 0b001_1110 && bit(word, 21) && bits(word, 15, 10) == 0 {
            let key = (
                bit(word, 31),
                bits(word, 23, 22),
                bits(word, 20, 19),
                bits(word, 18, 16),
            );
            match key {
                (false, 0, 0, 6) => self.set(rd, self.q[rn as usize] as u64 & 0xFFFF_FFFF),
                (false, 0, 0, 7) => self.q[rd as usize] = u128::from(self.r(rn) & 0xFFFF_FFFF),
                (true, 1, 0, 6) => self.set(rd, self.q[rn as usize] as u64),
                (true, 1, 0, 7) => self.q[rd as usize] = u128::from(self.r(rn)),
                (true, 2, 1, 6) => self.set(rd, (self.q[rn as usize] >> 64) as u64),
                (true, 2, 1, 7) => {
                    self.q[rd as usize] = with_lane(self.q[rd as usize], 64, 1, self.r(rn));
                }
                _ => return Err(Stop::Undefined(word)),
            }
            return Ok(());
        }
        // FMOV (register) and FMOV (immediate).
        if bits(word, 31, 24) == 0b0001_1110 && bit(word, 21) {
            let double = match bits(word, 23, 22) {
                0 => false,
                1 => true,
                _ => return Err(Stop::Undefined(word)),
            };
            let mask = if double { u64::MAX } else { 0xFFFF_FFFF };
            if bits(word, 20, 10) == 0b00000_10000 {
                self.q[rd as usize] = u128::from(self.q[rn as usize] as u64 & mask);
                return Ok(());
            }
            if bits(word, 12, 5) == 0b100_00000 {
                self.q[rd as usize] = u128::from(float_immediate(bits(word, 20, 13), double));
                return Ok(());
            }
            return Err(Stop::Undefined(word));
        }
        let q = bit(word, 30);
        let u = bit(word, 29);
        // Modified immediate: MOVI, MVNI, ORR, BIC, FMOV.
        if !bit(word, 31) && bits(word, 28, 19) == 0b01111_00000 && bit(word, 10) {
            let cmode = bits(word, 15, 12);
            let imm8 = (bits(word, 18, 16) << 5) | bits(word, 9, 5);
            let imm = simd_immediate(u, cmode, imm8);
            let wide = u128::from(imm) | (u128::from(imm) << 64);
            let old = self.q[rd as usize];
            let value = if cmode >= 0b1110 {
                wide
            } else if cmode & 1 == 1 && cmode < 0b1100 {
                if u { old & !wide } else { old | wide }
            } else if u {
                !wide
            } else {
                wide
            };
            self.write_vector(rd, q, value);
            return Ok(());
        }
        // Copies: DUP, INS, UMOV, SMOV.
        if !bit(word, 31) && bits(word, 28, 21) == 0b0111_0000 && !bit(word, 15) && bit(word, 10) {
            let imm5 = bits(word, 20, 16);
            if imm5 & 0xF == 0 {
                return Err(Stop::Undefined(word));
            }
            let size_log = imm5.trailing_zeros();
            let size = 8 << size_log;
            let index = imm5 >> (size_log + 1);
            let source = self.q[rn as usize];
            match (u, bits(word, 14, 11)) {
                (false, 0b0000) => {
                    let element = lane(source, size, index);
                    let value = (0..128 / size).fold(0, |v, i| with_lane(v, size, i, element));
                    self.write_vector(rd, q, value);
                }
                (false, 0b0001) => {
                    let element = self.r(rn);
                    let value = (0..128 / size).fold(0, |v, i| with_lane(v, size, i, element));
                    self.write_vector(rd, q, value);
                }
                (false, 0b0011) => {
                    self.q[rd as usize] = with_lane(self.q[rd as usize], size, index, self.r(rn));
                }
                (false, 0b0111) => self.set(rd, lane(source, size, index)),
                (false, 0b0101) => {
                    let value = sign_extend(lane(source, size, index), size);
                    self.set(rd, fit(q, value));
                }
                (true, imm4) => {
                    let from = imm4 >> size_log;
                    let element = lane(source, size, from);
                    self.q[rd as usize] = with_lane(self.q[rd as usize], size, index, element);
                }
                _ => return Err(Stop::Undefined(word)),
            }
            return Ok(());
        }
        // DUP (element, scalar)
        if bits(word, 31, 21) == 0b010_1111_0000 && bits(word, 15, 10) == 0b000001 {
            let imm5 = bits(word, 20, 16);
            if imm5 & 0xF == 0 {
                return Err(Stop::Undefined(word));
            }
            let size_log = imm5.trailing_zeros();
            let element = lane(self.q[rn as usize], 8 << size_log, imm5 >> (size_log + 1));
            self.q[rd as usize] = u128::from(element);
            return Ok(());
        }
        // EXT
        if !bit(word, 31) && bits(word, 29, 21) == 0b1_0111_0000 && !bit(word, 15) && !bit(word, 10)
        {
            let start = bits(word, 14, 11);
            let (low, high) = (self.q[rn as usize], self.q[bits(word, 20, 16) as usize]);
            let bytes = if q { 16 } else { 8 };
            let mut value = 0u128;
            for i in 0..bytes {
                let at = start + i;
                let byte = if at < bytes {
                    lane(low, 8, at)
                } else {
                    lane(high, 8, at - bytes)
                };
                value = with_lane(value, 8, i, byte);
            }
            self.write_vector(rd, q, value);
            return Ok(());
        }
        // Permutes: UZP, TRN, ZIP.
        if !bit(word, 31)
            && bits(word, 29, 24) == 0b001110
            && !bit(word, 21)
            && bits(word, 11, 10) == 0b10
            && !bit(word, 15)
        {
            return self.permute(word);
        }
        if !bit(word, 31) && bits(word, 28, 24) == 0b01110 && bit(word, 21) {
            if bit(word, 10) {
                return self.three_same(word);
            }
            if bits(word, 11, 10) == 0b10 {
                return match bits(word, 20, 17) {
                    0b0000 => self.two_misc(word),
                    0b1000 => self.across(word),
                    _ => Err(Stop::Undefined(word)),
                };
            }
            return Err(Stop::Undefined(word));
        }
        // ADDP (scalar)
        if word & 0xFF3F_FC00 == 0x5E31_B800 && bits(word, 23, 22) == 3 {
            let source = self.q[rn as usize];
            self.q[rd as usize] = u128::from(lane(source, 64, 0).wrapping_add(lane(source, 64, 1)));
            return Ok(());
        }
        // Shifts by immediate.
        if !bit(word, 31)
            && bits(word, 28, 23) == 0b011110
            && bits(word, 22, 19) != 0
            && bit(word, 10)
        {
            return self.shift_immediate(word);
        }
        Err(Stop::Undefined(word))
    }

    fn permute(&mut self, word: u32) -> Step {
        let q = bit(word, 30);
        let size = 8 << bits(word, 23, 22);
        let (a, b) = (
            self.q[bits(word, 9, 5) as usize],
            self.q[bits(word, 20, 16) as usize],
        );
        let count = lanes(q, size);
        let half = count / 2;
        let op = bits(word, 14, 12);
        let part = op >> 2;
        let mut value = 0u128;
        for i in 0..count {
            let element = match op & 3 {
                1 => {
                    let from = 2 * i + part;
                    if from < count {
                        lane(a, size, from)
                    } else {
                        lane(b, size, from - count)
                    }
                }
                2 => {
                    let pair = i / 2;
                    if i % 2 == 0 {
                        lane(a, size, 2 * pair + part)
                    } else {
                        lane(b, size, 2 * pair + part)
                    }
                }
                3 => {
                    let from = part * half + i / 2;
                    if i % 2 == 0 {
                        lane(a, size, from)
                    } else {
                        lane(b, size, from)
                    }
                }
                _ => return Err(Stop::Undefined(word)),
            };
            value = with_lane(value, size, i, element);
        }
        self.write_vector(bits(word, 4, 0), q, value);
        Ok(())
    }

    fn three_same(&mut self, word: u32) -> Step {
        let q = bit(word, 30);
        let u = bit(word, 29);
        let size_bits = bits(word, 23, 22);
        let size = 8 << size_bits;
        let opcode = bits(word, 15, 11);
        let rd = bits(word, 4, 0);
        let (a, b) = (
            self.q[bits(word, 9, 5) as usize],
            self.q[bits(word, 20, 16) as usize],
        );
        let d = self.q[rd as usize];
        if opcode == 0b00011 {
            let value = match (u, size_bits) {
                (false, 0) => a & b,
                (false, 1) => a & !b,
                (false, 2) => a | b,
                (false, _) => a | !b,
                (true, 0) => a ^ b,
                (true, 1) => (d & a) | (!d & b),
                (true, 2) => (d & !b) | (a & b),
                (true, _) => (d & b) | (a & !b),
            };
            self.write_vector(rd, q, value);
            return Ok(());
        }
        let count = lanes(q, size);
        let all = ones(size);
        let pairwise = matches!((u, opcode), (false, 0b10111) | (_, 0b10100) | (_, 0b10101));
        let mut value = 0u128;
        for i in 0..count {
            let (x, y) = if pairwise {
                let source = if 2 * i < count { a } else { b };
                let at = (2 * i) % count;
                (lane(source, size, at), lane(source, size, at + 1))
            } else {
                (lane(a, size, i), lane(b, size, i))
            };
            let (sx, sy) = (signed(x, size), signed(y, size));
            let mask = |c: bool| if c { all } else { 0 };
            let element = match (u, opcode) {
                (false, 0b10000) | (false, 0b10111) => x.wrapping_add(y),
                (true, 0b10000) => x.wrapping_sub(y),
                (false, 0b10011) => x.wrapping_mul(y),
                (true, 0b10001) => mask(x == y),
                (false, 0b10001) => mask(x & y != 0),
                (false, 0b00110) => mask(sx > sy),
                (false, 0b00111) => mask(sx >= sy),
                (true, 0b00110) => mask(x > y),
                (true, 0b00111) => mask(x >= y),
                (true, 0b01100) | (true, 0b10100) => x.max(y),
                (true, 0b01101) | (true, 0b10101) => x.min(y),
                (false, 0b01100) | (false, 0b10100) => sx.max(sy) as u64,
                (false, 0b01101) | (false, 0b10101) => sx.min(sy) as u64,
                _ => return Err(Stop::Undefined(word)),
            };
            value = with_lane(value, size, i, element);
        }
        self.write_vector(rd, q, value);
        Ok(())
    }

    fn two_misc(&mut self, word: u32) -> Step {
        let q = bit(word, 30);
        let u = bit(word, 29);
        let size_bits = bits(word, 23, 22);
        let size = 8 << size_bits;
        let rd = bits(word, 4, 0);
        let a = self.q[bits(word, 9, 5) as usize];
        let opcode = bits(word, 16, 12);
        let count = lanes(q, size);
        let all = ones(size);
        if opcode == 0b10010 && !u {
            // XTN, XTN2
            let mut value = if q {
                self.q[rd as usize] & u128::from(u64::MAX)
            } else {
                0
            };
            let offset = if q { 64 / size } else { 0 };
            for i in 0..64 / size {
                value = with_lane(value, size, offset + i, lane(a, size * 2, i));
            }
            self.q[rd as usize] = value;
            return Ok(());
        }
        let mut value = 0u128;
        for i in 0..count {
            let x = lane(a, size, i);
            let sx = signed(x, size);
            let mask = |c: bool| if c { all } else { 0 };
            let element = match (u, opcode) {
                (false, 0b01001) => mask(x == 0),
                (false, 0b01000) => mask(sx > 0),
                (true, 0b01000) => mask(sx >= 0),
                (true, 0b01001) => mask(sx <= 0),
                (false, 0b01010) => mask(sx < 0),
                (false, 0b00101) if size == 8 => u64::from(x.count_ones()),
                (true, 0b00101) if size_bits == 0 => !x,
                (true, 0b00101) if size_bits == 1 => u64::from((x as u8).reverse_bits()),
                (true, 0b01011) => sx.wrapping_neg() as u64,
                (false, 0b01011) => sx.unsigned_abs(),
                (false, 0b00000 | 0b00001) | (true, 0b00000) => {
                    let group = match (u, opcode) {
                        (false, 0) => 64,
                        (true, 0) => 32,
                        _ => 16,
                    };
                    let per = group / size;
                    let base = i / per * per;
                    lane(a, size, base + (per - 1 - i % per))
                }
                _ => return Err(Stop::Undefined(word)),
            };
            value = with_lane(value, size, i, element);
        }
        self.write_vector(rd, q, value);
        Ok(())
    }

    fn across(&mut self, word: u32) -> Step {
        let q = bit(word, 30);
        let u = bit(word, 29);
        let size = 8 << bits(word, 23, 22);
        let a = self.q[bits(word, 9, 5) as usize];
        let count = lanes(q, size);
        let elements = (0..count).map(|i| lane(a, size, i));
        let result = match (u, bits(word, 16, 12)) {
            (false, 0b11011) => elements.fold(0u64, u64::wrapping_add) & ones(size),
            (true, 0b00011) => elements.sum(),
            (true, 0b01010) => elements.max().unwrap_or(0),
            (true, 0b11010) => elements.min().unwrap_or(0),
            (false, 0b01010) => {
                elements.map(|e| signed(e, size)).max().unwrap_or(0) as u64 & ones(size)
            }
            (false, 0b11010) => {
                elements.map(|e| signed(e, size)).min().unwrap_or(0) as u64 & ones(size)
            }
            _ => return Err(Stop::Undefined(word)),
        };
        self.q[bits(word, 4, 0) as usize] = u128::from(result);
        Ok(())
    }

    fn shift_immediate(&mut self, word: u32) -> Step {
        let q = bit(word, 30);
        let u = bit(word, 29);
        let immh = bits(word, 22, 19);
        let shift_field = (immh << 3) | bits(word, 18, 16);
        let size = 8 << (31 - immh.leading_zeros());
        let rd = bits(word, 4, 0);
        let a = self.q[bits(word, 9, 5) as usize];
        let opcode = bits(word, 15, 11);
        match (u, opcode) {
            (false, 0b01010) | (_, 0b00000) => {
                let count = lanes(q, size);
                let mut value = 0u128;
                for i in 0..count {
                    let x = lane(a, size, i);
                    let element = if opcode == 0b01010 {
                        x << (shift_field - size)
                    } else {
                        let amount = 2 * size - shift_field;
                        if u {
                            x.checked_shr(amount).unwrap_or(0)
                        } else {
                            (signed(x, size) >> amount.min(63)) as u64
                        }
                    };
                    value = with_lane(value, size, i, element);
                }
                self.write_vector(rd, q, value);
            }
            (false, 0b10000) => {
                // SHRN, SHRN2: `size` is the narrow size.
                let amount = 2 * size - shift_field;
                let mut value = if q {
                    self.q[rd as usize] & u128::from(u64::MAX)
                } else {
                    0
                };
                let offset = if q { 64 / size } else { 0 };
                for i in 0..64 / size {
                    value = with_lane(value, size, offset + i, lane(a, size * 2, i) >> amount);
                }
                self.q[rd as usize] = value;
            }
            (_, 0b10100) => {
                // SSHLL, USHLL: `size` is the narrow size.
                let amount = shift_field - size;
                let from = if q { 64 / size } else { 0 };
                let mut value = 0u128;
                for i in 0..64 / size {
                    let x = lane(a, size, from + i);
                    let x = if u { x } else { sign_extend(x, size) };
                    value = with_lane(value, size * 2, i, x << amount);
                }
                self.q[rd as usize] = value;
            }
            _ => return Err(Stop::Undefined(word)),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Flat(Vec<u8>);

    impl Memory for Flat {
        fn bytes(&mut self, address: u64, len: usize) -> Option<&mut [u8]> {
            let start = usize::try_from(address).ok()?;
            self.0.get_mut(start..start.checked_add(len)?)
        }
    }

    /// Runs `code` at address 0 until `brk`.
    fn run(code: &[u32]) -> Cpu {
        let mut memory = Flat(vec![0; 0x2000]);
        for (i, word) in code.iter().chain(&[0xD420_0000]).enumerate() {
            memory.0[i * 4..i * 4 + 4].copy_from_slice(&word.to_le_bytes());
        }
        let mut cpu = Cpu::new(0, 0x2000);
        assert_eq!(cpu.run(&mut memory, 1000), Stop::Break(0));
        cpu
    }

    #[test]
    fn arithmetic_and_flags() {
        // mov x0, #5; mov x1, #7; subs x2, x0, x1; cset w3, lo; add w4, w0, w1, lsl #2
        let cpu = run(&[0xD28000A0, 0xD28000E1, 0xEB010002, 0x1A9F27E3, 0x0B010804]);
        assert_eq!(cpu.x[2], (-2i64) as u64);
        assert_eq!(cpu.x[3], 1);
        assert_eq!(cpu.x[4], 33);
        assert!(cpu.n && !cpu.z && !cpu.c);
    }

    #[test]
    fn bitfields_and_logical_immediates() {
        // movz x0, #0xABCD, lsl #16; ubfx x1, x0, #20, #8; sxtb x2, w0; and x3, x0, #0xFF0000
        // lsr w4, w0, #28; asr x5, x2, #1
        let cpu = run(&[
            0xD2B579A0, 0xD3546C01, 0x93401C02, 0x92701C03, 0x531C7C04, 0x9341FC45,
        ]);
        assert_eq!(cpu.x[1], 0xBC);
        assert_eq!(cpu.x[2], 0);
        assert_eq!(cpu.x[3], 0xCD_0000);
        assert_eq!(cpu.x[4], 0xA);
        assert_eq!(cpu.x[5], 0);
    }

    #[test]
    fn calls_loads_and_stores() {
        // 0: bl 12; 4: brk; 8: (unused) 12: stp x29, x30, [sp, #-16]!; mov x0, #3;
        // str x0, [sp, #-8]; ldur x1, [sp, #-8]; ldp x29, x30, [sp], #16; ret
        let code = [
            0x94000003, 0xD4200000, 0xD503201F, 0xA9BF7BFD, 0xD2800060, 0xF81F83E0, 0xF85F83E1,
            0xA8C17BFD, 0xD65F03C0,
        ];
        let cpu = run(&code);
        assert_eq!(cpu.x[1], 3);
        assert_eq!(cpu.sp, 0x2000);
    }

    #[test]
    fn vectors() {
        // movi v0.16b, #0x41; dup v1.16b, w2 (w2 = 0x41); cmeq v2.16b, v0.16b, v1.16b;
        // umov w3, v2.b[15]; addp d4, v2.2d; fmov x5, d4
        let cpu = run(&[
            0xD2800822, 0x4F02E420, 0x4E010C41, 0x6E218C02, 0x0E1F3C43, 0x5EF1B844, 0x9E660085,
        ]);
        assert_eq!(cpu.q[0], cpu.q[1]);
        assert_eq!(cpu.x[3], 0xFF);
        assert_eq!(cpu.x[5], u64::MAX.wrapping_add(u64::MAX));
    }

    #[test]
    fn divides_and_multiplies() {
        // mov x0, #100; mov x1, #7; udiv x2, x0, x1; msub x3, x2, x1, x0; umulh x4, x0, x0
        let cpu = run(&[0xD2800C80, 0xD28000E1, 0x9AC10802, 0x9B018043, 0x9BC07C04]);
        assert_eq!((cpu.x[2], cpu.x[3], cpu.x[4]), (14, 2, 0));
    }

    /// Accepts every address, so that single instructions run anywhere.
    struct Anywhere([u8; 64]);

    impl Memory for Anywhere {
        fn bytes(&mut self, _: u64, len: usize) -> Option<&mut [u8]> {
            self.0.get_mut(..len)
        }
    }

    /// Every instruction of the Deck programs is known, if they were built into `target/deck`.
    #[test]
    fn knows_all_instructions_of_deck_programs() {
        let folder = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../target/deck/aarch64-unknown-none/release"
        );
        let names = [
            "hello",
            "terminal",
            "setup",
            "launcher",
            "hollow-star",
            "compositor",
        ];
        let mut unknown = std::collections::BTreeMap::new();
        for name in names {
            let Ok(elf) = std::fs::read(format!("{folder}/{name}")) else {
                eprintln!("{name} was not built, skipped");
                continue;
            };
            let program = elf_core::Program::parse(&elf, 183).unwrap();
            for segment in program
                .segments()
                .map(Result::unwrap)
                .filter(|s| s.executable)
            {
                for chunk in segment.data.chunks_exact(4) {
                    let word = u32::from_le_bytes(chunk.try_into().unwrap());
                    // UDF and BRK
                    if word >> 16 == 0 || word & 0xFFE0_001F == 0xD420_0000 {
                        continue;
                    }
                    let mut cpu = Cpu::new(0x1000, 0x8000);
                    if let Err(Stop::Undefined(_)) = cpu.step(&mut Anywhere([0; 64]), word) {
                        unknown.entry(word).or_insert(name);
                    }
                }
            }
        }
        for (word, name) in &unknown {
            eprintln!("{name}: {word:08x}");
        }
        assert!(unknown.is_empty(), "{} unknown instructions", unknown.len());
    }
}
