//! PCI devices without a built-in driver, for drivers from `/system/Library/Extensions`.
//!
//! The board lists them while the kernel starts. `init` reads the drivers from the disk and
//! starts each with one device ([`spawn_driver`]); the kernel only checks that the device is
//! free and that `init` asks.

use delta_abi::{PciDeviceInfo, SpawnRequest, errno};
use hal_core::{Device, DeviceKind, OTHER_DEVICES};

use crate::board;
use crate::proc::{self, Current, INIT_PID};
use crate::sync::IrqSpinLock;

/// The devices, and the process of the driver that has each (0 if none).
static DEVICES: IrqSpinLock<[(Option<Device>, u64); OTHER_DEVICES]> =
    IrqSpinLock::new([(None, 0); OTHER_DEVICES]);

pub fn init(devices: [Option<Device>; OTHER_DEVICES]) {
    let mut all = DEVICES.lock();
    for (place, device) in all.iter_mut().zip(devices) {
        *place = (device, 0);
    }
}

/// How many there are, with their owners if still running.
pub fn list(out: &mut [PciDeviceInfo]) -> usize {
    let all = *DEVICES.lock();
    let mut count = 0;
    for ((device, owner), place) in all.iter().filter(|(d, _)| d.is_some()).zip(out) {
        let Some(Device {
            kind: DeviceKind::Pci(id),
            ports,
            memory,
            irq,
        }) = *device
        else {
            continue;
        };
        let (memory, memory_bytes) = memory.unwrap_or((0, 0));
        *place = PciDeviceInfo {
            vendor: id.vendor,
            product: id.product,
            class: id.class,
            owner: if proc::running(*owner) { *owner } else { 0 },
            memory,
            memory_bytes: memory_bytes as u64,
            port: ports[0].start,
            port_count: ports[0].count,
            irq,
            _pad: [0; 3],
        };
        count += 1;
    }
    count
}

/// Starts a driver from disk with device `index` of [`list`].
pub fn spawn_driver(me: Current, request: SpawnRequest, index: usize) -> Result<u64, isize> {
    if me.pid != INIT_PID {
        return Err(errno::EPERM);
    }
    let device = {
        let all = DEVICES.lock();
        let (device, owner) = all
            .iter()
            .filter(|(d, _)| d.is_some())
            .nth(index)
            .ok_or(errno::ENODEV)?;
        if proc::running(*owner) {
            return Err(errno::EBUSY);
        }
        device.ok_or(errno::ENODEV)?
    };
    if let DeviceKind::Pci(id) = device.kind {
        board::enable_pci(id.address);
    }
    let pid = proc::spawn_driver(me, request, device)?;
    let mut all = DEVICES.lock();
    if let Some(place) = all.iter_mut().find(|(d, _)| *d == Some(device)) {
        place.1 = pid;
    }
    Ok(pid)
}
