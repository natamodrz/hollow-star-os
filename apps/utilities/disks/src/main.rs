#![no_std]
#![no_main]

//! Disk management: the disks with their partitions, and how full the open partitions are.

#[path = "../../../install/src/disk.rs"]
mod disk;

use core::cell::RefCell;
use core::fmt::Write;

use disk::{BUFFER, RemoteDisk};
use libdelta::delta_abi::{KeyCode, LAUNCH_FOLDER, SVC_BLK};
use libdelta::{Shm, fs, println, service_lookup};
use libdelta_ui::client::{self, Event, Window};
use libdelta_ui::i18n::tr;
use libdelta_ui::theme::{CYAN, OK_GREEN, WARN_RED};
use libdelta_ui::{
    ACCENT, ACCENT_AMBER, BG, BORDER, Canvas, MUTED, PANEL, PANEL_ALT, Rect, TEXT, Text, font,
};
use vfs_core::disk::{Disk, SECTOR};
use vfs_core::{MAX_DISKS, PARTITION_DELTAFS, PARTITION_FAT32, PARTITION_LINUX, partitions};

const WIDTH: i32 = 600;
const HEIGHT: i32 = 440;
const MARGIN: i32 = 16;
const MOST_MOUNTS: usize = 12;

#[derive(Clone, Copy)]
struct Found {
    name: Text<40>,
    sectors: u64,
    parts: [Option<(u8, u64, u64)>; 4],
}

#[derive(Clone, Copy, Default)]
struct Mount {
    path: Text<24>,
    kind: Text<12>,
    total: u64,
    free: u64,
    writable: bool,
}

struct Disks {
    disks: [Option<Found>; MAX_DISKS],
    mounts: [Mount; MOST_MOUNTS],
    count: usize,
    /// A mounted partition.
    selected: usize,
    /// The file system chosen for the selected partition, while asking whether to erase it.
    format: Option<u8>,
}

/// File systems that can be made, with the names shown.
const SYSTEMS: [(u8, &str); 2] = [(PARTITION_FAT32, "FAT32"), (PARTITION_DELTAFS, "DeltaFS")];

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    let mut window = match Window::open(tr("Disks", "Dyski"), WIDTH as usize, HEIGHT as usize) {
        Ok(window) => window,
        Err(code) => {
            println!("No window: error {code}");
            return 1;
        }
    };
    let mut disks = Disks {
        disks: [None; MAX_DISKS],
        mounts: [Mount::default(); MOST_MOUNTS],
        count: 0,
        selected: 0,
        format: None,
    };
    find_disks(&mut disks.disks);
    loop {
        read_mounts(&mut disks);
        draw(&mut window.canvas(), &disks);
        window.present();
        let count = disks.count.max(1);
        let event = window.event(2000);
        if let Some(kind) = disks.format {
            disks.format = match event {
                Some(Event::Key(KeyCode::Esc, _)) => None,
                Some(Event::Key(KeyCode::Left | KeyCode::Right | KeyCode::Tab, _)) => {
                    Some(SYSTEMS[usize::from(kind == SYSTEMS[0].0)].0)
                }
                Some(Event::Key(KeyCode::Enter, _)) => format(&mut window, &mut disks, kind),
                Some(Event::Click { x, y, .. }) => {
                    let [cancel, erase] = dialog_buttons();
                    let picked = (0..SYSTEMS.len()).find(|i| system_button(*i).contains(x, y));
                    match picked {
                        Some(i) => Some(SYSTEMS[i].0),
                        None if erase.contains(x, y) => format(&mut window, &mut disks, kind),
                        None if cancel.contains(x, y) => None,
                        None => Some(kind),
                    }
                }
                _ => Some(kind),
            };
            continue;
        }
        match event {
            Some(Event::Key(KeyCode::Esc, _)) => return 0,
            Some(Event::Key(KeyCode::Down | KeyCode::Tab, _)) => {
                disks.selected = (disks.selected + 1) % count;
            }
            Some(Event::Key(KeyCode::Up, _)) => {
                disks.selected = (disks.selected + count - 1) % count;
            }
            Some(Event::Key(KeyCode::Enter, _)) => open(&disks),
            Some(Event::Click { x, y, .. }) => {
                if open_button().contains(x, y) {
                    open(&disks);
                }
                if format_button().contains(x, y) && can_format(&disks) {
                    disks.format = Some(PARTITION_FAT32);
                }
                if let Some(i) = (0..disks.count).find(|i| mount_row(*i).contains(x, y)) {
                    disks.selected = i;
                }
            }
            _ => {}
        }
    }
}

/// Shows the files of the chosen partition.
fn open(disks: &Disks) {
    if let Some(mount) = disks.mounts.get(disks.selected).filter(|_| disks.count > 0) {
        let _ = client::open_path(LAUNCH_FOLDER, &mount.path);
    }
}

/// The chosen partition, unless the system needs it.
fn can_format(disks: &Disks) -> bool {
    let mount = disks.mounts.get(disks.selected).filter(|_| disks.count > 0);
    mount.is_some_and(|m| !matches!(m.path.trim_matches('/'), "system" | "user" | "boot"))
}

/// Erases the chosen partition. Asks no more afterwards.
fn format(window: &mut Window, disks: &mut Disks, kind: u8) -> Option<u8> {
    let path = disks.mounts[disks.selected].path;
    let mut canvas = window.canvas();
    let area = dialog_area();
    canvas.rounded(area, 12, PANEL_ALT, 255);
    canvas.outline(area, 12, ACCENT);
    canvas.text_centered(
        &font::BOLD,
        area,
        tr("Formatting...", "Formatowanie..."),
        TEXT,
    );
    window.present();
    if let Err(code) = fs::format(&path, kind) {
        let _ = client::show_error(&path, code);
    }
    // The table may say something else now.
    find_disks(&mut disks.disks);
    None
}

/// Fixed disks of `svc.blk`, with their partition tables.
fn find_disks(found: &mut [Option<Found>; MAX_DISKS]) {
    let Ok(server) = service_lookup(SVC_BLK) else {
        return;
    };
    let Ok(buffer) = Shm::new(BUFFER) else { return };
    if buffer.allow(server).is_err() {
        return;
    }
    let buffer = RefCell::new(buffer);
    for (number, place) in found.iter_mut().enumerate() {
        let Ok(mut disk) = RemoteDisk::open(server, number, &buffer) else {
            continue;
        };
        let name = match disk.name() {
            "RAM disk" => tr("Live system (memory)", "System live (pamięć)"),
            name => name,
        };
        *place = Some(Found {
            name: Text::from(name),
            sectors: disk.sectors(),
            parts: partitions(&mut disk),
        });
    }
}

fn read_mounts(disks: &mut Disks) {
    let mut count = 0;
    let _ = fs::partitions(|partition| {
        if let Some(place) = disks.mounts.get_mut(count) {
            *place = Mount {
                path: Text::from(partition.path),
                kind: Text::from(partition.kind),
                total: partition.total_bytes,
                free: partition.free_bytes,
                writable: partition.writable,
            };
            count += 1;
        }
    });
    disks.count = count;
    disks.selected = disks.selected.min(count.saturating_sub(1));
}

fn size(bytes: u64) -> Text<16> {
    let mut text = Text::default();
    let mb = bytes / 1_000_000;
    let _ = if mb >= 1000 {
        write!(text, "{}.{} GB", mb / 1000, mb % 1000 / 100)
    } else {
        write!(text, "{mb} MB")
    };
    text
}

fn kind(kind: u8) -> (&'static str, u32) {
    match kind {
        PARTITION_DELTAFS => ("DeltaFS", ACCENT),
        PARTITION_FAT32 | 0x0B => ("FAT32", OK_GREEN),
        PARTITION_LINUX => ("Linux", CYAN),
        0x07 => ("NTFS", 0x005C_A8FF),
        0x05 | 0x0F | 0x85 => (tr("Extended", "Rozszerzona"), MUTED),
        _ => (tr("Other", "Inna"), MUTED),
    }
}

fn mount_row(i: usize) -> Rect {
    Rect::new(MARGIN, 260 + i as i32 * 26, WIDTH - 2 * MARGIN, 24)
}

fn open_button() -> Rect {
    Rect::new(WIDTH - MARGIN - 130, HEIGHT - MARGIN - 32, 130, 32)
}

fn format_button() -> Rect {
    let open = open_button();
    Rect::new(open.x - 140, open.y, 130, open.h)
}

fn dialog_area() -> Rect {
    Rect::new(MARGIN + 40, 90, WIDTH - 2 * MARGIN - 80, 230)
}

fn system_button(i: usize) -> Rect {
    let area = dialog_area();
    Rect::new(area.x + 20 + i as i32 * 150, area.y + 104, 140, 34)
}

/// Cancel, and Format.
fn dialog_buttons() -> [Rect; 2] {
    let area = dialog_area();
    let y = area.y + area.h - 52;
    [
        Rect::new(area.x + area.w - 280, y, 120, 34),
        Rect::new(area.x + area.w - 150, y, 130, 34),
    ]
}

/// Asks whether to erase the chosen partition, and with which file system.
fn draw_dialog(canvas: &mut Canvas, disks: &Disks, kind: u8) {
    let area = dialog_area();
    canvas.rounded(area, 12, PANEL, 255);
    canvas.outline(area, 12, WARN_RED);
    let mut title: Text<64> = Text::default();
    let path = &*disks.mounts[disks.selected].path;
    let _ = write!(title, "{} {path}?", tr("Format", "Sformatować"));
    canvas.text(&font::BOLD, area.x + 20, area.y + 18, &title, TEXT);
    let warning = tr(
        "All files on it will be erased.",
        "Wszystkie pliki na niej zostaną usunięte.",
    );
    canvas.text(&font::TEXT, area.x + 20, area.y + 44, warning, WARN_RED);
    let hint = tr("File system:", "System plików:");
    canvas.text(&font::TEXT, area.x + 20, area.y + 78, hint, MUTED);
    for (i, (code, name)) in SYSTEMS.into_iter().enumerate() {
        let button = system_button(i);
        let chosen = code == kind;
        canvas.rounded(button, 8, if chosen { PANEL_ALT } else { BG }, 255);
        canvas.outline(button, 8, if chosen { ACCENT } else { BORDER });
        canvas.text_centered(
            &font::BOLD,
            button,
            name,
            if chosen { ACCENT_AMBER } else { TEXT },
        );
    }
    let [cancel, erase] = dialog_buttons();
    canvas.rounded(cancel, 8, PANEL_ALT, 255);
    canvas.outline(cancel, 8, BORDER);
    canvas.text_centered(&font::BOLD, cancel, tr("Cancel", "Anuluj"), TEXT);
    canvas.rounded(erase, 8, WARN_RED, 255);
    canvas.text_centered(&font::BOLD, erase, tr("Format", "Formatuj"), TEXT);
}

fn draw(canvas: &mut Canvas, disks: &Disks) {
    canvas.fill(canvas.clip(), BG);
    canvas.text(&font::BOLD, MARGIN, 14, tr("Disks", "Dyski"), ACCENT_AMBER);
    let mut y = 40;
    for found in disks.disks.iter().flatten() {
        let mut title: Text<64> = Text::default();
        let bytes = found.sectors * SECTOR as u64;
        let _ = write!(title, "{}   {}", &*found.name, &*size(bytes));
        canvas.text(&font::TEXT, MARGIN, y, &title, TEXT);
        // The partitions where they are on the disk.
        let bar = Rect::new(MARGIN, y + 20, WIDTH - 2 * MARGIN, 26);
        canvas.rounded(bar, 6, PANEL, 255);
        canvas.outline(bar, 6, BORDER);
        let mut legend = MARGIN;
        for (number, part) in found.parts.iter().enumerate() {
            let Some((code, start, sectors)) = *part else {
                continue;
            };
            let total = found.sectors.max(1);
            let x = bar.x + (bar.w as u64 * start / total) as i32;
            let w = ((bar.w as u64 * sectors / total) as i32).max(3);
            let (name, color) = kind(code);
            canvas.rounded(Rect::new(x + 1, bar.y + 3, w - 2, bar.h - 6), 4, color, 200);
            let mut text: Text<48> = Text::default();
            let _ = write!(
                text,
                "{} {}: {name}, {}",
                tr("Part", "Część"),
                number + 1,
                &*size(sectors * SECTOR as u64)
            );
            legend = canvas.text(&font::TEXT, legend, y + 52, &text, MUTED) + 16;
        }
        if found.parts.iter().all(Option::is_none) {
            canvas.text(
                &font::TEXT,
                MARGIN,
                y + 52,
                tr("No partitions", "Brak partycji"),
                MUTED,
            );
        }
        y += 82;
        if y > 200 {
            break;
        }
    }
    canvas.text(
        &font::BOLD,
        MARGIN,
        236,
        tr("Open partitions", "Otwarte partycje"),
        ACCENT_AMBER,
    );
    for (i, mount) in disks.mounts[..disks.count].iter().enumerate() {
        let row = mount_row(i);
        if row.y + row.h > open_button().y - 4 {
            break;
        }
        let chosen = i == disks.selected;
        if chosen {
            canvas.rounded(row, 6, PANEL_ALT, 255);
            canvas.outline(row, 6, ACCENT);
        }
        canvas.text(
            &font::TEXT,
            row.x + 8,
            row.y + 4,
            &mount.path,
            if chosen { ACCENT_AMBER } else { TEXT },
        );
        canvas.text(&font::TEXT, row.x + 130, row.y + 4, &mount.kind, MUTED);
        let used = mount.total.saturating_sub(mount.free);
        let bar = Rect::new(row.x + 220, row.y + 8, 160, 8);
        canvas.rounded(bar, 4, PANEL, 255);
        let filled = (used * bar.w as u64 / mount.total.max(1)) as i32;
        let full = mount.free < mount.total / 10;
        if filled > 0 {
            canvas.rounded(
                Rect::new(bar.x, bar.y, filled.max(8), 8),
                4,
                if full { WARN_RED } else { ACCENT },
                255,
            );
        }
        let mut text: Text<48> = Text::default();
        let _ = write!(text, "{} {}", &*size(mount.free), tr("free", "wolne"));
        if !mount.writable {
            let _ = write!(text, ", {}", tr("read only", "tylko odczyt"));
        }
        canvas.text(&font::TEXT, bar.x + bar.w + 12, row.y + 4, &text, MUTED);
    }
    let button = open_button();
    canvas.rounded(button, 8, ACCENT, 255);
    canvas.text_centered(&font::BOLD, button, tr("Show files", "Pokaż pliki"), BG);
    let button = format_button();
    let usable = can_format(disks);
    canvas.rounded(button, 8, PANEL_ALT, 255);
    canvas.outline(button, 8, BORDER);
    let label = tr("Format...", "Formatuj...");
    canvas.text_centered(
        &font::BOLD,
        button,
        label,
        if usable { TEXT } else { MUTED },
    );
    if let Some(kind) = disks.format {
        draw_dialog(canvas, disks, kind);
    }
}
