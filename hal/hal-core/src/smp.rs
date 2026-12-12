//! Hardware-agnostic multi-CPU description and per-CPU interrupt controller trait.

/// Most logical CPUs the kernel drives (Hyper-Threading siblings count separately).
pub const MAX_CPUS: usize = 8;

/// Logical CPUs reported by the firmware. Index `0` is always the boot CPU; the index is the
/// kernel's CPU number, the stored value is the hardware ID used to address interrupts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpuTopology {
    hw_ids: [u32; MAX_CPUS],
    count: usize,
    /// Physical base of the per-CPU interrupt controller, `None` if the PC has none.
    pub local_irq_phys: Option<u64>,
}

impl CpuTopology {
    pub const fn single(boot_hw_id: u32) -> Self {
        let mut hw_ids = [0; MAX_CPUS];
        hw_ids[0] = boot_hw_id;
        Self {
            hw_ids,
            count: 1,
            local_irq_phys: None,
        }
    }

    /// Adds a CPU. Duplicates (some BIOSes list a CPU twice) and CPUs past [`MAX_CPUS`] are ignored.
    pub fn add(&mut self, hw_id: u32) {
        if self.count < MAX_CPUS && !self.hw_ids().contains(&hw_id) {
            self.hw_ids[self.count] = hw_id;
            self.count += 1;
        }
    }

    pub fn hw_ids(&self) -> &[u32] {
        &self.hw_ids[..self.count]
    }
}

/// Interrupt controller private to each CPU (Local APIC on PCs). Methods act on the calling CPU.
/// Call the ones that signal another CPU with local interrupts disabled.
pub trait LocalIrq {
    fn init_cpu(&self, boot_cpu: bool);
    fn end_of_interrupt(&self);
    /// Sends interrupt `vector` to CPU `hw_id`.
    fn send_ipi(&self, hw_id: u32, vector: u8);
    /// Puts CPU `hw_id` into its "wait for start" state.
    fn reset_cpu(&self, hw_id: u32);
    /// Interrupts CPU `hw_id` even if it accepts no interrupts (NMI).
    fn interrupt_always(&self, hw_id: u32);
    /// Starts CPU `hw_id` in real mode at `entry_phys` (page-aligned, below 1 MiB).
    fn start_cpu(&self, hw_id: u32, entry_phys: u32);
    /// Starts the one-shot, interrupt-free countdown used to calibrate the timer.
    fn calibration_start(&self);
    /// Timer counts elapsed since [`Self::calibration_start`].
    fn calibration_elapsed(&self) -> u32;
    /// Fires `vector` on this CPU every `period` timer counts.
    fn start_timer(&self, vector: u8, period: u32);
}
