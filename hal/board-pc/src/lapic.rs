//! Local APIC (xAPIC MMIO mode): per-CPU timer, inter-processor interrupts and CPU start-up.

use core::sync::atomic::{AtomicUsize, Ordering};

use hal_core::LocalIrq;

const REG_EOI: usize = 0x0B0;
const REG_TPR: usize = 0x080;
const REG_SPURIOUS: usize = 0x0F0;
const REG_ICR_LOW: usize = 0x300;
const REG_ICR_HIGH: usize = 0x310;
const REG_LVT_TIMER: usize = 0x320;
const REG_LVT_LINT0: usize = 0x350;
const REG_LVT_LINT1: usize = 0x360;
const REG_LVT_ERROR: usize = 0x370;
const REG_TIMER_INITIAL: usize = 0x380;
const REG_TIMER_CURRENT: usize = 0x390;
const REG_TIMER_DIVIDE: usize = 0x3E0;

const SPURIOUS_ENABLE: u32 = 1 << 8;
const LVT_MASKED: u32 = 1 << 16;
const LVT_TIMER_PERIODIC: u32 = 1 << 17;
const DELIVERY_NMI: u32 = 4 << 8;
const DELIVERY_INIT: u32 = 5 << 8;
const DELIVERY_STARTUP: u32 = 6 << 8;
const DELIVERY_EXTINT: u32 = 7 << 8;
const ICR_PENDING: u32 = 1 << 12;
const ICR_ASSERT: u32 = 1 << 14;
const TIMER_DIVIDE_BY_16: u32 = 0b0011;

/// Vector the CPU reports for spurious interrupts. It must not be acknowledged.
pub const SPURIOUS_VECTOR: u8 = 0xFF;

static MMIO_BASE: AtomicUsize = AtomicUsize::new(0);

pub struct LocalApic {
    base: usize,
}

impl LocalApic {
    /// Records where the kernel mapped the register page.
    ///
    /// # Safety
    ///
    /// `virt_base` must be a permanent, uncached mapping of the Local APIC page on every CPU.
    pub unsafe fn set_base(virt_base: usize) {
        MMIO_BASE.store(virt_base, Ordering::Release);
    }

    /// `None` until [`Self::set_base`], i.e. always on PCs without a Local APIC.
    pub fn get() -> Option<Self> {
        match MMIO_BASE.load(Ordering::Acquire) {
            0 => None,
            base => Some(Self { base }),
        }
    }

    fn read(&self, reg: usize) -> u32 {
        // SAFETY: `set_base` guarantees a live register page and `reg` is a valid offset in it.
        unsafe { core::ptr::read_volatile((self.base + reg) as *const u32) }
    }

    fn write(&self, reg: usize, value: u32) {
        // SAFETY: as in `read`.
        unsafe { core::ptr::write_volatile((self.base + reg) as *mut u32, value) };
    }

    fn command(&self, hw_id: u32, command: u32) {
        self.write(REG_ICR_HIGH, hw_id << 24);
        self.write(REG_ICR_LOW, command);
        while self.read(REG_ICR_LOW) & ICR_PENDING != 0 {
            core::hint::spin_loop();
        }
    }
}

impl LocalIrq for LocalApic {
    fn init_cpu(&self, boot_cpu: bool) {
        self.write(REG_LVT_TIMER, LVT_MASKED);
        self.write(REG_LVT_ERROR, LVT_MASKED);
        // The legacy 8259 PIC reaches only the boot CPU, through LINT0.
        if boot_cpu {
            self.write(REG_LVT_LINT0, DELIVERY_EXTINT);
            self.write(REG_LVT_LINT1, DELIVERY_NMI);
        } else {
            self.write(REG_LVT_LINT0, LVT_MASKED);
            self.write(REG_LVT_LINT1, LVT_MASKED);
        }
        self.write(REG_TPR, 0);
        self.write(REG_SPURIOUS, SPURIOUS_ENABLE | u32::from(SPURIOUS_VECTOR));
    }

    fn end_of_interrupt(&self) {
        self.write(REG_EOI, 0);
    }

    fn send_ipi(&self, hw_id: u32, vector: u8) {
        self.command(hw_id, ICR_ASSERT | u32::from(vector));
    }

    fn reset_cpu(&self, hw_id: u32) {
        self.command(hw_id, ICR_ASSERT | DELIVERY_INIT);
    }

    fn interrupt_always(&self, hw_id: u32) {
        self.command(hw_id, ICR_ASSERT | DELIVERY_NMI);
    }

    fn start_cpu(&self, hw_id: u32, entry_phys: u32) {
        self.command(hw_id, ICR_ASSERT | DELIVERY_STARTUP | (entry_phys >> 12));
    }

    fn calibration_start(&self) {
        self.write(REG_LVT_TIMER, LVT_MASKED);
        self.write(REG_TIMER_DIVIDE, TIMER_DIVIDE_BY_16);
        self.write(REG_TIMER_INITIAL, u32::MAX);
    }

    fn calibration_elapsed(&self) -> u32 {
        u32::MAX - self.read(REG_TIMER_CURRENT)
    }

    fn start_timer(&self, vector: u8, period: u32) {
        self.write(REG_TIMER_DIVIDE, TIMER_DIVIDE_BY_16);
        self.write(REG_LVT_TIMER, LVT_TIMER_PERIODIC | u32::from(vector));
        self.write(REG_TIMER_INITIAL, period);
    }
}
