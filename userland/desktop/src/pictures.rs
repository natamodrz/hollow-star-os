//! Icons of programs: those that are drawn in `icons.txt`, pictures from the programs themselves,
//! and letters for the rest. The desktop only takes finished pixels; `app-icons` reads the files.

use libdelta::delta_abi::{DesktopPacket, ICON_LEAST, ICON_SIZE, errno};
use libdelta::{Result, Shm};
use libdelta_ui::client::pixels;
use libdelta_ui::icons::{self, Icon};
use libdelta_ui::{Canvas, Rect, Text};

/// Room for all windows and the programs in Start.
const MANY: usize = 64;
const PIXELS: usize = ICON_SIZE * ICON_SIZE;
/// Behind the letters. Bright enough for the dark dock, and dark enough for white text.
const COLORS: [u32; 8] = [
    0x003D_8BFF,
    0x0014_A38B,
    0x00E0_662A,
    0x008B_5CF6,
    0x00D9_4682,
    0x002F_9E57,
    0x00C7_8A0E,
    0x0052_74A8,
];

/// How a program looks in the dock and in Start.
#[derive(Clone, Copy)]
pub enum Look {
    Drawn(&'static Icon),
    /// A place in [`Pictures`], and what was there then.
    Picture(usize, u32),
    Letter(char, u32),
}

impl Default for Look {
    fn default() -> Self {
        Self::Drawn(&icons::APP)
    }
}

impl PartialEq for Look {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Drawn(one), Self::Drawn(two)) => core::ptr::eq(*one, *two),
            (Self::Picture(..), Self::Picture(..)) | (Self::Letter(..), Self::Letter(..)) => {
                self.numbers() == other.numbers()
            }
            _ => false,
        }
    }
}

impl Eq for Look {}

impl Look {
    fn numbers(&self) -> (usize, u32) {
        match self {
            Self::Drawn(_) => (0, 0),
            Self::Picture(place, version) => (*place, *version),
            Self::Letter(letter, color) => (*letter as usize, *color),
        }
    }

    /// The first letter of a name, in a color that only depends on the name.
    pub fn letter(name: &str) -> Self {
        let letter = name.chars().find(|c| c.is_alphanumeric());
        let Some(letter) = letter.and_then(|c| c.to_uppercase().next()) else {
            return Self::default();
        };
        let mix = |sum: u32, byte: u8| (sum ^ u32::from(byte)).wrapping_mul(0x0100_0193);
        let sum = name.bytes().fold(0x811C_9DC5, mix);
        Self::Letter(letter, COLORS[(sum >> 8) as usize % COLORS.len()])
    }
}

/// Whose icon it is.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Owner {
    #[default]
    Nobody,
    /// The number of a window.
    Window(u32),
    /// What comes after `app:` or `linux:`, which may have two lines.
    Program(Text<64>),
}

#[derive(Clone, Copy, Default)]
struct Place {
    owner: Owner,
    side: i32,
    /// Later pictures have a higher number.
    version: u32,
}

pub struct Pictures {
    /// Only exists once there is a picture.
    memory: Option<Shm>,
    places: [Place; MANY],
    last: u32,
}

impl Pictures {
    pub fn new() -> Self {
        Self {
            memory: None,
            places: [Place::default(); MANY],
            last: 0,
        }
    }

    /// Takes the picture of a message.
    fn take(&mut self, owner: Owner, packet: &DesktopPacket) -> Result<()> {
        let side = packet.width as usize;
        if !(ICON_LEAST..=ICON_SIZE).contains(&side) {
            return Err(errno::EINVAL);
        }
        let mut source = Shm::open(packet.shm_id as usize)?;
        let source = pixels(&mut source).get(..side * side);
        let source = source.ok_or(errno::EINVAL)?;
        if self.memory.is_none() {
            self.memory = Some(Shm::new(MANY * PIXELS * 4)?);
        }
        let memory = self.memory.as_mut().ok_or(errno::ENOMEM)?;
        let mut places = self.places.iter();
        let place = places.position(|place| place.owner == owner);
        // Free ones first, but not those that somebody has just left: the dock still shows them.
        let oldest = || {
            let key = |i: &usize| {
                (
                    self.places[*i].owner != Owner::Nobody,
                    self.places[*i].version,
                )
            };
            (0..MANY).min_by_key(key)
        };
        let place = place.or_else(oldest).ok_or(errno::ENOMEM)?;
        let target = memory[place * PIXELS * 4..].as_chunks_mut::<4>().0;
        for (to, pixel) in target.iter_mut().zip(source) {
            let [alpha, red, green, blue] = pixel.to_be_bytes();
            *to = [red, green, blue, alpha];
        }
        self.last += 1;
        self.places[place] = Place {
            owner,
            side: side as i32,
            version: self.last,
        };
        Ok(())
    }

    pub fn take_window(&mut self, number: u32, packet: &DesktopPacket) -> Result<()> {
        self.take(Owner::Window(number), packet)
    }

    pub fn take_program(&mut self, packet: &DesktopPacket) -> Result<()> {
        self.take(Owner::Program(Text::from(packet.text_str())), packet)
    }

    pub fn forget_window(&mut self, number: u32) {
        self.forget(|owner| *owner == Owner::Window(number));
    }

    /// Another account has other programs.
    pub fn forget_programs(&mut self) {
        self.forget(|owner| matches!(owner, Owner::Program(_)));
    }

    fn forget(&mut self, is_gone: impl Fn(&Owner) -> bool) {
        for place in self.places.iter_mut().filter(|place| is_gone(&place.owner)) {
            place.owner = Owner::Nobody;
        }
    }

    fn find(&self, fits: impl Fn(&Owner) -> bool) -> Option<Look> {
        let place = self.places.iter().position(|place| fits(&place.owner))?;
        Some(Look::Picture(place, self.places[place].version))
    }

    pub fn window(&self, number: u32) -> Option<Look> {
        self.find(|owner| *owner == Owner::Window(number))
    }

    /// `kind` is `app:` or `linux:`. Programs do not always write their name the same way.
    pub fn program(&self, kind: &str, name: &str) -> Option<Look> {
        self.find(|owner| match owner {
            Owner::Program(text) => text.strip_prefix(kind).is_some_and(|names| {
                let mut names = names.lines();
                names.any(|known| known.eq_ignore_ascii_case(name))
            }),
            _ => false,
        })
    }

    pub fn draw(&self, canvas: &mut Canvas, look: Look, area: Rect) {
        match look {
            Look::Drawn(icon) => canvas.scaled_icon(icon, area),
            Look::Letter(letter, color) => canvas.letter_icon(area, letter, color),
            Look::Picture(place, version) => {
                let known = self.places[place];
                let memory = self.memory.as_ref().filter(|_| known.version == version);
                let Some(memory) = memory else {
                    return canvas.scaled_icon(&icons::APP, area);
                };
                let source = memory[place * PIXELS * 4..].as_chunks::<4>().0;
                canvas.scaled_pixels(area, known.side, source);
            }
        }
    }
}
