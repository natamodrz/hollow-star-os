//! Legacy 80x25 VGA text console (`0xB8000`) diagnostic mirror.

use core::sync::atomic::{AtomicUsize, Ordering};

const VGA_PHYS_ADDR: usize = 0x000B_8000;
const VGA_COLS: usize = 80;
const VGA_ROWS: usize = 25;
const ATTR_DEFAULT: u8 = 0x07; // Light gray on black
const ATTR_YELLOW: u8 = 0x0E; // Golden yellow/amber banner highlight
const ATTR_WHITE: u8 = 0x0F; // Bright white banner header text

static PHYS_WINDOW: AtomicUsize = AtomicUsize::new(0);

/// Sets where physical memory is mapped. It starts at its physical address.
pub fn set_phys_window(offset: usize) {
    PHYS_WINDOW.store(offset, Ordering::Relaxed);
}

fn cells() -> *mut u16 {
    (PHYS_WINDOW.load(Ordering::Relaxed) + VGA_PHYS_ADDR) as *mut u16
}

pub struct VgaTextConsole {
    row: usize,
    col: usize,
    enabled: bool,
}

impl VgaTextConsole {
    pub const fn new() -> Self {
        Self {
            row: 0,
            col: 0,
            enabled: false,
        }
    }

    pub fn init(&mut self) {
        self.enabled = true;
        self.clear();
    }

    pub fn clear(&mut self) {
        if !self.enabled {
            return;
        }
        for r in 0..VGA_ROWS {
            for c in 0..VGA_COLS {
                self.put_cell(r, c, b' ', ATTR_DEFAULT);
            }
        }
        self.row = 0;
        self.col = 0;
    }

    pub fn write_byte(&mut self, byte: u8) {
        if !self.enabled {
            return;
        }
        match byte {
            b'\n' => self.newline(),
            b'\r' => self.col = 0,
            b'\t' => {
                let spaces = 4 - (self.col % 4);
                for _ in 0..spaces {
                    self.write_byte(b' ');
                }
            }
            0x20..=0x7E => {
                let attr = match self.row {
                    0 | 6 => ATTR_YELLOW,
                    1..=5 => ATTR_WHITE,
                    _ => ATTR_DEFAULT,
                };
                self.put_cell(self.row, self.col, byte, attr);
                self.col += 1;
                if self.col >= VGA_COLS {
                    self.newline();
                }
            }
            _ => {}
        }
    }

    fn newline(&mut self) {
        self.col = 0;
        if self.row + 1 < VGA_ROWS {
            self.row += 1;
        } else {
            self.scroll_up();
        }
    }

    fn scroll_up(&mut self) {
        let base = cells();
        for r in 1..VGA_ROWS {
            for c in 0..VGA_COLS {
                // SAFETY: `0xB8000` holds `80 * 25` `u16` VGA text cells mapped in boot memory.
                unsafe {
                    let val = core::ptr::read_volatile(base.add(r * VGA_COLS + c));
                    core::ptr::write_volatile(base.add((r - 1) * VGA_COLS + c), val);
                }
            }
        }
        for c in 0..VGA_COLS {
            self.put_cell(VGA_ROWS - 1, c, b' ', ATTR_DEFAULT);
        }
    }

    fn put_cell(&self, row: usize, col: usize, ch: u8, attr: u8) {
        let idx = row * VGA_COLS + col;
        let cell = u16::from(attr) << 8 | u16::from(ch);
        // SAFETY: `0xB8000` is the standard VGA text mode buffer (`80*25` cells).
        unsafe {
            core::ptr::write_volatile(cells().add(idx), cell);
        }
    }
}

impl Default for VgaTextConsole {
    fn default() -> Self {
        Self::new()
    }
}
