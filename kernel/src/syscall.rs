//! System calls of `delta-abi`.

use delta_abi::{
    AUDIO_AC97, AUDIO_HDA, ControllerInfo, DISK_AHCI, DISK_IDE, DISK_NVME, DISK_RAM, DmaPageInfo,
    FIRMWARE_TABLE, I2C_DW, NET_ATHEROS, NET_ATHEROS_FAST, NET_E100, NET_E1000, NET_IGB,
    NET_RTL8139, NET_RTL8169, PCI_BAR_IO, PCI_DEVICE, PCI_MAP_WC, PCI_OP_BAR_INFO, PCI_OP_CFG_READ,
    PCI_OP_CFG_WRITE, PCI_OP_ENABLE_MSI, PCI_OP_MAP_BAR, PORT_NO_WAIT, POWER_CMD_BUTTON,
    POWER_CMD_REBOOT, POWER_CMD_SHUTDOWN, PciDeviceInfo, PciRequest, ProcessInfo, SD_REALTEK,
    SD_STANDARD, SERVICE_FOR_CHILDREN, START_INFO_MAX, SWAP_CHANGE, SWAP_INFO, SWAP_NEXT,
    SWAP_START, ScreenInfo, SdMmioInfo, SysCaps, SyscallId, USB_EHCI, USB_OHCI, USB_UHCI, USB_XHCI,
    UartKind, UartMmioInfo, errno,
};
use hal_core::{Device, DeviceKind, PAGE_SIZE};

use crate::arch::paging::Access;
use crate::mem::pmm;
use crate::proc::{self, Current, user};
use crate::{
    board, console, extensions, foreign, hardware, ipc, irq, log, power, sched, shm, signal, smp,
    swap,
};

/// Runs system call `id` and returns its result or a negative error code.
#[allow(dead_code)]
pub fn dispatch(id: usize, args: [usize; 4]) -> isize {
    dispatch_mode(id, args, false)
}

/// Runs system call `id` with `compat32 = true` for 32-bit IA-32 processes running on `x86_64`.
pub fn dispatch_mode(id: usize, args: [usize; 4], compat32: bool) -> isize {
    let Some(id) = SyscallId::from_raw(id) else {
        return errno::ENOSYS;
    };
    // A program ended by another one exits when it next asks the kernel for something.
    if sched::doomed() {
        proc::exit(proc::KILLED_EXIT_CODE);
    }
    let result = run(proc::current(), id, args, compat32);
    if sched::doomed() {
        proc::exit(proc::KILLED_EXIT_CODE);
    }
    match result {
        Ok(value) => value as isize,
        Err(code) => code,
    }
}

fn read_spawn_request(
    me: Current,
    addr: usize,
    compat32: bool,
) -> Result<delta_abi::SpawnRequest, isize> {
    if compat32 {
        let raw: [u32; 6] = user::read_value(me.space, addr)?;
        Ok(delta_abi::SpawnRequest {
            name: raw[0] as usize,
            name_len: raw[1] as usize,
            elf: raw[2] as usize,
            elf_len: raw[3] as usize,
            info: raw[4] as usize,
            info_len: raw[5] as usize,
        })
    } else {
        user::read_value(me.space, addr)
    }
}

fn run(
    me: Current,
    id: SyscallId,
    [a, b, c, d]: [usize; 4],
    compat32: bool,
) -> Result<usize, isize> {
    let done = |()| 0;
    match id {
        SyscallId::Exit => proc::exit(a),
        SyscallId::Yield => {
            sched::yield_now();
            Ok(0)
        }
        SyscallId::GetPid => Ok(me.pid as usize),
        // `a` and `b` are the program's name, which the kernel does not need.
        SyscallId::SpawnElf => proc::spawn_from_user(me, (a, b), c, d).map(|pid| pid as usize),
        SyscallId::SpawnElfWith => {
            let request = read_spawn_request(me, a, compat32)?;
            proc::spawn_with_args(me, request).map(|pid| pid as usize)
        }
        // The architecture code sends `Fork` to `proc::fork` with the registers of the caller.
        SyscallId::Fork => Err(errno::ENOSYS),
        SyscallId::Exec => {
            let request = read_spawn_request(me, a, compat32)?;
            proc::exec(me, request).map(|never| match never {})
        }
        SyscallId::WaitPid => wait(me, a as u64, b, c, compat32),
        SyscallId::GetSysCaps => user::write_value(me.space, a, &system_info()).map(done),
        SyscallId::PowerControl => match a {
            POWER_CMD_REBOOT => board::reboot(),
            POWER_CMD_SHUTDOWN => Err(power::off()),
            // Only the system hears of it, so that no program can hide it.
            POWER_CMD_BUTTON if proc::user(me, me.pid) == Ok(0) => Ok(power::button().into()),
            _ => Err(errno::EINVAL),
        },

        SyscallId::PortCreate => ipc::create_port(me, a),
        SyscallId::PortSend => {
            let msg = user::read_value(me.space, b)?;
            let sent = match c {
                PORT_NO_WAIT => ipc::try_send(me, a, msg),
                _ => ipc::send(me, a, msg),
            };
            sent.map(done)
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
            let name = read_name(me, a, b, &mut name)?;
            ipc::register(me, name, c, d == SERVICE_FOR_CHILDREN).map(done)
        }
        SyscallId::ServiceLookup => {
            let mut name = [0; ipc_core::MAX_NAME];
            ipc::lookup(me, read_name(me, a, b, &mut name)?)
        }

        SyscallId::GetUartMmioInfo => uart(me, a).map(done),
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
            shm_result(me, id, b, address, compat32)?;
            Ok(id)
        }
        SyscallId::ShmAllowPort => {
            let peer = ipc::port_owner(me, b)?;
            shm::allow(me, a, peer).map(done)
        }
        SyscallId::ShmMap => {
            let (address, size) = shm::map(me, a)?;
            shm_result(me, a, b, address, compat32)?;
            Ok(size)
        }
        SyscallId::ShmUnmap => shm::unmap(me, a).map(done),
        SyscallId::VmAllocate => proc::vm_allocate(me, a),
        SyscallId::VmProtect => proc::vm_protect(me, a, b, c).map(done),

        SyscallId::MapFirmware => map_firmware(me, a, b),
        SyscallId::GetHardwareText => hardware::read(me, a, b, c),
        SyscallId::KernelLog => log::read(me, a, b, c),
        SyscallId::ProcessList => process_list(me, a, b),
        SyscallId::ProcessStatus => process_status(me, a, b, c, d),
        SyscallId::ProcessKill => proc::kill(me, a as u64).map(done),
        SyscallId::PciDevices => pci_devices(me, a, b),
        SyscallId::SignalSetup => {
            let [caught, ignored, restart] = [b, c, d].map(|mask| mask as u32);
            sched::signal::setup(a, caught, ignored, restart);
            Ok(0)
        }
        SyscallId::SignalSend => signal::send(me, a as isize, b),
        // The architecture code sends `SignalReturn` to its own handler with the registers.
        SyscallId::SignalReturn => Err(errno::ENOSYS),
        SyscallId::SetProcessGroup => proc::set_group(me, a as u64, b as u64).map(done),
        SyscallId::GetProcessGroup => proc::group(me, a as u64).map(|group| group as usize),
        SyscallId::SignalMask => sched::signal::change_mask(a, b as u32)
            .map(|old| old as usize)
            .ok_or(errno::EINVAL),
        SyscallId::SignalWait => signal::wait(a as u32),
        SyscallId::SignalAlarm => Ok(sched::signal_timer(a, b, c == 1)),
        SyscallId::ProcessUser => proc::user(me, a as u64).map(|user| user as usize),
        SyscallId::SetChildUser => proc::set_child_user(me, a as u32).map(done),
        SyscallId::ProcessApp => {
            let (app, len) = proc::app(me, a as u64)?;
            user::write_value(me.space, b, &app)?;
            Ok(len)
        }
        SyscallId::SetChildApp => proc::set_child_app(me, a, b).map(done),
        SyscallId::CpuTimes => {
            let times: [u64; 8] = core::array::from_fn(sched::busy_ticks);
            user::write_value(me.space, a, &times)?;
            if b != 0 {
                user::write_value(me.space, b, &sched::load())?;
            }
            Ok(smp::online())
        }
        SyscallId::ThreadCreate => proc::thread_create(me, a, b, c, compat32),
        SyscallId::ThreadExit => proc::thread_exit(a),
        SyscallId::ThreadJoin => proc::thread_join(me, a, b, compat32).map(done),
        SyscallId::GetTid => Ok(proc::get_tid(me)),
        SyscallId::ThreadSleep => {
            if a == 0 {
                sched::yield_now();
            } else {
                let ticks = (a as u64 * u64::from(irq::TIMER_HZ)).div_ceil(1000).max(1);
                sched::block_until(irq::timer_ticks() + ticks);
            }
            Ok(0)
        }
        SyscallId::SpawnDriver => {
            let request = user::read_value(me.space, a)?;
            extensions::spawn_driver(me, request, b).map(|pid| pid as usize)
        }

        SyscallId::Swap => match a {
            SWAP_INFO => user::write_value(me.space, b, &swap::info()).map(done),
            SWAP_START => swap::start(me, b).map(done),
            SWAP_CHANGE => swap::change(me).map(done),
            SWAP_NEXT => {
                let job = swap::next(me, b, c == 0)?;
                user::write_value(me.space, d, &job).map(done)
            }
            _ => Err(errno::EINVAL),
        },

        SyscallId::Foreign => foreign::control(me, [a, b, c, d]),

        SyscallId::SpawnFor => spawn_for(me, a, b as u64, compat32),

        SyscallId::ShmPages => shm_pages(me, a, b, c, d),
        SyscallId::ShmAllowProcess => shm::allow(me, a, b as u64).map(done),
        SyscallId::ShmGrow => shm::grow(me, a, b).map(done),
        SyscallId::ShmMapAt => shm::map_at(me, a, b, c),
        SyscallId::ShmUnmapAt => shm::unmap_at(me, a, b).map(done),
        SyscallId::KernelConsole => console::run(me, a).map(done),
        SyscallId::PciControl => pci_control(me, a).map(done),
        SyscallId::GetFbMmioInfo => {
            let info = screen(me)?;
            user::write_value(me.space, a, &info).map(done)
        }

        SyscallId::GetAudioMmioInfo | SyscallId::GetUsbMmioInfo => {
            let info = controller(me, b)?;
            user::write_value(me.space, a, &info).map(done)
        }

        // No process has been granted these devices yet.
        SyscallId::MapFbPhys
        | SyscallId::GetI2cMmioInfo
        | SyscallId::GetV3dMmioInfo
        | SyscallId::MapGpuMem
        | SyscallId::GpuShmPhys => Err(errno::EPERM),
    }
}

// The calls below have large local values. They are separate functions, kept out of `run`, so
// that their memory is on the kernel stack only while they run, and not under every system call.

#[inline(never)]
fn uart(me: Current, to: usize) -> Result<(), isize> {
    let devices = proc::devices(me.pid);
    let mut serial = devices.iter().filter(|d| d.kind == DeviceKind::Serial);
    let device = serial.next().ok_or(errno::EPERM)?;
    let info = UartMmioInfo {
        virt_base: device.ports[0].start.into(),
        kind: UartKind::Ns16550IoPort as u32,
        irq_num: device.irq.into(),
    };
    user::write_value(me.space, to, &info)
}

#[inline(never)]
fn map_firmware(me: Current, phys: usize, bytes: usize) -> Result<usize, isize> {
    let devices = proc::devices(me.pid);
    let allowed = devices
        .iter()
        .any(|device| device.kind == DeviceKind::Firmware);
    if !allowed || !board::is_firmware(phys as u64, bytes) {
        return Err(errno::EPERM);
    }
    proc::map_device(me, phys as u64, bytes, Access::Device)
}

#[inline(never)]
fn process_list(me: Current, to: usize, most: usize) -> Result<usize, isize> {
    let mut all = [ProcessInfo::default(); proc::MAX_PROCESSES];
    let count = proc::list(&mut all).min(most);
    for (i, info) in all[..count].iter_mut().enumerate() {
        info.memory_kib += (shm::made_by(info.pid.into()) / 1024) as u32;
        user::write_value(me.space, to + i * size_of::<ProcessInfo>(), info)?;
    }
    Ok(count)
}

/// See [`SyscallId::SpawnFor`].
#[inline(never)]
fn spawn_for(me: Current, request: usize, parent: u64, compat32: bool) -> Result<usize, isize> {
    let request = read_spawn_request(me, request, compat32)?;
    proc::spawn_for(me, request, parent).map(|pid| pid as usize)
}

/// See [`SyscallId::ProcessStatus`].
#[inline(never)]
fn process_status(
    me: Current,
    pid: usize,
    to: usize,
    start_to: usize,
    most: usize,
) -> Result<usize, isize> {
    let pid = pid as u64;
    let mut start = [0; START_INFO_MAX];
    let (mut status, start) = proc::status(me, pid, (most > 0).then_some(&mut start))?;
    status.memory_kib += (shm::made_by(pid) / 1024) as u32;
    if to != 0 {
        user::write_value(me.space, to, &status)?;
    }
    user::write(me.space, start_to, &start[..start.len().min(most)])?;
    Ok(start.len())
}

#[inline(never)]
fn pci_devices(me: Current, to: usize, most: usize) -> Result<usize, isize> {
    let mut all = [PciDeviceInfo::default(); hal_core::OTHER_DEVICES];
    let count = extensions::list(&mut all).min(most);
    for (i, info) in all[..count].iter().enumerate() {
        user::write_value(me.space, to + i * size_of::<PciDeviceInfo>(), info)?;
    }
    Ok(count)
}

/// PCI BAR inspection/mapping (including 64-bit BARs and PAT Write-Combining), safe config-space
/// access, and MSI interrupt setup for a Ring-3 `.dkex` driver's own assigned PCI device.
#[inline(never)]
fn pci_control(me: Current, req_ptr: usize) -> Result<(), isize> {
    const MAX_MAP_BYTES: usize = if cfg!(target_pointer_width = "64") {
        512 << 20
    } else {
        64 << 20
    };
    let mut req: PciRequest = user::read_value(me.space, req_ptr)?;
    let devices = proc::devices(me.pid);
    let pci_id = devices
        .iter()
        .filter_map(|d| match d.kind {
            DeviceKind::Pci(id) => Some(id),
            _ => None,
        })
        .nth(req.device_index as usize)
        .ok_or(errno::EPERM)?;
    match req.op {
        PCI_OP_BAR_INFO => {
            let bar = u8::try_from(req.bar_or_offset).map_err(|_| errno::EINVAL)?;
            let info = board::pci_bar_info(pci_id.address, bar).ok_or(errno::ENOENT)?;
            req.arg0 = info.phys;
            req.arg1 = info.size;
            req.flags = info.flags;
        }
        PCI_OP_MAP_BAR => {
            let bar = u8::try_from(req.bar_or_offset).map_err(|_| errno::EINVAL)?;
            let info = board::pci_bar_info(pci_id.address, bar).ok_or(errno::ENOENT)?;
            if info.flags & PCI_BAR_IO != 0 {
                return Err(errno::EINVAL);
            }
            let offset = req.arg0;
            if offset >= info.size {
                return Err(errno::EINVAL);
            }
            let avail = info.size - offset;
            let wanted = if req.arg1 == 0 {
                avail.min(MAX_MAP_BYTES as u64)
            } else {
                req.arg1
            };
            if wanted == 0 || wanted > avail || wanted > MAX_MAP_BYTES as u64 {
                return Err(errno::EINVAL);
            }
            let phys = info.phys.checked_add(offset).ok_or(errno::EINVAL)?;
            let access = if req.flags & PCI_MAP_WC != 0 {
                Access::Screen
            } else {
                Access::Device
            };
            let virt = proc::map_device(me, phys, wanted as usize, access)?;
            req.arg0 = virt as u64;
            req.arg1 = wanted;
        }
        PCI_OP_CFG_READ => {
            let offset = u8::try_from(req.bar_or_offset).map_err(|_| errno::EINVAL)?;
            if offset & 3 != 0 {
                return Err(errno::EINVAL);
            }
            req.arg0 = u64::from(board::pci_read_config(pci_id.address, offset));
        }
        PCI_OP_CFG_WRITE => {
            let offset = u8::try_from(req.bar_or_offset).map_err(|_| errno::EINVAL)?;
            // Allow Command (0x04) and capability/vendor-specific space (>= 0x40), never BARs.
            if offset & 3 != 0 || (offset != 0x04 && offset < 0x40) {
                return Err(errno::EPERM);
            }
            board::pci_write_config(pci_id.address, offset, req.arg0 as u32);
        }
        PCI_OP_ENABLE_MSI => {
            if board::local_irq().is_none() {
                return Err(errno::ENODEV);
            }
            let port = usize::try_from(req.arg0).map_err(|_| errno::EINVAL)?;
            let irq = ipc::alloc_msi(me.pid, port)?;
            let vector = 32 + irq;
            if !board::pci_enable_msi(pci_id.address, vector) {
                ipc::free_msi(me.pid, irq);
                return Err(errno::ENODEV);
            }
            req.arg0 = u64::from(irq);
        }
        _ => return Err(errno::EINVAL),
    }
    user::write_value(me.space, req_ptr, &req)
}

/// Tells a driver which pages shared memory has, so that its device can use them.
#[inline(never)]
fn shm_pages(me: Current, id: usize, to: usize, first: usize, most: usize) -> Result<usize, isize> {
    let devices = proc::devices(me.pid);
    if !devices
        .iter()
        .any(|device| matches!(device.kind, DeviceKind::Pci(_)))
    {
        return Err(errno::EPERM);
    }
    let mut written = 0;
    while written < most {
        let mut part = [0u32; 64];
        let room = part.len().min(most - written);
        let count = shm::pages(me, id, first.saturating_add(written), &mut part[..room])?;
        if count == 0 {
            break;
        }
        for (i, page) in part[..count].iter().enumerate() {
            user::write_value(me.space, to + (written + i) * size_of::<u32>(), page)?;
        }
        written += count;
    }
    Ok(written)
}

/// Tells the program where a shared region is, or undoes the mapping.
fn shm_result(
    me: Current,
    id: usize,
    to: usize,
    address: usize,
    compat32: bool,
) -> Result<(), isize> {
    let written = if compat32 {
        user::write_value(me.space, to, &(address as u32))
    } else {
        user::write_value(me.space, to, &address)
    };
    written.inspect_err(|_| {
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

fn screen(me: Current) -> Result<ScreenInfo, isize> {
    let devices = proc::devices(me.pid);
    let find = |device: &Device| match (device.kind, device.memory) {
        (DeviceKind::Screen(screen), Some((_, bytes))) => Some((screen, bytes, device.ports[0])),
        _ => None,
    };
    let (screen, bytes, ports) = devices.iter().find_map(find).ok_or(errno::EPERM)?;
    let virt_base = proc::map_device(me, screen.addr, bytes, Access::Screen)?;
    let mut blitter = delta_abi::BlitterInfo::default();
    for device in devices.iter() {
        if let (DeviceKind::Blitter(info), Some((phys, bytes))) = (device.kind, device.memory) {
            // Pages of the blitter's ring, Forcewake request/ack, and 3D RCS0 ring (Haswell).
            const PAGES: [u64; 3] = [0x2_2000, 0xA000, 0x13_0000];
            const RCS_PAGE: u64 = 0x0_2000;
            let mut engine = [0; 3];
            let mut rcs = 0;
            if info.engine != 0 {
                for (place, page) in engine.iter_mut().zip(PAGES) {
                    let phys = info.engine + page;
                    *place = proc::map_device(me, phys, PAGE_SIZE, Access::Device)?;
                }
                rcs = proc::map_device(me, info.engine + RCS_PAGE, PAGE_SIZE, Access::Device)?;
            }
            blitter = delta_abi::BlitterInfo {
                registers: proc::map_device(me, phys, bytes, Access::Device)?,
                memory: proc::map_device(me, info.addr, info.bytes, Access::Screen)?,
                bytes: info.bytes,
                place: info.place,
                screen: info.screen,
                pipe: info.pipe,
                flips: info.flips.into(),
                engine,
                rcs,
            };
        }
    }
    Ok(ScreenInfo {
        virt_base,
        width: screen.width,
        height: screen.height,
        pitch: screen.pitch,
        bpp: screen.bpp.into(),
        colors: screen.colors.map(|(shift, bits)| [shift, bits]),
        mode_ports: ports.start,
        blitter,
        bytes,
    })
}

/// Number `index` of the caller's sound or USB controllers.
fn controller(me: Current, index: usize) -> Result<ControllerInfo, isize> {
    let devices = proc::devices(me.pid);
    let device = devices.iter().nth(index).ok_or(errno::ENODEV)?;
    let (kind, virt_base) = match (device.kind, device.memory) {
        (DeviceKind::Ac97, _) => {
            let [mixer, controller, _] = device.ports.map(|p| usize::from(p.start));
            (AUDIO_AC97, mixer | controller << 16)
        }
        (DeviceKind::Uhci, _) => (USB_UHCI, device.ports[0].start.into()),
        (DeviceKind::Rtl8139, _) => (NET_RTL8139, device.ports[0].start.into()),
        (DeviceKind::Pci(_), Some((phys, bytes))) => (
            PCI_DEVICE,
            proc::map_device(me, phys, bytes, Access::Device)?,
        ),
        (DeviceKind::Pci(_), None) => (PCI_DEVICE, device.ports[0].start.into()),
        (kind, Some((phys, bytes))) => {
            let kind = match kind {
                DeviceKind::Hda => AUDIO_HDA,
                DeviceKind::Ohci => USB_OHCI,
                DeviceKind::Ehci => USB_EHCI,
                DeviceKind::Xhci => USB_XHCI,
                DeviceKind::I2c => I2C_DW,
                DeviceKind::Firmware => FIRMWARE_TABLE,
                DeviceKind::E1000 => NET_E1000,
                DeviceKind::Rtl8169 => NET_RTL8169,
                DeviceKind::Igb => NET_IGB,
                DeviceKind::E100 => NET_E100,
                DeviceKind::Atheros => NET_ATHEROS,
                DeviceKind::AtherosFast => NET_ATHEROS_FAST,
                DeviceKind::CardReader => SD_STANDARD,
                DeviceKind::RealtekReader => SD_REALTEK,
                _ => return Err(errno::ENODEV),
            };
            (kind, proc::map_device(me, phys, bytes, Access::Device)?)
        }
        _ => return Err(errno::ENODEV),
    };
    Ok(ControllerInfo {
        virt_base,
        kind,
        irq_num: device.irq.into(),
    })
}

/// Number `index` of the caller's disk controllers.
fn disk_controller(me: Current, index: usize) -> Result<SdMmioInfo, isize> {
    let devices = proc::devices(me.pid);
    let device = devices.iter().nth(index).ok_or(errno::ENODEV)?;
    let map = |access| {
        let (phys, bytes) = device.memory.ok_or(errno::ENODEV)?;
        proc::map_device(me, phys, bytes, access)
    };
    let mut irq_num = device.irq.into();
    let (kind, virt_base) = match device.kind {
        DeviceKind::Ide => {
            let [command, control, dma] = device.ports.map(|p| usize::from(p.start));
            (DISK_IDE | (dma as u32) << 16, command | control << 16)
        }
        DeviceKind::Ahci => (DISK_AHCI, map(Access::Device)?),
        DeviceKind::Nvme => (DISK_NVME, map(Access::Device)?),
        DeviceKind::RamDisk => {
            irq_num = device.memory.map_or(0, |(_, bytes)| bytes as u32 / 512);
            (DISK_RAM, map(Access::ReadWrite)?)
        }
        _ => return Err(errno::ENODEV),
    };
    Ok(SdMmioInfo {
        virt_base,
        irq_num,
        kind,
    })
}

/// `WaitPid`: the exit code of a child; with pid `0` (any child) its pid goes to `pid_out`.
fn wait(
    me: Current,
    pid: u64,
    flags: usize,
    pid_out: usize,
    compat32: bool,
) -> Result<usize, isize> {
    let (found, code) = proc::wait(me, pid, flags)?;
    if pid == 0 && pid_out != 0 {
        if compat32 {
            user::write_value(me.space, pid_out, &(found as u32))?;
        } else {
            user::write_value(me.space, pid_out, &(found as usize))?;
        }
    }
    Ok(code)
}
