#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

//! Scheduling policy of the Delta Kernel, without locks, registers or interrupts.
//!
//! The kernel keeps one [`Scheduler`] behind a lock and performs the context switches it asks
//! for. A thread that was switched out stays `on_cpu` until [`Scheduler::finish_switch`], so no
//! other CPU can resume it while its stack is still in use.

mod priority;

use hal_core::MAX_CPUS;
pub use priority::Priority;

/// Big programs made for Linux have hundreds. 32-bit computers with little memory have none of those.
pub const MAX_THREADS: usize = if cfg!(target_pointer_width = "64") {
    512
} else {
    128
};

/// Thread handle. The generation makes handles of finished threads harmless.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThreadId {
    slot: usize,
    generation: u32,
}

impl ThreadId {
    /// Index below [`MAX_THREADS`], unique among live threads.
    pub const fn slot(self) -> usize {
        self.slot
    }

    /// One number for [`Self::from_raw`], never `u64::MAX`.
    pub const fn as_raw(self) -> u64 {
        (self.slot as u64) << 32 | self.generation as u64
    }

    pub const fn from_raw(raw: u64) -> Self {
        Self {
            slot: (raw >> 32) as usize,
            generation: raw as u32,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Unused,
    Ready,
    Running,
    Blocked,
    Exited,
}

#[derive(Clone, Copy)]
struct Thread {
    generation: u32,
    state: State,
    base: Priority,
    effective: Priority,
    /// Remaining ticks, `None` = unlimited.
    quantum: Option<u8>,
    /// It slept before its ticks were used up, so it goes on with the rest of them before the
    /// threads of its priority that only wait for their next turn. Otherwise one busy thread makes
    /// every request to a server, and every answer, wait for a whole turn when there is one CPU.
    resumes: bool,
    affinity: Option<usize>,
    /// Queue position among equal priorities.
    seq: u64,
    idle: bool,
    on_cpu: bool,
    /// Wakeup that arrived while the thread was not blocked.
    wake_token: bool,
    stack: Option<usize>,
}

impl Thread {
    const UNUSED: Self = Self {
        generation: 0,
        state: State::Unused,
        base: Priority::IDLE,
        effective: Priority::IDLE,
        quantum: None,
        resumes: false,
        affinity: None,
        seq: 0,
        idle: false,
        on_cpu: false,
        wake_token: false,
        stack: None,
    };

    /// A server gets and loses priority with every request. That brings no new ticks, or it would
    /// never use them up.
    fn change_priority(&mut self, to: Priority) {
        self.effective = to;
        self.quantum = match (self.quantum, to.quantum()) {
            (Some(left), Some(most)) => Some(left.min(most)),
            (_, most) => most,
        };
    }
}

#[derive(Clone, Copy)]
struct Cpu {
    current: Option<usize>,
    idle: Option<usize>,
    /// Thread being switched out, until `finish_switch`.
    leaving: Option<usize>,
}

/// Context switch the kernel must perform now (thread slots).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Switch {
    pub from: usize,
    pub to: usize,
}

/// Follow-up work after a context switch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Finished {
    /// Stack of an exited thread, now safe to free.
    pub free_stack: Option<usize>,
    /// CPU that should reschedule.
    pub kick: Option<usize>,
}

pub struct Scheduler {
    threads: [Thread; MAX_THREADS],
    /// All slots from here on are unused, so that nobody looks through the whole table.
    end: usize,
    cpus: [Cpu; MAX_CPUS],
    next_generation: u32,
    next_seq: u64,
    switches: u64,
}

impl Default for Scheduler {
    fn default() -> Self {
        Self::new()
    }
}

impl Scheduler {
    pub const fn new() -> Self {
        Self {
            threads: [Thread::UNUSED; MAX_THREADS],
            end: 0,
            cpus: [Cpu {
                current: None,
                idle: None,
                leaving: None,
            }; MAX_CPUS],
            next_generation: 1,
            next_seq: 1,
            switches: 0,
        }
    }

    /// Turns the code already running on `cpu` into a thread.
    pub fn adopt(&mut self, cpu: usize, priority: Priority) -> Option<ThreadId> {
        let id = self.insert(priority, None, None)?;
        let t = &mut self.threads[id.slot];
        t.state = State::Running;
        t.on_cpu = true;
        self.cpus[cpu].current = Some(id.slot);
        Some(id)
    }

    /// Like [`Self::adopt`], but the running code becomes the idle thread of `cpu`.
    pub fn adopt_idle(&mut self, cpu: usize) -> Option<ThreadId> {
        let id = self.adopt(cpu, Priority::IDLE)?;
        self.make_idle(cpu, id);
        Some(id)
    }

    /// Adds a separate idle thread for `cpu`.
    pub fn spawn_idle(&mut self, cpu: usize, stack: usize) -> Option<ThreadId> {
        let id = self.insert(Priority::IDLE, Some(cpu), Some(stack))?;
        self.make_idle(cpu, id);
        Some(id)
    }

    /// Adds a ready thread, restricted to CPU `affinity` if given.
    pub fn spawn(
        &mut self,
        priority: Priority,
        affinity: Option<usize>,
        stack: usize,
    ) -> Option<ThreadId> {
        self.insert(priority, affinity, Some(stack))
    }

    /// CPU that should reschedule because `id` became ready.
    pub fn kick_for(&self, id: ThreadId) -> Option<usize> {
        self.get(id).and_then(|slot| self.kick_target(slot))
    }

    pub fn current(&self, cpu: usize) -> Option<ThreadId> {
        self.cpus[cpu].current.map(|slot| self.id(slot))
    }

    /// Whether `cpu` runs its idle thread, or nothing.
    pub fn is_idle(&self, cpu: usize) -> bool {
        self.cpus[cpu]
            .current
            .is_none_or(|slot| self.threads[slot].idle)
    }

    pub fn switches(&self) -> u64 {
        self.switches
    }

    /// Charges one timer tick to the thread running on `cpu`.
    pub fn tick(&mut self, cpu: usize) {
        if let Some(slot) = self.cpus[cpu].current
            && let Some(left) = &mut self.threads[slot].quantum
        {
            *left = left.saturating_sub(1);
        }
    }

    /// Chooses what `cpu` runs next. `None` means keep going. With `yielding`, equal-priority
    /// threads get their turn even if the quantum is not used up.
    pub fn schedule(&mut self, cpu: usize, yielding: bool) -> Option<Switch> {
        let from = self.cpus[cpu].current?;
        let cur = self.threads[from];
        let candidate = self.best_ready(cpu);

        let to = if cur.state == State::Running {
            let expired = yielding || cur.quantum == Some(0);
            let better = candidate.filter(|&slot| {
                let p = self.threads[slot].effective;
                cur.idle || p > cur.effective || (p == cur.effective && expired)
            });
            let Some(slot) = better else {
                if cur.quantum == Some(0) {
                    self.threads[from].quantum = cur.effective.quantum();
                }
                return None;
            };
            self.make_ready(from);
            slot
        } else {
            candidate.or(self.cpus[cpu].idle)?
        };

        let next = &mut self.threads[to];
        next.state = State::Running;
        next.on_cpu = true;
        // New ticks come only with a turn. Threads that wake each other all the time use theirs up
        // and then wait behind the others, so nobody is left without a CPU.
        if !core::mem::take(&mut next.resumes) {
            next.quantum = next.effective.quantum();
        }
        self.cpus[cpu].current = Some(to);
        self.cpus[cpu].leaving = Some(from);
        self.switches += 1;
        Some(Switch { from, to })
    }

    /// Must run on `cpu` right after each context switch, on the new thread's stack.
    pub fn finish_switch(&mut self, cpu: usize) -> Finished {
        let Some(slot) = self.cpus[cpu].leaving.take() else {
            return Finished::default();
        };
        let prev = &mut self.threads[slot];
        prev.on_cpu = false;
        if prev.state == State::Exited {
            let free_stack = prev.stack;
            *prev = Thread::UNUSED;
            while self.end > 0 && self.threads[self.end - 1].state == State::Unused {
                self.end -= 1;
            }
            return Finished {
                free_stack,
                kick: None,
            };
        }
        Finished {
            free_stack: None,
            kick: self.kick_target(slot),
        }
    }

    /// Marks the current thread as blocked. Returns `false` if a wakeup already arrived, in
    /// which case the thread must keep running and re-check its condition.
    pub fn block(&mut self, cpu: usize) -> bool {
        let Some(slot) = self.cpus[cpu].current else {
            return false;
        };
        let t = &mut self.threads[slot];
        assert!(!t.idle, "idle threads cannot block");
        if core::mem::take(&mut t.wake_token) {
            return false;
        }
        t.state = State::Blocked;
        true
    }

    /// Wakes `id`, or remembers the wakeup if it is not blocked yet. Returns the CPU that
    /// should reschedule.
    pub fn wake(&mut self, id: ThreadId) -> Option<usize> {
        let slot = self.get(id)?;
        if self.threads[slot].state != State::Blocked {
            self.threads[slot].wake_token = true;
            return None;
        }
        self.make_ready(slot);
        self.threads[slot].resumes = matches!(self.threads[slot].quantum, Some(1..));
        self.kick_target(slot)
    }

    /// Marks the current thread as finished. The kernel must call [`Self::schedule`] next.
    pub fn exit(&mut self, cpu: usize) {
        if let Some(slot) = self.cpus[cpu].current {
            assert!(!self.threads[slot].idle, "idle threads cannot exit");
            self.threads[slot].state = State::Exited;
        }
    }

    /// Priority inheritance: raises `id` to at least `to` until [`Self::restore`]. Returns the
    /// CPU that should reschedule.
    pub fn boost(&mut self, id: ThreadId, to: Priority) -> Option<usize> {
        let slot = self.get(id)?;
        let t = &mut self.threads[slot];
        if to > t.effective {
            t.change_priority(to);
        }
        self.kick_target(slot)
    }

    pub fn priority(&self, id: ThreadId) -> Option<Priority> {
        self.get(id).map(|slot| self.threads[slot].effective)
    }

    /// Whether the thread runs or waits for a processor only.
    pub fn is_active(&self, id: ThreadId) -> bool {
        self.get(id)
            .is_some_and(|slot| matches!(self.threads[slot].state, State::Ready | State::Running))
    }

    /// How many threads run or wait for a processor only, without the idle ones.
    pub fn active(&self) -> usize {
        let active = |t: &&Thread| matches!(t.state, State::Ready | State::Running) && !t.idle;
        self.threads[..self.end].iter().filter(active).count()
    }

    /// Ends a priority boost.
    pub fn restore(&mut self, id: ThreadId) {
        if let Some(slot) = self.get(id)
            && self.threads[slot].effective != self.threads[slot].base
        {
            let t = &mut self.threads[slot];
            t.change_priority(t.base);
        }
    }

    fn insert(
        &mut self,
        priority: Priority,
        affinity: Option<usize>,
        stack: Option<usize>,
    ) -> Option<ThreadId> {
        let slot = self.threads.iter().position(|t| t.state == State::Unused)?;
        self.threads[slot] = Thread {
            generation: self.next_generation,
            base: priority,
            effective: priority,
            quantum: priority.quantum(),
            affinity,
            stack,
            ..Thread::UNUSED
        };
        self.end = self.end.max(slot + 1);
        self.next_generation = self.next_generation.wrapping_add(1);
        self.make_ready(slot);
        Some(self.id(slot))
    }

    fn make_idle(&mut self, cpu: usize, id: ThreadId) {
        self.threads[id.slot].idle = true;
        self.cpus[cpu].idle = Some(id.slot);
    }

    fn make_ready(&mut self, slot: usize) {
        self.threads[slot].state = State::Ready;
        self.threads[slot].seq = self.next_seq;
        self.next_seq += 1;
    }

    fn id(&self, slot: usize) -> ThreadId {
        ThreadId {
            slot,
            generation: self.threads[slot].generation,
        }
    }

    fn get(&self, id: ThreadId) -> Option<usize> {
        let t = &self.threads[id.slot];
        (t.state != State::Unused && t.generation == id.generation).then_some(id.slot)
    }

    fn can_start(&self, slot: usize) -> bool {
        let t = &self.threads[slot];
        t.state == State::Ready && !t.idle && !t.on_cpu
    }

    fn best_ready(&self, cpu: usize) -> Option<usize> {
        (0..self.end)
            .filter(|&s| self.can_start(s))
            .filter(|&s| self.threads[s].affinity.is_none_or(|a| a == cpu))
            .max_by_key(|&s| {
                let t = &self.threads[s];
                (t.effective, t.resumes, core::cmp::Reverse(t.seq))
            })
    }

    /// The allowed CPU doing the least important work, if `slot` should replace that work.
    fn kick_target(&self, slot: usize) -> Option<usize> {
        if !self.can_start(slot) {
            return None;
        }
        let thread = &self.threads[slot];
        let (load, cpu) = (0..MAX_CPUS)
            .filter(|&c| thread.affinity.is_none_or(|a| a == c))
            .filter_map(|c| {
                let running = &self.threads[self.cpus[c].current?];
                // `None` (idle) sorts below every priority.
                Some(((!running.idle).then_some(running.effective), c))
            })
            .min()?;
        (load < Some(thread.effective)).then_some(cpu)
    }
}

#[cfg(test)]
mod tests;
