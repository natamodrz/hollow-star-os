//! Two pictures for Intel HD Graphics (Sandy Bridge, Ivy Bridge, Haswell): one is shown while the
//! next one is drawn. The adapter changes to the new one between two refreshes of the screen, so
//! that a picture is never torn.

use crate::Area;

/// Bytes between the registers of two planes.
const PLANE: u32 = 0x1000;
pub const PLANES: u32 = 3;
// Registers of the first plane, from the page at 0x70000.
/// Place of the picture that comes next. The adapter reads it at the next refresh.
const SURFACE: u32 = 0x19C;
/// Place of the picture that is shown now.
const SHOWN: u32 = 0x1AC;
const PLACE: u32 = !0xFFF;

/// Areas that are remembered separately.
const AREAS: usize = 4;

pub trait Registers {
    fn read(&self, register: u32) -> u32;
    fn write(&mut self, register: u32, value: u32);
}

/// A few areas. More of them are put together.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Areas([Option<Area>; AREAS]);

impl Areas {
    fn add(&mut self, area: Area) {
        let touches = |known: &&mut Option<Area>| known.is_some_and(|known| known.touches(&area));
        if let Some(known) = self.0.iter_mut().find(touches) {
            *known = known.map(|known| known.union(&area));
        } else if let Some(free) = self.0.iter_mut().find(|known| known.is_none()) {
            *free = Some(area);
        } else {
            self.0[0] = self.0[0].map(|known| known.union(&area));
        }
    }
}

impl Iterator for Areas {
    type Item = Area;

    fn next(&mut self) -> Option<Area> {
        self.0.iter_mut().find_map(Option::take)
    }
}

pub struct Flipper<R> {
    registers: R,
    /// A bit for each plane that shows the picture.
    planes: u32,
    /// Where the adapter sees both pictures.
    places: [u32; 2],
    /// Number of the picture that is shown, or will be at the next refresh.
    shown: usize,
    /// What the hidden picture does not have yet.
    missing: Areas,
    /// What was drawn to the hidden picture.
    drawn: Areas,
}

impl<R: Registers> Flipper<R> {
    /// The first place is on the screen now. Both pictures must be the same, except for `missing`.
    pub fn new(registers: R, planes: u32, places: [u32; 2], missing: Area) -> Self {
        let mut flipper = Self {
            registers,
            planes,
            places,
            shown: 0,
            missing: Areas::default(),
            drawn: Areas::default(),
        };
        flipper.missing.add(missing);
        flipper
    }

    fn planes(&self) -> impl Iterator<Item = u32> + use<R> {
        let planes = self.planes;
        (0..PLANES)
            .filter(move |plane| planes >> plane & 1 != 0)
            .map(|plane| plane * PLANE)
    }

    /// Whether the screen shows the newest picture, so that nobody reads the hidden one.
    pub fn is_ready(&self) -> bool {
        let place = self.places[self.shown];
        self.planes()
            .all(|plane| self.registers.read(plane + SHOWN) & PLACE == place)
    }

    /// Number of the picture to draw to. Only when [`Self::is_ready`].
    pub fn hidden(&self) -> usize {
        1 - self.shown
    }

    /// Tells that `area` is going to be drawn to the hidden picture. Returns other areas that must
    /// be drawn, too.
    pub fn draw(&mut self, area: Area) -> Areas {
        self.drawn.add(area);
        let mut others = core::mem::take(&mut self.missing);
        for other in &mut others.0 {
            *other = other.filter(|other| other.union(&area) != area);
        }
        others
    }

    /// Shows the hidden picture from the next refresh on, if something was drawn to it.
    pub fn flip(&mut self) {
        if self.drawn.0.iter().all(Option::is_none) {
            return;
        }
        self.shown = self.hidden();
        self.missing = core::mem::take(&mut self.drawn);
        self.show(self.places[self.shown]);
    }

    /// Shows the first picture again.
    pub fn stop(&mut self) {
        self.shown = 0;
        self.show(self.places[0]);
    }

    fn show(&mut self, place: u32) {
        for plane in self.planes() {
            self.registers.write(plane + SURFACE, place);
            // Waits until the adapter has it.
            self.registers.read(plane + SURFACE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    const PLACES: [u32; 2] = [0, 0x80_0000];

    /// Both places of the first and third plane.
    #[derive(Clone, Default)]
    struct Adapter(Rc<RefCell<[[u32; 2]; 3]>>);

    impl Adapter {
        fn refresh(&self) {
            for plane in self.0.borrow_mut().iter_mut() {
                plane[1] = plane[0];
            }
        }
    }

    impl Registers for Adapter {
        fn read(&self, register: u32) -> u32 {
            let plane = self.0.borrow()[(register / PLANE) as usize];
            match register % PLANE {
                SURFACE => plane[0],
                SHOWN => plane[1],
                other => panic!("register {other:#x}"),
            }
        }

        fn write(&mut self, register: u32, value: u32) {
            assert_eq!(register % PLANE, SURFACE);
            self.0.borrow_mut()[(register / PLANE) as usize][0] = value;
        }
    }

    const SIZE: usize = 24;

    fn copy(from: &[u32], to: &mut [u32], area: Area) {
        for y in area.y..area.y + area.h {
            for x in area.x..area.x + area.w {
                let place = y as usize * SIZE + x as usize;
                to[place] = from[place];
            }
        }
    }

    #[test]
    fn always_shows_the_whole_picture() {
        let adapter = Adapter::default();
        let size = SIZE as u32;
        let (x, y) = (0, 0);
        let all = Area {
            x,
            y,
            w: size,
            h: size,
        };
        let mut flipper = Flipper::new(adapter.clone(), 0b101, PLACES, all);
        let mut frame = vec![0; SIZE * SIZE];
        let mut pictures = [frame.clone(), vec![7; SIZE * SIZE]];
        let mut seed = 1u32;
        let mut random = |below: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (seed >> 16) % below
        };
        for picture in 1..3000 {
            let areas = (0..1 + random(7)).map(|_| {
                let (x, y) = (random(size), random(size));
                let (w, h) = (1 + random(size - x), 1 + random(size - y));
                Area { x, y, w, h }
            });
            let areas: Vec<_> = areas.collect();
            for area in &areas {
                copy(&vec![picture; SIZE * SIZE], &mut frame, *area);
            }
            assert!(flipper.is_ready());
            let hidden = flipper.hidden();
            for area in areas {
                for area in flipper.draw(area).chain([area]) {
                    copy(&frame, &mut pictures[hidden], area);
                }
            }
            flipper.flip();
            // Nobody may draw before the next refresh.
            assert!(!flipper.is_ready());
            adapter.refresh();
            let shown = adapter.0.borrow().map(|plane| plane[1]);
            assert_eq!(shown, [PLACES[hidden], 0, PLACES[hidden]]);
            assert_eq!(pictures[hidden], frame);
        }
        flipper.stop();
        adapter.refresh();
        assert_eq!(adapter.0.borrow()[0][1], PLACES[0]);
    }

    #[test]
    fn draws_small_changes_only() {
        let area = |x, y, w, h| Area { x, y, w, h };
        let mut flipper = Flipper::new(Adapter::default(), 1, PLACES, area(0, 0, 100, 100));
        assert_eq!(flipper.draw(area(0, 0, 100, 100)).count(), 0);
        flipper.flip();
        // The other picture needs the whole screen.
        assert_eq!(flipper.draw(area(5, 5, 2, 2)).count(), 1);
        flipper.flip();
        let others: Vec<_> = flipper.draw(area(50, 50, 2, 2)).collect();
        assert_eq!(others, [area(5, 5, 2, 2)]);
        flipper.flip();
        // Nothing was drawn, so the hidden picture is older.
        let hidden = flipper.hidden();
        flipper.flip();
        assert_eq!(flipper.hidden(), hidden);
    }
}
