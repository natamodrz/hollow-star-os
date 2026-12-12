//! Makes a wallpaper or the picture of the account of a picture.

use core::fmt::Write;

use libdelta::delta_abi::{LAUNCH_WARNING, errno};
use libdelta::{Result, fs, hardware_text, uptime_ms};
use libdelta_ui::accounts::{self, Face, Symbol};
use libdelta_ui::client::{self, Window};
use libdelta_ui::i18n::tr;
use libdelta_ui::{BG, Rect, TEXT, Text, font, photo, settings, wallpaper};

const WIDTH: i32 = 340;
const HEIGHT: i32 = 84;

/// Uses the picture `path` as wallpaper or for the account (`face`), and tells if that is not possible.
pub fn run(path: &str, face: bool) -> Result<()> {
    settings::load();
    let title = match face {
        true => tr("Account picture", "Zdjęcie konta"),
        false => tr("Wallpaper", "Tapeta"),
    };
    let mut window = Window::open(title, WIDTH as usize, HEIGHT as usize)?;
    let mut canvas = window.canvas();
    canvas.fill(canvas.clip(), BG);
    let text = tr("Preparing the picture...", "Przygotowywanie obrazu...");
    canvas.text_centered(&font::TEXT, Rect::new(0, 0, WIDTH, HEIGHT), text, TEXT);
    window.present();
    let result = match face {
        true => prepare_face(path),
        false => prepare(path),
    };
    drop(window);
    match result {
        Ok(()) => Ok(()),
        Err(errno::EINVAL) => client::show_message(
            LAUNCH_WARNING,
            tr(
                "This picture cannot be read.",
                "Tego obrazu nie da się odczytać.",
            ),
        ),
        Err(code) => client::show_error(path, code),
    }
}

fn prepare_face(path: &str) -> Result<()> {
    let side = accounts::PHOTO as usize;
    let mut picture = photo::open(&fs::read(path)?, (side, side))?;
    let size = (picture.width, picture.height);
    accounts::save_photo(picture.pixels(), size)?;
    let all = settings::load();
    let mut face = Face::parse(settings::get(&all, "face").unwrap_or(""));
    face.symbol = Symbol::Photo;
    settings::save(&settings::set(&all, "face", &face.text()))?;
    client::settings_changed()
}

fn prepare(path: &str) -> Result<()> {
    let screen = screen().unwrap_or((1024, 768));
    let mut picture = photo::open(&fs::read(path)?, screen)?;
    let size = (picture.width, picture.height);
    wallpaper::file::save(picture.pixels(), size, screen)?;
    // Another number, so that everybody sees that it has changed.
    let mut value = Text::<32>::default();
    let _ = write!(value, "file:{}", uptime_ms() & 0x3FFF_FFFF);
    settings::save(&settings::set(&settings::load(), "picture", &value))?;
    client::settings_changed()
}

/// Width and height of the screen.
fn screen() -> Option<(usize, usize)> {
    let mut buffer = [0; 4096];
    let text = hardware_text(&mut buffer).ok()?;
    let line = text.lines().find_map(|line| line.strip_prefix("screen "))?;
    let (width, height) = line.split(' ').next()?.split_once('x')?;
    Some((width.parse().ok()?, height.parse().ok()?))
}
