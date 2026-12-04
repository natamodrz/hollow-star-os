//! Whole numbers with 16 bits behind the point, and matrices of them.

pub type Fixed = i32;
pub const ONE: Fixed = 1 << 16;

pub fn mul(a: Fixed, b: Fixed) -> Fixed {
    ((i64::from(a) * i64::from(b)) >> 16) as Fixed
}

pub fn div(a: Fixed, b: Fixed) -> Fixed {
    ((i64::from(a) << 16) / i64::from(if b == 0 { 1 } else { b })) as Fixed
}

/// Sine and cosine of an angle in degrees.
pub fn sin_cos(angle: Fixed) -> (Fixed, Fixed) {
    const RIGHT: i64 = 90 << 16;
    /// Half of pi with 30 bits behind the point.
    const HALF_PI: i64 = 1_686_629_713;
    let angle = i64::from(angle).rem_euclid(4 * RIGHT);
    let rest = angle % RIGHT;
    let sine = |angle: i64| {
        let x = angle * HALF_PI / RIGHT;
        let square = (x * x) >> 30;
        let series = [72, 42, 20, 6];
        let series = series.iter().fold(1 << 30, |rest: i64, divisor| {
            (1 << 30) - ((square * rest) >> 30) / divisor
        });
        (((x * series) >> 30) + (1 << 13)) >> 14
    };
    let (sin, cos) = (sine(rest) as Fixed, sine(RIGHT - rest) as Fixed);
    match angle / RIGHT {
        0 => (sin, cos),
        1 => (cos, -sin),
        2 => (-sin, -cos),
        _ => (-cos, sin),
    }
}

pub fn dot(a: [Fixed; 3], b: [Fixed; 3]) -> Fixed {
    let sum: i64 = (0..3).map(|i| i64::from(a[i]) * i64::from(b[i])).sum();
    (sum >> 16) as Fixed
}

/// The same direction with the length 1.
pub fn unit(vector: [Fixed; 3]) -> [Fixed; 3] {
    let squares = vector.map(|part| u64::from(part.unsigned_abs()).pow(2));
    let length = squares.iter().fold(0, |sum: u64, s| sum.saturating_add(*s));
    let length = length.isqrt().max(1) as i64;
    vector.map(|part| ((i64::from(part) << 16) / length) as Fixed)
}

/// Rows of numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Matrix(pub [[Fixed; 4]; 4]);

impl Matrix {
    pub const IDENTITY: Self = Self::scaled(ONE, ONE, ONE);

    pub const fn scaled(x: Fixed, y: Fixed, z: Fixed) -> Self {
        Self([[x, 0, 0, 0], [0, y, 0, 0], [0, 0, z, 0], [0, 0, 0, ONE]])
    }

    pub const fn moved(x: Fixed, y: Fixed, z: Fixed) -> Self {
        Self([
            [ONE, 0, 0, x],
            [0, ONE, 0, y],
            [0, 0, ONE, z],
            [0, 0, 0, ONE],
        ])
    }

    pub fn turned(angle: Fixed, axis: [Fixed; 3]) -> Self {
        let (sin, cos) = sin_cos(angle);
        let [x, y, z] = unit(axis);
        let part = |a, b, rest| mul(mul(a, b), ONE - cos) + rest;
        let (sx, sy, sz) = (mul(x, sin), mul(y, sin), mul(z, sin));
        Self([
            [part(x, x, cos), part(x, y, -sz), part(x, z, sy), 0],
            [part(y, x, sz), part(y, y, cos), part(y, z, -sx), 0],
            [part(z, x, -sy), part(z, y, sx), part(z, z, cos), 0],
            [0, 0, 0, ONE],
        ])
    }

    pub fn perspective(angle: Fixed, aspect: Fixed, near: Fixed, far: Fixed) -> Self {
        let (sin, cos) = sin_cos(angle / 2);
        let height = div(cos, sin);
        let depth = near - far;
        Self([
            [div(height, aspect), 0, 0, 0],
            [0, height, 0, 0],
            [0, 0, div(far + near, depth), 2 * mul(far, div(near, depth))],
            [0, 0, -ONE, 0],
        ])
    }

    /// Does `other` first.
    pub fn times(&self, other: &Self) -> Self {
        let column = |c: usize| self.transform(core::array::from_fn(|r| other.0[r][c]));
        let columns: [_; 4] = core::array::from_fn(column);
        Self(core::array::from_fn(|r| {
            core::array::from_fn(|c| columns[c][r])
        }))
    }

    pub fn transform(&self, vector: [Fixed; 4]) -> [Fixed; 4] {
        self.0.map(|row| {
            let sum: i64 = (0..4)
                .map(|i| i64::from(row[i]) * i64::from(vector[i]))
                .sum();
            (sum >> 16) as Fixed
        })
    }

    /// Without movement.
    pub fn turn(&self, [x, y, z]: [Fixed; 3]) -> [Fixed; 3] {
        let [x, y, z, _] = self.transform([x, y, z, 0]);
        [x, y, z]
    }
}
