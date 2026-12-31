//! Goes through a report descriptor.

use crate::Field;

const MAX_USAGES: usize = 32;
const MAX_STACK: usize = 8;
const MAX_REPORTS: usize = 32;

/// A field of a report, or several of the same kind behind each other.
pub struct Input {
    /// Report number, `0` if the reports have none.
    pub id: u8,
    pub at: u32,
    /// Bits of one value, and how many there are.
    pub size: u32,
    pub count: u32,
    pub flags: u32,
    /// Smallest and largest value.
    pub least: u32,
    pub most: u32,
    pub usages: Usages,
}

/// What values mean: their page and number.
#[derive(Default)]
pub struct Usages {
    list: [u32; MAX_USAGES],
    used: usize,
    first: Option<u32>,
    last: Option<u32>,
}

pub enum Part<'a> {
    Input(&'a Input),
    /// The start of a collection, with its usages.
    Open(&'a Usages),
    /// The end of a collection.
    Close,
}

impl Input {
    /// Filler.
    pub fn is_constant(&self) -> bool {
        self.flags & 1 << 0 != 0
    }

    /// Every value stands for one usage. Otherwise, the value is the number of the usage.
    pub fn is_variable(&self) -> bool {
        self.flags & 1 << 1 != 0
    }

    pub fn is_relative(&self) -> bool {
        self.flags & 1 << 2 != 0
    }

    pub fn field(&self, index: u32) -> Option<Field> {
        Some(Field {
            at: (index.checked_mul(self.size)?.checked_add(self.at)?)
                .try_into()
                .ok()?,
            size: self.size.try_into().ok()?,
        })
    }
}

impl Usages {
    pub fn contains(&self, usage: u32) -> bool {
        self.position(usage).is_some()
    }

    /// Usage of a value, by its place. The last one also counts for all that follow.
    pub fn get(&self, index: u32) -> u32 {
        match (self.used, self.first) {
            (0, Some(first))
                if self.last.is_none_or(|last| {
                    last.checked_sub(first).is_some_and(|most| index <= most)
                }) =>
            {
                first.saturating_add(index)
            }
            (0, _) => 0,
            (used, _) => self.list[(index as usize).min(used - 1)],
        }
    }

    pub fn position(&self, usage: u32) -> Option<u32> {
        match (self.used, self.first, self.last) {
            (0, Some(first), Some(last)) => (first..=last).contains(&usage).then(|| usage - first),
            (used, ..) => {
                let place = self.list[..used].iter().position(|other| *other == usage);
                place.map(|place| place as u32)
            }
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Global {
    page: u32,
    least: u32,
    most: u32,
    size: u32,
    count: u32,
    id: u8,
}

/// Calls `each` for all inputs and collections. Stops where the descriptor makes no sense.
pub fn read(descriptor: &[u8], mut each: impl FnMut(Part)) -> Option<()> {
    let mut global = Global::default();
    let mut stack = [Global::default(); MAX_STACK];
    let mut sp = 0usize;
    // Remember bit offset per Report ID so switching IDs (e.g. for Feature reports) never resets it.
    let mut offsets: [(u8, u32); MAX_REPORTS] = [(0, 0); MAX_REPORTS];
    let mut offset_count = 0usize;
    let mut input = Input {
        id: 0,
        at: 0,
        size: 0,
        count: 0,
        flags: 0,
        least: 0,
        most: 0,
        usages: Usages::default(),
    };
    let save_offset =
        |offsets: &mut [(u8, u32); MAX_REPORTS], count: &mut usize, id: u8, at: u32| {
            if let Some(entry) = offsets[..*count].iter_mut().find(|e| e.0 == id) {
                entry.1 = at;
            } else if *count < MAX_REPORTS {
                offsets[*count] = (id, at);
                *count += 1;
            }
        };
    let load_offset = |offsets: &[(u8, u32); MAX_REPORTS], count: usize, id: u8| -> u32 {
        offsets[..count]
            .iter()
            .find(|e| e.0 == id)
            .map_or(0, |e| e.1)
    };
    let mut rest = descriptor;
    while let [prefix, after @ ..] = rest {
        if *prefix == 0xFE {
            // Long item: its size, its tag, then the data.
            let length = usize::from(*after.first()?);
            rest = after.get(2 + length..)?;
            continue;
        }
        let length = [0, 1, 2, 4][usize::from(prefix & 3)];
        let data = after.get(..length)?;
        rest = &after[length..];
        let value = data
            .iter()
            .rev()
            .fold(0u32, |all, byte| all << 8 | u32::from(*byte));
        // With 4 bytes, a usage names its page itself.
        let usage = if length == 4 {
            value
        } else {
            global.page << 16 | value
        };
        match (prefix >> 2 & 3, prefix >> 4) {
            // Main items: Input (8), Output (9), Collection (10), Feature (11), End Collection (12).
            (0, 8) => {
                input.id = global.id;
                input.size = global.size;
                input.count = global.count;
                input.least = global.least;
                input.most = global.most;
                input.flags = value;
                each(Part::Input(&input));
                input.at = input.size.checked_mul(input.count)?.checked_add(input.at)?;
                save_offset(&mut offsets, &mut offset_count, input.id, input.at);
                input.usages = Usages::default();
            }
            (0, 10) => {
                each(Part::Open(&input.usages));
                input.usages = Usages::default();
            }
            (0, 12) => {
                each(Part::Close);
                input.usages = Usages::default();
            }
            (0, _) => {
                // Output / Feature items do not advance input bit offsets or open collections.
                input.usages = Usages::default();
            }
            // Global items.
            (1, 0) => global.page = value,
            (1, 1) => global.least = value,
            (1, 2) => global.most = value,
            (1, 7) => global.size = value,
            (1, 8) => {
                save_offset(&mut offsets, &mut offset_count, global.id, input.at);
                global.id = value as u8;
                input.id = global.id;
                input.at = load_offset(&offsets, offset_count, global.id);
            }
            (1, 9) => global.count = value,
            (1, 10) => {
                if sp < MAX_STACK {
                    stack[sp] = global;
                    sp += 1;
                }
            }
            (1, 11) => {
                if sp > 0 {
                    save_offset(&mut offsets, &mut offset_count, global.id, input.at);
                    sp -= 1;
                    global = stack[sp];
                    input.id = global.id;
                    input.at = load_offset(&offsets, offset_count, global.id);
                }
            }
            // Local items.
            (2, 0) if input.usages.used < MAX_USAGES => {
                input.usages.list[input.usages.used] = usage;
                input.usages.used += 1;
            }
            (2, 1) => input.usages.first = Some(usage),
            (2, 2) => input.usages.last = Some(usage),
            _ => {}
        }
    }
    Some(())
}
