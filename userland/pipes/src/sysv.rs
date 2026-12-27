//! Semaphores and message queues of System V (`semget`, `msgget`) for programs in C. They stay until
//! somebody removes them, also without programs, and belong to an account.

use core::ops::Range;

use libdelta::delta_abi::{
    IPC_MAX_DATA, IpcMessage, MSG_SYSV_CANCEL, MSG_SYSV_CONTROL, MSG_SYSV_GET, MSG_SYSV_OPERATE,
    MSG_SYSV_SEND, PipeBlock, SYSV_DATA, SYSV_ENTRY, SYSV_OPERATIONS, SYSV_QUEUE, SYSV_SEMAPHORES,
    SYSV_VALUES, errno,
};
use libdelta::{Shm, port_reply, process_user, uptime_ms, vm_allocate};

use crate::{long, status, who};

const SETS: usize = 32;
/// Semaphores in one set.
const VALUES: usize = 64;
const QUEUES: usize = 16;
const UNDOS: usize = 128;
const WAITING: usize = 64;
/// Bytes of the messages in a queue, and of the longest one.
const ROOM: u32 = 16 * 1024;
const LONGEST: usize = 8 * 1024;
/// With what stands in front of each message.
const STORE: usize = 2 * ROOM as usize;
/// Type and length.
const HEAD: usize = 12;
/// How often to look for programs that ended while others wait for their semaphores.
const UNDO_MS: u64 = 100;

const LARGEST: i32 = 32767;
const E2BIG: isize = -7;
const EEXIST: isize = -17;
const EFBIG: isize = -27;
const ENOSPC: isize = -28;
const ERANGE: isize = -34;
const ENOMSG: isize = -42;
const EIDRM: isize = -43;

const CREATE: u32 = 0o1000;
const EXCLUSIVE: u32 = 0o2000;
const NOWAIT: u32 = 0o4000;
/// `SEM_UNDO` and `MSG_NOERROR`.
const UNDO: u32 = 0o10000;
const CUT: u32 = 0o10000;
const EXCEPT: u32 = 0o20000;

const REMOVE: u8 = 0;
const SET: u8 = 1;
const STAT: u8 = 2;
const GET_PID: u8 = 11;
const GET_VALUE: u8 = 12;
const GET_ALL: u8 = 13;
const GET_LESS: u8 = 14;
const GET_ZERO: u8 = 15;
const SET_VALUE: u8 = 16;
const SET_ALL: u8 = 17;

type Result<T> = core::result::Result<T, isize>;

/// What sets and queues have in common.
#[derive(Clone, Copy)]
struct About {
    used: bool,
    /// Grows whenever the place is used again, and is a part of the number that programs have.
    turn: u32,
    key: u32,
    user: u32,
    mode: u32,
    changed: u32,
}

impl About {
    const EMPTY: Self = Self {
        used: false,
        turn: 0,
        key: 0,
        user: 0,
        mode: 0,
        changed: 0,
    };

    fn number(&self, place: usize) -> u32 {
        (self.turn & 0x7F_FFFF) << 8 | place as u32
    }
}

#[derive(Clone, Copy)]
struct Semaphore {
    value: u16,
    /// Who changed it last.
    pid: u32,
}

struct Semaphores {
    about: About,
    count: usize,
    values: [Semaphore; VALUES],
    operated: u32,
}

struct Queue {
    about: About,
    /// Messages one after the other: type, length and bytes. Made when it is needed first.
    store: Option<&'static mut [u8]>,
    used: usize,
    messages: u32,
    bytes: u32,
    most: u32,
    times: [u32; 2],
    pids: [u32; 2],
}

/// What to add to a semaphore when a process ends.
#[derive(Clone, Copy)]
struct Undo {
    pid: u32,
    set: usize,
    semaphore: usize,
    add: i32,
}

#[derive(Clone, Copy)]
struct Waiting {
    request: IpcMessage,
    /// `u64::MAX`: without an end.
    until: u64,
}

pub struct SystemV {
    sets: [Semaphores; SETS],
    queues: [Queue; QUEUES],
    undos: [Option<Undo>; UNDOS],
    /// The oldest first.
    waiting: [Option<Waiting>; WAITING],
}

fn word(data: &[u8; IPC_MAX_DATA], at: usize) -> u32 {
    long(data, at) as u32
}

fn half(data: &[u8; IPC_MAX_DATA], at: usize) -> u16 {
    u16::from_le_bytes([data[at], data[at + 1]])
}

/// One change of `semop`.
struct Step {
    semaphore: usize,
    add: i32,
    flags: u32,
}

fn steps(request: &IpcMessage) -> impl Iterator<Item = Step> {
    let data = request.data;
    let count = usize::from(data[16]).min(SYSV_OPERATIONS);
    (0..count).map(move |number| {
        let at = 17 + number * SYSV_ENTRY;
        Step {
            semaphore: half(&data, at).into(),
            add: i32::from(half(&data, at + 2) as i16),
            flags: half(&data, at + 4).into(),
        }
    })
}

/// Where a request with a message has its bytes.
struct Message {
    block: PipeBlock,
    kind: i64,
    now: u32,
}

impl Message {
    fn of(request: &IpcMessage) -> Self {
        Self {
            block: PipeBlock::read(&request.data),
            kind: long(&request.data, 20) as i64,
            now: word(&request.data, 32),
        }
    }
}

/// Finds the place of a number that a program gave us.
fn find<'a>(mut all: impl Iterator<Item = &'a About>, number: u32) -> Result<usize> {
    let place = (number & 0xFF) as usize;
    let about = all.nth(place).filter(|about| about.used);
    match about {
        Some(about) if about.number(place) == number => Ok(place),
        _ => Err(errno::EINVAL),
    }
}

/// Finds a key, or the place for a new one.
fn place_for<'a>(
    all: impl Iterator<Item = &'a About> + Clone,
    key: u32,
    user: u32,
    flags: u32,
) -> Result<(usize, bool)> {
    let same = |about: &About| about.used && key != 0 && about.key == key && about.user == user;
    if let Some(place) = all.clone().position(same) {
        return match flags & (CREATE | EXCLUSIVE) == CREATE | EXCLUSIVE {
            true => Err(EEXIST),
            false => Ok((place, true)),
        };
    }
    if key != 0 && flags & CREATE == 0 {
        return Err(errno::ENOENT);
    }
    let place = all.clone().position(|about| !about.used);
    place.map(|place| (place, false)).ok_or(ENOSPC)
}

impl SystemV {
    pub const EMPTY: Self = Self {
        sets: [const {
            Semaphores {
                about: About::EMPTY,
                count: 0,
                values: [Semaphore { value: 0, pid: 0 }; VALUES],
                operated: 0,
            }
        }; SETS],
        queues: [const {
            Queue {
                about: About::EMPTY,
                store: None,
                used: 0,
                messages: 0,
                bytes: 0,
                most: 0,
                times: [0; 2],
                pids: [0; 2],
            }
        }; QUEUES],
        undos: [None; UNDOS],
        waiting: [None; WAITING],
    };

    /// An answer for now, or `None` if it was sent already or must wait.
    pub fn handle(&mut self, request: &IpcMessage) -> Option<IpcMessage> {
        let done = |code| Some(status(request, code));
        match request.tag {
            MSG_SYSV_GET => done(self.get(request).unwrap_or_else(|code| code)),
            MSG_SYSV_CONTROL => {
                let reply = self.control(request);
                self.serve();
                Some(reply.unwrap_or_else(|code| status(request, code)))
            }
            MSG_SYSV_CANCEL => {
                let token = |r: &IpcMessage| word(&r.data, token_at(r.tag));
                let same = |w: &Waiting| {
                    w.request.sender_pid == request.sender_pid
                        && token(&w.request) == word(&request.data, 0)
                };
                self.forget(same);
                done(0)
            }
            _ => {
                if self.answer(request, false) {
                    self.serve();
                    return None;
                }
                // Perhaps for a program that is gone.
                if request.tag == MSG_SYSV_OPERATE && self.undo_lost() {
                    self.serve();
                    if self.answer(request, false) {
                        self.serve();
                        return None;
                    }
                }
                let until = match request.tag {
                    MSG_SYSV_OPERATE => long(&request.data, 0),
                    _ => u64::MAX,
                };
                if self.waiting.iter().all(Option::is_some) {
                    self.check(true);
                }
                match self.waiting.iter_mut().find(|w| w.is_none()) {
                    Some(free) => {
                        *free = Some(Waiting {
                            request: *request,
                            until,
                        });
                        None
                    }
                    None => done(errno::ENOMEM),
                }
            }
        }
    }

    /// Answers a request if that is possible now. Only then something changes, as the program may no
    /// longer wait.
    fn answer(&mut self, request: &IpcMessage, waited: bool) -> bool {
        let mut place = 0..0;
        let reply = match request.tag {
            MSG_SYSV_OPERATE => self.can_operate(request),
            MSG_SYSV_SEND => self.can_send(request),
            _ => self.can_receive(request, &mut place),
        };
        let (reply, good) = match reply {
            Ok(None) => return false,
            Ok(Some(reply)) => (reply, true),
            // It was there when the program began to wait.
            Err(errno::EINVAL) if waited => (status(request, EIDRM), false),
            Err(code) => (status(request, code), false),
        };
        if port_reply(request, &reply).is_ok() && good {
            match request.tag {
                MSG_SYSV_OPERATE => self.operate(request),
                MSG_SYSV_SEND => self.send(request),
                _ => self.receive(request, place),
            }
        }
        true
    }

    /// Answers those that waited, as far as possible.
    fn serve(&mut self) {
        let mut place = 0;
        while let Some(waiting) = self.waiting.get(place).copied().flatten() {
            if self.answer(&waiting.request, true) {
                self.drop_waiting(place);
                // One before may go on now.
                place = 0;
            } else {
                place += 1;
            }
        }
    }

    fn drop_waiting(&mut self, place: usize) {
        self.waiting[place] = None;
        self.waiting[place..].rotate_left(1);
    }

    fn forget(&mut self, which: impl Fn(&Waiting) -> bool) {
        let mut place = 0;
        while let Some(waiting) = self.waiting.get(place).and_then(Option::as_ref) {
            match which(waiting) {
                true => self.drop_waiting(place),
                false => place += 1,
            }
        }
    }

    /// When there is something to do without a request.
    pub fn next_time(&self) -> Option<u64> {
        let waiting = self.waiting.iter().flatten();
        let undo = self.waiting[0].is_some() && self.undos.iter().any(Option::is_some);
        let ends = waiting.map(|w| w.until).filter(|until| *until != u64::MAX);
        ends.chain(undo.then(|| uptime_ms() + UNDO_MS)).min()
    }

    /// Ends what waited long enough, and does what ended programs have left. `lost`: also looks for
    /// waiting programs that were killed.
    pub fn check(&mut self, lost: bool) {
        if self.waiting[0].is_none() {
            return;
        }
        let now = uptime_ms();
        self.forget(|waiting| {
            let over = now >= waiting.until;
            if over {
                let _ = port_reply(&waiting.request, &status(&waiting.request, errno::EAGAIN));
            }
            over || (lost && process_user(waiting.request.sender_pid as usize).is_err())
        });
        if self.undo_lost() {
            self.serve();
        }
    }

    fn get(&mut self, request: &IpcMessage) -> Result<isize> {
        let (_, user) = who(request);
        let data = &request.data;
        let [kind, key, count, flags, now] = [0, 4, 8, 12, 16].map(|at| word(data, at));
        let new = |about: &About| About {
            used: true,
            turn: about.turn + 1,
            key,
            user,
            mode: flags & 0o777,
            changed: now,
        };
        if kind == SYSV_QUEUE {
            let all = self.queues.iter().map(|queue| &queue.about);
            let (place, known) = place_for(all, key, user, flags)?;
            let queue = &mut self.queues[place];
            if !known {
                if queue.store.is_none() {
                    let start = vm_allocate(STORE.div_ceil(4096))?;
                    // SAFETY: fresh memory of this size, used nowhere else and never freed.
                    queue.store = Some(unsafe { core::slice::from_raw_parts_mut(start, STORE) });
                }
                queue.about = new(&queue.about);
                (queue.used, queue.messages, queue.bytes) = (0, 0, 0);
                (queue.most, queue.times, queue.pids) = (ROOM, [0; 2], [0; 2]);
            }
            return Ok(queue.about.number(place) as isize);
        }
        let count = count as usize;
        if count > VALUES {
            return Err(errno::EINVAL);
        }
        let all = self.sets.iter().map(|set| &set.about);
        let (place, known) = place_for(all, key, user, flags)?;
        let set = &mut self.sets[place];
        if count > set.count && known || count == 0 && !known {
            return Err(errno::EINVAL);
        }
        if !known {
            *set = Semaphores {
                about: new(&set.about),
                count,
                values: [Semaphore { value: 0, pid: 0 }; VALUES],
                operated: 0,
            };
        }
        Ok(set.about.number(place) as isize)
    }

    fn set(&self, request: &IpcMessage) -> Result<usize> {
        let place = find(self.sets.iter().map(|set| &set.about), request.flags)?;
        may(&self.sets[place].about, request).map(|()| place)
    }

    fn queue(&self, request: &IpcMessage) -> Result<usize> {
        let place = find(self.queues.iter().map(|queue| &queue.about), request.flags)?;
        may(&self.queues[place].about, request).map(|()| place)
    }

    // Semaphores.

    /// The first step of a request that cannot be done now.
    fn blocked_by(&self, place: usize, request: &IpcMessage) -> Result<Option<Step>> {
        let set = &self.sets[place];
        let mut values = set.values.map(|semaphore| i32::from(semaphore.value));
        for step in steps(request) {
            if step.semaphore >= set.count {
                return Err(EFBIG);
            }
            let value = &mut values[step.semaphore];
            if step.add == 0 && *value != 0 || *value + step.add < 0 {
                return Ok(Some(step));
            }
            *value += step.add;
            if *value > LARGEST {
                return Err(ERANGE);
            }
        }
        Ok(None)
    }

    fn can_operate(&self, request: &IpcMessage) -> Result<Option<IpcMessage>> {
        let place = self.set(request)?;
        if let Some(step) = self.blocked_by(place, request)? {
            return match step.flags & NOWAIT {
                0 => Ok(None),
                _ => Err(errno::EAGAIN),
            };
        }
        let undos = steps(request).filter(|step| step.flags & UNDO != 0).count();
        if undos > self.undos.iter().filter(|undo| undo.is_none()).count() {
            return Err(ENOSPC);
        }
        Ok(Some(status(request, 0)))
    }

    fn operate(&mut self, request: &IpcMessage) {
        let Ok(place) = self.set(request) else {
            return;
        };
        let (pid, _) = who(request);
        let set = &mut self.sets[place];
        set.operated = word(&request.data, 8);
        for step in steps(request) {
            let semaphore = &mut set.values[step.semaphore];
            semaphore.value = (i32::from(semaphore.value) + step.add) as u16;
            semaphore.pid = pid;
            if step.flags & UNDO == 0 || step.add == 0 {
                continue;
            }
            let same = |undo: &Option<Undo>| {
                undo.is_some_and(|undo| {
                    undo.pid == pid && undo.set == place && undo.semaphore == step.semaphore
                })
            };
            let known = self.undos.iter().position(same);
            let free = || self.undos.iter().position(Option::is_none);
            let Some(entry) = known.or_else(free) else {
                continue;
            };
            let add = self.undos[entry].map_or(0, |undo| undo.add) - step.add;
            self.undos[entry] = (add != 0).then_some(Undo {
                pid,
                set: place,
                semaphore: step.semaphore,
                add,
            });
        }
    }

    /// Does the undos of programs that have ended, and returns whether there were some.
    fn undo_lost(&mut self) -> bool {
        let (mut alive, mut found) = (0, false);
        for entry in &mut self.undos {
            let Some(undo) = *entry else {
                continue;
            };
            if undo.pid == alive || process_user(undo.pid as usize).is_ok() {
                alive = undo.pid;
                continue;
            }
            let semaphore = &mut self.sets[undo.set].values[undo.semaphore];
            let value = i32::from(semaphore.value) + undo.add;
            semaphore.value = value.clamp(0, LARGEST) as u16;
            semaphore.pid = undo.pid;
            *entry = None;
            found = true;
        }
        found
    }

    fn forget_undos(&mut self, set: usize, semaphores: Range<usize>) {
        for entry in &mut self.undos {
            entry.take_if(|undo| undo.set == set && semaphores.contains(&undo.semaphore));
        }
    }

    fn control(&mut self, request: &IpcMessage) -> Result<IpcMessage> {
        let data = &request.data;
        let (kind, command) = (u32::from(data[0]), data[1]);
        let (number, value, now) = (usize::from(half(data, 2)), word(data, 4), word(data, 8));
        let mut reply = status(request, 0);
        let mut tell = |numbers: &[u32]| {
            for (place, number) in reply.data.chunks_mut(4).zip(numbers) {
                place.copy_from_slice(&number.to_le_bytes());
            }
            reply.len = 4 * numbers.len() as u32;
        };
        if kind == SYSV_QUEUE {
            let place = self.queue(request)?;
            let queue = &mut self.queues[place];
            let about = &mut queue.about;
            match command {
                REMOVE => about.used = false,
                SET => {
                    if value > ROOM {
                        return Err(errno::EPERM);
                    }
                    (about.mode, about.changed) = (number as u32 & 0o777, now);
                    queue.most = value;
                }
                STAT => tell(&[
                    about.key,
                    about.user,
                    about.mode,
                    about.changed,
                    queue.most,
                    queue.bytes,
                    queue.messages,
                    queue.times[0],
                    queue.times[1],
                    queue.pids[0],
                    queue.pids[1],
                ]),
                _ => return Err(errno::EINVAL),
            }
            return Ok(reply);
        }
        if kind != SYSV_SEMAPHORES {
            return Err(errno::EINVAL);
        }
        let place = self.set(request)?;
        self.undo_lost();
        let waits = |zero: bool| {
            let waiting = self.waiting.iter().flatten().map(|w| &w.request);
            let mine = waiting.filter(|r| r.tag == MSG_SYSV_OPERATE && r.flags == request.flags);
            mine.filter_map(|r| self.blocked_by(place, r).ok().flatten())
                .filter(|step| step.semaphore == number && (step.add == 0) == zero)
                .count() as isize
        };
        let one = || match number < self.sets[place].count {
            true => Ok(self.sets[place].values[number]),
            false => Err(errno::EINVAL),
        };
        match command {
            GET_PID => return Ok(status(request, one()?.pid as isize)),
            GET_VALUE => return Ok(status(request, one()?.value as isize)),
            GET_LESS => return one().map(|_| status(request, waits(false))),
            GET_ZERO => return one().map(|_| status(request, waits(true))),
            _ => {}
        }
        let set = &mut self.sets[place];
        match command {
            REMOVE => {
                set.about.used = false;
                self.forget_undos(place, 0..VALUES);
            }
            SET => (set.about.mode, set.about.changed) = (number as u32 & 0o777, now),
            STAT => tell(&[
                set.about.key,
                set.about.user,
                set.about.mode,
                set.about.changed,
                set.count as u32,
                set.operated,
            ]),
            GET_ALL => {
                let values = set.values[..set.count].iter().skip(number);
                for (to, semaphore) in reply.data.chunks_mut(2).zip(values) {
                    to.copy_from_slice(&semaphore.value.to_le_bytes());
                }
                reply.len = IPC_MAX_DATA as u32;
            }
            SET_VALUE | SET_ALL => {
                let count = match command {
                    SET_VALUE => 1,
                    _ => set.count.saturating_sub(number).min(SYSV_VALUES),
                };
                let end = number + count;
                if number >= set.count {
                    return Err(errno::EINVAL);
                }
                let value = |i: usize| match command {
                    SET_VALUE => value,
                    _ => half(data, 12 + 2 * i).into(),
                };
                if (0..count).any(|i| value(i) > LARGEST as u32) {
                    return Err(ERANGE);
                }
                let (pid, _) = who(request);
                for (i, semaphore) in set.values[number..end].iter_mut().enumerate() {
                    *semaphore = Semaphore {
                        value: value(i) as u16,
                        pid,
                    };
                }
                set.about.changed = now;
                self.forget_undos(place, number..end);
            }
            _ => return Err(errno::EINVAL),
        }
        Ok(reply)
    }

    // Messages.

    /// Also puts the message behind the others, where it does not count yet: the program may let go of
    /// its memory as soon as it has the answer.
    fn can_send(&mut self, request: &IpcMessage) -> Result<Option<IpcMessage>> {
        let place = self.queue(request)?;
        let queue = &mut self.queues[place];
        let message = Message::of(request);
        let len = message.block.len as usize;
        if message.kind <= 0 || len > LONGEST {
            return Err(errno::EINVAL);
        }
        let shm = match message.block.shm {
            0 => None,
            id => Some(Shm::open(id as usize)?),
        };
        let from = match &shm {
            Some(shm) => shm.get(..len),
            None => request.data.get(SYSV_DATA..SYSV_DATA + len),
        };
        let from = from.ok_or(errno::EINVAL)?;
        let start = queue.used;
        let store = queue.store.as_mut().ok_or(errno::EINVAL)?;
        match store.get_mut(start..start + HEAD + len) {
            Some(room) if queue.bytes + len as u32 <= queue.most => {
                room[..8].copy_from_slice(&message.kind.to_le_bytes());
                room[8..HEAD].copy_from_slice(&(len as u32).to_le_bytes());
                room[HEAD..].copy_from_slice(from);
                Ok(Some(status(request, 0)))
            }
            _ if message.block.mode & NOWAIT != 0 => Err(errno::EAGAIN),
            _ => Ok(None),
        }
    }

    fn send(&mut self, request: &IpcMessage) {
        let Ok(place) = self.queue(request) else {
            return;
        };
        let queue = &mut self.queues[place];
        let message = Message::of(request);
        queue.used += HEAD + message.block.len as usize;
        queue.messages += 1;
        queue.bytes += message.block.len;
        (queue.times[0], queue.pids[0]) = (message.now, who(request).0);
    }

    /// Also tells where the message is.
    fn can_receive(
        &self,
        request: &IpcMessage,
        place: &mut Range<usize>,
    ) -> Result<Option<IpcMessage>> {
        let queue = &self.queues[self.queue(request)?];
        let message = Message::of(request);
        let (wanted, mode) = (message.kind, message.block.mode);
        let store = queue.store.as_deref().unwrap_or(&[]);
        let mut best: Option<(i64, Range<usize>)> = None;
        let mut at = 0;
        while at < queue.used {
            let Some((head, _)) = store[at..].split_first_chunk::<HEAD>() else {
                break;
            };
            let number = |from: usize, to: usize| {
                let bytes = head[from..to].iter().rev();
                bytes.fold(0u64, |all, byte| all << 8 | u64::from(*byte))
            };
            let kind = number(0, 8) as i64;
            let all = at..at + HEAD + number(8, 12) as usize;
            at = all.end;
            let fits = match wanted {
                0 => true,
                1.. if mode & EXCEPT != 0 => kind != wanted,
                1.. => kind == wanted,
                _ => kind <= wanted.saturating_neg(),
            };
            let better = best
                .as_ref()
                .is_none_or(|(old, _)| wanted < 0 && kind < *old);
            if fits && better {
                best = Some((kind, all));
                if wanted >= 0 {
                    break;
                }
            }
        }
        let Some((kind, all)) = best else {
            return match mode & NOWAIT {
                0 => Ok(None),
                _ => Err(ENOMSG),
            };
        };
        let bytes = &store[all.start + HEAD..all.end];
        let most = message.block.len as usize;
        if bytes.len() > most && mode & CUT == 0 {
            return Err(E2BIG);
        }
        let bytes = &bytes[..bytes.len().min(most)];
        let mut reply = status(request, bytes.len() as isize);
        reply.data[..8].copy_from_slice(&kind.to_le_bytes());
        reply.len = 8;
        if message.block.shm != 0 {
            let mut shm = Shm::open(message.block.shm as usize)?;
            let to = shm.get_mut(..bytes.len()).ok_or(errno::EINVAL)?;
            to.copy_from_slice(bytes);
        } else {
            // The program asks again with shared memory.
            let to = reply.data[8..].get_mut(..bytes.len());
            to.ok_or(errno::EMSGSIZE)?.copy_from_slice(bytes);
            reply.len += bytes.len() as u32;
        }
        *place = all;
        Ok(Some(reply))
    }

    fn receive(&mut self, request: &IpcMessage, place: Range<usize>) {
        let Ok(number) = self.queue(request) else {
            return;
        };
        let queue = &mut self.queues[number];
        if let Some(store) = &mut queue.store {
            store.copy_within(place.end..queue.used, place.start);
        }
        queue.used -= place.len();
        queue.messages -= 1;
        queue.bytes -= (place.len() - HEAD) as u32;
        let now = Message::of(request).now;
        (queue.times[1], queue.pids[1]) = (now, who(request).0);
    }
}

fn token_at(tag: u64) -> usize {
    match tag {
        MSG_SYSV_OPERATE => 12,
        _ => 28,
    }
}

/// Only for the account that made it, and the system.
fn may(about: &About, request: &IpcMessage) -> Result<()> {
    let (_, user) = who(request);
    match user == about.user || user == 0 {
        true => Ok(()),
        false => Err(errno::EACCES),
    }
}
