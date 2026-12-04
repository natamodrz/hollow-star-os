#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]

//! Charge of the battery (`svc.power`), read with the ACPI code of the BIOS. Runs in Ring 3, and
//! ends on computers without a battery.

mod hardware;

use core::slice::from_raw_parts_mut;

use hardware::Hardware;
use libaml::battery::{Batteries, Status};
use libaml::{Aml, Memory, Node, Value};
use libdelta::delta_abi::power::{
    MSG_POWER_ACK, MSG_POWER_STATUS, POWER_FLAG_CHARGING, POWER_FLAG_EXTERNAL, PowerStatusPacket,
};
use libdelta::delta_abi::{
    IpcMessage, KbdDiagPacket, MSG_KBD_DIAG, SVC_DESKTOP, SVC_POWER, SVC_SOUNDS, errno, pack_msg,
};
use libdelta::{
    Result, firmware_table, port_create, port_recv_timeout, port_reply, port_send, println,
    service_lookup, service_register, sleep, uptime_ms, vm_allocate,
};

const NODES: usize = 20_000;
const BYTES: usize = 128 << 10;
const VALUES: usize = 16_384;
const PAGE: usize = 4096;
/// How often the battery is asked.
const CHECK_MS: u64 = 10_000;

/// Memory that is never freed.
fn allocate<T: Copy>(count: usize, value: T) -> Result<&'static mut [T]> {
    let start = vm_allocate((count * size_of::<T>()).div_ceil(PAGE))?.cast::<T>();
    // SAFETY: the memory is new, large enough and starts at a page. All values are written first.
    unsafe {
        (0..count).for_each(|i| start.add(i).write(value));
        Ok(from_raw_parts_mut(start, count))
    }
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    // `init` compares free memory while the system starts.
    while service_lookup(SVC_SOUNDS).is_err() {
        sleep(500);
    }
    serve().map_or(1, |()| 0)
}

fn serve() -> Result<()> {
    let total = (0..).map_while(|index| firmware_table(index).ok().map(<[u8]>::len));
    let code = allocate(total.sum(), 0)?;
    let mut end = 0;
    for table in (0..).map_while(|index| firmware_table(index).ok()) {
        code[end..end + table.len()].copy_from_slice(table);
        end += table.len();
    }
    let memory = Memory {
        nodes: allocate(NODES, Node::default())?,
        bytes: allocate(BYTES, 0)?,
        values: allocate(VALUES, Value::None)?,
    };
    let mut aml = Aml::new(code, memory, Hardware::default()).map_err(|_| errno::ENOMEM)?;
    let mut start = 0;
    while let Some(length) = code.get(start + 4..start + 8) {
        if let Err(error) = aml.load(start) {
            println!("[power]  Table at {start:#x}: {error:?}");
        }
        start += u32::from_le_bytes([length[0], length[1], length[2], length[3]]).max(8) as usize;
    }
    let batteries = Batteries::find(&mut aml).ok_or(errno::ENODEV)?;

    let port = port_create(8)?;
    service_register(SVC_POWER, port)?;
    let mut status = batteries.status(&mut aml);
    report(&status);
    let mut checked = uptime_ms();
    loop {
        if let Ok(msg) = port_recv_timeout(port, CHECK_MS as usize) {
            let reply = match msg.tag {
                MSG_POWER_STATUS => pack_msg(MSG_POWER_ACK, &packet(&status)),
                MSG_KBD_DIAG => pack_msg(MSG_POWER_ACK, &problem(&status, aml.skipped)),
                _ => IpcMessage::new(MSG_POWER_ACK),
            };
            let _ = port_reply(&msg, &reply);
        }
        if uptime_ms() - checked >= CHECK_MS {
            let old = core::mem::replace(&mut status, batteries.status(&mut aml));
            checked = uptime_ms();
            if packet(&old) != packet(&status) {
                report(&status);
            }
        }
    }
}

fn packet(status: &Status) -> PowerStatusPacket {
    let charging = if status.charging {
        POWER_FLAG_CHARGING
    } else {
        0
    };
    let external = if status.external {
        POWER_FLAG_EXTERNAL
    } else {
        0
    };
    PowerStatusPacket {
        present: status.present.into(),
        percent: status.percent,
        flags: charging | external,
        millivolts: status.millivolts,
        ..PowerStatusPacket::default()
    }
}

/// Tells the desktop, which must not wait for slow hardware.
fn report(status: &Status) {
    if let Ok(desktop) = service_lookup(SVC_DESKTOP) {
        let _ = port_send(desktop, &pack_msg(MSG_POWER_STATUS, &packet(status)));
    }
}

/// Text about the last problem with the code of the BIOS.
fn problem(status: &Status, skipped: u32) -> KbdDiagPacket {
    use core::fmt::Write;

    let mut line = Line(KbdDiagPacket::empty());
    line.0.count = 1;
    let _ = match status.trouble {
        Some((name, error)) => write!(
            line,
            "{} {:?} {:x}, {skipped}",
            name.escape_ascii(),
            error.problem,
            error.at
        ),
        None => write!(line, "OK, {skipped}"),
    };
    line.0
}

struct Line(KbdDiagPacket);

impl core::fmt::Write for Line {
    fn write_str(&mut self, part: &str) -> core::fmt::Result {
        let start = usize::from(self.0.len);
        let room = self.0.text.get_mut(start..start + part.len());
        room.ok_or(core::fmt::Error)?
            .copy_from_slice(part.as_bytes());
        self.0.len += part.len() as u8;
        Ok(())
    }
}
