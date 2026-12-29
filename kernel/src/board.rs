//! Board selection bridge connecting `kernel/` to `hal-core` implementations.

use crate::sync::IrqSpinLock;
use board_pc::PcBoard;
use board_pc::acpi::PowerOff;
use board_pc::lapic::LocalApic;
use hal_core::{
    BootInfo, FramebufferInfo, InterruptController, LocalIrq, MemoryKind, MemoryRegion,
    SerialConsole, Timer,
};

pub const NAME: &str = PcBoard::NAME;

/// Several CPUs may change IRQ masks at the same time.
static IRQ_MASKS: IrqSpinLock<()> = IrqSpinLock::new(());

/// What the BIOS uses memory for.
static MEMORY: IrqSpinLock<Option<BootInfo>> = IrqSpinLock::new(None);
static POWER_OFF: IrqSpinLock<Option<PowerOff>> = IrqSpinLock::new(None);

pub fn init(boot_info: BootInfo) -> PcBoard {
    *MEMORY.lock() = Some(boot_info);
    let board = PcBoard::init(boot_info);
    *POWER_OFF.lock() = board.power_off();
    board
}

pub fn emergency_console() -> impl SerialConsole {
    PcBoard::emergency_console()
}

pub fn log_console() -> impl SerialConsole {
    PcBoard::log_console()
}

pub fn enable_irq(irq: u8) {
    let _guard = IRQ_MASKS.lock();
    irq_handle().enable_irq(irq);
}

pub fn disable_irq(irq: u8) {
    let _guard = IRQ_MASKS.lock();
    irq_handle().disable_irq(irq);
}

pub fn reboot() -> ! {
    PcBoard::reboot();
    loop {
        crate::arch::wait_for_interrupt();
    }
}

pub fn can_power_off() -> bool {
    POWER_OFF.lock().is_some()
}

/// Takes the power button from the BIOS.
pub fn take_power_button() {
    if let Some(power) = *POWER_OFF.lock() {
        power.take_over();
        power.watch_button();
    }
}

/// Whether the power button was pressed since the last call.
pub fn power_button() -> bool {
    let power = *POWER_OFF.lock();
    power.is_some_and(|power| power.button())
}

/// Returns only if the computer cannot be switched off. Only for the first CPU while the others
/// do nothing.
pub fn power_off() {
    let power_off = *POWER_OFF.lock();
    if let Some(power_off) = power_off {
        board_pc::pci::stop_devices(&crate::arch::map_device_page);
        power_off.run();
    }
}

/// Goes back to the size that the screen had at the start, for the last message.
pub fn restore_screen(screen: &FramebufferInfo) {
    board_pc::bochs::restore(screen);
}

/// About a microsecond.
pub fn pause() {
    PcBoard::pause();
}

/// Where chipsets put memory of the embedded controller (ThinkPads: the battery at `0xFE80_2000`).
/// Interrupt controllers, timers and the registers of the chipset come after it.
const CONTROLLER_MEMORY: core::ops::Range<u64> = 0xFE80_0000..0xFEC0_0000;

/// Whether a range of physical memory belongs to the BIOS and not to the system.
pub fn is_firmware(start: u64, len: usize) -> bool {
    let inside = |region: &&MemoryRegion| {
        let end = region.base.0 + region.size;
        region.base.0 <= start && start.saturating_add(len as u64) <= end
    };
    let window = &CONTROLLER_MEMORY;
    let memory = MEMORY.lock();
    let other = |region: &MemoryRegion| {
        region.base.0 < window.end && region.base.0 + region.size > window.start
    };
    if window.contains(&start) && start.saturating_add(len as u64) <= window.end {
        // Nothing else may be there.
        let mut regions = memory.iter().flat_map(BootInfo::regions);
        return !regions.any(|region| region.kind == MemoryKind::UsableRam && other(region));
    }
    let region = memory.iter().flat_map(BootInfo::regions).find(inside);
    region.is_some_and(|region| {
        use MemoryKind::{AcpiNvs, AcpiReclaimable, Reserved};
        matches!(region.kind, AcpiNvs | AcpiReclaimable | Reserved)
    })
}

/// Lets a PCI device without a built-in driver work, for the driver from disk that got it.
pub fn enable_pci(address: u32) {
    board_pc::pci::enable_device(address);
}

pub fn pci_bar_info(address: u32, index: u8) -> Option<board_pc::pci::PciBar> {
    let _guard = PCI.lock();
    board_pc::pci::bar_info(address, index)
}

pub fn pci_read_config(address: u32, offset: u8) -> u32 {
    let _guard = PCI.lock();
    board_pc::pci::read_config(address, offset)
}

pub fn pci_write_config(address: u32, offset: u8, value: u32) {
    let _guard = PCI.lock();
    board_pc::pci::write_config(address, offset, value);
}

pub fn pci_enable_msi(address: u32, vector: u8) -> bool {
    let _guard = PCI.lock();
    board_pc::pci::enable_msi(address, vector, 0)
}

/// The registers behind two ports need several steps, which must not mix.
static PCI: IrqSpinLock<()> = IrqSpinLock::new(());

/// 32 bits of the settings of a PCI device, for the kernel console. `place` is
/// `bus << 16 | device << 11 | function << 8 | offset`.
pub fn read_pci(place: u32) -> u32 {
    let _guard = PCI.lock();
    board_pc::pci::read_settings(place)
}

pub fn write_pci(place: u32, value: u32) {
    let _guard = PCI.lock();
    board_pc::pci::write_settings(place, value);
}

/// Reads 1, 2 or 4 bytes from a port, for the kernel console.
pub fn read_port(port: u16, size: u32) -> u32 {
    // SAFETY: only for the head administrator, who asked for exactly this port.
    unsafe {
        match size {
            1 => board_pc::port::inb(port).into(),
            2 => board_pc::port::inw(port).into(),
            _ => board_pc::port::inl(port),
        }
    }
}

pub fn write_port(port: u16, size: u32, value: u32) {
    // SAFETY: as in `read_port`.
    unsafe {
        match size {
            1 => board_pc::port::outb(port, value as u8),
            2 => board_pc::port::outw(port, value as u16),
            _ => board_pc::port::outl(port, value),
        }
    }
}

/// Whether the page at `start` is ordinary memory and not registers of a device.
pub fn is_memory(start: u64) -> bool {
    let memory = MEMORY.lock();
    let mut regions = memory.iter().flat_map(BootInfo::regions);
    regions.any(|region| {
        region.kind == MemoryKind::UsableRam
            && region.base.0 <= start
            && start < region.base.0 + region.size
    })
}

pub fn irq_handle() -> impl InterruptController {
    PcBoard::irq_handle()
}

pub fn timer_handle() -> impl Timer {
    PcBoard::timer_handle()
}

/// Per-CPU interrupt controller, `None` on single-CPU PCs without one.
pub fn local_irq() -> Option<impl LocalIrq> {
    PcBoard::local_irq()
}

/// Tells the board where its per-CPU interrupt controller is mapped.
///
/// # Safety
///
/// `virt` must be a permanent, uncached mapping of `CpuTopology::local_irq_phys`.
pub unsafe fn set_local_irq_base(virt: usize) {
    // SAFETY: guaranteed by the caller.
    unsafe { LocalApic::set_base(virt) };
}

/// Tells the board where physical memory is mapped, once low addresses belong to processes.
pub fn set_phys_window(offset: usize) {
    board_pc::vga_text::set_phys_window(offset);
}
