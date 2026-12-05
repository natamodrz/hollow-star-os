//! Speed and acceleration of the pointer, which the user chooses for mice and touchpads apart.

use crate::settings;

/// How far the pointer goes for a movement of a mouse or a touchpad.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Motion {
    /// In percent.
    speed: i32,
    /// 0 is none, 2 the most.
    acceleration: i32,
    /// What was less than a pixel, in 256ths.
    rest: (i32, i32),
}

impl Motion {
    /// Settings `mouse_speed` and `mouse_accel`, or `pad_speed` and `pad_accel`.
    pub fn new(all: &str, touchpad: bool) -> Self {
        let [speed, acceleration] = if touchpad {
            ["pad_speed", "pad_accel"]
        } else {
            ["mouse_speed", "mouse_accel"]
        };
        let number = |key| settings::get(all, key).and_then(|v| v.parse::<i32>().ok());
        Self {
            speed: number(speed).unwrap_or(100).clamp(25, 300),
            // Touchpads speed up fast movements themselves.
            acceleration: number(acceleration)
                .unwrap_or(i32::from(!touchpad))
                .clamp(0, 2),
            rest: (0, 0),
        }
    }

    /// Pixels for a movement of the device.
    pub fn step(&mut self, x: i32, y: i32) -> (i32, i32) {
        // Fast movements go further: up to 1.75 or 2.5 times.
        let fast = x.abs().max(y.abs()).min(16);
        let gain = self.speed * (256 + self.acceleration * fast * 12) / 100;
        let (x, y) = (self.rest.0 + x * gain, self.rest.1 + y * gain);
        let moved = (x / 256, y / 256);
        self.rest = (x % 256, y % 256);
        moved
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slow_and_fast() {
        let mut normal = Motion::new("mouse_accel=0\n", false);
        assert_eq!(normal.step(5, -3), (5, -3));
        let mut slow = Motion::new("mouse_speed=50\nmouse_accel=0\n", false);
        assert_eq!(slow.step(1, 0), (0, 0));
        assert_eq!(slow.step(1, 0), (1, 0));
        let mut quick = Motion::new("mouse_accel=2\n", false);
        assert_eq!(quick.step(1, 0), (1, 0));
        assert_eq!(quick.step(20, 0), (50, 0));
        let pad = Motion::new("", true);
        assert_eq!(pad.acceleration, 0);
    }
}
