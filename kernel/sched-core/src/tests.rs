use super::*;

/// Scheduler with `cpus` idle CPUs.
fn idle_system(cpus: usize) -> Scheduler {
    let mut s = Scheduler::new();
    for cpu in 0..cpus {
        s.adopt_idle(cpu).unwrap();
    }
    s
}

/// Reschedules `cpu` as the kernel does and returns the thread now running.
fn run(s: &mut Scheduler, cpu: usize, yielding: bool) -> ThreadId {
    if s.schedule(cpu, yielding).is_some() {
        s.finish_switch(cpu);
    }
    s.current(cpu).unwrap()
}

#[test]
fn thread_ids_fit_in_one_number() {
    for (slot, generation) in [(0, 0), (3, 7), (MAX_THREADS - 1, u32::MAX)] {
        let id = ThreadId { slot, generation };
        assert_eq!(ThreadId::from_raw(id.as_raw()), id);
        assert_ne!(id.as_raw(), u64::MAX);
    }
}

#[test]
fn higher_priority_preempts_and_lower_waits() {
    let mut s = idle_system(1);
    let low = s.spawn(Priority::LOW, None, 0).unwrap();
    assert_eq!(run(&mut s, 0, false), low);
    let audio = s.spawn(Priority::AUDIO, None, 0).unwrap();
    assert_eq!(run(&mut s, 0, false), audio);
    for _ in 0..1000 {
        s.tick(0);
        assert_eq!(
            run(&mut s, 0, true),
            audio,
            "real-time threads are never timed out"
        );
    }
}

#[test]
fn equal_priorities_take_turns_when_the_quantum_ends() {
    let mut s = idle_system(1);
    let a = s.spawn(Priority::NORMAL, None, 0).unwrap();
    let b = s.spawn(Priority::NORMAL, None, 0).unwrap();
    assert_eq!(run(&mut s, 0, false), a);
    let mut order = Vec::new();
    for _ in 0..12 {
        s.tick(0);
        order.push(run(&mut s, 0, false));
    }
    assert_eq!(order, [a, a, a, b, b, b, b, a, a, a, a, b]);
    assert_eq!(
        run(&mut s, 0, true),
        a,
        "yield does not wait for the quantum"
    );
}

/// A thread that asks a server again and again, and one that never stops.
fn client_server_and_hog(s: &mut Scheduler) -> [ThreadId; 3] {
    [(); 3].map(|()| s.spawn(Priority::NORMAL, None, 0).unwrap())
}

/// The running thread wakes `other` and sleeps. Returns the thread that runs then.
fn hand_over(s: &mut Scheduler, other: ThreadId) -> ThreadId {
    s.wake(other);
    assert!(s.block(0));
    run(s, 0, false)
}

#[test]
fn requests_do_not_wait_for_the_turn_of_a_busy_thread() {
    let mut s = idle_system(1);
    let [client, server, _hog] = client_server_and_hog(&mut s);
    assert_eq!(run(&mut s, 0, false), client);
    assert!(s.block(0));
    assert_eq!(run(&mut s, 0, false), server);
    for _ in 0..100 {
        assert_eq!(hand_over(&mut s, client), client);
        assert_eq!(hand_over(&mut s, server), server);
    }
}

#[test]
fn threads_that_wake_each_other_leave_the_busy_one_its_turns() {
    let mut s = idle_system(1);
    let [client, server, hog] = client_server_and_hog(&mut s);
    run(&mut s, 0, false);
    assert!(s.block(0));
    run(&mut s, 0, false);
    let mut ticks = [0; 2];
    for _ in 0..1200 {
        s.tick(0);
        let now = run(&mut s, 0, false);
        ticks[usize::from(now == hog)] += 1;
        if now == hog {
            continue;
        }
        let other = if now == client { server } else { client };
        // The priority of a server changes with every request, which gives it no new ticks.
        s.boost(other, Priority::DISPLAY);
        s.wake(other);
        assert!(s.block(0));
        run(&mut s, 0, false);
        s.restore(other);
    }
    // Two threads against one, so the busy one gets about a third.
    assert!(ticks[1] >= 300, "{ticks:?}");
    assert!(ticks[0] >= 300, "{ticks:?}");
}

#[test]
fn a_thread_that_used_its_turn_up_waits_behind_the_others() {
    let mut s = idle_system(1);
    let a = s.spawn(Priority::NORMAL, None, 0).unwrap();
    let b = s.spawn(Priority::NORMAL, None, 0).unwrap();
    let c = s.spawn(Priority::NORMAL, None, 0).unwrap();
    assert_eq!(run(&mut s, 0, false), a);
    for _ in 0..4 {
        s.tick(0);
    }
    assert!(s.block(0));
    assert_eq!(run(&mut s, 0, false), b);
    s.wake(a);
    assert_eq!(run(&mut s, 0, true), c);
}

#[test]
fn wakeup_before_block_is_not_lost() {
    let mut s = idle_system(1);
    let t = s.spawn(Priority::NORMAL, None, 0).unwrap();
    run(&mut s, 0, false);
    s.wake(t);
    assert!(!s.block(0));
    assert!(s.block(0));
    assert_ne!(run(&mut s, 0, false), t);
    assert_eq!(s.wake(t), Some(0));
    assert_eq!(run(&mut s, 0, false), t);
}

#[test]
fn thread_cannot_resume_elsewhere_until_its_switch_finishes() {
    let mut s = idle_system(2);
    let t = s.spawn(Priority::NORMAL, None, 0).unwrap();
    run(&mut s, 0, false);
    assert!(s.block(0));
    s.schedule(0, false).unwrap();
    assert_eq!(s.wake(t), None, "CPU 0 still uses the stack");
    assert_eq!(s.schedule(1, false), None);
    let kick = s.finish_switch(0).kick.unwrap();
    assert_eq!(run(&mut s, kick, false), t);
}

#[test]
fn new_work_goes_to_an_idle_then_to_the_least_important_cpu() {
    let mut s = idle_system(2);
    let a = s.spawn(Priority::NORMAL, None, 0).unwrap();
    assert_eq!(s.kick_for(a), Some(0));
    run(&mut s, 0, false);
    let b = s.spawn(Priority::LOW, None, 0).unwrap();
    assert_eq!(s.kick_for(b), Some(1));
    run(&mut s, 1, false);
    let c = s.spawn(Priority::URGENT, None, 0).unwrap();
    assert_eq!(s.kick_for(c), Some(1));
    let d = s.spawn(Priority::LOW, None, 0).unwrap();
    assert_eq!(s.kick_for(d), None);
    let pinned = s.spawn(Priority::URGENT, Some(0), 0).unwrap();
    assert_eq!(s.kick_for(pinned), Some(0));
}

#[test]
fn priority_inheritance_lets_the_server_pass_the_hog() {
    let mut s = idle_system(1);
    let server = s.spawn(Priority::LOW, None, 0).unwrap();
    let hog = s.spawn(Priority::NORMAL, None, 0).unwrap();
    assert_eq!(run(&mut s, 0, false), hog);
    assert_eq!(s.boost(server, Priority::URGENT), Some(0));
    assert_eq!(run(&mut s, 0, false), server);
    s.restore(server);
    assert_eq!(run(&mut s, 0, false), hog);
}

#[test]
fn exit_frees_the_stack_and_invalidates_the_handle() {
    let mut s = idle_system(1);
    let t = s.spawn(Priority::NORMAL, None, 0x1000).unwrap();
    run(&mut s, 0, false);
    s.exit(0);
    s.schedule(0, false).unwrap();
    assert_eq!(s.finish_switch(0).free_stack, Some(0x1000));
    let reused = s.spawn(Priority::NORMAL, None, 0x2000).unwrap();
    assert_eq!(reused.slot(), t.slot());
    assert_eq!(s.wake(t), None);
    run(&mut s, 0, false);
    assert!(s.block(0), "the stale handle left no wakeup behind");
}

#[test]
fn full_table_is_reported() {
    let mut s = idle_system(1);
    while s.spawn(Priority::LOW, None, 0).is_some() {}
    assert_eq!(run(&mut s, 0, false).slot(), 1);
}
