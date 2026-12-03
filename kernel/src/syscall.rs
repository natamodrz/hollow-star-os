//! System calls of `delta-abi`.

use delta_abi::{
    DISK_AHCI, DISK_IDE, DmaPageInfo, POWER_CMD_REBOOT, SdMmioInfo, SysCaps, SyscallId, UartKind,
    UartMmioInfo, WAIT_NO_HANG, errno,
};
use hal_core::{DeviceKind, PAGE_SIZE};

use crate::mem::pmm;
use crate::proc::{self, Current, user};
use crate::{board, ipc, irq, sched, shm, smp};

/// Runs system call `id` and returns its result or a negative error code.
pub fn dispatch(id: usize, args: [usize; 4]) -> isize {
    let Some(id) = SyscallId::from_raw(id) else {
        return errno::ENOSYS;
    };
    match run(proc::current(), id, args) {
        Ok(value) => value as isize,
        Err(code) => code,
    }
}

fn run(me: Current, id: SyscallId, [a, b, c, d]: [usize; 4]) -> Result<usize, isize> {
    let done = |()| 0;
    match id {
        SyscallId::Exit => proc::exit(a),
        SyscallId::Yield => {
            sched::yield_now();
            Ok(0)
        }
        SyscallId::GetPid => Ok(me.pid as usize),
        // `a` and `b` are the program's name, which the kernel does not need.
        SyscallId::SpawnElf => proc::spawn_from_user(me, c, d).map(|pid| pid as usize),
        SyscallId::WaitPid => proc::wait(me, a as u64, b == WAIT_NO_HANG),
        SyscallId::GetSysCaps => user::write_value(me.space, a, &system_info()).map(done),
        SyscallId::PowerControl => match a {
            POWER_CMD_REBOOT => board::reboot(),
            // Switching off needs the ACPI driver (TBA-6).
            delta_abi::POWER_CMD_SHUTDOWN => Err(errno::ENOSYS),
            _ => Err(errno::EINVAL),
        },

        SyscallId::PortCreate => ipc::create_port(me, a),
        SyscallId::PortSend => {
            let msg = user::read_value(me.space, b)?;
            ipc::send(me, a, msg).map(done)
        }
        SyscallId::PortRecv => {
            let msg = ipc::receive(me, a, c)?;
            user::write_value(me.space, b, &msg).map(done)
        }
        SyscallId::PortCall => {
            let request = user::read_value(me.space, b)?;
            let reply = ipc::call(me, a, request)?;
            user::write_value(me.space, c, &reply).map(done)
        }
        SyscallId::PortReply => {
            let msg = user::read_value(me.space, b)?;
            ipc::reply(me, a, msg).map(done)
        }
        SyscallId::ServiceRegister => {
            let mut name = [0; ipc_core::MAX_NAME];
            ipc::register(me, read_name(me, a, b, &mut name)?, c).map(done)
        }
        SyscallId::ServiceLookup => {
            let mut name = [0; ipc_core::MAX_NAME];
            ipc::lookup(me, read_name(me, a, b, &mut name)?)
        }

        SyscallId::GetUartMmioInfo => {
            let devices = proc::devices(me.pid);
            let mut serial = devices.iter().filter(|d| d.kind == DeviceKind::Serial);
            let device = serial.next().ok_or(errno::EPERM)?;
            let info = UartMmioInfo {
                virt_base: device.ports[0].start.into(),
                kind: UartKind::Ns16550IoPort as u32,
                irq_num: device.irq.into(),
            };
            user::write_value(me.space, a, &info).map(done)
        }
        SyscallId::GetSdMmioInfo => {
            let info = disk_controller(me, b)?;
            user::write_value(me.space, a, &info).map(done)
        }
        SyscallId::AllocDmaPage => {
            let (phys_addr, user_va) = proc::allocate_dma(me)?;
            let page = DmaPageInfo { phys_addr, user_va };
            user::write_value(me.space, a, &page).map(done)
        }
        SyscallId::IrqBind => ipc::bind_irq(me, a, b).map(done),
        SyscallId::IrqAck => ipc::ack_irq(me, a).map(done),

        SyscallId::ShmCreate => {
            let (id, address) = shm::create(me, a)?;
            shm_result(me, id, b, address)?;
            Ok(id)
        }
        SyscallId::ShmAllowPort => {
            let peer = ipc::port_owner(me, b)?;
            shm::allow(me, a, peer).map(done)
        }
        SyscallId::ShmMap => {
            let (address, size) = shm::map(me, a)?;
            shm_result(me, a, b, address)?;
            Ok(size)
        }
        SyscallId::ShmUnmap => shm::unmap(me, a).map(done),
        SyscallId::VmAllocate => proc::vm_allocate(me, a),
        SyscallId::VmProtect => proc::vm_protect(me, a, b, c).map(done),

        // No process has been granted these devices yet.
        SyscallId::GetFbMmioInfo
        | SyscallId::MapFbPhys
        | SyscallId::GetAudioMmioInfo
        | SyscallId::GetUsbMmioInfo
        | SyscallId::GetI2cMmioInfo
        | SyscallId::GetV3dMmioInfo
        | SyscallId::MapGpuMem
        | SyscallId::GpuShmPhys => Err(errno::EPERM),
    }
}

/// Tells the program where a shared region is, or undoes the mapping.
fn shm_result(me: Current, id: usize, to: usize, address: usize) -> Result<(), isize> {
    user::write_value(me.space, to, &address).inspect_err(|_| {
        let _ = shm::unmap(me, id);
    })
}

fn read_name(me: Current, from: usize, len: usize, name: &mut [u8]) -> Result<&[u8], isize> {
    let name = name.get_mut(..len).ok_or(errno::EINVAL)?;
    user::read(me.space, from, name)?;
    Ok(name)
}

fn system_info() -> SysCaps {
    let memory = pmm::stats();
    let name = board::NAME.as_bytes();
    let mut caps = SysCaps::empty();
    caps.ram_total_bytes = (memory.total_ram_frames * PAGE_SIZE) as u64;
    caps.ram_free_bytes = (memory.free_frames * PAGE_SIZE) as u64;
    caps.uptime_ms = irq::timer_ticks() * (1000 / u64::from(irq::TIMER_HZ));
    caps.cpu_count = smp::online() as u8;
    let len = name.len().min(caps.board_name.len());
    caps.board_name[..len].copy_from_slice(&name[..len]);
    caps.board_name_len = len as u8;
    caps
}

/// Number `index` of the caller's disk controllers.
fn disk_controller(me: Current, index: usize) -> Result<SdMmioInfo, isize> {
    let devices = proc::devices(me.pid);
    let mut disks = devices.iter().filter(|d| d.kind != DeviceKind::Serial);
    let device = disks.nth(index).ok_or(errno::ENODEV)?;
    let (kind, virt_base) = match device.memory {
        Some((phys, bytes)) => (DISK_AHCI, proc::map_registers(me, phys, bytes)?),
        None => {
            let [command, control] = device.ports.map(|p| usize::from(p.start));
            (DISK_IDE, command | control << 16)
        }
    };
    Ok(SdMmioInfo {
        virt_base,
        irq_num: device.irq.into(),
        kind,
    })
}
