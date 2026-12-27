//! Memory that is not in RAM: pages that come with the first access, and the swap file.
//!
//! The kernel does not know disks. One program of the system, the pager (`fs/swapd`), asks
//! with [`next`] what to do: write pages that the kernel gives it to the swap file, or read one
//! back. Only ordinary programs lose pages, so whatever the pager needs (the file server,
//! drivers) always stays in memory.

use swap_core::Places;

use delta_abi::{SWAP_PAGES, SWAP_READ, SWAP_WRITE, errno};
use hal_core::{PAGE_SIZE, PhysAddr};

use crate::arch::paging::{Space, Written};
use crate::mem::{phys_to_virt, pmm};
use crate::proc::{self, Current, user};
use crate::sched::{self, MAX_THREADS, Priority, ThreadId};
use crate::sync::IrqSpinLock;
use crate::{board, irq, log};

/// Free frames that only the system may use, so that the pager and the drivers can always work.
const RESERVE: usize = 512;
/// With fewer free frames the pager starts, and stops at twice as many.
const LOW: usize = 1024;
/// Page table entries that are looked at before other CPUs may use the scheduler again.
const LOOKS: usize = 512;
/// Longest wait for memory, in timer ticks.
const PATIENCE: u64 = 30 * irq::TIMER_HZ as u64;

/// A thread that waits for a page from the swap file.
#[derive(Clone, Copy)]
struct Request {
    thread: ThreadId,
    place: usize,
    frame: PhysAddr,
    /// Whether the page is in the frame now.
    answer: Option<bool>,
}

/// What the pager does now.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Job {
    None,
    Write { first: usize, count: usize },
    Read { place: usize },
}

struct State {
    pager: Option<(u64, ThreadId)>,
    /// `None` before the first pager.
    places: Option<Places<'static>>,
    requests: [Option<Request>; MAX_THREADS],
    job: Job,
    /// Frames that somebody waits for, besides the usual ones.
    wanted: usize,
    /// How often the pager could not free anything.
    gave_up: u32,
    /// Pages read and written.
    read: u32,
    written: u32,
    /// The frames with the list of places.
    memory: Option<(PhysAddr, usize)>,
    change: Change,
}

/// How far [`change`] is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Change {
    None,
    /// All pages come back to memory. Whoever needs memory meanwhile puts an end to it.
    Emptying,
    /// The file is empty, and the pager shall start again.
    Renewing,
}

static STATE: IrqSpinLock<State> = IrqSpinLock::new(State {
    pager: None,
    places: None,
    requests: [None; MAX_THREADS],
    job: Job::None,
    wanted: 0,
    gave_up: 0,
    read: 0,
    written: 0,
    memory: None,
    change: Change::None,
});

/// Size and free places of the swap file, pages read and written.
pub fn info() -> [u32; 4] {
    let state = STATE.lock();
    let (all, free) = match (&state.places, state.pager) {
        (Some(places), Some(_)) => (places.len(), places.free()),
        _ => (0, 0),
    };
    [all as u32, free as u32, state.read, state.written]
}

pub fn share(place: usize) -> bool {
    let mut state = STATE.lock();
    state.places.as_mut().is_some_and(|p| p.share(place))
}

pub fn release(place: usize) {
    if let Some(places) = &mut STATE.lock().places {
        places.release(place);
    }
}

/// Pages that a program could still get.
pub fn available() -> usize {
    let [_, free, ..] = info();
    pmm::stats().free_frames.saturating_sub(RESERVE) + free as usize
}

/// Wakes the pager when there is little memory, and returns how often it has given up, or `None`
/// without a swap file.
fn ask_for(frames: usize) -> Option<u32> {
    let (pager, gave_up) = {
        let mut state = STATE.lock();
        let (_, pager) = state.pager.filter(|_| state.places.is_some())?;
        if state.change == Change::Emptying {
            state.change = Change::None;
        }
        state.wanted = state.wanted.max(frames);
        (pager, state.gave_up)
    };
    sched::wake(pager);
    Some(gave_up)
}

/// Waits until `frames` frames are free, if the swap file can help. For work that needs much
/// memory at once and fails without it. Parts of the system may use the reserve: the pager needs the
/// file server and the drivers, so they must not wait for it.
pub fn make_room(frames: usize) {
    let reserve = match proc::is_system(proc::current()) {
        true => RESERVE / 8,
        false => RESERVE,
    };
    let needed = frames + reserve;
    if pmm::stats().free_frames >= needed + LOW {
        return;
    }
    let Some(before) = ask_for(needed + LOW) else {
        return;
    };
    let end = irq::timer_ticks() + PATIENCE;
    while pmm::stats().free_frames < needed && irq::timer_ticks() < end && !sched::doomed() {
        match ask_for(needed + LOW) {
            Some(now) if now.wrapping_sub(before) < 2 => {}
            _ => return,
        }
        sched::block_until(irq::timer_ticks() + 1);
    }
}

/// Whether a program can have one more frame. Waits for the pager when there is little memory.
fn has_room() -> bool {
    let free = pmm::stats().free_frames;
    if free < LOW {
        ask_for(0);
    }
    if free <= RESERVE {
        make_room(1);
        if !proc::is_system(proc::current()) && !end_programs() {
            return false;
        }
    }
    true
}

/// Ends the largest programs until there is memory again. Returns `false` if the calling one has
/// to end.
fn end_programs() -> bool {
    let end = irq::timer_ticks() + PATIENCE;
    while pmm::stats().free_frames <= RESERVE {
        if sched::doomed() || irq::timer_ticks() >= end {
            return false;
        }
        match proc::end_largest() {
            Some(pid) if pid == proc::current().pid => return false,
            Some(pid) => report(pid, NO_MEMORY),
            // The last one is still giving its memory back.
            None => {}
        }
        sched::block_until(irq::timer_ticks() + 1);
    }
    true
}

const NO_MEMORY: &str = "there is no memory left";

fn report(pid: u64, why: &str) {
    use core::fmt::Write;
    use hal_core::SerialConsole;

    let mut console = board::log_console();
    let mut log = log::Tee(&mut console);
    let _ = writeln!(log.writer(), "[mem]    Process {pid} ended: {why}");
}

/// Why a page did not come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// The program has no such page, or may not use it this way.
    Forbidden,
    NoMemory,
    /// The swap file could not be read.
    Lost,
}

/// Brings the page of the calling program at `va` into memory if it is promised. May wait, so no
/// lock may be held.
pub fn bring(space: Space, va: usize, write: bool) -> Result<(), Failure> {
    let va = va & !(PAGE_SIZE - 1);
    let Some(missing) = space.missing(va) else {
        // Maybe another thread was faster.
        return match space.translate(va, write) {
            Some(_) => Ok(()),
            None if write => make_writable(space, va),
            None => Err(Failure::Forbidden),
        };
    };
    if !missing.permits(write) {
        return Err(Failure::Forbidden);
    }
    if !has_room() {
        return Err(Failure::NoMemory);
    }
    let frame = pmm::alloc_zeroed_frame().ok_or(Failure::NoMemory)?;
    let ready = missing.place().is_none_or(|place| read(place, frame));
    if ready && space.fill(va, missing, frame).is_some() {
        if let Some(place) = missing.place() {
            release(place);
        }
        proc::count_page(missing.place().is_some());
        return Ok(());
    }
    pmm::free_frame(frame).expect("frame was just allocated");
    // If the entry changed meanwhile, the program tries again and finds what is there now.
    if ready || space.missing(va) != Some(missing) {
        Ok(())
    } else {
        Err(Failure::Lost)
    }
}

/// The page is in memory, but the program cannot write to it yet.
fn make_writable(space: Space, va: usize) -> Result<(), Failure> {
    let mut spare = None;
    let result = loop {
        match space.make_writable(va, &mut spare) {
            Written::Done => break Ok(()),
            Written::Forbidden => break Err(Failure::Forbidden),
            Written::NeedsFrame if !has_room() => break Err(Failure::NoMemory),
            Written::NeedsFrame => match pmm::alloc_frame() {
                Some(frame) => spare = Some(frame),
                None => break Err(Failure::NoMemory),
            },
        }
    };
    if let Some(frame) = spare {
        pmm::free_frame(frame).expect("frame was just allocated");
    }
    result
}

/// Has the pager read a page of the swap file into `frame`.
fn read(place: usize, frame: PhysAddr) -> bool {
    let thread = sched::current();
    let pager = {
        let mut state = STATE.lock();
        let Some((_, pager)) = state.pager else {
            return false;
        };
        // Another thread may let go of the place meanwhile, and it must not get other contents.
        if !state.places.as_mut().is_some_and(|p| p.share(place)) {
            return false;
        }
        state.requests[thread.slot()] = Some(Request {
            thread,
            place,
            frame,
            answer: None,
        });
        pager
    };
    sched::wake(pager);
    let answer = loop {
        {
            let mut state = STATE.lock();
            let request = &mut state.requests[thread.slot()];
            let answer = request.and_then(|r| r.answer);
            if answer.is_some() || sched::doomed() {
                // From here on nobody writes to the frame.
                *request = None;
                break answer;
            }
        }
        sched::block();
    };
    release(place);
    answer == Some(true)
}

/// `Swap` with [`delta_abi::SWAP_START`]: the caller becomes the pager, with a file of `places`
/// pages, or `0` for no file until [`change`].
pub fn start(me: Current, places: usize) -> Result<(), isize> {
    const MOST: usize = 1 << 20;
    if proc::user(me, 0) != Ok(0) {
        return Err(errno::EPERM);
    }
    if places > MOST {
        return Err(errno::EINVAL);
    }
    let pager = Some((me.pid, me.thread));
    // Pages could still be in the file of a pager that has ended.
    let is_busy =
        |state: &State| state.places.is_some() || state.pager.is_some() && state.pager != pager;
    {
        let mut state = STATE.lock();
        if is_busy(&state) {
            return Err(errno::EBUSY);
        }
        if places == 0 {
            state.pager = pager;
            state.change = Change::None;
            return Ok(());
        }
    }
    let frames = places.div_ceil(PAGE_SIZE);
    let memory = pmm::alloc_contiguous(frames).ok_or(errno::ENOMEM)?;
    // SAFETY: the frames were just allocated and nobody else uses them. `change` frees them only
    // when it has dropped the list. Any content is valid, because `Places::new` fills all of it first.
    let users = unsafe {
        core::slice::from_raw_parts_mut(phys_to_virt(memory.as_usize()) as *mut u8, places)
    };
    let busy = {
        let mut state = STATE.lock();
        let busy = is_busy(&state);
        if !busy {
            state.places = Some(Places::new(users));
            state.memory = Some((memory, frames));
            state.pager = pager;
            state.change = Change::None;
        }
        busy
    };
    if busy {
        pmm::free_contiguous(memory, frames);
        return Err(errno::EBUSY);
    }
    // Everybody waits for it when memory is scarce.
    sched::boost_priority(me.thread, Priority::URGENT);
    Ok(())
}

/// `Swap` with [`delta_abi::SWAP_CHANGE`]: brings all pages back to memory, has the pager start again
/// and waits until it has. Other programs go on meanwhile.
pub fn change(me: Current) -> Result<(), isize> {
    if proc::user(me, 0) != Ok(0) {
        return Err(errno::EPERM);
    }
    let free = pmm::stats().free_frames;
    let pager = {
        let mut state = STATE.lock();
        let (_, pager) = state.pager.ok_or(errno::ESRCH)?;
        if state.change != Change::None {
            return Err(errno::EBUSY);
        }
        // Pages that programs share after `fork` need even more; `empty` sees that later.
        let used = state.places.as_ref().map_or(0, |p| p.len() - p.free());
        if used > 0 && free < used + 2 * LOW {
            return Err(errno::ENOMEM);
        }
        state.change = Change::Emptying;
        pager
    };
    match empty() {
        Ok(Some((memory, frames))) => pmm::free_contiguous(memory, frames),
        Ok(None) => {}
        Err(code) => {
            let mut state = STATE.lock();
            if state.change == Change::Emptying {
                state.change = Change::None;
            }
            return Err(code);
        }
    }
    sched::wake(pager);
    while STATE.lock().change == Change::Renewing {
        if sched::doomed() {
            return Err(errno::EINTR);
        }
        sched::block_until(irq::timer_ticks() + 1);
    }
    Ok(())
}

/// Brings the pages of all programs back to memory. Then there is no list of places any more, and
/// the pager shall start again. Returns the frames of the list.
fn empty() -> Result<Option<(PhysAddr, usize)>, isize> {
    /// Rounds without a page, each one timer tick long. A program that ends still has some.
    const MOST_IDLE: usize = 500;
    let mut idle = 0;
    loop {
        {
            let mut state = STATE.lock();
            if state.change != Change::Emptying {
                return Err(errno::ENOMEM);
            }
            if state.places.as_ref().is_none_or(|p| p.free() == p.len()) {
                state.places = None;
                state.wanted = 0;
                state.change = Change::Renewing;
                return Ok(state.memory.take());
            }
        }
        let mut moved = false;
        for process in 0..proc::MAX_PROCESSES {
            let mut va = 0;
            while va < crate::arch::paging::SPACE_END {
                if sched::doomed() {
                    return Err(errno::EINTR);
                }
                match proc::next_swapped(process, &mut va, LOOKS) {
                    Some(Some(page)) => moved |= bring_back(&page)?,
                    Some(None) => {}
                    None => break,
                }
            }
        }
        idle = if moved { 0 } else { idle + 1 };
        if idle > MOST_IDLE {
            // The disk cannot read what is left.
            return Err(errno::EIO);
        }
        if !moved {
            sched::block_until(irq::timer_ticks() + 1);
        }
    }
}

/// Reads one page of any program. `Ok(false)` if that did not work or the page is not in the file
/// any more.
fn bring_back(page: &proc::Swapped) -> Result<bool, isize> {
    let Some(place) = page.missing.place() else {
        return Ok(false);
    };
    if STATE.lock().change != Change::Emptying || pmm::stats().free_frames < 2 * LOW {
        return Err(errno::ENOMEM);
    }
    let frame = pmm::alloc_frame().ok_or(errno::ENOMEM)?;
    if read(place, frame) && proc::bring_back(page, frame).is_some() {
        release(place);
        return Ok(true);
    }
    pmm::free_frame(frame).expect("frame was just allocated");
    Ok(false)
}

/// `Swap` with [`delta_abi::SWAP_NEXT`]: tells how the last job went and waits for the next one.
/// `buffer` is memory of the pager for [`SWAP_PAGES`] pages: what it has read, or shall write.
/// Returns kind, first place and number of pages, or `EAGAIN` when the pager shall start again.
pub fn next(me: Current, buffer: usize, good: bool) -> Result<[u32; 4], isize> {
    finish(me, buffer, good)?;
    loop {
        if sched::doomed() {
            return Err(errno::EINTR);
        }
        if STATE.lock().change == Change::Renewing {
            return Err(errno::EAGAIN);
        }
        if let Some(place) = wanted_page() {
            return Ok([SWAP_READ, place as u32, 1, 0]);
        }
        if let Some((first, count)) = write_out(me, buffer)? {
            return Ok([SWAP_WRITE, first as u32, count as u32, 0]);
        }
        sched::block();
    }
}

fn finish(me: Current, buffer: usize, good: bool) -> Result<(), isize> {
    let job = {
        let mut state = STATE.lock();
        if state.pager != Some((me.pid, me.thread)) {
            return Err(errno::EPERM);
        }
        let job = core::mem::replace(&mut state.job, Job::None);
        match job {
            Job::None => {}
            Job::Write { first, count } => {
                state.written += count as u32;
                if !good && let Some(places) = &mut state.places {
                    (first..first + count).for_each(|place| places.mark_bad(place));
                }
            }
            Job::Read { .. } => state.read += 1,
        }
        job
    };
    if let Job::Read { place } = job {
        answer(Some(place), |frame| {
            // SAFETY: the frame belongs to the waiting thread, which does not touch it while its
            // request has no answer.
            let page = unsafe {
                core::slice::from_raw_parts_mut(
                    phys_to_virt(frame.as_usize()) as *mut u8,
                    PAGE_SIZE,
                )
            };
            good && user::read(me.space, buffer, page).is_ok()
        });
    }
    Ok(())
}

/// Answers all requests for `place`, or for any place, and wakes their threads. One after the
/// other, because the kernel stack has no room for a list of them, and [`sched::wake`] must not be
/// called with the lock.
fn answer(place: Option<usize>, copy: impl Fn(PhysAddr) -> bool) {
    loop {
        let thread = {
            let mut state = STATE.lock();
            let mut open = state.requests.iter_mut().flatten();
            let wanted =
                |r: &&mut Request| r.answer.is_none() && place.is_none_or(|place| place == r.place);
            let Some(request) = open.find(wanted) else {
                return;
            };
            request.answer = Some(copy(request.frame));
            request.thread
        };
        sched::wake(thread);
    }
}

/// The next page that a thread waits for.
fn wanted_page() -> Option<usize> {
    loop {
        let lost = {
            let mut state = STATE.lock();
            let State {
                places,
                requests,
                job,
                ..
            } = &mut *state;
            let mut open = requests.iter_mut().flatten();
            let request = open.find(|r| r.answer.is_none())?;
            if places.as_ref().is_some_and(|p| !p.is_bad(request.place)) {
                *job = Job::Read {
                    place: request.place,
                };
                return Some(request.place);
            }
            request.answer = Some(false);
            request.thread
        };
        sched::wake(lost);
    }
}

/// Moves unused pages into the buffer of the pager if memory is scarce, and frees their frames.
fn write_out(me: Current, buffer: usize) -> Result<Option<(usize, usize)>, isize> {
    let free = pmm::stats().free_frames;
    let (first, count) = {
        let mut state = STATE.lock();
        if state.change != Change::None || state.places.is_none() {
            return Ok(None);
        }
        // Once it works, it goes on to the higher limit.
        if free >= (2 * LOW).max(state.wanted) {
            state.wanted = 0;
            return Ok(None);
        }
        if free >= LOW && state.wanted == 0 {
            return Ok(None);
        }
        state.wanted = state.wanted.max(2 * LOW);
        match state.places.as_mut().and_then(|p| p.take(SWAP_PAGES)) {
            Some(row) => row,
            None => {
                give_up(&mut state);
                return Ok(None);
            }
        }
    };
    let mut frames = [PhysAddr(0); SWAP_PAGES];
    let taken = take_pages(first, &mut frames[..count]);
    {
        let mut state = STATE.lock();
        if let Some(places) = &mut state.places {
            (first + taken..first + count).for_each(|place| places.release(place));
        }
        if taken == 0 {
            give_up(&mut state);
            return Ok(None);
        }
        state.job = Job::Write {
            first,
            count: taken,
        };
    }
    let mut result = Ok(());
    for (i, frame) in frames[..taken].iter().enumerate() {
        // SAFETY: no page table points to the frame any more, so nobody writes to it.
        let page = unsafe {
            core::slice::from_raw_parts(phys_to_virt(frame.as_usize()) as *const u8, PAGE_SIZE)
        };
        result = result.and(user::write(me.space, buffer + i * PAGE_SIZE, page));
        pmm::free_frame(*frame).expect("frame of a program");
    }
    result.map(|()| Some((first, taken)))
}

fn give_up(state: &mut State) {
    state.gave_up = state.gave_up.wrapping_add(1);
    state.wanted = 0;
}

/// Where the search for unused pages goes on: place in the table of processes, address.
static HAND: IrqSpinLock<(usize, usize)> = IrqSpinLock::new((0, 0));

/// Finds up to `out.len()` unused pages of ordinary programs.
fn take_pages(first: usize, out: &mut [PhysAddr]) -> usize {
    let (mut process, mut va) = *HAND.lock();
    let mut taken = 0;
    // In the first round every page may only lose the mark that it was used.
    let mut visited = 0;
    while taken < out.len() && visited <= 2 * proc::MAX_PROCESSES {
        let found = proc::with_unused_space(process, |space, keep| {
            let out = &mut out[taken..];
            // SAFETY: `with_unused_space` keeps every CPU out of the space.
            unsafe { space.take_unused(&mut va, LOOKS, keep, first + taken, out) }
        });
        match found {
            Some(found) if va < crate::arch::paging::SPACE_END => taken += found,
            found => {
                taken += found.unwrap_or(0);
                va = 0;
                process = (process + 1) % proc::MAX_PROCESSES;
                visited += 1;
            }
        }
    }
    *HAND.lock() = (process, va);
    taken
}

/// Called when process `pid` ends. Without the pager nobody gets a page back.
pub fn process_ended(pid: u64) {
    {
        let mut state = STATE.lock();
        if state.pager.is_none_or(|(pager, _)| pager != pid) {
            return;
        }
        state.pager = None;
        state.change = Change::None;
    }
    answer(None, |_| false);
}

/// A program used an address that is not in memory. Returns whether it can go on.
pub fn fault(address: usize, write: bool) -> bool {
    let me = proc::current();
    let why = match bring(me.space, address, write) {
        Ok(()) => return true,
        Err(Failure::Forbidden) => return false,
        // It was ended while it waited.
        Err(_) if sched::doomed() => proc::exit(proc::KILLED_EXIT_CODE),
        Err(Failure::NoMemory) => NO_MEMORY,
        Err(Failure::Lost) => "its memory could not be read back from the swap file",
    };
    report(me.pid, why);
    proc::exit(proc::KILLED_EXIT_CODE)
}
