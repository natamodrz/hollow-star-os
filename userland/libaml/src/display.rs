//! Brightness of the built-in screen.

use crate::{Aml, Error, Machine, Problem, Value};

/// How much one press of a key changes, in percent, if the screen has so many levels.
const STEP: u8 = 5;
const BRIGHTEST: u8 = 100;
/// The code only writes a number somewhere. Code that takes longer waits for something else.
const ANSWER_MS: u64 = 1_000;
/// Laptops with two graphics adapters have a screen below each of them.
const MOST: usize = 4;

/// What a key asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Up,
    Down,
    /// Brighter, and dark again after the brightest level.
    Next,
    Least,
    /// The nearest level to so many percent.
    To(u8),
}

/// A screen, and the levels that it has: one bit for each percent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Screen {
    node: u16,
    levels: u128,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Displays {
    screens: [Option<Screen>; MOST],
    /// In percent.
    pub brightness: u8,
}

impl Screen {
    fn levels(&self) -> impl DoubleEndedIterator<Item = u8> {
        // With 0, some screens are off.
        (1..=BRIGHTEST).filter(|level| self.levels >> level & 1 != 0)
    }

    fn change(&self, now: u8, change: Change) -> Option<u8> {
        let more = || self.levels().find(|level| *level >= now + STEP);
        let (least, most) = (self.levels().next()?, self.levels().next_back()?);
        Some(match change {
            Change::Up => more().unwrap_or(most),
            Change::Next if now >= most => least,
            Change::Next => more().unwrap_or(most),
            Change::Down => self
                .levels()
                .rfind(|level| level.saturating_add(STEP) <= now)
                .unwrap_or(least),
            Change::Least => least,
            Change::To(percent) => self.levels().min_by_key(|l| l.abs_diff(percent))?,
        })
    }
}

impl Displays {
    /// Finds the screens whose brightness the BIOS can change. `None` if there is none.
    ///
    /// Often this is the job of a driver for the graphics adapter, and the code of the BIOS only
    /// leaves a message for it. Such screens do not count. It is important to know this before
    /// asking for the levels: that tells the BIOS that the system takes care of the keys, and
    /// until then many change the brightness on their own.
    pub fn find(aml: &mut Aml<impl Machine>) -> Option<Self> {
        let mut found = Self::default();
        let answer = core::mem::replace(&mut aml.limit, ANSWER_MS);
        let mut last = 0;
        for place in &mut found.screens {
            *place = loop {
                let Some(node) = aml.devices().find(|device| *device > last) else {
                    break None;
                };
                last = node;
                let screen = aml.screen(node);
                aml.forget();
                if let Some((screen, now)) = screen {
                    if found.brightness == 0 {
                        found.brightness = now;
                    }
                    break Some(screen);
                }
            };
        }
        aml.limit = answer;
        found.screens[0].map(|_| found)
    }

    /// What the code of the BIOS has told, if it is about the brightness.
    pub fn key(&self, aml: &Aml<impl Machine>, (node, what): (u16, u8)) -> Option<Change> {
        let mut screens = self.screens.iter().flatten();
        // Some tell it about another output, or about the graphics adapter itself.
        screens.find(|screen| {
            let adapter = aml.parent(screen.node);
            node == adapter || aml.parent(node) == adapter
        })?;
        match what {
            0x85 => Some(Change::Next),
            0x86 => Some(Change::Up),
            0x87 => Some(Change::Down),
            0x88 => Some(Change::Least),
            _ => None,
        }
    }

    /// Returns whether the brightness is another one now.
    pub fn change(&mut self, aml: &mut Aml<impl Machine>, change: Change) -> bool {
        let first = self.screens[0].and_then(|screen| screen.change(self.brightness, change));
        let Some(level) = first else {
            return false;
        };
        let answer = core::mem::replace(&mut aml.limit, ANSWER_MS);
        for screen in self.screens.iter().flatten() {
            if let Some(level) = screen.change(level, Change::To(level)) {
                let _ = aml.evaluate(screen.node, b"_BCM", &[level.into()]);
            }
        }
        aml.limit = answer;
        aml.forget();
        core::mem::replace(&mut self.brightness, level) != level
    }
}

impl<M: Machine> Aml<'_, M> {
    /// The screen `node` and its brightness, if it can be changed.
    fn screen(&mut self, node: u16) -> Option<(Screen, u8)> {
        self.child(node, b"_BCL")?;
        self.child(node, b"_BCM")?;
        for device in [self.parent(node), node] {
            let here = match self.evaluate(device, b"_STA", &[]) {
                Ok(state) => self.number(state).is_ok_and(|state| state & 1 != 0),
                Err(Error { problem, at }) => problem == Problem::Missing && at == 0,
            };
            if !here {
                return None;
            }
        }
        let now = |aml: &mut Self| {
            let level = aml.evaluate(node, b"_BQC", &[]).ok()?;
            aml.percent(level).filter(|level| *level > 0)
        };
        let mut known = now(self);
        if let Some(level) = known
            && !self.try_level(node, level)
        {
            return None;
        }
        let list = self.evaluate(node, b"_BCL", &[]).ok()?;
        // For the mains and for the battery. The levels follow.
        let usual = self.entry(list, 0).and_then(|level| self.percent(level));
        let mut levels = 0u128;
        for index in 2.. {
            let Some(entry) = self.entry(list, index) else {
                break;
            };
            if let Some(level) = self.percent(entry) {
                levels |= 1 << level;
            }
        }
        let screen = Screen { node, levels };
        // One level is no choice.
        if screen.levels().count() < 2 {
            return None;
        }
        if known.is_none() {
            // Some only know it after that.
            known = now(self).or(usual);
            let level = screen.change(known.unwrap_or(BRIGHTEST), Change::To(known?))?;
            if !self.try_level(node, level) {
                return None;
            }
        }
        let known = known.unwrap_or(BRIGHTEST);
        Some((screen, screen.change(known, Change::To(known))?))
    }

    fn percent(&mut self, value: Value) -> Option<u8> {
        let level = self.number(value).ok()?;
        (level <= BRIGHTEST.into()).then_some(level as u8)
    }

    /// Whether something happens when the brightness is set.
    fn try_level(&mut self, node: u16, level: u8) -> bool {
        let before = self.machine.reached();
        let done = self.evaluate(node, b"_BCM", &[level.into()]).is_ok();
        done && self.machine.reached() != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::battery::tests::Laptop;
    use crate::{Memory, Node, sample};

    const BRIGHTNESS: usize = 0x45;

    fn with_laptop(brightness: u8, test: impl FnOnce(&mut Aml<Laptop>)) {
        let table = sample::table(None);
        let memory = Memory {
            nodes: &mut [Node::default(); 100],
            bytes: &mut [0; 1000],
            values: &mut [Value::None; 400],
        };
        let mut laptop = Laptop([0; 256], 0, 0);
        laptop.0[BRIGHTNESS] = brightness;
        let mut aml = Aml::new(&table, memory, laptop).unwrap();
        aml.load(0).unwrap();
        assert_eq!(aml.skipped, 0);
        test(&mut aml);
    }

    #[test]
    fn changes_the_brightness() {
        with_laptop(70, |aml| {
            let mut displays = Displays::find(aml).unwrap();
            assert_eq!(displays.brightness, 70);
            for (change, level) in [
                (Change::Up, 80),
                (Change::Up, 90),
                (Change::Up, 100),
                (Change::Next, 10),
                (Change::Next, 20),
                (Change::Down, 10),
                (Change::To(64), 60),
                (Change::Least, 10),
                (Change::To(100), 100),
                (Change::To(0), 10),
            ] {
                assert!(displays.change(aml, change), "{change:?}");
                assert_eq!(displays.brightness, level, "{change:?}");
                assert_eq!(aml.machine.0[BRIGHTNESS], level, "{change:?}");
            }
            // It never goes dark.
            assert!(!displays.change(aml, Change::Down));
            assert_eq!(displays.brightness, 10);
            // The memory must not run out.
            for _ in 0..200 {
                displays.change(aml, Change::Next);
            }
            assert_eq!(displays.brightness, 10);
        });
    }

    #[test]
    fn levels_are_looked_for_in_the_list() {
        with_laptop(50, |aml| {
            let screen = aml.devices().find(|node| aml.name(*node) == "LCD_");
            for (level, now) in [(90, 90), (91, 90), (10, 10), (0, 0)] {
                aml.evaluate(screen.unwrap(), b"_BCM", &[level]).unwrap();
                assert_eq!(aml.machine.0[BRIGHTNESS], now);
            }
        });
    }

    #[test]
    fn hears_the_keys() {
        with_laptop(50, |aml| {
            let mut displays = Displays::find(aml).unwrap();
            for (event, level) in [(0x11, 60), (0x11, 70), (0x12, 60)] {
                aml.controller_event(event);
                let notice = aml.notice().expect("a notice");
                assert_eq!(aml.notice(), None);
                let change = displays.key(aml, notice).expect("a key");
                displays.change(aml, change);
                assert_eq!(displays.brightness, level);
            }
            // The same number means something else for other devices.
            let battery = aml.devices().find(|node| aml.name(*node) == "BAT1");
            assert_eq!(displays.key(aml, (battery.unwrap(), 0x86)), None);
            aml.controller_event(0x13);
            assert_eq!(aml.notice(), None);
        });
    }

    #[test]
    fn starts_without_knowing_the_brightness() {
        // The usual one for the mains.
        with_laptop(0, |aml| {
            assert_eq!(Displays::find(aml).unwrap().brightness, 80);
            assert_eq!(aml.machine.0[BRIGHTNESS], 80);
        });
    }

    /// As with graphics adapters that need a driver for this.
    #[test]
    fn leaves_screens_alone_that_do_not_react() {
        struct Deaf(Laptop);
        impl Machine for Deaf {
            fn read(&mut self, space: u8, address: u64) -> u8 {
                self.0.read(space, address)
            }
            fn write(&mut self, _: u8, _: u64, _: u8) {}
            fn sleep(&mut self, ms: u64) {
                self.0.sleep(ms);
            }
            fn uptime_ms(&mut self) -> u64 {
                self.0.uptime_ms()
            }
            fn reached(&self) -> u32 {
                0
            }
        }
        let table = sample::table(None);
        for brightness in [0, 70] {
            let memory = Memory {
                nodes: &mut [Node::default(); 100],
                bytes: &mut [0; 1000],
                values: &mut [Value::None; 400],
            };
            let mut laptop = Laptop([0; 256], 0, 0);
            laptop.0[BRIGHTNESS] = brightness;
            let mut aml = Aml::new(&table, memory, Deaf(laptop)).unwrap();
            aml.load(0).unwrap();
            assert_eq!(Displays::find(&mut aml), None);
        }
    }

    #[test]
    fn old_notices_are_forgotten() {
        with_laptop(50, |aml| {
            (0..20).for_each(|what| aml.note(1, what));
            let all: Vec<u8> = core::iter::from_fn(|| aml.notice())
                .map(|notice| notice.1)
                .collect();
            assert_eq!(all, [12, 13, 14, 15, 16, 17, 18, 19]);
        });
    }
}
