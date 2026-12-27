//! Work close to the hardware for the kernel console `star>` ([`SyscallId::KernelConsole`]).
//!
//! The file server checks the name and password of the head administrator and then lets one process
//! in. The programs that this process starts do not get the right.

use core::fmt::Write;

#[allow(unused_imports)] // for the link above
use delta_abi::SyscallId;
use delta_abi::{KernelRequest, SVC_VFS, errno, kernel_console as ask};
use hal_core::{PAGE_SIZE, PhysAddr, SerialConsole};

use crate::arch::msr;
use crate::arch::paging::{Access, physical_end};
use crate::proc::{self, Current, SHM_AREA, user};
use crate::{board, ipc, log};

#[inline(never)]
pub fn run(me: Current, address: usize) -> Result<(), isize> {
    let mut request: KernelRequest = user::read_value(me.space, address)?;
    if request.what == ask::ALLOW {
        return allow(me, request.place);
    }
    if request.what == ask::IS_ALLOWED {
        if proc::user(me, me.pid) != Ok(0) {
            return Err(errno::EPERM);
        }
        request.value = proc::may_use_console(request.place).into();
        return user::write_value(me.space, address, &request);
    }
    if !proc::may_use_console(me.pid) {
        return Err(errno::EPERM);
    }
    let KernelRequest { size, place, .. } = request;
    let port = || match (u16::try_from(place), size) {
        (Ok(port), 1 | 2 | 4) if port.checked_add(size as u16 - 1).is_some() => Ok(port),
        _ => Err(errno::EINVAL),
    };
    let pci = || match place {
        ..0x100_0000 if place % 4 == 0 => Ok(place as u32),
        _ => Err(errno::EINVAL),
    };
    let register = || u32::try_from(place).map_err(|_| errno::EINVAL);
    match request.what {
        ask::READ_MEMORY => request.value = memory(me, place, size, None)?.into(),
        ask::WRITE_MEMORY => drop(memory(me, place, size, Some(request.value as u32))?),
        ask::READ_PORT => request.value = board::read_port(port()?, size).into(),
        ask::WRITE_PORT => board::write_port(port()?, size, request.value as u32),
        ask::READ_PCI => request.value = board::read_pci(pci()?).into(),
        ask::WRITE_PCI => board::write_pci(pci()?, request.value as u32),
        ask::READ_MSR => request.value = msr::read(register()?).ok_or(errno::EFAULT)?,
        ask::WRITE_MSR => {
            // SAFETY: the head administrator asked for exactly this.
            unsafe { msr::write(register()?, request.value) }.ok_or(errno::EFAULT)?;
        }
        ask::READ_CONTROL => {
            request.value = msr::control(place).ok_or(errno::EINVAL)? as u64;
        }
        ask::END_PROCESS => proc::kill_any(me, place)?,
        ask::CRASH => panic!("asked for in the kernel console"),
        _ => return Err(errno::EINVAL),
    }
    user::write_value(me.space, address, &request)
}

/// Lets process `pid` in, for the file server.
fn allow(me: Current, pid: u64) -> Result<(), isize> {
    if proc::user(me, me.pid) != Ok(0) || !ipc::offers(me.pid, SVC_VFS.as_bytes()) {
        return Err(errno::EPERM);
    }
    proc::allow_console(pid)?;
    let mut console = board::log_console();
    let _ = writeln!(
        log::Tee(&mut console).writer(),
        "[star]   Process {pid} may use the kernel console"
    );
    Ok(())
}

/// Reads or writes physical memory. The page is only mapped meanwhile.
fn memory(me: Current, place: u64, size: u32, value: Option<u32>) -> Result<u32, isize> {
    let offset = (place % PAGE_SIZE as u64) as usize;
    // One access of the processor, which registers of devices need.
    if !matches!(size, 1 | 2 | 4) || !place.is_multiple_of(size.into()) {
        return Err(errno::EINVAL);
    }
    if place >= physical_end() {
        return Err(errno::EFAULT);
    }
    let frame = place - offset as u64;
    let access = match board::is_memory(frame) {
        true => Access::ReadWrite,
        false => Access::Device,
    };
    let page = me.space.find_free(SHM_AREA.start, SHM_AREA.end, 1);
    let page = page.ok_or(errno::ENOMEM)?;
    let mapped = me.space.map(page, PhysAddr(frame), access, true);
    mapped.ok_or(errno::ENOMEM)?;
    let at = page + offset;
    // SAFETY: the page was just mapped here, writable, in the space that is active; `at` is a
    // multiple of `size`. What a write does is what the head administrator asked for.
    let found = unsafe {
        match (size, value) {
            (1, None) => (at as *const u8).read_volatile().into(),
            (2, None) => (at as *const u16).read_volatile().into(),
            (_, None) => (at as *const u32).read_volatile(),
            (1, Some(value)) => {
                (at as *mut u8).write_volatile(value as u8);
                value
            }
            (2, Some(value)) => {
                (at as *mut u16).write_volatile(value as u16);
                value
            }
            (_, Some(value)) => {
                (at as *mut u32).write_volatile(value);
                value
            }
        }
    };
    me.space.unmap(page);
    Ok(found)
}
