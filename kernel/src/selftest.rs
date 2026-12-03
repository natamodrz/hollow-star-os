//! Boot-time check that threads, preemption and priority inheritance work on this machine.
//! A failure panics or hangs, and the smoke test reports it.

use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use hal_core::MAX_CPUS;

use crate::mem::pmm;
use crate::sched::{self, Priority, ThreadId};
use crate::sync::IrqSpinLock;
use crate::{arch, smp};

static FINISHED: AtomicUsize = AtomicUsize::new(0);

/// Runs every check. Must be called from the boot thread.
pub fn run() {
    let free_frames = pmm::stats().free_frames;
    every_cpu_runs_threads();
    busy_threads_share_one_cpu();
    wakeups_between_cpus_are_not_lost();
    inheritance_beats_a_busy_thread();
    // Exited threads must give their stacks back.
    wait_until(|| pmm::stats().free_frames == free_frames);
}

fn spawn(priority: Priority, cpu: usize, entry: fn(usize), arg: usize) -> ThreadId {
    sched::spawn(priority, Some(cpu), entry, arg).expect("resources for a test thread")
}

fn wait_until(condition: impl Fn() -> bool) {
    while !condition() {
        sched::yield_now();
    }
}

fn wait_for_finished(count: usize) {
    wait_until(|| FINISHED.load(Ordering::Acquire) == count);
    FINISHED.store(0, Ordering::Release);
}

fn every_cpu_runs_threads() {
    static RAN_ON: [AtomicUsize; MAX_CPUS] = [const { AtomicUsize::new(usize::MAX) }; MAX_CPUS];

    for cpu in 0..smp::online() {
        let report = |cpu: usize| {
            RAN_ON[cpu].store(arch::cpu_index(), Ordering::Relaxed);
            FINISHED.fetch_add(1, Ordering::Release);
        };
        spawn(Priority::NORMAL, cpu, report, cpu);
    }
    wait_for_finished(smp::online());
    for (cpu, ran_on) in RAN_ON.iter().enumerate().take(smp::online()) {
        assert_eq!(
            ran_on.load(Ordering::Relaxed),
            cpu,
            "thread ran on the wrong CPU"
        );
    }
}

/// Two threads that never yield wait for each other, which only ends if the timer preempts them.
/// The first starts the second, because the boot thread gets no time on a single busy CPU.
fn busy_threads_share_one_cpu() {
    static STARTED: [AtomicBool; 2] = [const { AtomicBool::new(false) }; 2];

    fn meet(me: usize) {
        STARTED[me].store(true, Ordering::Release);
        if me == 0 {
            spawn(Priority::NORMAL, arch::cpu_index(), meet, 1);
        }
        while !STARTED[1 - me].load(Ordering::Acquire) {
            core::hint::spin_loop();
        }
        FINISHED.fetch_add(1, Ordering::Release);
    }
    spawn(Priority::NORMAL, smp::online() - 1, meet, 0);
    wait_for_finished(2);
}

/// Pairs of threads hand a turn back and forth, free to move between CPUs.
fn wakeups_between_cpus_are_not_lost() {
    const PAIRS: usize = 4;
    const ROUNDS: usize = 500;
    static IDS: [IrqSpinLock<Option<ThreadId>>; 2 * PAIRS] =
        [const { IrqSpinLock::new(None) }; 2 * PAIRS];
    static TURN: [AtomicUsize; PAIRS] = [const { AtomicUsize::new(0) }; PAIRS];

    for me in 0..2 * PAIRS {
        let play = |me: usize| {
            *IDS[me].lock() = Some(sched::current());
            let turn = &TURN[me / 2];
            for round in 0..ROUNDS {
                while turn.load(Ordering::Acquire) != 2 * round + me % 2 {
                    sched::block();
                }
                turn.fetch_add(1, Ordering::Release);
                let partner = *IDS[me ^ 1].lock();
                if let Some(partner) = partner {
                    sched::wake(partner);
                }
            }
            FINISHED.fetch_add(1, Ordering::Release);
        };
        sched::spawn(Priority::NORMAL, None, play, me).expect("resources for a test thread");
    }
    wait_for_finished(2 * PAIRS);
}

/// An urgent client needs a low-priority server while a normal thread hogs their CPU. Without
/// priority inheritance the server never runs.
fn inheritance_beats_a_busy_thread() {
    static CLIENT: IrqSpinLock<Option<ThreadId>> = IrqSpinLock::new(None);
    static SERVER: IrqSpinLock<Option<ThreadId>> = IrqSpinLock::new(None);
    static SERVED: AtomicBool = AtomicBool::new(false);

    let server = |_| {
        let client = loop {
            let client = *CLIENT.lock();
            match client {
                Some(client) => break client,
                None => sched::block(),
            }
        };
        SERVED.store(true, Ordering::Release);
        sched::restore_priority(sched::current());
        sched::wake(client);
        FINISHED.fetch_add(1, Ordering::Release);
    };
    fn client(_: usize) {
        let server = SERVER.lock().expect("server was started first");
        *CLIENT.lock() = Some(sched::current());
        sched::boost_priority(server, Priority::URGENT);
        sched::wake(server);
        while !SERVED.load(Ordering::Acquire) {
            sched::block();
        }
        FINISHED.fetch_add(1, Ordering::Release);
    }
    // The hog starts the client itself: on a single CPU nothing less important runs after it.
    let hog = |cpu| {
        spawn(Priority::URGENT, cpu, client, 0);
        while !SERVED.load(Ordering::Acquire) {
            core::hint::spin_loop();
        }
        FINISHED.fetch_add(1, Ordering::Release);
    };

    let cpu = smp::online() - 1;
    *SERVER.lock() = Some(spawn(Priority::LOW, cpu, server, 0));
    spawn(Priority::NORMAL, cpu, hog, cpu);
    wait_for_finished(3);
}
