//! Which places of the swap file are in use. One place holds one page.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

/// The disk could not write the page, so it is lost.
const BAD: u8 = 1 << 7;
const MOST_USERS: u8 = BAD - 1;

/// One byte per place: how many page tables point to it, `0` = free. Copies made by `fork` share a
/// page until one of them needs it.
pub struct Places<'a> {
    users: &'a mut [u8],
    free: usize,
    /// Where the next search begins, so that pages written one after another lie together.
    next: usize,
}

impl<'a> Places<'a> {
    /// `users` has one byte for each place.
    pub fn new(users: &'a mut [u8]) -> Self {
        users.fill(0);
        Self {
            free: users.len(),
            users,
            next: 0,
        }
    }

    pub fn len(&self) -> usize {
        self.users.len()
    }

    pub fn is_empty(&self) -> bool {
        self.users.is_empty()
    }

    pub fn free(&self) -> usize {
        self.free
    }

    /// Takes free places in a row, at most `most`. Returns the first one and their count.
    pub fn take(&mut self, most: usize) -> Option<(usize, usize)> {
        if self.free == 0 || most == 0 {
            return None;
        }
        let len = self.users.len();
        let first = (self.next..len)
            .chain(0..self.next.min(len))
            .find(|place| self.users[*place] == 0)?;
        let row = self.users[first..].iter().take(most);
        let count = row.take_while(|users| **users == 0).count();
        self.users[first..first + count].fill(1);
        self.free -= count;
        self.next = first + count;
        Some((first, count))
    }

    /// One more page table points to `place`. Fails when it has too many.
    #[must_use]
    pub fn share(&mut self, place: usize) -> bool {
        match self.users.get_mut(place) {
            Some(users) if *users & !BAD != 0 && *users & !BAD < MOST_USERS => {
                *users += 1;
                true
            }
            _ => false,
        }
    }

    /// One page table less points to `place`.
    pub fn release(&mut self, place: usize) {
        if let Some(users) = self.users.get_mut(place)
            && *users & !BAD != 0
        {
            *users -= 1;
            if *users & !BAD == 0 {
                *users = 0;
                self.free += 1;
            }
        }
    }

    pub fn mark_bad(&mut self, place: usize) {
        if let Some(users) = self.users.get_mut(place)
            && *users != 0
        {
            *users |= BAD;
        }
    }

    pub fn is_bad(&self, place: usize) -> bool {
        self.users.get(place).is_none_or(|users| users & BAD != 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_of_places() {
        let mut memory = [9; 10];
        let mut places = Places::new(&mut memory);
        assert_eq!((places.len(), places.free()), (10, 10));
        assert_eq!(places.take(4), Some((0, 4)));
        assert_eq!(places.take(4), Some((4, 4)));
        places.release(1);
        places.release(2);
        // Goes on behind the last ones, then from the beginning.
        assert_eq!(places.take(4), Some((8, 2)));
        assert_eq!(places.take(4), Some((1, 2)));
        assert_eq!((places.take(4), places.free()), (None, 0));
        places.release(9);
        assert_eq!(places.take(1), Some((9, 1)));
        assert_eq!(places.take(0), None);
    }

    #[test]
    fn shared_places_stay_until_the_last_user() {
        let mut memory = [0; 2];
        let mut places = Places::new(&mut memory);
        assert!(!places.share(0), "nobody has it");
        assert_eq!(places.take(1), Some((0, 1)));
        assert!(places.share(0));
        places.release(0);
        assert_eq!(places.free(), 1);
        places.release(0);
        places.release(0);
        assert_eq!(places.free(), 2);
        assert!(!places.share(7));

        assert_eq!(places.take(1), Some((1, 1)));
        for _ in 1..MOST_USERS {
            assert!(places.share(1));
        }
        assert!(!places.share(1), "the count is full");
    }

    #[test]
    fn lost_pages() {
        let mut memory = [0; 2];
        let mut places = Places::new(&mut memory);
        places.mark_bad(0);
        assert!(!places.is_bad(0), "free places are not lost");
        assert_eq!(places.take(2), Some((0, 2)));
        places.mark_bad(0);
        assert!(places.is_bad(0) && !places.is_bad(1) && places.is_bad(2));
        assert!(places.share(0));
        places.release(0);
        assert!(places.is_bad(0));
        places.release(0);
        assert_eq!((places.is_bad(0), places.free()), (false, 1));
    }
}
