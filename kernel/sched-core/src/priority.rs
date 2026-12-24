//! BeOS-inspired thread priorities, shared with Hollow Star OS+.

/// Scheduling priority `1..=120`; `100..=120` is the Real-Time tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Priority(u8);

impl Priority {
    /// Per-CPU idle threads.
    pub const IDLE: Self = Self(1);
    /// Background work.
    pub const LOW: Self = Self(5);
    /// Shell, applications, translated ARM64 programs.
    pub const NORMAL: Self = Self(10);
    /// Desktop compositor and display driver.
    pub const DISPLAY: Self = Self(15);
    /// Input and disk drivers.
    pub const URGENT: Self = Self(20);
    /// First Real-Time level.
    pub const REALTIME_MIN: Self = Self(100);
    /// Audio driver.
    pub const AUDIO: Self = Self(110);

    /// From 1 to 120.
    pub const fn get(self) -> u8 {
        self.0
    }

    pub const fn is_realtime(self) -> bool {
        self.0 >= Self::REALTIME_MIN.0
    }

    /// Timer ticks a thread runs before equal-priority threads get a turn. Real-Time threads
    /// have no limit (`None`): they run until they block, yield or a higher priority wakes.
    pub(crate) const fn quantum(self) -> Option<u8> {
        if self.is_realtime() {
            None
        } else if self.0 >= Self::DISPLAY.0 {
            Some(2)
        } else {
            Some(4)
        }
    }
}
