//! NVM Express (NVMe 1.0–2.0) PCIe SSD driver in Ring 3.
//!
//! Uses Admin Queue (QID 0) for controller/namespace discovery and a single I/O Submission +
//! Completion Queue pair (QID 1) with polling completion and PRP lists for transfers up to 64 KiB.

use core::cell::UnsafeCell;
use core::ptr::{copy_nonoverlapping, read_volatile, write_bytes, write_volatile};
use core::sync::atomic::{Ordering, compiler_fence};

use libdelta::delta_abi::{DmaPageInfo, errno};
use libdelta::{Result, dma_page, sleep, uptime_ms};

use crate::{MAX_SECTORS, Name, SECTOR};

const PAGE: usize = 4096;
const DATA_PAGES: usize = (MAX_SECTORS * SECTOR).div_ceil(PAGE);
/// Queue depth for Admin and I/O queues (fits in one 4 KiB page: 64 × 64 B = 4096 B).
const QUEUE_DEPTH: usize = 64;
const MAX_CONTROLLERS: usize = 4;

// NVMe controller register offsets (BAR0).
const REG_CAP: usize = 0x00;
const REG_CC: usize = 0x14;
const REG_CSTS: usize = 0x1C;
const REG_AQA: usize = 0x24;
const REG_ASQ: usize = 0x28;
const REG_ACQ: usize = 0x30;
const REG_DOORBELL_BASE: usize = 0x1000;

// CC bits.
const CC_EN: u32 = 1 << 0;
const CC_IOSQES_64B: u32 = 6 << 16;
const CC_IOCQES_16B: u32 = 4 << 20;

// CSTS bits.
const CSTS_RDY: u32 = 1 << 0;
const CSTS_CFS: u32 = 1 << 1;

// Admin opcodes.
const ADMIN_CREATE_IO_SQ: u8 = 0x01;
const ADMIN_CREATE_IO_CQ: u8 = 0x05;
const ADMIN_IDENTIFY: u8 = 0x06;

// NVM I/O opcodes.
const NVM_FLUSH: u8 = 0x00;
const NVM_WRITE: u8 = 0x01;
const NVM_READ: u8 = 0x02;

const CMD_TIMEOUT_MS: u64 = 5000;

/// 64-byte NVMe Submission Queue Entry.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SqEntry {
    cdw0: u32,
    nsid: u32,
    _rsvd: [u32; 2],
    mptr: u64,
    prp1: u64,
    prp2: u64,
    cdw10: u32,
    cdw11: u32,
    cdw12: u32,
    cdw13: u32,
    cdw14: u32,
    cdw15: u32,
}

/// 16-byte NVMe Completion Queue Entry.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CqEntry {
    dw0: u32,
    _dw1: u32,
    sq_head_id: u32,
    cid_status: u32,
}

struct Queue {
    qid: usize,
    sq: DmaPageInfo,
    cq: DmaPageInfo,
    depth: usize,
    sq_tail: usize,
    cq_head: usize,
    phase: bool,
    next_cid: u16,
}

impl Queue {
    fn new(qid: usize, depth: usize) -> Result<Self> {
        let sq = dma_page()?;
        let cq = dma_page()?;
        // SAFETY: freshly allocated 4 KiB DMA pages owned exclusively by this driver.
        unsafe {
            write_bytes(sq.user_va as *mut u8, 0, PAGE);
            write_bytes(cq.user_va as *mut u8, 0, PAGE);
        }
        Ok(Self {
            qid,
            sq,
            cq,
            depth,
            sq_tail: 0,
            cq_head: 0,
            phase: true,
            next_cid: 1,
        })
    }
}

struct Controller {
    base: usize,
    stride: usize,
    admin: Queue,
    io: Queue,
    prp_list: DmaPageInfo,
    data: [DmaPageInfo; DATA_PAGES],
}

struct Pool(UnsafeCell<[Option<Controller>; MAX_CONTROLLERS]>);

// SAFETY: `drv-ata` runs on a single thread.
unsafe impl Sync for Pool {}

static CONTROLLERS: Pool = Pool(UnsafeCell::new([const { None }; MAX_CONTROLLERS]));

impl Controller {
    fn read32(&self, off: usize) -> u32 {
        // SAFETY: `self.base` is the mapped 16 KiB NVMe BAR0 region; `off` is 4-byte aligned.
        unsafe { read_volatile((self.base + off) as *const u32) }
    }

    fn write32(&self, off: usize, val: u32) {
        // SAFETY: as in `read32`.
        unsafe { write_volatile((self.base + off) as *mut u32, val) }
    }

    fn write64(&self, off: usize, val: u64) {
        self.write32(off, val as u32);
        self.write32(off + 4, (val >> 32) as u32);
    }

    fn ring_sq(&self, qid: usize, tail: usize) {
        let off = REG_DOORBELL_BASE + (2 * qid) * self.stride;
        self.write32(off, tail as u32);
    }

    fn ring_cq(&self, qid: usize, head: usize) {
        let off = REG_DOORBELL_BASE + (2 * qid + 1) * self.stride;
        self.write32(off, head as u32);
    }

    fn wait_ready(&self, want: bool, timeout_ms: u64) -> Result<()> {
        let deadline = uptime_ms() + timeout_ms;
        loop {
            let csts = self.read32(REG_CSTS);
            if csts & CSTS_CFS != 0 {
                return Err(errno::EIO);
            }
            if ((csts & CSTS_RDY) != 0) == want {
                return Ok(());
            }
            if uptime_ms() > deadline {
                return Err(errno::EIO);
            }
            sleep(1);
        }
    }

    fn submit_sync(&mut self, is_io: bool, mut cmd: SqEntry) -> Result<u32> {
        let q = if is_io { &mut self.io } else { &mut self.admin };
        let cid = q.next_cid;
        q.next_cid = q.next_cid.wrapping_add(1).max(1);
        cmd.cdw0 = (cmd.cdw0 & 0x0000_FFFF) | (u32::from(cid) << 16);

        let slot = q.sq_tail;
        let sq_ptr = (q.sq.user_va as *mut SqEntry).wrapping_add(slot);
        // SAFETY: `slot < q.depth <= 64`, within the 4 KiB SQ DMA page.
        unsafe { write_volatile(sq_ptr, cmd) };
        compiler_fence(Ordering::SeqCst);

        q.sq_tail = (q.sq_tail + 1) % q.depth;
        let qid = q.qid;
        let new_tail = q.sq_tail;
        self.ring_sq(qid, new_tail);

        let deadline = uptime_ms() + CMD_TIMEOUT_MS;
        let mut spins = 0u32;
        loop {
            let q = if is_io { &mut self.io } else { &mut self.admin };
            let cq_ptr = (q.cq.user_va as *const CqEntry).wrapping_add(q.cq_head);
            compiler_fence(Ordering::SeqCst);
            // SAFETY: `q.cq_head < q.depth <= 64`, within the 4 KiB CQ DMA page.
            let cqe = unsafe { read_volatile(cq_ptr) };
            let phase = (cqe.cid_status & (1 << 16)) != 0;
            if phase == q.phase {
                q.cq_head += 1;
                if q.cq_head == q.depth {
                    q.cq_head = 0;
                    q.phase = !q.phase;
                }
                let new_head = q.cq_head;
                let dw0 = cqe.dw0;
                let status = (cqe.cid_status >> 17) & 0x7FFF;
                self.ring_cq(qid, new_head);
                if status != 0 {
                    return Err(errno::EIO);
                }
                return Ok(dw0);
            }
            if uptime_ms() > deadline {
                return Err(errno::EIO);
            }
            spins += 1;
            if spins > 500 {
                sleep(1);
            }
        }
    }

    /// Sets up PRP1 / PRP2 (and PRP list page if `bytes > 2 * PAGE`) for `self.data`.
    fn fill_prps(&self, cmd: &mut SqEntry, bytes: usize) {
        let pages = bytes.div_ceil(PAGE).min(DATA_PAGES);
        cmd.prp1 = self.data[0].phys_addr as u64;
        if pages <= 1 {
            cmd.prp2 = 0;
        } else if pages == 2 {
            cmd.prp2 = self.data[1].phys_addr as u64;
        } else {
            let list = self.prp_list.user_va as *mut u64;
            for (i, page) in self.data[1..pages].iter().enumerate() {
                // SAFETY: `i < DATA_PAGES - 1 <= 15`, well within the 512-entry 4 KiB PRP page.
                unsafe { write_volatile(list.add(i), page.phys_addr as u64) };
            }
            compiler_fence(Ordering::SeqCst);
            cmd.prp2 = self.prp_list.phys_addr as u64;
        }
    }

    fn copy_from_data(&self, out: &mut [u8]) {
        for (chunk, page) in out.chunks_mut(PAGE).zip(&self.data) {
            // SAFETY: DMA transfer has completed and `page.user_va` is owned by this driver.
            unsafe {
                copy_nonoverlapping(page.user_va as *const u8, chunk.as_mut_ptr(), chunk.len());
            }
        }
    }

    fn copy_to_data(&self, src: &[u8]) {
        for (chunk, page) in src.chunks(PAGE).zip(&self.data) {
            // SAFETY: no DMA transfer is active and `page.user_va` is owned by this driver.
            unsafe {
                copy_nonoverlapping(chunk.as_ptr(), page.user_va as *mut u8, chunk.len());
            }
        }
        compiler_fence(Ordering::SeqCst);
    }

    fn rw_blocks(
        &mut self,
        nsid: u32,
        write: bool,
        lba: u64,
        blocks: usize,
        bytes: usize,
    ) -> Result<()> {
        let mut cmd = SqEntry {
            cdw0: u32::from(if write { NVM_WRITE } else { NVM_READ }),
            nsid,
            cdw10: lba as u32,
            cdw11: (lba >> 32) as u32,
            cdw12: (blocks - 1) as u32,
            ..Default::default()
        };
        self.fill_prps(&mut cmd, bytes);
        self.submit_sync(true, cmd).map(drop)
    }

    fn flush_ns(&mut self, nsid: u32) -> Result<()> {
        let cmd = SqEntry {
            cdw0: u32::from(NVM_FLUSH),
            nsid,
            ..Default::default()
        };
        self.submit_sync(true, cmd).map(drop)
    }
}

pub struct Disk {
    ctrl: usize,
    nsid: u32,
    /// Native LBA size as a power of two (`9` = 512 B, `12` = 4096 B).
    lba_shift: u32,
    /// Total capacity in 512-byte sectors (as expected by `drv-ata`).
    pub sectors: u64,
    pub name: Name,
}

impl Disk {
    fn controller(&mut self) -> Result<&mut Controller> {
        // SAFETY: `drv-ata` is strictly single-threaded and `self.ctrl < MAX_CONTROLLERS`.
        let list = unsafe { &mut *CONTROLLERS.0.get() };
        list[self.ctrl].as_mut().ok_or(errno::ENODEV)
    }

    pub fn read(&mut self, lba: u64, data: &mut [u8]) -> Result<()> {
        if data.is_empty() || !data.len().is_multiple_of(SECTOR) {
            return Err(errno::EINVAL);
        }
        let nsid = self.nsid;
        let shift = self.lba_shift;
        if shift == 9 {
            let blocks = data.len() / SECTOR;
            let ctrl = self.controller()?;
            ctrl.rw_blocks(nsid, false, lba, blocks, data.len())?;
            ctrl.copy_from_data(data);
            return Ok(());
        }
        // Native sector size > 512 B (e.g. 4096 B): read aligned native blocks and slice out.
        let ratio = 1usize << (shift - 9);
        let native_bytes = 1usize << shift;
        let mut cur_lba = lba;
        let mut off = 0usize;
        while off < data.len() {
            let native_lba = cur_lba / ratio as u64;
            let sub = (cur_lba % ratio as u64) as usize;
            let take = ((data.len() - off) / SECTOR).min(ratio - sub);
            let ctrl = self.controller()?;
            ctrl.rw_blocks(nsid, false, native_lba, 1, native_bytes)?;
            let mut block = [0u8; PAGE];
            ctrl.copy_from_data(&mut block[..native_bytes]);
            let byte_start = sub * SECTOR;
            let byte_len = take * SECTOR;
            data[off..off + byte_len].copy_from_slice(&block[byte_start..byte_start + byte_len]);
            cur_lba += take as u64;
            off += byte_len;
        }
        Ok(())
    }

    pub fn write(&mut self, lba: u64, data: &[u8]) -> Result<()> {
        if data.is_empty() || !data.len().is_multiple_of(SECTOR) {
            return Err(errno::EINVAL);
        }
        let nsid = self.nsid;
        let shift = self.lba_shift;
        if shift == 9 {
            let blocks = data.len() / SECTOR;
            let ctrl = self.controller()?;
            ctrl.copy_to_data(data);
            return ctrl.rw_blocks(nsid, true, lba, blocks, data.len());
        }
        let ratio = 1usize << (shift - 9);
        let native_bytes = 1usize << shift;
        let mut cur_lba = lba;
        let mut off = 0usize;
        while off < data.len() {
            let native_lba = cur_lba / ratio as u64;
            let sub = (cur_lba % ratio as u64) as usize;
            let take = ((data.len() - off) / SECTOR).min(ratio - sub);
            let byte_start = sub * SECTOR;
            let byte_len = take * SECTOR;
            let mut block = [0u8; PAGE];
            let ctrl = self.controller()?;
            if sub != 0 || take < ratio {
                ctrl.rw_blocks(nsid, false, native_lba, 1, native_bytes)?;
                ctrl.copy_from_data(&mut block[..native_bytes]);
            }
            block[byte_start..byte_start + byte_len].copy_from_slice(&data[off..off + byte_len]);
            ctrl.copy_to_data(&block[..native_bytes]);
            ctrl.rw_blocks(nsid, true, native_lba, 1, native_bytes)?;
            cur_lba += take as u64;
            off += byte_len;
        }
        Ok(())
    }

    pub fn flush(&mut self) -> Result<()> {
        let nsid = self.nsid;
        self.controller()?.flush_ns(nsid)
    }
}

/// Probes an NVMe controller mapped at `virt_base` and calls `found` for each active namespace.
pub fn probe(virt_base: usize, found: &mut impl FnMut(Disk)) -> Result<()> {
    // SAFETY: `drv-ata` is single-threaded.
    let slot =
        unsafe { (&*CONTROLLERS.0.get()).iter().position(Option::is_none) }.ok_or(errno::ENOMEM)?;

    let cap = {
        // SAFETY: `virt_base` is the mapped 16 KiB BAR0 region.
        let lo = unsafe { read_volatile((virt_base + REG_CAP) as *const u32) };
        // SAFETY: as above.
        let hi = unsafe { read_volatile((virt_base + REG_CAP + 4) as *const u32) };
        u64::from(lo) | (u64::from(hi) << 32)
    };
    let mqes = ((cap & 0xFFFF) as usize).saturating_add(1);
    let depth = mqes.clamp(2, QUEUE_DEPTH);
    let timeout_ms = (((cap >> 24) & 0xFF) * 500).clamp(5000, 30_000);
    let dstrd = ((cap >> 32) & 0xF) as usize;
    let stride = 4usize << dstrd;

    let admin = Queue::new(0, depth)?;
    let io = Queue::new(1, depth)?;
    let prp_list = dma_page()?;
    let mut data = [DmaPageInfo {
        phys_addr: 0,
        user_va: 0,
    }; DATA_PAGES];
    for page in &mut data {
        *page = dma_page()?;
    }

    let mut ctrl = Controller {
        base: virt_base,
        stride,
        admin,
        io,
        prp_list,
        data,
    };

    // Disable controller before configuring Admin queues.
    let cc = ctrl.read32(REG_CC);
    if cc & CC_EN != 0 {
        ctrl.write32(REG_CC, cc & !CC_EN);
    }
    ctrl.wait_ready(false, timeout_ms)?;

    let aqa = (((depth - 1) as u32) << 16) | ((depth - 1) as u32);
    ctrl.write32(REG_AQA, aqa);
    ctrl.write64(REG_ASQ, ctrl.admin.sq.phys_addr as u64);
    ctrl.write64(REG_ACQ, ctrl.admin.cq.phys_addr as u64);
    ctrl.write32(REG_CC, CC_EN | CC_IOSQES_64B | CC_IOCQES_16B);
    ctrl.wait_ready(true, timeout_ms)?;

    // Identify Controller (CNS = 1).
    let id_ctrl = SqEntry {
        cdw0: u32::from(ADMIN_IDENTIFY),
        prp1: ctrl.data[0].phys_addr as u64,
        cdw10: 1,
        ..Default::default()
    };
    ctrl.submit_sync(false, id_ctrl)?;
    let mut id_buf = [0u8; PAGE];
    ctrl.copy_from_data(&mut id_buf);
    let model: Name = core::array::from_fn(|i| match id_buf[24 + i] {
        b @ b' '..=b'~' => b,
        _ => b' ',
    });
    let nn = u32::from_le_bytes([id_buf[516], id_buf[517], id_buf[518], id_buf[519]]).min(8);

    // Create I/O Completion Queue (QID 1, contiguous = bit 0).
    let create_cq = SqEntry {
        cdw0: u32::from(ADMIN_CREATE_IO_CQ),
        prp1: ctrl.io.cq.phys_addr as u64,
        cdw10: (((depth - 1) as u32) << 16) | 1,
        cdw11: 1, // PC = 1 (physically contiguous), IEN = 0 (polled)
        ..Default::default()
    };
    ctrl.submit_sync(false, create_cq)?;

    // Create I/O Submission Queue (QID 1 -> CQID 1, contiguous = bit 0).
    let create_sq = SqEntry {
        cdw0: u32::from(ADMIN_CREATE_IO_SQ),
        prp1: ctrl.io.sq.phys_addr as u64,
        cdw10: (((depth - 1) as u32) << 16) | 1,
        cdw11: (1 << 16) | 1, // CQID = 1, PC = 1
        ..Default::default()
    };
    ctrl.submit_sync(false, create_sq)?;

    let mut disks = [(0u32, 0u32, 0u64); 8];
    let mut count = 0usize;
    for nsid in 1..=nn {
        let id_ns = SqEntry {
            cdw0: u32::from(ADMIN_IDENTIFY),
            nsid,
            prp1: ctrl.data[0].phys_addr as u64,
            cdw10: 0, // CNS = 0 (Identify Namespace)
            ..Default::default()
        };
        if ctrl.submit_sync(false, id_ns).is_err() {
            continue;
        }
        ctrl.copy_from_data(&mut id_buf);
        let nsze = u64::from_le_bytes([
            id_buf[0], id_buf[1], id_buf[2], id_buf[3], id_buf[4], id_buf[5], id_buf[6], id_buf[7],
        ]);
        if nsze == 0 {
            continue;
        }
        let flbas = usize::from(id_buf[26] & 0x0F);
        let lbaf_off = 128 + flbas * 4;
        let lbads = u32::from(id_buf[lbaf_off + 2]);
        if !(9..=12).contains(&lbads) {
            continue;
        }
        let sectors = nsze << (lbads - 9);
        disks[count] = (nsid, lbads, sectors);
        count += 1;
    }

    if count == 0 {
        return Err(errno::ENODEV);
    }

    // SAFETY: `drv-ata` is single-threaded and `slot` was empty.
    unsafe { (*CONTROLLERS.0.get())[slot] = Some(ctrl) };
    for &(nsid, lba_shift, sectors) in &disks[..count] {
        found(Disk {
            ctrl: slot,
            nsid,
            lba_shift,
            sectors,
            name: model,
        });
    }
    Ok(())
}
