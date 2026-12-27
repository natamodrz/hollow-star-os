//! Icons that programs bring along, in the size that the desktop takes.

/// Side length of the largest icon for the desktop.
pub const SIDE: usize = 64;
/// Smaller pictures would look coarse.
pub const LEAST: usize = 24;
/// Larger pictures are not icons.
const MOST: usize = 2048;

/// Makes a square icon of a picture of `0xAARRGGBB` pixels, with empty space around it if it is not
/// square. Large ones get smaller. Returns the side length.
pub fn fit(
    pixels: &[u32],
    (width, height): (usize, usize),
    out: &mut [u32; SIDE * SIDE],
) -> Option<usize> {
    let large = width.max(height);
    if width.min(height) == 0 || !(LEAST..=MOST).contains(&large) || pixels.len() < width * height {
        return None;
    }
    let side = large.min(SIDE);
    let (left, top) = ((large - width) / 2, (large - height) / 2);
    let source = |x: usize, y: usize| {
        let (x, y) = (x.checked_sub(left)?, y.checked_sub(top)?);
        (x < width && y < height).then(|| pixels[y * width + x])
    };
    // Points of the picture below one of the icon, and how much of each.
    let below = |at: usize| {
        let (start, end) = (at * large, (at + 1) * large);
        let part = move |i: usize| end.min((i + 1) * side) - start.max(i * side);
        (start / side..end.div_ceil(side)).map(move |i| (i, part(i) as u64))
    };
    for (i, pixel) in out[..side * side].iter_mut().enumerate() {
        let (mut color, mut alpha) = ([0u64; 3], 0);
        for (y, high) in below(i / side) {
            for (x, wide) in below(i % side) {
                let [a, parts @ ..] = source(x, y).unwrap_or(0).to_be_bytes();
                let weight = high * wide * u64::from(a);
                alpha += weight;
                for (sum, part) in color.iter_mut().zip(parts) {
                    *sum += weight * u64::from(part);
                }
            }
        }
        *pixel = match alpha {
            0 => 0,
            _ => {
                let [r, g, b] = color.map(|sum| ((sum + alpha / 2) / alpha) as u8);
                let whole = (large * large) as u64;
                u32::from_be_bytes([((alpha + whole / 2) / whole) as u8, r, g, b])
            }
        };
    }
    Some(side)
}

/// The best picture in the property `_NET_WM_ICON` of X11: width, height and pixels, again and
/// again. That is the smallest one that has [`SIDE`], or the largest one.
pub fn choose(property: &[u32]) -> Option<(&[u32], (usize, usize))> {
    let mut rest = property;
    let mut best: Option<(&[u32], (usize, usize))> = None;
    while let [width, height, more @ ..] = rest {
        let (width, height) = (*width as usize, *height as usize);
        // The end may be missing.
        let Some((pixels, next)) = width
            .checked_mul(height)
            .and_then(|count| more.split_at_checked(count))
        else {
            break;
        };
        rest = next;
        let new = width.max(height);
        let better = best.is_none_or(|(_, (w, h))| match w.max(h) {
            old if old < SIDE => new > old,
            old => (SIDE..old).contains(&new),
        });
        if better && width.min(height) > 0 {
            best = Some((pixels, (width, height)));
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: u32 = 0xFFFF_0000;

    #[test]
    fn icons_fit() {
        let mut out = [1; SIDE * SIDE];
        assert_eq!(fit(&[RED; 48 * 48], (48, 48), &mut out), Some(48));
        assert!(out[..48 * 48].iter().all(|p| *p == RED));
        // Twice as wide as it is high: empty rows above and below.
        assert_eq!(fit(&[RED; 128 * 64], (128, 64), &mut out), Some(64));
        assert_eq!((out[0], out[32 * 64], out[63 * 64]), (0, RED, 0));
        // Transparent points have no color.
        let mixed: [u32; 128 * 128] =
            core::array::from_fn(|i| if i % 2 == 0 { RED } else { 0x0000_FF00 });
        assert_eq!(fit(&mixed, (128, 128), &mut out), Some(64));
        assert!(out.iter().all(|p| *p == 0x80FF_0000));
        for wrong in [(0, 48), (16, 16), (48, 49), (4096, 1)] {
            assert_eq!(fit(&[RED; 48 * 48], wrong, &mut out), None);
        }
    }

    #[test]
    fn the_best_icon_is_chosen() {
        let mut all = Vec::new();
        for side in [16u32, 128, 64, 256, 32] {
            all.extend([side, side]);
            all.extend((0..side * side).map(|_| side));
        }
        assert_eq!(choose(&all).map(|icon| icon.1), Some((64, 64)));
        assert_eq!(choose(&all).map(|icon| icon.0[0]), Some(64));
        // Without the end of the second one.
        assert_eq!(choose(&all[..400]).map(|icon| icon.1), Some((16, 16)));
        assert_eq!(choose(&[]), None);
        assert_eq!(choose(&[u32::MAX, u32::MAX, 1]), None);
    }
}
