//! Memory of the programs that move much through pipes. They use the same one for every request, and it
//! stays mapped here in between, because mapping takes longer than copying a few KiB.

use libdelta::delta_abi::{PIPE_KEPT, errno};
use libdelta::{Result, Shm, uptime_ms};

const MOST: usize = 16;
/// How long it stays after the last request.
const IDLE_MS: u64 = 1000;

struct One {
    pid: u32,
    shm: Shm,
    used: u64,
}

pub struct Kept([Option<One>; MOST]);

/// The memory of one request.
pub enum Lent<'a> {
    Kept(&'a mut Shm),
    Own(Shm),
}

impl core::ops::Deref for Lent<'_> {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        match self {
            Self::Kept(shm) => shm,
            Self::Own(shm) => shm,
        }
    }
}

impl core::ops::DerefMut for Lent<'_> {
    fn deref_mut(&mut self) -> &mut [u8] {
        match self {
            Self::Kept(shm) => shm,
            Self::Own(shm) => shm,
        }
    }
}

/// The process that marked the memory as its own.
fn owner(memory: &[u8]) -> Option<u32> {
    let (rest, pid) = memory.split_last_chunk()?;
    rest.ends_with(&PIPE_KEPT).then(|| u32::from_le_bytes(*pid))
}

impl Kept {
    pub const EMPTY: Self = Self([const { None }; MOST]);

    pub fn is_empty(&self) -> bool {
        self.0.iter().all(Option::is_none)
    }

    /// The memory `id` that process `pid` named. One that another process keeps is not for it: that
    /// one may be in the middle of a request.
    pub fn open(&mut self, id: u64, pid: u64) -> Result<Lent<'_>> {
        let (id, pid) = (id as usize, pid as u32);
        let known = |one: &Option<One>| one.as_ref().is_some_and(|one| one.shm.id() == id);
        let place = match self.0.iter().position(known) {
            Some(place) => place,
            None => {
                let shm = Shm::open(id)?;
                let Some(owner) = owner(&shm) else {
                    return Ok(Lent::Own(shm));
                };
                // The free one, or that which was not used for the longest time.
                let age = |one: &Option<One>| one.as_ref().map_or(0, |one| one.used + 1);
                let place = (0..MOST).min_by_key(|place| age(&self.0[*place]));
                let place = place.unwrap_or(0);
                self.0[place] = Some(One {
                    pid: owner,
                    shm,
                    used: 0,
                });
                place
            }
        };
        match &mut self.0[place] {
            Some(one) if one.pid == pid => {
                one.used = uptime_ms();
                Ok(Lent::Kept(&mut one.shm))
            }
            _ => Err(errno::EPERM),
        }
    }

    /// Lets go of what nobody has used for a while.
    pub fn sweep(&mut self, now: u64) {
        for one in &mut self.0 {
            one.take_if(|one| one.used + IDLE_MS <= now);
        }
    }
}
