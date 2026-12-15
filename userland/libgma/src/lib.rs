#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

//! Commands for the blitter of Intel GMA 950 and 3150: it copies pictures inside the memory of the
//! graphics adapter while the CPU does something else, and without a torn picture.
//!
//! The adapter reads commands from a ring of memory. We write them at its tail, and it moves the
//! head. Newer adapters show two pictures in turn instead, see [`flip`].

pub mod cursor;
pub mod flip;
pub mod gen75;
pub mod rcs;

/// Bytes of memory for commands.
pub const RING: u32 = 16 * 1024;

// Registers in the page at 0x2000.
const TAIL: u32 = 0x30;
const HEAD: u32 = 0x34;
const START: u32 = 0x38;
const CONTROL: u32 = 0x3C;
const STATUS_MASK: u32 = 0x98;
const MODE: u32 = 0x9C;
const INTERRUPT_MASK: u32 = 0xA8;

const HEAD_PLACE: u32 = 0x1F_FFFC;
const VALID: u32 = 1;
/// The upper half tells which bits change.
const GO_ON: u32 = 1 << 8 << 16;

const FLUSH: u32 = 0x04 << 23;
const SCAN_LINES: u32 = 0x12 << 23;
const WAIT: u32 = 0x03 << 23;
/// Copies all four bytes of each pixel between two places given by x and y (`XY_SRC_COPY_BLT`).
const COPY: u32 = 2 << 29 | 0x53 << 22 | 3 << 20 | 6;
/// Fills a rectangle with a solid 32-bit color (`XY_COLOR_BLT`, 6 dwords = 4 payload dwords).
const COLOR_FILL: u32 = 2 << 29 | 0x50 << 22 | 3 << 20 | 4;
const PIXELS_32: u32 = 3 << 24;
const KEEP_SOURCE: u32 = 0xCC << 16;
const SOLID_PATTERN: u32 = 0xF0 << 16;

/// Ends all writes of the newer blitters, forgets old places, and then writes a number to memory.
const FLUSH_AND_TELL: u32 = 0x26 << 23 | 1 << 18 | 1 << 14 | 2;
const OWN_MEMORY: u32 = 1 << 2;

/// Bytes for the longest command, with an empty one at the end.
const LONGEST: u32 = 16 * 4;

pub trait Hardware {
    fn read(&self, register: u32) -> u32;
    fn write(&mut self, register: u32, value: u32);
    /// Writes to the memory for commands.
    fn put(&mut self, offset: u32, value: u32);
    /// Returns when the adapter can see everything that was written to its memory.
    fn finish_writes(&mut self);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl Area {
    pub fn touches(&self, other: &Self) -> bool {
        self.x < other.x + other.w
            && other.x < self.x + self.w
            && self.y < other.y + other.h
            && other.y < self.y + self.h
    }

    pub fn union(&self, other: &Self) -> Self {
        let (x, y) = (self.x.min(other.x), self.y.min(other.y));
        let right = (self.x + self.w).max(other.x + other.w);
        let bottom = (self.y + self.h).max(other.y + other.h);
        Self {
            x,
            y,
            w: right - x,
            h: bottom - y,
        }
    }
}

/// Where the adapter sends the picture.
#[derive(Debug, Clone, Copy)]
pub struct Output {
    /// 0 or 1.
    pub pipe: u32,
    pub rows: u32,
}

pub struct Blitter<H> {
    hardware: H,
    tail: u32,
    /// Where the newer blitters tell how many copies they have finished.
    counter: Option<u32>,
    copies: u32,
}

impl<H: Hardware> Blitter<H> {
    /// `ring` is the place of the memory for commands, as the adapter sees it.
    ///
    /// The blitters from Sandy Bridge on have the same registers at another place. They need a
    /// `counter`: the place of 4 bytes, where they write [`Self::copies`] after each copy.
    pub fn new(hardware: H, ring: u32, counter: Option<u32>) -> Option<Self> {
        let mut blitter = Self {
            hardware,
            tail: 0,
            counter,
            copies: 0,
        };
        blitter.stop();
        let hardware = &mut blitter.hardware;
        if hardware.read(HEAD) & HEAD_PLACE != 0 {
            return None;
        }
        // We never wait for interrupts.
        hardware.write(STATUS_MASK, u32::MAX);
        hardware.write(INTERRUPT_MASK, u32::MAX);
        hardware.write(START, ring);
        hardware.write(HEAD, 0);
        hardware.write(TAIL, 0);
        hardware.read(TAIL);
        hardware.write(CONTROL, (RING - 4096) | VALID);
        hardware.write(MODE, GO_ON);
        (hardware.read(CONTROL) & VALID != 0).then_some(blitter)
    }

    pub fn stop(&mut self) {
        let hardware = &mut self.hardware;
        let tail = hardware.read(TAIL);
        hardware.write(HEAD, tail);
        hardware.read(HEAD);
        hardware.write(CONTROL, 0);
        hardware.read(CONTROL);
        hardware.write(HEAD, 0);
        hardware.write(TAIL, 0);
    }

    fn head(&self) -> u32 {
        self.hardware.read(HEAD) & HEAD_PLACE
    }

    /// Number of copies that were asked for.
    pub fn copies(&self) -> u32 {
        self.copies
    }

    pub fn is_busy(&self) -> bool {
        self.head() != self.tail
    }

    /// Whether another command fits.
    pub fn has_room(&self) -> bool {
        // The space up to the end may be skipped.
        (self.head() + RING - self.tail - 8) % RING >= 2 * LONGEST
    }

    /// Copies an area between two pictures of the same width (`pitch` is in bytes), which start at
    /// `from` and `to`. With `output`, `to` is on the screen and the copy waits until the screen
    /// does not read that area. Returns at once. There must be room.
    pub fn copy(&mut self, from: u32, to: u32, pitch: u32, area: Area, output: Option<Output>) {
        self.blit(from, pitch, area.x, area.y, to, pitch, area, output);
    }

    /// Copies a rectangle from `(src_x, src_y)` in `from` (`from_pitch` bytes/row) to `dst` in
    /// `to` (`to_pitch` bytes/row). Used for both screen copies and GPU window composition.
    #[allow(clippy::too_many_arguments)]
    pub fn blit(
        &mut self,
        from: u32,
        from_pitch: u32,
        src_x: u32,
        src_y: u32,
        to: u32,
        to_pitch: u32,
        dst: Area,
        output: Option<Output>,
    ) {
        if RING - self.tail < LONGEST {
            for offset in (self.tail..RING).step_by(4) {
                self.hardware.put(offset, 0);
            }
            self.tail = 0;
        }
        let mut commands = [0; LONGEST as usize / 4];
        let mut len = 0;
        // As in the Linux driver, lower areas are not worth it, and after a whole screen the
        // blitter needs some time to start.
        if let Some(output) = output.filter(|_| dst.h > 4) {
            let last = dst.y + dst.h - 1 - if dst.h == output.rows { 2 } else { 0 };
            let lines = [SCAN_LINES | output.pipe << 20, dst.y << 16 | last];
            commands[..2].copy_from_slice(&lines);
            // They always come in pairs.
            commands[2..4].copy_from_slice(&lines);
            commands[4] = WAIT | 1 << (1 + 4 * output.pipe);
            len = 5;
        }
        let dst_start = dst.y << 16 | dst.x;
        let dst_end = (dst.y + dst.h) << 16 | (dst.x + dst.w);
        let src_start = src_y << 16 | src_x;
        let format = PIXELS_32 | KEEP_SOURCE | to_pitch;
        let copy = [
            COPY, format, dst_start, dst_end, to, src_start, from_pitch, from,
        ];
        commands[len..len + copy.len()].copy_from_slice(&copy);
        len += copy.len();
        self.submit_tail(&mut commands, len);
    }

    /// Fills `area` in `to` (`pitch` bytes/row) with solid 32-bit `color` (`0x00RRGGBB`) using
    /// `XY_COLOR_BLT`.
    pub fn fill(&mut self, to: u32, pitch: u32, area: Area, color: u32) {
        if RING - self.tail < LONGEST {
            for offset in (self.tail..RING).step_by(4) {
                self.hardware.put(offset, 0);
            }
            self.tail = 0;
        }
        let mut commands = [0; LONGEST as usize / 4];
        let start = area.y << 16 | area.x;
        let end = (area.y + area.h) << 16 | (area.x + area.w);
        let format = PIXELS_32 | SOLID_PATTERN | pitch;
        let cmd = [COLOR_FILL, format, start, end, to, color];
        commands[..cmd.len()].copy_from_slice(&cmd);
        self.submit_tail(&mut commands, cmd.len());
    }

    fn submit_tail(&mut self, commands: &mut [u32; LONGEST as usize / 4], mut len: usize) {
        self.copies = self.copies.wrapping_add(1);
        match self.counter {
            Some(place) => {
                let tell = [FLUSH_AND_TELL, place | OWN_MEMORY, self.copies];
                commands[len..len + tell.len()].copy_from_slice(&tell);
                // The upper half of the number is empty.
                len += tell.len() + 1;
            }
            None => {
                commands[len] = FLUSH;
                len += 1;
            }
        }
        // The tail must stay a multiple of 8, and the head only passes the last, empty command when
        // everything has been written.
        len = (len + 1).next_multiple_of(2);
        for (i, command) in (0..).zip(&commands[..len]) {
            self.hardware.put(self.tail + i * 4, *command);
        }
        self.hardware.finish_writes();
        self.tail = (self.tail + len as u32 * 4) % RING;
        self.hardware.write(TAIL, self.tail);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::rc::Rc;

    const RING_PLACE: u32 = 0x8000;
    const PITCH: u32 = 256;

    /// Does what the adapter does. Pictures have 64 x 32 pixels.
    #[derive(Default)]
    struct Adapter {
        registers: HashMap<u32, u32>,
        memory: Vec<u32>,
        waits: Vec<[u32; 3]>,
        paused: bool,
    }

    impl Adapter {
        fn register(&self, register: u32) -> u32 {
            self.registers.get(&register).copied().unwrap_or(0)
        }

        fn next(&mut self) -> u32 {
            let head = self.register(HEAD);
            let value = self.memory[((self.register(START) + head) / 4) as usize];
            self.registers.insert(HEAD, (head + 4) % RING);
            value
        }

        fn run(&mut self) {
            assert_eq!(self.register(TAIL) % 8, 0);
            while !self.paused
                && self.register(CONTROL) & VALID != 0
                && self.register(HEAD) != self.register(TAIL)
            {
                match self.next() {
                    0 | FLUSH => {}
                    command if command & !(1 << 20) == SCAN_LINES => {
                        let lines = self.next();
                        assert_eq!([self.next(), self.next()], [command, lines]);
                        let wait = self.next();
                        self.waits.push([command >> 20 & 1, lines, wait & !WAIT]);
                    }
                    COPY => {
                        let [format, start, end, to, source, pitch, from] =
                            [(); 7].map(|()| self.next());
                        assert_eq!(format, 0x03CC_0000 | pitch);
                        assert_eq!(source, start);
                        for y in start >> 16..end >> 16 {
                            for x in start & 0xFFFF..end & 0xFFFF {
                                let place = y * pitch + x * 4;
                                let pixel = self.memory[((from + place) / 4) as usize];
                                self.memory[((to + place) / 4) as usize] = pixel;
                            }
                        }
                    }
                    FLUSH_AND_TELL => {
                        let [place, number, upper] = [(); 3].map(|()| self.next());
                        assert_eq!((place & 7, upper), (OWN_MEMORY, 0));
                        self.memory[((place & !7) / 4) as usize] = number;
                    }
                    other => panic!("unknown command {other:#x}"),
                }
            }
        }
    }

    #[derive(Clone, Default)]
    struct Shared(Rc<RefCell<Adapter>>);

    impl Hardware for Shared {
        fn read(&self, register: u32) -> u32 {
            self.0.borrow().register(register)
        }

        fn write(&mut self, register: u32, value: u32) {
            self.0.borrow_mut().registers.insert(register, value);
            if register == TAIL {
                self.0.borrow_mut().run();
            }
        }

        fn put(&mut self, offset: u32, value: u32) {
            self.0.borrow_mut().memory[((RING_PLACE + offset) / 4) as usize] = value;
        }

        fn finish_writes(&mut self) {}
    }

    fn blitter() -> (Shared, Blitter<Shared>) {
        let adapter = Shared::default();
        adapter.0.borrow_mut().memory = vec![0; ((RING_PLACE + RING) / 4) as usize];
        let blitter = Blitter::new(adapter.clone(), RING_PLACE, None).unwrap();
        (adapter, blitter)
    }

    #[test]
    fn copies_around_the_ring() {
        let (adapter, mut blitter) = blitter();
        let output = Output { pipe: 1, rows: 32 };
        for i in 0..2000 {
            let area = Area {
                x: i % 50,
                y: i % 20,
                w: 3,
                h: 5,
            };
            let place = ((area.y * PITCH + area.x * 4) / 4) as usize;
            adapter.0.borrow_mut().memory[place] = i + 1;
            assert!(blitter.has_room());
            let output = (i % 3 > 0).then_some(output);
            blitter.copy(0, 0x4000, PITCH, area, output);
            assert!(!blitter.is_busy());
            assert_eq!(adapter.0.borrow().memory[0x1000 + place], i + 1);
        }
        let adapter = adapter.0.borrow();
        assert_eq!(adapter.waits[0], [1, 1 << 16 | 5, 1 << 5]);
        // Nothing around an area changes.
        assert_eq!(adapter.memory[0x1000 + 31 * 64], 0);
    }

    #[test]
    fn newer_ones_count_their_copies() {
        const COUNTER: u32 = 0x7FF8;
        let (adapter, _) = blitter();
        let mut blitter = Blitter::new(adapter.clone(), RING_PLACE, Some(COUNTER)).unwrap();
        for i in 1..1000 {
            let (x, y, w, h) = (i % 60, i % 30, 2, 2);
            let place = ((y * PITCH + x * 4) / 4) as usize;
            adapter.0.borrow_mut().memory[place] = i;
            blitter.copy(0, 0x4000, PITCH, Area { x, y, w, h }, None);
            let memory = &adapter.0.borrow().memory;
            assert_eq!(memory[0x1000 + place], i);
            assert_eq!(memory[(COUNTER / 4) as usize], blitter.copies());
        }
    }

    #[test]
    fn never_overtakes_the_adapter() {
        let (adapter, mut blitter) = blitter();
        adapter.0.borrow_mut().paused = true;
        let (x, y, w, h) = (0, 0, 64, 32);
        let area = Area { x, y, w, h };
        let output = Some(Output { pipe: 0, rows: h });
        let mut count = 0;
        for _ in 0..3 {
            while blitter.has_room() {
                blitter.copy(0, 0x4000, PITCH, area, output);
                count += 1;
            }
            assert!(blitter.is_busy());
            adapter.0.borrow_mut().paused = false;
            adapter.0.borrow_mut().run();
            assert!(!blitter.is_busy() && blitter.has_room());
            adapter.0.borrow_mut().paused = true;
        }
        let adapter = adapter.0.borrow();
        assert_eq!(adapter.waits.len(), count);
        // The whole screen ends two lines earlier.
        assert_eq!(adapter.waits[0], [0, 29, 1 << 1]);
    }

    #[test]
    fn compares_areas() {
        let area = |x, y, w, h| Area { x, y, w, h };
        assert!(area(0, 0, 5, 5).touches(&area(4, 4, 1, 1)));
        assert!(!area(0, 0, 5, 5).touches(&area(5, 0, 1, 1)));
        assert_eq!(area(0, 2, 5, 5).union(&area(4, 0, 9, 1)), area(0, 0, 13, 7));
    }
}
