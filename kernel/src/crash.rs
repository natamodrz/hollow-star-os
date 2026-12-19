//! The message on the screen when the kernel had to stop. Programs no longer run then, so the kernel
//! draws it without any of them.

use core::fmt::{self, Write};
use core::panic::PanicInfo;
use core::ptr::write_volatile;

use hal_core::{Device, DeviceKind, FramebufferInfo};

use crate::sync::IrqSpinLock;
use crate::{arch, log};

pub struct Font {
    capitals: i32,
    glyphs: &'static [Glyph],
    pixels: &'static [u8],
}

pub struct Glyph {
    character: char,
    advance: i32,
    left: i32,
    top: i32,
    width: usize,
    height: usize,
    offset: usize,
}

include!(concat!(env!("OUT_DIR"), "/font.rs"));

/// Red, green and blue.
type Color = [u8; 3];

const PAPER: Color = [0x13, 0x19, 0x26];
const HEADING: Color = [0xF4, 0xB4, 0x1A];
const TEXT: Color = [0xE8, 0xEC, 0xF4];
const MUTED: Color = [0x9A, 0xA6, 0xBC];

const MARGIN: i32 = 32;
const LINE: i32 = 18;

#[derive(Clone, Copy)]
struct Pictures {
    screen: FramebufferInfo,
    /// The adapter may show this memory instead of the screen.
    second: Option<u64>,
}

static PICTURES: IrqSpinLock<Option<Pictures>> = IrqSpinLock::new(None);

/// Tells where the message can be drawn.
pub fn use_screen(screen: Option<Device>, blitter: Option<Device>) {
    let Some(DeviceKind::Screen(screen)) = screen.map(|device| device.kind) else {
        return;
    };
    let second = match blitter.map(|device| device.kind) {
        Some(DeviceKind::Blitter(info)) if info.flips && info.bytes >= screen.bytes() => {
            Some(info.addr)
        }
        _ => None,
    };
    *PICTURES.lock() = Some(Pictures { screen, second });
}

/// Draws the message. All other CPUs must have stopped.
pub fn show(info: &PanicInfo<'_>) {
    draw(|page| page.fill(info));
}

/// Draws a heading and lines of text. All other CPUs must have stopped.
pub fn tell(heading: &str, lines: &[&str]) {
    draw(|page| {
        page.begin(heading);
        for line in lines {
            let _ = writeln!(page, "{line}");
        }
    });
}

fn draw(write: impl Fn(&mut Page)) {
    let Some(pictures) = PICTURES.try_lock().and_then(|pictures| *pictures) else {
        return;
    };
    crate::board::restore_screen(&pictures.screen);
    let places = [Some(pictures.screen.addr), pictures.second];
    for (slot, phys) in places.into_iter().enumerate() {
        let Some(phys) = phys else {
            continue;
        };
        if let Some(at) = arch::map_screen(phys, pictures.screen.bytes(), slot) {
            write(&mut Page::new(pictures.screen, at));
        }
    }
}

struct Page {
    screen: FramebufferInfo,
    /// Kernel address of the first pixel.
    at: usize,
    x: i32,
    /// The line on which letters stand.
    y: i32,
    font: &'static Font,
    color: Color,
}

impl Page {
    fn new(screen: FramebufferInfo, at: usize) -> Self {
        Self {
            screen,
            at,
            x: MARGIN,
            y: MARGIN + TITLE.capitals,
            font: &TITLE,
            color: HEADING,
        }
    }

    /// Clears the page and writes a heading.
    fn begin(&mut self, heading: &str) {
        let (width, height) = (self.screen.width as i32, self.screen.height as i32);
        for y in 0..height {
            for x in 0..width {
                self.pixel(x, y, PAPER);
            }
        }
        let _ = writeln!(self, "{heading}");
        (self.font, self.color, self.y) = (&MONO, MUTED, self.y + 8);
    }

    fn fill(&mut self, info: &PanicInfo<'_>) {
        self.begin("Hollow Star OS had to stop");
        let _ = writeln!(
            self,
            "System musiał się zatrzymać. Zrób zdjęcie tego ekranu i przytrzymaj przycisk zasilania."
        );
        let _ = writeln!(
            self,
            "Take a photo of this screen, then hold the power button."
        );
        (self.color, self.y) = (TEXT, self.y + LINE);
        let _ = writeln!(
            self,
            "Delta Kernel {}, {} bits, CPU {}",
            env!("CARGO_PKG_VERSION"),
            usize::BITS,
            arch::cpu_index()
        );
        let _ = writeln!(self, "{info}");
        (self.color, self.y) = (MUTED, self.y + LINE);
        let lines = (self.screen.height as i32 - MARGIN - self.y) / LINE;
        if lines > 0 {
            log::last_lines(lines as usize, |byte| self.letter(char::from(byte)));
        }
    }

    fn letter(&mut self, character: char) {
        let font = self.font;
        let find = |c: char| {
            let found = font
                .glyphs
                .binary_search_by_key(&c, |glyph| glyph.character);
            found.ok().map(|i| &font.glyphs[i])
        };
        match character {
            '\n' => {
                self.x = MARGIN;
                self.y += font.capitals + LINE - MONO.capitals;
                return;
            }
            '\r' => return,
            _ => {}
        }
        let Some(glyph) = find(character).or_else(|| find('?')) else {
            return;
        };
        if self.x + glyph.advance > self.screen.width as i32 - MARGIN {
            self.letter('\n');
        }
        let pixels = &font.pixels[glyph.offset..][..glyph.width * glyph.height];
        for (i, cover) in pixels.iter().enumerate().filter(|(_, cover)| **cover > 0) {
            let (column, row) = ((i % glyph.width) as i32, (i / glyph.width) as i32);
            let mix = |i: usize| {
                let (from, to) = (i32::from(PAPER[i]), i32::from(self.color[i]));
                (from + (to - from) * i32::from(*cover) / 255) as u8
            };
            let color = [mix(0), mix(1), mix(2)];
            self.pixel(
                self.x + glyph.left + column,
                self.y - glyph.top + row,
                color,
            );
        }
        self.x += glyph.advance;
    }

    fn pixel(&self, x: i32, y: i32, color: Color) {
        let screen = &self.screen;
        let inside = 0..screen.width as i32;
        if !inside.contains(&x) || !(0..screen.height as i32).contains(&y) {
            return;
        }
        let mut value = 0u32;
        for (part, (shift, bits)) in color.into_iter().zip(screen.colors) {
            let part = u32::from(part) >> 8u8.saturating_sub(bits);
            value |= part.checked_shl(shift.into()).unwrap_or(0);
        }
        let bytes = usize::from(screen.bpp).div_ceil(8).min(4);
        let place = y as usize * screen.pitch as usize + x as usize * bytes;
        if place + bytes > screen.bytes() {
            return;
        }
        let at = (self.at + place) as *mut u8;
        if bytes == 4 {
            // SAFETY: inside the mapped pixels, checked above. Four bytes per pixel are aligned.
            unsafe { write_volatile(at.cast::<u32>(), value) };
            return;
        }
        for (i, byte) in value.to_le_bytes().into_iter().take(bytes).enumerate() {
            // SAFETY: inside the mapped pixels, checked above.
            unsafe { write_volatile(at.add(i), byte) };
        }
    }
}

impl Write for Page {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        text.chars().for_each(|character| self.letter(character));
        Ok(())
    }
}
