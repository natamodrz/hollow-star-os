#![no_std]
#![deny(unsafe_op_in_unsafe_fn)]

//! Runtime of Ring-3 programs: system calls, IPC, shared memory and text output.
//!
//! A program defines `#[unsafe(no_mangle)] fn delta_main() -> usize` and returns its exit code.

mod batch;
pub mod firmware;
pub mod fs;
pub mod gpu;
pub mod guardian;
pub mod host3d;
pub mod io;
pub mod net;
mod new_file;
mod shm;

use core::arch::asm;
use core::fmt;
use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

pub use delta_abi;
use delta_abi::{
    ClockPacket, ControllerInfo, DmaPageInfo, IPC_MAX_DATA, IpcMessage, MSG_CLOCK_READ,
    MSG_CLOCK_SET, MSG_CLOCK_SYNC_INFO, MSG_UART_READ, MSG_UART_WRITE, POWER_CMD_BUTTON,
    POWER_CMD_REBOOT, POWER_CMD_SHUTDOWN, SERVICE_FOR_CHILDREN, SVC_CLOCK, SVC_UART, ScreenInfo,
    SdMmioInfo, SysCaps, SyscallId, UART_READ_WAIT, UartMmioInfo, WAIT_NO_HANG, pack_msg,
    unpack_msg,
};
pub use shm::Shm;

/// Positive result of a system call, or a negative `errno` code.
pub type Result<T> = core::result::Result<T, isize>;

/// Makes a system call with up to four arguments.
///
/// # Safety
///
/// Pointer arguments must be valid for what the system call does with them.
pub unsafe fn syscall(id: SyscallId, args: [usize; 4]) -> Result<usize> {
    let result: isize;
    // SAFETY: the kernel preserves all other registers; the caller vouches for the arguments.
    #[cfg(target_arch = "x86_64")]
    unsafe {
        asm!("int 0x80", inout("rax") id as usize => result, in("rdi") args[0], in("rsi") args[1],
             in("rdx") args[2], in("r10") args[3], options(nostack));
    }
    // SAFETY: as above.
    #[cfg(target_arch = "x86")]
    unsafe {
        asm!("int 0x80", inout("eax") id as usize => result, in("ebx") args[0], in("ecx") args[1],
             in("edx") args[2], in("edi") args[3], options(nostack));
    }
    if result < 0 {
        Err(result)
    } else {
        Ok(result as usize)
    }
}

/// System call without pointer arguments.
fn call(id: SyscallId, args: [usize; 4]) -> Result<usize> {
    // SAFETY: only used for system calls that take plain numbers.
    unsafe { syscall(id, args) }
}

pub fn exit(code: usize) -> ! {
    let _ = call(SyscallId::Exit, [code, 0, 0, 0]);
    unreachable!()
}

pub fn yield_now() {
    let _ = call(SyscallId::Yield, [0; 4]);
}

pub fn getpid() -> usize {
    call(SyscallId::GetPid, [0; 4]).unwrap_or(0)
}

/// Unique ID of the calling OS thread (`pid` for the main thread, `>= 2^20` for spawned threads).
pub fn gettid() -> usize {
    call(SyscallId::GetTid, [0; 4]).unwrap_or(0)
}

/// Sleeps the calling thread for `ms` milliseconds (`0` yields).
pub fn sleep_ms(ms: usize) {
    let _ = call(SyscallId::ThreadSleep, [ms, 0, 0, 0]);
}

/// Spawns a new preemptive OS thread in the caller's address space.
///
/// # Safety
///
/// `stack_top` must point to the top of a valid, writable stack reserved for the new thread,
/// and `entry` must be safe to call with `arg` and exit via [`thread_exit`].
pub unsafe fn thread_create(
    entry: extern "C" fn(usize) -> !,
    stack_top: usize,
    arg: usize,
) -> Result<usize> {
    // SAFETY: caller guarantees `entry` and `stack_top` are valid for the new thread.
    unsafe { syscall(SyscallId::ThreadCreate, [entry as usize, stack_top, arg, 0]) }
}

/// Exits only the calling thread (returning `retval` to [`thread_join`]).
pub fn thread_exit(retval: usize) -> ! {
    let _ = call(SyscallId::ThreadExit, [retval, 0, 0, 0]);
    unreachable!()
}

/// Blocks until thread `tid` of the same process exits and returns its exit value.
pub fn thread_join(tid: usize) -> Result<usize> {
    let mut retval = 0usize;
    // SAFETY: `retval` is a valid writable `usize` on the caller's stack.
    unsafe { syscall(SyscallId::ThreadJoin, [tid, &raw mut retval as usize, 0, 0]) }?;
    Ok(retval)
}

/// Starts a program and returns its process ID.
pub fn spawn_elf(name: &str, elf: &[u8]) -> Result<usize> {
    let args = [
        name.as_ptr() as usize,
        name.len(),
        elf.as_ptr() as usize,
        elf.len(),
    ];
    // SAFETY: the kernel only reads from both slices.
    unsafe { syscall(SyscallId::SpawnElf, args) }
}

/// Starts a program with arguments and environment (`delta_abi::START_INFO` in it).
pub fn spawn_elf_with(name: &str, elf: &[u8], info: &[u8]) -> Result<usize> {
    let request = delta_abi::SpawnRequest {
        name: name.as_ptr() as usize,
        name_len: name.len(),
        elf: elf.as_ptr() as usize,
        elf_len: elf.len(),
        info: info.as_ptr() as usize,
        info_len: info.len(),
    };
    // SAFETY: the kernel only reads the request and the slices it names.
    unsafe {
        syscall(
            SyscallId::SpawnElfWith,
            [&raw const request as usize, 0, 0, 0],
        )
    }
}

/// PCI devices without a built-in driver (Standard edition). Returns how many were written.
pub fn pci_devices(out: &mut [delta_abi::PciDeviceInfo]) -> Result<usize> {
    let args = [out.as_mut_ptr() as usize, out.len(), 0, 0];
    // SAFETY: the kernel writes at most `out.len()` entries.
    unsafe { syscall(SyscallId::PciDevices, args) }
}

/// A connected USB device reported by `svc.usb`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UsbDevice {
    pub vendor: u16,
    pub product: u16,
    pub class: u8,
}

/// Lists connected USB devices from `svc.usb`. Returns how many were written.
pub fn usb_devices(out: &mut [UsbDevice]) -> usize {
    let Ok(port) = service_lookup(delta_abi::SVC_USB) else {
        return 0;
    };
    let mut written = 0;
    for line in 0..=u8::MAX {
        if written >= out.len() {
            break;
        }
        let mut req = delta_abi::KbdDiagPacket::empty();
        req.line = line;
        let reply = port_call(port, &delta_abi::pack_msg(delta_abi::MSG_KBD_DIAG, &req));
        let Some(reply) = reply
            .ok()
            .and_then(|msg| delta_abi::unpack_msg::<delta_abi::KbdDiagPacket>(&msg))
        else {
            break;
        };
        if line >= reply.count {
            break;
        }
        let len = usize::from(reply.len).min(reply.text.len());
        let Ok(text) = core::str::from_utf8(&reply.text[..len]) else {
            continue;
        };
        // Format from drv-usb: "device <vendor:04x>:<product:04x> <class> <speed> <mib>"
        let mut parts = text.split_ascii_whitespace();
        if parts.next() != Some("device") {
            continue;
        }
        let Some((v, p)) = parts.next().and_then(|id| id.split_once(':')) else {
            continue;
        };
        let Ok(vendor) = u16::from_str_radix(v, 16) else {
            continue;
        };
        let Ok(product) = u16::from_str_radix(p, 16) else {
            continue;
        };
        let class = parts.next().and_then(|c| c.parse::<u8>().ok()).unwrap_or(0);
        out[written] = UsbDevice {
            vendor,
            product,
            class,
        };
        written += 1;
    }
    written
}

/// Sends a [`delta_abi::PciRequest`] for the caller's own assigned PCI device (Standard edition).
pub fn pci_control(req: &mut delta_abi::PciRequest) -> Result<()> {
    let args = [req as *mut delta_abi::PciRequest as usize, 0, 0, 0];
    // SAFETY: `req` is a valid writable `PciRequest` for the duration of the syscall.
    unsafe { syscall(SyscallId::PciControl, args) }.map(drop)
}

/// Returns `(phys, size, flags)` for BAR `bar` (`0..=5`) of the caller's assigned PCI device.
pub fn pci_bar_info(device_index: u32, bar: u8) -> Result<(u64, u64, u32)> {
    let mut req = delta_abi::PciRequest {
        op: delta_abi::PCI_OP_BAR_INFO,
        device_index,
        bar_or_offset: u32::from(bar),
        ..Default::default()
    };
    pci_control(&mut req)?;
    Ok((req.arg0, req.arg1, req.flags))
}

/// Maps `bytes` (`0` = full BAR) at `offset` in BAR `bar` of the caller's assigned PCI device.
/// Set `write_combining = true` for VRAM/framebuffer BARs (PAT Write-Combining).
/// Returns `(virt_addr, mapped_bytes)`.
pub fn pci_map_bar(
    device_index: u32,
    bar: u8,
    offset: u64,
    bytes: u64,
    write_combining: bool,
) -> Result<(usize, usize)> {
    let mut req = delta_abi::PciRequest {
        op: delta_abi::PCI_OP_MAP_BAR,
        device_index,
        bar_or_offset: u32::from(bar),
        flags: if write_combining {
            delta_abi::PCI_MAP_WC
        } else {
            0
        },
        arg0: offset,
        arg1: bytes,
    };
    pci_control(&mut req)?;
    Ok((req.arg0 as usize, req.arg1 as usize))
}

/// Reads a 32-bit PCI configuration register of the caller's assigned PCI device.
pub fn pci_cfg_read(device_index: u32, offset: u8) -> Result<u32> {
    let mut req = delta_abi::PciRequest {
        op: delta_abi::PCI_OP_CFG_READ,
        device_index,
        bar_or_offset: u32::from(offset),
        ..Default::default()
    };
    pci_control(&mut req)?;
    Ok(req.arg0 as u32)
}

/// Writes a 32-bit PCI configuration register (Command `0x04` or capability space `>= 0x40`).
pub fn pci_cfg_write(device_index: u32, offset: u8, value: u32) -> Result<()> {
    let mut req = delta_abi::PciRequest {
        op: delta_abi::PCI_OP_CFG_WRITE,
        device_index,
        bar_or_offset: u32::from(offset),
        arg0: u64::from(value),
        ..Default::default()
    };
    pci_control(&mut req)
}

/// Enables PCI MSI on the caller's assigned PCI device and binds it to `port`.
/// Returns the allocated MSI IRQ number (`16..24`).
pub fn pci_enable_msi(device_index: u32, port: usize) -> Result<u8> {
    let mut req = delta_abi::PciRequest {
        op: delta_abi::PCI_OP_ENABLE_MSI,
        device_index,
        arg0: port as u64,
        ..Default::default()
    };
    pci_control(&mut req)?;
    Ok(req.arg0 as u8)
}

/// Starts a driver from disk with PCI device `index` of [`pci_devices`] (Standard edition, only
/// for `init`).
pub fn spawn_driver(name: &str, elf: &[u8], index: usize) -> Result<usize> {
    let request = delta_abi::SpawnRequest {
        name: name.as_ptr() as usize,
        name_len: name.len(),
        elf: elf.as_ptr() as usize,
        elf_len: elf.len(),
        info: 0,
        info_len: 0,
    };
    // SAFETY: the kernel only reads the request and the slices it names.
    unsafe {
        syscall(
            SyscallId::SpawnDriver,
            [&raw const request as usize, index, 0, 0],
        )
    }
}

/// The device of a driver from disk (Standard edition): its first memory BAR mapped (or its first
/// port), and its interrupt. Kind [`delta_abi::PCI_DEVICE`].
pub fn pci_device() -> Result<ControllerInfo> {
    controller(SyscallId::GetUsbMmioInfo, 0)
}

/// Copies this program (Standard edition). The copy gets `0`, this one the process id of the copy.
/// Shared memory and ports are not copied.
pub fn fork() -> Result<usize> {
    // SAFETY: the kernel copies the memory and changes nothing here.
    let pid = unsafe { syscall(SyscallId::Fork, [0; 4]) }?;
    if pid == 0 {
        // Port handles belong to a process: the copy looks services up again.
        net::forget_server();
    }
    Ok(pid)
}

/// Replaces this program by `elf` with the start information `info`, keeping the process id
/// (Standard edition). Returns only on errors.
pub fn exec_elf(name: &str, elf: &[u8], info: &[u8]) -> isize {
    let request = delta_abi::SpawnRequest {
        name: name.as_ptr() as usize,
        name_len: name.len(),
        elf: elf.as_ptr() as usize,
        elf_len: elf.len(),
        info: info.as_ptr() as usize,
        info_len: info.len(),
    };
    // SAFETY: the kernel only reads the request and the slices it names.
    let result = unsafe { syscall(SyscallId::Exec, [&raw const request as usize, 0, 0, 0]) };
    result.err().unwrap_or(delta_abi::errno::EINVAL)
}

/// Running programs (Standard edition). Returns how many were written.
pub fn processes(out: &mut [delta_abi::ProcessInfo]) -> Result<usize> {
    call(
        SyscallId::ProcessList,
        [out.as_mut_ptr() as usize, out.len(), 0, 0],
    )
}

/// Ends another program. `EPERM` for parts of the system.
pub fn end_process(pid: usize) -> Result<usize> {
    call(SyscallId::ProcessKill, [pid, 0, 0, 0])
}

/// Sends signal `number` (Standard edition) to process `target`, or to process group `-target`.
pub fn send_signal(target: isize, number: u32) -> Result<usize> {
    call(
        SyscallId::SignalSend,
        [target as usize, number as usize, 0, 0],
    )
}

/// Moves process `pid` (`0` = this one, or a child) into process group `group` (`0` = its pid).
pub fn set_process_group(pid: usize, group: usize) -> Result<usize> {
    call(SyscallId::SetProcessGroup, [pid, group, 0, 0])
}

/// Process group of `pid` (`0` = this process).
pub fn process_group(pid: usize) -> Result<usize> {
    call(SyscallId::GetProcessGroup, [pid, 0, 0, 0])
}

/// User number of process `pid` (`0` = this one), as the kernel keeps it. `0` is the system.
pub fn process_user(pid: usize) -> Result<u32> {
    call(SyscallId::ProcessUser, [pid, 0, 0, 0]).map(|user| user as u32)
}

/// Asks the kernel for work close to the hardware (Standard edition): `what` is one of
/// [`delta_abi::kernel_console`]. `EPERM` unless [`fs::open_console`] let this program in.
pub fn kernel_console(what: u32, size: u32, place: u64, value: u64) -> Result<u64> {
    let mut request = delta_abi::KernelRequest {
        what,
        size,
        place,
        value,
    };
    let args = [&raw mut request as usize, 0, 0, 0];
    // SAFETY: the kernel reads and writes the request only; what else the call does is what a
    // program that was let in asks for.
    unsafe { syscall(SyscallId::KernelConsole, args) }?;
    Ok(request.value)
}

/// Whether process `pid` may read and write sectors of disks, past the rights to files: programs of
/// the system and the kernel console. For drivers of disks.
pub fn may_use_sectors(pid: u64) -> bool {
    let console = || kernel_console(delta_abi::kernel_console::IS_ALLOWED, 0, pid, 0);
    process_user(pid as usize) == Ok(0) || console() == Ok(1)
}

/// Whether programs made for Linux may run. `ENOSYS` if this computer cannot run them. An administrator
/// changes it with [`fs::allow_linux`].
pub fn linux_allowed() -> Result<bool> {
    let ask = [delta_abi::FOREIGN_SWITCH, usize::MAX, 0, 0];
    call(SyscallId::Foreign, ask).map(|state| state == 1)
}

/// [`linux_allowed`] from now on. Only for the system.
pub fn allow_linux(on: bool) -> Result<()> {
    let ask = [delta_abi::FOREIGN_SWITCH, on.into(), 0, 0];
    call(SyscallId::Foreign, ask).map(drop)
}

/// Programs started from now on work for user `user`. Only the system may call it.
pub fn set_child_user(user: u32) -> Result<()> {
    call(SyscallId::SetChildUser, [user as usize, 0, 0, 0]).map(drop)
}

/// Timer ticks (1/100 s) in which each processor was busy since the start, and how many
/// processors there are.
pub fn cpu_times() -> Result<([u64; 8], usize)> {
    let mut times = [0u64; 8];
    let count = call(SyscallId::CpuTimes, [times.as_mut_ptr() as usize, 0, 0, 0])?;
    Ok((times, count))
}

/// How many threads wanted a processor on average in the last 1, 5 and 15 minutes, times
/// [`delta_abi::LOAD_ONE`], and how many want one now.
pub fn load() -> Result<[u32; 4]> {
    let (mut times, mut load) = ([0u64; 8], [0u32; 4]);
    let args = [
        times.as_mut_ptr() as usize,
        load.as_mut_ptr() as usize,
        0,
        0,
    ];
    call(SyscallId::CpuTimes, args)?;
    Ok(load)
}

/// More about process `pid`. With room in `start`, also its arguments and variables (as at
/// [`delta_abi::START_INFO`]), of which it returns the length; `EPERM` for those of other users.
pub fn process_status(pid: usize, start: &mut [u8]) -> Result<(delta_abi::ProcessStatus, usize)> {
    let mut status = delta_abi::ProcessStatus::default();
    let args = [
        pid,
        &raw mut status as usize,
        start.as_mut_ptr() as usize,
        start.len(),
    ];
    let len = call(SyscallId::ProcessStatus, args)?;
    Ok((status, len.min(start.len())))
}

/// Arguments and variables of this program, as at [`delta_abi::START_INFO`]. Empty without any.
pub fn start_info() -> &'static [u8] {
    // SAFETY: the kernel maps this page in every program, and nothing ever writes to it.
    let page = unsafe { core::slice::from_raw_parts(delta_abi::START_INFO as *const u8, 4096) };
    let len = u32::from_le_bytes([page[4], page[5], page[6], page[7]]) as usize;
    match &page[..4] {
        b"ARGS" => page[8..].get(..len).unwrap_or(&[]),
        _ => &[],
    }
}

/// Text that the system gives to programs started from now on, and that they pass on to all of
/// theirs: which application they belong to, for the firewall. Only for programs of the system.
pub fn set_child_app(app: &str) -> Result<()> {
    let args = [app.as_ptr() as usize, app.len(), 0, 0];
    // SAFETY: the kernel only reads the text.
    unsafe { syscall(SyscallId::SetChildApp, args) }.map(drop)
}

/// Writes what [`set_child_app`] was for process `pid` to `out`, and returns the length.
pub fn process_app(pid: usize, out: &mut [u8; delta_abi::APP_NAME]) -> Result<usize> {
    // SAFETY: the kernel writes at most `APP_NAME` bytes.
    unsafe {
        syscall(
            SyscallId::ProcessApp,
            [pid, out.as_mut_ptr() as usize, 0, 0],
        )
    }
}

/// Waits for a child process and returns its exit code.
pub fn wait_pid(pid: usize) -> Result<usize> {
    call(SyscallId::WaitPid, [pid, 0, 0, 0])
}

/// Exit code of a child process, or `EAGAIN` while it is running. `EPERM` means that another
/// process is running.
pub fn try_wait_pid(pid: usize) -> Result<usize> {
    call(SyscallId::WaitPid, [pid, WAIT_NO_HANG, 0, 0])
}

/// Date and time. `None` if the PC has no working clock.
pub fn clock() -> Option<ClockPacket> {
    exact_clock().map(|(time, _)| time)
}

/// Like [`clock`], with the milliseconds since that second began.
pub fn exact_clock() -> Option<(ClockPacket, u32)> {
    let port = service_lookup(SVC_CLOCK).ok()?;
    let reply = port_call(port, &IpcMessage::new(MSG_CLOCK_READ)).ok()?;
    Some((unpack_msg(&reply)?, reply.flags.min(999)))
}

/// Seconds since 1970 (UTC).
pub fn unix_time(clock: &ClockPacket) -> i64 {
    let (year, month, day) = (
        i64::from(clock.year),
        i64::from(clock.month),
        i64::from(clock.day),
    );
    // Days since 1970 of the civil date (proleptic Gregorian).
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let of_era = y - era * 400;
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let of_era_days = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
    let days = era * 146_097 + of_era_days - 719_468;
    days * 86400
        + i64::from(clock.hour) * 3600
        + i64::from(clock.minute) * 60
        + i64::from(clock.second)
}

/// Sets the hardware clock (UTC). When `from_ntp` is true, `svc.clock` also records the time of
/// this synchronization.
pub fn set_clock(time: &ClockPacket, from_ntp: bool) -> Result<()> {
    let port = service_lookup(SVC_CLOCK)?;
    let mut msg = pack_msg(MSG_CLOCK_SET, time);
    msg.flags = u32::from(from_ntp);
    let reply = port_call(port, &msg)?;
    unpack_msg::<ClockPacket>(&reply)
        .map(drop)
        .ok_or(delta_abi::errno::EINVAL)
}

/// When the clock was last synchronized with NTP since the start, if ever.
pub fn last_clock_sync() -> Option<ClockPacket> {
    let port = service_lookup(SVC_CLOCK).ok()?;
    unpack_msg(&port_call(port, &IpcMessage::new(MSG_CLOCK_SYNC_INFO)).ok()?)
}

pub fn uptime_ms() -> u64 {
    match shown_uptime() {
        Some(uptime) => uptime.load(Ordering::Acquire),
        None => sys_caps().map_or(0, |caps| caps.uptime_ms),
    }
}

/// Where the kernel shows the uptime, so that nobody has to ask. On 64-bit computers.
#[cfg(target_arch = "x86_64")]
fn shown_uptime() -> Option<&'static AtomicU64> {
    /// The address, [`UNKNOWN`] at first, or [`NOWHERE`] with an older kernel.
    static PLACE: AtomicUsize = AtomicUsize::new(UNKNOWN);
    const UNKNOWN: usize = 0;
    const NOWHERE: usize = 1;
    let mut place = PLACE.load(Ordering::Relaxed);
    if place == UNKNOWN {
        let mut found = 0_u64;
        // SAFETY: the kernel writes one `u64`.
        let done = unsafe {
            let to = &raw mut found as usize;
            syscall(SyscallId::Foreign, [delta_abi::FOREIGN_CLOCK, to, 0, 0])
        };
        place = done.map_or(NOWHERE, |_| found as usize);
        PLACE.store(place, Ordering::Relaxed);
    }
    // SAFETY: the kernel maps an aligned `u64` there for every program, for good, and only the kernel
    // changes it.
    (place != NOWHERE).then(|| unsafe { &*(place as *const AtomicU64) })
}

#[cfg(not(target_arch = "x86_64"))]
fn shown_uptime() -> Option<&'static AtomicU64> {
    None
}

/// Fills `out` with unpredictable numbers for keys: the cycle counter around switches to other
/// programs, which never take exactly the same time, and the random numbers of the processor
/// where it has them (not on the oldest netbooks). Hash them before use, as each one alone has
/// only a few unpredictable bits.
pub fn entropy(out: &mut [u64]) {
    #[cfg(target_arch = "x86")]
    use core::arch::x86::{__cpuid, _rdrand32_step, _rdtsc};
    #[cfg(target_arch = "x86_64")]
    use core::arch::x86_64::{__cpuid, _rdrand32_step, _rdtsc};

    #[target_feature(enable = "rdrand")]
    fn hardware() -> u64 {
        let (mut low, mut high) = (0, 0);
        // The processor may have no number ready, then this keeps 0, which is still mixed in.
        let _ = _rdrand32_step(&mut low);
        let _ = _rdrand32_step(&mut high);
        u64::from(high) << 32 | u64::from(low)
    }

    // CPUID leaf 1 exists on every processor that runs this system.
    let has_rdrand = __cpuid(1).ecx & (1 << 30) != 0;
    for (i, slot) in out.iter_mut().enumerate() {
        // SAFETY: RDTSC is allowed in Ring 3 here (the kernel does not set CR4.TSD).
        let before = unsafe { _rdtsc() };
        yield_now();
        // SAFETY: as above.
        let after = unsafe { _rdtsc() };
        let mut value =
            after ^ (after.wrapping_sub(before) << 32) ^ uptime_ms().rotate_left(i as u32);
        if has_rdrand {
            // SAFETY: CPUID has said that the processor has RDRAND.
            value ^= unsafe { hardware() };
        }
        *slot = value;
    }
}

pub fn sys_caps() -> Result<SysCaps> {
    let mut caps = SysCaps::empty();
    // SAFETY: the kernel writes one `SysCaps`.
    unsafe { syscall(SyscallId::GetSysCaps, [&raw mut caps as usize, 0, 0, 0]) }?;
    Ok(caps)
}

pub fn reboot() -> Result<usize> {
    let _ = fs::sync();
    call(SyscallId::PowerControl, [POWER_CMD_REBOOT, 0, 0, 0])
}

/// Switches the computer off. Returns only if that is not possible.
pub fn power_off() -> Result<usize> {
    let _ = fs::sync();
    call(SyscallId::PowerControl, [POWER_CMD_SHUTDOWN, 0, 0, 0])
}

/// Whether the power button was pressed since the last call. Only for the system.
pub fn power_button() -> bool {
    call(SyscallId::PowerControl, [POWER_CMD_BUTTON, 0, 0, 0]) == Ok(1)
}

/// Creates a port that queues up to `capacity` messages.
pub fn port_create(capacity: usize) -> Result<usize> {
    call(SyscallId::PortCreate, [capacity, 0, 0, 0])
}

pub fn port_send(port: usize, msg: &IpcMessage) -> Result<()> {
    // SAFETY: the kernel only reads the message.
    unsafe { syscall(SyscallId::PortSend, [port, &raw const *msg as usize, 0, 0]) }.map(drop)
}

/// Like [`port_send`], but returns `EAGAIN` if the port has no room now. For servers that must not
/// wait for each other.
pub fn port_try_send(port: usize, msg: &IpcMessage) -> Result<()> {
    let args = [port, &raw const *msg as usize, delta_abi::PORT_NO_WAIT, 0];
    // SAFETY: the kernel only reads the message.
    unsafe { syscall(SyscallId::PortSend, args) }.map(drop)
}

/// Waits for the next message.
pub fn port_recv(port: usize) -> Result<IpcMessage> {
    port_recv_timeout(port, 0)
}

/// Waits for the next message, at most about `ms` milliseconds (`0` = forever). Then returns
/// `EAGAIN`.
pub fn port_recv_timeout(port: usize, ms: usize) -> Result<IpcMessage> {
    let mut msg = IpcMessage::new(0);
    // SAFETY: the kernel writes one message.
    unsafe { syscall(SyscallId::PortRecv, [port, &raw mut msg as usize, ms, 0]) }?;
    Ok(msg)
}

/// Waits about `ms` milliseconds.
pub fn sleep(ms: usize) {
    let end = uptime_ms() + ms as u64;
    // A signal (Standard edition) ends the wait early; go on until the time is over.
    while sleep_or_signal(end.saturating_sub(uptime_ms()) as usize) > 0 {}
}

/// Waits about `ms` milliseconds or until a signal comes (Standard edition). Returns the ms that
/// were left, `0` after the whole time. With 0 ms other threads get the CPU (`sched_yield` of
/// `libdelta-posix` counts on it).
pub fn sleep_or_signal(ms: usize) -> usize {
    /// Port that never gets messages, plus one, and the process that owns it (a copy made by
    /// `fork` needs its own).
    static PORT: AtomicUsize = AtomicUsize::new(0);
    static OWNER: AtomicUsize = AtomicUsize::new(0);
    if ms == 0 {
        yield_now();
        return 0;
    }
    let me = getpid();
    if PORT.load(Ordering::Relaxed) == 0 || OWNER.load(Ordering::Relaxed) != me {
        let port = port_create(1).map_or(0, |port| port + 1);
        PORT.store(port, Ordering::Relaxed);
        OWNER.store(me, Ordering::Relaxed);
    }
    let start = uptime_ms();
    match PORT.load(Ordering::Relaxed) {
        0 => {
            yield_now();
            0
        }
        port => match port_recv_timeout(port - 1, ms.max(1)) {
            Err(delta_abi::errno::EINTR) => {
                (ms as u64).saturating_sub(uptime_ms() - start).max(1) as usize
            }
            _ => 0,
        },
    }
}

/// Sends a request and waits for the answer.
pub fn port_call(port: usize, request: &IpcMessage) -> Result<IpcMessage> {
    let mut reply = IpcMessage::new(0);
    let args = [
        port,
        &raw const *request as usize,
        &raw mut reply as usize,
        0,
    ];
    // SAFETY: the kernel reads the request and writes the reply.
    unsafe { syscall(SyscallId::PortCall, args) }?;
    Ok(reply)
}

/// Answers a request received with [`port_recv`].
pub fn port_reply(request: &IpcMessage, reply: &IpcMessage) -> Result<()> {
    let args = [
        request.reply_port as usize,
        &raw const *reply as usize,
        0,
        0,
    ];
    // SAFETY: the kernel only reads the message.
    unsafe { syscall(SyscallId::PortReply, args) }.map(drop)
}

pub fn service_register(name: &str, port: usize) -> Result<()> {
    let args = [name.as_ptr() as usize, name.len(), port, 0];
    // SAFETY: the kernel only reads the name.
    unsafe { syscall(SyscallId::ServiceRegister, args) }.map(drop)
}

/// Like [`service_register`], but only programs started by this one find the service. They use it
/// instead of a public one with the same name.
pub fn service_register_for_children(name: &str, port: usize) -> Result<()> {
    let args = [
        name.as_ptr() as usize,
        name.len(),
        port,
        SERVICE_FOR_CHILDREN,
    ];
    // SAFETY: the kernel only reads the name.
    unsafe { syscall(SyscallId::ServiceRegister, args) }.map(drop)
}

pub fn service_lookup(name: &str) -> Result<usize> {
    let args = [name.as_ptr() as usize, name.len(), 0, 0];
    // SAFETY: the kernel only reads the name.
    unsafe { syscall(SyscallId::ServiceLookup, args) }
}

/// Waits until a service exists. Its process must have at least the caller's priority.
pub fn wait_for_service(name: &str) -> usize {
    loop {
        if let Ok(port) = service_lookup(name) {
            return port;
        }
        yield_now();
    }
}

/// Creates shared memory and returns its ID and address.
pub fn shm_create(bytes: usize) -> Result<(usize, *mut u8)> {
    let mut address = 0usize;
    // SAFETY: the kernel writes one address.
    let id = unsafe {
        syscall(
            SyscallId::ShmCreate,
            [bytes, &raw mut address as usize, 0, 0],
        )
    }?;
    Ok((id, address as *mut u8))
}

/// Lets the process that receives from `port` map shared memory of the caller.
pub fn shm_allow_port(id: usize, port: usize) -> Result<()> {
    call(SyscallId::ShmAllowPort, [id, port, 0, 0]).map(drop)
}

/// Maps shared memory and returns its address and size.
/// Mapped again, it has the same address, and each time needs its own [`shm_unmap`].
pub fn shm_map(id: usize) -> Result<(*mut u8, usize)> {
    let mut address = 0usize;
    // SAFETY: the kernel writes one address.
    let size = unsafe { syscall(SyscallId::ShmMap, [id, &raw mut address as usize, 0, 0]) }?;
    Ok((address as *mut u8, size))
}

/// Physical page numbers of shared memory that is mapped here, beginning with page `first`. Only for
/// drivers of PCI devices. Returns how many were written.
pub fn shm_pages(id: usize, first: usize, pages: &mut [u32]) -> Result<usize> {
    let (to, most) = (pages.as_mut_ptr() as usize, pages.len());
    // SAFETY: the kernel writes at most `most` numbers.
    unsafe { syscall(SyscallId::ShmPages, [id, to, first, most]) }
}

/// # Safety
///
/// The caller must not use the mapping any more.
pub unsafe fn shm_unmap(id: usize) -> Result<()> {
    call(SyscallId::ShmUnmap, [id, 0, 0, 0]).map(drop)
}

/// Lets the process `pid` map shared memory of the caller.
pub fn shm_allow_process(id: usize, pid: usize) -> Result<()> {
    call(SyscallId::ShmAllowProcess, [id, pid, 0, 0]).map(drop)
}

/// Makes shared memory of the caller larger. What is mapped already stays as it is.
pub fn shm_grow(id: usize, bytes: usize) -> Result<()> {
    call(SyscallId::ShmGrow, [id, bytes, 0, 0]).map(drop)
}

/// Maps `pages` pages of shared memory, or all with 0, at `address`, or anywhere with 0.
pub fn shm_map_at(id: usize, address: usize, pages: usize) -> Result<*mut u8> {
    call(SyscallId::ShmMapAt, [id, address, pages, 0]).map(|address| address as *mut u8)
}

/// Takes back one mapping at `address`.
///
/// # Safety
///
/// The caller must not use the mapping any more.
pub unsafe fn shm_unmap_at(id: usize, address: *mut u8) -> Result<()> {
    call(SyscallId::ShmUnmapAt, [id, address as usize, 0, 0]).map(drop)
}

/// Allocates zeroed, writable pages.
pub fn vm_allocate(pages: usize) -> Result<*mut u8> {
    call(SyscallId::VmAllocate, [pages, 0, 0, 0]).map(|address| address as *mut u8)
}

/// Size and free pages of the swap file, pages read and written since the start.
pub fn swap_info() -> [u32; 4] {
    let mut info = [0u32; 4];
    let to = info.as_mut_ptr() as usize;
    let args = [delta_abi::SWAP_INFO, to, 0, 0];
    let _ = call(SyscallId::Swap, args);
    info
}

/// Has the program that keeps the swap file look again at the size that is wanted. Returns when the
/// new file is there. `ENOMEM` if the programs need the old one. Only for the system user.
pub fn swap_change() -> Result<()> {
    call(SyscallId::Swap, [delta_abi::SWAP_CHANGE, 0, 0, 0]).map(drop)
}

/// Becomes the program that keeps the swap file, of `pages` pages, or `0` for none so far. Only for
/// the system.
pub fn swap_start(pages: usize) -> Result<()> {
    call(SyscallId::Swap, [delta_abi::SWAP_START, pages, 0, 0]).map(drop)
}

/// Tells the kernel whether the last job went well and waits for the next one: kind
/// ([`delta_abi::SWAP_READ`] or [`delta_abi::SWAP_WRITE`]), first page in the file and number of
/// pages, which are at the beginning of `buffer`. `EAGAIN` after [`swap_change`].
pub fn swap_next(buffer: &mut [u8], good: bool) -> Result<(u32, u32, u32)> {
    assert!(buffer.len() >= delta_abi::SWAP_PAGES * 4096);
    let mut job = [0u32; 4];
    let args = [
        delta_abi::SWAP_NEXT,
        buffer.as_mut_ptr() as usize,
        usize::from(!good),
        job.as_mut_ptr() as usize,
    ];
    call(SyscallId::Swap, args)?;
    Ok((job[0], job[1], job[2]))
}

/// Sets the access rights (`vm_prot`) of pages from [`vm_allocate`].
///
/// # Safety
///
/// The program must not use the pages in a way that `prot` forbids.
pub unsafe fn vm_protect(start: *mut u8, pages: usize, prot: usize) -> Result<()> {
    call(SyscallId::VmProtect, [start as usize, pages, prot, 0]).map(drop)
}

/// Serial port granted to this process. Only for its driver.
pub fn uart_info() -> Result<UartMmioInfo> {
    let mut info = UartMmioInfo {
        virt_base: 0,
        kind: 0,
        irq_num: 0,
    };
    // SAFETY: the kernel writes one `UartMmioInfo`.
    unsafe {
        syscall(
            SyscallId::GetUartMmioInfo,
            [&raw mut info as usize, 0, 0, 0],
        )
    }?;
    Ok(info)
}

/// Pixel memory granted to this process. Only for the display driver.
pub fn screen_info() -> Result<ScreenInfo> {
    let mut info = ScreenInfo {
        virt_base: 0,
        width: 0,
        height: 0,
        pitch: 0,
        bpp: 0,
        colors: [[0; 2]; 3],
        mode_ports: 0,
        blitter: Default::default(),
        bytes: 0,
    };
    // SAFETY: the kernel writes one `ScreenInfo`.
    unsafe { syscall(SyscallId::GetFbMmioInfo, [&raw mut info as usize, 0, 0, 0]) }?;
    Ok(info)
}

/// Disk controller `index` of this process. Only for disk drivers.
pub fn disk_controller(index: usize) -> Result<SdMmioInfo> {
    let mut info = SdMmioInfo {
        virt_base: 0,
        irq_num: 0,
        kind: 0,
    };
    let args = [&raw mut info as usize, index, 0, 0];
    // SAFETY: the kernel writes one `SdMmioInfo`.
    unsafe { syscall(SyscallId::GetSdMmioInfo, args) }?;
    Ok(info)
}

/// Sound controller `index` of this process. Only for sound drivers.
pub fn sound_controller(index: usize) -> Result<ControllerInfo> {
    controller(SyscallId::GetAudioMmioInfo, index)
}

/// Number `index` of the driver's USB controllers.
pub fn usb_controller(index: usize) -> Result<ControllerInfo> {
    controller(SyscallId::GetUsbMmioInfo, index)
}

/// Network card `index` of the network driver. Uses the same call as USB controllers, which
/// answers for any device of the caller.
pub fn net_controller(index: usize) -> Result<ControllerInfo> {
    controller(SyscallId::GetUsbMmioInfo, index)
}

/// Table `index` of the BIOS: the main one with ACPI code (`DSDT`), the lists of all tables
/// (`RSDT`, `XSDT`), then others with code (`SSDT`) as far as the kernel has room for them. Only
/// for drivers that run the code.
pub fn firmware_table(index: usize) -> Result<&'static [u8]> {
    /// The first two devices only have ports.
    const FIRST: usize = 2;
    let start = usb_controller(FIRST + index)?.virt_base as *const u8;
    // SAFETY: the kernel mapped the whole table, which starts with its name and length, and
    // nobody changes it.
    unsafe {
        let length = start.add(4).cast::<u32>().read_unaligned();
        Ok(core::slice::from_raw_parts(start, length as usize))
    }
}

/// The ACPI table at a physical address from one of the lists (see [`firmware_table`]).
pub fn firmware_table_at(physical: u64) -> Result<&'static [u8]> {
    const HEADER: usize = 36;
    const MOST: usize = 1 << 20;
    let start = map_firmware(physical, HEADER)? as *const u8;
    // SAFETY: the kernel mapped the header, which has the length of the table in bytes 4 to 7.
    let length = unsafe { start.add(4).cast::<u32>().read_unaligned() } as usize;
    if !(HEADER..=MOST).contains(&length) {
        return Err(delta_abi::errno::EINVAL);
    }
    let start = map_firmware(physical, length)? as *const u8;
    // SAFETY: the kernel mapped the whole table, which nobody changes.
    Ok(unsafe { core::slice::from_raw_parts(start, length) })
}

/// Maps memory of the BIOS. Only for drivers that run ACPI code.
pub fn map_firmware(physical: u64, bytes: usize) -> Result<usize> {
    let physical = usize::try_from(physical).map_err(|_| delta_abi::errno::EINVAL)?;
    call(SyscallId::MapFirmware, [physical, bytes, 0, 0])
}

fn controller(kind: SyscallId, index: usize) -> Result<ControllerInfo> {
    let mut info = ControllerInfo {
        virt_base: 0,
        kind: 0,
        irq_num: 0,
    };
    let args = [&raw mut info as usize, index, 0, 0];
    // SAFETY: the kernel writes one `ControllerInfo`.
    unsafe { syscall(kind, args) }?;
    Ok(info)
}

/// Copies the kernel's text about the hardware to `buffer`. See `kernel/src/hardware.rs`.
pub fn hardware_text(buffer: &mut [u8]) -> Result<&str> {
    let mut len = 0;
    while len < buffer.len() {
        let rest = &mut buffer[len..];
        let args = [rest.as_mut_ptr() as usize, rest.len(), len, 0];
        // SAFETY: the kernel writes at most `rest.len()` bytes.
        match unsafe { syscall(SyscallId::GetHardwareText, args) }? {
            0 => break,
            count => len += count,
        }
    }
    core::str::from_utf8(&buffer[..len]).map_err(|_| delta_abi::errno::EIO)
}

/// Copies the last messages of the kernel to `buffer` (Standard edition), oldest first.
pub fn kernel_log(buffer: &mut [u8]) -> Result<&[u8]> {
    let mut len = 0;
    while len < buffer.len() {
        let rest = &mut buffer[len..];
        let args = [rest.as_mut_ptr() as usize, rest.len(), len, 0];
        // SAFETY: the kernel writes at most `rest.len()` bytes.
        match unsafe { syscall(SyscallId::KernelLog, args) }? {
            0 => break,
            count => len += count,
        }
    }
    Ok(&buffer[..len])
}

/// Copies the last output of programs and drivers from the serial driver to `buffer`.
pub fn serial_log(buffer: &mut [u8]) -> Result<&[u8]> {
    let port = service_lookup(SVC_UART)?;
    let mut len = 0;
    while len < buffer.len() {
        let ask = IpcMessage::from_bytes(delta_abi::MSG_UART_LOG, &(len as u64).to_le_bytes());
        let reply = port_call(port, &ask)?;
        let part = reply.payload();
        let count = part.len().min(buffer.len() - len);
        if count == 0 {
            break;
        }
        buffer[len..len + count].copy_from_slice(&part[..count]);
        len += count;
    }
    Ok(&buffer[..len])
}

/// Allocates a zeroed page that a device can access. It is never freed.
pub fn dma_page() -> Result<DmaPageInfo> {
    let mut page = DmaPageInfo {
        phys_addr: 0,
        user_va: 0,
    };
    // SAFETY: the kernel writes one `DmaPageInfo`.
    unsafe { syscall(SyscallId::AllocDmaPage, [&raw mut page as usize, 0, 0, 0]) }?;
    Ok(page)
}

/// Delivers the IRQ of the granted device to `port` as `MSG_IRQ_NOTIFY`.
pub fn irq_bind(port: usize, irq: u32) -> Result<()> {
    call(SyscallId::IrqBind, [port, irq as usize, 0, 0]).map(drop)
}

/// Allows the next interrupt.
pub fn irq_ack(irq: u32) -> Result<()> {
    call(SyscallId::IrqAck, [irq as usize, 0, 0, 0]).map(drop)
}

/// Waits for a character typed on the serial console.
pub fn read_char() -> Result<u8> {
    let mut request = IpcMessage::new(MSG_UART_READ);
    request.flags = UART_READ_WAIT;
    let reply = port_call(service_lookup(SVC_UART)?, &request)?;
    reply
        .payload()
        .first()
        .copied()
        .ok_or(delta_abi::errno::EIO)
}

/// Text output that sends full messages instead of single fragments.
struct Output {
    port: usize,
    buffer: [u8; IPC_MAX_DATA],
    len: usize,
}

impl Output {
    fn flush(&mut self) {
        let msg = IpcMessage::from_bytes(MSG_UART_WRITE, &self.buffer[..self.len]);
        let _ = port_call(self.port, &msg);
        self.len = 0;
    }
}

impl fmt::Write for Output {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        for &byte in text.as_bytes() {
            if self.len == IPC_MAX_DATA {
                self.flush();
            }
            self.buffer[self.len] = byte;
            self.len += 1;
        }
        Ok(())
    }
}

#[doc(hidden)]
pub fn print(args: fmt::Arguments) {
    if let Ok(port) = service_lookup(SVC_UART) {
        let mut output = Output {
            port,
            buffer: [0; IPC_MAX_DATA],
            len: 0,
        };
        let _ = fmt::Write::write_fmt(&mut output, args);
        output.flush();
    }
}

/// Writes bytes to the terminal as they are. A character may be split between two calls.
pub fn print_bytes(bytes: &[u8]) {
    if let Ok(port) = service_lookup(SVC_UART) {
        for part in bytes.chunks(IPC_MAX_DATA) {
            let _ = port_call(port, &IpcMessage::from_bytes(MSG_UART_WRITE, part));
        }
    }
}

#[macro_export]
macro_rules! print {
    ($($arg:tt)*) => { $crate::print(format_args!($($arg)*)) };
}

#[macro_export]
macro_rules! println {
    () => { $crate::println!("") };
    ($($arg:tt)*) => { $crate::print(format_args!("{}\n", format_args!($($arg)*))) };
}

#[cfg(target_os = "none")]
mod start {
    unsafe extern "Rust" {
        fn delta_main() -> usize;
    }

    core::arch::global_asm!(
        ".global _start",
        "_start:",
        // The kernel starts programs with a 16-byte aligned stack.
        "call {main}",
        main = sym main,
    );

    extern "C" fn main() -> ! {
        // SAFETY: every program defines `delta_main` with this signature.
        super::exit(unsafe { delta_main() })
    }

    #[panic_handler]
    fn panic(info: &core::panic::PanicInfo) -> ! {
        crate::println!("[pid {}] {info}", crate::getpid());
        crate::exit(101)
    }
}
