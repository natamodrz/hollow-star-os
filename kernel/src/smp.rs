//! Secondary CPU start-up, cross-CPU rescheduling and page table changes that all CPUs must see.

use core::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

use hal_core::{CpuTopology, LocalIrq, MAX_CPUS};
use sched_core::Scheduler;

use crate::arch::ap_boot;
use crate::arch::paging::Space;
use crate::{arch, board, irq, sched};

/// Ticks to wait for a CPU to come up before giving up on it.
const START_TIMEOUT_TICKS: u64 = 20;
const CALIBRATION_TICKS: u64 = 5;
/// How long a CPU without work looks for some before it sleeps: 50 to 100 microseconds. Most
/// answers of the servers take less.
const LOOK_CYCLES: u64 = 150_000;

/// Hardware IDs by CPU number, for interrupts between CPUs.
static HW_IDS: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];
static ONLINE: AtomicUsize = AtomicUsize::new(1);
static TIMER_PERIOD: AtomicU32 = AtomicU32::new(0);

/// How an idle CPU hears of work.
struct Idle {
    /// It had work since it looked for some without success. Else it sleeps at once, so that a quiet
    /// system uses no power for looking.
    was_busy: AtomicBool,
    /// It looks at `called`, as long as it runs its idle thread.
    looks: AtomicBool,
    called: AtomicBool,
}

static IDLE: [Idle; MAX_CPUS] = [const {
    Idle {
        was_busy: AtomicBool::new(false),
        looks: AtomicBool::new(false),
        called: AtomicBool::new(false),
    }
}; MAX_CPUS];

/// Number of running CPUs. Their numbers are `0..online()`.
pub fn online() -> usize {
    ONLINE.load(Ordering::Acquire)
}

/// Starts all CPUs in `cpus`. Needs the scheduler and the running 100 Hz board timer.
pub fn start(cpus: &CpuTopology) {
    let Some(virt) = cpus.local_irq_phys.and_then(arch::map_device_page) else {
        return;
    };
    // SAFETY: `map_device_page` returned a permanent uncached mapping of that page.
    unsafe { board::set_local_irq_base(virt) };
    let Some(local) = board::local_irq() else {
        return;
    };
    HW_IDS[0].store(cpus.hw_ids()[0], Ordering::Relaxed);
    local.init_cpu(true);

    wait_ticks(1);
    local.calibration_start();
    wait_ticks(CALIBRATION_TICKS);
    let period = local.calibration_elapsed() / CALIBRATION_TICKS as u32;
    TIMER_PERIOD.store(period.max(1), Ordering::Relaxed);

    ap_boot::install_trampoline(arch::control_regs());
    for &hw_id in &cpus.hw_ids()[1..] {
        // A CPU that fails to start leaves no gap in the numbering.
        let cpu = online();
        let Some(stack_top) = sched::alloc_boot_stack() else {
            return;
        };
        HW_IDS[cpu].store(hw_id, Ordering::Relaxed);
        ap_boot::set_target(cpu, stack_top);
        if !start_one(&local, hw_id, cpu) {
            // Park it, so that a late start cannot use the next CPU's stack.
            with_irqs_off(|| local.reset_cpu(hw_id));
        }
    }
}

fn start_one(local: &impl LocalIrq, hw_id: u32, cpu: usize) -> bool {
    with_irqs_off(|| local.reset_cpu(hw_id));
    wait_ticks(2);
    // Intel asks for a second start request; a CPU that is already running ignores it.
    for _ in 0..2 {
        with_irqs_off(|| local.start_cpu(hw_id, ap_boot::TRAMPOLINE_PHYS));
        let deadline = irq::timer_ticks() + START_TIMEOUT_TICKS / 2;
        while irq::timer_ticks() < deadline {
            if online() > cpu {
                return true;
            }
            core::hint::spin_loop();
        }
    }
    false
}

/// First Rust code of a secondary CPU.
pub extern "C" fn ap_main(cpu: usize) -> ! {
    arch::init_secondary_tables(cpu);
    arch::fpu::init_cpu();
    arch::paging::init_memory_types();
    sched::init_secondary_cpu(cpu);
    if let Some(local) = board::local_irq() {
        local.init_cpu(false);
        local.start_timer(
            irq::VECTOR_LOCAL_TIMER,
            TIMER_PERIOD.load(Ordering::Relaxed),
        );
    }
    ONLINE.store(cpu + 1, Ordering::Release);
    arch::enable_irqs();
    sched::idle_loop()
}

/// Makes `cpu` reschedule as soon as it accepts interrupts. Call with interrupts disabled and the
/// scheduler locked. Without a per-CPU interrupt controller, the next timer tick does it.
///
/// Two programs that wait for each other on two CPUs, such as one that uses files and the file
/// server, would need two interrupts for each request. In virtual machines each takes longer than
/// the request itself, so a CPU that looks for work just finds a mark.
pub fn kick(sched: &Scheduler, cpu: Option<usize>) {
    let Some(cpu) = cpu else {
        return;
    };
    if sched.is_idle(cpu) {
        let idle = &IDLE[cpu];
        // The CPU does the opposite: it stops looking, then checks for a call. In this order one
        // of the two always sees the other.
        idle.called.store(true, Ordering::SeqCst);
        if idle.looks.load(Ordering::SeqCst) {
            return;
        }
    }
    if let Some(local) = board::local_irq() {
        local.send_ipi(HW_IDS[cpu].load(Ordering::Relaxed), irq::VECTOR_RESCHEDULE);
    }
}

/// How often a CPU was asked to forget what it knows of page tables, and up to which request it has.
struct Flush {
    wanted: AtomicU32,
    done: AtomicU32,
}

static FLUSH: [Flush; MAX_CPUS] = [const {
    Flush {
        wanted: AtomicU32::new(0),
        done: AtomicU32::new(0),
    }
}; MAX_CPUS];

/// Has all other CPUs that run a thread in `space` forget their old page table entries, and waits
/// until they have. A CPU that comes to the space later has none of them.
///
/// No lock may be held: the others could be waiting for it with interrupts off.
pub fn flush_others(space: Space) {
    let Some(local) = board::local_irq().filter(|_| online() > 1) else {
        return;
    };
    let mut waits: [Option<u32>; MAX_CPUS] = [None; MAX_CPUS];
    sched::for_other_cpus_in(space, |cpu| {
        waits[cpu] = Some(
            FLUSH[cpu]
                .wanted
                .fetch_add(1, Ordering::SeqCst)
                .wrapping_add(1),
        );
        local.send_ipi(HW_IDS[cpu].load(Ordering::Relaxed), irq::VECTOR_RESCHEDULE);
    });
    for (flush, wait) in FLUSH.iter().zip(waits) {
        let Some(request) = wait else { continue };
        while (flush.done.load(Ordering::SeqCst).wrapping_sub(request) as i32) < 0 {
            // The other one may be waiting for this CPU, with interrupts off in both.
            with_irqs_off(answer_flush);
            core::hint::spin_loop();
        }
    }
}

/// Does what [`flush_others`] asks of the calling CPU. Interrupts are off.
pub fn answer_flush() {
    let flush = &FLUSH[arch::cpu_index()];
    let wanted = flush.wanted.load(Ordering::SeqCst);
    if flush.done.load(Ordering::Relaxed) != wanted {
        arch::flush_tlb();
        flush.done.store(wanted, Ordering::SeqCst);
    }
}

/// Another thread begins to run on this CPU.
pub fn switched(cpu: usize) {
    IDLE[cpu].was_busy.store(true, Ordering::Relaxed);
}

/// For the idle thread: looks for work for a short time. Returns whether there may be some; if not,
/// an interrupt tells.
pub fn look_for_work() -> bool {
    let idle = &IDLE[arch::cpu_index()];
    // Without other CPUs only interrupts bring work.
    if online() > 1 && idle.was_busy.load(Ordering::Relaxed) {
        idle.looks.store(true, Ordering::SeqCst);
        let start = arch::cycles();
        while !idle.called.load(Ordering::Relaxed) {
            if arch::cycles().wrapping_sub(start) > LOOK_CYCLES {
                idle.was_busy.store(false, Ordering::Relaxed);
                break;
            }
            core::hint::spin_loop();
        }
        idle.looks.store(false, Ordering::SeqCst);
    }
    idle.called.swap(false, Ordering::SeqCst)
}

/// Stops all other CPUs for good, whatever they do. They come to the panic handler, which lets
/// only the first one write.
pub fn stop_others() {
    let Some(local) = board::local_irq() else {
        return;
    };
    let me = arch::cpu_index();
    for cpu in (0..online()).filter(|cpu| *cpu != me) {
        local.interrupt_always(HW_IDS[cpu].load(Ordering::Relaxed));
    }
}

/// Keeps an interrupt handler's own [`kick`] out of a half-written command.
fn with_irqs_off(action: impl FnOnce()) {
    let flags = arch::save_flags_disable_irqs();
    action();
    arch::restore_flags(flags);
}

fn wait_ticks(ticks: u64) {
    let end = irq::timer_ticks() + ticks;
    while irq::timer_ticks() < end {
        core::hint::spin_loop();
    }
}
