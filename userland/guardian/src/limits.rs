//! Slows down programs and people who try passwords, and programs that ask again and again.

use vfs_core::accounts::{Guard, MAX, NAME_MAX};

/// Wrong passwords until the window closes.
pub const TRIES: u32 = 3;

#[derive(Clone, Copy, Default)]
struct Place {
    name: [u8; NAME_MAX],
    /// Wrong passwords in a row, and windows that were closed in a row.
    wrong: Guard,
    closed: Guard,
}

/// For each account. Waiting for one does not hold up another.
#[derive(Default)]
pub struct Limits([Place; MAX]);

impl Limits {
    /// The place of the account. If all are taken, by accounts that are gone, the one with the
    /// shortest wait gives way.
    fn place(&mut self, name: &str, now: u64) -> &mut Place {
        let mut key = [0; NAME_MAX];
        let len = name.len().min(NAME_MAX);
        key[..len].copy_from_slice(&name.as_bytes()[..len]);
        let known = |p: &Place| p.name == key;
        let index = self.0.iter().position(known).unwrap_or_else(|| {
            let wait = |p: &Place| (p.name != [0; NAME_MAX], p.wrong.wait(now));
            let shortest = (0..MAX).min_by_key(|i| wait(&self.0[*i])).unwrap_or(0);
            self.0[shortest] = Place {
                name: key,
                ..Place::default()
            };
            shortest
        });
        &mut self.0[index]
    }

    /// Milliseconds until the next password of the account is looked at.
    pub fn wait_password(&mut self, name: &str, now: u64) -> u64 {
        self.place(name, now).wrong.wait(now)
    }

    /// Milliseconds until a window may ask the account again.
    pub fn wait_window(&mut self, name: &str, now: u64) -> u64 {
        let place = self.place(name, now);
        place.wrong.wait(now).max(place.closed.wait(now))
    }

    /// A password was checked.
    pub fn tried(&mut self, name: &str, now: u64, right: bool) {
        let place = self.place(name, now);
        place.wrong.tried(now, right);
        if right {
            place.closed.tried(now, true);
        }
    }

    /// The user closed the window instead of answering.
    pub fn closed(&mut self, name: &str, now: u64) {
        self.place(name, now).closed.tried(now, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrong_passwords_make_only_their_account_wait() {
        let mut limits = Limits::default();
        for _ in 0..TRIES {
            assert_eq!(limits.wait_password("bob", 1000), 0);
            limits.tried("bob", 1000, false);
        }
        assert_eq!(limits.wait_password("bob", 1000), 2000);
        assert_eq!(limits.wait_window("bob", 1500), 1500);
        assert_eq!(limits.wait_password("ann", 1000), 0);
        limits.tried("bob", 3000, false);
        assert_eq!(limits.wait_password("bob", 3000), 4000);
        // Never longer than a minute, and forgotten with the right one.
        (0..40).for_each(|_| limits.tried("bob", 9000, false));
        assert_eq!(limits.wait_password("bob", 9000), 60_000);
        limits.tried("bob", 70_000, true);
        assert_eq!(limits.wait_password("bob", 70_000), 0);
        limits.tried("bob", 70_000, false);
        assert_eq!(limits.wait_password("bob", 70_000), 0);
    }

    #[test]
    fn closing_windows_makes_programs_wait_but_not_passwords() {
        let mut limits = Limits::default();
        (0..3).for_each(|_| limits.closed("bob", 0));
        assert_eq!(limits.wait_window("bob", 0), 2000);
        assert_eq!(limits.wait_password("bob", 0), 0);
        limits.tried("bob", 2000, true);
        assert_eq!(limits.wait_window("bob", 2000), 0);
    }

    #[test]
    fn a_full_list_keeps_those_who_wait() {
        let mut limits = Limits::default();
        (0..5).for_each(|_| limits.tried("bob", 0, false));
        for i in 0..100 {
            limits.tried(&format!("a{i}"), 0, false);
        }
        assert_eq!(limits.wait_password("bob", 0), 8000);
    }
}
