//! HD Audio: finds the ways from the converters of the codec to its outputs.

use core::ptr::{read_volatile, write_volatile};

use libdelta::Result;
use libdelta::delta_abi::{DmaPageInfo, errno};

use crate::{PAGE, PAGES, Pages, RING, wait};
use libdelta::sleep;

// Controller registers.
const CAPABILITIES: usize = 0x00;
const GLOBAL_CONTROL: usize = 0x08;
const CODECS: usize = 0x0E;
const INTERRUPTS: usize = 0x20;
const COMMANDS: usize = 0x40;
const COMMANDS_WRITTEN: usize = 0x48;
const COMMANDS_READ: usize = 0x4A;
const COMMANDS_CONTROL: usize = 0x4C;
const COMMANDS_SIZE: usize = 0x4E;
const ANSWERS: usize = 0x50;
const ANSWERS_WRITTEN: usize = 0x58;
const ANSWERS_PER_INTERRUPT: usize = 0x5A;
const ANSWERS_CONTROL: usize = 0x5C;
const ANSWERS_STATUS: usize = 0x5D;
const ANSWERS_SIZE: usize = 0x5E;

// Registers of one stream.
const STREAM_CONTROL: usize = 0x00;
const STREAM_POSITION: usize = 0x04;
const STREAM_LENGTH: usize = 0x08;
const STREAM_LAST: usize = 0x0C;
const STREAM_FORMAT: usize = 0x12;
const STREAM_LIST: usize = 0x18;

const RUN: u32 = 1 << 1;
/// Number of our stream.
const STREAM: u32 = 1;
/// 48 kHz, 16 bits, stereo.
const FORMAT: u32 = 0x0011;

// Contents of the control page.
const ANSWERS_OFFSET: usize = 0x400;
const LIST_OFFSET: usize = 0xC00;
const ENTRIES: u16 = 256;

// Commands with 8 bits of data.
const GET: u32 = 0xF0000;
const GET_CONNECTIONS: u32 = 0xF0200;
const GET_PRESENCE: u32 = 0xF0900;
const GET_PIN_USE: u32 = 0xF1C00;
const SELECT: u32 = 0x70100;
const POWER: u32 = 0x70500;
const SET_STREAM: u32 = 0x70600;
const SET_PIN: u32 = 0x70700;
const SET_AMPLIFIER: u32 = 0x70C00;
const SET_GPIO: u32 = 0x71500;
const ENABLE_GPIO: u32 = 0x71600;
const GPIO_IS_OUTPUT: u32 = 0x71700;
// Commands with 16 bits of data.
const SET_FORMAT: u32 = 0x20000;
const SET_GAIN: u32 = 0x30000;
const SET_VENDOR_DATA: u32 = 0x40000;
const CHOOSE_VENDOR_DATA: u32 = 0x50000;
const GET_VENDOR_DATA: u32 = 0xC0000;

// What `GET` can ask for.
const ID: u32 = 0x00;
const CHILDREN: u32 = 0x04;
const GROUP_TYPE: u32 = 0x05;
const WIDGET: u32 = 0x09;
const PIN: u32 = 0x0C;
const INPUT_GAIN: u32 = 0x0D;
const CONNECTIONS: u32 = 0x0E;
const OUTPUT_GAIN: u32 = 0x12;

const OUTPUT_ENABLED: u32 = 0x40;
const HEADPHONE_AMPLIFIER: u32 = 0x80;
/// Part of Realtek codecs with the registers of the vendor.
const VENDOR_NODE: u32 = 0x20;
const MAX_OUTPUTS: usize = 8;
const MAX_DEPTH: usize = 6;

/// Socket or speaker.
#[derive(Clone, Copy)]
struct Output {
    codec: u32,
    node: u32,
    headphones: bool,
    speaker: bool,
    /// Tells whether something is plugged in.
    senses: bool,
}

pub struct Device {
    registers: usize,
    stream: usize,
    control: DmaPageInfo,
    /// Last answer that was read.
    answer: u16,
    outputs: [Option<Output>; MAX_OUTPUTS],
    headphones: bool,
    /// Vendor and model of the first codec with outputs.
    pub codec: u32,
}

impl Device {
    pub fn open(registers: usize, pages: &Pages, control: DmaPageInfo) -> Result<Self> {
        let mut device = Self {
            registers,
            stream: 0,
            control,
            answer: 0,
            outputs: [None; MAX_OUTPUTS],
            headphones: false,
            codec: 0,
        };
        device.start()?;
        let codecs = device.read_16(CODECS);
        // Some BIOSes describe the sockets wrongly. Then anything that can play is used.
        for trust in [true, false] {
            for codec in (0..15).filter(|codec| codecs & 1 << codec != 0) {
                // Codecs for HDMI have no outputs that we can use.
                let _ = device.find_outputs(codec, trust);
                if device.codec == 0 && device.outputs[0].is_some() {
                    device.codec = device.call(codec, 0, GET | ID)?;
                }
            }
            if device.outputs[0].is_some() {
                break;
            }
        }
        if device.outputs[0].is_none() {
            return Err(errno::ENODEV);
        }
        device.start_stream(pages)?;
        Ok(device)
    }

    fn read_32(&self, offset: usize) -> u32 {
        // SAFETY: the kernel mapped all registers of the controller.
        unsafe { read_volatile((self.registers + offset) as *const u32) }
    }

    fn read_16(&self, offset: usize) -> u16 {
        // SAFETY: as above.
        unsafe { read_volatile((self.registers + offset) as *const u16) }
    }

    fn write_32(&self, offset: usize, value: u32) {
        // SAFETY: as above. The controller only gets addresses of DMA pages.
        unsafe { write_volatile((self.registers + offset) as *mut u32, value) };
    }

    fn write_16(&self, offset: usize, value: u16) {
        // SAFETY: as in `write_32`.
        unsafe { write_volatile((self.registers + offset) as *mut u16, value) };
    }

    fn write_8(&self, offset: usize, value: u8) {
        // SAFETY: as in `write_32`.
        unsafe { write_volatile((self.registers + offset) as *mut u8, value) };
    }

    /// Resets the controller and prepares the exchange with the codecs.
    fn start(&mut self) -> Result<()> {
        self.write_32(GLOBAL_CONTROL, 0);
        wait(100, || self.read_32(GLOBAL_CONTROL) & 1 == 0)?;
        // Codecs need some time in the reset, and after it to report themselves.
        sleep(10);
        self.write_32(GLOBAL_CONTROL, 1);
        wait(100, || self.read_32(GLOBAL_CONTROL) & 1 != 0)?;
        wait(200, || self.read_16(CODECS) != 0)?;
        sleep(10);
        self.write_32(INTERRUPTS, 0);

        self.write_8(COMMANDS_CONTROL, 0);
        self.write_8(ANSWERS_CONTROL, 0);
        let commands = self.control.phys_addr as u32;
        self.write_32(COMMANDS, commands);
        self.write_32(COMMANDS + 4, 0);
        self.write_32(ANSWERS, commands + ANSWERS_OFFSET as u32);
        self.write_32(ANSWERS + 4, 0);
        self.write_8(COMMANDS_SIZE, 2);
        self.write_8(ANSWERS_SIZE, 2);
        const RESET: u16 = 1 << 15;
        self.write_16(COMMANDS_READ, RESET);
        // Not all controllers confirm this.
        let _ = wait(20, || self.read_16(COMMANDS_READ) & RESET != 0);
        self.write_16(COMMANDS_READ, 0);
        let _ = wait(20, || self.read_16(COMMANDS_READ) & RESET == 0);
        self.write_16(COMMANDS_WRITTEN, 0);
        self.write_16(ANSWERS_WRITTEN, RESET);
        self.write_16(ANSWERS_PER_INTERRUPT, 1);
        self.write_8(COMMANDS_CONTROL, 2);
        self.write_8(ANSWERS_CONTROL, 3);
        Ok(())
    }

    /// Sends a command to a part of a codec.
    fn call(&mut self, codec: u32, node: u32, command: u32) -> Result<u32> {
        let next = (self.read_16(COMMANDS_WRITTEN) + 1) % ENTRIES;
        let place = self.control.user_va + usize::from(next) * 4;
        // SAFETY: inside the control page. The controller reads it after the next line.
        unsafe { write_volatile(place as *mut u32, codec << 28 | node << 20 | command) };
        self.write_16(COMMANDS_WRITTEN, next);
        for _ in 0..64 {
            let arrived = || self.read_16(ANSWERS_WRITTEN) % ENTRIES != self.answer;
            // Codecs answer within microseconds.
            if !(0..2000).any(|_| arrived()) {
                wait(100, arrived)?;
            }
            self.answer = (self.answer + 1) % ENTRIES;
            self.write_8(ANSWERS_STATUS, 5);
            let place = self.control.user_va + ANSWERS_OFFSET + usize::from(self.answer) * 8;
            // SAFETY: inside the control page, and the controller has written it.
            let [answer, origin] = unsafe { read_volatile(place as *const [u32; 2]) };
            // Codecs can also report something that nobody asked for.
            if origin & 1 << 4 == 0 {
                return Ok(answer);
            }
        }
        Err(errno::EIO)
    }

    /// First child of a node and their number.
    fn children(&mut self, codec: u32, node: u32) -> Result<core::ops::Range<u32>> {
        let answer = self.call(codec, node, GET | CHILDREN)?;
        let first = answer >> 16 & 0xFF;
        Ok(first..first + (answer & 0xFF))
    }

    /// Turns on amplifiers that are not part of the way to an output.
    fn start_amplifiers(&mut self, codec: u32, group: u32) -> Result<()> {
        for node in self.children(codec, group)? {
            let widget = self.call(codec, node, GET | WIDGET)?;
            if widget >> 20 & 0xF == 4 && self.call(codec, node, GET | PIN)? & 1 << 16 != 0 {
                self.call(codec, node, SET_AMPLIFIER | 2)?;
            }
        }
        // Codecs of Realtek, which most netbooks have, control the amplifier of the speakers with
        // a register of their own: number, bits to clear, bits to set.
        let id = self.call(codec, 0, GET | ID)?;
        let (register, clear, set) = match id {
            0x10EC_0262 => (0x7, 0, 1 << 5),
            0x10EC_0267 | 0x10EC_0268 => (0x7, 0, 1 << 13),
            0x10EC_0269 | 0x10EC_0662 => {
                let version = self.vendor_data(codec, 0)? >> 4 & 0xF;
                match (id & 0xFFFF, version) {
                    (0x269, 1) => (0xD, 0, 1 << 14),
                    (0x269, 2) => (0x4, 1 << 15, 0),
                    (0x269, 3) => (0x10, 1 << 9, 0),
                    (0x662, 3) => (0x4, 1 << 10, 0),
                    _ => return Ok(()),
                }
            }
            0x10EC_0272 | 0x10EC_0273 | 0x10EC_0663 | 0x10EC_0665 | 0x10EC_0670..=0x10EC_0672 => {
                (0xD, 0, 1 << 14)
            }
            _ => return Ok(()),
        };
        let value = self.vendor_data(codec, register)? & !clear | set;
        self.call(codec, VENDOR_NODE, CHOOSE_VENDOR_DATA | register)?;
        self.call(codec, VENDOR_NODE, SET_VENDOR_DATA | value)?;

        // An unused pin can tell that a signal of the codec switches the amplifier.
        let hint = self.call(codec, 0x1D, GET_PIN_USE)?;
        let sum = (hint & 0xFFFE).count_ones();
        if hint & 1 != 0 && hint >> 30 == 1 && hint >> 16 & 0xF == sum {
            let signal = match hint >> 3 & 7 {
                1 => 1,
                3 => 2,
                7 => 4,
                _ => return Ok(()),
            };
            for command in [ENABLE_GPIO, GPIO_IS_OUTPUT, SET_GPIO] {
                self.call(codec, group, command | signal)?;
            }
        }
        Ok(())
    }

    fn vendor_data(&mut self, codec: u32, register: u32) -> Result<u32> {
        self.call(codec, VENDOR_NODE, CHOOSE_VENDOR_DATA | register)?;
        Ok(self.call(codec, VENDOR_NODE, GET_VENDOR_DATA)? & 0xFFFF)
    }

    pub fn outputs(&self) -> usize {
        self.outputs.iter().flatten().count()
    }

    /// `trust`: use only what is connected according to the BIOS.
    fn find_outputs(&mut self, codec: u32, trust: bool) -> Result<()> {
        for group in self.children(codec, 0)? {
            if self.call(codec, group, GET | GROUP_TYPE)? & 0xFF != 1 {
                continue;
            }
            self.call(codec, group, POWER)?;
            // Codecs need a moment to wake up.
            sleep(10);
            self.start_amplifiers(codec, group)?;
            for node in self.children(codec, group)? {
                let widget = self.call(codec, node, GET | WIDGET)?;
                let digital = widget & 1 << 9 != 0;
                if widget >> 20 & 0xF != 4 || digital {
                    continue;
                }
                let pin = self.call(codec, node, GET | PIN)?;
                let how = self.call(codec, node, GET_PIN_USE)?;
                // Line output, speaker or headphones, unless nothing is connected.
                let kind = how >> 20 & 0xF;
                let can_output = pin & 1 << 4 != 0;
                if !can_output || (trust && (how >> 30 == 1 || kind > 2)) {
                    continue;
                }
                let free = self.outputs.iter().position(Option::is_none);
                let Some(free) = free else { return Ok(()) };
                if !self.connect(codec, group, node, 0)? {
                    continue;
                }
                let output = Output {
                    codec,
                    node,
                    headphones: kind == 2,
                    speaker: kind == 1,
                    senses: pin & 1 << 2 != 0 && how & 1 << 8 == 0,
                };
                let amplifier = if kind == 2 { HEADPHONE_AMPLIFIER } else { 0 };
                self.call(codec, node, SET_PIN | OUTPUT_ENABLED | amplifier)?;
                if pin & 1 << 16 != 0 {
                    self.call(codec, node, SET_AMPLIFIER | 2)?;
                }
                self.outputs[free] = Some(output);
            }
        }
        Ok(())
    }

    /// Opens the way from a converter to this node. Returns whether there is one.
    fn connect(&mut self, codec: u32, group: u32, node: u32, depth: usize) -> Result<bool> {
        let widget = self.call(codec, node, GET | WIDGET)?;
        let kind = widget >> 20 & 0xF;
        let digital = widget & 1 << 9 != 0;
        if digital || depth > MAX_DEPTH || (depth > 0 && kind == 4) {
            return Ok(false);
        }
        // Amplifiers have their own data or that of the group.
        let amplifier = if widget & 1 << 3 != 0 { node } else { group };
        match kind {
            0 => {
                self.call(codec, node, SET_STREAM | STREAM << 4)?;
                self.call(codec, node, SET_FORMAT | FORMAT)?;
            }
            2..=4 => {
                let (nodes, count) = self.connections(codec, node)?;
                let mut found = None;
                for (i, next) in nodes[..count].iter().enumerate() {
                    if self.connect(codec, group, *next, depth + 1)? {
                        found = Some(i as u32);
                        break;
                    }
                }
                let Some(index) = found else { return Ok(false) };
                if kind != 2 && count > 1 {
                    self.call(codec, node, SELECT | index)?;
                }
                if widget & 1 << 1 != 0 {
                    let gain = self.call(codec, amplifier, GET | INPUT_GAIN)? & 0x7F;
                    self.call(codec, node, SET_GAIN | 0x7000 | index << 8 | gain)?;
                }
            }
            _ => return Ok(false),
        }
        self.call(codec, node, POWER)?;
        if widget & 1 << 2 != 0 {
            let gain = self.call(codec, amplifier, GET | OUTPUT_GAIN)? & 0x7F;
            self.call(codec, node, SET_GAIN | 0xB000 | gain)?;
        }
        Ok(true)
    }

    /// Nodes that this one can get its sound from.
    fn connections(&mut self, codec: u32, node: u32) -> Result<([u32; 32], usize)> {
        let length = self.call(codec, node, GET | CONNECTIONS)?;
        // Short entries have 8 bits, long ones 16. The highest bit marks the end of a range.
        let bits = if length & 0x80 != 0 { 16 } else { 8 };
        let (mut nodes, mut count) = ([0; 32], 0);
        let mut previous = 0;
        for i in 0..length & 0x7F {
            let per_answer = 32 / bits;
            let answer = self.call(codec, node, GET_CONNECTIONS | (i / per_answer * per_answer))?;
            let entry = answer >> (i % per_answer * bits) & ((1 << bits) - 1);
            let next = entry & ((1 << (bits - 1)) - 1);
            let first = if entry != next { previous + 1 } else { next };
            for node in first..=next {
                if count < nodes.len() {
                    nodes[count] = node;
                    count += 1;
                }
            }
            previous = next;
        }
        Ok((nodes, count))
    }

    fn start_stream(&mut self, pages: &Pages) -> Result<()> {
        let inputs = self.read_32(CAPABILITIES) >> 8 & 0xF;
        self.stream = 0x80 + inputs as usize * 0x20;
        let control = self.stream + STREAM_CONTROL;
        self.write_32(control, 0);
        self.write_32(control, 1);
        let _ = wait(50, || self.read_32(control) & 1 != 0);
        self.write_32(control, 0);
        wait(50, || self.read_32(control) & 1 == 0)?;
        for (i, page) in pages.iter().enumerate() {
            let place = (self.control.user_va + LIST_OFFSET + i * 16) as *mut u32;
            let entry = [page.phys_addr as u32, 0, PAGE as u32, 0];
            // SAFETY: inside the control page, which the controller only reads here.
            unsafe { write_volatile(place.cast(), entry) };
        }
        self.write_32(self.stream + STREAM_LENGTH, RING as u32);
        self.write_16(self.stream + STREAM_LAST, PAGES as u16 - 1);
        self.write_16(self.stream + STREAM_FORMAT, FORMAT as u16);
        let list = self.control.phys_addr + LIST_OFFSET;
        self.write_32(self.stream + STREAM_LIST, list as u32);
        self.write_32(self.stream + STREAM_LIST + 4, 0);
        // After a restart of the computer, QEMU only starts a stream that has been stopped.
        // Real controllers need a moment for each change.
        for run in [RUN, 0, RUN] {
            self.write_32(control, STREAM << 20 | run);
            let _ = wait(20, || self.read_32(control) & RUN == run);
        }
        Ok(())
    }

    pub fn position(&mut self) -> usize {
        self.read_32(self.stream + STREAM_POSITION) as usize % RING
    }

    /// Sends a harmless command for a test program.
    pub fn ask(&mut self, command: u32) -> Result<u32> {
        const BEEP: u32 = 0x70A;
        let allowed = match command >> 16 & 0xF {
            // Volume, registers of the vendor, and everything that only reads.
            3 | 5 | 0xA..=0xD | 0xF => true,
            _ => command >> 8 & 0xFFF == BEEP,
        };
        let codec = self.outputs.iter().flatten().next();
        match codec.map(|output| output.codec) {
            Some(codec) if allowed => self.call(codec, 0, command & 0x0FFF_FFFF),
            _ => Err(errno::EINVAL),
        }
    }

    pub fn check_jack(&mut self) -> bool {
        let mut plugged = false;
        for output in self.outputs.into_iter().flatten() {
            if output.headphones && output.senses {
                let answer = self.call(output.codec, output.node, GET_PRESENCE);
                plugged |= answer.is_ok_and(|answer| answer >> 31 != 0);
            }
        }
        if plugged != self.headphones {
            self.headphones = plugged;
            let pin = if plugged { 0 } else { OUTPUT_ENABLED };
            for output in self.outputs.into_iter().flatten().filter(|o| o.speaker) {
                let _ = self.call(output.codec, output.node, SET_PIN | pin);
            }
        }
        plugged
    }
}
