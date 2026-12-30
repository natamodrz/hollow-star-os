#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]

//! Charge of the battery and brightness of the screen (`svc.power`), with the ACPI code of the
//! BIOS. Runs in Ring 3, and ends on computers that have neither.

mod hardware;

use core::slice::from_raw_parts_mut;

use hardware::Hardware;
use libaml::battery::{Batteries, Status};
use libaml::display::{Change, Displays};
use libaml::{Aml, Memory, Node, Value};
use libdelta::delta_abi::power::{
    BRIGHTNESS_DOWN, BRIGHTNESS_SET, BRIGHTNESS_UP, BatteryEntry, BrightnessPacket, MAX_BATTERIES,
    MSG_POWER_ACK, MSG_POWER_BATTERIES, MSG_POWER_BRIGHTNESS, MSG_POWER_CODE, MSG_POWER_STATUS,
    POWER_FLAG_CHARGING, POWER_FLAG_EXTERNAL, PowerBatteriesPacket, PowerCodePacket,
    PowerStatusPacket,
};
use libdelta::delta_abi::{
    IpcMessage, KbdDiagPacket, MSG_KBD_DIAG, SVC_DESKTOP, SVC_POWER, SVC_SOUNDS, errno, pack_msg,
    unpack_msg,
};
use libdelta::{
    Result, firmware_table, firmware_table_at, port_create, port_recv_timeout, port_reply,
    port_send, println, service_lookup, service_register, sleep, uptime_ms, vm_allocate,
};

const NODES: usize = 20_000;
const BYTES: usize = 128 << 10;
const VALUES: usize = 16_384;
/// Most tables with code. Laptops have up to about 15.
const MAX_TABLES: usize = 32;
/// Of every table, before its contents.
const HEADER: usize = 36;
const PAGE: usize = 4096;
/// How often the battery is asked.
const CHECK_MS: u64 = 10_000;
/// How often the embedded controller is asked for events, and how many are answered at once.
const EVENT_MS: usize = 100;
const EVENTS: usize = 8;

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

/// All tables with code, the main one first, and their number.
fn tables() -> ([&'static [u8]; MAX_TABLES], usize) {
    let mut all: [&[u8]; MAX_TABLES] = [&[]; MAX_TABLES];
    let mut count = 0;
    let mut add = |table: &'static [u8]| {
        // Most tables are in both lists, and the first ones also came from the kernel.
        let code = table.starts_with(b"DSDT") || table.starts_with(b"SSDT");
        if code && count < MAX_TABLES && !all[..count].contains(&table) {
            all[count] = table;
            count += 1;
        }
    };
    let direct = || (0..).map_while(|index| firmware_table(index).ok());
    direct().for_each(&mut add);
    for list in direct() {
        let size = match list.get(..4) {
            Some(b"RSDT") => 4,
            Some(b"XSDT") => 8,
            _ => continue,
        };
        for entry in list[HEADER..].chunks_exact(size) {
            let mut address = [0; 8];
            address[..size].copy_from_slice(entry);
            match firmware_table_at(u64::from_le_bytes(address)) {
                Ok(table) => add(table),
                Err(code) => println!("[power]  A table cannot be read: error {code}"),
            }
        }
    }
    (all, count)
}

fn serve() -> Result<()> {
    let (tables, count) = tables();
    let tables = &tables[..count];
    let code = allocate(tables.iter().map(|table| table.len()).sum(), 0)?;
    let mut end = 0;
    for table in tables {
        code[end..end + table.len()].copy_from_slice(table);
        end += table.len();
    }
    let memory = Memory {
        nodes: allocate(NODES, Node::default())?,
        bytes: allocate(BYTES, 0)?,
        values: allocate(VALUES, Value::None)?,
    };
    let mut aml = Aml::new(code, memory, Hardware::default()).map_err(|_| errno::ENOMEM)?;
    let (mut start, mut broken) = (0, 0);
    while let Some(length) = code.get(start + 4..start + 8) {
        if let Err(error) = aml.load(start) {
            println!("[power]  Table at {start:#x}: {error:?}");
            broken += 1;
        }
        start += u32::from_le_bytes([length[0], length[1], length[2], length[3]]).max(8) as usize;
    }
    // First, because it prepares the embedded controller, which the screen may need too.
    let batteries = Batteries::find(&mut aml);
    let mut displays = Displays::find(&mut aml);
    let batteries = match batteries {
        Some(batteries) => batteries,
        None if displays.is_some() => Batteries::default(),
        // The battery may be in a part that was left out, which the tests must be able to tell.
        None if broken + aml.skipped > 0 => Batteries::default(),
        None => return Err(errno::ENODEV),
    };
    if let Some((name, error)) = batteries.trouble {
        println!("[power]  {}: {error:x?}", name.escape_ascii());
    }

    let port = port_create(8)?;
    service_register(SVC_POWER, port)?;
    let mut status = batteries.status(&mut aml);
    println!(
        "[power]  Battery: {} ({}), {}%, {} mV ({} tables, {} names, {} parts left out)",
        if status.present { "yes" } else { "no" },
        status.count,
        status.percent,
        status.millivolts,
        count,
        aml.nodes(),
        aml.skipped
    );
    if let Some(displays) = &displays {
        println!(
            "[power]  Brightness of the screen: {}%",
            displays.brightness
        );
    }
    report(&status);
    let mut checked = uptime_ms();
    loop {
        if let Ok(msg) = port_recv_timeout(port, EVENT_MS) {
            let reply = match msg.tag {
                MSG_POWER_STATUS => pack_msg(MSG_POWER_ACK, &packet(&status)),
                MSG_POWER_BATTERIES => pack_msg(MSG_POWER_ACK, &batteries_packet(&status)),
                MSG_KBD_DIAG => pack_msg(MSG_POWER_ACK, &problem(&status, aml.skipped)),
                MSG_POWER_BRIGHTNESS => {
                    let change = unpack_msg(&msg).and_then(|ask: BrightnessPacket| {
                        Some(match ask.change {
                            BRIGHTNESS_DOWN => Change::Down,
                            BRIGHTNESS_UP => Change::Up,
                            BRIGHTNESS_SET => Change::To(ask.percent),
                            _ => return None,
                        })
                    });
                    if let Some(change) = change {
                        set_brightness(&mut displays, &mut aml, change);
                    }
                    pack_msg(MSG_POWER_ACK, &brightness(&displays))
                }
                MSG_POWER_CODE => {
                    let offset =
                        unpack_msg(&msg).map_or(u32::MAX, |ask: PowerCodePacket| ask.offset);
                    pack_msg(MSG_POWER_ACK, &part(code, offset))
                }
                _ => IpcMessage::new(MSG_POWER_ACK),
            };
            let _ = port_reply(&msg, &reply);
        }
        let mut changed = false;
        for _ in 0..EVENTS {
            let Some(event) = aml.machine.event() else {
                break;
            };
            aml.controller_event(event);
            changed = true;
        }
        while let Some(notice) = aml.notice() {
            let key = displays.as_ref().and_then(|d| d.key(&aml, notice));
            if let Some(change) = key {
                set_brightness(&mut displays, &mut aml, change);
            } else {
                // ACPI battery/dock hot-plug or status Notify (0x00/0x01/0x03/0x80/0x81).
                changed = true;
            }
        }
        if changed || uptime_ms() - checked >= CHECK_MS {
            let old = core::mem::replace(&mut status, batteries.status(&mut aml));
            checked = uptime_ms();
            if old.count != status.count {
                println!(
                    "[power]  Batteries changed: {} -> {} present ({}%)",
                    old.count, status.count, status.percent
                );
            }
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

fn batteries_packet(status: &Status) -> PowerBatteriesPacket {
    let external = if status.external {
        POWER_FLAG_EXTERNAL
    } else {
        0
    };
    let mut entries = [BatteryEntry::default(); MAX_BATTERIES];
    for (dst, src) in entries.iter_mut().zip(status.slots) {
        if src.present {
            let charging = if src.charging { POWER_FLAG_CHARGING } else { 0 };
            *dst = BatteryEntry {
                present: 1,
                percent: src.percent,
                flags: charging | external,
                _pad: 0,
                millivolts: src.millivolts,
                _pad2: 0,
            };
        }
    }
    PowerBatteriesPacket {
        count: status.count,
        external: status.external.into(),
        _pad: [0; 2],
        entries,
    }
}

fn brightness(displays: &Option<Displays>) -> BrightnessPacket {
    BrightnessPacket {
        percent: displays.as_ref().map_or(0, |displays| displays.brightness),
        ..BrightnessPacket::default()
    }
}

/// Tells the desktop when the brightness has changed.
fn set_brightness(displays: &mut Option<Displays>, aml: &mut Aml<Hardware>, change: Change) {
    let changed = displays.as_mut().is_some_and(|d| d.change(aml, change));
    if changed && let Ok(desktop) = service_lookup(SVC_DESKTOP) {
        let packet = brightness(displays);
        let _ = port_send(desktop, &pack_msg(MSG_POWER_BRIGHTNESS, &packet));
    }
}

/// Part of the code of the BIOS.
fn part(code: &[u8], offset: u32) -> PowerCodePacket {
    let mut part = PowerCodePacket::at(offset);
    let rest = code.get(offset as usize..).unwrap_or(&[]);
    for (to, from) in part.bytes.iter_mut().zip(rest) {
        *to = *from;
        part.len += 1;
    }
    part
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
