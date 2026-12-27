//! Which process has which ends, so that those of a program that was killed are closed too.

use libdelta::process_user;

use slots::Slots;

const MOST: usize = if crate::WIDE { 8192 } else { 512 };

#[derive(Clone, Copy)]
struct Use {
    pid: u32,
    id: u32,
    writing: bool,
    /// Below zero while a new program has closed an end that it was not given yet.
    count: i32,
}

const FREE: Use = Use {
    pid: 0,
    id: 0,
    writing: false,
    count: 0,
};

pub struct Uses {
    list: Slots<Use, MOST>,
}

impl Uses {
    pub const EMPTY: Self = Self {
        list: Slots::new([FREE; MOST]),
    };

    /// Changes how often a process has an end. If there is no room, the end stays open when the
    /// process is killed.
    pub fn change(&mut self, pid: u32, (id, writing): (u32, bool), by: i32) {
        let same = |u: &Use| u.count != 0 && u.pid == pid && u.id == id && u.writing == writing;
        let place = self.list.iter().position(same);
        let place = place.or_else(|| self.list.find_free(|u| u.count == 0));
        if let Some(place) = place {
            self.list[place] = Use {
                pid,
                id,
                writing,
                count: self.list[place].count + by,
            };
        }
    }

    /// Forgets everything about a number that means something new from now on.
    pub fn forget(&mut self, id: u32) {
        for one in self.list.iter_mut().filter(|u| u.id == id) {
            *one = FREE;
        }
    }

    /// An end of a process that is gone, and how often it had it.
    pub fn take_lost(&mut self) -> Option<((u32, bool), u32)> {
        // Several ends in a row mostly belong to the same process.
        let mut alive = 0;
        self.list.tidy(|one| one.count == 0);
        for place in 0..self.list.len() {
            let one = self.list[place];
            if one.count <= 0 || one.pid == alive {
                continue;
            }
            if process_user(one.pid as usize).is_ok() {
                alive = one.pid;
                continue;
            }
            self.list[place] = FREE;
            // What a program that it started has closed already.
            let mut count = one.count;
            for other in self.list.iter_mut() {
                if other.count < 0 && other.id == one.id && other.writing == one.writing {
                    let closed = count.min(-other.count);
                    other.count += closed;
                    count -= closed;
                }
            }
            if count > 0 {
                return Some(((one.id, one.writing), count as u32));
            }
        }
        None
    }
}
