#![cfg_attr(not(test), no_std)]

//! Tables with many places, of which mostly a few at the beginning are used. Nobody looks at the ones
//! behind them, which also need no memory until then.

use core::ops::{Deref, DerefMut};

pub struct Slots<T, const N: usize> {
    all: [T; N],
    /// All places from here on are free, and none of them was used since [`Self::tidy`].
    end: usize,
}

impl<T, const N: usize> Slots<T, N> {
    pub const fn new(all: [T; N]) -> Self {
        Self { all, end: 0 }
    }

    /// The first free place. It counts as used from now on.
    pub fn find_free(&mut self, is_free: impl Fn(&T) -> bool) -> Option<usize> {
        let found = self.iter().position(is_free);
        found.or_else(|| {
            let next = (self.end < N).then_some(self.end)?;
            self.end += 1;
            Some(next)
        })
    }

    /// Forgets the free places at the end.
    pub fn tidy(&mut self, is_free: impl Fn(&T) -> bool) {
        while self.last().is_some_and(&is_free) {
            self.end -= 1;
        }
    }
}

impl<T, const N: usize> Deref for Slots<T, N> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        &self.all[..self.end]
    }
}

impl<T, const N: usize> DerefMut for Slots<T, N> {
    fn deref_mut(&mut self) -> &mut [T] {
        &mut self.all[..self.end]
    }
}

#[cfg(test)]
mod tests {
    use super::Slots;

    #[test]
    fn only_used_places_are_seen() {
        let free = |one: &u8| *one == 0;
        let mut slots = Slots::<u8, 3>::new([0; 3]);
        assert!(slots.is_empty());
        for value in 1..=3 {
            let place = slots.find_free(free).unwrap();
            assert_eq!(place, usize::from(value) - 1);
            slots[place] = value;
        }
        assert_eq!(slots.find_free(free), None);

        slots[1] = 0;
        slots.tidy(free);
        assert_eq!(slots[..], [1, 0, 3]);
        assert_eq!(slots.find_free(free), Some(1));

        slots[2] = 0;
        slots.tidy(free);
        assert_eq!(slots[..], [1]);
    }
}
