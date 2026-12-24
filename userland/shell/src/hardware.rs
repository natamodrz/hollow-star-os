//! Commands close to the hardware, which the kernel only does for this console.

use libdelta::delta_abi::{
    MSG_SD_INFO, MSG_SD_READ, ProcessInfo, SVC_BLK, SdIoPacket, errno, kernel_console as ask,
    pack_msg, unpack_msg,
};
use libdelta::{Result, Shm, kernel_console, port_call, print, println, service_lookup};

const SECTOR: usize = 512;

/// Returns whether `command` is one of these.
pub fn run(command: &str, rest: &str) -> Result<bool> {
    let mut words = rest.split_whitespace();
    let mut next = || words.next();
    match command {
        "mem" => {
            let from = number(next())?;
            let bytes = next().map_or(Ok(256), parse)?;
            memory(from, bytes)?;
        }
        "poke" => {
            let (place, value) = (number(next())?, number(next())?);
            let size = size(next(), 4)?;
            fits(value, size)?;
            kernel_console(ask::WRITE_MEMORY, size, place, value)?;
        }
        "in" => {
            let port = number(next())?;
            let size = size(next(), 1)?;
            let value = kernel_console(ask::READ_PORT, size, port, 0)?;
            println!("{value:#0width$x}", width = 2 + size as usize * 2);
        }
        "out" => {
            let (port, value) = (number(next())?, number(next())?);
            let size = size(next(), 1)?;
            fits(value, size)?;
            kernel_console(ask::WRITE_PORT, size, port, value)?;
        }
        "pci" => match next() {
            None => devices()?,
            Some(name) => {
                let device = device(name).ok_or(errno::EINVAL)?;
                match (next(), next()) {
                    (None, _) => settings(device)?,
                    (Some(offset), value) => {
                        let offset = parse(offset)?;
                        if offset > 0xFC || offset % 4 != 0 {
                            return Err(errno::EINVAL);
                        }
                        match value {
                            None => println!("{:#010x}", read_pci(device | offset)?),
                            Some(value) => {
                                let value = parse(value)?;
                                fits(value, 4)?;
                                kernel_console(ask::WRITE_PCI, 4, device | offset, value)?;
                            }
                        }
                    }
                }
            }
        },
        "msr" => {
            let place = number(next())?;
            match next() {
                None => println!("{:#018x}", kernel_console(ask::READ_MSR, 0, place, 0)?),
                Some(value) => {
                    kernel_console(ask::WRITE_MSR, 0, place, parse(value)?)?;
                }
            }
        }
        "cpuid" => match next() {
            None => {
                processor(0, 0);
                processor(1, 0);
                processor(0x8000_0001, 0);
            }
            Some(leaf) => {
                let part = |value| u32::try_from(value).map_err(|_| errno::EINVAL);
                let leaf = part(parse(leaf)?)?;
                processor(leaf, part(next().map_or(Ok(0), parse)?)?);
            }
        },
        "regs" => {
            for register in [0, 2, 3, 4] {
                let value = kernel_console(ask::READ_CONTROL, 0, register, 0)?;
                println!("cr{register} {value:#018x}");
            }
        }
        "sector" => sector(number(next())?, number(next())?)?,
        "ps" => processes()?,
        "kill" => {
            kernel_console(ask::END_PROCESS, 0, number(next())?, 0)?;
        }
        "log" => crate::print_text(libdelta::kernel_log(&mut [0; 16 * 1024])?),
        "hw" => print!("{}", libdelta::hardware_text(&mut [0; 4096])?),
        "crash" => {
            kernel_console(ask::CRASH, 0, 0, 0)?;
        }
        _ => return Ok(false),
    }
    Ok(true)
}

fn parse(word: &str) -> Result<u64> {
    let number = match word.strip_prefix("0x").or(word.strip_prefix("0X")) {
        Some(digits) => u64::from_str_radix(digits, 16),
        None => word.parse(),
    };
    number.map_err(|_| errno::EINVAL)
}

fn number(word: Option<&str>) -> Result<u64> {
    parse(word.ok_or(errno::EINVAL)?)
}

fn size(word: Option<&str>, usual: u32) -> Result<u32> {
    match word {
        None => Ok(usual),
        Some("1") => Ok(1),
        Some("2") => Ok(2),
        Some("4") => Ok(4),
        Some(_) => Err(errno::EINVAL),
    }
}

/// Refuses a value that would lose its upper part.
fn fits(value: u64, size: u32) -> Result<()> {
    match value >> (size * 8) {
        0 => Ok(()),
        _ => Err(errno::EINVAL),
    }
}

/// Bytes in lines of 16, with their characters.
fn dump(start: u64, data: &[u8]) {
    for (i, line) in data.chunks(16).enumerate() {
        print!("{:010x} ", start + i as u64 * 16);
        for at in 0..16 {
            let gap = if at == 8 { " " } else { "" };
            match line.get(at) {
                Some(byte) => print!("{gap} {byte:02x}"),
                None => print!("{gap}   "),
            }
        }
        let mut text = [b'.'; 16];
        for (place, byte) in text.iter_mut().zip(line) {
            if (b' '..=b'~').contains(byte) {
                *place = *byte;
            }
        }
        println!(
            "  {}",
            core::str::from_utf8(&text[..line.len()]).unwrap_or("")
        );
    }
}

fn memory(from: u64, bytes: u64) -> Result<()> {
    // Whole words, which registers of devices need.
    let from = from & !3;
    let end = from
        .checked_add(bytes.min(64 * 1024))
        .ok_or(errno::EINVAL)?;
    let mut place = from;
    while place < end {
        let mut line = [0; 16];
        let count = ((end - place).min(16) as usize).next_multiple_of(4);
        for (i, word) in line[..count].chunks_mut(4).enumerate() {
            let value = kernel_console(ask::READ_MEMORY, 4, place + i as u64 * 4, 0)?;
            word.copy_from_slice(&(value as u32).to_le_bytes());
        }
        dump(place, &line[..count]);
        place += 16;
    }
    Ok(())
}

/// `<bus>:<device>.<function>`, hexadecimal like everywhere else, as the kernel wants it.
fn device(name: &str) -> Option<u64> {
    let (bus, rest) = name.split_once(':')?;
    let (device, function) = rest.split_once('.')?;
    let part = |text: &str, end: u64| {
        let value = u64::from_str_radix(text, 16).ok();
        value.filter(|value| *value < end)
    };
    Some(part(bus, 256)? << 16 | part(device, 32)? << 11 | part(function, 8)? << 8)
}

fn read_pci(place: u64) -> Result<u32> {
    kernel_console(ask::READ_PCI, 4, place, 0).map(|value| value as u32)
}

fn devices() -> Result<()> {
    for slot in 0..256 * 32 {
        let first = slot << 11;
        if read_pci(first)? as u16 == 0xFFFF {
            continue;
        }
        // Whether there is more than one function.
        let count = if read_pci(first | 0x0C)? & 1 << 23 != 0 {
            8
        } else {
            1
        };
        for function in 0..count {
            let device = first | function << 8;
            let id = read_pci(device)?;
            if id as u16 == 0xFFFF {
                continue;
            }
            let (class, irq) = (read_pci(device | 8)? >> 8, read_pci(device | 0x3C)? & 0xFF);
            println!(
                "{:02x}:{:02x}.{function}  {:04x}:{:04x}  class {class:06x}  irq {irq}",
                slot >> 5,
                slot & 31,
                id & 0xFFFF,
                id >> 16
            );
        }
    }
    Ok(())
}

fn settings(device: u64) -> Result<()> {
    let mut data = [0; 256];
    for (i, word) in data.chunks_mut(4).enumerate() {
        word.copy_from_slice(&read_pci(device | (i as u64 * 4))?.to_le_bytes());
    }
    dump(0, &data);
    Ok(())
}

fn processor(leaf: u32, subleaf: u32) {
    #[cfg(target_arch = "x86")]
    use core::arch::x86::__cpuid_count;
    #[cfg(target_arch = "x86_64")]
    use core::arch::x86_64::__cpuid_count;
    let found = __cpuid_count(leaf, subleaf);
    println!(
        "{leaf:08x}.{subleaf}: eax {:08x} ebx {:08x} ecx {:08x} edx {:08x}",
        found.eax, found.ebx, found.ecx, found.edx
    );
}

fn sector(disk: u64, number: u64) -> Result<()> {
    let server = service_lookup(SVC_BLK)?;
    let buffer = Shm::new(SECTOR)?;
    buffer.allow(server)?;
    let request = |tag, lba| -> Result<SdIoPacket> {
        let packet = SdIoPacket {
            lba,
            shm_id: buffer.id() as u64,
            count: 1,
            status: i32::try_from(disk).map_err(|_| errno::EINVAL)?,
        };
        let reply = port_call(server, &pack_msg(tag, &packet))?;
        let reply: SdIoPacket = unpack_msg(&reply).ok_or(errno::EIO)?;
        match reply.status {
            0 => Ok(reply),
            _ => Err(errno::EIO),
        }
    };
    if number >= request(MSG_SD_INFO, 0).map_err(|_| errno::ENOENT)?.lba {
        return Err(errno::EINVAL);
    }
    request(MSG_SD_READ, number)?;
    dump(number.saturating_mul(SECTOR as u64), &buffer[..SECTOR]);
    Ok(())
}

fn processes() -> Result<()> {
    let mut all = [ProcessInfo::default(); 64];
    let count = libdelta::processes(&mut all)?;
    println!("  pid parent  user     cpu s   KiB  name");
    for process in &all[..count] {
        println!(
            "{:5} {:6} {:5} {:6}.{:02} {:6}  {}{}",
            process.pid,
            process.parent,
            process.user,
            process.ticks / 100,
            process.ticks % 100,
            process.memory_kib,
            process.name(),
            if process.system != 0 { " (system)" } else { "" }
        );
    }
    Ok(())
}
