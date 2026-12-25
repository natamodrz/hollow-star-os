#![cfg_attr(not(test), no_std)]
#![deny(unsafe_op_in_unsafe_fn)]

//! Generic x86 / x86_64 PC & Netbook HAL implementation (`board-pc`).

pub mod acpi;
pub mod bochs;
pub mod cpuid;
mod gma;
mod igfx;
pub mod lapic;
pub mod pci;
pub mod pic8259;
pub mod pit8254;
pub mod port;
pub mod uart16550;
pub mod vga_text;

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
use core::arch::asm;

use hal_core::{
    ArchKind, Board, BoardInfo, BootInfo, CpuTopology, Device, DeviceKind, DeviceList,
    MemoryRegion, PortRange, SerialConsole,
};

use crate::lapic::LocalApic;
use crate::pic8259::Pic8259;
use crate::pit8254::Pit8254;
use crate::uart16550::{COM1_IRQ, COM1_PORT, Uart16550};
use crate::vga_text::VgaTextConsole;

/// Combined PC console mirroring output simultaneously to `COM1` (16550) and `0xB8000` VGA text.
pub struct PcConsole {
    uart: Uart16550,
    vga: VgaTextConsole,
}

impl PcConsole {
    pub const fn new() -> Self {
        Self {
            uart: Uart16550::new(COM1_PORT),
            vga: VgaTextConsole::new(),
        }
    }

    pub fn init(&mut self) {
        self.uart.init();
        self.vga.init();
    }

    pub fn uart_present(&self) -> bool {
        self.uart.is_present()
    }
}

impl Default for PcConsole {
    fn default() -> Self {
        Self::new()
    }
}

impl SerialConsole for PcConsole {
    fn write_byte(&mut self, byte: u8) {
        self.uart.write_byte(byte);
        self.vga.write_byte(byte);
    }

    fn read_byte(&mut self) -> Option<u8> {
        self.uart.read_byte()
    }
}

pub struct PcBoard {
    console: PcConsole,
    pic: Pic8259,
    pit: Pit8254,
    info: BoardInfo,
    cpus: CpuTopology,
    acpi: Option<acpi::Summary>,
    power_off: Option<acpi::PowerOff>,
    gma: Option<gma::Report>,
    blitter: Option<Device>,
    firmware: DeviceList,
    boot_info: BootInfo,
}

impl PcBoard {
    pub const NAME: &str = "PC / Netbook (IBM-PC Compatible)";

    pub fn init(mut boot_info: BootInfo) -> Self {
        let mut console = PcConsole::new();
        console.init();
        let pic = Pic8259::new();
        let pit = Pit8254::new();

        let (cpu_vendor, cpu_brand, cpu_brand_len) = cpuid::probe_cpu_identity();
        let rsdp_phys = acpi::find_rsdp(boot_info.rsdp_phys);

        #[cfg(target_arch = "x86")]
        let arch = ArchKind::X86_32;
        #[cfg(not(target_arch = "x86"))]
        let arch = ArchKind::X86_64;

        let console_mode = if console.uart_present() {
            "COM1 (0x3F8 115200 8N1) + VGA Text (0xB8000)"
        } else {
            "VGA Text (0xB8000) + COM1 fallback"
        };

        let info = BoardInfo {
            name: Self::NAME,
            arch,
            cpu_vendor,
            cpu_brand,
            cpu_brand_len,
            console_mode,
            has_acpi: rsdp_phys.is_some(),
            rsdp_phys,
            // M1 has no Wi-Fi/BT driver yet; per FEATURES_AND_UX.md, hide wireless UI cleanly.
            has_wifi: false,
            has_bluetooth: false,
        };

        let cpus = probe_cpus(rsdp_phys);
        // SAFETY: as in `probe_cpus`.
        let acpi = rsdp_phys.map(|rsdp| unsafe { acpi::Summary::new(rsdp) });
        // SAFETY: as in `probe_cpus`.
        let power_off = rsdp_phys.and_then(|rsdp| unsafe { acpi::PowerOff::find(rsdp) });

        // SAFETY: as in `probe_cpus`.
        let firmware = rsdp_phys.map_or(DeviceList::NONE, |rsdp| unsafe { acpi::code(rsdp) });
        // The boot menu has an entry for the case that this does not work.
        let keep = boot_info.cmdline_str().contains("screen=bios");
        let screen = boot_info.framebuffer.as_mut().filter(|_| !keep);
        // SAFETY: as in `probe_cpus`.
        let gma = screen.and_then(|screen| unsafe { gma::use_panel(screen) });
        let slow = keep || boot_info.cmdline_str().contains("blitter=off");
        let screen = boot_info.framebuffer.as_ref().filter(|_| !slow);
        // SAFETY: as in `probe_cpus`.
        let blitter = screen.and_then(|screen| unsafe { gma::blitter(screen) });
        // SAFETY: as in `probe_cpus`.
        let hd = screen.and_then(|screen| unsafe { igfx::second_picture(screen) });
        // A computer has one of them.
        let gma = gma.or(hd.map(|hd| hd.0));
        let blitter = blitter.or(hd.and_then(|hd| hd.1));

        Self {
            console,
            pic,
            pit,
            info,
            cpus,
            acpi,
            power_off,
            gma,
            blitter,
            firmware,
            boot_info,
        }
    }

    pub fn boot_info(&self) -> &BootInfo {
        &self.boot_info
    }

    pub fn emergency_console() -> PcConsole {
        let mut c = PcConsole::new();
        c.init();
        c
    }

    /// Serial output that leaves the state of the port and the screen alone, for use next to the
    /// Ring-3 driver.
    pub fn log_console() -> Uart16550 {
        Uart16550::new(COM1_PORT)
    }

    /// Restarts the PC through the chipset, or the keyboard controller on older ones.
    pub fn reboot() {
        // SAFETY: both writes only request a reset.
        unsafe {
            port::outb(0xCF9, 0x02);
            port::outb(0xCF9, 0x06);
            port::outb(0x64, 0xFE);
        }
    }

    /// Waits for about a microsecond.
    pub fn pause() {
        port::io_wait();
    }

    /// Tells how the PC can be switched off, if it can.
    pub fn power_off(&self) -> Option<acpi::PowerOff> {
        self.power_off
    }

    pub fn irq_handle() -> Pic8259 {
        Pic8259::new()
    }

    /// Per-CPU interrupt controller, `None` on PCs without a usable Local APIC.
    pub fn local_irq() -> Option<LocalApic> {
        LocalApic::get()
    }

    pub fn timer_handle() -> Pit8254 {
        Pit8254::new()
    }
}

/// Lists the CPUs from ACPI. Runs before the kernel enables its own page tables.
fn probe_cpus(rsdp_phys: Option<u64>) -> CpuTopology {
    let boot_hw_id = cpuid::boot_apic_id();
    if !cpuid::has_usable_lapic() {
        return CpuTopology::single(boot_hw_id);
    }
    rsdp_phys
        // SAFETY: `find_rsdp` validated the RSDP, and during `PcBoard::init` memory below 4 GiB
        // is readable at its physical address on both architectures.
        .and_then(|rsdp| unsafe { acpi::find_table(rsdp, b"APIC") })
        .and_then(|madt| acpi::parse_madt(madt, boot_hw_id))
        .unwrap_or(CpuTopology::single(boot_hw_id))
}

impl Board for PcBoard {
    type Console = PcConsole;
    type Irq = Pic8259;
    type Tim = Pit8254;

    fn info(&self) -> BoardInfo {
        self.info
    }

    fn console(&mut self) -> &mut Self::Console {
        &mut self.console
    }

    fn irq_controller(&mut self) -> &mut Self::Irq {
        &mut self.pic
    }

    fn timer(&mut self) -> &mut Self::Tim {
        &mut self.pit
    }

    fn cpus(&self) -> CpuTopology {
        self.cpus
    }

    fn memory_regions(&self) -> &[MemoryRegion] {
        self.boot_info.regions()
    }

    fn serial_device(&self) -> Device {
        Device {
            kind: DeviceKind::Serial,
            ports: [
                PortRange::new(COM1_PORT, 8),
                PortRange::NONE,
                PortRange::NONE,
            ],
            memory: None,
            irq: COM1_IRQ,
        }
    }

    fn disk_controllers(&self) -> DeviceList {
        let mut disks = DeviceList::default();
        if let Some((start, size)) = self.boot_info.ramdisk {
            disks.add(Device {
                kind: DeviceKind::RamDisk,
                ports: [PortRange::NONE; Device::PORTS],
                memory: Some((start, size as usize)),
                irq: 0,
            });
        }
        pci::disk_controllers(&mut disks);
        disks
    }

    fn describe(&self, out: &mut dyn core::fmt::Write) -> core::fmt::Result {
        if let Some(acpi) = &self.acpi {
            acpi.describe(out)?;
        }
        if let Some(power) = &self.power_off {
            power.describe(out)?;
        }
        if let Some(gma) = &self.gma {
            gma.describe(out)?;
        }
        pci::describe(out)
    }

    fn sound_controllers(&self) -> DeviceList {
        pci::sound_controllers()
    }

    fn usb_controllers(&self) -> DeviceList {
        pci::usb_controllers()
    }

    fn network_controllers(&self) -> DeviceList {
        pci::network_controllers()
    }

    fn card_readers(&self) -> DeviceList {
        pci::card_readers()
    }

    fn screen(&self) -> Option<Device> {
        let screen = self.boot_info.framebuffer.or_else(bochs::set_mode)?;
        let (ports, bytes) =
            bochs::changeable(&screen).unwrap_or((PortRange::NONE, screen.bytes()));
        Some(Device {
            kind: DeviceKind::Screen(screen),
            ports: [ports, PortRange::NONE, PortRange::NONE],
            memory: Some((screen.addr, bytes)),
            irq: 0,
        })
    }

    fn other_devices(&self) -> [Option<Device>; hal_core::OTHER_DEVICES] {
        pci::other_devices()
    }

    fn blitter(&self) -> Option<Device> {
        self.blitter
    }

    /// Every PC answers at the ports of the PS/2 controller, although nothing may be connected.
    fn input_devices(&self) -> DeviceList {
        let mut devices = DeviceList::default();
        let ports = [
            PortRange::new(0x60, 1),
            PortRange::new(0x64, 1),
            PortRange::NONE,
        ];
        for (ports, irq) in [(ports, 1), ([PortRange::NONE; Device::PORTS], 12)] {
            devices.add(Device {
                kind: DeviceKind::Input,
                ports,
                memory: None,
                irq,
            });
        }
        devices
    }

    fn clock(&self) -> Device {
        Device {
            kind: DeviceKind::Clock,
            ports: [PortRange::new(0x70, 2), PortRange::NONE, PortRange::NONE],
            memory: None,
            irq: 0,
        }
    }

    fn firmware(&self) -> DeviceList {
        self.firmware
    }

    fn halt_forever(&self) -> ! {
        loop {
            #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
            // SAFETY: Halting CPU until next interrupt in idle loop.
            unsafe {
                asm!("hlt", options(nomem, nostack, preserves_flags));
            }
        }
    }
}
