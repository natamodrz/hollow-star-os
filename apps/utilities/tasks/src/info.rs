//! The Information page: the computer and what is in use now.

use core::fmt::Write;

use libdelta::delta_abi::gpu::{
    GPU_TELEM_CLOCKS, GPU_TELEM_TEMP, GPU_TELEM_VRAM, GPU_TEMP_UNKNOWN,
};
use libdelta::delta_abi::{
    DESKTOP_GRAPHICS_HOST, DesktopPacket, FB_BLITTER, FB_CPU, FB_EXTERNAL_GPU, FB_FLIP, FB_FLIP_3D,
    FB_FLIP_COPY, FbPacket, MSG_DESKTOP_GRAPHICS, MSG_FB_GET_INFO, SVC_DESKTOP, SVC_FB, pack_msg,
    unpack_msg,
};
use libdelta::{fs, gpu, hardware_text, port_call, service_lookup, sys_caps};
use libdelta_ui::i18n::tr;
use libdelta_ui::{ACCENT_AMBER, Align, Canvas, MUTED, Rect, TEXT, Text, font};

use crate::{MARGIN, TABS, Tasks, duration};

const ROW: i32 = 20;

/// Who brings the pictures to the screen.
pub fn graphics() -> &'static str {
    let host = || {
        let port = service_lookup(SVC_DESKTOP).ok()?;
        let reply = port_call(
            port,
            &pack_msg(MSG_DESKTOP_GRAPHICS, &DesktopPacket::empty()),
        )
        .ok()?;
        unpack_msg::<DesktopPacket>(&reply).map(|reply| reply.arg & DESKTOP_GRAPHICS_HOST != 0)
    };
    if host() == Some(true) {
        return tr(
            "the graphics processor of the computer that runs this virtual machine",
            "procesor graficzny komputera, na którym działa ta maszyna wirtualna",
        );
    }
    let state = || {
        let port = service_lookup(SVC_FB).ok()?;
        let reply = port_call(port, &pack_msg(MSG_FB_GET_INFO, &FbPacket::empty())).ok()?;
        unpack_msg::<FbPacket>(&reply).map(|info| info.hw_active)
    };
    match state() {
        Some(FB_EXTERNAL_GPU) => tr(
            "external GPU driver (svc.gpu)",
            "zewnętrzny sterownik GPU (svc.gpu)",
        ),
        Some(FB_FLIP_3D) => tr(
            "Intel HD VSync + blitter + 3D engine (RCS0)",
            "Intel HD VSync + blitter + silnik 3D (RCS0)",
        ),
        Some(FB_FLIP_COPY) => tr(
            "two pictures in turn, Intel HD copies them",
            "dwa obrazy na zmianę, kopiuje je Intel HD",
        ),
        Some(FB_FLIP) => tr(
            "two pictures in turn (Intel HD)",
            "dwa obrazy na zmianę (Intel HD)",
        ),
        Some(FB_BLITTER) => tr("copied by the graphics chip", "kopiuje układ graficzny"),
        Some(FB_CPU) | None => tr("drawn by the processor", "rysuje procesor"),
        Some(_) => tr(
            "drawn by the processor, the chip failed its test",
            "rysuje procesor, układ nie przeszedł testu",
        ),
    }
}

struct Lines<'a, 'b> {
    canvas: &'a mut Canvas<'b>,
    y: i32,
}

impl Lines<'_, '_> {
    fn title(&mut self, text: &str) {
        self.y += 6;
        self.canvas
            .text(&font::BOLD, MARGIN, self.y, text, ACCENT_AMBER);
        self.y += ROW;
    }

    fn line(&mut self, label: &str, value: &str) {
        self.canvas
            .text(&font::TEXT, MARGIN + 8, self.y, label, MUTED);
        let vx = MARGIN + 190;
        let max_w = (self.canvas.width() - vx - MARGIN).max(120);
        let h = self.canvas.text_wrapped(
            &font::TEXT,
            Rect::new(vx, self.y, max_w, ROW * 2),
            value,
            TEXT,
            Align::Left,
        );
        self.y += h.max(ROW);
    }
}

pub fn draw(canvas: &mut Canvas, tasks: &Tasks) {
    let mut buffer = [0; 4096];
    let hardware = hardware_text(&mut buffer).unwrap_or("");
    let find = |kind: &str| {
        let mut lines = hardware.lines().filter_map(|line| line.split_once(' '));
        lines
            .find(|line| line.0 == kind)
            .map_or("-", |line| line.1.trim())
    };
    let mut lines = Lines {
        canvas,
        y: TABS + 8,
    };
    let caps = sys_caps().ok();

    lines.title(tr("Processor", "Procesor"));
    lines.line("Model", find("cpu"));
    let mut text = Text::<96>::default();
    let _ = write!(text, "{}", tasks.cpus);
    lines.line(
        tr("Processors (with threads)", "Procesory (z wątkami)"),
        &text,
    );
    let busy: u32 = tasks.rows().iter().map(|row| row.busy).sum();
    text = Text::default();
    let busy = busy.min(1000);
    let _ = write!(text, "{}{}{}%", busy / 10, tr('.', ','), busy % 10);
    lines.line(tr("Busy", "Zajęcie"), &text);

    lines.title(tr("Memory", "Pamięć"));
    let (total, free) = caps.map_or((0, 0), |c| {
        (c.ram_total_bytes >> 20, c.ram_free_bytes >> 20)
    });
    text = Text::default();
    let _ = write!(text, "{total} MiB");
    lines.line(tr("Installed", "Zainstalowana"), &text);
    text = Text::default();
    let _ = write!(text, "{} MiB / {free} MiB", total.saturating_sub(free));
    lines.line(tr("Used / free", "Używana / wolna"), &text);
    let own: u64 = tasks
        .rows()
        .iter()
        .map(|r| u64::from(r.info.memory_kib))
        .sum();
    text = Text::default();
    let _ = write!(text, "{} MiB", own >> 10);
    lines.line(tr("Used by programs", "Używana przez programy"), &text);

    lines.title(tr("Graphics", "Grafika"));
    lines.line(tr("Screen", "Ekran"), find("screen"));
    if let Ok(adapter) = gpu::adapter()
        && !adapter.name_str().is_empty()
    {
        text = Text::default();
        if adapter.vram_mib > 0 {
            let _ = write!(
                text,
                "{} ({} MiB VRAM)",
                adapter.name_str(),
                adapter.vram_mib
            );
        } else {
            let _ = write!(text, "{}", adapter.name_str());
        }
        lines.line(tr("GPU", "Karta GPU"), &text);
        if let Ok(telem) = gpu::telemetry() {
            text = Text::default();
            let mut sep = "";
            if telem.flags & GPU_TELEM_VRAM != 0 && telem.vram_total_mib > 0 {
                let _ = write!(
                    text,
                    "{sep}VRAM {}/{} MiB",
                    telem.vram_used_mib, telem.vram_total_mib
                );
                sep = "  ";
            }
            if telem.flags & GPU_TELEM_TEMP != 0 && telem.temp_c != GPU_TEMP_UNKNOWN {
                let _ = write!(text, "{sep}{} C", telem.temp_c);
                sep = "  ";
            }
            if telem.flags & GPU_TELEM_CLOCKS != 0 && telem.core_mhz > 0 {
                let _ = write!(text, "{sep}{} MHz", telem.core_mhz);
            }
            if !text.is_empty() {
                lines.line(tr("GPU sensors", "Czujniki GPU"), &text);
            }
        }
    } else {
        lines.line(tr("Pictures", "Obrazy"), graphics());
    }

    lines.title("System");
    lines.line(
        tr("Running for", "Działa od"),
        &duration(libdelta::uptime_ms() / 1000),
    );
    text = Text::default();
    let system = tasks.rows().iter().filter(|r| r.info.system != 0).count();
    let all = tasks.rows().len();
    let (of, parts) = (
        tr("of them", "z nich"),
        tr("parts of the system", "części systemu"),
    );
    let _ = write!(text, "{all}, {of} {system} {parts}");
    lines.line(tr("Running programs", "Działające programy"), &text);

    lines.title(tr("Disks", "Dyski"));
    let _ = fs::disks(|disk| {
        let mut text = Text::<96>::default();
        let gb = |bytes: u64| (bytes / 1_000_000_000, bytes / 100_000_000 % 10);
        let ((free, part), (all, rest)) = (gb(disk.free_bytes), gb(disk.total_bytes));
        let point = tr('.', ',');
        let word = tr("free", "wolne");
        let _ = write!(
            text,
            "{free}{point}{part} / {all}{point}{rest} GB {word}   {}",
            disk.name
        );
        lines.line(disk.path, &text);
    });
}
