//! Hardware-agnostic board abstraction separating `kernel/` from PC chipset specifics.

use core::fmt::{self, Write};

use crate::boot::FramebufferInfo;
use crate::console::SerialConsole;
use crate::irq::InterruptController;
use crate::mem::MemoryRegion;
use crate::smp::CpuTopology;
use crate::timer::Timer;

/// Target CPU execution mode for this kernel build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchKind {
    X86_32,
    X86_64,
}

impl ArchKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::X86_32 => "x86 (i686 32-bit)",
            Self::X86_64 => "x86_64 (64-bit)",
        }
    }
}

/// Static + probed board/hardware metadata reported to the kernel.
#[derive(Debug, Clone, Copy)]
pub struct BoardInfo {
    pub name: &'static str,
    pub arch: ArchKind,
    pub cpu_vendor: [u8; 12],
    pub cpu_brand: [u8; 48],
    pub cpu_brand_len: u8,
    pub console_mode: &'static str,
    pub has_acpi: bool,
    pub rsdp_phys: Option<u64>,
    pub has_wifi: bool,
    pub has_bluetooth: bool,
}

impl BoardInfo {
    pub fn cpu_vendor_str(&self) -> &str {
        core::str::from_utf8(&self.cpu_vendor).unwrap_or("Unknown")
    }

    pub fn cpu_brand_str(&self) -> &str {
        let len = (self.cpu_brand_len as usize).min(self.cpu_brand.len());
        let raw = core::str::from_utf8(&self.cpu_brand[..len]).unwrap_or("");
        raw.trim()
    }
}

/// Extra GPU-accessible memory appended after the hidden framebuffer on Haswell:
/// `0..64 KiB` for the BCS blitter ring/scratch + 64×64 ARGB HW cursor, and
/// `64..128 KiB` for the `RCS0` 3D command ring, `PIPE_CONTROL` fence, and 3D state heap.
pub const BLITTER_EXTRA: usize = 128 << 10;

/// Memory of the graphics adapter that is not on the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlitterInfo {
    /// Physical address and size.
    pub addr: u64,
    pub bytes: usize,
    /// Where the adapter itself sees this memory and the screen.
    pub place: u32,
    pub screen: u32,
    /// Output that shows the screen. With `flips`: a bit for each plane that shows it.
    pub pipe: u32,
    /// Whether the adapter can show this memory instead of the screen.
    pub flips: bool,
    /// Physical address of all registers if it can also copy (Haswell), or 0. Then the memory ends
    /// with [`BLITTER_EXTRA`] bytes for commands.
    pub engine: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceKind {
    Serial,
    /// Ports: command block, then control block.
    Ide,
    Ahci,
    /// NVM Express (PCI class 01:08:02). Memory: BAR0 registers.
    Nvme,
    /// Ports: mixer, then controller.
    Ac97,
    /// HD Audio.
    Hda,
    /// USB controllers.
    Uhci,
    Ohci,
    Ehci,
    Xhci,
    /// Intel LPSS Synopsys DesignWare I2C controller (for I2C-HID touchscreens/touchpads).
    I2c,
    /// Disk image in memory.
    RamDisk,
    Screen(FramebufferInfo),
    /// Copies pictures or shows them in turn. Its registers are the memory of the device.
    Blitter(BlitterInfo),
    /// Keyboard or pointing device.
    Input,
    /// Date and time.
    Clock,
    /// Table with code of the BIOS, or the ports that it uses.
    Firmware,
    /// Network cards: Intel PRO/1000 (memory), Realtek RTL8139 (ports) and RTL8101E/8168
    /// (memory).
    E1000,
    Rtl8139,
    Rtl8169,
    /// Intel 82575, 82576, I210 and I350, Intel PRO/100, Atheros AR8131 (with 1 Gbit/s) and
    /// AR8132. All memory.
    Igb,
    E100,
    Atheros,
    AtherosFast,
    /// Readers for memory cards: those of the SD Association's standard, and Realtek RTS5227.
    CardReader,
    RealtekReader,
    /// A PCI device without a built-in driver, for drivers from `/system/Library/Extensions`.
    /// Memory: its first memory BAR. Ports: its first two port BARs.
    Pci(PciId),
}

/// Who a PCI device is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PciId {
    /// Bus, slot and function as in the configuration address: `bus << 16 | slot << 11 | f << 8`.
    pub address: u32,
    pub vendor: u16,
    pub product: u16,
    /// Class, subclass and programming interface.
    pub class: u32,
}

/// Most PCI devices without a built-in driver that drivers from disk can get.
pub const OTHER_DEVICES: usize = 32;

/// Consecutive I/O ports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PortRange {
    pub start: u16,
    pub count: u16,
}

impl PortRange {
    pub const NONE: Self = Self::new(0, 0);

    pub const fn new(start: u16, count: u16) -> Self {
        Self { start, count }
    }
}

/// Hardware that a Ring-3 driver may use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Device {
    pub kind: DeviceKind,
    pub ports: [PortRange; Self::PORTS],
    /// Physical address and size of its registers or data.
    pub memory: Option<(u64, usize)>,
    pub irq: u8,
}

impl Device {
    /// Most ranges of ports of one device.
    pub const PORTS: usize = 3;
}

/// Devices of one driver process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DeviceList([Option<Device>; Self::MAX]);

impl DeviceList {
    /// Lists are kept on the small stacks of the kernel.
    pub const MAX: usize = 10;
    pub const NONE: Self = Self([None; Self::MAX]);

    /// Ignores devices that do not fit.
    pub fn add(&mut self, device: Device) {
        if let Some(free) = self.0.iter_mut().find(|d| d.is_none()) {
            *free = Some(device);
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = &Device> {
        self.0.iter().flatten()
    }
}

/// Board trait implemented by `hal/board-pc` (and future PC/UEFI board layers).
pub trait Board {
    type Console: SerialConsole;
    type Irq: InterruptController;
    type Tim: Timer;

    fn info(&self) -> BoardInfo;
    fn console(&mut self) -> &mut Self::Console;
    fn irq_controller(&mut self) -> &mut Self::Irq;
    fn timer(&mut self) -> &mut Self::Tim;
    fn cpus(&self) -> CpuTopology;
    fn memory_regions(&self) -> &[MemoryRegion];
    fn serial_device(&self) -> Device;
    /// Includes the disk image from the bootloader, as the first disk.
    fn disk_controllers(&self) -> DeviceList;
    fn sound_controllers(&self) -> DeviceList;
    /// Takes them over from the BIOS, which then no longer presents their keyboards as PS/2 ones.
    fn usb_controllers(&self) -> DeviceList;
    /// Wired network cards.
    fn network_controllers(&self) -> DeviceList;
    fn card_readers(&self) -> DeviceList;
    /// Switches to a graphics mode if needed and possible.
    fn screen(&self) -> Option<Device>;
    /// Graphics that can copy pictures to the screen.
    fn blitter(&self) -> Option<Device>;
    fn input_devices(&self) -> DeviceList;
    fn clock(&self) -> Device;
    /// What is needed to run the code of the BIOS: two devices with ports, the main table, the
    /// lists of all tables and as many others as fit. Empty if there is none.
    fn firmware(&self) -> DeviceList;
    /// Writes lines about the hardware for the user, see `kernel/src/hardware.rs`.
    fn describe(&self, out: &mut dyn Write) -> fmt::Result;
    /// PCI devices that no built-in driver uses ([`DeviceKind::Pci`]).
    fn other_devices(&self) -> [Option<Device>; OTHER_DEVICES] {
        [None; OTHER_DEVICES]
    }
    fn halt_forever(&self) -> !;
}
