//! `eventfd` and `timerfd`: numbers that programs wait for.

use core::sync::atomic::{AtomicU32, Ordering};

use libdelta::delta_abi::{COUNTER_NOTIFY, COUNTER_SEMAPHORE, COUNTER_TIMER, IpcMessage};

const WAITING: usize = 8;

pub struct Counter {
    pub users: u32,
    pub kind: u32,
    /// `CLOCK_*` of a timer, which only the program needs.
    pub clock: u8,
    /// For a timer only the ends that nobody read before it was asked last.
    value: u64,
    /// Changes with every addition.
    changes: u32,
    /// The next end of a timer (`uptime_ms`), or 0, and the time between later ones, or 0.
    next: u64,
    every: u64,
    /// Of `COUNTER_NOTIFY`: tells it from other ones that had its number.
    pub serial: u32,
    pub waiting: [Option<IpcMessage>; WAITING],
}

impl Counter {
    pub const EMPTY: Self = Self {
        users: 0,
        kind: 0,
        clock: 0,
        value: 0,
        changes: 0,
        next: 0,
        every: 0,
        serial: 0,
        waiting: [None; WAITING],
    };

    /// The first value of a timer is its clock.
    pub fn new(kind: u32, value: u64) -> Self {
        static SERIAL: AtomicU32 = AtomicU32::new(1);
        let timer = kind == COUNTER_TIMER;
        let empty = timer || kind == COUNTER_NOTIFY;
        Self {
            users: 1,
            kind,
            clock: if timer { value as u8 } else { 0 },
            value: if empty { 0 } else { value },
            changes: 1,
            serial: SERIAL.fetch_add(1, Ordering::Relaxed),
            ..Self::EMPTY
        }
    }

    /// Counts the ends of a timer until `now`.
    pub fn look(&mut self, now: u64) {
        if self.next == 0 || now < self.next {
            return;
        }
        // Without a time between (0) there is one end.
        let ends = match (now - self.next).checked_div(self.every) {
            Some(more) => {
                self.next += (more + 1) * self.every;
                more + 1
            }
            None => {
                self.next = 0;
                1
            }
        };
        self.value = self.value.saturating_add(ends);
        self.changes = self.changes.wrapping_add(ends as u32);
    }

    /// When a timer ends next.
    pub fn next(&self) -> Option<u64> {
        (self.next > 0).then_some(self.next)
    }

    pub fn ready(&self) -> bool {
        self.value > 0
    }

    pub fn changes(&self) -> u32 {
        self.changes
    }

    /// Whether 1 can be added.
    pub fn has_room(&self) -> bool {
        self.is_open() && self.value < u64::MAX - 1
    }

    /// Whether programs may add to it.
    pub fn is_open(&self) -> bool {
        !matches!(self.kind, COUNTER_TIMER | COUNTER_NOTIFY)
    }

    /// The file server has events for the counter with this serial number.
    pub fn tell(&mut self, serial: u32) {
        if self.kind == COUNTER_NOTIFY && self.serial == serial {
            self.value = 1;
            self.changes = self.changes.wrapping_add(1);
        }
    }

    pub fn take(&mut self) -> Option<u64> {
        if self.value == 0 {
            return None;
        }
        let taken = match self.kind {
            COUNTER_SEMAPHORE => 1,
            _ => self.value,
        };
        self.value -= taken;
        Some(taken)
    }

    /// Puts back what somebody took who no longer waits.
    pub fn put_back(&mut self, taken: u64) {
        self.value += taken;
    }

    pub fn add(&mut self, more: u64) -> bool {
        // As on Linux, the largest number never comes.
        match self.value.checked_add(more).filter(|v| *v < u64::MAX) {
            Some(value) => {
                self.value = value;
                self.changes = self.changes.wrapping_add(1);
                true
            }
            None => false,
        }
    }

    /// Sets a timer, and returns the old times.
    pub fn set(&mut self, next: u64, every: u64) -> (u64, u64) {
        let old = self.times();
        (self.next, self.every, self.value) = (next, every, 0);
        old
    }

    pub fn times(&self) -> (u64, u64) {
        (self.next, self.every)
    }
}
