//! POSIX threads (`pthread.h`) — 1:1 preemptive SMP kernel threads (`ThreadCreate` / `ThreadExit`
//! / `ThreadJoin` / `GetTid`), atomic mutexes, condition variables, rwlocks, `pthread_once`, and
//! thread-specific keys (`LGPL-2.1-or-later`).

use core::ffi::{c_int, c_uint, c_ulong, c_void};
use core::ptr::null_mut;
use core::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};

use crate::Global;

const MAX_THREADS: usize = 32;
const MAX_KEYS: usize = 32;
const STACK_PAGES: usize = 16; // 64 KiB per thread stack
const STACK_BYTES: usize = STACK_PAGES * 4096;

const EINVAL: c_int = 22;
const EAGAIN: c_int = 11;
const EBUSY: c_int = 16;
const EDEADLK: c_int = 35;
const ESRCH: c_int = 3;
const ENOMEM: c_int = 12;
const ETIMEDOUT: c_int = 110;

const PTHREAD_CREATE_DETACHED: c_int = 1;
const PTHREAD_MUTEX_RECURSIVE: c_int = 1;

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Empty,
    Running,
    Finished,
}

#[derive(Clone, Copy)]
struct Thread {
    state: State,
    id: c_ulong,
    entry: Option<unsafe extern "C" fn(*mut c_void) -> *mut c_void>,
    arg: *mut c_void,
    retval: *mut c_void,
    detached: bool,
    tls: [*mut c_void; MAX_KEYS],
}

impl Thread {
    const fn empty() -> Self {
        Self {
            state: State::Empty,
            id: 0,
            entry: None,
            arg: null_mut(),
            retval: null_mut(),
            detached: false,
            tls: [null_mut(); MAX_KEYS],
        }
    }
}

struct Scheduler {
    threads: [Thread; MAX_THREADS],
    key_used: [bool; MAX_KEYS],
    key_dtor: [Option<unsafe extern "C" fn(*mut c_void)>; MAX_KEYS],
}

impl Scheduler {
    const fn new() -> Self {
        let mut threads = [Thread::empty(); MAX_THREADS];
        threads[0].state = State::Running;
        Self {
            threads,
            key_used: [false; MAX_KEYS],
            key_dtor: [None; MAX_KEYS],
        }
    }

    fn current_slot(&mut self) -> usize {
        let tid = libdelta::gettid() as c_ulong;
        if self.threads[0].id == 0 {
            self.threads[0].id = libdelta::getpid() as c_ulong;
        }
        self.threads
            .iter()
            .position(|t| t.state != State::Empty && t.id == tid)
            .unwrap_or(0)
    }
}

static SCHED_LOCK: AtomicBool = AtomicBool::new(false);
static SCHED: Global<Scheduler> = Global::new(Scheduler::new());

struct Guard(&'static mut Scheduler);

impl core::ops::Deref for Guard {
    type Target = Scheduler;
    fn deref(&self) -> &Self::Target {
        self.0
    }
}

impl core::ops::DerefMut for Guard {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.0
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        SCHED_LOCK.store(false, Ordering::Release);
    }
}

fn lock_sched() -> Guard {
    while SCHED_LOCK
        .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        libdelta::yield_now();
    }
    // SAFETY: `SCHED_LOCK` guarantees exclusive access across all SMP threads.
    Guard(unsafe { &mut *SCHED.get() })
}

extern "C" fn thread_trampoline(slot: usize) -> ! {
    let tid = libdelta::gettid() as c_ulong;
    let (entry, arg) = {
        let mut s = lock_sched();
        s.threads[slot].id = tid;
        (s.threads[slot].entry, s.threads[slot].arg)
    };
    let ret = match entry {
        // SAFETY: `entry` and `arg` were provided by the caller of `pthread_create`.
        Some(f) => unsafe { f(arg) },
        None => null_mut(),
    };
    pthread_exit(ret);
    libdelta::thread_exit(ret as usize)
}

#[repr(C)]
pub struct PthreadAttr {
    detachstate: c_int,
    stacksize: usize,
}

#[repr(C)]
pub struct PthreadMutexAttr {
    kind: c_int,
}

#[repr(C)]
pub struct PthreadMutex {
    locked: c_int,
    kind: c_int,
    owner: c_ulong,
    count: c_int,
}

#[repr(C)]
pub struct PthreadCond {
    seq: c_uint,
}

#[repr(C)]
pub struct PthreadRwlock {
    readers: c_int,
    writer: c_int,
    owner: c_ulong,
}

#[repr(C)]
pub struct Timespec {
    tv_sec: i64,
    tv_nsec: isize,
}

/// # Safety
/// `thread` must be writable; `start_routine` must be a valid function pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pthread_create(
    thread: *mut c_ulong,
    attr: *const PthreadAttr,
    start_routine: Option<unsafe extern "C" fn(*mut c_void) -> *mut c_void>,
    arg: *mut c_void,
) -> c_int {
    if thread.is_null() || start_routine.is_none() {
        return EINVAL;
    }
    let detached = if attr.is_null() {
        false
    } else {
        // SAFETY: `attr` is non-null and readable.
        unsafe { (*attr).detachstate == PTHREAD_CREATE_DETACHED }
    };
    let Ok(base) = libdelta::vm_allocate(STACK_PAGES) else {
        return ENOMEM;
    };
    let top = ((base as usize) + STACK_BYTES) & !15usize;
    let slot = {
        let mut s = lock_sched();
        if s.threads[0].id == 0 {
            s.threads[0].id = libdelta::getpid() as c_ulong;
        }
        let Some(slot) = (1..MAX_THREADS).find(|&i| s.threads[i].state == State::Empty) else {
            return EAGAIN;
        };
        s.threads[slot] = Thread {
            state: State::Running,
            id: 0,
            entry: start_routine,
            arg,
            retval: null_mut(),
            detached,
            tls: [null_mut(); MAX_KEYS],
        };
        slot
    };
    // SAFETY: `top` is the aligned end of a freshly allocated `STACK_BYTES` stack, and
    // `thread_trampoline` always terminates via `libdelta::thread_exit`.
    let tid = match unsafe { libdelta::thread_create(thread_trampoline, top, slot) } {
        Ok(tid) => tid as c_ulong,
        Err(_) => {
            lock_sched().threads[slot] = Thread::empty();
            return EAGAIN;
        }
    };
    {
        let mut s = lock_sched();
        if s.threads[slot].state != State::Empty && s.threads[slot].id == 0 {
            s.threads[slot].id = tid;
        }
    }
    // SAFETY: `thread` is writable.
    unsafe { thread.write(tid) };
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn pthread_exit(retval: *mut c_void) {
    let tid = libdelta::gettid() as c_ulong;
    if tid == libdelta::getpid() as c_ulong {
        libdelta::exit(0);
    }
    // Run TLS destructors for this thread without holding `SCHED_LOCK`.
    for k in 0..MAX_KEYS {
        let (val, dtor) = {
            let mut s = lock_sched();
            let cur = s.current_slot();
            if cur == 0 || !s.key_used[k] {
                (null_mut(), None)
            } else {
                let v = s.threads[cur].tls[k];
                s.threads[cur].tls[k] = null_mut();
                (v, s.key_dtor[k])
            }
        };
        if !val.is_null()
            && let Some(dtor) = dtor
        {
            // SAFETY: destructor was registered via `pthread_key_create`.
            unsafe { dtor(val) };
        }
    }
    {
        let mut s = lock_sched();
        let cur = s.current_slot();
        if cur != 0 {
            s.threads[cur].retval = retval;
            s.threads[cur].state = if s.threads[cur].detached {
                State::Empty
            } else {
                State::Finished
            };
        }
    }
    libdelta::thread_exit(retval as usize);
}

/// # Safety
/// `retval` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pthread_join(thread: c_ulong, retval: *mut *mut c_void) -> c_int {
    if thread == pthread_self() {
        return EDEADLK;
    }
    {
        let s = lock_sched();
        let Some(idx) = s
            .threads
            .iter()
            .position(|t| t.state != State::Empty && t.id == thread)
        else {
            return ESRCH;
        };
        if s.threads[idx].detached {
            return EINVAL;
        }
    }
    let kernel_ret = match libdelta::thread_join(thread as usize) {
        Ok(v) => v as *mut c_void,
        Err(libdelta::delta_abi::errno::EDEADLK) => return EDEADLK,
        Err(libdelta::delta_abi::errno::ESRCH) => return ESRCH,
        Err(_) => return EINVAL,
    };
    let ret = {
        let mut s = lock_sched();
        if let Some(idx) = s
            .threads
            .iter()
            .position(|t| t.state != State::Empty && t.id == thread)
        {
            let r = s.threads[idx].retval;
            s.threads[idx] = Thread::empty();
            r
        } else {
            kernel_ret
        }
    };
    if !retval.is_null() {
        // SAFETY: `retval` is writable.
        unsafe { retval.write(ret) };
    }
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn pthread_detach(thread: c_ulong) -> c_int {
    let mut s = lock_sched();
    let Some(idx) = s
        .threads
        .iter()
        .position(|t| t.state != State::Empty && t.id == thread)
    else {
        return ESRCH;
    };
    if s.threads[idx].state == State::Finished {
        s.threads[idx] = Thread::empty();
    } else {
        s.threads[idx].detached = true;
    }
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn pthread_self() -> c_ulong {
    libdelta::gettid() as c_ulong
}

#[unsafe(no_mangle)]
pub extern "C" fn pthread_equal(a: c_ulong, b: c_ulong) -> c_int {
    c_int::from(a == b)
}

#[unsafe(no_mangle)]
pub extern "C" fn pthread_yield() -> c_int {
    crate::signal::check_soft_timers();
    libdelta::yield_now();
    0
}

/// # Safety
/// `attr` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pthread_attr_init(attr: *mut PthreadAttr) -> c_int {
    if attr.is_null() {
        return EINVAL;
    }
    // SAFETY: `attr` is writable.
    unsafe {
        attr.write(PthreadAttr {
            detachstate: 0,
            stacksize: STACK_BYTES,
        });
    }
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn pthread_attr_destroy(_attr: *mut PthreadAttr) -> c_int {
    0
}

/// # Safety
/// `attr` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pthread_attr_setdetachstate(
    attr: *mut PthreadAttr,
    detachstate: c_int,
) -> c_int {
    if attr.is_null() || (detachstate != 0 && detachstate != PTHREAD_CREATE_DETACHED) {
        return EINVAL;
    }
    // SAFETY: `attr` is writable.
    unsafe { (*attr).detachstate = detachstate };
    0
}

/// # Safety
/// `attr` must be readable and `detachstate` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pthread_attr_getdetachstate(
    attr: *const PthreadAttr,
    detachstate: *mut c_int,
) -> c_int {
    if attr.is_null() || detachstate.is_null() {
        return EINVAL;
    }
    // SAFETY: pointers are valid.
    unsafe { detachstate.write((*attr).detachstate) };
    0
}

/// # Safety
/// `attr` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pthread_mutexattr_init(attr: *mut PthreadMutexAttr) -> c_int {
    if attr.is_null() {
        return EINVAL;
    }
    // SAFETY: `attr` is writable.
    unsafe { attr.write(PthreadMutexAttr { kind: 0 }) };
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn pthread_mutexattr_destroy(_attr: *mut PthreadMutexAttr) -> c_int {
    0
}

/// # Safety
/// `attr` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pthread_mutexattr_settype(
    attr: *mut PthreadMutexAttr,
    kind: c_int,
) -> c_int {
    if attr.is_null() {
        return EINVAL;
    }
    // SAFETY: `attr` is writable.
    unsafe { (*attr).kind = kind };
    0
}

/// # Safety
/// `attr` is readable and `kind` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pthread_mutexattr_gettype(
    attr: *const PthreadMutexAttr,
    kind: *mut c_int,
) -> c_int {
    if attr.is_null() || kind.is_null() {
        return EINVAL;
    }
    // SAFETY: pointers are valid.
    unsafe { kind.write((*attr).kind) };
    0
}

/// # Safety
/// `mutex` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pthread_mutex_init(
    mutex: *mut PthreadMutex,
    attr: *const PthreadMutexAttr,
) -> c_int {
    if mutex.is_null() {
        return EINVAL;
    }
    // SAFETY: `attr` is null or readable.
    let kind = if attr.is_null() {
        0
    } else {
        unsafe { (*attr).kind }
    };
    // SAFETY: `mutex` is writable.
    unsafe {
        mutex.write(PthreadMutex {
            locked: 0,
            kind,
            owner: 0,
            count: 0,
        });
    }
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn pthread_mutex_destroy(_mutex: *mut PthreadMutex) -> c_int {
    0
}

/// # Safety
/// `mutex` must be valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pthread_mutex_trylock(mutex: *mut PthreadMutex) -> c_int {
    if mutex.is_null() {
        return EINVAL;
    }
    let me = pthread_self();
    // SAFETY: `mutex` is valid and `locked` is a properly aligned `i32` field.
    let locked = unsafe { AtomicI32::from_ptr(&raw mut (*mutex).locked) };
    if locked
        .compare_exchange(0, 1, Ordering::Acquire, Ordering::Relaxed)
        .is_ok()
    {
        // SAFETY: we hold the atomic lock exclusively.
        unsafe {
            (*mutex).owner = me;
            (*mutex).count = 1;
        }
        0
    } else {
        // SAFETY: `mutex` is valid; only the current owner can clear `owner` when `owner == me`.
        let recursive = unsafe {
            (*mutex).kind == PTHREAD_MUTEX_RECURSIVE
                && core::ptr::read_volatile(&(*mutex).owner) == me
        };
        if recursive {
            // SAFETY: we already hold this recursive mutex exclusively.
            unsafe { (*mutex).count += 1 };
            0
        } else {
            EBUSY
        }
    }
}

/// # Safety
/// `mutex` must be valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pthread_mutex_lock(mutex: *mut PthreadMutex) -> c_int {
    if mutex.is_null() {
        return EINVAL;
    }
    loop {
        // SAFETY: `mutex` is valid.
        match unsafe { pthread_mutex_trylock(mutex) } {
            0 => return 0,
            EBUSY => libdelta::yield_now(),
            err => return err,
        }
    }
}

/// # Safety
/// `mutex` must be valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pthread_mutex_unlock(mutex: *mut PthreadMutex) -> c_int {
    if mutex.is_null() {
        return EINVAL;
    }
    // SAFETY: `mutex` is valid and `locked` is a properly aligned `i32` field.
    let locked = unsafe { AtomicI32::from_ptr(&raw mut (*mutex).locked) };
    if locked.load(Ordering::Relaxed) == 0 {
        return EINVAL;
    }
    // SAFETY: caller holds the mutex.
    unsafe {
        if (*mutex).count > 1 {
            (*mutex).count -= 1;
        } else {
            (*mutex).owner = 0;
            (*mutex).count = 0;
            locked.store(0, Ordering::Release);
        }
    }
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn pthread_condattr_init(_attr: *mut c_void) -> c_int {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn pthread_condattr_destroy(_attr: *mut c_void) -> c_int {
    0
}

/// # Safety
/// `cond` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pthread_cond_init(cond: *mut PthreadCond, _attr: *const c_void) -> c_int {
    if cond.is_null() {
        return EINVAL;
    }
    // SAFETY: `cond` is writable.
    unsafe { cond.write(PthreadCond { seq: 0 }) };
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn pthread_cond_destroy(_cond: *mut PthreadCond) -> c_int {
    0
}

/// # Safety
/// `cond` and `mutex` must be valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pthread_cond_wait(
    cond: *mut PthreadCond,
    mutex: *mut PthreadMutex,
) -> c_int {
    if cond.is_null() || mutex.is_null() {
        return EINVAL;
    }
    // SAFETY: `cond` and `mutex` are valid.
    unsafe {
        let seq = AtomicU32::from_ptr(&raw mut (*cond).seq);
        let start = seq.load(Ordering::SeqCst);
        let _ = pthread_mutex_unlock(mutex);
        let mut rounds = 0;
        while seq.load(Ordering::SeqCst) == start {
            wait_a_little(&mut rounds);
        }
        let _ = pthread_mutex_lock(mutex);
    }
    0
}

/// One round of waiting for a condition variable: first it only gives the processor away, so a
/// quick signal is seen at once; after that it sleeps, so a long wait (a timer thread, a pool
/// of workers) does not keep a processor busy.
fn wait_a_little(rounds: &mut u32) {
    const YIELDS: u32 = 64;
    if *rounds < YIELDS {
        *rounds += 1;
        libdelta::yield_now();
    } else {
        libdelta::sleep_ms(1);
    }
}

/// # Safety
/// `cond`, `mutex`, and `abstime` must be valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pthread_cond_timedwait(
    cond: *mut PthreadCond,
    mutex: *mut PthreadMutex,
    abstime: *const Timespec,
) -> c_int {
    if cond.is_null() || mutex.is_null() || abstime.is_null() {
        return EINVAL;
    }
    // SAFETY: pointers are valid.
    let deadline_ms = unsafe {
        ((*abstime).tv_sec.max(0) as u64)
            .saturating_mul(1000)
            .saturating_add(((*abstime).tv_nsec.max(0) as u64) / 1_000_000)
    };
    // SAFETY: `cond` and `mutex` are valid.
    unsafe {
        let seq = AtomicU32::from_ptr(&raw mut (*cond).seq);
        let start = seq.load(Ordering::SeqCst);
        let _ = pthread_mutex_unlock(mutex);
        let mut rounds = 0;
        while seq.load(Ordering::SeqCst) == start {
            let now_ms = if deadline_ms >= 1_000_000_000_000 {
                crate::process::realtime_ms().max(0) as u64
            } else {
                libdelta::uptime_ms()
            };
            if now_ms >= deadline_ms {
                let _ = pthread_mutex_lock(mutex);
                return ETIMEDOUT;
            }
            wait_a_little(&mut rounds);
        }
        let _ = pthread_mutex_lock(mutex);
    }
    0
}

/// # Safety
/// `cond` must be valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pthread_cond_signal(cond: *mut PthreadCond) -> c_int {
    if cond.is_null() {
        return EINVAL;
    }
    // SAFETY: `cond` is valid.
    unsafe {
        AtomicU32::from_ptr(&raw mut (*cond).seq).fetch_add(1, Ordering::SeqCst);
    }
    0
}

/// # Safety
/// `cond` must be valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pthread_cond_broadcast(cond: *mut PthreadCond) -> c_int {
    // SAFETY: delegates to `pthread_cond_signal`.
    unsafe { pthread_cond_signal(cond) }
}

#[unsafe(no_mangle)]
pub extern "C" fn pthread_rwlockattr_init(_attr: *mut c_void) -> c_int {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn pthread_rwlockattr_destroy(_attr: *mut c_void) -> c_int {
    0
}

/// # Safety
/// `rwlock` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pthread_rwlock_init(
    rwlock: *mut PthreadRwlock,
    _attr: *const c_void,
) -> c_int {
    if rwlock.is_null() {
        return EINVAL;
    }
    // SAFETY: `rwlock` is writable.
    unsafe {
        rwlock.write(PthreadRwlock {
            readers: 0,
            writer: 0,
            owner: 0,
        });
    }
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn pthread_rwlock_destroy(_rwlock: *mut PthreadRwlock) -> c_int {
    0
}

/// # Safety
/// `rwlock` must be valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pthread_rwlock_tryrdlock(rwlock: *mut PthreadRwlock) -> c_int {
    if rwlock.is_null() {
        return EINVAL;
    }
    let _g = lock_sched();
    // SAFETY: `rwlock` is valid and guarded by `_g`.
    let rw = unsafe { &mut *rwlock };
    if rw.writer == 0 {
        rw.readers += 1;
        0
    } else {
        EBUSY
    }
}

/// # Safety
/// `rwlock` must be valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pthread_rwlock_rdlock(rwlock: *mut PthreadRwlock) -> c_int {
    loop {
        // SAFETY: `rwlock` is valid.
        match unsafe { pthread_rwlock_tryrdlock(rwlock) } {
            0 => return 0,
            EBUSY => libdelta::yield_now(),
            err => return err,
        }
    }
}

/// # Safety
/// `rwlock` must be valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pthread_rwlock_trywrlock(rwlock: *mut PthreadRwlock) -> c_int {
    if rwlock.is_null() {
        return EINVAL;
    }
    let me = pthread_self();
    let _g = lock_sched();
    // SAFETY: `rwlock` is valid and guarded by `_g`.
    let rw = unsafe { &mut *rwlock };
    if rw.writer == 0 && rw.readers == 0 {
        rw.writer = 1;
        rw.owner = me;
        0
    } else {
        EBUSY
    }
}

/// # Safety
/// `rwlock` must be valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pthread_rwlock_wrlock(rwlock: *mut PthreadRwlock) -> c_int {
    loop {
        // SAFETY: `rwlock` is valid.
        match unsafe { pthread_rwlock_trywrlock(rwlock) } {
            0 => return 0,
            EBUSY => libdelta::yield_now(),
            err => return err,
        }
    }
}

/// # Safety
/// `rwlock` must be valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pthread_rwlock_unlock(rwlock: *mut PthreadRwlock) -> c_int {
    if rwlock.is_null() {
        return EINVAL;
    }
    let _g = lock_sched();
    // SAFETY: `rwlock` is valid and guarded by `_g`.
    let rw = unsafe { &mut *rwlock };
    if rw.writer != 0 {
        rw.writer = 0;
        rw.owner = 0;
    } else if rw.readers > 0 {
        rw.readers -= 1;
    }
    0
}

/// # Safety
/// `once_control` must be valid and `init_routine` callable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pthread_once(
    once_control: *mut c_int,
    init_routine: Option<unsafe extern "C" fn()>,
) -> c_int {
    if once_control.is_null() {
        return EINVAL;
    }
    // SAFETY: `once_control` is a valid, aligned `i32`.
    let state = unsafe { AtomicI32::from_ptr(once_control) };
    if state.load(Ordering::Acquire) == 2 {
        return 0;
    }
    if state
        .compare_exchange(0, 1, Ordering::Acquire, Ordering::Acquire)
        .is_ok()
    {
        if let Some(f) = init_routine {
            // SAFETY: caller supplied a valid initialization callback.
            unsafe { f() };
        }
        state.store(2, Ordering::Release);
    } else {
        while state.load(Ordering::Acquire) != 2 {
            libdelta::yield_now();
        }
    }
    0
}

/// # Safety
/// `key` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pthread_key_create(
    key: *mut c_uint,
    destructor: Option<unsafe extern "C" fn(*mut c_void)>,
) -> c_int {
    if key.is_null() {
        return EINVAL;
    }
    let mut s = lock_sched();
    let Some(idx) = (0..MAX_KEYS).find(|&i| !s.key_used[i]) else {
        return EAGAIN;
    };
    s.key_used[idx] = true;
    s.key_dtor[idx] = destructor;
    // SAFETY: `key` is writable.
    unsafe { key.write(idx as c_uint) };
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn pthread_key_delete(key: c_uint) -> c_int {
    let idx = key as usize;
    let mut s = lock_sched();
    if idx >= MAX_KEYS || !s.key_used[idx] {
        return EINVAL;
    }
    s.key_used[idx] = false;
    s.key_dtor[idx] = None;
    for t in &mut s.threads {
        t.tls[idx] = null_mut();
    }
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn pthread_getspecific(key: c_uint) -> *mut c_void {
    let idx = key as usize;
    let mut s = lock_sched();
    if idx >= MAX_KEYS || !s.key_used[idx] {
        return null_mut();
    }
    let cur = s.current_slot();
    s.threads[cur].tls[idx]
}

#[unsafe(no_mangle)]
pub extern "C" fn pthread_setspecific(key: c_uint, value: *const c_void) -> c_int {
    let idx = key as usize;
    let mut s = lock_sched();
    if idx >= MAX_KEYS || !s.key_used[idx] {
        return EINVAL;
    }
    let cur = s.current_slot();
    s.threads[cur].tls[idx] = value.cast_mut();
    0
}
