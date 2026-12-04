//! Turns frequencies into samples.

use crate::tables::{CIRCLE, TURNS_LONG, TURNS_SHORT};

/// Product with a number in 1/2^30.
pub fn scale(value: i32, by: i32) -> i32 {
    ((i64::from(value) * i64::from(by)) >> 30) as i32
}

type Complex = (i32, i32);

/// Turns `value` clockwise by an angle with this cosine and sine.
fn turn((re, im): Complex, cos: i32, sin: i32) -> Complex {
    let sum = |a: i32, b: i32, c: i32, d: i32| {
        // Without rounding, small errors would add up in the first value.
        ((i64::from(a) * i64::from(b) + i64::from(c) * i64::from(d) + (1 << 29)) >> 30) as i32
    };
    (sum(re, cos, im, sin), sum(im, cos, -re, sin))
}

/// Cosine transform (type IV) of 1024 or 128 values in place, without scaling.
pub fn cosine(values: &mut [i32]) {
    let len = values.len();
    let half = len / 2;
    let turns: &[i32] = if len == 1024 {
        &TURNS_LONG
    } else {
        &TURNS_SHORT
    };
    let turns = turns.as_chunks::<2>().0;
    let mut points = [(0, 0); 512];
    let points = &mut points[..half];
    let shift = usize::BITS - half.trailing_zeros();
    for (n, [cos, sin]) in turns.iter().enumerate() {
        let value = (values[2 * n], values[len - 1 - 2 * n]);
        points[n.reverse_bits() >> shift] = turn(value, *cos, *sin);
    }

    let circle = CIRCLE.as_chunks::<2>().0;
    let mut size = 1;
    while size < half {
        let step = 256 / size;
        for group in points.chunks_exact_mut(2 * size) {
            let (low, high) = group.split_at_mut(size);
            for ((a, b), [cos, sin]) in low.iter_mut().zip(high).zip(circle.iter().step_by(step)) {
                let turned = turn(*b, *cos, *sin);
                *b = (a.0.wrapping_sub(turned.0), a.1.wrapping_sub(turned.1));
                *a = (a.0.wrapping_add(turned.0), a.1.wrapping_add(turned.1));
            }
        }
        size *= 2;
    }

    for (k, ([cos, sin], point)) in turns.iter().zip(points).enumerate() {
        let (re, im) = turn(*point, *cos, *sin);
        values[2 * k] = re;
        values[len - 1 - 2 * k] = im.wrapping_neg();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_definition() {
        for len in [128_usize, 1024] {
            let mut seed = 1_u32;
            let input: Vec<i32> = (0..len)
                .map(|_| {
                    seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                    (seed >> 14) as i32 - (1 << 17)
                })
                .collect();
            let mut output = input.clone();
            cosine(&mut output);
            for (n, found) in output.iter().enumerate() {
                let angle = std::f64::consts::PI / len as f64 * (n as f64 + 0.5);
                let wanted: f64 = (input.iter().enumerate())
                    .map(|(k, x)| f64::from(*x) * (angle * (k as f64 + 0.5)).cos())
                    .sum();
                assert!(
                    (wanted - f64::from(*found)).abs() < 40.0,
                    "{n}: {wanted} {found}"
                );
            }
        }
    }
}
