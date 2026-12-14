//! POSIX threads (`pthread.h`) — cooperative M:1 user-space threads, mutexes, condition
//! variables, rwlocks, `pthread_once`, and thread-specific keys (`LGPL-2.1-or-later`).

use core::ffi::{c_int, c_uint, c_ulong, c_void};
use core::ptr::null_mut;

use crate::Global;

const MAX_THREADS: usize = 16;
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
    Ready,
    Running,
    Finished,
}

#[derive(Clone, Copy)]
struct Thread {
    state: State,
    id: c_ulong,
    sp: usize,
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
            sp: 0,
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
    current: usize,
    next_id: c_ulong,
    key_used: [bool; MAX_KEYS],
    key_dtor: [Option<unsafe extern "C" fn(*mut c_void)>; MAX_KEYS],
}

impl Scheduler {
    const fn new() -> Self {
        let mut threads = [Thread::empty(); MAX_THREADS];
        threads[0].state = State::Running;
        threads[0].id = 1;
        Self {
            threads,
            current: 0,
            next_id: 2,
            key_used: [false; MAX_KEYS],
            key_dtor: [None; MAX_KEYS],
        }
    }
}

static SCHED: Global<Scheduler> = Global::new(Scheduler::new());

fn sched() -> &'static mut Scheduler {
    // SAFETY: cooperative M:1 threading; only one thread executes at a time.
    unsafe { &mut *SCHED.get() }
}

#[cfg(all(target_os = "none", target_arch = "x86_64"))]
#[unsafe(naked)]
unsafe extern "C" fn switch_ctx(_old_sp: *mut usize, _new_sp: usize) {
    core::arch::naked_asm!(
        "push rbx",
        "push rbp",
        "push r12",
        "push r13",
        "push r14",
        "push r15",
        "mov [rdi], rsp",
        "mov rsp, rsi",
        "pop r15",
        "pop r14",
        "pop r13",
        "pop r12",
        "pop rbp",
        "pop rbx",
        "ret",
    );
}

#[cfg(all(target_os = "none", target_arch = "x86"))]
#[unsafe(naked)]
unsafe extern "C" fn switch_ctx(_old_sp: *mut usize, _new_sp: usize) {
    core::arch::naked_asm!(
        "mov eax, [esp + 4]",
        "mov edx, [esp + 8]",
        "push ebx",
        "push ebp",
        "push esi",
        "push edi",
        "mov [eax], esp",
        "mov esp, edx",
        "pop edi",
        "pop esi",
        "pop ebp",
        "pop ebx",
        "ret",
    );
}

#[cfg(not(target_os = "none"))]
unsafe extern "C" fn switch_ctx(_old_sp: *mut usize, _new_sp: usize) {}

extern "C" fn thread_trampoline() -> ! {
    let (entry, arg) = {
        let s = sched();
        let t = s.threads[s.current];
        (t.entry, t.arg)
    };
    let ret = if let Some(f) = entry {
        // SAFETY: `entry` and `arg` were supplied by the caller of `pthread_create`.
        unsafe { f(arg) }
    } else {
        null_mut()
    };
    pthread_exit(ret);
    loop {
        libdelta::yield_now();
    }
}

fn schedule_next() {
    crate::signal::check_soft_timers();
    let s = sched();
    let cur = s.current;
    let mut next = None;
    for offset in 1..MAX_THREADS {
        let idx = (cur + offset) % MAX_THREADS;
        if s.threads[idx].state == State::Ready {
            next = Some(idx);
            break;
        }
    }
    let Some(next_idx) = next else {
        libdelta::yield_now();
        return;
    };
    if s.threads[cur].state == State::Running {
        s.threads[cur].state = State::Ready;
    }
    s.threads[next_idx].state = State::Running;
    s.current = next_idx;
    let old_sp = &raw mut s.threads[cur].sp;
    let new_sp = s.threads[next_idx].sp;
    // SAFETY: both `old_sp` and `new_sp` refer to valid cooperative thread stacks.
    unsafe { switch_ctx(old_sp, new_sp) };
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
    let s = sched();
    let Some(slot) = (1..MAX_THREADS).find(|&i| s.threads[i].state == State::Empty) else {
        return EAGAIN;
    };
    let Ok(base) = libdelta::vm_allocate(STACK_PAGES) else {
        return ENOMEM;
    };
    let top = ((base as usize) + STACK_BYTES) & !15usize;
    let initial_sp = {
        #[cfg(target_arch = "x86_64")]
        {
            // SAFETY: `base..base + STACK_BYTES` is freshly allocated writable stack memory.
            unsafe {
                ((top - 8) as *mut usize).write(0);
                ((top - 16) as *mut usize).write(thread_trampoline as *const () as usize);
                for k in 3..=8 {
                    ((top - k * 8) as *mut usize).write(0);
                }
            }
            top - 64
        }
        #[cfg(not(target_arch = "x86_64"))]
        {
            // SAFETY: `base..base + STACK_BYTES` is freshly allocated writable stack memory.
            unsafe {
                ((top - 16) as *mut usize).write(thread_trampoline as *const () as usize);
                for k in 5..=8 {
                    ((top - k * 4) as *mut usize).write(0);
                }
            }
            top - 32
        }
    };
    let id = s.next_id;
    s.next_id += 1;
    s.threads[slot] = Thread {
        state: State::Ready,
        id,
        sp: initial_sp,
        entry: start_routine,
        arg,
        retval: null_mut(),
        detached,
        tls: [null_mut(); MAX_KEYS],
    };
    // SAFETY: `thread` is writable.
    unsafe { thread.write(id) };
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn pthread_exit(retval: *mut c_void) {
    let s = sched();
    let cur = s.current;
    if cur == 0 {
        libdelta::exit(0);
    }
    // Run TLS destructors for this thread.
    for k in 0..MAX_KEYS {
        if s.key_used[k] {
            let val = s.threads[cur].tls[k];
            s.threads[cur].tls[k] = null_mut();
            if !val.is_null()
                && let Some(dtor) = s.key_dtor[k]
            {
                // SAFETY: destructor was registered via `pthread_key_create`.
                unsafe { dtor(val) };
            }
        }
    }
    let s = sched();
    s.threads[cur].retval = retval;
    s.threads[cur].state = if s.threads[cur].detached {
        State::Empty
    } else {
        State::Finished
    };
    schedule_next();
}

/// # Safety
/// `retval` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pthread_join(thread: c_ulong, retval: *mut *mut c_void) -> c_int {
    if thread == pthread_self() {
        return EDEADLK;
    }
    loop {
        let s = sched();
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
        if s.threads[idx].state == State::Finished {
            let ret = s.threads[idx].retval;
            s.threads[idx] = Thread::empty();
            if !retval.is_null() {
                // SAFETY: `retval` is writable.
                unsafe { retval.write(ret) };
            }
            return 0;
        }
        schedule_next();
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn pthread_detach(thread: c_ulong) -> c_int {
    let s = sched();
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
    let s = sched();
    s.threads[s.current].id
}

#[unsafe(no_mangle)]
pub extern "C" fn pthread_equal(a: c_ulong, b: c_ulong) -> c_int {
    c_int::from(a == b)
}

#[unsafe(no_mangle)]
pub extern "C" fn pthread_yield() -> c_int {
    schedule_next();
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
    // SAFETY: `mutex` is valid; cooperative M:1 execution.
    let m = unsafe { &mut *mutex };
    if m.locked == 0 {
        m.locked = 1;
        m.owner = me;
        m.count = 1;
        0
    } else if m.owner == me && m.kind == PTHREAD_MUTEX_RECURSIVE {
        m.count += 1;
        0
    } else {
        EBUSY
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
            EBUSY => schedule_next(),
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
    // SAFETY: `mutex` is valid.
    let m = unsafe { &mut *mutex };
    if m.locked == 0 {
        return EINVAL;
    }
    if m.count > 1 {
        m.count -= 1;
    } else {
        m.locked = 0;
        m.owner = 0;
        m.count = 0;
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
        let start = core::ptr::read_volatile(&(*cond).seq);
        let _ = pthread_mutex_unlock(mutex);
        while core::ptr::read_volatile(&(*cond).seq) == start {
            schedule_next();
        }
        let _ = pthread_mutex_lock(mutex);
    }
    0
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
        let start = core::ptr::read_volatile(&(*cond).seq);
        let _ = pthread_mutex_unlock(mutex);
        while core::ptr::read_volatile(&(*cond).seq) == start {
            if libdelta::uptime_ms() >= deadline_ms {
                let _ = pthread_mutex_lock(mutex);
                return ETIMEDOUT;
            }
            schedule_next();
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
    unsafe { (*cond).seq = (*cond).seq.wrapping_add(1) };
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
    // SAFETY: `rwlock` is valid.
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
            EBUSY => schedule_next(),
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
    // SAFETY: `rwlock` is valid.
    let rw = unsafe { &mut *rwlock };
    if rw.writer == 0 && rw.readers == 0 {
        rw.writer = 1;
        rw.owner = pthread_self();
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
            EBUSY => schedule_next(),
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
    // SAFETY: `rwlock` is valid.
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
    // SAFETY: `once_control` is valid.
    unsafe {
        if *once_control == 0 {
            *once_control = 1;
            if let Some(f) = init_routine {
                f();
            }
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
    let s = sched();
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
    let s = sched();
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
    let s = sched();
    if idx >= MAX_KEYS || !s.key_used[idx] {
        return null_mut();
    }
    s.threads[s.current].tls[idx]
}

#[unsafe(no_mangle)]
pub extern "C" fn pthread_setspecific(key: c_uint, value: *const c_void) -> c_int {
    let idx = key as usize;
    let s = sched();
    if idx >= MAX_KEYS || !s.key_used[idx] {
        return EINVAL;
    }
    s.threads[s.current].tls[idx] = value.cast_mut();
    0
}
