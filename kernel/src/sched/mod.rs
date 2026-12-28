//! Kernel threads: runs the decisions of `sched-core` on real CPUs.

use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use hal_core::{DeviceList, PAGE_SIZE, PhysAddr, PortRange};
pub use sched_core::{MAX_THREADS, Priority, ThreadId};
use sched_core::{Scheduler, Switch};

use crate::arch::paging::Space;
use crate::arch::tss::NO_PORTS;
use crate::foreign::Settings;
use crate::mem::{phys_to_virt, pmm};
use crate::sync::IrqSpinLock;
use crate::{arch, irq, smp};

pub mod signal;

/// Kernel stack of each thread. Debug builds need more, as their frames are several times larger,
/// and an interrupt may come at the deepest place. There is no guard page below it, so
/// [`STACK_GUARD`] catches an overflow at the next switch.
const STACK_PAGES: usize = if cfg!(debug_assertions) { 16 } else { 8 };
/// Lowest word of every kernel stack. A thread that changed it went past its stack and has
/// damaged the memory below it.
const STACK_GUARD: usize = 0x57AC_C0DE;

static SCHED: IrqSpinLock<Scheduler> = IrqSpinLock::new(Scheduler::new());
/// Stack pointers of switched-out threads. Kept outside `SCHED` because `switch_context` writes
/// them after the lock is released.
static SAVED_SP: [AtomicUsize; MAX_THREADS] = [const { AtomicUsize::new(0) }; MAX_THREADS];

/// Per-thread FPU/SSE save area. Accessed only while interrupts are disabled on the CPU that
/// exclusively owns the thread slot (during `activate` or `prepare` before the thread is ready).
struct FpuSlot(UnsafeCell<arch::fpu::FpuState>);

// SAFETY: a thread slot's FPU state is only touched by `prepare` (before the thread is runnable)
// and by `activate` (with interrupts off, exclusively by the CPU switching from/to that thread).
unsafe impl Sync for FpuSlot {}

static FPU_STATES: [FpuSlot; MAX_THREADS] =
    [const { FpuSlot(UnsafeCell::new(arch::fpu::FpuState::new())) }; MAX_THREADS];

/// What a CPU needs besides the stack pointer to run a thread. Set before the thread becomes ready.
struct Extra {
    /// Where the kernel stack begins when the thread enters Ring 0.
    stack_top: AtomicUsize,
    /// `0` = the kernel's own address space.
    space: AtomicUsize,
    /// `0` = kernel thread.
    pid: AtomicU64,
    /// I/O ports open to Ring 3: first port, then their count in the upper 16 bits.
    ports: [AtomicU32; NO_PORTS.len()],
    /// Timer ticks in which the thread ran.
    ticks: AtomicU64,
    /// The CPU of the last tick.
    cpu: AtomicU32,
    /// Another program has ended it; it exits at its next chance.
    doomed: AtomicBool,
    signals: signal::State,
    /// Changed by the thread itself only.
    foreign: IrqSpinLock<Settings>,
}

static EXTRA: [Extra; MAX_THREADS] = [const {
    Extra {
        stack_top: AtomicUsize::new(0),
        space: AtomicUsize::new(0),
        pid: AtomicU64::new(0),
        ports: [const { AtomicU32::new(0) }; NO_PORTS.len()],
        ticks: AtomicU64::new(0),
        cpu: AtomicU32::new(0),
        doomed: AtomicBool::new(false),
        signals: signal::State::new(),
        foreign: IrqSpinLock::new(Settings::NONE),
    }
}; MAX_THREADS];

/// The Ring-3 side of a thread.
pub struct UserThread {
    pub pid: u64,
    pub space: Space,
    pub devices: DeviceList,
    /// What happens on signals, from the parent.
    pub signals: signal::Inherited,
}

/// When a sleeping thread must wake, by thread slot.
static ALARMS: IrqSpinLock<[Option<(u64, ThreadId)>; MAX_THREADS]> =
    IrqSpinLock::new([None; MAX_THREADS]);

/// `SIGALRM` timers by thread slot: next tick, ticks between signals (`0` = once).
static SIGNAL_TIMERS: IrqSpinLock<[Option<(u64, u64, ThreadId)>; MAX_THREADS]> =
    IrqSpinLock::new([None; MAX_THREADS]);

/// No entry of [`ALARMS`] or [`SIGNAL_TIMERS`] rings before these ticks, so that the timer
/// interrupt only looks through the tables when one does. They are lowered under the lock of
/// their table and recomputed there. Looking every tick made the interrupt of CPU 0 slower than
/// a tick in emulators, and a tick that is waiting slows the code with interrupts off even more.
static NEXT_ALARM: AtomicU64 = AtomicU64::new(u64::MAX);
static NEXT_SIGNAL: AtomicU64 = AtomicU64::new(u64::MAX);

/// `SignalAlarm` of the calling thread: `SIGALRM` after `first_ms`, then every `every_ms`
/// (`first_ms = 0` stops it; `only_ask` changes nothing). Returns the ms left of the old timer.
pub fn signal_timer(first_ms: usize, every_ms: usize, only_ask: bool) -> usize {
    let me = current();
    let now = irq::timer_ticks();
    let hz = u64::from(irq::TIMER_HZ);
    let ticks = |ms: usize| (ms as u64 * hz).div_ceil(1000);
    let mut timers = SIGNAL_TIMERS.lock();
    let slot = &mut timers[me.slot()];
    let left = slot.map_or(0, |(tick, _, _)| {
        (tick.saturating_sub(now) * 1000 / hz).max(1)
    });
    if !only_ask {
        *slot = (first_ms > 0).then(|| (now + ticks(first_ms).max(1), ticks(every_ms), me));
        if let Some((tick, _, _)) = *slot {
            NEXT_SIGNAL.fetch_min(tick, Ordering::AcqRel);
        }
    }
    left as usize
}

/// Turns the boot code into a thread and gives CPU 0 its idle thread. The boot thread only starts
/// and waits for others, so it has the lowest priority and cannot starve them.
pub fn init_boot_cpu() {
    let stack = alloc_stack().expect("memory for the idle thread");
    let mut sched = SCHED.lock();
    sched.adopt(0, Priority::IDLE).expect("empty thread table");
    note_current(&sched, 0);
    let idle = sched.spawn_idle(0, stack).expect("empty thread table");
    prepare(idle, stack, None, |_| idle_loop(), 0);
}

/// Turns the start-up code of a secondary CPU into its idle thread.
pub fn init_secondary_cpu(cpu: usize) {
    let mut sched = SCHED.lock();
    let idle = sched.adopt_idle(cpu);
    idle.expect("thread table has room for idle threads");
    note_current(&sched, cpu);
}

/// Starts a kernel thread, restricted to CPU `affinity` if given. `None` if memory or thread
/// slots ran out.
pub fn spawn(
    priority: Priority,
    affinity: Option<usize>,
    entry: fn(usize),
    arg: usize,
) -> Option<ThreadId> {
    spawn_thread(priority, affinity, None, entry, arg)
}

/// Starts the thread of a process. `entry` runs in Ring 0 with the process's memory active.
pub fn spawn_user(
    priority: Priority,
    user: UserThread,
    entry: fn(usize),
    arg: usize,
) -> Option<ThreadId> {
    spawn_thread(priority, None, Some(user), entry, arg)
}

fn spawn_thread(
    priority: Priority,
    affinity: Option<usize>,
    user: Option<UserThread>,
    entry: fn(usize),
    arg: usize,
) -> Option<ThreadId> {
    let stack = alloc_stack()?;
    let mut sched = SCHED.lock();
    let Some(id) = sched.spawn(priority, affinity, stack) else {
        drop(sched);
        free_stack(stack);
        return None;
    };
    prepare(id, stack, user, entry, arg);
    smp::kick(&sched, sched.kick_for(id));
    Some(id)
}

/// The thread that each CPU runs, as [`ThreadId::as_raw`], or `u64::MAX`. The scheduler knows it as
/// well, but nearly every system call asks, and all CPUs would wait for one lock.
static CURRENT: [AtomicU64; hal_core::MAX_CPUS] =
    [const { AtomicU64::new(u64::MAX) }; hal_core::MAX_CPUS];

/// After every change, by the CPU itself with interrupts off.
fn note_current(sched: &Scheduler, cpu: usize) {
    let raw = sched.current(cpu).map_or(u64::MAX, ThreadId::as_raw);
    CURRENT[cpu].store(raw, Ordering::Relaxed);
}

pub fn current() -> ThreadId {
    // The thread must not move to another CPU between the two steps.
    let flags = arch::save_flags_disable_irqs();
    let raw = CURRENT[arch::cpu_index()].load(Ordering::Relaxed);
    arch::restore_flags(flags);
    assert!(raw != u64::MAX, "scheduler runs on this CPU");
    ThreadId::from_raw(raw)
}

/// Timer ticks in which a thread ran.
pub fn ticks(id: ThreadId) -> u64 {
    EXTRA[id.slot()].ticks.load(Ordering::Relaxed)
}

/// The CPU that a thread ran on last.
pub fn last_cpu(id: ThreadId) -> u32 {
    EXTRA[id.slot()].cpu.load(Ordering::Relaxed)
}

/// Whether a thread runs or waits for a CPU only, and its priority.
pub fn activity(id: ThreadId) -> (bool, Option<Priority>) {
    let sched = SCHED.lock();
    (sched.is_active(id), sched.priority(id))
}

/// Asks a thread to exit, and wakes it if it waits.
pub fn kill(id: ThreadId) {
    EXTRA[id.slot()].doomed.store(true, Ordering::Relaxed);
    wake(id);
}

/// Whether the calling thread has been ended by another program.
pub fn doomed() -> bool {
    EXTRA[current().slot()].doomed.load(Ordering::Relaxed)
}

/// How the calling thread runs foreign code.
pub fn foreign() -> Settings {
    *EXTRA[current().slot()].foreign.lock()
}

/// Whether any thread runs foreign code.
pub fn any_foreign() -> bool {
    EXTRA.iter().any(|extra| extra.foreign.lock().is_used())
}

pub fn set_foreign(settings: Settings) {
    let flags = arch::save_flags_disable_irqs();
    *EXTRA[current().slot()].foreign.lock() = settings;
    arch::set_thread_pointers(settings.thread_pointers);
    arch::restore_flags(flags);
}

/// Thread, process and address space of the caller. Only for threads of processes.
pub fn current_process() -> (ThreadId, u64, Space) {
    let id = current();
    let extra = &EXTRA[id.slot()];
    let space = Space::from_raw(extra.space.load(Ordering::Relaxed));
    (id, extra.pid.load(Ordering::Relaxed), space)
}

/// Moves the calling thread to `space` (`exec`), so that its old one can be freed.
pub fn switch_space(space: Space) {
    let flags = arch::save_flags_disable_irqs();
    EXTRA[current().slot()]
        .space
        .store(space.as_raw(), Ordering::Relaxed);
    // SAFETY: the caller's process owns `space` and keeps it alive while it runs.
    unsafe { space.activate() };
    arch::restore_flags(flags);
}

/// Moves the calling thread to the kernel's address space, so that its own can be freed.
pub fn leave_space() {
    let flags = arch::save_flags_disable_irqs();
    EXTRA[current().slot()].space.store(0, Ordering::Release);
    // SAFETY: the kernel's space always exists.
    unsafe { Space::kernel().activate() };
    arch::restore_flags(flags);
}

/// How many live threads currently use `space` (for safe multi-threaded address-space teardown).
pub fn space_users(space: Space) -> usize {
    let raw = space.as_raw();
    if raw == 0 {
        return 0;
    }
    EXTRA
        .iter()
        .filter(|e| e.space.load(Ordering::Acquire) == raw)
        .count()
}

/// Runs `action` while no CPU uses `space` and none can begin to, or returns `None` if one uses it
/// now. The scheduler stands still meanwhile, so it must be short. A CPU that uses the space later
/// has nothing of it in its TLB.
pub fn while_unused<T>(space: Space, action: impl FnOnce() -> T) -> Option<T> {
    let sched = SCHED.lock();
    let used = (0..hal_core::MAX_CPUS)
        .filter_map(|cpu| sched.current(cpu))
        .any(|id| EXTRA[id.slot()].space.load(Ordering::Acquire) == space.as_raw());
    (!used).then(action)
}

/// Runs `action` for every other CPU that has a thread of `space` now, with the scheduler locked. A
/// CPU that is about to leave it loads another space before it does anything else.
pub fn for_other_cpus_in(space: Space, mut action: impl FnMut(usize)) {
    let sched = SCHED.lock();
    let me = arch::cpu_index();
    for cpu in (0..hal_core::MAX_CPUS).filter(|cpu| *cpu != me) {
        if let Some(id) = sched.current(cpu)
            && EXTRA[id.slot()].space.load(Ordering::Acquire) == space.as_raw()
        {
            action(cpu);
        }
    }
}

/// Sleeps until [`wake`]. May return early, so callers re-check their condition in a loop.
pub fn block() {
    reschedule(|sched, cpu| sched.block(cpu), false);
}

/// Like [`block`], but also wakes at timer tick `tick`.
pub fn block_until(tick: u64) {
    let me = current();
    {
        let mut alarms = ALARMS.lock();
        alarms[me.slot()] = Some((tick, me));
        NEXT_ALARM.fetch_min(tick, Ordering::AcqRel);
    }
    if irq::timer_ticks() < tick {
        block();
    }
    ALARMS.lock()[me.slot()] = None;
}

/// Called on every tick of the board timer.
pub fn ring_alarms(now: u64) {
    // Collect woken/signaled threads before calling `wake()` / `signal::raise()` so we never hold
    // `ALARMS` or `SIGNAL_TIMERS` while acquiring `SCHED` or sending SMP IPIs.
    if now >= NEXT_ALARM.load(Ordering::Acquire) {
        wake_sleepers(now);
    }
    if now >= NEXT_SIGNAL.load(Ordering::Acquire) {
        ring_signals(now);
    }
}

/// How much of a list an interrupt has on its stack at once.
const PART: usize = 64;
const PARTS: usize = MAX_THREADS / PART;

// Two functions, so that an interrupt never needs the stack for both lists.
#[inline(never)]
fn wake_sleepers(now: u64) {
    for part in 0..PARTS {
        let mut to_wake = [None; PART];
        {
            let mut alarms = ALARMS.lock();
            if part == 0 {
                NEXT_ALARM.store(u64::MAX, Ordering::Release);
            }
            let mut next = u64::MAX;
            for (alarm, thread) in alarms[part * PART..].iter_mut().zip(&mut to_wake) {
                if let Some((_, sleeper)) = alarm.take_if(|(tick, _)| *tick <= now) {
                    *thread = Some(sleeper);
                } else if let Some((tick, _)) = alarm {
                    next = next.min(*tick);
                }
            }
            NEXT_ALARM.fetch_min(next, Ordering::AcqRel);
        }
        for thread in to_wake.iter().flatten() {
            wake(*thread);
        }
    }
}

#[inline(never)]
fn ring_signals(now: u64) {
    for part in 0..PARTS {
        let mut to_signal = [None; PART];
        {
            let mut timers = SIGNAL_TIMERS.lock();
            if part == 0 {
                NEXT_SIGNAL.store(u64::MAX, Ordering::Release);
            }
            let mut next = u64::MAX;
            for (timer, target) in timers[part * PART..].iter_mut().zip(&mut to_signal) {
                if let Some((tick, every, thread)) = *timer
                    && tick <= now
                {
                    *timer = (every > 0).then_some((now + every, every, thread));
                    *target = Some(thread);
                }
                if let Some((tick, _, _)) = *timer {
                    next = next.min(tick);
                }
            }
            NEXT_SIGNAL.fetch_min(next, Ordering::AcqRel);
        }
        for thread in to_signal.iter().flatten() {
            signal::raise(*thread, delta_abi::signal::ALRM);
        }
    }
}

/// Wakes a thread. A wakeup sent before the thread blocks is not lost.
pub fn wake(id: ThreadId) {
    let mut sched = SCHED.lock();
    let cpu = sched.wake(id);
    smp::kick(&sched, cpu);
}

/// Lets other threads of the same or higher priority run.
pub fn yield_now() {
    reschedule(|_, _| true, true);
}

pub fn priority(id: ThreadId) -> Priority {
    SCHED.lock().priority(id).unwrap_or(Priority::NORMAL)
}

/// Priority inheritance: raises `id` to at least `to` until [`restore_priority`].
pub fn boost_priority(id: ThreadId, to: Priority) {
    let mut sched = SCHED.lock();
    let cpu = sched.boost(id, to);
    smp::kick(&sched, cpu);
}

pub fn restore_priority(id: ThreadId) {
    SCHED.lock().restore(id);
}

pub fn exit() -> ! {
    // `any_foreign` counts only threads that still run.
    set_foreign(Settings::NONE);
    reschedule(
        |sched, cpu| {
            sched.exit(cpu);
            true
        },
        false,
    );
    unreachable!("exited thread was resumed");
}

/// Ticks in which each CPU ran something else than its idle thread.
static BUSY: [AtomicU64; hal_core::MAX_CPUS] = [const { AtomicU64::new(0) }; hal_core::MAX_CPUS];

/// Ticks in which each CPU ran programs or the system (not its idle thread).
pub fn busy_ticks(cpu: usize) -> u64 {
    BUSY.get(cpu)
        .map_or(0, |ticks| ticks.load(Ordering::Relaxed))
}

/// Threads that wanted a CPU on average in the last 1, 5 and 15 minutes, times
/// [`delta_abi::LOAD_ONE`].
static LOAD: [AtomicU32; 3] = [const { AtomicU32::new(0) }; 3];
/// Ticks of CPU 0 until the next look for [`LOAD`].
static LOAD_WAIT: AtomicU32 = AtomicU32::new(LOAD_TICKS);
const LOAD_TICKS: u32 = 5 * irq::TIMER_HZ;

/// Counts the active threads for [`LOAD`] every 5 seconds, as Unix systems do.
fn measure_load(sched: &Scheduler) {
    if LOAD_WAIT.fetch_sub(1, Ordering::Relaxed) > 1 {
        return;
    }
    LOAD_WAIT.store(LOAD_TICKS, Ordering::Relaxed);
    let active = sched.active() as u32 * delta_abi::LOAD_ONE;
    // e^(-5/60), e^(-5/300) and e^(-5/900), times `LOAD_ONE`.
    for (load, keeps) in LOAD.iter().zip([1884, 2014, 2037]) {
        let old = load.load(Ordering::Relaxed);
        let new = old * keeps + active * (delta_abi::LOAD_ONE - keeps);
        load.store(new.div_ceil(delta_abi::LOAD_ONE), Ordering::Relaxed);
    }
}

/// The load averages, and how many threads want a CPU now.
pub fn load() -> [u32; 4] {
    let [one, five, fifteen] = LOAD.each_ref().map(|load| load.load(Ordering::Relaxed));
    [one, five, fifteen, SCHED.lock().active() as u32]
}

/// Timer tick of the calling CPU, from interrupt context.
pub fn on_tick() {
    reschedule(
        |sched, cpu| {
            if let Some(running) = sched.current(cpu) {
                let extra = &EXTRA[running.slot()];
                extra.ticks.fetch_add(1, Ordering::Relaxed);
                extra.cpu.store(cpu as u32, Ordering::Relaxed);
            }
            if cpu == 0 {
                measure_load(sched);
            }
            if !sched.is_idle(cpu)
                && let Some(busy) = BUSY.get(cpu)
            {
                busy.fetch_add(1, Ordering::Relaxed);
            }
            sched.tick(cpu);
            true
        },
        false,
    );
}

/// Switches to a more important thread if there is one.
pub fn preempt() {
    reschedule(|_, _| true, false);
}

pub fn switches() -> u64 {
    SCHED.lock().switches()
}

pub fn idle_loop() -> ! {
    loop {
        if smp::look_for_work() {
            preempt();
        } else {
            arch::wait_for_interrupt();
        }
    }
}

/// Runs `update` and, if it returns `true`, the scheduling decision under the same lock, then
/// performs the context switch.
fn reschedule(update: impl FnOnce(&mut Scheduler, usize) -> bool, yielding: bool) {
    let flags = arch::save_flags_disable_irqs();
    let switch = {
        let mut sched = SCHED.lock();
        let cpu = arch::cpu_index();
        if update(&mut sched, cpu) {
            let switch = sched.schedule(cpu, yielding);
            if switch.is_some() {
                note_current(&sched, cpu);
            }
            switch
        } else {
            None
        }
    };
    if let Some(switch) = switch {
        activate(switch);
        let load = SAVED_SP[switch.to].load(Ordering::Relaxed);
        // SAFETY: interrupts are off. `to` was not on any CPU, so its saved stack pointer is
        // final, and no CPU resumes `from` before `finish_switch`.
        unsafe { arch::switch_context(SAVED_SP[switch.from].as_ptr(), load) };
        finish_switch();
    }
    arch::restore_flags(flags);
}

/// Loads the address space, kernel stack and I/O ports of the next thread. Interrupts are off.
fn activate(switch: Switch) {
    let [from, to] = [switch.from, switch.to].map(|slot| &EXTRA[slot]);
    smp::switched(arch::cpu_index());
    let mut ports = NO_PORTS;
    for (range, packed) in ports.iter_mut().zip(&to.ports) {
        let packed = packed.load(Ordering::Relaxed);
        *range = PortRange::new(packed as u16, (packed >> 16) as u16);
    }
    arch::tss::set_thread(
        arch::cpu_index(),
        to.stack_top.load(Ordering::Relaxed),
        &ports,
    );
    check_guard(switch.from);
    // SAFETY: interrupts are off; `switch.from` is exclusively on this CPU and `switch.to` is not
    // running on any CPU until this switch finishes.
    unsafe {
        arch::fpu::save(FPU_STATES[switch.from].0.get());
        arch::fpu::restore(FPU_STATES[switch.to].0.get());
    }
    let [old, new] = [from, to].map(|t| t.foreign.lock().thread_pointers);
    if old != new {
        arch::set_thread_pointers(new);
    }
    let space = to.space.load(Ordering::Relaxed);
    if space != from.space.load(Ordering::Relaxed) {
        let space = match space {
            0 => Space::kernel(),
            root => Space::from_raw(root),
        };
        // SAFETY: a space lives until its only thread has left it.
        unsafe { space.activate() };
    }
}

fn finish_switch() {
    let finished = {
        let mut sched = SCHED.lock();
        let finished = sched.finish_switch(arch::cpu_index());
        smp::kick(&sched, finished.kick);
        finished
    };
    if let Some(stack) = finished.free_stack {
        free_stack(stack);
    }
}

/// First Rust code of every spawned thread.
#[allow(improper_ctypes_definitions)] // called only by our own assembly; `fn` is one register
pub extern "C" fn thread_main(entry: fn(usize), arg: usize) -> ! {
    finish_switch();
    arch::enable_irqs();
    entry(arg);
    exit()
}

fn prepare(id: ThreadId, stack: usize, user: Option<UserThread>, entry: fn(usize), arg: usize) {
    let extra = &EXTRA[id.slot()];
    let (pid, space, devices, signals) = user
        .map_or((0, 0, DeviceList::NONE, signal::Inherited::NONE), |u| {
            (u.pid, u.space.as_raw(), u.devices, u.signals)
        });
    let mut ranges = devices.iter().flat_map(|d| d.ports);
    for packed in &extra.ports {
        let range = ranges.next().unwrap_or(PortRange::NONE);
        let value = u32::from(range.start) | u32::from(range.count) << 16;
        packed.store(value, Ordering::Relaxed);
    }
    extra
        .stack_top
        .store(stack + STACK_PAGES * PAGE_SIZE, Ordering::Relaxed);
    extra.pid.store(pid, Ordering::Relaxed);
    extra.space.store(space, Ordering::Relaxed);
    extra.ticks.store(0, Ordering::Relaxed);
    extra.doomed.store(false, Ordering::Relaxed);
    extra.signals.start(signals);
    *extra.foreign.lock() = Settings::NONE;
    // A timer of the thread that had this slot before does not ring here.
    SIGNAL_TIMERS.lock()[id.slot()] = None;
    // SAFETY: the thread in `id.slot()` is not runnable yet, so this CPU has exclusive access.
    unsafe {
        FPU_STATES[id.slot()]
            .0
            .get()
            .write(arch::fpu::FpuState::new())
    };
    // SAFETY: `stack` is a fresh page-aligned allocation owned by this thread.
    let sp = unsafe { arch::prepare_stack(stack + STACK_PAGES * PAGE_SIZE, entry, arg) };
    SAVED_SP[id.slot()].store(sp, Ordering::Relaxed);
}

/// Returns the lowest address of a new kernel stack. It is empty: nothing of the program that had
/// the memory before stays there. An emulator also learns that its code is gone. QEMU watches
/// every write to a page with code it has translated, which made the whole system ten times slower
/// when an old program's page became the stack of a busy thread.
fn alloc_stack() -> Option<usize> {
    let stack = phys_to_virt(pmm::alloc_contiguous(STACK_PAGES)?.as_usize());
    // SAFETY: the stack was just allocated, is `STACK_PAGES` long, and nothing else uses it.
    unsafe {
        (stack as *mut u8).write_bytes(0, STACK_PAGES * PAGE_SIZE);
        (stack as *mut usize).write(STACK_GUARD);
    }
    Some(stack)
}

/// Stops the system if the thread in `slot`, which is leaving its CPU, went past its stack:
/// what lies below it is damaged, and going on would fail somewhere else later.
fn check_guard(slot: usize) {
    let top = EXTRA[slot].stack_top.load(Ordering::Relaxed);
    if top == 0 {
        return; // the boot code and secondary CPUs keep their own stacks
    }
    let lowest = top - STACK_PAGES * PAGE_SIZE;
    // SAFETY: the thread's stack stays allocated until it exits and `finish_switch` frees it,
    // which happens only after this switch.
    let guard = unsafe { (lowest as *const usize).read_volatile() };
    assert!(
        guard == STACK_GUARD,
        "kernel stack of thread {slot} overflowed (pid {})",
        EXTRA[slot].pid.load(Ordering::Relaxed)
    );
}

fn free_stack(stack: usize) {
    let phys = stack - phys_to_virt(0);
    for page in 0..STACK_PAGES {
        pmm::free_frame(PhysAddr((phys + page * PAGE_SIZE) as u64)).expect("stack was allocated");
    }
}

/// Stack top for a CPU that has no thread yet. It is never freed.
pub fn alloc_boot_stack() -> Option<usize> {
    alloc_stack().map(|stack| stack + STACK_PAGES * PAGE_SIZE)
}
