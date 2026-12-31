//! Intel LPSS Synopsys DesignWare APB I2C controller + I2C-HID 1.0 touchscreen/touchpad driver.
//!
//! Runs inside `drv-usb` alongside USB HID controllers on Bay Trail / Braswell / Skylake 2-in-1s
//! (e.g. HP Pavilion 11 x2) and feeds decoded reports through [`crate::input::Touch`] to `svc.kbd`.

use core::ptr::{read_volatile, write_volatile};

use libdelta::delta_abi::errno;
use libdelta::{Result, println, sleep, uptime_ms};
use libhid::i2c::{self, HID_DESC_LEN, HidDescriptor};
use libhid::media;
use libhid::pointer::{self, Layouts, Moved};

use crate::input::{self, Buttons, HidTouchpad, Touch};

// Synopsys DesignWare APB I2C registers.
const IC_CON: usize = 0x00;
const IC_TAR: usize = 0x04;
const IC_DATA_CMD: usize = 0x10;
const IC_SS_SCL_HCNT: usize = 0x14;
const IC_SS_SCL_LCNT: usize = 0x18;
const IC_FS_SCL_HCNT: usize = 0x1C;
const IC_FS_SCL_LCNT: usize = 0x20;
const IC_INTR_MASK: usize = 0x30;
const IC_RAW_INTR_STAT: usize = 0x34;
const IC_CLR_INTR: usize = 0x40;
const IC_CLR_TX_ABRT: usize = 0x54;
const IC_ENABLE: usize = 0x6C;
const IC_STATUS: usize = 0x70;
const IC_ENABLE_STATUS: usize = 0x9C;

// IC_CON bits: Master mode + Fast Speed (400 kHz) + Restart enable + Slave disable.
const CON_MASTER: u32 = 1 << 0;
const CON_SPEED_FAST: u32 = 2 << 1;
const CON_RESTART_EN: u32 = 1 << 5;
const CON_SLAVE_DISABLE: u32 = 1 << 6;

// IC_DATA_CMD bits.
const CMD_READ: u32 = 1 << 8;
const CMD_STOP: u32 = 1 << 9;
const CMD_RESTART: u32 = 1 << 10;

// IC_STATUS bits.
const STAT_ACTIVITY: u32 = 1 << 0;
const STAT_TFNF: u32 = 1 << 1;
const STAT_TFE: u32 = 1 << 2;
const STAT_RFNE: u32 = 1 << 3;

// IC_RAW_INTR_STAT bits.
const INTR_TX_ABRT: u32 = 1 << 6;

const TIMEOUT_MS: u64 = 25;

/// Common 7-bit I2C addresses of ELAN, Atmel maXTouch, Synaptics, Goodix, and Silead I2C-HID
/// touchscreens and precision touchpads.
const PROBE_ADDRS: [u8; 8] = [0x10, 0x15, 0x20, 0x2C, 0x38, 0x4A, 0x4B, 0x5D];
/// Standard I2C-HID descriptor register offsets.
const PROBE_REGS: [u16; 2] = [0x0001, 0x0020];

struct DwI2c {
    base: usize,
}

impl DwI2c {
    fn read(&self, off: usize) -> u32 {
        // SAFETY: `self.base` is the mapped 4 KiB DesignWare I2C BAR0 region; `off` is 4-byte aligned.
        unsafe { read_volatile((self.base + off) as *const u32) }
    }

    fn write(&self, off: usize, val: u32) {
        // SAFETY: as in `read`.
        unsafe { write_volatile((self.base + off) as *mut u32, val) }
    }

    fn set_enabled(&self, on: bool) -> Result<()> {
        let want = u32::from(on);
        self.write(IC_ENABLE, want);
        let deadline = uptime_ms() + TIMEOUT_MS;
        while (self.read(IC_ENABLE_STATUS) & 1) != want {
            if uptime_ms() > deadline {
                return Err(errno::EIO);
            }
        }
        Ok(())
    }

    fn init(&self) -> Result<()> {
        self.set_enabled(false)?;
        self.write(IC_INTR_MASK, 0);
        // Preserve firmware-programmed SCL timing if present; otherwise apply safe 100 MHz defaults.
        if self.read(IC_SS_SCL_HCNT) == 0 || self.read(IC_SS_SCL_LCNT) == 0 {
            self.write(IC_SS_SCL_HCNT, 400);
            self.write(IC_SS_SCL_LCNT, 470);
        }
        if self.read(IC_FS_SCL_HCNT) == 0 || self.read(IC_FS_SCL_LCNT) == 0 {
            self.write(IC_FS_SCL_HCNT, 60);
            self.write(IC_FS_SCL_LCNT, 130);
        }
        self.write(
            IC_CON,
            CON_MASTER | CON_SPEED_FAST | CON_RESTART_EN | CON_SLAVE_DISABLE,
        );
        let _ = self.read(IC_CLR_INTR);
        Ok(())
    }

    fn wait_idle(&self) -> Result<()> {
        let deadline = uptime_ms() + TIMEOUT_MS;
        while (self.read(IC_STATUS) & STAT_ACTIVITY) != 0 {
            if uptime_ms() > deadline {
                return Err(errno::EIO);
            }
        }
        Ok(())
    }

    fn wait_tx_space(&self) -> Result<()> {
        let deadline = uptime_ms() + TIMEOUT_MS;
        loop {
            if (self.read(IC_RAW_INTR_STAT) & INTR_TX_ABRT) != 0 {
                let _ = self.read(IC_CLR_TX_ABRT);
                return Err(errno::ENODEV);
            }
            if (self.read(IC_STATUS) & STAT_TFNF) != 0 {
                return Ok(());
            }
            if uptime_ms() > deadline {
                return Err(errno::EIO);
            }
        }
    }

    fn wait_rx_byte(&self) -> Result<u8> {
        let deadline = uptime_ms() + TIMEOUT_MS;
        loop {
            if (self.read(IC_RAW_INTR_STAT) & INTR_TX_ABRT) != 0 {
                let _ = self.read(IC_CLR_TX_ABRT);
                return Err(errno::ENODEV);
            }
            if (self.read(IC_STATUS) & STAT_RFNE) != 0 {
                return Ok((self.read(IC_DATA_CMD) & 0xFF) as u8);
            }
            if uptime_ms() > deadline {
                return Err(errno::EIO);
            }
        }
    }

    /// Performs a combined write (optional) + read (optional) I2C transaction to 7-bit `addr`.
    fn transfer(&self, addr: u8, write: &[u8], read: &mut [u8]) -> Result<()> {
        self.set_enabled(false)?;
        self.write(IC_TAR, u32::from(addr & 0x7F));
        let _ = self.read(IC_CLR_INTR);
        self.set_enabled(true)?;

        for (i, &b) in write.iter().enumerate() {
            self.wait_tx_space()?;
            let stop = if read.is_empty() && i + 1 == write.len() {
                CMD_STOP
            } else {
                0
            };
            self.write(IC_DATA_CMD, u32::from(b) | stop);
        }

        if !read.is_empty() {
            let mut issued = 0usize;
            let mut received = 0usize;
            while received < read.len() {
                while issued < read.len() && issued - received < 8 {
                    if (self.read(IC_STATUS) & STAT_TFNF) == 0 {
                        break;
                    }
                    let restart = if issued == 0 && !write.is_empty() {
                        CMD_RESTART
                    } else {
                        0
                    };
                    let stop = if issued + 1 == read.len() {
                        CMD_STOP
                    } else {
                        0
                    };
                    self.write(IC_DATA_CMD, CMD_READ | restart | stop);
                    issued += 1;
                }
                read[received] = self.wait_rx_byte()?;
                received += 1;
            }
        } else {
            let deadline = uptime_ms() + TIMEOUT_MS;
            while (self.read(IC_STATUS) & STAT_TFE) == 0 {
                if (self.read(IC_RAW_INTR_STAT) & INTR_TX_ABRT) != 0 {
                    let _ = self.read(IC_CLR_TX_ABRT);
                    return Err(errno::ENODEV);
                }
                if uptime_ms() > deadline {
                    return Err(errno::EIO);
                }
            }
        }
        let _ = self.wait_idle();
        if (self.read(IC_RAW_INTR_STAT) & INTR_TX_ABRT) != 0 {
            let _ = self.read(IC_CLR_TX_ABRT);
            return Err(errno::ENODEV);
        }
        Ok(())
    }
}

/// Active I2C-HID pointer/touchscreen and/or consumer-button device on one DesignWare I2C bus.
pub struct Bus {
    i2c: DwI2c,
    addr: u8,
    desc: HidDescriptor,
    layouts: Layouts,
    buttons: Option<Buttons>,
    touch: Touch,
    pad: HidTouchpad,
}

impl Bus {
    /// Initializes a DesignWare I2C controller and probes for an I2C-HID touchscreen, touchpad,
    /// or hardware button array (Volume/Brightness/Home). Returns `Ok(None)` if none answers.
    pub fn open(virt_base: usize) -> Result<Option<Self>> {
        let i2c = DwI2c { base: virt_base };
        i2c.init()?;

        for addr in PROBE_ADDRS {
            for reg in PROBE_REGS {
                let mut raw_desc = [0u8; HID_DESC_LEN];
                if i2c
                    .transfer(addr, &reg.to_le_bytes(), &mut raw_desc)
                    .is_err()
                {
                    continue;
                }
                let Some(desc) = HidDescriptor::parse(&raw_desc) else {
                    continue;
                };
                // Power on and reset the HID device.
                let _ = i2c.transfer(addr, &desc.set_power_cmd(false), &mut []);
                sleep(5);
                let _ = i2c.transfer(addr, &desc.reset_cmd(), &mut []);
                sleep(20);
                // Drain the 2-byte reset sentinel (0x0000).
                let mut sentinel = [0u8; 2];
                let _ = i2c.transfer(addr, &[], &mut sentinel);

                let len = usize::from(desc.report_desc_len);
                let mut rdesc = [0u8; 2048];
                if i2c
                    .transfer(addr, &desc.report_desc_reg.to_le_bytes(), &mut rdesc[..len])
                    .is_err()
                {
                    continue;
                }
                let layouts = pointer::layouts(&rdesc[..len]).unwrap_or_default();
                let buttons = media::layout(&rdesc[..len]).map(Buttons::new);
                if layouts.is_empty() && buttons.is_none() {
                    continue;
                }
                let kind = if layouts.touchpad.is_some() {
                    "I2C-HID Touchpad"
                } else if layouts.is_touchscreen() {
                    "I2C-HID Touchscreen"
                } else if !layouts.is_empty() {
                    "I2C-HID Pointer"
                } else {
                    "I2C-HID Buttons"
                };
                println!(
                    "[usb]    {kind} ({:04x}:{:04x} @ I2C {:#04x})",
                    desc.vendor_id, desc.product_id, addr
                );
                if !layouts.is_empty() {
                    // Announce pointer presence to the desktop.
                    input::mouse(Moved::default());
                }
                return Ok(Some(Self {
                    i2c,
                    addr,
                    desc,
                    layouts,
                    buttons,
                    touch: Touch::default(),
                    pad: HidTouchpad::default(),
                }));
            }
        }
        Ok(None)
    }

    /// Polls one I2C-HID input report and advances touchscreen/touchpad & button timers.
    pub fn tick(&mut self) {
        self.touch.tick();
        self.pad.tick();
        if let Some(buttons) = &mut self.buttons {
            buttons.repeat();
        }
        let max_len = usize::from(self.desc.max_input_len).min(128);
        let mut buf = [0u8; 128];
        if self
            .i2c
            .transfer(self.addr, &[], &mut buf[..max_len])
            .is_ok()
            && let Some(report) = i2c::input_report(&buf[..max_len])
        {
            if let Some(moved) = self.layouts.mouse.and_then(|l| l.read(report)) {
                self.touch.handle(moved, self.layouts.touchpad.is_some());
            }
            if let Some(frame) = self.layouts.touchpad.and_then(|p| p.read(report)) {
                self.pad.handle(frame);
            }
            if let Some(buttons) = &mut self.buttons {
                buttons.report(report);
            }
        }
    }
}
