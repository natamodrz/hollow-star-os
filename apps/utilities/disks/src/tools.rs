//! Tools that work for some time: how fast a disk is, whether all of it can be read, and what
//! takes the space of a partition. All of them only read.

use core::fmt::Write;

use libdelta::{fs, uptime_ms};
use libdelta_ui::Text;
use libdelta_ui::i18n::tr;
use vfs_core::disk::{Disk, SECTOR};

use crate::disk::{BUFFER, RemoteDisk};
use crate::size;

/// Between two pictures.
const STEP_MS: u64 = 120;
const SPEED_MS: u64 = 4000;
const SEEKS: u64 = 100;
/// Folders that are remembered while the files are counted.
const MOST_FOLDERS: usize = 48;
pub const SHOWN: usize = 8;

type Path = Text<160>;

pub struct Report {
    pub title: &'static str,
    pub lines: [Text<96>; 10],
    pub count: usize,
    /// How much is done, in thousandths.
    pub part: u32,
    pub done: bool,
}

impl Report {
    pub fn new(title: &'static str) -> Self {
        Self {
            title,
            lines: [Text::default(); 10],
            count: 0,
            part: 0,
            done: false,
        }
    }

    pub fn line(&mut self, label: &str, value: &str) {
        if let Some(line) = self.lines.get_mut(self.count) {
            let _ = write!(line, "{label}: {value}");
            self.count += 1;
        }
    }
}

#[expect(
    clippy::large_enum_variant,
    reason = "there is only one, without a heap"
)]
enum Work<'a> {
    Speed {
        disk: RemoteDisk<'a>,
        read: u64,
        ms: u64,
        seeks: u64,
        seek_ms: u64,
    },
    Surface {
        disk: RemoteDisk<'a>,
        lba: u64,
        bad: u64,
        /// First sector that cannot be read.
        first: Option<u64>,
    },
    Usage {
        /// Folders that are still to count, with the place of their first folder in `found`.
        open: [(Path, usize); MOST_FOLDERS],
        left: usize,
        found: [(Text<40>, u64); 24],
        count: usize,
        files: u64,
        /// Some folders were left out.
        partly: bool,
    },
}

/// A tool at work.
pub struct Job<'a> {
    work: Work<'a>,
    start: u64,
    pub report: Report,
}

/// Name in a line of a folder list, `[DIR]  name/` or `[FILE] name (12 B)`, and the size of a file.
fn entry(line: &str) -> Option<(&str, Option<u64>)> {
    if let Some(name) = line.strip_prefix("[DIR]  ") {
        return Some((name.trim_end_matches('/'), None));
    }
    let (name, size) = line.strip_prefix("[FILE] ")?.rsplit_once(" (")?;
    let size = size.trim_end_matches([' ', 'B', ')']);
    Some((name, Some(size.parse().unwrap_or(0))))
}

fn speed(bytes: u64, ms: u64) -> Text<24> {
    let mut text = Text::default();
    let tenths = bytes / ms.max(1) / 100;
    let _ = write!(text, "{}{}{} MB/s", tenths / 10, tr('.', ','), tenths % 10);
    text
}

impl<'a> Job<'a> {
    fn new(work: Work<'a>, title: &'static str) -> Self {
        Self {
            work,
            start: uptime_ms(),
            report: Report::new(title),
        }
    }

    pub fn speed(disk: RemoteDisk<'a>) -> Self {
        let work = Work::Speed {
            disk,
            read: 0,
            ms: 0,
            seeks: 0,
            seek_ms: 0,
        };
        Self::new(work, tr("Speed test", "Test szybkości"))
    }

    pub fn surface(disk: RemoteDisk<'a>) -> Self {
        let work = Work::Surface {
            disk,
            lba: 0,
            bad: 0,
            first: None,
        };
        Self::new(work, tr("Surface check", "Sprawdzanie powierzchni"))
    }

    pub fn usage(path: &str) -> Self {
        let mut open = [(Path::default(), usize::MAX); MOST_FOLDERS];
        open[0].0 = Text::from(path.trim_end_matches('/'));
        let work = Work::Usage {
            open,
            left: 1,
            found: [(Text::default(), 0); 24],
            count: 0,
            files: 0,
            partly: false,
        };
        Self::new(work, tr("What takes the space", "Co zajmuje miejsce"))
    }

    /// Works for a moment and describes what is known then.
    pub fn step(&mut self) {
        let end = uptime_ms() + STEP_MS;
        while !self.report.done && uptime_ms() < end {
            self.work();
        }
        self.describe();
    }

    fn work(&mut self) {
        let report = &mut self.report;
        match &mut self.work {
            Work::Speed {
                disk,
                read,
                ms,
                seeks,
                seek_ms,
            } => {
                let mut data = [0; BUFFER / 4];
                let chunk = (data.len() / SECTOR) as u64;
                let room = disk.sectors().saturating_sub(chunk).max(1);
                let start = uptime_ms();
                if *ms < SPEED_MS {
                    // Several reads, because the clock only knows hundredths of a second.
                    for _ in 0..16 {
                        let lba = *read / SECTOR as u64 % room;
                        if disk.read(lba, &mut data).is_err() {
                            (report.done, *read) = (true, 0);
                            return;
                        }
                        *read += data.len() as u64;
                    }
                    *ms += uptime_ms() - start;
                    report.part = (*ms * 700 / SPEED_MS).min(700) as u32;
                } else {
                    // Places far from each other.
                    for _ in 0..10 {
                        *seeks += 1;
                        let lba = seeks.wrapping_mul(0x9E37_79B9_7F4A_7C15) % room;
                        let _ = disk.read(lba, &mut data[..8 * SECTOR]);
                    }
                    *seek_ms += uptime_ms() - start;
                    report.part = (700 + *seeks * 300 / SEEKS).min(1000) as u32;
                    report.done = *seeks >= SEEKS;
                }
            }
            Work::Surface {
                disk,
                lba,
                bad,
                first,
            } => {
                let mut data = [0; BUFFER / 4];
                let sectors = disk.sectors();
                let count = (sectors - *lba).min((data.len() / SECTOR) as u64);
                let bytes = count as usize * SECTOR;
                if disk.read(*lba, &mut data[..bytes]).is_err() {
                    // Looks for the sectors that cannot be read.
                    for sector in *lba..*lba + count {
                        if disk.read(sector, &mut data[..SECTOR]).is_err() {
                            *bad += 1;
                            first.get_or_insert(sector);
                        }
                    }
                }
                *lba += count;
                report.part = (*lba * 1000 / sectors.max(1)) as u32;
                report.done = *lba >= sectors;
            }
            Work::Usage {
                open,
                left,
                found,
                count,
                files,
                partly,
            } => {
                let Some(index) = left.checked_sub(1) else {
                    report.done = true;
                    report.part = 1000;
                    return;
                };
                let (folder, group) = open[index];
                *left = index;
                let Ok(list) = fs::list(&folder) else { return };
                for line in core::str::from_utf8(&list).unwrap_or("").lines() {
                    let Some((name, bytes)) = entry(line) else {
                        continue;
                    };
                    let place = match group {
                        usize::MAX if *count < found.len() => {
                            found[*count] = (Text::from(name), 0);
                            *count += 1;
                            *count - 1
                        }
                        usize::MAX => found.len() - 1,
                        group => group,
                    };
                    let mut path = folder;
                    path.push_str("/");
                    path.push_str(name);
                    if let Some(bytes) = bytes {
                        found[place].1 += bytes;
                        *files += 1;
                    } else if let Some(free) = open.get_mut(*left) {
                        *free = (path, place);
                        *left += 1;
                    } else {
                        *partly = true;
                    }
                }
                report.part = (report.part + 7).min(950);
            }
        }
    }

    fn describe(&mut self) {
        let report = &mut self.report;
        report.count = 0;
        report.lines = [Text::default(); 10];
        let seconds = (uptime_ms() - self.start) / 1000;
        match &mut self.work {
            Work::Speed {
                disk,
                read,
                ms,
                seeks,
                seek_ms,
            } => {
                report.line(tr("Disk", "Dysk"), disk.name());
                if report.done && *read == 0 {
                    let text = tr("the disk cannot be read", "nie można odczytać dysku");
                    return report.line(tr("Error", "Błąd"), text);
                }
                report.line(
                    tr("Reading in a row", "Odczyt po kolei"),
                    &speed(*read, *ms),
                );
                if let Some(tenths) = (*seek_ms * 10).checked_div(*seeks) {
                    let mut text = Text::<32>::default();
                    let _ = write!(text, "{}{}{} ms", tenths / 10, tr('.', ','), tenths % 10);
                    report.line(
                        tr("Time to find 4 KiB anywhere", "Dostęp do dowolnych 4 KiB"),
                        &text,
                    );
                }
            }
            Work::Surface {
                disk,
                lba,
                bad,
                first,
            } => {
                report.line(tr("Disk", "Dysk"), disk.name());
                let mut text = Text::<64>::default();
                let read = *lba * SECTOR as u64;
                let all = disk.sectors() * SECTOR as u64;
                let _ = write!(text, "{} / {}", &*size(read), &*size(all));
                report.line(tr("Read", "Odczytano"), &text);
                let ms = uptime_ms() - self.start;
                if !report.done {
                    report.line(tr("Speed", "Szybkość"), &speed(read, ms));
                    let rest = (all - read) / (read / ms.max(1)).max(1) / 1000;
                    let mut text = Text::<32>::default();
                    let _ = write!(text, "{} min {} s", rest / 60, rest % 60);
                    report.line(tr("Time left", "Pozostało"), &text);
                }
                let mut text = Text::<64>::default();
                let _ = write!(text, "{bad}");
                if let Some(first) = first {
                    let word = tr("the first one at", "pierwszy pod numerem");
                    let _ = write!(text, ", {word} {first}");
                }
                report.line(tr("Bad sectors", "Uszkodzone sektory"), &text);
                if report.done {
                    let text = match *bad {
                        0 => tr("the whole disk can be read", "cały dysk da się odczytać"),
                        _ => tr(
                            "copy your files to another disk",
                            "skopiuj pliki na inny dysk",
                        ),
                    };
                    report.line(tr("Result", "Wynik"), text);
                }
            }
            Work::Usage {
                found,
                count,
                files,
                partly,
                ..
            } => {
                let found = &mut found[..*count];
                let mut order: [usize; 24] = core::array::from_fn(|i| i);
                let order = &mut order[..found.len()];
                order.sort_unstable_by_key(|i| core::cmp::Reverse(found[*i].1));
                for i in order.iter().take(SHOWN) {
                    report.line(&found[*i].0, &size(found[*i].1));
                }
                let mut text = Text::<64>::default();
                let _ = write!(text, "{files}");
                if *partly {
                    text.push_str(tr(" (not all folders)", " (nie wszystkie foldery)"));
                }
                if !report.done {
                    let _ = write!(text, "   {seconds} s");
                }
                report.line(tr("Files", "Pliki"), &text);
            }
        }
    }
}
