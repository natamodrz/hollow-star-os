//! Copying in a window of its own, which shows how far it got: the file, the amount, the speed
//! and the time left. Large files go in parts, so their size is not limited by memory.

use core::fmt::Write;

use libdelta::delta_abi::{KeyCode, LAUNCH_COPY, NOTIFY_OK, errno};
use libdelta::fs::{self, PART};
use libdelta::{Result, uptime_ms};
use libdelta_ui::client::{self, Event, Window};
use libdelta_ui::i18n::tr;
use libdelta_ui::{ACCENT, BG, BORDER, MUTED, PANEL_ALT, Rect, TEXT, Text, font, settings};

use crate::dialog::amount;
use crate::items::{self, Item, Path};

const WIDTH: i32 = 460;
const HEIGHT: i32 = 200;
const EDGE: i32 = 20;
/// Between two pictures of the window.
const DRAW_MS: u64 = 100;
const CANCELLED: isize = -125;
/// Bytes read at once from a disc. CD and DVD drives are slow, and the file server serves one
/// program at a time: smaller parts keep the others from waiting long.
const DISC_PART: usize = 256 * 1024;

/// Starts copying `paths` (one per line) to `dir` in another window, so that this one stays usable.
pub fn start(paths: &str, dir: &str) -> Result<()> {
    let mut job: Text<2048> = Text::default();
    let _ = writeln!(job, "{dir}");
    for path in paths.lines() {
        // A folder cannot contain itself.
        if dir
            .strip_prefix(path)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        {
            return Err(errno::EINVAL);
        }
        if writeln!(job, "{path}").is_err() {
            return Err(errno::ENOMEM);
        }
    }
    let mut name = Path::default();
    let _ = write!(name, "/user/.copy-{}", uptime_ms());
    fs::write(&name, job.as_bytes())?;
    client::open_path(LAUNCH_COPY, &name)
}

struct Progress {
    total_bytes: u64,
    total_files: u32,
    bytes: u64,
    files: u32,
    file: Text<64>,
    dir: Text<64>,
    started: u64,
    drawn: u64,
}

/// Copies what the file `job` lists, then removes it.
pub fn run(job: &str) -> Result<()> {
    settings::load();
    let text = fs::read(job);
    let _ = fs::remove(job);
    let text = text?;
    let mut lines = core::str::from_utf8(&text)
        .map_err(|_| errno::EINVAL)?
        .lines();
    let dir = lines.next().ok_or(errno::EINVAL)?;
    let mut window = Window::open(tr("Copying", "Kopiowanie"), WIDTH as usize, HEIGHT as usize)?;
    let mut progress = Progress {
        total_bytes: 0,
        total_files: 0,
        bytes: 0,
        files: 0,
        file: Text::default(),
        dir: Text::from(dir.rsplit_once('/').map_or(dir, |p| p.1)),
        started: uptime_ms(),
        drawn: 0,
    };
    progress.draw(&mut window);
    for path in lines.clone() {
        count(path, &mut progress)?;
    }
    progress.started = uptime_ms();
    let mut result = Ok(());
    for path in lines {
        let name = path.rsplit_once('/').map_or(path, |p| p.1);
        result =
            items::free_path(dir, name).and_then(|to| copy(path, &to, &mut progress, &mut window));
        if result.is_err() {
            break;
        }
    }
    match result {
        Ok(()) => {
            client::notify_kind(
                tr("Copy finished", "Kopiowanie zakończone"),
                &progress.dir,
                NOTIFY_OK,
                4000,
            );
            Ok(())
        }
        Err(CANCELLED) => Ok(()),
        Err(code) => {
            let _ = client::show_error(&progress.file, code);
            Err(code)
        }
    }
}

/// Adds the size of everything below `path`.
fn count(path: &str, progress: &mut Progress) -> Result<()> {
    let stat = fs::stat(path)?;
    if !stat.is_dir {
        progress.total_bytes += stat.size as u64;
        progress.total_files += 1;
        return Ok(());
    }
    let list = fs::list(path)?;
    for item in core::str::from_utf8(&list)
        .unwrap_or("")
        .lines()
        .filter_map(Item::parse)
    {
        count(&items::join(path, &item.name)?, progress)?;
    }
    Ok(())
}

fn copy(from: &str, to: &str, progress: &mut Progress, window: &mut Window) -> Result<()> {
    let stat = fs::stat(from)?;
    if stat.is_dir {
        fs::make_dir(to)?;
        let list = fs::list(from)?;
        let lines = core::str::from_utf8(&list).unwrap_or("").lines();
        for item in lines.filter_map(Item::parse) {
            let (from, to) = (items::join(from, &item.name)?, items::join(to, &item.name)?);
            copy(&from, &to, progress, window)?;
        }
        return Ok(());
    }
    progress.file = Text::from(from);
    let size = stat.size as u64;
    let result = if size <= PART as u64 {
        let data = if size == 0 {
            None
        } else {
            Some(fs::read_part(from, 0, size as usize)?)
        };
        progress.bytes += size;
        fs::write(to, data.as_deref().unwrap_or(&[]))
    } else {
        fs::create(to, size).and_then(|()| {
            let mut offset = 0;
            let disc = matches!(
                from.trim_start_matches('/').split('/').next(),
                Some("cd" | "cd2")
            );
            let part = if disc { DISC_PART } else { PART };
            while offset < size {
                let data = fs::read_part(from, offset, part)?;
                if data.is_empty() {
                    return Err(errno::EIO);
                }
                fs::write_part(to, offset, &data)?;
                offset += data.len() as u64;
                progress.bytes += data.len() as u64;
                progress.update(window)?;
            }
            Ok(())
        })
    };
    if result.is_err() {
        // A half-copied file is no use.
        let _ = fs::remove(to);
        return result;
    }
    progress.files += 1;
    progress.update(window).inspect_err(|_| {
        let _ = fs::remove(to);
    })
}

impl Progress {
    /// Draws now and then, and stops on Cancel.
    fn update(&mut self, window: &mut Window) -> Result<()> {
        while let Some(event) = window.event(0) {
            let cancel = match event {
                Event::Key(KeyCode::Esc, _) => true,
                Event::Click { x, y, .. } => cancel_button().contains(x, y),
                _ => false,
            };
            if cancel {
                return Err(CANCELLED);
            }
        }
        if uptime_ms() - self.drawn >= DRAW_MS {
            self.draw(window);
        }
        Ok(())
    }

    fn draw(&mut self, window: &mut Window) {
        self.drawn = uptime_ms();
        let mut canvas = window.canvas();
        canvas.fill(canvas.clip(), BG);
        let mut heading: Text<96> = Text::default();
        let _ = match self.total_files {
            0 => write!(
                heading,
                "{}",
                tr("Preparing to copy...", "Przygotowanie kopiowania...")
            ),
            files => write!(
                heading,
                "{} {files} {} {}",
                tr("Copying", "Kopiowanie"),
                tr(if files == 1 { "file to" } else { "files to" }, "plików do"),
                &*self.dir
            ),
        };
        canvas.text(&font::BOLD, EDGE, 18, &heading, TEXT);
        let file = self.file.rsplit_once('/').map_or(&*self.file, |p| p.1);
        canvas.text(&font::TEXT, EDGE, 44, file, MUTED);

        let bar = Rect::new(EDGE, 72, WIDTH - 2 * EDGE, 12);
        canvas.rounded(bar, 6, PANEL_ALT, 255);
        if let Some(done) = (bar.w as u64 * self.bytes).checked_div(self.total_bytes) {
            let done = (done as i32).max(12);
            canvas.rounded(Rect::new(bar.x, bar.y, done, bar.h), 6, ACCENT, 255);
        }
        let mut line: Text<128> = Text::default();
        let _ = write!(
            line,
            "{} {} {}   ·   {} {} {}",
            &*amount(self.bytes),
            tr("of", "z"),
            &*amount(self.total_bytes),
            self.files,
            tr("of", "z"),
            self.total_files
        );
        canvas.text(&font::TEXT, EDGE, 96, &line, TEXT);

        let elapsed = uptime_ms().saturating_sub(self.started).max(1);
        let speed = self.bytes * 1000 / elapsed;
        let mut line: Text<128> = Text::default();
        if elapsed >= 1000 && speed > 0 {
            let left = (self.total_bytes - self.bytes.min(self.total_bytes)) / speed;
            let _ = write!(
                line,
                "{} {}/s   ·   {} ",
                tr("Speed", "Szybkość"),
                &*amount(speed),
                tr("Time left: about", "Pozostało około")
            );
            let _ = match left {
                0..60 => write!(line, "{} s", left.max(1)),
                60..3600 => write!(line, "{} min", left.div_ceil(60)),
                _ => write!(line, "{} h {} min", left / 3600, left % 3600 / 60),
            };
        }
        canvas.text(&font::TEXT, EDGE, 118, &line, MUTED);

        let cancel = cancel_button();
        canvas.rounded(cancel, 8, PANEL_ALT, 255);
        canvas.outline(cancel, 8, BORDER);
        canvas.text_centered(&font::BOLD, cancel, tr("Cancel", "Anuluj"), TEXT);
        window.present();
    }
}

fn cancel_button() -> Rect {
    Rect::new(WIDTH - EDGE - 110, HEIGHT - EDGE - 34, 110, 34)
}
