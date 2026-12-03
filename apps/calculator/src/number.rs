//! Numbers with nine decimal places.

use core::fmt::Write;

use libdelta_ui::Text;

const ONE: i128 = 1_000_000_000;
const PLACES: usize = 9;
/// Larger results do not fit on the display.
const LIMIT: i128 = 1_000_000_000_000_000 * ONE;

#[derive(Clone, Copy, Default)]
pub struct Number(i128);

impl From<i32> for Number {
    fn from(value: i32) -> Self {
        Self(i128::from(value) * ONE)
    }
}

impl Number {
    pub fn parse(text: &str) -> Option<Self> {
        let (negative, text) = match text.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, text),
        };
        let (whole, part) = text.split_once('.').unwrap_or((text, ""));
        if whole.is_empty() {
            return None;
        }
        let mut value = 0;
        let part = part.bytes().chain(core::iter::repeat(b'0')).take(PLACES);
        for digit in whole.bytes().chain(part) {
            value = value * 10 + i128::from(digit.checked_sub(b'0')?);
        }
        Self::checked(if negative { -value } else { value })
    }

    fn checked(value: i128) -> Option<Self> {
        (value.abs() < LIMIT).then_some(Self(value))
    }

    pub fn add(self, other: Self) -> Option<Self> {
        Self::checked(self.0 + other.0)
    }

    pub fn subtract(self, other: Self) -> Option<Self> {
        Self::checked(self.0 - other.0)
    }

    pub fn multiply(self, other: Self) -> Option<Self> {
        Self::checked(rounded(self.0.checked_mul(other.0)?, ONE))
    }

    pub fn divide(self, other: Self) -> Option<Self> {
        (other.0 != 0)
            .then(|| rounded(self.0 * ONE, other.0))
            .and_then(Self::checked)
    }

    pub fn text(self) -> Text<24> {
        let mut text = Text::default();
        if self.0 < 0 {
            text.push('-');
        }
        let value = self.0.unsigned_abs();
        let (whole, mut part) = (value / ONE as u128, value % ONE as u128);
        let _ = write!(text, "{}", whole as u64);
        if part > 0 {
            let mut places = PLACES;
            while part % 10 == 0 {
                part /= 10;
                places -= 1;
            }
            let _ = write!(text, ".{:0places$}", part as u64);
        }
        text
    }
}

fn rounded(value: i128, divisor: i128) -> i128 {
    let half = divisor.abs() / 2;
    (value + if value < 0 { -half } else { half }) / divisor
}
