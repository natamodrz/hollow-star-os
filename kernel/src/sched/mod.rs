//! Kernel threads: runs the decisions of `sched-core` on real CPUs.

use core::sync::atomic::{AtomicUsize, Ordering};

use hal_core::{PAGE_SIZE, PhysAddr};
use sched_core::{MAX_THREADS, Scheduler};
pub use sched_core::{Priority, ThreadId};

use crate::mem::{phys_to_virt, pmm};
use crate::sync::IrqSpinLock;
use crate::{arch, smp};

const STACK_PAGES: usize = 4;

static SCHED: IrqSpinLock<Scheduler> = IrqSpinLock::new(Scheduler::new());
/// Stack pointers of switched-out threads. Kept outside `SCHED` because `switch_context` writes
/// them after the lock is released.
static SAVED_SP: [AtomicUsize; MAX_THREADS] = [const { AtomicUsize::new(0) }; MAX_THREADS];

/// Turns the boot code into a thread and gives CPU 0 its idle thread. The boot thread only starts
/// and waits for others, so it has the lowest priority and cannot starve them.
pub fn init_boot_cpu() {
    let stack = alloc_stack().expect("memory for the idle thread");
    let mut sched = SCHED.lock();
    sched.adopt(0, Priority::IDLE).expect("empty thread table");
    let idle = sched.spawn_idle(0, stack).expect("empty thread table");
    prepare(idle, stack, |_| idle_loop(), 0);
}

/// Turns the start-up code of a secondary CPU into its idle thread.
pub fn init_secondary_cpu(cpu: usize) {
    SCHED
        .lock()
        .adopt_idle(cpu)
        .expect("thread table has room for idle threads");
}

/// Starts a kernel thread, restricted to CPU `affinity` if given. `None` if memory or thread
/// slots ran out.
pub fn spawn(
    priority: Priority,
    affinity: Option<usize>,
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
    prepare(id, stack, entry, arg);
    smp::kick(sched.kick_for(id));
    Some(id)
}

pub fn current() -> ThreadId {
    let sched = SCHED.lock();
    sched
        .current(arch::cpu_index())
        .expect("scheduler runs on this CPU")
}

/// Sleeps until [`wake`]. May return early, so callers re-check their condition in a loop.
pub fn block() {
    reschedule(|sched, cpu| sched.block(cpu), false);
}

/// Wakes a thread. A wakeup sent before the thread blocks is not lost.
pub fn wake(id: ThreadId) {
    let mut sched = SCHED.lock();
    smp::kick(sched.wake(id));
}

/// Lets other threads of the same or higher priority run.
pub fn yield_now() {
    reschedule(|_, _| true, true);
}

/// Priority inheritance: raises `id` to at least `to` until [`restore_priority`].
pub fn boost_priority(id: ThreadId, to: Priority) {
    let mut sched = SCHED.lock();
    smp::kick(sched.boost(id, to));
}

pub fn restore_priority(id: ThreadId) {
    SCHED.lock().restore(id);
}

pub fn exit() -> ! {
    reschedule(
        |sched, cpu| {
            sched.exit(cpu);
            true
        },
        false,
    );
    unreachable!("exited thread was resumed");
}

/// Timer tick of the calling CPU, from interrupt context.
pub fn on_tick() {
    reschedule(
        |sched, cpu| {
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
        arch::wait_for_interrupt();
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
            sched.schedule(cpu, yielding)
        } else {
            None
        }
    };
    if let Some(switch) = switch {
        let load = SAVED_SP[switch.to].load(Ordering::Relaxed);
        // SAFETY: interrupts are off. `to` was not on any CPU, so its saved stack pointer is
        // final, and no CPU resumes `from` before `finish_switch`.
        unsafe { arch::switch_context(SAVED_SP[switch.from].as_ptr(), load) };
        finish_switch();
    }
    arch::restore_flags(flags);
}

fn finish_switch() {
    let finished = {
        let mut sched = SCHED.lock();
        let finished = sched.finish_switch(arch::cpu_index());
        smp::kick(finished.kick);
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

fn prepare(id: ThreadId, stack: usize, entry: fn(usize), arg: usize) {
    // SAFETY: `stack` is a fresh page-aligned allocation owned by this thread.
    let sp = unsafe { arch::prepare_stack(stack + STACK_PAGES * PAGE_SIZE, entry, arg) };
    SAVED_SP[id.slot()].store(sp, Ordering::Relaxed);
}

/// Returns the lowest address of a new kernel stack.
fn alloc_stack() -> Option<usize> {
    pmm::alloc_contiguous(STACK_PAGES).map(|phys| phys_to_virt(phys.as_usize()))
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
