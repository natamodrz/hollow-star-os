#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

//! Draws smooth shapes in any size. Works without a heap and with whole numbers only.
//!
//! [`Mask`] collects the outline of a shape and knows how much of each pixel is inside. [`Pen`]
//! makes outlines of circles, lines and other shapes. [`icon::draw`] reads the icons of the system.

pub mod icon;
mod mask;
mod pen;

pub use mask::Mask;
pub use pen::{Pen, Transform};

/// Parts of a pixel, or of a unit of a drawing.
pub const ONE: i32 = 256;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

impl Point {
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }

    fn length(self) -> i32 {
        let square = |v: i32| (i64::from(v) * i64::from(v)).cast_unsigned();
        (square(self.x) + square(self.y)).isqrt() as i32
    }

    /// Same direction with another length.
    fn with_length(self, length: i32) -> Self {
        let old = i64::from(self.length().max(1));
        let scale = |v: i32| (i64::from(v) * i64::from(length) / old) as i32;
        Self::new(scale(self.x), scale(self.y))
    }
}

impl core::ops::Add for Point {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self::new(self.x + other.x, self.y + other.y)
    }
}

impl core::ops::Sub for Point {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        Self::new(self.x - other.x, self.y - other.y)
    }
}

impl core::ops::Neg for Point {
    type Output = Self;

    fn neg(self) -> Self {
        Self::new(-self.x, -self.y)
    }
}

/// Picture with the colors `0x00RRGGBB`.
pub struct Picture<'a> {
    pub pixels: &'a mut [u32],
    pub width: usize,
}
