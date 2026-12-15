//! Text about the hardware: titles, and lines like `name: value`.

use core::fmt::{self, Write};

use libdelta::delta_abi::power::{
    MSG_POWER_STATUS, POWER_FLAG_CHARGING, POWER_FLAG_EXTERNAL, PowerStatusPacket,
};
use libdelta::delta_abi::{
    AudioPacket, FB_BLITTER, FB_CPU, FB_FLIP, FB_FLIP_3D, FB_FLIP_COPY, FbPacket, IpcMessage,
    KbdDiagPacket, MSG_AUDIO_STATUS, MSG_FB_GET_INFO, MSG_KBD_DIAG, SVC_AUDIO, SVC_FB, SVC_POWER,
    SVC_USB, errno, pack_msg, unpack_msg,
};
use libdelta::{Result, fs, hardware_text, port_call, service_lookup};
use libdelta_ui::Text;
use libdelta_ui::i18n::tr;

pub type Report = Text<6144>;

/// Makers of PCI devices.
const MAKERS: [(&str, &str); 23] = [
    ("8086", "Intel"),
    ("1022", "AMD"),
    ("1002", "AMD/ATI"),
    ("10de", "NVIDIA"),
    ("10ec", "Realtek"),
    ("14e4", "Broadcom"),
    ("168c", "Atheros"),
    ("1969", "Atheros"),
    ("11ab", "Marvell"),
    ("1b4b", "Marvell"),
    ("1106", "VIA"),
    ("1039", "SiS"),
    ("197b", "JMicron"),
    ("1814", "Ralink"),
    ("104c", "Texas Instruments"),
    ("1180", "Ricoh"),
    ("1217", "O2 Micro"),
    ("1013", "Cirrus Logic"),
    ("1234", "QEMU"),
    ("1b36", "QEMU"),
    ("1af4", "Virtio"),
    ("15ad", "VMware"),
    ("80ee", "VirtualBox"),
];

/// Lines that fit next to each other in the window.
const TABLES_PER_LINE: usize = 7;

pub fn report() -> Report {
    let mut buffer = [0; 4096];
    let hardware = hardware_text(&mut buffer).unwrap_or("");
    let mut report = Report::default();
    // What does not fit is left out.
    let _ = write(&mut report, hardware);
    report
}

fn write(out: &mut Report, hardware: &str) -> fmt::Result {
    let find = |kind| {
        let mut lines = hardware.lines().filter_map(|line| line.split_once(' '));
        lines.find(|line| line.0 == kind).map(|line| line.1)
    };
    let none = tr("not found", "nie znaleziono");
    let device = tr("Device", "Urządzenie");

    writeln!(out, "{}", tr("Processor", "Procesor"))?;
    let model = find("cpu").filter(|name| !name.is_empty());
    writeln!(out, "Model: {}", model.unwrap_or(none))?;

    writeln!(out, "\nACPI")?;
    match find("acpi").and_then(|acpi| acpi.split_once(' ')) {
        Some((version, rest)) => {
            writeln!(out, "{}: {version}.0", tr("Version", "Wersja"))?;
            let mut words = rest.split(' ');
            let maker = words.next().unwrap_or("");
            writeln!(out, "{}: {maker}", tr("Maker", "Producent"))?;
            let mut words = words.peekable();
            while words.peek().is_some() {
                write!(out, "{}:", tr("Tables", "Tabele"))?;
                for word in words.by_ref().take(TABLES_PER_LINE) {
                    write!(out, " {word}")?;
                }
                out.write_char('\n')?;
            }
        }
        None => writeln!(out, "ACPI: {none}")?,
    }

    writeln!(out, "\n{}", tr("Graphics", "Grafika"))?;
    if let Some((size, bits)) = find("screen").and_then(|screen| screen.split_once(' ')) {
        let depth = tr("bits per pixel", "bity na piksel");
        writeln!(out, "{}: {size}, {bits} {depth}", tr("Screen", "Ekran"))?;
    }
    devices(out, hardware, device, &["03"])?;
    acceleration(out)?;
    let panel = find("gma").map(|text| (tr("Panel size", "Wymiary matrycy"), text));
    let intel = find("igfx").map(|text| ("Intel HD Graphics", text));
    for (name, text) in panel.into_iter().chain(intel) {
        let (result, state) = text.split_once(": ").unwrap_or((text, ""));
        writeln!(out, "{name}: {result}")?;
        for part in [0..4, 4..8, 8..11] {
            write!(out, "{}:", tr("Registers", "Rejestry"))?;
            for value in state.split(' ').skip(part.start).take(part.len()) {
                write!(out, " {value}")?;
            }
            out.write_char('\n')?;
        }
    }

    writeln!(out, "\n{}", tr("Battery", "Bateria"))?;
    battery(out, none)?;

    writeln!(out, "\n{}", tr("Sound", "Dźwięk"))?;
    devices(out, hardware, device, &["04"])?;
    match sound_status() {
        Ok(AudioPacket {
            sample_count: 0, ..
        }) => writeln!(out, "{}: AC'97", tr("Driver", "Sterownik"))?,
        Ok(status) => {
            let (codec, outputs) = (status.sample_count, status.duration_ms);
            let (maker, model) = (codec >> 16, codec & 0xFFFF);
            writeln!(out, "{}: HD Audio", tr("Driver", "Sterownik"))?;
            writeln!(out, "{}: {maker:04x}:{model:04x}", tr("Codec", "Kodek"))?;
            writeln!(out, "{}: {outputs}", tr("Outputs", "Wyjścia"))?;
        }
        Err(_) => writeln!(
            out,
            "{}: {}",
            tr("Driver", "Sterownik"),
            tr("not running", "nie działa")
        )?,
    }

    writeln!(out, "\nUSB")?;
    devices(out, hardware, tr("Controller", "Kontroler"), &["0c03"])?;
    usb_devices(out)?;

    writeln!(out, "\n{}", tr("Disks", "Dyski"))?;
    devices(out, hardware, tr("Controller", "Kontroler"), &["01"])?;
    let _ = fs::disks(|disk| {
        let gib = disk.total_bytes / (1024 * 1024 * 1024);
        let _ = writeln!(out, "{}: {}, {gib} GiB", tr("Disk", "Dysk"), disk.name);
    });
    let _ = fs::partitions(|disk| {
        let mib = disk.total_bytes / (1024 * 1024);
        let partition = tr("Partition", "Partycja");
        let _ = writeln!(out, "{partition}: {}, {}, {mib} MiB", disk.path, disk.kind);
    });

    writeln!(out, "\n{}", tr("Network", "Sieć"))?;
    devices(out, hardware, device, &["02", "0d"])?;
    let no_driver = tr("there is none yet", "jeszcze go nie ma");
    writeln!(out, "{}: {no_driver}", tr("Driver", "Sterownik"))?;

    writeln!(out, "\n{}", tr("Other devices", "Inne urządzenia"))?;
    let known = [
        "00", "05", "06", "07", "08", "09", "0b", "0c00", "0c05", "10", "11", "ff",
    ];
    devices(out, hardware, device, &known)
}

/// Whether the graphics adapter copies the picture to the screen.
fn acceleration(out: &mut Report) -> fmt::Result {
    let ask = || {
        port_call(
            service_lookup(SVC_FB)?,
            &pack_msg(MSG_FB_GET_INFO, &FbPacket::empty()),
        )
    };
    let reply = ask().ok().and_then(|msg| unpack_msg::<FbPacket>(&msg));
    let state = reply.map_or(0, |reply| reply.hw_active);
    write!(out, "{}: ", tr("Acceleration", "Akceleracja"))?;
    match state {
        FB_BLITTER => writeln!(out, "{}", tr("on", "włączona")),
        FB_FLIP_3D => writeln!(
            out,
            "{}",
            tr(
                "two pictures, blitter, and Haswell 3D engine (RCS0)",
                "dwa obrazy, blitter i silnik 3D Haswell (RCS0)"
            )
        ),
        FB_FLIP_COPY => writeln!(
            out,
            "{}",
            tr(
                "two pictures and the blitter, in time with the screen",
                "dwa obrazy i blitter, w takt ekranu"
            )
        ),
        FB_FLIP => writeln!(
            out,
            "{}",
            tr(
                "two pictures, in time with the screen",
                "dwa obrazy, w takt ekranu"
            )
        ),
        FB_CPU => writeln!(out, "{}", tr("not possible", "niemożliwa")),
        _ => writeln!(out, "{} ({state})", tr("does not work", "nie działa")),
    }
}

fn battery(out: &mut Report, none: &str) -> fmt::Result {
    let ask = |tag| port_call(service_lookup(SVC_POWER)?, &IpcMessage::new(tag));
    let status = ask(MSG_POWER_STATUS).ok();
    let Some(status) = status.and_then(|msg| unpack_msg::<PowerStatusPacket>(&msg)) else {
        return writeln!(out, "{}: {none}", tr("Battery", "Bateria"));
    };
    if status.present != 0 {
        let (percent, volts) = (status.percent, status.millivolts);
        writeln!(out, "{}: {percent}%", tr("Charge", "Naładowanie"))?;
        writeln!(out, "{}: {volts} mV", tr("Voltage", "Napięcie"))?;
        let charging = match status.flags & POWER_FLAG_CHARGING {
            0 => tr("no", "nie"),
            _ => tr("yes", "tak"),
        };
        writeln!(out, "{}: {charging}", tr("Charging", "Ładuje się"))?;
    } else {
        writeln!(out, "{}: {none}", tr("Battery", "Bateria"))?;
    }
    let power = match status.flags & POWER_FLAG_EXTERNAL {
        0 => tr("battery", "bateria"),
        _ => tr("power supply", "zasilacz"),
    };
    writeln!(out, "{}: {power}", tr("Power", "Zasilanie"))?;
    match ask(MSG_KBD_DIAG)
        .ok()
        .and_then(|msg| unpack_msg::<KbdDiagPacket>(&msg))
    {
        Some(line) => writeln!(
            out,
            "{}: {}",
            tr("BIOS code", "Kod BIOS-u"),
            line.text_str()
        ),
        None => Ok(()),
    }
}

/// Writes all PCI devices whose class starts with one of `classes`.
fn devices(out: &mut Report, hardware: &str, name: &str, classes: &[&str]) -> fmt::Result {
    for line in hardware
        .lines()
        .filter_map(|line| line.strip_prefix("pci "))
    {
        let Some((class, id)) = line.split_once(' ') else {
            continue;
        };
        if !classes.iter().any(|start| class.starts_with(start)) {
            continue;
        }
        let kind = match class {
            "0c0300" => "UHCI ",
            "0c0310" => "OHCI ",
            "0c0320" => "EHCI ",
            "0c0330" => "xHCI ",
            "010601" => "AHCI ",
            _ if class.starts_with("0101") => "IDE ",
            _ if class.starts_with("0200") => "Ethernet ",
            _ if class.starts_with("0280") => "Wi-Fi ",
            _ if class.starts_with("06") => tr("Bridge ", "Mostek "),
            _ => "",
        };
        let maker = MAKERS.iter().find(|maker| id.starts_with(maker.0));
        let maker = maker.map_or("", |maker| maker.1);
        let space = if maker.is_empty() { "" } else { " " };
        writeln!(out, "{name}: {kind}{maker}{space}({id})")?;
    }
    Ok(())
}

fn usb_devices(out: &mut Report) -> fmt::Result {
    let Ok(port) = service_lookup(SVC_USB) else {
        return Ok(());
    };
    for line in 0..=u8::MAX {
        let mut request = KbdDiagPacket::empty();
        request.line = line;
        let reply = port_call(port, &pack_msg(MSG_KBD_DIAG, &request));
        let Some(reply) = reply.ok().and_then(|msg| unpack_msg::<KbdDiagPacket>(&msg)) else {
            break;
        };
        if line >= reply.count {
            break;
        }
        let text = reply.text.get(..reply.len.into()).unwrap_or(&[]);
        let mut words = core::str::from_utf8(text).unwrap_or("").split(' ');
        if words.next() != Some("device") {
            continue;
        }
        let (id, class) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
        let kind = match class {
            "1" => tr("Sound", "Dźwięk"),
            "3" => tr("Keyboard or mouse", "Klawiatura lub mysz"),
            "7" => tr("Printer", "Drukarka"),
            "8" => tr("Disk", "Dysk"),
            "9" => tr("Hub", "Koncentrator"),
            "14" => tr("Camera", "Kamera"),
            "224" => "Bluetooth",
            _ => tr("Unknown", "Nieznane"),
        };
        write!(out, "{}: {kind} ({id})", tr("Connected", "Podłączone"))?;
        match words.nth(1) {
            Some("0") if class == "8" => writeln!(out, ", {}", tr("no answer", "nie odpowiada"))?,
            Some(mib) if class == "8" => writeln!(out, ", {mib} MiB")?,
            _ => writeln!(out)?,
        }
    }
    Ok(())
}

fn sound_status() -> Result<AudioPacket> {
    let port = service_lookup(SVC_AUDIO)?;
    let reply = port_call(port, &IpcMessage::new(MSG_AUDIO_STATUS))?;
    unpack_msg(&reply).ok_or(errno::EIO)
}
