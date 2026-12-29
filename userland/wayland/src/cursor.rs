//! What the pointer looks like over windows of programs.

use alloc::vec;
use alloc::vec::Vec;

use libdelta::delta_abi::{
    POINTER_IMAGE_SIZE, POINTER_LOOK_ACROSS, POINTER_LOOK_ARROW, POINTER_LOOK_DOWN,
    POINTER_LOOK_FALLING, POINTER_LOOK_HAND, POINTER_LOOK_HIDDEN, POINTER_LOOK_IMAGE,
    POINTER_LOOK_MOVE, POINTER_LOOK_RISING, POINTER_LOOK_TEXT,
};

use crate::surface::{Buffer, Role};
use crate::{Place, Server, screen};

const SIDE: usize = POINTER_IMAGE_SIZE;

/// The last wish of a program.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Cursor {
    /// One of `POINTER_LOOK_*`.
    Look(u64),
    /// The picture of this surface.
    Surface(u32),
}

/// The upper left part of a picture, as the desktop wants it.
pub fn copy(buffer: &Buffer, scale: i32) -> Vec<u32> {
    let mut pixels = vec![0; SIDE * SIDE];
    let logical = buffer.logical_area(scale);
    let width = (logical.w as usize).min(SIDE);
    let height = (logical.h as usize).min(SIDE);
    let mut row = [0; SIDE * 4];
    for y in 0..height {
        buffer.copy_scaled_row(0, y as i32, width as i32, scale, &mut row[..width * 4]);
        for (to, from) in pixels[y * SIDE..]
            .iter_mut()
            .zip(row[..width * 4].as_chunks().0)
        {
            *to = u32::from_le_bytes(*from);
        }
    }
    pixels
}

/// Shapes of `wp_cursor_shape_device_v1`. The desktop has its own pictures for them.
pub fn shape(number: u32) -> u64 {
    match number {
        4 | 11 | 12 | 16 | 17 => POINTER_LOOK_HAND,
        7..=10 => POINTER_LOOK_TEXT,
        13 | 32 => POINTER_LOOK_MOVE,
        18 | 25 | 26 | 30 => POINTER_LOOK_ACROSS,
        19 | 22 | 27 | 31 => POINTER_LOOK_DOWN,
        20 | 24 | 28 => POINTER_LOOK_RISING,
        21 | 23 | 29 => POINTER_LOOK_FALLING,
        _ => POINTER_LOOK_ARROW,
    }
}

/// Pointers of the X font `cursor` that have a smooth picture here, by the sum of their
/// shape. Programs choose the colors.
const KNOWN: [(u32, u64); 3] = [
    // `xterm`, `left_ptr`, and `X_cursor` of the root window.
    (0xEC9D_1065, POINTER_LOOK_TEXT),
    (0x890B_FCC1, POINTER_LOOK_ARROW),
    (0xCB30_1C75, POINTER_LOOK_ARROW),
];

/// A number that is different for every shape.
fn sum(pixels: &[u32]) -> u32 {
    pixels.iter().fold(0x811C_9DC5, |sum: u32, pixel| {
        (sum ^ pixel >> 24).wrapping_mul(0x0100_0193)
    })
}

impl Server {
    /// A program has chosen another pointer, or has drawn it.
    pub fn show_cursor(&mut self, client: usize) {
        let Some(window) = self.pointer.filter(|place| place.client == client) else {
            return;
        };
        let window = self.window_of(window);
        let from_x11 = self.is_x11(client);
        let Some(cursor) = self.clients[client].as_ref().and_then(|c| c.cursor) else {
            return;
        };
        let number = self
            .surface(window)
            .and_then(|surface| Some(surface.window.as_ref()?.number));
        let Some(number) = number else {
            return;
        };
        let look = match cursor {
            Cursor::Look(look) => look,
            Cursor::Surface(surface) => {
                let surface = self.surface(Place { client, surface });
                let Some(surface) = surface else {
                    return;
                };
                let Role::Cursor(x, y) = surface.role else {
                    return;
                };
                if surface.image.is_empty() {
                    screen::set_pointer(number, POINTER_LOOK_HIDDEN, None);
                    return;
                }
                let sum = sum(&surface.image);
                let known = KNOWN.iter().find(|known| from_x11 && known.0 == sum);
                match known {
                    Some(known) => known.1,
                    None => {
                        let hot = (x.max(0) as u32, y.max(0) as u32);
                        let image = Some((&surface.image[..], hot));
                        screen::set_pointer(number, POINTER_LOOK_IMAGE, image);
                        return;
                    }
                }
            }
        };
        screen::set_pointer(number, look, None);
    }
}
