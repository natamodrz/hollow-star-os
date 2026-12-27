#![no_std]
#![no_main]

//! Reads the icons of installed programs: `icon.png` in a bundle, and those that the `.desktop`
//! files of the Linux system name. The desktop starts it when there are new programs and gets
//! finished pixels, so a broken file can only stop this program, which has the rights of the
//! account and no others.

use core::fmt::Write as _;

use libdelta::delta_abi::{
    DesktopPacket, ICON_OF_PROGRAM, ICON_SIZE, MSG_DESKTOP_ICON, SVC_DESKTOP, errno, pack_msg,
    unpack_msg,
};
use libdelta::{Result, Shm, fs, port_call, service_lookup};
use libdelta_ui::client::pixels;
use libdelta_ui::{Text, linux};
use libmedia::{icon, png};

const _: () = assert!(icon::SIDE == ICON_SIZE);

type Path = Text<240>;

/// Icons are not larger, neither in pixels nor as a file.
const WIDEST: usize = 1024;
const LONGEST: usize = 4 * 1024 * 1024;
/// The folders of `hicolor`, from the best one on: 64 pixels are what the desktop keeps, and larger
/// ones get smaller.
const SIZES: [u32; 9] = [64, 72, 96, 128, 48, 256, 512, 32, 24];
/// How `lin-compat` keeps symbolic links: a file with this and the target.
const LINK: &[u8] = b"\x7fSYMLINK\n";
const LINKS: usize = 8;

struct Icons {
    port: usize,
    /// What the desktop reads.
    frame: Shm,
}

impl Icons {
    fn new() -> Result<Self> {
        let port = service_lookup(SVC_DESKTOP)?;
        let frame = Shm::new(icon::SIDE * icon::SIDE * 4)?;
        frame.allow(port)?;
        Ok(Self { port, frame })
    }

    /// Gives the desktop the picture in a file for the program `name`.
    fn send(&mut self, name: &str, file: &[u8]) -> Result<()> {
        let info = png::Info::read(file).ok_or(errno::EINVAL)?;
        if info.width.max(info.height) > WIDEST {
            return Err(errno::EINVAL);
        }
        let mut scratch = Shm::new(info.scratch())?;
        let mut picture = Shm::new(info.width * info.height * 4)?;
        let picture = pixels(&mut picture);
        png::decode_clear(file, &info, &mut scratch, picture).ok_or(errno::EINVAL)?;
        let out = pixels(&mut self.frame).first_chunk_mut();
        let out = out.ok_or(errno::EINVAL)?;
        let size = (info.width, info.height);
        let side = icon::fit(picture, size, out).ok_or(errno::EINVAL)?;
        let mut packet = DesktopPacket::with_text(name.as_bytes());
        packet.arg = ICON_OF_PROGRAM;
        (packet.width, packet.height) = (side as u32, side as u32);
        packet.shm_id = self.frame.id() as u64;
        let reply = port_call(self.port, &pack_msg(MSG_DESKTOP_ICON, &packet))?;
        let reply = unpack_msg::<DesktopPacket>(&reply).ok_or(errno::EIO)?;
        match reply.status {
            status if status < 0 => Err(status as isize),
            _ => Ok(()),
        }
    }

    /// Bundles in a folder for programs.
    fn bundles(&mut self, folder: &str) {
        each_entry(folder, "[DIR]  ", |line| {
            let bundle = line.trim_end_matches('/');
            let Some(name) = bundle.strip_suffix(".hsapp") else {
                return;
            };
            let mut path = Path::default();
            let _ = write!(path, "{folder}/{bundle}/icon.png");
            if let Some(file) = read(&path) {
                let mut key = Text::<64>::from("app:");
                key.push_str(name);
                let _ = self.send(&key, &file);
            }
        });
    }

    /// The programs of the Linux system in the folder `root`.
    fn linux(&mut self, root: &str) {
        let mut folder = Path::from(root);
        folder.push_str("/usr/share/applications");
        each_entry(&folder, "[FILE] ", |line| {
            let name = line.rsplit_once(" (").map_or(line, |(name, _)| name);
            let Some(short) = name.strip_suffix(".desktop") else {
                return;
            };
            let mut path = Path::from(&*folder);
            let _ = write!(path, "/{name}");
            let Some(file) = read(&path) else {
                return;
            };
            let text = core::str::from_utf8(&file).unwrap_or("");
            let Some(entry) = linux::entry(text, false).filter(|entry| !entry.icon.is_empty())
            else {
                return;
            };
            let mut key = Text::<64>::from("linux:");
            key.push_str(short);
            if key.len() + 1 + entry.class.len() <= 64 && !entry.class.is_empty() {
                let _ = write!(key, "\n{}", entry.class);
            }
            self.linux_icon(root, entry.icon, &key);
        });
    }

    /// `icon` is a path or a name in the usual folders. The first one that can be read counts.
    fn linux_icon(&mut self, root: &str, icon: &str, key: &str) {
        let mut try_one = |path: &Path| {
            let file = follow(root, path);
            file.is_some_and(|file| self.send(key, &file).is_ok())
        };
        let mut path = Path::from(icon);
        if icon.starts_with('/') {
            try_one(&path);
            return;
        }
        let name = icon.strip_suffix(".png").unwrap_or(icon);
        for size in SIZES {
            path = Path::from("/usr/share/icons/hicolor/");
            let _ = write!(path, "{size}x{size}/apps/{name}.png");
            if try_one(&path) {
                return;
            }
        }
        path = Path::from("/usr/share/pixmaps/");
        let _ = write!(path, "{name}.png");
        try_one(&path);
    }
}

/// Calls `visit` with the lines of a list of files that start with `kind`, without it.
fn each_entry(folder: &str, kind: &str, mut visit: impl FnMut(&str)) {
    let list = fs::list(folder).ok();
    let text = list.as_deref().and_then(|l| core::str::from_utf8(l).ok());
    let lines = text.unwrap_or("").lines();
    lines
        .filter_map(|line| line.strip_prefix(kind))
        .for_each(&mut visit);
}

fn read(path: &str) -> Option<Shm> {
    let stat = fs::stat(path).ok()?;
    let fits = !stat.is_dir && (1..=LONGEST).contains(&stat.size);
    fits.then(|| fs::read(path).ok())?
}

/// Reads a file of the Linux system, whose links are only right below its folder.
fn follow(root: &str, path: &Path) -> Option<Shm> {
    let mut path = *path;
    for _ in 0..LINKS {
        let mut whole = Path::from(root);
        whole.push_str(&path);
        let file = read(&whole)?;
        let Some(target) = file.strip_prefix(LINK) else {
            return Some(file);
        };
        let target = core::str::from_utf8(target).ok()?.trim_end();
        path = join(&path, target);
    }
    None
}

/// The target of a link, without `.` and `..`, seen from the file that has it.
fn join(file: &Path, target: &str) -> Path {
    let mut path = match target.starts_with('/') {
        true => Path::default(),
        false => Path::from(file.rsplit_once('/').map_or("", |(folder, _)| folder)),
    };
    for part in target.split('/') {
        match part {
            "" | "." => {}
            ".." => path = Path::from(path.rsplit_once('/').map_or("", |(above, _)| above)),
            _ => {
                let _ = write!(path, "/{part}");
            }
        }
    }
    path
}

fn run() -> Result<()> {
    let mut icons = Icons::new()?;
    icons.bundles("/user/apps");
    if let Some(session) = fs::session() {
        let mut folder = Path::from("/user/");
        let _ = write!(folder, "{}/apps", session.name());
        icons.bundles(&folder);
    }
    if linux::is_ready() {
        icons.linux(&linux::root());
    }
    Ok(())
}

#[unsafe(no_mangle)]
pub extern "C" fn delta_main() -> usize {
    match run() {
        Ok(()) => 0,
        Err(code) => code.unsigned_abs(),
    }
}
