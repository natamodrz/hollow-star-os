//! Port 1 of the virtio console of QEMU (`virtio-serial-pci` with `disable-modern=on` and a
//! `virtserialport`) as a stream of bytes. Uses the old register layout in I/O ports of the virtio
//! specification 1.0, section 4.1.4.8.
//!
//! Port 0, a console, would be simpler, but QEMU drops what it sends while the other side is busy.

use core::arch::asm;
use core::ptr::{copy_nonoverlapping, read_volatile, write_volatile};
use core::sync::atomic::{Ordering, fence};

use libdelta::delta_abi::errno;
use libdelta::{Result, dma_page, uptime_ms, yield_now};

const PAGE: usize = 4096;

// Registers.
const GUEST_FEATURES: u16 = 4;
const QUEUE_PLACE: u16 = 8;
const QUEUE_SIZE: u16 = 12;
const QUEUE_SELECT: u16 = 14;
const QUEUE_NOTIFY: u16 = 16;
const STATUS: u16 = 18;
const REASON: u16 = 19;

// Queues. Port 0 has the first two, and we do not need what the device says about its ports.
const CONTROL: u16 = 3;
const RECEIVE: u16 = 4;
const SEND: u16 = 5;

/// Feature: more ports than one.
const SEVERAL_PORTS: u32 = 1 << 1;
/// Our port, and what the control queue says about it.
const PORT: u32 = 1;
const DEVICE_READY: u16 = 0;
const PORT_READY: u16 = 3;
const PORT_OPEN: u16 = 6;

const ACKNOWLEDGE: u8 = 1;
const DRIVER: u8 = 2;
const READY: u8 = 4;

/// The device writes to this buffer.
const DEVICE_WRITES: u16 = 2;
/// The device must not interrupt: its line may belong to another driver, so we ask it often.
const NO_INTERRUPT: u16 = 1;

/// Pages with data in each queue.
const BUFFERS: usize = 24;
/// Entries of the queues of ports and of those for control in QEMU. Their descriptors and offers fit
/// into one page, and the used ones into the next.
const ENTRIES: usize = 128;
const CONTROL_ENTRIES: usize = 32;
/// Tries to get two pages side by side.
const TRIES: usize = 64;
const TIMEOUT_MS: u64 = 5000;

fn input(port: u16) -> u32 {
    let value;
    // SAFETY: the kernel granted the ports of this device. They cannot affect our memory.
    unsafe { asm!("in eax, dx", in("dx") port, out("eax") value, options(nostack)) };
    value
}

fn input_byte(port: u16) -> u8 {
    let value;
    // SAFETY: as above.
    unsafe { asm!("in al, dx", in("dx") port, out("al") value, options(nostack)) };
    value
}

fn output(port: u16, value: u32) {
    // SAFETY: as above. The device only gets addresses of pages that the kernel gave us for it.
    unsafe { asm!("out dx, eax", in("dx") port, in("eax") value, options(nostack)) };
}

fn output_word(port: u16, value: u16) {
    // SAFETY: as above.
    unsafe { asm!("out dx, ax", in("dx") port, in("ax") value, options(nostack)) };
}

fn output_byte(port: u16, value: u8) {
    // SAFETY: as above.
    unsafe { asm!("out dx, al", in("dx") port, in("al") value, options(nostack)) };
}

struct Queue {
    number: u16,
    entries: usize,
    /// Page with the descriptors and, behind them, the ring of offered buffers.
    offers: usize,
    /// Page with the ring of used buffers.
    used: usize,
    buffers: [(usize, u64); BUFFERS],
    offered: u16,
    seen: u16,
}

impl Queue {
    /// `count`: buffers that get memory.
    fn new(base: u16, number: u16, entries: usize, count: usize) -> Result<Self> {
        output_word(base + QUEUE_SELECT, number);
        if input(base + QUEUE_SIZE) as u16 != entries as u16 {
            return Err(errno::ENODEV);
        }
        let mut first = dma_page()?;
        let mut tries = 0;
        let second = loop {
            let next = dma_page()?;
            if next.phys_addr as usize == first.phys_addr as usize + PAGE {
                break next;
            }
            tries += 1;
            if tries == TRIES {
                return Err(errno::ENOMEM);
            }
            first = next;
        };
        let mut buffers = [(0, 0); BUFFERS];
        for buffer in &mut buffers[..count] {
            let page = dma_page()?;
            *buffer = (page.user_va as usize, page.phys_addr as u64);
        }
        let queue = Self {
            number,
            entries,
            offers: first.user_va as usize,
            used: second.user_va as usize,
            buffers,
            offered: 0,
            seen: 0,
        };
        // SAFETY: the start of the ring of offers lies inside our page.
        unsafe { write_volatile((queue.offers + entries * 16) as *mut u16, NO_INTERRUPT) };
        output(base + QUEUE_PLACE, (first.phys_addr as usize / PAGE) as u32);
        Ok(queue)
    }

    /// Gives a buffer to the device.
    fn offer(&mut self, buffer: usize, bytes: usize, flags: u16) {
        let descriptor = self.offers + buffer * 16;
        let ring = self.offers + self.entries * 16;
        let slot = usize::from(self.offered) % self.entries;
        self.offered = self.offered.wrapping_add(1);
        // SAFETY: `buffer` is below BUFFERS and `slot` below the number of entries, so all places are
        // inside our page. The device reads them only after the new count, which comes last.
        unsafe {
            write_volatile(descriptor as *mut u64, self.buffers[buffer].1);
            write_volatile((descriptor + 8) as *mut u32, bytes as u32);
            write_volatile((descriptor + 12) as *mut u16, flags);
            write_volatile((ring + 4 + slot * 2) as *mut u16, buffer as u16);
            fence(Ordering::SeqCst);
            write_volatile((ring + 2) as *mut u16, self.offered);
        }
        fence(Ordering::SeqCst);
    }

    /// A buffer that the device has finished, and how many bytes it wrote.
    fn finished(&mut self) -> Option<(usize, usize)> {
        // SAFETY: the count and the entry lie inside our page, which the device writes.
        let (buffer, bytes) = unsafe {
            if read_volatile((self.used + 2) as *const u16) == self.seen {
                return None;
            }
            fence(Ordering::SeqCst);
            let entry = self.used + 4 + usize::from(self.seen) % self.entries * 8;
            (
                read_volatile(entry as *const u32),
                read_volatile((entry + 4) as *const u32),
            )
        };
        self.seen = self.seen.wrapping_add(1);
        Some((
            (buffer as usize).min(BUFFERS - 1),
            (bytes as usize).min(PAGE),
        ))
    }

    fn notify(&self, base: u16) {
        output_word(base + QUEUE_NOTIFY, self.number);
    }
}

pub struct Console {
    base: u16,
    receive: Queue,
    send: Queue,
    /// Buffer that is being read: number, length and what was read.
    current: Option<(usize, usize, usize)>,
    free: [bool; BUFFERS],
}

impl Console {
    pub fn open(base: u16) -> Result<Self> {
        output_byte(base + STATUS, 0);
        output_byte(base + STATUS, ACKNOWLEDGE);
        output_byte(base + STATUS, ACKNOWLEDGE | DRIVER);
        output(base + GUEST_FEATURES, SEVERAL_PORTS);
        let mut control = Queue::new(base, CONTROL, CONTROL_ENTRIES, 3)?;
        let mut console = Self {
            base,
            receive: Queue::new(base, RECEIVE, ENTRIES, BUFFERS)?,
            send: Queue::new(base, SEND, ENTRIES, BUFFERS)?,
            current: None,
            free: [true; BUFFERS],
        };
        output_byte(base + STATUS, ACKNOWLEDGE | DRIVER | READY);
        for buffer in 0..BUFFERS {
            console.receive.offer(buffer, PAGE, DEVICE_WRITES);
        }
        console.receive.notify(base);
        let news = [(0, DEVICE_READY), (PORT, PORT_READY), (PORT, PORT_OPEN)];
        for (buffer, (port, event)) in news.into_iter().enumerate() {
            let words = [port, u32::from(event) | 1 << 16];
            // SAFETY: the page of this buffer is new, and the device gets it afterwards.
            unsafe { write_volatile(control.buffers[buffer].0 as *mut [u32; 2], words) };
            control.offer(buffer, size_of_val(&words), 0);
            control.notify(base);
        }
        Ok(console)
    }

    /// Reads what has arrived into `target`, and returns how much.
    pub fn read(&mut self, target: &mut [u8]) -> usize {
        // Reading the reason ends an interrupt, which only a changed configuration can cause.
        let _ = input_byte(self.base + REASON);
        let mut filled = 0;
        while filled < target.len() {
            let Some((buffer, bytes, start)) = self.current.take().or_else(|| {
                let (buffer, bytes) = self.receive.finished()?;
                Some((buffer, bytes, 0))
            }) else {
                break;
            };
            let count = (bytes - start).min(target.len() - filled);
            let from = self.receive.buffers[buffer].0 + start;
            // SAFETY: the device has finished this page, `start + count` is at most its size, and
            // the target has room for `count` bytes.
            unsafe {
                copy_nonoverlapping(from as *const u8, target[filled..].as_mut_ptr(), count);
            }
            filled += count;
            if start + count < bytes {
                self.current = Some((buffer, bytes, start + count));
            } else {
                self.receive.offer(buffer, PAGE, DEVICE_WRITES);
                self.receive.notify(self.base);
            }
        }
        filled
    }

    /// Sends all of `data`. Fails if the computer does not read for some seconds.
    pub fn write(&mut self, mut data: &[u8]) -> Result<()> {
        let start = uptime_ms();
        while !data.is_empty() {
            while let Some((buffer, _)) = self.send.finished() {
                self.free[buffer] = true;
            }
            let Some(buffer) = self.free.iter().position(|free| *free) else {
                if uptime_ms() - start > TIMEOUT_MS {
                    return Err(errno::EIO);
                }
                yield_now();
                continue;
            };
            let (part, rest) = data.split_at(data.len().min(PAGE));
            // SAFETY: the page belongs to us until it is offered, and the part fits into it.
            unsafe {
                copy_nonoverlapping(
                    part.as_ptr(),
                    self.send.buffers[buffer].0 as *mut u8,
                    part.len(),
                );
            }
            self.free[buffer] = false;
            self.send.offer(buffer, part.len(), 0);
            self.send.notify(self.base);
            data = rest;
        }
        Ok(())
    }
}
