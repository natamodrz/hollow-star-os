//! Processes: one or more OS threads sharing an address space.

pub mod user;

use core::ops::Range;

#[cfg(target_arch = "x86_64")]
use delta_abi::elf_machine::EM_386;
use delta_abi::elf_machine::EM_AARCH64;
use delta_abi::{
    APP_NAME, ARM64_PROGRAM, ARM64_PROGRAM_MAX, PROCESS_NAME, ProcessInfo, ProcessStatus,
    START_INFO, START_INFO_MAX, SVC_GUARDIAN, SpawnRequest, WAIT_NO_HANG, WAIT_UNTRACED, errno,
    signal as sig, vm_prot,
};
use elf_core::{ElfError, Program, Segment};
use hal_core::{Device, DeviceKind, DeviceList, PAGE_SIZE, PhysAddr, PortRange};

use crate::arch::paging::{Access, Missing, SPACE_END, Space, USER_END};
use crate::mem::{phys_to_virt, pmm};
use crate::sched::{self, Priority, ThreadId};
use crate::sync::IrqSpinLock;
use crate::{arch, foreign, ipc, shm, swap};

pub const MAX_PROCESSES: usize = 64;
const MAX_USER_THREADS: usize = sched::MAX_THREADS;
const FIRST_SECONDARY_TID: usize = 1 << 20;
pub use delta_abi::KILLED_EXIT_CODE;

#[cfg(target_arch = "x86")]
const MACHINE: u16 = delta_abi::elf_machine::EM_386;
#[cfg(target_arch = "x86_64")]
const MACHINE: u16 = delta_abi::elf_machine::EM_X86_64;

/// User address ranges. Page 0 stays unmapped. Everything lies below 2 GiB, so addresses returned
/// by system calls are never mistaken for (negative) errors in 32-bit programs.
const PROGRAM_AREA: Range<usize> = PAGE_SIZE..0x2000_0000;
pub const SHM_AREA: Range<usize> = 0x2000_0000..0x5000_0000;
const VM_AREA: Range<usize> = 0x5000_0000..0x7000_0000;
/// For programs that choose their addresses themselves ([`vm_map_at`]): foreign code on 64-bit CPUs,
/// which reserves gigabytes. Empty on others.
const WIDE_AREA: Range<usize> = if cfg!(target_arch = "x86_64") {
    (1_u64 << 32) as usize..SPACE_END
} else {
    0..0
};
const STACK_TOP: usize = USER_END - PAGE_SIZE;
/// The stack grows up to 1 MiB; the first pages are there from the beginning.
const STACK_PAGES: usize = 256;
const STACK_PAGES_READY: usize = 8;

/// 256 MiB, half of the area.
const MAX_VM_PAGES: usize = 65_536;

/// Runs ARM64 programs of the Deck edition (M7).
static ARM64_RUNNER: &[u8] = include_bytes!(env!("PROGRAM_ARM64_RUNNER"));

/// Text with zero bytes after it.
type App = [u8; APP_NAME];

struct Process {
    /// `0` = unused.
    pid: u64,
    /// `0` = nobody waits for the exit code.
    parent: u64,
    /// Without a parent: the process whose private services it finds, also after the end of that
    /// process, so that it does not get the public ones instead. `0` = none.
    home: u64,
    /// Process group, which gets the signals of the terminal together.
    group: u64,
    thread: Option<ThreadId>,
    /// Its memory. Changed under the lock of the table before the old one is given back.
    space: Option<Space>,
    /// Timer ticks from the start of the system to its own.
    started: u64,
    exit_code: Option<usize>,
    devices: DeviceList,
    name: [u8; PROCESS_NAME],
    /// Registers and FPU/SSE state that a copy made by [`fork`] starts with.
    resume: Option<(arch::UserState, arch::fpu::FpuState, foreign::Settings)>,
    /// The account the process works for (`0` = the system), and the one its new programs get.
    user: u32,
    child_user: u32,
    /// The application it belongs to, for the firewall, and the one that its new programs get.
    app: App,
    child_app: App,
    /// Pages of memory of its own.
    pages: usize,
    /// Its pages in the swap file.
    swapped: usize,
    /// It was chosen by [`end_largest`].
    ending: bool,
    /// It may use the kernel console (`SyscallId::KernelConsole`). Never inherited.
    console: bool,
    /// `true` once whole-process teardown has started so sibling threads exit cleanly.
    exiting: bool,
}

impl Process {
    const UNUSED: Self = Self {
        pid: 0,
        parent: 0,
        home: 0,
        group: 0,
        thread: None,
        space: None,
        started: 0,
        exit_code: None,
        devices: DeviceList::NONE,
        name: [0; PROCESS_NAME],
        resume: None,
        user: 0,
        child_user: 0,
        app: [0; APP_NAME],
        child_app: [0; APP_NAME],
        pages: 0,
        swapped: 0,
        ending: false,
        console: false,
        exiting: false,
    };

    /// Started by the kernel. Others whose parent has ended have a home.
    fn kernel_started(&self) -> bool {
        self.parent == 0 && self.home == 0
    }

    /// Where the search for private services goes on.
    fn above(&self) -> u64 {
        match self.parent {
            0 => self.home,
            parent => parent,
        }
    }
}

/// Secondary OS thread belonging to a process (shares its `pid` and `CR3` address space).
#[derive(Clone, Copy)]
struct UserThreadSlot {
    tid: usize,
    pid: u64,
    thread: Option<ThreadId>,
    entry: usize,
    stack_top: usize,
    arg: usize,
    compat32: bool,
    exited: bool,
    /// It is in [`wait`].
    waits_for_child: bool,
    retval: usize,
    joiner: Option<ThreadId>,
}

impl UserThreadSlot {
    const UNUSED: Self = Self {
        tid: 0,
        pid: 0,
        thread: None,
        entry: 0,
        stack_top: 0,
        arg: 0,
        compat32: false,
        exited: false,
        waits_for_child: false,
        retval: 0,
        joiner: None,
    };
}

struct ThreadTable {
    slots: [UserThreadSlot; MAX_USER_THREADS],
    next_tid: usize,
}

static THREADS: IrqSpinLock<ThreadTable> = IrqSpinLock::new(ThreadTable {
    slots: [const { UserThreadSlot::UNUSED }; MAX_USER_THREADS],
    next_tid: FIRST_SECONDARY_TID,
});

struct Table {
    processes: [Process; MAX_PROCESSES],
    last_pid: u64,
}

impl Table {
    fn get(&mut self, pid: u64) -> Option<&mut Process> {
        self.processes.iter_mut().find(|p| p.pid == pid)
    }
}

static TABLE: IrqSpinLock<Table> = IrqSpinLock::new(Table {
    processes: [const { Process::UNUSED }; MAX_PROCESSES],
    // Pid 1 is kept for `init`, as on Unix, although the drivers start before it.
    last_pid: INIT_PID,
});

/// The process making a system call.
#[derive(Clone, Copy)]
pub struct Current {
    pub pid: u64,
    pub thread: ThreadId,
    pub space: Space,
}

pub fn current() -> Current {
    let (thread, pid, space) = sched::current_process();
    Current { pid, thread, space }
}

/// The process id of `init`.
pub const INIT_PID: u64 = 1;

/// Whose child a new program is.
#[derive(Clone, Copy)]
enum Origin {
    /// `init`, which nobody started and which always has the same process id.
    Init,
    /// Works for the account that its parent chose for its children.
    ChildOf(u64),
    /// Works for the system, whatever its parent does ([`spawn_for`]).
    SystemChildOf(u64),
}

/// Starts a program. Only drivers get `devices`.
pub fn spawn(
    name: &[u8],
    elf: &[u8],
    parent: u64,
    priority: Priority,
    devices: DeviceList,
) -> Result<u64, isize> {
    let origin = Origin::ChildOf(parent);
    spawn_as(origin, name, elf, priority, devices, &[])
}

/// Like [`spawn`], with a fixed process id for `init`.
pub fn spawn_init(elf: &[u8], priority: Priority) -> Result<u64, isize> {
    spawn_as(Origin::Init, b"init", elf, priority, DeviceList::NONE, &[])
}

fn spawn_as(
    origin: Origin,
    name: &[u8],
    elf: &[u8],
    priority: Priority,
    devices: DeviceList,
    start: &[u8],
) -> Result<u64, isize> {
    let (space, entry, compat32) = prepare(elf, start)?;
    let enter: fn(usize) = if compat32 {
        |entry| {
            // SAFETY: the scheduler activated this thread's own address space.
            unsafe { arch::enter_user32(entry, STACK_TOP, 0) }
        }
    } else {
        |entry| {
            // SAFETY: the scheduler activated this thread's own address space.
            unsafe { arch::enter_user(entry, STACK_TOP) }
        }
    };
    let started = {
        let mut table = TABLE.lock();
        let (pid, parent) = match origin {
            Origin::Init => (INIT_PID, 0),
            Origin::ChildOf(parent) | Origin::SystemChildOf(parent) => {
                table.last_pid += 1;
                (table.last_pid, parent)
            }
        };
        let system = matches!(origin, Origin::SystemChildOf(_));
        // A program without a parent would look like a part of the system that nobody can end.
        let waits = |p: &mut Process| parent != 0 && p.exit_code.is_none() && !p.exiting;
        if system && !table.get(parent).is_some_and(waits) {
            Err(errno::ESRCH)
        } else {
            let started = start_process(
                &mut table, pid, parent, false, space, priority, devices, name, enter, entry,
            );
            // Its thread can ask for nothing before the table is free again.
            if system && let Some(process) = table.get(pid) {
                (process.user, process.child_user) = (0, 0);
            }
            started
        }
    };
    if started.is_err() {
        // SAFETY: no thread ever ran in this space.
        unsafe { space.destroy() };
    }
    started
}

/// Fills a free place of the table and starts the thread of the process. The new thread cannot
/// exit before the caller lets go of the table.
#[allow(clippy::too_many_arguments)]
fn start_process(
    table: &mut Table,
    pid: u64,
    parent: u64,
    keep_handlers: bool,
    space: Space,
    priority: Priority,
    devices: DeviceList,
    name: &[u8],
    start: fn(usize),
    arg: usize,
) -> Result<u64, isize> {
    // A new process belongs to the group of its parent and does what it does on signals.
    let (group, signals) = match table.get(parent) {
        Some(p) => (
            p.group,
            p.thread
                .map_or(sched::signal::Inherited::NONE, sched::signal::inherited),
        ),
        None => (pid, sched::signal::Inherited::NONE),
    };
    // A copy keeps its user; a new program gets the one its parent chose for its children.
    let (owner, child_owner) = match table.get(parent) {
        Some(p) if keep_handlers => (p.user, p.child_user),
        Some(p) => (p.child_user, p.child_user),
        None => (0, 0),
    };
    let (app, child_app) = match table.get(parent) {
        Some(p) if keep_handlers => (p.app, p.child_app),
        Some(p) => (p.child_app, p.child_app),
        None => ([0; APP_NAME], [0; APP_NAME]),
    };
    let signals = match keep_handlers {
        true => signals,
        false => signals.without_handlers(),
    };
    // SAFETY: no thread has run in this space yet.
    let pages = unsafe { space.private_pages() };
    let slot = table.get(0).ok_or(errno::ENOMEM)?;
    let user = sched::UserThread {
        pid,
        space,
        devices,
        signals,
    };
    let thread = sched::spawn_user(priority, user, start, arg).ok_or(errno::ENOMEM)?;
    let mut short = [0; PROCESS_NAME];
    let len = name.len().min(PROCESS_NAME);
    short[..len].copy_from_slice(&name[..len]);
    *slot = Process {
        pid,
        parent,
        home: 0,
        group,
        thread: Some(thread),
        space: Some(space),
        started: crate::irq::timer_ticks(),
        exit_code: None,
        devices,
        name: short,
        resume: None,
        user: owner,
        child_user: child_owner,
        app,
        child_app,
        pages,
        swapped: 0,
        ending: false,
        console: false,
        exiting: false,
    };
    Ok(pid)
}

/// A new address space with the program and its start information, entry point, and whether it
/// runs in 32-bit compatibility mode on `x86_64`.
fn prepare(elf: &[u8], start: &[u8]) -> Result<(Space, usize, bool), isize> {
    // ARM64 programs run in `arm64-runner`, which finds them at `ARM64_PROGRAM`.
    // On `x86_64`, 32-bit IA-32 (`EM_386`) ELF32 binaries run natively in compatibility mode.
    let (program, guest, compat32) = match Program::parse(elf, MACHINE) {
        Ok(program) => (program, None, false),
        #[cfg(target_arch = "x86_64")]
        Err(ElfError::OtherMachine(EM_386)) => {
            let prog32 = Program::parse(elf, EM_386).map_err(|_| errno::EINVAL)?;
            (prog32, None, true)
        }
        Err(ElfError::OtherMachine(EM_AARCH64)) if elf.len() <= ARM64_PROGRAM_MAX => {
            let runner = Program::parse(ARM64_RUNNER, MACHINE).map_err(|_| errno::ENOSYS)?;
            (runner, Some(elf), false)
        }
        Err(ElfError::OtherMachine(_)) => return Err(errno::ENOSYS),
        Err(ElfError::Malformed) => return Err(errno::EINVAL),
    };
    let entry = program.entry as usize;
    let space = Space::new().ok_or(errno::ENOMEM)?;
    let loaded = load(space, &program, start).and_then(|()| match guest {
        Some(elf) => load_guest(space, elf),
        None => Ok(()),
    });
    if let Err(code) = loaded {
        // SAFETY: no thread ever ran in this space.
        unsafe { space.destroy() };
        return Err(code);
    }
    Ok((space, entry, compat32))
}

fn load(space: Space, program: &Program<'_>, start: &[u8]) -> Result<(), isize> {
    for segment in program.segments() {
        load_segment(space, &segment.map_err(|_| errno::EINVAL)?)?;
    }
    // Arguments and environment, after a marker and their length.
    let mut info = [0; 8];
    if !start.is_empty() {
        info[..4].copy_from_slice(b"ARGS");
        info[4..].copy_from_slice(&(start.len() as u32).to_le_bytes());
    }
    let frame = map_zeroed(space, START_INFO, Access::ReadOnly)?;
    // SAFETY: the frame was just mapped here for this space only, and has a page of room.
    unsafe {
        let page = frame as *mut u8;
        core::ptr::copy_nonoverlapping(info.as_ptr(), page, 8);
        core::ptr::copy_nonoverlapping(start.as_ptr(), page.add(8), start.len());
    }
    for page in 1..=STACK_PAGES_READY {
        map_zeroed(space, STACK_TOP - page * PAGE_SIZE, Access::ReadWrite)?;
    }
    let lowest = STACK_TOP - STACK_PAGES * PAGE_SIZE;
    let rest = STACK_PAGES - STACK_PAGES_READY;
    let reserved = space.reserve_at(lowest, rest, Access::ReadWrite);
    reserved.ok_or(errno::ENOMEM)
}

/// Puts an ARM64 program where `arm64-runner` reads it.
fn load_guest(space: Space, elf: &[u8]) -> Result<(), isize> {
    let length = (elf.len() as u64).to_le_bytes();
    copy_pages(
        space,
        ARM64_PROGRAM,
        &length,
        length.len(),
        Access::ReadOnly,
    )?;
    copy_pages(
        space,
        ARM64_PROGRAM + PAGE_SIZE,
        elf,
        elf.len(),
        Access::ReadOnly,
    )
}

fn load_segment(space: Space, segment: &Segment<'_>) -> Result<(), isize> {
    let access = match (segment.writable, segment.executable) {
        (true, true) => return Err(errno::EINVAL),
        (true, false) => Access::ReadWrite,
        (false, true) => Access::Execute,
        (false, false) => Access::ReadOnly,
    };
    let end = segment.vaddr + segment.mem_size;
    if segment.vaddr < PROGRAM_AREA.start as u64 || end > PROGRAM_AREA.end as u64 {
        return Err(errno::EINVAL);
    }
    let (start, size) = (segment.vaddr as usize, segment.mem_size as usize);
    copy_pages(space, start, segment.data, size, access)
}

/// Maps zeroed pages for `size` bytes at `start` and copies `data` to their beginning. Whole pages behind
/// it, such as tables without contents, come with the first access.
fn copy_pages(
    space: Space,
    start: usize,
    data: &[u8],
    size: usize,
    access: Access,
) -> Result<(), isize> {
    let end = start + size;
    let first_empty = (start + data.len()).next_multiple_of(PAGE_SIZE);
    if access == Access::ReadWrite && first_empty < end {
        let pages = (end - first_empty).div_ceil(PAGE_SIZE);
        let reserved = space.reserve_at(first_empty, pages, access);
        reserved.ok_or(errno::ENOMEM)?;
    }
    let mapped_end = match access {
        Access::ReadWrite => end.min(first_empty),
        _ => end,
    };
    for page in (start & !(PAGE_SIZE - 1)..mapped_end).step_by(PAGE_SIZE) {
        let from = page.max(start);
        let to = (page + PAGE_SIZE).min(start + data.len());
        let is_whole = to.checked_sub(from) == Some(PAGE_SIZE);
        let frame = match is_whole {
            true => map_page(space, page, access, pmm::alloc_frame())?,
            false => map_zeroed(space, page, access)?,
        };
        if from < to {
            let data = &data[from - start..to - start];
            // SAFETY: the target lies inside the frame just allocated for this page.
            unsafe {
                let target = (frame + (from - page)) as *mut u8;
                core::ptr::copy_nonoverlapping(data.as_ptr(), target, data.len());
            }
        }
    }
    Ok(())
}

/// Maps a new zeroed page and returns its kernel address.
fn map_zeroed(space: Space, va: usize, access: Access) -> Result<usize, isize> {
    map_page(space, va, access, pmm::alloc_zeroed_frame())
}

/// Maps a frame that was just allocated and returns its kernel address.
fn map_page(
    space: Space,
    va: usize,
    access: Access,
    frame: Option<PhysAddr>,
) -> Result<usize, isize> {
    let frame = frame.ok_or(errno::ENOMEM)?;
    if space.map(va, frame, access, false).is_none() {
        pmm::free_frame(frame).expect("frame was just allocated");
        return Err(errno::ENOMEM);
    }
    Ok(phys_to_virt(frame.as_usize()))
}

/// Starts a program from the caller's memory.
pub fn spawn_from_user(
    me: Current,
    name: (usize, usize),
    elf: usize,
    len: usize,
) -> Result<u64, isize> {
    spawn_with(me, name, (elf, len), (0, 0))
}

/// Like [`spawn_from_user`], with arguments and environment that the program finds at
/// [`START_INFO`].
pub fn spawn_with_args(me: Current, request: SpawnRequest) -> Result<u64, isize> {
    let SpawnRequest {
        name,
        name_len,
        elf,
        elf_len,
        info,
        info_len,
    } = request;
    spawn_with(me, (name, name_len), (elf, elf_len), (info, info_len))
}

/// Starts a driver from disk with `device`, like [`spawn_with_args`]. The caller checks that it
/// may.
pub fn spawn_driver(me: Current, request: SpawnRequest, device: Device) -> Result<u64, isize> {
    let mut devices = DeviceList::NONE;
    devices.add(device);
    let SpawnRequest {
        name,
        name_len,
        elf,
        elf_len,
        info,
        info_len,
    } = request;
    let (name, elf, info) = ((name, name_len), (elf, elf_len), (info, info_len));
    spawn_with_devices(me, name, elf, info, devices, Priority::URGENT)
}

/// Starts a program from the caller's memory as a child of process `parent`, but with the rights of
/// the system. Only for Guardian, which has asked an administrator.
pub fn spawn_for(me: Current, request: SpawnRequest, parent: u64) -> Result<u64, isize> {
    if user(me, 0) != Ok(0) || !ipc::offers(me.pid, SVC_GUARDIAN.as_bytes()) {
        return Err(errno::EPERM);
    }
    let SpawnRequest {
        name,
        name_len,
        elf,
        elf_len,
        info,
        info_len,
    } = request;
    with_copy(me, (elf, elf_len), (info, info_len), |elf, start| {
        let mut short = [0; PROCESS_NAME];
        let name = read_name(me, (name, name_len), &mut short);
        let origin = Origin::SystemChildOf(parent);
        spawn_as(origin, name, elf, Priority::NORMAL, DeviceList::NONE, start)
    })
}

/// Whether process `pid` exists and has not ended.
pub fn running(pid: u64) -> bool {
    let table = TABLE.lock();
    table
        .processes
        .iter()
        .any(|p| p.pid == pid && pid != 0 && p.exit_code.is_none())
}

fn spawn_with(
    me: Current,
    name: (usize, usize),
    elf: (usize, usize),
    info: (usize, usize),
) -> Result<u64, isize> {
    spawn_with_devices(me, name, elf, info, DeviceList::NONE, Priority::NORMAL)
}

fn spawn_with_devices(
    me: Current,
    name: (usize, usize),
    elf: (usize, usize),
    info: (usize, usize),
    devices: DeviceList,
    priority: Priority,
) -> Result<u64, isize> {
    with_copy(me, elf, info, |buffer, start| {
        let mut short = [0; PROCESS_NAME];
        let named = read_name(me, name, &mut short);
        let origin = Origin::ChildOf(me.pid);
        spawn_as(origin, named, buffer, priority, devices, start)
    })
}

/// The name of a program from the caller's memory. Programs without a name still start.
fn read_name(me: Current, (at, len): (usize, usize), out: &mut [u8; PROCESS_NAME]) -> &[u8] {
    let named = &mut out[..len.min(PROCESS_NAME)];
    if user::read(me.space, at, named).is_err() {
        named.fill(b'?');
    }
    named
}

/// Copies a program and its start information from the caller's memory and hands both to `run`.
fn with_copy<T>(
    me: Current,
    (elf, len): (usize, usize),
    (info, info_len): (usize, usize),
    run: impl FnOnce(&[u8], &[u8]) -> Result<T, isize>,
) -> Result<T, isize> {
    const MAX_ELF_BYTES: usize = 16 * 1024 * 1024;
    if len == 0 || len > MAX_ELF_BYTES || info_len > START_INFO_MAX {
        return Err(errno::EINVAL);
    }
    // One more page for the start information.
    let pages = len.div_ceil(PAGE_SIZE) + 1;
    // The copy, the program itself, its tables and stacks.
    swap::make_room(2 * pages + 64);
    let copy = pmm::alloc_contiguous(pages).ok_or(errno::ENOMEM)?;
    let buffer = phys_to_virt(copy.as_usize()) as *mut u8;
    // SAFETY: exclusive access to `pages` mapped frames; zeroing initializes them.
    let (buffer, start) = unsafe {
        core::ptr::write_bytes(buffer, 0, pages * PAGE_SIZE);
        let start = buffer.add((pages - 1) * PAGE_SIZE);
        (
            core::slice::from_raw_parts_mut(buffer, len),
            core::slice::from_raw_parts_mut(start, info_len),
        )
    };
    let result = user::read(me.space, elf, buffer);
    let result = result.and_then(|()| user::read(me.space, info, start));
    let result = result.and_then(|()| run(buffer, start));
    pmm::free_contiguous(copy, pages);
    result
}

/// Copies the calling program with all its private memory (`fork`). The copy continues from
/// `state` with `0` as the result; the caller gets the new process id. Shared memory, ports and
/// devices stay with the caller.
pub fn fork(state: arch::UserState) -> isize {
    if sched::doomed() {
        exit(KILLED_EXIT_CODE);
    }
    let me = current();
    // Read first: the lock must not be held while this waits.
    let pages = TABLE.lock().get(me.pid).map_or(0, |p| p.pages);
    // For the tables. Pages get frames of their own when somebody writes to them.
    swap::make_room(pages / 256 + 64);
    let fpu = arch::fpu::capture_current();
    let Some(space) = me.space.copy_private() else {
        return errno::ENOMEM;
    };
    let started = {
        let mut table = TABLE.lock();
        let name = table.get(me.pid).map_or([0; PROCESS_NAME], |p| p.name);
        let len = name.iter().position(|b| *b == 0).unwrap_or(PROCESS_NAME);
        table.last_pid += 1;
        let pid = table.last_pid;
        let devices = DeviceList::NONE;
        let swapped = table.get(me.pid).map_or(0, |p| p.swapped);
        let started = start_process(
            &mut table,
            pid,
            me.pid,
            true,
            space,
            Priority::NORMAL,
            devices,
            &name[..len],
            start_copy,
            pid as usize,
        );
        if let Ok(pid) = started
            && let Some(process) = table.get(pid)
        {
            process.resume = Some((state, fpu, sched::foreign()));
            process.swapped = swapped;
        }
        started
    };
    match started {
        Ok(pid) => pid as isize,
        Err(code) => {
            // SAFETY: no thread ever ran in this space.
            unsafe { space.destroy() };
            code
        }
    }
}

/// First code of a copy made by [`fork`].
fn start_copy(pid: usize) {
    let state = TABLE.lock().get(pid as u64).and_then(|p| p.resume.take());
    match state {
        Some((state, fpu, foreign)) => {
            arch::fpu::load_current(&fpu);
            sched::set_foreign(foreign);
            // SAFETY: the scheduler activated this thread's own address space, and `state` lies on
            // its stack.
            unsafe { arch::resume_user(&raw const state) }
        }
        None => exit(KILLED_EXIT_CODE),
    }
}

/// Replaces the calling program by another one with the same process id (`exec`). Its ports,
/// services and shared memory end; its children stay its children.
pub fn exec(me: Current, request: SpawnRequest) -> Result<core::convert::Infallible, isize> {
    let SpawnRequest {
        name,
        name_len,
        elf,
        elf_len,
        info,
        info_len,
    } = request;
    let (space, entry, compat32) = with_copy(me, (elf, elf_len), (info, info_len), prepare)?;
    // SAFETY: nothing runs in the new space yet.
    let pages = unsafe { space.private_pages() };
    {
        let mut short = [0; PROCESS_NAME];
        let named = read_name(me, (name, name_len), &mut short);
        let len = named.len();
        let mut table = TABLE.lock();
        if let Some(process) = table.get(me.pid) {
            process.pages = pages;
            process.swapped = 0;
            process.console = false;
            process.name = [0; PROCESS_NAME];
            process.name[..len].copy_from_slice(&short[..len]);
        }
    }
    ipc::release(me.pid);
    shm::release(me);
    sched::signal::forget_handlers();
    sched::set_foreign(foreign::Settings::NONE);
    sched::switch_space(space);
    // [`status`] may read the old space until here.
    if let Some(process) = TABLE.lock().get(me.pid) {
        process.space = Some(space);
    }
    // SAFETY: the only thread of this process just moved to the new space.
    unsafe { me.space.destroy() };
    arch::fpu::reset_current();
    if compat32 {
        // SAFETY: the new space is active and belongs to this thread.
        unsafe { arch::enter_user32(entry, STACK_TOP, 0) }
    } else {
        // SAFETY: the new space is active and belongs to this thread.
        unsafe { arch::enter_user(entry, STACK_TOP) }
    }
}

/// Ends the current process (and any sibling threads sharing its address space).
pub fn exit(code: usize) -> ! {
    let me = current();
    // If another thread of this process already started whole-process teardown (e.g. main thread
    // called Exit or ProcessKill doomed us), secondary threads must only leave the space and exit.
    let is_secondary = {
        let threads = THREADS.lock();
        threads
            .slots
            .iter()
            .any(|s| s.tid != 0 && s.pid == me.pid && s.thread == Some(me.thread))
    };
    let already_exiting = {
        let mut table = TABLE.lock();
        if let Some(process) = table.get(me.pid) {
            if process.exiting {
                true
            } else {
                process.exiting = true;
                false
            }
        } else {
            true
        }
    };
    if already_exiting {
        if is_secondary {
            thread_exit(code);
        }
        ipc::abandon(me.thread);
        sched::leave_space();
        sched::exit()
    }

    // Stop all other threads sharing `me.space` before tearing down the page tables.
    let first = TABLE.lock().get(me.pid).and_then(|process| process.thread);
    if let Some(first) = first.filter(|first| *first != me.thread) {
        sched::kill(first);
    }
    for place in 0..MAX_USER_THREADS {
        // One after the other, as there may be too many for a list on the stack.
        let (other, joiner) = {
            let mut threads = THREADS.lock();
            let slot = &mut threads.slots[place];
            if slot.tid == 0 || slot.pid != me.pid {
                continue;
            }
            (slot.thread, slot.joiner.take())
        };
        if let Some(joiner) = joiner.filter(|joiner| *joiner != me.thread) {
            sched::wake(joiner);
        }
        if let Some(other) = other.filter(|other| *other != me.thread) {
            sched::kill(other);
        }
    }
    for _ in 0..200 {
        if sched::space_users(me.space) <= 1 {
            break;
        }
        sched::yield_now();
    }
    {
        let mut threads = THREADS.lock();
        for slot in &mut threads.slots {
            if slot.tid != 0 && slot.pid == me.pid {
                *slot = UserThreadSlot::UNUSED;
            }
        }
    }

    ipc::abandon(me.thread);
    ipc::release(me.pid);
    shm::release(me);
    swap::process_ended(me.pid);
    sched::leave_space();
    for _ in 0..500 {
        if sched::space_users(me.space) == 0 {
            break;
        }
        sched::yield_now();
    }
    if sched::space_users(me.space) == 0 {
        // SAFETY: all sibling threads and this thread have left `me.space`.
        unsafe { me.space.destroy() };
    }

    let has_services = ipc::has_private_services(me.pid);
    let parent = {
        let mut table = TABLE.lock();
        let home = match table.get(me.pid) {
            Some(process) if !has_services => process.above(),
            _ => me.pid,
        };
        for process in &mut table.processes {
            if process.pid != 0 && process.parent == 0 && process.home == me.pid {
                process.home = home;
            }
        }
        for child in table.processes.iter_mut().filter(|p| p.parent == me.pid) {
            child.parent = 0;
            child.home = home;
            if child.exit_code.is_some() {
                *child = Process::UNUSED;
            }
        }
        let process = table.get(me.pid).expect("current process is in the table");
        let parent = process.parent;
        if parent == 0 {
            *process = Process::UNUSED;
        } else {
            process.exit_code = Some(code);
            process.thread = None;
        }
        let main = table.get(parent).and_then(|p| p.thread);
        // While nobody can take the exit code: `SIGCHLD` never comes after `wait` has returned.
        if let Some(main) = main {
            sched::signal::raise(main, sig::CHLD);
        }
        (parent, main)
    };
    wake_parent(parent);
    sched::exit()
}

/// Returns the unique thread ID of the caller (`pid` for the main thread, `>= 2^20` for
/// secondary threads).
pub fn get_tid(me: Current) -> usize {
    let threads = THREADS.lock();
    for slot in &threads.slots {
        if slot.tid != 0 && slot.pid == me.pid && slot.thread == Some(me.thread) {
            return slot.tid;
        }
    }
    me.pid as usize
}

/// Spawns a new preemptive OS thread sharing `me.pid` and `me.space` (SMP-scheduled across cores).
pub fn thread_create(
    me: Current,
    entry: usize,
    stack_top: usize,
    arg: usize,
    compat32: bool,
) -> Result<usize, isize> {
    if !PROGRAM_AREA.contains(&entry) || stack_top <= PAGE_SIZE || stack_top > SPACE_END {
        return Err(errno::EINVAL);
    }
    let devices = {
        let mut table = TABLE.lock();
        let process = table
            .get(me.pid)
            .filter(|p| p.exit_code.is_none() && !p.exiting)
            .ok_or(errno::ESRCH)?;
        process.devices
    };

    // Prepare ABI-compliant initial stack frame in the shared user address space.
    let use_32 = compat32 || cfg!(target_arch = "x86");
    let sp = if use_32 {
        let sp = (stack_top & !15).checked_sub(20).ok_or(errno::EINVAL)?;
        user::write_value(me.space, sp, &[0u32, arg as u32])?;
        sp
    } else {
        let sp = (stack_top & !15).checked_sub(8).ok_or(errno::EINVAL)?;
        user::write_value(me.space, sp, &0usize)?;
        sp
    };

    let (slot_idx, tid) = {
        let mut threads = THREADS.lock();
        let Some(idx) = threads.slots.iter().position(|s| s.tid == 0) else {
            return Err(errno::ENOMEM);
        };
        let tid = threads.next_tid;
        threads.next_tid = threads.next_tid.wrapping_add(1).max(FIRST_SECONDARY_TID);
        threads.slots[idx] = UserThreadSlot {
            tid,
            pid: me.pid,
            thread: None,
            entry,
            stack_top: sp,
            arg,
            compat32: use_32,
            exited: false,
            waits_for_child: false,
            retval: 0,
            joiner: None,
        };
        (idx, tid)
    };

    let user = sched::UserThread {
        pid: me.pid,
        space: me.space,
        devices,
        signals: sched::signal::inherited(me.thread),
    };
    let priority = sched::priority(me.thread);
    let Some(thread) = sched::spawn_user(priority, user, start_secondary_thread, slot_idx) else {
        THREADS.lock().slots[slot_idx] = UserThreadSlot::UNUSED;
        return Err(errno::ENOMEM);
    };
    {
        let mut threads = THREADS.lock();
        let slot = &mut threads.slots[slot_idx];
        if slot.tid == tid && !slot.exited {
            slot.thread = Some(thread);
        }
    }
    Ok(tid)
}

fn start_secondary_thread(slot_idx: usize) {
    let me = sched::current();
    let (entry, stack_top, arg, compat32) = {
        let mut threads = THREADS.lock();
        let s = &mut threads.slots[slot_idx];
        s.thread = Some(me);
        (s.entry, s.stack_top, s.arg, s.compat32)
    };
    if compat32 {
        // SAFETY: this thread shares its process's active address space, and `stack_top` was
        // validated and initialized in `thread_create`.
        unsafe { arch::enter_user32(entry, stack_top, arg) }
    } else {
        // SAFETY: this thread shares its process's active address space, and `stack_top` was
        // validated and initialized in `thread_create`.
        unsafe { arch::enter_user_arg(entry, stack_top, arg) }
    }
}

/// Exits only the calling thread (if secondary), or exits the whole process (if main thread).
pub fn thread_exit(retval: usize) -> ! {
    let me = current();
    let found = {
        let mut threads = THREADS.lock();
        let mut joiner = None;
        let mut matched = false;
        for slot in &mut threads.slots {
            if slot.tid != 0 && slot.pid == me.pid && slot.thread == Some(me.thread) {
                slot.exited = true;
                slot.retval = retval;
                slot.thread = None;
                joiner = slot.joiner.take();
                matched = true;
                break;
            }
        }
        (matched, joiner)
    };
    if found.0 {
        if let Some(joiner) = found.1 {
            sched::wake(joiner);
        }
        ipc::abandon(me.thread);
        sched::leave_space();
        sched::exit()
    }
    exit(retval)
}

/// Waits for secondary thread `tid` of the same process to exit and optionally writes its return
/// value to `out_ptr`.
pub fn thread_join(me: Current, tid: usize, out_ptr: usize, compat32: bool) -> Result<(), isize> {
    if tid == 0 || tid == get_tid(me) {
        return Err(errno::EDEADLK);
    }
    loop {
        let done = {
            let mut threads = THREADS.lock();
            let Some(slot) = threads
                .slots
                .iter_mut()
                .find(|s| s.tid == tid && s.pid == me.pid)
            else {
                return Err(errno::ESRCH);
            };
            if slot.exited {
                let retval = slot.retval;
                *slot = UserThreadSlot::UNUSED;
                Some(retval)
            } else if slot.joiner.is_some() && slot.joiner != Some(me.thread) {
                return Err(errno::EINVAL);
            } else {
                slot.joiner = Some(me.thread);
                None
            }
        };
        if let Some(retval) = done {
            if out_ptr != 0 {
                if compat32 {
                    user::write_value(me.space, out_ptr, &(retval as u32))?;
                } else {
                    user::write_value(me.space, out_ptr, &retval)?;
                }
            }
            return Ok(());
        }
        if sched::doomed() || crate::signal::interrupted() {
            let mut threads = THREADS.lock();
            if let Some(slot) = threads
                .slots
                .iter_mut()
                .find(|s| s.tid == tid && s.pid == me.pid && s.joiner == Some(me.thread))
            {
                slot.joiner = None;
            }
            return Err(errno::EINTR);
        }
        sched::block();
    }
}

/// Tells the parent of `me` that it stopped (`SIGCHLD`, and a waiting `wait` returns).
pub fn tell_parent(me: Current) {
    let parent = {
        let mut table = TABLE.lock();
        let parent = table.get(me.pid).map_or(0, |p| p.parent);
        let thread = table
            .get(parent)
            .filter(|_| parent != 0)
            .and_then(|p| p.thread);
        (parent, thread)
    };
    if let Some(main) = parent.1 {
        sched::signal::raise(main, sig::CHLD);
    }
    wake_parent(parent);
}

/// Every thread of process `pid`, whose main thread is `main`, that waits for a child looks again.
fn wake_parent((pid, main): (u64, Option<ThreadId>)) {
    let Some(main) = main else {
        return;
    };
    sched::wake(main);
    let threads = THREADS.lock();
    for slot in threads
        .slots
        .iter()
        .filter(|s| s.waits_for_child && s.pid == pid)
    {
        if let Some(thread) = slot.thread {
            sched::wake(thread);
        }
    }
}

/// Returns the exit code of a child of the caller, and its pid. `pid` 0 is any child. `flags`:
/// [`WAIT_NO_HANG`] does not wait (and tells with `EPERM` that another process is running),
/// [`WAIT_UNTRACED`] also reports stopped children.
pub fn wait(me: Current, pid: u64, flags: usize) -> Result<(u64, usize), isize> {
    // Before the first look, so that no change is missed.
    set_waits_for_child(me, true);
    let result = look_for_child(me, pid, flags);
    set_waits_for_child(me, false);
    result
}

/// For threads after the main one, which [`wake_parent`] wakes always.
fn set_waits_for_child(me: Current, waits: bool) {
    let mut threads = THREADS.lock();
    let mut slots = threads.slots.iter_mut();
    if let Some(slot) = slots.find(|s| s.tid != 0 && s.pid == me.pid && s.thread == Some(me.thread))
    {
        slot.waits_for_child = waits;
    }
}

fn look_for_child(me: Current, pid: u64, flags: usize) -> Result<(u64, usize), isize> {
    let no_hang = flags & WAIT_NO_HANG != 0;
    let untraced = flags & WAIT_UNTRACED != 0;
    loop {
        {
            let mut table = TABLE.lock();
            if pid != 0 {
                let process = table.get(pid).ok_or(errno::ENOENT)?;
                match process {
                    process if process.parent == me.pid => {}
                    process if no_hang && process.exit_code.is_none() => return Err(errno::EPERM),
                    _ => return Err(errno::ENOENT),
                }
            }
            let mut children = table
                .processes
                .iter_mut()
                .filter(|p| p.pid != 0 && p.parent == me.pid && (pid == 0 || p.pid == pid))
                .peekable();
            if children.peek().is_none() {
                return Err(errno::ECHILD);
            }
            for child in children {
                if let Some(code) = child.exit_code {
                    let found = child.pid;
                    *child = Process::UNUSED;
                    return Ok((found, code));
                }
                let stop = child.thread.filter(|_| untraced);
                if let Some(n) = stop.and_then(sched::signal::report_stop) {
                    return Ok((child.pid, sig::STOPPED | n as usize));
                }
            }
        }
        if no_hang {
            return Err(errno::EAGAIN);
        }
        if sched::doomed() || crate::signal::interrupted() {
            return Err(errno::EINTR);
        }
        sched::block();
    }
}

/// More about process `pid`, and what it found at [`START_INFO`] if `start` has room for that.
pub fn status(
    me: Current,
    pid: u64,
    start: Option<&mut [u8; START_INFO_MAX]>,
) -> Result<(ProcessStatus, &[u8]), isize> {
    let mut table = TABLE.lock();
    let mine = table.get(me.pid).map_or(u32::MAX, |p| p.user);
    let process = table
        .get(pid)
        .filter(|p| pid != 0 && p.exit_code.is_none())
        .ok_or(errno::ESRCH)?;
    let main = process.thread;
    let mut status = ProcessStatus {
        ticks: main.map_or(0, sched::ticks),
        started: process.started,
        parent: process.parent as u32,
        group: process.group as u32,
        user: process.user,
        threads: 1,
        memory_kib: (process.pages * PAGE_SIZE / 1024) as u32,
        name: process.name,
        name_len: process
            .name
            .iter()
            .position(|b| *b == 0)
            .unwrap_or(PROCESS_NAME) as u8,
        ..Default::default()
    };
    let (mut active, priority) = main.map_or((false, None), sched::activity);
    status.priority = priority.map_or(0, |priority| priority.get().into());
    status.cpu = main.map_or(0, sched::last_cpu);
    for slot in &THREADS.lock().slots {
        if slot.tid != 0
            && slot.pid == pid
            && let Some(thread) = slot.thread
        {
            status.ticks += sched::ticks(thread);
            status.threads += 1;
            active |= sched::activity(thread).0;
        }
    }
    status.state = match active {
        _ if main.is_some_and(sched::signal::is_stopped) => b'T',
        true => b'R',
        false => b'S',
    };
    let Some(start) = start else {
        return Ok((status, &[]));
    };
    if mine != 0 && mine != process.user {
        return Err(errno::EPERM);
    }
    // While it ends, its memory may be gone already. The lock keeps it until then.
    let space = process.space.filter(|_| !process.exiting);
    let mut head = [0; 8];
    let found = space.is_some_and(|space| user::read(space, START_INFO, &mut head).is_ok());
    let len = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
    if !found || &head[..4] != b"ARGS" || len > START_INFO_MAX {
        return Ok((status, &[]));
    }
    if let Some(space) = space {
        user::read(space, START_INFO + 8, &mut start[..len])?;
    }
    Ok((status, &start[..len]))
}

/// Running programs, for the task manager. Returns how many were written.
pub fn list(out: &mut [ProcessInfo]) -> usize {
    let mut table = TABLE.lock();
    let system = system_pids(&mut table);
    let running = table
        .processes
        .iter()
        .filter(|p| p.pid != 0 && p.exit_code.is_none());
    let mut count = 0;
    for (place, process) in out.iter_mut().zip(running) {
        let len = process
            .name
            .iter()
            .position(|b| *b == 0)
            .unwrap_or(PROCESS_NAME);
        let mut ticks = process.thread.map_or(0, sched::ticks);
        for slot in &THREADS.lock().slots {
            if slot.tid != 0 && slot.pid == process.pid {
                ticks += slot.thread.map_or(0, sched::ticks);
            }
        }
        *place = ProcessInfo {
            pid: process.pid as u32,
            parent: process.parent as u32,
            ticks,
            name: process.name,
            name_len: len as u8,
            system: u8::from(system.contains(&process.pid)),
            user: process.user as u16,
            memory_kib: (process.pages * PAGE_SIZE / 1024) as u32,
        };
        count += 1;
    }
    count
}

/// Programs that the kernel started (drivers, `init`) and those that `init` started (services,
/// desktop, shell). Ending them would stop the system.
fn system_pids(table: &mut Table) -> [u64; MAX_PROCESSES] {
    let mut found = [0; MAX_PROCESSES];
    let started_by_kernel: [u64; MAX_PROCESSES] = core::array::from_fn(|i| {
        Some(&table.processes[i])
            .filter(|p| p.kernel_started())
            .map_or(0, |p| p.pid)
    });
    for (place, process) in found.iter_mut().zip(&table.processes) {
        let parent_is_kernel = process.kernel_started();
        let parent_is_init = started_by_kernel.contains(&process.parent)
            && table
                .processes
                .iter()
                .any(|p| p.pid == process.parent && p.name.starts_with(b"init"));
        if process.pid != 0 && (parent_is_kernel || parent_is_init) {
            *place = process.pid;
        }
    }
    found
}

/// Whether the process in place `index` is a program that somebody uses, not a part of the system:
/// one of an account, or one that was started on the kernel console. Only such programs lose pages
/// to the swap file and end when there is no memory.
fn is_ordinary(table: &Table, index: usize) -> bool {
    let process = &table.processes[index];
    let started_by_system = process.kernel_started()
        || table
            .processes
            .iter()
            .any(|p| p.pid == process.parent && p.kernel_started() && p.name.starts_with(b"init"));
    process.pid != 0
        && process.exit_code.is_none()
        && process.devices == DeviceList::NONE
        && (process.user != 0 || !started_by_system)
}

/// Whether the caller is a part of the system, which may use the last memory.
pub fn is_system(me: Current) -> bool {
    let table = TABLE.lock();
    let index = table.processes.iter().position(|p| p.pid == me.pid);
    index.is_some_and(|index| !is_ordinary(&table, index))
}

/// Lets a process use the kernel console.
pub fn allow_console(pid: u64) -> Result<(), isize> {
    let mut table = TABLE.lock();
    let process = table.get(pid).filter(|p| pid != 0 && p.exit_code.is_none());
    process.ok_or(errno::ESRCH)?.console = true;
    Ok(())
}

pub fn may_use_console(pid: u64) -> bool {
    TABLE.lock().get(pid).is_some_and(|p| p.console)
}

/// Ends another program. Parts of the system cannot be ended.
pub fn kill(me: Current, pid: u64) -> Result<(), isize> {
    let mut table = TABLE.lock();
    if pid == me.pid || system_pids(&mut table).contains(&pid) {
        return Err(errno::EPERM);
    }
    end(&mut table, pid)
}

/// Like [`kill`], also for parts of the system. Only for the kernel console.
pub fn kill_any(me: Current, pid: u64) -> Result<(), isize> {
    if pid == me.pid || pid == INIT_PID {
        return Err(errno::EPERM);
    }
    end(&mut TABLE.lock(), pid)
}

fn end(table: &mut Table, pid: u64) -> Result<(), isize> {
    let process = table.get(pid).filter(|_| pid != 0).ok_or(errno::ENOENT)?;
    let thread = process.thread.ok_or(errno::ENOENT)?;
    sched::kill(thread);
    for slot in &THREADS.lock().slots {
        if slot.tid != 0
            && slot.pid == pid
            && let Some(t) = slot.thread
        {
            sched::kill(t);
        }
    }
    Ok(())
}

/// Whether `me` may send signals to `target`: itself, its descendants and ancestors, and other
/// programs of the same user, but not parts of the system.
fn may_signal(table: &mut Table, me: u64, target: u64) -> bool {
    if target == me {
        return true;
    }
    if system_pids(table).contains(&target) {
        return false;
    }
    let line = |table: &mut Table, from: u64, to: u64| {
        let mut current = from;
        for _ in 0..MAX_PROCESSES {
            current = table.get(current).map_or(0, |p| p.parent);
            if current == 0 {
                return false;
            }
            if current == to {
                return true;
            }
        }
        false
    };
    let user = |table: &mut Table, pid: u64| table.get(pid).map(|p| p.user);
    user(table, target) == user(table, me) || line(table, target, me) || line(table, me, target)
}

/// Sends signal `n` (0 only checks) to process `target`, or to group `-target`.
pub fn signal(me: Current, target: isize, n: u32) -> Result<(), isize> {
    let mut table = TABLE.lock();
    let (group, pid) = match target {
        0 => (table.get(me.pid).map_or(0, |p| p.group), 0),
        t if t < 0 => (t.unsigned_abs() as u64, 0),
        t => (0, t as u64),
    };
    let mut threads = [None; MAX_PROCESSES];
    let (mut found, mut allowed) = (false, false);
    for i in 0..MAX_PROCESSES {
        let p = &table.processes[i];
        let member = p.pid != 0 && p.exit_code.is_none();
        if !member || (pid != 0 && p.pid != pid) || (group != 0 && p.group != group) {
            continue;
        }
        found = true;
        let target = p.pid;
        let thread = p.thread;
        if may_signal(&mut table, me.pid, target) {
            allowed = true;
            threads[i] = thread;
        }
    }
    drop(table);
    if !found {
        return Err(errno::ESRCH);
    }
    if !allowed {
        return Err(errno::EPERM);
    }
    if n != 0 {
        // Not `into_iter()`: copies of the array would take most of the kernel stack.
        for thread in threads.iter().flatten() {
            sched::signal::raise(*thread, n);
        }
    }
    Ok(())
}

/// Moves process `pid` (`0` = the caller, or one of its children) into `group` (`0` = its pid).
pub fn set_group(me: Current, pid: u64, group: u64) -> Result<(), isize> {
    let pid = if pid == 0 { me.pid } else { pid };
    let group = if group == 0 { pid } else { group };
    let mut table = TABLE.lock();
    let process = table.get(pid).ok_or(errno::ESRCH)?;
    if pid != me.pid && process.parent != me.pid {
        return Err(errno::ESRCH);
    }
    process.group = group;
    Ok(())
}

/// User of `pid` (`0` = the caller).
pub fn user(me: Current, pid: u64) -> Result<u32, isize> {
    let pid = if pid == 0 { me.pid } else { pid };
    let mut table = TABLE.lock();
    let process = table.get(pid).filter(|p| p.exit_code.is_none());
    process.map(|p| p.user).ok_or(errno::ESRCH)
}

/// Sets the user of the programs that the caller starts. Only the system may.
pub fn set_child_user(me: Current, user: u32) -> Result<(), isize> {
    let mut table = TABLE.lock();
    let process = table.get(me.pid).ok_or(errno::ESRCH)?;
    if process.user != 0 {
        return Err(errno::EPERM);
    }
    process.child_user = user;
    Ok(())
}

/// The application that process `pid` belongs to, and the length of its text.
pub fn app(me: Current, pid: u64) -> Result<(App, usize), isize> {
    let mut table = TABLE.lock();
    let mine = table.get(me.pid).map_or(u32::MAX, |p| p.user);
    let process = table.get(pid).filter(|p| pid != 0 && p.exit_code.is_none());
    let process = process.ok_or(errno::ESRCH)?;
    if mine != 0 && mine != process.user {
        return Err(errno::EPERM);
    }
    let app = process.app;
    let len = app.iter().position(|b| *b == 0).unwrap_or(APP_NAME);
    Ok((app, len))
}

/// Sets the application of the programs that the caller starts. Only the system may.
pub fn set_child_app(me: Current, at: usize, len: usize) -> Result<(), isize> {
    let mut app = [0; APP_NAME];
    user::read(me.space, at, app.get_mut(..len).ok_or(errno::EINVAL)?)?;
    let mut table = TABLE.lock();
    let process = table.get(me.pid).ok_or(errno::ESRCH)?;
    if process.user != 0 {
        return Err(errno::EPERM);
    }
    process.child_app = app;
    Ok(())
}

/// Process group of `pid` (`0` = the caller).
pub fn group(me: Current, pid: u64) -> Result<u64, isize> {
    let pid = if pid == 0 { me.pid } else { pid };
    let mut table = TABLE.lock();
    let process = table.get(pid).filter(|p| p.exit_code.is_none());
    process.map(|p| p.group).ok_or(errno::ESRCH)
}

/// Stands for an ancestor that does not count. No process has this number.
const NOBODY: u64 = u64::MAX;

/// Parent, grandparent and so on, as far as they still run. `0` marks the end.
///
/// `trusted`: for a program of the system, only those that work for the system too. Guardian starts
/// such a program below one of an account, which must not pass off its own services as those of the
/// system.
pub fn ancestors(pid: u64, trusted: bool) -> [u64; 8] {
    let mut table = TABLE.lock();
    let system = table.get(pid).is_some_and(|process| process.user == 0);
    let mut current = pid;
    core::array::from_fn(|_| {
        if current != 0 {
            current = table.get(current).map_or(0, |process| process.above());
        }
        let of_system = current == 0 || table.get(current).is_some_and(|p| p.user == 0);
        match trusted && system && !of_system {
            true => NOBODY,
            false => current,
        }
    })
}

/// Hardware granted to the process.
pub fn devices(pid: u64) -> DeviceList {
    TABLE
        .lock()
        .get(pid)
        .map_or(DeviceList::NONE, |process| process.devices)
}

/// Maps registers or data of the caller's device and returns their address.
pub fn map_device(me: Current, phys: u64, bytes: usize, access: Access) -> Result<usize, isize> {
    let offset = phys as usize % PAGE_SIZE;
    let phys = phys - offset as u64;
    let pages = (offset + bytes).div_ceil(PAGE_SIZE);
    // Page tables without PAE cannot hold a higher address.
    if usize::try_from(phys + (pages * PAGE_SIZE) as u64).is_err() {
        return Err(errno::ENODEV);
    }
    let start = me
        .space
        .find_free(SHM_AREA.start, SHM_AREA.end, pages)
        .ok_or(errno::ENOMEM)?;
    for page in 0..pages {
        let at = page * PAGE_SIZE;
        me.space
            .map(start + at, PhysAddr(phys + at as u64), access, true)
            .ok_or(errno::ENOMEM)?;
    }
    Ok(start + offset)
}

/// Allocates a page that the caller's device can access. Returns its physical address and where
/// it is mapped. Never freed, because the device may use it after the driver died.
pub fn allocate_dma(me: Current) -> Result<(usize, usize), isize> {
    use DeviceKind::{
        Ac97, Ahci, Atheros, AtherosFast, CardReader, E100, E1000, Ehci, Hda, Igb, Nvme, Ohci, Pci,
        RealtekReader, Rtl8139, Rtl8169, Uhci, Xhci,
    };
    let uses_memory = |device: &Device| {
        matches!(
            device.kind,
            Ahci | Nvme
                | Ac97
                | Ehci
                | Hda
                | Ohci
                | Uhci
                | Xhci
                | E1000
                | Rtl8139
                | Rtl8169
                | Igb
                | E100
                | Atheros
                | AtherosFast
                | CardReader
                | RealtekReader
                | Pci(_)
        ) || device.kind == DeviceKind::Ide && device.ports[2] != PortRange::NONE
    };
    if !devices(me.pid).iter().any(uses_memory) {
        return Err(errno::EPERM);
    }
    // Sound controllers may read the memory without asking the caches of the CPUs.
    let sound = |device: &Device| matches!(device.kind, Ac97 | Hda);
    let uncached = devices(me.pid).iter().any(sound);
    let access = if uncached {
        Access::Device
    } else {
        Access::ReadWrite
    };
    let address = me
        .space
        .find_free(SHM_AREA.start, SHM_AREA.end, 1)
        .ok_or(errno::ENOMEM)?;
    let frame = pmm::alloc_dma_frame().ok_or(errno::ENOMEM)?;
    if uncached {
        // The zeros must not overwrite later data.
        crate::arch::flush_caches();
    }
    if me.space.map(address, frame, access, true).is_none() {
        pmm::free_frame(frame).expect("frame was just allocated");
        return Err(errno::ENOMEM);
    }
    Ok((frame.as_usize(), address))
}

/// Runs `action` with the space of the process in place `index` of the table and a page that must
/// stay in memory, if it is an ordinary program that no CPU runs now. `None` if not.
/// `action` returns how many pages it took away.
pub fn with_unused_space(
    index: usize,
    action: impl FnOnce(Space, usize) -> usize,
) -> Option<usize> {
    let mut table = TABLE.lock();
    if !is_ordinary(&table, index) {
        return None;
    }
    let process = &mut table.processes[index];
    let usual = !process.exiting
        // Sound must not wait for a disk.
        && process.thread.is_some_and(|t| sched::priority(t) < Priority::AUDIO);
    let space = process.space.filter(|_| usual)?;
    let taken = sched::while_unused(space, || action(space, START_INFO))?;
    process.pages = process.pages.saturating_sub(taken);
    process.swapped += taken;
    Some(taken)
}

/// A page in the swap file, and the process that it belongs to.
pub struct Swapped {
    pid: u64,
    space: Space,
    va: usize,
    pub missing: Missing,
}

/// The next page in the swap file of the process in place `index` of the table, from `*from` on.
/// Looks at `most_looks` pages and moves `from`. `None` if there is no process that has pages.
pub fn next_swapped(index: usize, from: &mut usize, most_looks: usize) -> Option<Option<Swapped>> {
    let table = TABLE.lock();
    let process = &table.processes[index];
    let space = process
        .space
        .filter(|_| process.pid != 0 && !process.exiting)?;
    // SAFETY: a space is only destroyed when its process has another one or is `exiting`, and that
    // needs the lock.
    let found = unsafe { space.next_swapped(from, most_looks) };
    Some(found.map(|(va, missing)| Swapped {
        pid: process.pid,
        space,
        va,
        missing,
    }))
}

/// Gives `page` its `frame`, with its contents. Fails if it is not in the swap file any more.
pub fn bring_back(page: &Swapped, frame: PhysAddr) -> Option<()> {
    let mut table = TABLE.lock();
    let process = table.get(page.pid)?;
    if process.exiting || process.space != Some(page.space) {
        return None;
    }
    // The space stays while the lock is held, as above.
    page.space.fill(page.va, page.missing, frame)?;
    process.pages += 1;
    process.swapped = process.swapped.saturating_sub(1);
    Some(())
}

/// Ends the ordinary program that has the most memory, and returns its process id. `None`
/// while the last one is still ending, or if there is none.
pub fn end_largest() -> Option<u64> {
    let mut table = TABLE.lock();
    let programs = || (0..MAX_PROCESSES).filter(|i| is_ordinary(&table, *i));
    if programs().any(|i| table.processes[i].ending) {
        return None;
    }
    let size = |i: &usize| table.processes[*i].pages + table.processes[*i].swapped;
    let largest = programs().max_by_key(size)?;
    let largest = &mut table.processes[largest];
    largest.ending = true;
    let pid = largest.pid;
    end(&mut table, pid).ok()?;
    Some(pid)
}

/// Gives the calling process another name, with zeros behind it.
pub fn rename(me: Current, name: [u8; PROCESS_NAME]) {
    if let Some(process) = TABLE.lock().get(me.pid) {
        process.name = name;
    }
}

/// Counts a page that the calling process got, maybe back from the swap file.
pub fn count_page(swapped: bool) {
    let me = current();
    if let Some(process) = TABLE.lock().get(me.pid) {
        process.pages += 1;
        process.swapped = process.swapped.saturating_sub(swapped.into());
    }
}

/// Reserves `pages` zeroed, writable pages. Their memory comes when they are used.
pub fn vm_allocate(me: Current, pages: usize) -> Result<usize, isize> {
    if pages == 0 || pages > MAX_VM_PAGES {
        return Err(errno::EINVAL);
    }
    // More than there is would only fail later, when the program can do nothing about it.
    if pages > swap::available() {
        return Err(errno::ENOMEM);
    }
    me.space
        .reserve(VM_AREA, pages, Access::ReadWrite)
        .ok_or(errno::ENOMEM)
}

/// Whether a program may change `pages` pages from `start` on: those from [`vm_allocate`], and with
/// foreign code also the area of programs, where that code lies.
fn is_changeable(start: usize, pages: usize) -> bool {
    let within = |area: Range<usize>| {
        let end = pages
            .checked_mul(PAGE_SIZE)
            .and_then(|n| n.checked_add(start));
        area.contains(&start) && end.is_some_and(|end| end <= area.end)
    };
    start.is_multiple_of(PAGE_SIZE)
        && pages != 0
        && (within(VM_AREA)
            || sched::foreign().is_used() && (within(PROGRAM_AREA) || within(WIDE_AREA)))
}

/// Reserves zeroed, writable pages at `start`, where nothing may be yet.
pub fn vm_map_at(me: Current, start: usize, pages: usize) -> Result<(), isize> {
    if !is_changeable(start, pages) {
        return Err(errno::EINVAL);
    }
    if pages > swap::available() {
        return Err(errno::ENOMEM);
    }
    let reserved = me.space.reserve_at(start, pages, Access::ReadWrite);
    reserved.ok_or(errno::EBUSY)
}

/// Gives pages back, or with `keep` only what is in them: they are zeroed then. Holes are fine.
pub fn vm_unmap(me: Current, start: usize, pages: usize, keep: bool) -> Result<(), isize> {
    if !is_changeable(start, pages) {
        return Err(errno::EINVAL);
    }
    let mut freed = 0;
    me.space.unmap_all(start, pages, keep, |frame| {
        pmm::free_frame(frame).expect("only frames of the program are in these areas");
        freed += 1;
    });
    if let Some(process) = TABLE.lock().get(me.pid) {
        process.pages = process.pages.saturating_sub(freed);
    }
    Ok(())
}

/// Changes the access rights of pages from [`vm_allocate`]. Pages are never both writable and
/// executable; foreign programs may ask for ones that turn from one to the other.
pub fn vm_protect(me: Current, start: usize, pages: usize, prot: usize) -> Result<(), isize> {
    let access = match prot {
        vm_prot::RO => Access::ReadOnly,
        vm_prot::RW => Access::ReadWrite,
        vm_prot::RX => Access::Execute,
        vm_prot::RWX if sched::foreign().is_used() => Access::Turning,
        _ if prot & (vm_prot::WRITE | vm_prot::EXEC) == vm_prot::WRITE | vm_prot::EXEC => {
            return Err(errno::EPERM);
        }
        _ => return Err(errno::EINVAL),
    };
    if !start.is_multiple_of(PAGE_SIZE) || pages == 0 {
        return Err(errno::EINVAL);
    }
    if !is_changeable(start, pages) {
        return Err(errno::EPERM);
    }
    let changed = me.space.protect(start, pages, access);
    changed.ok_or(errno::EFAULT)
}
