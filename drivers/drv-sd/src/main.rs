#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]

//! Memory card readers (`svc.sd`): those that follow the standard of the SD Association, and
//! Realtek RTS5227. Cards come and go like USB disks, and the file server asks for them in the
//! same way.

mod card;
mod realtek;
mod sdhci;

use card::{Card, Host};
use core::ptr::{read_volatile, write_volatile};
use libdelta::delta_abi::{
    ControllerInfo, IpcMessage, MSG_SD_ACK, MSG_SD_FLUSH, MSG_SD_INFO, MSG_SD_READ, MSG_SD_WRITE,
    SD_REALTEK, SD_STANDARD, SVC_SD, SdIoPacket, errno, pack_msg, unpack_msg,
};
use libdelta::{
    Result, Shm, may_use_sectors, port_create, port_recv_timeout, port_reply, println,
    service_register, sleep, uptime_ms, usb_controller,
};
use libdelta_ui::sound::{self, Sound};
use realtek::Realtek;
use sdhci::Sdhci;

const SECTOR: usize = 512;
const MAX_READERS: usize = 4;
/// How often the readers are asked for a card.
const CHECK_MS: u64 = 500;
/// The card may still be moving.
const SETTLE_MS: usize = 150;
const TRIES: usize = 3;

/// Registers that the kernel mapped.
#[derive(Clone, Copy)]
pub struct Registers(usize);

impl Registers {
    pub fn read(self, offset: usize) -> u32 {
        // SAFETY: the kernel mapped all registers of the reader.
        unsafe { read_volatile((self.0 + offset) as *const u32) }
    }

    pub fn write(self, offset: usize, value: u32) {
        // SAFETY: as above. The reader only gets addresses of DMA pages.
        unsafe { write_volatile((self.0 + offset) as *mut u32, value) };
    }

    pub fn read_byte(self, offset: usize) -> u8 {
        // SAFETY: as above.
        unsafe { read_volatile((self.0 + offset) as *const u8) }
    }

    pub fn write_byte(self, offset: usize, value: u8) {
        // SAFETY: as above.
        unsafe { write_volatile((self.0 + offset) as *mut u8, value) };
    }

    pub fn read_half(self, offset: usize) -> u16 {
        // SAFETY: as above.
        unsafe { read_volatile((self.0 + offset) as *const u16) }
    }

    pub fn write_half(self, offset: usize, value: u16) {
        // SAFETY: as above.
        unsafe { write_volatile((self.0 + offset) as *mut u16, value) };
    }
}

/// Repeats `check` until it returns a value or `limit_ms` have passed.
pub fn wait<T>(limit_ms: u64, mut check: impl FnMut() -> Option<T>) -> Result<T> {
    // Most things take less time than a sleep.
    for _ in 0..4000 {
        if let Some(value) = check() {
            return Ok(value);
        }
        core::hint::spin_loop();
    }
    let end = uptime_ms() + limit_ms;
    loop {
        if let Some(value) = check() {
            return Ok(value);
        }
        if uptime_ms() > end {
            return Err(errno::EIO);
        }
        sleep(1);
    }
}

#[allow(
    clippy::large_enum_variant,
    reason = "there are only a few and no heap"
)]
enum AnyHost {
    Standard(Sdhci),
    Realtek(Realtek),
}

impl AnyHost {
    fn open(info: &ControllerInfo) -> Result<Self> {
        let registers = Registers(info.virt_base);
        match info.kind {
            SD_STANDARD => Sdhci::open(registers).map(Self::Standard),
            SD_REALTEK => Realtek::open(registers).map(Self::Realtek),
            _ => Err(errno::ENODEV),
        }
    }

    fn get(&mut self) -> &mut dyn Host {
        match self {
            Self::Standard(host) => host,
            Self::Realtek(host) => host,
        }
    }
}

struct Reader {
    host: AnyHost,
    /// Whether there was something in the reader at the last look.
    full: bool,
    card: Option<Card>,
    /// Number of the card for programs. Each new one gets another.
    number: u32,
}

impl Reader {
    /// Looks whether a card was put in or taken out.
    fn check(&mut self, last_number: &mut u32) {
        let host = self.host.get();
        let mut full = host.present();
        if full == self.full && !self.card.as_ref().is_some_and(|card| card.lost) {
            return;
        }
        if self.card.take().is_some() {
            println!("[sd]     Card {} is gone", self.number);
            sound::play(Sound::Disconnect);
        }
        let _ = host.power(false);
        if full {
            sleep(SETTLE_MS);
            full = host.present();
        }
        self.full = full;
        if !full {
            return;
        }
        let mut result = Err(errno::EIO);
        for _ in 0..TRIES {
            result = Card::open(host);
            if result.is_ok() {
                break;
            }
            let _ = host.power(false);
            sleep(20);
        }
        match result {
            Ok(card) => {
                *last_number += 1;
                self.number = *last_number;
                let name = core::str::from_utf8(&card.name).unwrap_or("").trim();
                let mib = card.sectors / 2048;
                println!("[sd]     Card {}: {name}, {mib} MiB", self.number);
                self.card = Some(card);
                sound::play(Sound::Connect);
            }
            Err(code) => println!("[sd]     A card does not answer: error {code}"),
        }
    }

    fn handle(&mut self, tag: u64, request: &mut SdIoPacket) -> Result<()> {
        let card = self.card.as_mut().ok_or(errno::ENODEV)?;
        let host = self.host.get();
        match tag {
            MSG_SD_INFO => {
                request.lba = card.sectors;
                // Sector size and flags in the places that Deck uses.
                request.count = SECTOR as u32;
                // The name is for those who bring memory for it.
                if request.shm_id != 0
                    && let Ok(mut memory) = Shm::open(request.shm_id as usize)
                    && let Some(place) = memory.first_chunk_mut()
                {
                    *place = card.name;
                }
                request.shm_id = card.flags();
                Ok(())
            }
            // Writing ends when the card has everything.
            MSG_SD_FLUSH => Ok(()),
            MSG_SD_READ | MSG_SD_WRITE => {
                let end = request.lba.checked_add(request.count.into());
                if end.is_none_or(|end| end > card.sectors) {
                    return Err(errno::EINVAL);
                }
                let mut memory = Shm::open(request.shm_id as usize)?;
                let bytes = request.count as usize * SECTOR;
                let data = memory.get_mut(..bytes).ok_or(errno::EINVAL)?;
                match tag {
                    MSG_SD_READ => card.read(host, request.lba, data),
                    _ => card.write(host, request.lba, data),
                }
            }
            _ => Err(errno::ENOSYS),
        }
    }
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    serve().map_or(1, |()| 0)
}

fn serve() -> Result<()> {
    let port = port_create(8)?;
    let mut readers = [const { None }; MAX_READERS];
    let controllers = (0..).map_while(|index| usb_controller(index).ok());
    // All memory is allocated first, because `init` compares free memory.
    for (place, info) in readers.iter_mut().zip(controllers) {
        match AnyHost::open(&info) {
            Ok(host) => {
                let name = match host {
                    AnyHost::Standard(_) => "standard",
                    AnyHost::Realtek(_) => "Realtek",
                };
                println!("[sd]     Card reader ({name})");
                *place = Some(Reader {
                    host,
                    full: false,
                    card: None,
                    number: 0,
                });
            }
            Err(code) => println!("[sd]     Card reader failed: error {code}"),
        }
    }
    service_register(SVC_SD, port)?;
    let mut last_number = 0;
    let mut next_check = 0;
    loop {
        if uptime_ms() >= next_check {
            for reader in readers.iter_mut().flatten() {
                reader.check(&mut last_number);
            }
            next_check = uptime_ms() + CHECK_MS;
        }
        let Ok(msg) = port_recv_timeout(port, CHECK_MS as usize) else {
            continue;
        };
        let mut reply = IpcMessage::new(MSG_SD_ACK);
        if let Some(mut request) = unpack_msg::<SdIoPacket>(&msg) {
            let allowed = msg.tag == MSG_SD_INFO || may_use_sectors(msg.sender_pid);
            let result = match allowed {
                true => answer(&mut readers, msg.tag, &mut request),
                false => Err(errno::EPERM),
            };
            request.status = result.err().unwrap_or(0) as i32;
            reply = pack_msg(MSG_SD_ACK, &request);
        }
        let _ = port_reply(&msg, &reply);
    }
}

fn answer(
    readers: &mut [Option<Reader>; MAX_READERS],
    tag: u64,
    request: &mut SdIoPacket,
) -> Result<()> {
    let mut cards = readers.iter_mut().flatten().filter(|r| r.card.is_some());
    if request.status < 0 {
        // The number of a card in the list of all cards.
        let index = (-1 - request.status) as usize;
        request.count = cards.nth(index).ok_or(errno::ENODEV)?.number;
        return Ok(());
    }
    let number = request.status as u32;
    let reader = cards.find(|reader| reader.number == number);
    reader.ok_or(errno::ENODEV)?.handle(tag, request)
}
