//! Multimedia keys. Most keyboards report them apart from the others: as bits, or as the numbers of
//! the keys that are held.

use crate::descriptor::{self, Part};
use crate::{Field, after_number};

/// Keys and their usages on the page for consumer devices. Some keyboards have one key to play and
/// one to pause. Tablets also report AC Home (`0x0223`) or Menu (`0x0040`) for the bezel Home key.
const KEYS: [(u16, Key); 13] = [
    (0xE2, Key::Mute),
    (0xEA, Key::Quieter),
    (0xE9, Key::Louder),
    (0xCD, Key::Play),
    (0xB0, Key::Play),
    (0xB1, Key::Play),
    (0xB7, Key::Stop),
    (0xB5, Key::Next),
    (0xB6, Key::Previous),
    (0x70, Key::Darker),
    (0x6F, Key::Brighter),
    (0x0223, Key::Home),
    (0x0040, Key::Home),
];
const PAGE: u32 = 0x0C << 16;
/// Enough for three keys at once by number.
const MOST: usize = 3 * KEYS.len();

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Key {
    Mute,
    Quieter,
    Louder,
    /// Starts and pauses.
    Play,
    Stop,
    Next,
    Previous,
    Darker,
    Brighter,
    /// Tablet bezel Home / Windows button (opens Start menu).
    Home,
}

impl Key {
    pub const ALL: [Self; 10] = [
        Self::Mute,
        Self::Quieter,
        Self::Louder,
        Self::Play,
        Self::Stop,
        Self::Next,
        Self::Previous,
        Self::Darker,
        Self::Brighter,
        Self::Home,
    ];

    /// Goes on while it is held.
    pub fn repeats(self) -> bool {
        matches!(
            self,
            Self::Quieter | Self::Louder | Self::Darker | Self::Brighter
        )
    }
}

/// Several keys, one bit for each.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Keys(u16);

impl Keys {
    fn add(&mut self, key: Key) {
        self.0 |= 1 << key as u8;
    }

    pub fn contains(self, key: Key) -> bool {
        self.0 & 1 << key as u8 != 0
    }
}

/// The key is held if the field has this value.
#[derive(Clone, Copy, Debug)]
struct Place {
    id: u8,
    field: Field,
    value: u32,
    key: Key,
}

/// Where the keys are in the reports.
#[derive(Clone, Copy, Debug)]
pub struct Layout {
    places: [Option<Place>; MOST],
    used: usize,
}

/// Reads a report descriptor. `None` if it has no such keys.
pub fn layout(descriptor: &[u8]) -> Option<Layout> {
    let mut layout = Layout {
        places: [None; MOST],
        used: 0,
    };
    // What comes before an error is usable.
    let _ = descriptor::read(descriptor, |part| {
        let Part::Input(input) = part else { return };
        if input.is_constant() || input.size == 0 {
            return;
        }
        let mut add = |index, value, key| {
            if let (Some(field), Some(free)) =
                (input.field(index), layout.places.get_mut(layout.used))
            {
                let id = input.id;
                *free = Some(Place {
                    id,
                    field,
                    value,
                    key,
                });
                layout.used += 1;
            }
        };
        for (usage, key) in KEYS {
            let Some(place) = input.usages.position(PAGE | u32::from(usage)) else {
                continue;
            };
            if !input.is_variable() {
                let value = input.least.wrapping_add(place);
                (0..input.count.min(8)).for_each(|index| add(index, value, key));
            } else if place < input.count && input.size == 1 && !input.is_relative() {
                add(place, 1, key);
            }
        }
    });
    (layout.used > 0).then_some(layout)
}

impl Layout {
    /// The keys that are held after a report, if `held` were before it.
    pub fn read(&self, report: &[u8], held: Keys) -> Keys {
        let mut now = held;
        let places = || self.places.iter().flatten();
        for place in places().filter(|place| after_number(report, place.id).is_some()) {
            now.0 &= !(1 << place.key as u8);
        }
        for place in places() {
            let bits = after_number(report, place.id);
            if bits.is_some_and(|bits| place.field.read(bits) == place.value) {
                now.add(place.key);
            }
        }
        now
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(layout: &Layout, report: &[u8]) -> Vec<Key> {
        let keys = layout.read(report, Keys::default());
        Key::ALL
            .into_iter()
            .filter(|key| keys.contains(*key))
            .collect()
    }

    /// The usual second interface of keyboards: the number of one key, in 16 bits.
    #[test]
    fn reads_numbers_of_keys() {
        let descriptor = [
            0x05, 0x0C, 0x09, 0x01, 0xA1, 0x01, 0x85, 0x02, 0x15, 0x00, 0x26, 0x3C, 0x02, 0x19,
            0x00, 0x2A, 0x3C, 0x02, 0x75, 0x10, 0x95, 0x01, 0x81, 0x00, 0xC0,
        ];
        let layout = layout(&descriptor).unwrap();
        assert_eq!(held(&layout, &[2, 0xE9, 0]), [Key::Louder]);
        assert_eq!(held(&layout, &[2, 0xCD, 0]), [Key::Play]);
        assert_eq!(held(&layout, &[2, 0x70, 0]), [Key::Darker]);
        assert_eq!(held(&layout, &[2, 0, 0]), []);
        // 0x1E9 is another key, and report 3 belongs to something else.
        assert_eq!(held(&layout, &[2, 0xE9, 1]), []);
        assert_eq!(held(&layout, &[3, 0xE9, 0]), []);
    }

    /// One bit for each key, without a report number.
    #[test]
    fn reads_bits() {
        let descriptor = [
            0x05, 0x0C, 0x09, 0x01, 0xA1, 0x01, 0x15, 0x00, 0x25, 0x01, 0x09, 0xE9, 0x09, 0xEA,
            0x09, 0xE2, 0x09, 0xB5, 0x09, 0xB6, 0x09, 0xB7, 0x09, 0xCD, 0x75, 0x01, 0x95, 0x07,
            0x81, 0x02, 0x95, 0x01, 0x81, 0x01, 0xC0,
        ];
        let layout = layout(&descriptor).unwrap();
        assert_eq!(held(&layout, &[0b0000_0101]), [Key::Mute, Key::Louder]);
        assert_eq!(held(&layout, &[0b0100_0000]), [Key::Play]);
        assert_eq!(
            held(&layout, &[0b0011_1000]),
            [Key::Stop, Key::Next, Key::Previous]
        );
        assert_eq!(held(&layout, &[0b1000_0000]), []);
    }

    /// Numbers count from a list, and the least value is for the first key.
    #[test]
    fn reads_places_in_a_list() {
        let descriptor = [
            0x05, 0x0C, 0x09, 0x01, 0xA1, 0x01, 0x09, 0xB5, 0x0A, 0xEA, 0x00, 0x0A, 0xE9, 0x00,
            0x15, 0x01, 0x25, 0x03, 0x75, 0x02, 0x95, 0x02, 0x81, 0x00, 0x75, 0x04, 0x95, 0x01,
            0x81, 0x03, 0xC0,
        ];
        let layout = layout(&descriptor).unwrap();
        assert_eq!(held(&layout, &[0b0001]), [Key::Next]);
        assert_eq!(held(&layout, &[0b1011]), [Key::Quieter, Key::Louder]);
        assert_eq!(held(&layout, &[0]), []);
    }

    #[test]
    fn other_reports_leave_keys_alone() {
        // Bits in report 1 (louder) and report 2 (mute).
        let descriptor = [
            0x05, 0x0C, 0x09, 0x01, 0xA1, 0x01, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x01,
            0x85, 0x01, 0x09, 0xE9, 0x81, 0x02, 0x85, 0x02, 0x09, 0xE2, 0x81, 0x02, 0xC0,
        ];
        let layout = layout(&descriptor).unwrap();
        let louder = layout.read(&[1, 1], Keys::default());
        let both = layout.read(&[2, 1], louder);
        assert!(both.contains(Key::Louder) && both.contains(Key::Mute));
        assert_eq!(layout.read(&[2, 0], both), louder);
        assert_eq!(layout.read(&[1, 0], louder), Keys::default());
    }

    #[test]
    fn mice_and_nonsense_have_no_keys() {
        assert!(layout(&crate::pointer::tests::WIRELESS).is_none());
        assert!(layout(&[]).is_none());
        assert!(layout(&[0x26, 1]).is_none());
        assert!(layout(&[0xFF; 64]).is_none());
        // Sizes that do not fit.
        let huge = [
            0x05, 0x0C, 0x09, 0xE9, 0x77, 0xFF, 0xFF, 0xFF, 0xFF, 0x97, 0xFF, 0xFF, 0xFF, 0xFF,
            0x81, 0x00, 0x81, 0x00,
        ];
        assert!(layout(&huge).is_none());
    }
}
