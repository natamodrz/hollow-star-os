use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use crate::accounts;
use crate::batch::Batch;
use crate::deltafs::{self, DeltaFs, Grouped, ROLE_SYSTEM, ROLE_USER, Waiting, crc32};
use crate::disk::{CACHE_BYTES, Cached, Disk, Error, LARGE_BYTES, Partition, Result, SECTOR, put};
use crate::ext2::Ext2;
use crate::fat32::Fat32;
use crate::iso9660::Iso9660;
use crate::{Entry, FileSystem, PARTITION_DELTAFS, PARTITION_FAT32, Vfs, partitions, proc};
use delta_abi::{BATCH_MAKE_DIR, BATCH_REMOVE, BATCH_WRITE};

/// Disk in memory. Sectors never written are zero.
#[derive(Clone, Default)]
struct Ram {
    sectors: u64,
    data: HashMap<u64, [u8; SECTOR]>,
    /// Number of sector writes until the power fails.
    power: Option<usize>,
}

impl Ram {
    fn new(mib: u64) -> Self {
        Self {
            sectors: mib * 2048,
            ..Self::default()
        }
    }
}

impl Disk for Ram {
    fn sectors(&self) -> u64 {
        self.sectors
    }

    fn name(&self) -> &str {
        "A test"
    }

    fn read(&mut self, lba: u64, data: &mut [u8]) -> Result<()> {
        assert!(data.len().is_multiple_of(SECTOR));
        for (i, sector) in data.chunks_mut(SECTOR).enumerate() {
            let lba = lba + i as u64;
            assert!(lba < self.sectors);
            sector.copy_from_slice(self.data.get(&lba).unwrap_or(&[0; SECTOR]));
        }
        Ok(())
    }

    fn write(&mut self, lba: u64, data: &[u8]) -> Result<()> {
        assert!(data.len().is_multiple_of(SECTOR));
        for (i, sector) in data.chunks(SECTOR).enumerate() {
            let lba = lba + i as u64;
            assert!(lba < self.sectors);
            if let Some(left) = &mut self.power {
                *left = left.checked_sub(1).ok_or(Error::Io)?;
            }
            self.data.insert(lba, sector.try_into().unwrap());
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}

fn content(fs: &mut dyn FileSystem, disk: &mut dyn Disk, path: &str) -> Result<Vec<u8>> {
    let size = fs.stat(disk, path)?.size as usize;
    let mut data = vec![0; size + 10];
    let len = fs.read(disk, path, 0, &mut data)?;
    data.truncate(len);
    Ok(data)
}

fn names(fs: &mut dyn FileSystem, disk: &mut dyn Disk, path: &str) -> Vec<String> {
    let mut names = Vec::new();
    fs.list(disk, path, &mut |name, _| names.push(name.to_string()))
        .unwrap();
    names.sort();
    names
}

fn pattern(len: usize, seed: usize) -> Vec<u8> {
    (0..len).map(|i| (i * 7 + i / 251 + seed) as u8).collect()
}

/// Everything a writable file system must be able to do.
fn exercise(disk: &mut Ram, mount: &dyn Fn(&mut dyn Disk) -> Box<dyn FileSystem>) {
    let mut fs = mount(disk);
    let free = fs.free_bytes(disk).unwrap();
    fs.make_dir(disk, "Katalog notatek").unwrap();
    fs.make_dir(disk, "/Katalog notatek/").unwrap();
    for len in [0, 1, 511, 512, 4096, 4097, 100_000, 1_500_000] {
        let path = format!("Katalog notatek/Zażółć {len}.md");
        for seed in 0..2 {
            let data = pattern(len, seed);
            fs.write(disk, &path, &data).unwrap();
            assert!(content(&mut *fs, disk, &path).unwrap() == data);
        }
        let mut part = [0; 700];
        let read = fs.read(disk, &path, 300, &mut part).unwrap();
        assert_eq!(part[..read], pattern(len, 1)[300.min(len)..1000.min(len)]);
    }
    // Enough names to extend the directory.
    for i in 0..150 {
        fs.write(disk, &format!("Katalog notatek/{i}"), &[i])
            .unwrap();
    }

    let mut fs = mount(disk);
    assert_eq!(names(&mut *fs, disk, "").len(), 1);
    assert_eq!(names(&mut *fs, disk, "Katalog notatek").len(), 158);
    for i in 0..150 {
        let path = format!("Katalog notatek/{i}");
        assert_eq!(content(&mut *fs, disk, &path).unwrap(), [i]);
    }
    let big = "Katalog notatek/Zażółć 1500000.md";
    assert!(content(&mut *fs, disk, big).unwrap() == pattern(1_500_000, 1));

    assert_eq!(fs.write(disk, "Katalog notatek", b""), Err(Error::IsDir));
    assert_eq!(fs.write(disk, "nie/ma", b""), Err(Error::NotFound));
    assert_eq!(fs.remove(disk, "brak"), Err(Error::NotFound));
    assert_eq!(fs.remove(disk, "Katalog notatek"), Err(Error::NotEmpty));
    assert_eq!(fs.make_dir(disk, ""), Err(Error::IsDir));

    // A file that does not fit leaves the old one alone.
    let too_big = vec![1; free as usize + 1];
    assert_eq!(fs.write(disk, big, &too_big), Err(Error::NoSpace));
    assert!(content(&mut *fs, disk, big).unwrap() == pattern(1_500_000, 1));

    for name in names(&mut *fs, disk, "Katalog notatek") {
        fs.remove(disk, &format!("Katalog notatek/{name}")).unwrap();
    }
    fs.remove(disk, "Katalog notatek").unwrap();
    assert_eq!(names(&mut *fs, disk, ""), [""; 0]);
    assert_eq!(fs.free_bytes(disk).unwrap(), free);
    assert_eq!(mount(disk).free_bytes(disk).unwrap(), free);
}

#[test]
fn deltafs_moves_files_and_directories() {
    let mut disk = Ram::new(16);
    let disk = &mut disk;
    DeltaFs::format(disk, ROLE_USER, "USER").unwrap();
    let fs = &mut DeltaFs::mount(disk).unwrap();
    for dir in ["a", "a/b", "c"] {
        fs.make_dir(disk, dir).unwrap();
    }
    fs.write(disk, "a/b/file", b"text").unwrap();
    fs.write(disk, "c/other", b"").unwrap();
    let free = fs.free_bytes(disk).unwrap();
    fs.rename(disk, "a/b/file", "a/b/new name").unwrap();
    fs.rename(disk, "a/b", "c/d").unwrap();
    assert_eq!(content(fs, disk, "c/d/new name").unwrap(), b"text");
    assert_eq!(names(fs, disk, "a"), [""; 0]);
    assert_eq!(fs.rename(disk, "c", "c/d/e"), Err(Error::BadName));
    assert_eq!(fs.rename(disk, "c/d", "c/other"), Err(Error::Exists));
    assert_eq!(fs.rename(disk, "c/none", "a/x"), Err(Error::NotFound));
    assert_eq!(fs.free_bytes(disk).unwrap(), free);
}

#[test]
fn deltafs_files() {
    let mut disk = Ram::new(16);
    DeltaFs::format(&mut disk, ROLE_USER, "USER").unwrap();
    exercise(&mut disk, &|disk| Box::new(DeltaFs::mount(disk).unwrap()));
}

#[test]
fn fat32_files() {
    let mut disk = Ram::new(34);
    Fat32::format(&mut disk, "boot").unwrap();
    exercise(&mut disk, &|disk| Box::new(Fat32::mount(disk).unwrap()));
}

/// Large files are copied in parts: created at their full size, then filled.
fn written_in_parts(fs: &mut dyn FileSystem, disk: &mut dyn Disk) {
    const PART: usize = 64 * 1024;
    let data = pattern(5 * PART + 1234, 7);
    fs.create(disk, "big.wav", data.len() as u64).unwrap();
    assert_eq!(fs.stat(disk, "big.wav").unwrap().size, data.len() as u64);
    for (i, part) in data.chunks(PART).enumerate() {
        fs.write_at(disk, "big.wav", (i * PART) as u64, part)
            .unwrap();
    }
    assert_eq!(content(fs, disk, "big.wav").unwrap(), data);
    // Not beyond the end, and only from the start of a part.
    assert!(fs.write_at(disk, "big.wav", 6 * PART as u64, b"x").is_err());
    assert!(fs.write_at(disk, "big.wav", 3, b"x").is_err());
    // An empty file.
    fs.create(disk, "empty", 0).unwrap();
    assert!(content(fs, disk, "empty").unwrap().is_empty());
}

#[test]
fn deltafs_writes_in_parts() {
    let mut disk = Ram::new(16);
    DeltaFs::format(&mut disk, ROLE_USER, "USER").unwrap();
    let mut fs = DeltaFs::mount(&mut disk).unwrap();
    written_in_parts(&mut fs, &mut disk);
}

#[test]
fn fat32_writes_in_parts() {
    let mut disk = Ram::new(34);
    Fat32::format(&mut disk, "boot").unwrap();
    let mut fs = Fat32::mount(&mut disk).unwrap();
    written_in_parts(&mut fs, &mut disk);
}

#[test]
fn checksums_are_those_of_zip() {
    assert_eq!(!crc32(!0, b"123456789"), 0xCBF4_3926);
    let data = pattern(1000, 3);
    let whole = crc32(!0, &data);
    for i in 0..40 {
        assert_eq!(crc32(crc32(!0, &data[..i]), &data[i..]), whole);
    }
    let slow = data.iter().fold(!0u32, |crc, byte| {
        (0..8).fold(crc ^ u32::from(*byte), |crc, _| {
            crc >> 1 ^ (crc & 1) * 0xEDB8_8320
        })
    });
    assert_eq!(slow, whole);
}

/// Small files one behind the other go to the disk together.
#[test]
fn deltafs_joins_small_writes() {
    struct Counting(Ram, usize);
    impl Disk for Counting {
        fn sectors(&self) -> u64 {
            self.0.sectors()
        }
        fn read(&mut self, lba: u64, data: &mut [u8]) -> Result<()> {
            self.0.read(lba, data)
        }
        fn write(&mut self, lba: u64, data: &[u8]) -> Result<()> {
            self.1 += 1;
            self.0.write(lba, data)
        }
        fn flush(&mut self) -> Result<()> {
            self.0.flush()
        }
    }
    let mut disk = Counting(Ram::new(32), 0);
    DeltaFs::format(&mut disk, ROLE_USER, "USER").unwrap();
    let mut fs = grouped(&mut disk);
    disk.1 = 0;
    for i in 0..1000 {
        fs.write(&mut disk, &format!("{i}"), &pattern(3000, i))
            .unwrap();
        let near = i.saturating_sub(5);
        let last = content(&mut fs, &mut disk, &format!("{near}")).unwrap();
        assert!(last == pattern(3000, near));
    }
    fs.sync(&mut disk).unwrap();
    assert!(!fs.is_waiting());
    assert!(disk.1 < 300, "{} writes", disk.1);
    let mut fs = DeltaFs::mount(&mut disk).unwrap();
    for i in 0..1000 {
        let data = content(&mut fs, &mut disk, &format!("{i}")).unwrap();
        assert!(data == pattern(3000, i), "{i}");
    }
}

/// A folder with a whole music collection.
#[test]
fn deltafs_folder_holds_thousands_of_files() {
    let mut disk = Ram::new(64);
    DeltaFs::format(&mut disk, ROLE_USER, "USER").unwrap();
    let mut fs = DeltaFs::mount(&mut disk).unwrap();
    fs.make_dir(&mut disk, "music").unwrap();
    for i in 0..3000 {
        fs.write(&mut disk, &format!("music/song {i}.mp3"), b"x")
            .unwrap();
    }
    assert_eq!(names(&mut fs, &mut disk, "music").len(), 3000);
}

/// More names than six parts can have when none is replaced: the pages of a manual in Linux systems.
#[test]
fn deltafs_folder_grows_without_a_limit() {
    const NAMES: usize = 25_000;
    // An inode for 16 KiB.
    let mut disk = Ram::new(512);
    DeltaFs::format(&mut disk, ROLE_USER, "USER").unwrap();
    let mut fs = Grouped::new(
        DeltaFs::mount(&mut disk).unwrap(),
        Box::leak(Box::new(Waiting::EMPTY)),
    );
    let free = fs.free_bytes(&mut disk).unwrap();
    let mut all: Vec<_> = (0..NAMES).map(|i| format!("page {i}")).collect();
    for part in all.chunks(500) {
        let mut steps = Steps::default();
        steps.add(BATCH_MAKE_DIR, "man", &[]);
        for name in part {
            steps.add(BATCH_WRITE, &format!("man/{name}"), name.as_bytes());
        }
        steps.run(&mut fs, &mut disk).unwrap();
    }
    // Files that are renamed in a full folder, which grows with them.
    for i in 0..3000 {
        let new = format!("new {i}");
        fs.rename(&mut disk, &format!("man/{}", all[i]), &format!("man/{new}"))
            .unwrap();
        all[i] = new;
        fs.write(&mut disk, &format!("man/more {i}"), b"").unwrap();
        all.push(format!("more {i}"));
    }
    fs.sync(&mut disk).unwrap();
    let mut fs = DeltaFs::mount(&mut disk).unwrap();
    let mut found = names(&mut fs, &mut disk, "man");
    found.sort();
    let mut wanted = all.clone();
    wanted.sort();
    assert!(found == wanted, "{} of {}", found.len(), wanted.len());
    for i in (3000..NAMES).step_by(97) {
        let page = content(&mut fs, &mut disk, &format!("man/{}", all[i])).unwrap();
        assert_eq!(page, all[i].as_bytes());
    }
    // Every block of an old part became free again.
    let mut fs = Grouped::new(fs, Box::leak(Box::new(Waiting::EMPTY)));
    for part in all.chunks(500) {
        let mut steps = Steps::default();
        for name in part {
            steps.add(BATCH_REMOVE, &format!("man/{name}"), &[]);
        }
        steps.run(&mut fs, &mut disk).unwrap();
    }
    fs.remove(&mut disk, "man").unwrap();
    fs.sync(&mut disk).unwrap();
    assert_eq!(fs.free_bytes(&mut disk).unwrap(), free);
}

/// A power failure while the last part of a folder is replaced by a larger one loses no name.
#[test]
fn deltafs_folder_grows_safely() {
    const FULL: usize = 7776;
    let mut disk = Ram::new(160);
    DeltaFs::format(&mut disk, ROLE_USER, "USER").unwrap();
    let mut fs = DeltaFs::mount(&mut disk).unwrap();
    for part in (0..FULL).collect::<Vec<_>>().chunks(500) {
        let mut steps = Steps::default();
        steps.add(BATCH_MAKE_DIR, "d", &[]);
        for i in part {
            steps.add(BATCH_WRITE, &format!("d/{i}"), &[]);
        }
        steps.run(&mut fs, &mut disk).unwrap();
    }
    // The 5184 sectors of the new part, and then each write of the change itself.
    let powers = (0..5100).step_by(600).chain(5100..);
    let mut grown = false;
    for power in powers {
        let mut disk = disk.clone();
        disk.power = Some(power);
        let mut broken = fs;
        let done = broken.rename(&mut disk, "d/7775", "d/last").is_ok();
        disk.power = None;
        let mut fs = DeltaFs::mount(&mut disk).unwrap();
        let all = names(&mut fs, &mut disk, "d");
        assert_eq!(all.len(), FULL);
        let has = |name: &str| all.iter().any(|n| n == name);
        assert!(has("0") && has("7774") && has("7775") != has("last"));
        grown |= has("last");
        if done {
            assert!(grown);
            break;
        }
    }
}

#[test]
fn fat32_ignores_case_and_gives_unique_short_names() {
    let mut disk = Ram::new(34);
    Fat32::format(&mut disk, "boot").unwrap();
    let mut fs = Fat32::mount(&mut disk).unwrap();
    for i in 0..12 {
        fs.write(&mut disk, &format!("Long name {i}.txt"), &[i])
            .unwrap();
    }
    assert_eq!(content(&mut fs, &mut disk, "LONG NAME 3.TXT").unwrap(), [3]);
    assert_eq!(fs.write(&mut disk, "a:b", b""), Err(Error::BadName));
}

#[test]
fn deltafs_survives_power_failure_at_any_time() {
    let mut disk = Ram::new(2);
    DeltaFs::format(&mut disk, ROLE_USER, "USER").unwrap();
    let mut fs = DeltaFs::mount(&mut disk).unwrap();
    let (old, new) = (pattern(9000, 1), pattern(5000, 2));
    fs.write(&mut disk, "a", &old).unwrap();
    fs.make_dir(&mut disk, "d").unwrap();

    let mut seen_new = false;
    for power in 0.. {
        let mut disk = disk.clone();
        disk.power = Some(power);
        let mut broken = fs;
        let done = broken.write(&mut disk, "a", &new).is_ok()
            && broken.write(&mut disk, "d/b", &new).is_ok()
            && broken.remove(&mut disk, "a").is_ok();
        disk.power = None;

        let mut fs = DeltaFs::mount(&mut disk).unwrap();
        let a = content(&mut fs, &mut disk, "a");
        let b = content(&mut fs, &mut disk, "d/b");
        match (&a, &b) {
            (Ok(a), Err(Error::NotFound)) => assert!(*a == old || *a == new),
            (Ok(a), Ok(b)) => assert!(*a == new && *b == new),
            (Err(Error::NotFound), Ok(b)) => assert!(*b == new),
            other => panic!("{power}: {other:?}"),
        }
        seen_new |= a == Ok(new.clone());
        // The free space is still right: the disk can be filled and emptied.
        let free = fs.free_bytes(&mut disk).unwrap();
        let all = vec![5; free as usize / 2];
        fs.write(&mut disk, "c", &all).unwrap();
        fs.remove(&mut disk, "c").unwrap();
        assert_eq!(fs.free_bytes(&mut disk).unwrap(), free);
        if done {
            assert!(a.is_err() && seen_new);
            break;
        }
    }
}

/// A request with many steps, whose paths begin with `/disk/`.
#[derive(Default)]
struct Steps(Vec<u8>);

impl Steps {
    fn add(&mut self, kind: u32, path: &str, data: &[u8]) -> &mut Self {
        let path = format!("/disk/{path}");
        for number in [kind, path.len() as u32, data.len() as u32] {
            self.0.extend(number.to_le_bytes());
        }
        self.0.extend(path.as_bytes());
        self.0.extend(data);
        self
    }

    fn run(&self, fs: &mut dyn FileSystem, disk: &mut dyn Disk) -> Result<()> {
        fs.batch(
            disk,
            &Batch {
                data: &self.0,
                mount: "disk",
                session: None,
                names: Default::default(),
                allowed: &|path, removes| !path.ends_with(if removes { "kept" } else { "secret" }),
            },
        )
    }
}

/// Folders with files of many sizes, then half of them again and a few taken away.
fn many_steps() -> (Steps, Vec<(String, Vec<u8>)>) {
    let (mut steps, mut files) = (Steps::default(), Vec::new());
    for i in 0..300 {
        let folder = format!("a{}/b{}", i / 40, i / 7);
        steps.add(BATCH_MAKE_DIR, &format!("a{}", i / 40), &[]);
        steps.add(BATCH_MAKE_DIR, &folder, &[]);
        let path = format!("{folder}/file {i}");
        let data = pattern(i * 37 % 9000, i);
        steps.add(BATCH_WRITE, &path, &data);
        files.push((path, data));
    }
    for (i, (path, data)) in files.iter_mut().enumerate().step_by(2) {
        *data = pattern(i * 53 % 6000, i + 1);
        steps.add(BATCH_WRITE, path, data);
    }
    for _ in 0..20 {
        let (path, _) = files.remove(120);
        steps.add(BATCH_REMOVE, &path, &[]);
    }
    // Not there, and not empty.
    steps.add(BATCH_REMOVE, "nothing", &[]);
    steps.add(BATCH_REMOVE, "a0", &[]);
    (steps, files)
}

fn does_many_steps(disk: &mut Ram, mount: &dyn Fn(&mut dyn Disk) -> Box<dyn FileSystem>) {
    let mut fs = mount(disk);
    let free = fs.free_bytes(disk).unwrap();
    let (steps, files) = many_steps();
    for _ in 0..2 {
        steps.run(&mut *fs, disk).unwrap();
        fs = mount(disk);
        for (path, data) in &files {
            assert!(content(&mut *fs, disk, path).unwrap() == *data, "{path}");
        }
        assert_eq!(names(&mut *fs, disk, "").len(), 8);
    }
    let mut steps = Steps::default();
    for (path, _) in &files {
        steps.add(BATCH_REMOVE, path, &[]);
    }
    for i in 0..300 {
        steps.add(BATCH_REMOVE, &format!("a{}/b{}", i / 40, i / 7), &[]);
    }
    for i in 0..8 {
        steps.add(BATCH_REMOVE, &format!("a{i}"), &[]);
    }
    steps.run(&mut *fs, disk).unwrap();
    assert_eq!(names(&mut *fs, disk, ""), [""; 0]);
    // The first folder of FAT32 keeps the size that it has reached.
    assert!(free - fs.free_bytes(disk).unwrap() < 4096);
    // What the caller may not do, and what makes no sense.
    let mut steps = Steps::default();
    steps.add(BATCH_WRITE, "secret", &[]);
    assert_eq!(steps.run(&mut *fs, disk), Err(Error::Denied));
    let mut steps = Steps::default();
    steps.add(BATCH_REMOVE, "kept", &[]);
    assert_eq!(steps.run(&mut *fs, disk), Err(Error::Denied));
    let cut = Steps(Steps::default().add(BATCH_WRITE, "a", b"text").0[..20].to_vec());
    assert_eq!(cut.run(&mut *fs, disk), Err(Error::BadName));
}

#[test]
fn deltafs_does_many_steps() {
    let mut disk = Ram::new(16);
    DeltaFs::format(&mut disk, ROLE_USER, "USER").unwrap();
    does_many_steps(&mut disk, &|disk| Box::new(DeltaFs::mount(disk).unwrap()));
}

#[test]
fn fat32_does_many_steps() {
    let mut disk = Ram::new(34);
    Fat32::format(&mut disk, "boot").unwrap();
    does_many_steps(&mut disk, &|disk| Box::new(Fat32::mount(disk).unwrap()));
}

/// A disk that keeps what was written since the last flush in memory, and at a power failure has
/// written only some of it, in any order.
struct Forgetful {
    disk: Ram,
    /// With everything that was written.
    now: Ram,
    pending: Vec<(u64, [u8; SECTOR])>,
    /// Number of requests until the power fails.
    left: usize,
}

impl Forgetful {
    fn step(&mut self) -> Result<()> {
        self.left = self.left.checked_sub(1).ok_or(Error::Io)?;
        Ok(())
    }

    fn fail(mut self, mut random: usize) -> Ram {
        for (lba, sector) in self.pending {
            random = random.wrapping_mul(1_103_515_245).wrapping_add(12345) % (1 << 31);
            // Whole blocks: the file system relies on a block being written completely.
            if (random >> 16).wrapping_add(lba as usize / 8) % 2 == 0 {
                self.disk.write(lba, &sector).unwrap();
            }
        }
        self.disk
    }
}

impl Disk for Forgetful {
    fn sectors(&self) -> u64 {
        self.disk.sectors
    }

    fn read(&mut self, lba: u64, data: &mut [u8]) -> Result<()> {
        self.now.read(lba, data)
    }

    fn write(&mut self, lba: u64, data: &[u8]) -> Result<()> {
        self.step()?;
        self.now.write(lba, data)?;
        for (i, sector) in data.as_chunks::<SECTOR>().0.iter().enumerate() {
            self.pending.push((lba + i as u64, *sector));
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<()> {
        self.step()?;
        for (lba, sector) in self.pending.drain(..) {
            self.disk.write(lba, &sector)?;
        }
        Ok(())
    }
}

/// Every file is as before or as after each change, whatever the disk had really written.
#[test]
fn deltafs_batch_survives_power_failure() {
    let mut disk = Ram::new(4);
    DeltaFs::format(&mut disk, ROLE_USER, "USER").unwrap();
    let mut fs = DeltaFs::mount(&mut disk).unwrap();
    let mut before = Steps::default();
    let old = |i: usize| pattern(i * 97 % 9000 + 1, i);
    let new = |i: usize| pattern(i * 61 % 9000 + 1, i + 9);
    for i in 0..16 {
        before.add(BATCH_WRITE, &format!("{i}"), &old(i));
    }
    before.run(&mut fs, &mut disk).unwrap();
    let mut steps = Steps::default();
    for i in 0..16 {
        steps.add(BATCH_MAKE_DIR, &format!("d{}", i / 4), &[]);
        steps.add(BATCH_WRITE, &format!("d{}/{i}", i / 4), &new(i));
        steps.add(BATCH_WRITE, &format!("{i}"), &new(i));
        steps.add(BATCH_REMOVE, &format!("{}", (i + 15) % 16), &[]);
    }
    for left in 0.. {
        let mut done = false;
        for random in 0..4 {
            let mut fs = fs;
            let mut broken = Forgetful {
                disk: disk.clone(),
                now: disk.clone(),
                pending: Vec::new(),
                left,
            };
            done = steps.run(&mut fs, &mut broken).is_ok();
            let mut disk = broken.fail(random * 7919 + left);
            let mut fs = DeltaFs::mount(&mut disk).unwrap();
            for i in 0..16 {
                match content(&mut fs, &mut disk, &format!("{i}")) {
                    Ok(data) => assert!(data == old(i) || data == new(i), "{left}: {i}"),
                    Err(error) => assert_eq!(error, Error::NotFound),
                }
                if let Ok(data) = content(&mut fs, &mut disk, &format!("d{}/{i}", i / 4)) {
                    assert!(data == new(i), "{left}: d/{i}");
                }
            }
            // The free space is right.
            let free = fs.free_bytes(&mut disk).unwrap();
            for name in names(&mut fs, &mut disk, "") {
                if name.starts_with('d') {
                    for inner in names(&mut fs, &mut disk, &name) {
                        fs.remove(&mut disk, &format!("{name}/{inner}")).unwrap();
                    }
                }
                fs.remove(&mut disk, &name).unwrap();
            }
            assert!(fs.free_bytes(&mut disk).unwrap() >= free);
            let mut empty = Ram::new(4);
            DeltaFs::format(&mut empty, ROLE_USER, "USER").unwrap();
            let mut fresh = DeltaFs::mount(&mut empty).unwrap();
            // The first folder keeps the size that it has reached.
            assert_eq!(
                fs.free_bytes(&mut disk).unwrap().div_ceil(16384),
                fresh.free_bytes(&mut empty).unwrap().div_ceil(16384)
            );
        }
        if done {
            break;
        }
    }
}

/// All files with their contents and all folders below `path`.
type Tree = BTreeMap<String, Option<Rc<Vec<u8>>>>;

fn tree(fs: &mut dyn FileSystem, disk: &mut dyn Disk, path: &str, tree: &mut Tree) {
    let mut entries = Vec::new();
    fs.list(disk, path, &mut |name, entry| {
        entries.push((format!("{path}/{name}"), entry.is_dir));
    })
    .unwrap();
    for (path, is_dir) in entries {
        if is_dir {
            self::tree(fs, disk, &path, tree);
            tree.insert(path, None);
        } else {
            let data = content(fs, disk, &path).unwrap();
            tree.insert(path, Some(Rc::new(data)));
        }
    }
}

struct Random(usize);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 = self.0.wrapping_mul(1_103_515_245).wrapping_add(12345) % (1 << 31);
        (self.0 >> 8) % limit
    }
}

/// Does something to `fs` and the same to `model`. Whether it works must be the same too, but the
/// disk may be full.
fn random_step(
    fs: &mut dyn FileSystem,
    disk: &mut dyn Disk,
    model: &mut Tree,
    random: &mut Random,
) -> Result<()> {
    let mut path = || match random.below(12) {
        0 => format!("/d{}", random.below(3)),
        1 => format!("/d{}/sub", random.below(3)),
        n => format!(
            "/d{}/{}{}",
            n % 3,
            "long name ".repeat(n / 3),
            random.below(70)
        ),
    };
    let (path, other) = (path(), path());
    let parent = path.rsplit_once('/').unwrap().0;
    let is_dir = |model: &Tree, path: &str| path.is_empty() || model.get(path) == Some(&None);
    let (result, expected) = match random.below(10) {
        0..5 => {
            let large = if random.below(40) == 0 { 600_000 } else { 9000 };
            let data = pattern(random.below(large), random.below(256));
            let result = fs.write(disk, &path, &data);
            let expected = is_dir(model, parent) && !is_dir(model, &path);
            if expected && result.is_ok() {
                model.insert(path, Some(Rc::new(data)));
            }
            (result, expected)
        }
        5 => {
            let result = fs.make_dir(disk, &path);
            let expected = is_dir(model, parent) && !matches!(model.get(&path), Some(Some(_)));
            if expected && result.is_ok() {
                model.insert(path, None);
            }
            (result, expected)
        }
        6..8 => {
            let result = fs.remove(disk, &path);
            let inside = format!("{path}/");
            let empty = !model.keys().any(|name| name.starts_with(&inside));
            let expected = empty && model.contains_key(&path);
            if expected && result.is_ok() {
                model.remove(&path);
            }
            (result, expected)
        }
        _ => {
            let result = fs.rename(disk, &path, &other);
            let into = is_dir(model, other.rsplit_once('/').unwrap().0);
            let inside = other == path || other.starts_with(&format!("{path}/"));
            let expected =
                model.contains_key(&path) && into && !model.contains_key(&other) && !inside;
            if expected && result.is_ok() {
                let moved: Vec<_> = (model.keys())
                    .filter(|name| **name == path || name.starts_with(&format!("{path}/")))
                    .cloned()
                    .collect();
                for name in moved {
                    let content = model.remove(&name).unwrap();
                    model.insert(format!("{other}{}", &name[path.len()..]), content);
                }
            }
            (result, expected)
        }
    };
    match result {
        Err(error @ (Error::Io | Error::NoSpace)) => Err(error),
        result => {
            assert_eq!(result.is_ok(), expected, "{result:?}");
            Ok(())
        }
    }
}

fn grouped(disk: &mut dyn Disk) -> Grouped {
    let memory = Box::leak(Box::new(Waiting::EMPTY));
    Grouped::new(DeltaFs::mount(disk).unwrap(), memory)
}

/// Whether the file system is as one of `states`, with as much free space as it should have: `free`
/// when it is empty.
fn is_one_of(disk: &mut Ram, states: &[Tree], free: u64) -> bool {
    let (mut fs, mut now) = (grouped(disk), Tree::new());
    tree(&mut fs, disk, "", &mut now);
    // The names have no other order than that a folder comes before what is in it.
    for (name, _) in now.iter().rev() {
        fs.remove(disk, name).unwrap();
    }
    assert_eq!(fs.free_bytes(disk).unwrap(), free);
    states.contains(&now)
}

#[test]
fn deltafs_does_what_it_should() {
    for (seed, mib) in [(1, 64), (2, 2), (3, 1)] {
        let mut disk = Ram::new(mib);
        DeltaFs::format(&mut disk, ROLE_USER, "USER").unwrap();
        let (mut fs, mut model) = (DeltaFs::mount(&mut disk).unwrap(), Tree::new());
        let free = fs.free_bytes(&mut disk).unwrap();
        let mut random = Random(seed);
        for _ in 0..1500 {
            let _ = random_step(&mut fs, &mut disk, &mut model, &mut random);
        }
        assert!(is_one_of(&mut disk, &[model], free));
    }
}

#[test]
fn deltafs_in_groups_does_what_it_should() {
    for (seed, mib) in [(1, 64), (2, 2), (3, 1)] {
        let mut disk = Ram::new(mib);
        DeltaFs::format(&mut disk, ROLE_USER, "USER").unwrap();
        let (mut fs, mut model) = (grouped(&mut disk), Tree::new());
        let empty = fs.free_bytes(&mut disk).unwrap();
        let (mut random, mut full) = (Random(seed), 0);
        for round in 0..4000 {
            let result = random_step(&mut fs, &mut disk, &mut model, &mut random);
            full += usize::from(result.is_err());
            if round % 500 == 499 {
                let mut now = Tree::new();
                tree(&mut fs, &mut disk, "", &mut now);
                assert!(now == model, "{seed}: {round}");
                let free = fs.free_bytes(&mut disk).unwrap();
                fs.sync(&mut disk).unwrap();
                assert!(!fs.is_waiting());
                assert_eq!(fs.free_bytes(&mut disk).unwrap(), free);
                assert!(is_one_of(
                    &mut disk.clone(),
                    std::slice::from_ref(&model),
                    empty
                ));
            }
        }
        // The small disks must have been full.
        assert_eq!(full > 0, mib < 64, "{seed}: {full}");
    }
}

#[test]
fn deltafs_in_groups_writes_in_parts() {
    let mut disk = Ram::new(16);
    DeltaFs::format(&mut disk, ROLE_USER, "USER").unwrap();
    let mut fs = grouped(&mut disk);
    written_in_parts(&mut fs, &mut disk);
    fs.sync(&mut disk).unwrap();
}

#[test]
fn deltafs_in_groups_survives_power_failure() {
    survives_power_failure(5);
}

#[test]
fn deltafs_in_groups_survives_other_power_failures() {
    survives_power_failure(6);
}

#[test]
fn deltafs_in_groups_survives_more_power_failures() {
    survives_power_failure(7);
}

/// After a power failure the disk is as after one of the steps since the last `sync`.
fn survives_power_failure(seed: usize) {
    let mut disk = Ram::new(16);
    DeltaFs::format(&mut disk, ROLE_USER, "USER").unwrap();
    let mut fs = DeltaFs::mount(&mut disk).unwrap();
    let free = fs.free_bytes(&mut disk).unwrap();
    let (mut random, mut model) = (Random(seed), Tree::new());
    let mut lost = 0;
    for round in 0..120 {
        let mut broken = Forgetful {
            now: disk.clone(),
            disk,
            pending: Vec::new(),
            left: random.below(120),
        };
        let mut fs = grouped(&mut broken);
        let mut states = vec![model.clone()];
        loop {
            if random.below(60) == 0 {
                match fs.sync(&mut broken) {
                    Ok(()) => drop(states.drain(..states.len() - 1)),
                    // What waited may be lost.
                    Err(_) => break,
                }
            }
            let mut next = states.last().unwrap().clone();
            match random_step(&mut fs, &mut broken, &mut next, &mut random) {
                Ok(()) => states.push(next),
                Err(Error::NoSpace) => {}
                Err(_) => {
                    // The step may have been the last of a group that was written.
                    states.push(next);
                    break;
                }
            }
            if broken.left == 0 {
                break;
            }
        }
        disk = broken.fail(round * 7919);
        assert!(is_one_of(&mut disk.clone(), &states, free), "{round}");
        // Goes on with what is there.
        model.clear();
        let mut fs = DeltaFs::mount(&mut disk).unwrap();
        tree(&mut fs, &mut disk, "", &mut model);
        lost += usize::from(states.last() != Some(&model));
    }
    // Otherwise this test has shown nothing.
    assert!(lost > 30, "{lost}");
}

/// Many small files need few entries of the journal.
#[test]
fn deltafs_in_groups_rarely_waits_for_the_disk() {
    struct Counted(Ram, usize);
    impl Disk for Counted {
        fn sectors(&self) -> u64 {
            self.0.sectors
        }
        fn read(&mut self, lba: u64, data: &mut [u8]) -> Result<()> {
            self.0.read(lba, data)
        }
        fn write(&mut self, lba: u64, data: &[u8]) -> Result<()> {
            self.0.write(lba, data)
        }
        fn flush(&mut self) -> Result<()> {
            self.1 += 1;
            Ok(())
        }
    }
    let mut disk = Counted(Ram::new(64), 0);
    DeltaFs::format(&mut disk, ROLE_USER, "USER").unwrap();
    let mut fs = grouped(&mut disk);
    disk.1 = 0;
    for i in 0..1000 {
        // As dpkg does it.
        fs.write(&mut disk, &format!("{i}.new"), b"").unwrap();
        fs.write(&mut disk, &format!("{i}.new"), b"text").unwrap();
        fs.rename(&mut disk, &format!("{i}.new"), &format!("{i}"))
            .unwrap();
    }
    fs.sync(&mut disk).unwrap();
    assert!(disk.1 < 60, "{}", disk.1);
    assert_eq!(names(&mut fs, &mut disk, "").len(), 1000);
}

#[test]
fn deltafs_groups_beyond_the_main_bitmap() {
    // As Deck grows a volume: the bitmap covers 32768 blocks, then each group has its own.
    let mut disk = Ram::new(128);
    DeltaFs::format(&mut disk, ROLE_USER, "USER").unwrap();
    disk.sectors *= 3;
    let mut superblock = [0; deltafs::BLOCK];
    disk.read(0, &mut superblock).unwrap();
    put(&mut superblock, 8, 2u32.to_le_bytes());
    put(&mut superblock, 16, (3 * 32768u64).to_le_bytes());
    let checksum = !crc32(!0, &superblock[..144]);
    put(&mut superblock, 144, checksum.to_le_bytes());
    disk.write(0, &superblock).unwrap();
    let mut bitmap = [0; deltafs::BLOCK];
    bitmap[0] = 1;
    for group in [1, 2] {
        disk.write(group * 32768 * 8, &bitmap).unwrap();
    }
    // Fill the main bitmap.
    disk.write(17 * 8, &[0xFF; deltafs::BLOCK]).unwrap();

    let mut fs = DeltaFs::mount(&mut disk).unwrap();
    fs.write(&mut disk, "far", b"away").unwrap();
    assert_eq!(content(&mut fs, &mut disk, "far").unwrap(), b"away");
    let mut sector = [0; SECTOR];
    disk.read((32768 + 1) * 8, &mut sector).unwrap();
    assert_eq!(&sector[..4], b"away");
    disk.read(32768 * 8, &mut sector).unwrap();
    assert_eq!(sector[0], 0b11);
}

/// Disk with FAT32, DeltaFS and an unknown partition.
fn partitioned() -> Ram {
    let mut disk = Ram::new(64);
    let mut table = [0; SECTOR];
    put(&mut table, 510, [0x55, 0xAA]);
    let layout = [
        (0x0C, 2048, 70000),
        (0xDF, 73728, 20480),
        (0xDF, 94208, 20480),
        (7, 114688, 99),
    ];
    for (i, (kind, start, sectors)) in layout.into_iter().enumerate() {
        table[446 + i * 16 + 4] = kind;
        put(&mut table, 446 + i * 16 + 8, u32::to_le_bytes(start));
        put(&mut table, 446 + i * 16 + 12, u32::to_le_bytes(sectors));
        let mut part = Partition {
            disk: &mut disk,
            start: start.into(),
            sectors: sectors.into(),
        };
        match i {
            0 => Fat32::format(&mut part, "boot").unwrap(),
            1 => DeltaFs::format(&mut part, ROLE_SYSTEM, "SYSTEM").unwrap(),
            2 => DeltaFs::format(&mut part, ROLE_USER, "USER").unwrap(),
            _ => {}
        }
    }
    disk.write(0, &table).unwrap();
    disk
}

#[test]
fn one_tree_for_all_partitions() {
    let disks = [Some(partitioned()), None, Some(partitioned()), None];
    let mut vfs = Vfs::mount(disks);
    let mut out = [0; 400];
    let len = vfs.list("/", &mut out).unwrap();
    let expected = [
        "boot", "system", "user", "disk1", "disk2", "disk3", "dev", "proc",
    ];
    let expected: String = expected.iter().map(|n| format!("[DIR]  {n}/\n")).collect();
    assert_eq!(str::from_utf8(&out[..len]), Ok(&*expected));

    vfs.make_dir("/user/notes").unwrap();
    vfs.write("/user/notes/a.md", b"hello").unwrap();
    let len = vfs.list("/user/notes/", &mut out).unwrap();
    assert_eq!(&out[..len], b"[FILE] a.md (5 B)\n");
    assert_eq!(vfs.read("/user/notes/a.md", 1, &mut out), Ok(4));
    assert_eq!(&out[..4], b"ello");
    assert_eq!(vfs.stat("/user"), Ok(Entry::DIR));
    assert_eq!(vfs.stat("/other"), Err(Error::NotFound));
    assert_eq!(vfs.write("/x", b""), Err(Error::NotFound));
    assert_eq!(vfs.remove("/proc/mounts"), Err(Error::ReadOnly));
    assert_eq!(vfs.remove("/user"), Err(Error::IsDir));

    let size = vfs.stat("/proc/mounts").unwrap().size as usize;
    assert_eq!(vfs.read("/proc/mounts", 0, &mut out), Ok(size));
    assert!(out.starts_with(b"/dev/disk0 /boot FAT32 rw\n"));

    let size = vfs.read("/proc/disks", 0, &mut out).unwrap();
    let text = str::from_utf8(&out[..size]).unwrap();
    let folders = text.lines().map(|line| line.split(' ').next().unwrap());
    assert!(folders.eq(["/user", "/disk1"]));
    // The disk of the system has the name of its maker, others the name of their partition.
    let ends: Vec<_> = text
        .lines()
        .map(|line| line.rsplit(' ').next().unwrap())
        .collect();
    assert_eq!(ends, ["test", "BOOT"]);

    let mut mounts = Vec::new();
    vfs.statistics(|stat| mounts.push((stat.mount[1], stat.free_bytes > 9 << 20)));
    assert_eq!(mounts.len(), 6);
    assert_eq!(mounts[0], (b'b', true));
}

/// A hash of passwords for tests.
fn quick(salt: &accounts::Salt, password: &str) -> Option<accounts::Hash> {
    let all = [&salt[..], b"quick", password.as_bytes()].concat();
    Some(crate::sha256::digest(&all))
}

fn line(name: &str, admin: bool, password: &str, seed: u64) -> accounts::Line {
    accounts::line(name, admin, password, seed, &mut quick).unwrap()
}

/// `ola` with the password `tajne hasło`, as version 0.7.186 wrote it.
const OLD: &str = "ola:admin:2d711642b726b04401627ca9fbac32f5:\
    7e1b1479377aced9f3bd236bb2b222914aa4ef4a362f221d235e7eb8e5bf59b5";

#[test]
fn old_hashes_get_new_ones() {
    let mut vfs = Vfs::mount([Some(partitioned()), None, None, None]);
    let file = format!("ewa:user::\n{OLD}\n");
    vfs.write(accounts::FILE, file.as_bytes()).unwrap();
    vfs.make_dir("/user/ola").unwrap();
    let text = |vfs: &mut Vfs<_>, path| {
        let mut out = [0; 1000];
        let len = vfs.read(path, 0, &mut out).unwrap();
        String::from_utf8(out[..len].to_vec()).unwrap()
    };
    let wrong = vfs.log_in("ola", "tajne haslo", &mut |_, _| panic!("not needed"));
    assert_eq!(wrong, Err(Error::Denied));
    // Nothing changes until the new hash is known.
    let later = vfs.log_in("ola", "tajne hasło", &mut |_, _| None);
    assert_eq!((later, vfs.session_user()), (Err(Error::Later), 0));
    assert_eq!(text(&mut vfs, accounts::FILE), file);
    vfs.check_password("ola", "tajne hasło", &mut quick)
        .unwrap();
    assert_eq!(vfs.session_user(), 0);
    let new = text(&mut vfs, accounts::FILE);
    assert!(new.starts_with("ewa:user::\nola:admin:") && !new.contains(OLD));
    assert!(new.ends_with(":argon2id,m=7168,t=5,p=1\n"));
    vfs.log_in("ola", "tajne hasło", &mut quick).unwrap();
    assert_eq!(text(&mut vfs, accounts::FILE), new);
    let wrong = vfs.log_in("ola", "tajne haslo", &mut quick);
    assert_eq!(wrong, Err(Error::Denied));

    // Programs see the accounts, but neither hashes nor the file.
    assert_eq!(text(&mut vfs, accounts::LIST), "ewa:user::\nola:admin:*:\n");
    let mut out = [0; 1000];
    let len = vfs.list("/user", &mut out).unwrap();
    let list = String::from_utf8(out[..len].to_vec()).unwrap();
    assert!(list.contains("ola") && !list.contains("accounts"));
    // The list does not open an account, and a damaged line is not the same as none.
    let ola = accounts::find("ola:admin:*:", "ola").unwrap();
    assert!(ola.has_password());
    for password in ["", "*", "tajne hasło"] {
        assert_eq!(ola.check(password, &mut quick), Some(false));
    }
    vfs.write(accounts::FILE, b"ola:admin:12:34\n").unwrap();
    assert_eq!(text(&mut vfs, accounts::LIST), "?\n");
}

#[test]
fn several_accounts_stay_logged_in() {
    use crate::accounts::{Caller, Change, Refusal};

    let mut vfs = Vfs::mount([Some(partitioned()), None, None, None]);
    let ola = line("ola", true, "pies", 1);
    let jan = line("jan", false, "", 2);
    let file = [ola.as_bytes(), b"\n", jan.as_bytes(), b"\n"].concat();
    vfs.write("/user/accounts", &file).unwrap();
    for name in ["ola", "jan"] {
        vfs.make_dir(&format!("/user/{name}")).unwrap();
        vfs.write(&format!("/user/{name}/who"), name.as_bytes())
            .unwrap();
    }
    let mut out = [0; 100];
    let mut who = |vfs: &mut Vfs<_>, user| {
        vfs.select(user);
        let len = vfs.read("/user/who", 0, &mut out).ok()?;
        Some(String::from_utf8(out[..len].to_vec()).unwrap())
    };
    vfs.log_in("ola", "pies", &mut quick).unwrap();
    vfs.lock();
    assert_eq!(who(&mut vfs, 0), None);
    // The programs of a locked account go on in its folder.
    assert_eq!(who(&mut vfs, 1000).as_deref(), Some("ola"));
    vfs.select(0);
    assert_eq!(vfs.log_in("ola", "kot", &mut quick), Err(Error::Denied));
    vfs.log_in("jan", "", &mut quick).unwrap();
    assert_eq!(vfs.session_user(), 1001);
    assert_eq!(who(&mut vfs, 0).as_deref(), Some("jan"));
    assert_eq!(who(&mut vfs, 1000).as_deref(), Some("ola"));
    assert!(matches!(vfs.caller(1000), Caller::Account(s) if s.admin));
    assert!(matches!(vfs.caller(1001), Caller::Account(s) if !s.admin));
    vfs.select(1000);
    let remove = vfs.change_account("jan", Change::Remove, 1, &mut quick);
    assert_eq!(remove, Err(Error::Refused(Refusal::LoggedIn)));
    vfs.select(0);
    vfs.log_in("", "", &mut quick).unwrap();
    assert_eq!(vfs.caller(1001), Caller::Nobody);
    // Back to the programs from before.
    vfs.log_in("ola", "pies", &mut quick).unwrap();
    assert_eq!(vfs.session_user(), 1000);
    vfs.log_out_all();
    assert_eq!(vfs.caller(1000), Caller::Nobody);
    assert_eq!(vfs.session_user(), 0);
}

#[test]
fn user_is_the_folder_of_the_account_that_logged_in() {
    let mut vfs = Vfs::mount([Some(partitioned()), None, None, None]);
    let line = line("ola", false, "pies", 1);
    vfs.write("/user/accounts", &[line.as_bytes(), b"\n"].concat())
        .unwrap();
    vfs.make_dir("/user/apps").unwrap();
    vfs.make_dir("/user/config").unwrap();
    vfs.write("/user/config/os.cfg", b"lang=pl\n").unwrap();
    assert_eq!(vfs.log_in("ola", "pies", &mut quick), Err(Error::NotFound));
    vfs.make_dir("/user/ola").unwrap();
    assert_eq!(vfs.log_in("ola", "kot", &mut quick), Err(Error::Denied));
    assert_eq!(vfs.log_in("ala", "", &mut quick), Err(Error::NotFound));
    vfs.log_in("ola", "pies", &mut quick).unwrap();
    // Each login gives the programs of the account a new number.
    assert_eq!(vfs.session_user(), crate::FIRST_USER);
    assert_eq!(vfs.caller(0), crate::accounts::Caller::System);
    assert_eq!(vfs.caller(7), crate::accounts::Caller::Nobody);
    assert!(matches!(
        vfs.caller(1000),
        crate::accounts::Caller::Account(_)
    ));
    let mut out = [0; 400];
    let len = vfs.read("/proc/session", 0, &mut out).unwrap();
    assert_eq!(&out[..len], b"ola user 1000\n");

    // Its own settings, the programs of all.
    assert_eq!(vfs.stat("/user/config"), Err(Error::NotFound));
    vfs.make_dir("/user/config").unwrap();
    vfs.write("/user/config/os.cfg", b"lang=en\n").unwrap();
    vfs.write("/user/apps/x", b"1").unwrap();
    let len = vfs.list("/user", &mut out).unwrap();
    let names = str::from_utf8(&out[..len]).unwrap();
    assert_eq!(names, "[DIR]  ola/\n[DIR]  apps/\n");
    let len = vfs.list("/user/ola", &mut out).unwrap();
    assert_eq!(&out[..len], b"[DIR]  config/\n");
    assert_eq!(vfs.read("/user/ola/config/os.cfg", 0, &mut out), Ok(8));
    assert_eq!(&out[..8], b"lang=en\n");

    vfs.log_in("", "", &mut quick).unwrap();
    assert_eq!(vfs.caller(1000), crate::accounts::Caller::Nobody);
    assert_eq!(vfs.read("/proc/session", 0, &mut out), Ok(0));
    assert_eq!(vfs.read("/user/config/os.cfg", 0, &mut out), Ok(8));
    assert_eq!(&out[..8], b"lang=pl\n");
    assert_eq!(vfs.stat("/user/ola/apps"), Err(Error::NotFound));
    assert!(vfs.stat("/user/apps/x").is_ok());
}

#[test]
fn accounts_are_added_and_removed_with_their_folders() {
    use crate::accounts::{Change, Refusal};
    let mut vfs = Vfs::mount([Some(partitioned()), None, None, None]);
    vfs.make_dir("/user/config").unwrap();
    vfs.write("/user/config/os.cfg", b"lang=pl\n").unwrap();
    let add = |admin, password| Change::Add { admin, password };
    // Nobody is logged in: only the first administrator can be made.
    assert_eq!(
        vfs.change_account("ola", add(false, ""), 1, &mut quick),
        Err(Error::Refused(Refusal::NotAllowed))
    );
    vfs.change_account("ola", add(true, "pies"), 1, &mut quick)
        .unwrap();
    assert_eq!(
        vfs.change_account("jan", add(false, ""), 2, &mut quick),
        Err(Error::Refused(Refusal::NotAllowed))
    );
    let mut out = [0; 400];
    assert_eq!(vfs.read("/user/ola/config/os.cfg", 0, &mut out), Ok(8));
    assert!(vfs.stat("/user/ola/desktop").unwrap().is_dir);

    vfs.log_in("ola", "pies", &mut quick).unwrap();
    vfs.write("/user/config/os.cfg", b"lang=en\nvol=30\n")
        .unwrap();
    vfs.change_account("jan", add(false, ""), 2, &mut quick)
        .unwrap();
    assert_eq!(
        vfs.change_account("jan", add(false, ""), 3, &mut quick),
        Err(Error::Refused(Refusal::Exists))
    );
    assert_eq!(
        vfs.change_account("Bad", add(false, ""), 3, &mut quick),
        Err(Error::Refused(Refusal::BadName))
    );
    // The new account starts with the settings of the one who made it.
    let len = vfs.read("/user/jan/config/os.cfg", 0, &mut out).unwrap();
    assert_eq!(&out[..len], b"lang=en\nvol=30\n");
    vfs.write("/user/jan/desktop/note.txt", b"hi").unwrap();

    // Moving inside the own folder stays inside it.
    vfs.write("/user/a.txt", b"a").unwrap();
    vfs.rename("/user/a.txt", "/user/desktop/a.txt").unwrap();
    assert!(vfs.stat("/user/ola/desktop/a.txt").is_ok());

    assert_eq!(
        vfs.change_account("ola", Change::Remove, 4, &mut quick),
        Err(Error::Refused(Refusal::Yourself))
    );
    assert_eq!(
        vfs.change_account("ola", Change::Kind { admin: false }, 4, &mut quick),
        Err(Error::Refused(Refusal::Yourself))
    );
    vfs.change_account("jan", Change::Kind { admin: true }, 4, &mut quick)
        .unwrap();
    vfs.change_account("jan", Change::Remove, 5, &mut quick)
        .unwrap();
    assert_eq!(vfs.stat("/user/jan"), Err(Error::NotFound));
    assert!(vfs.stat("/user/trash/jan/desktop/note.txt").is_ok());
    assert!(vfs.stat("/user/ola/trash/jan/config/os.cfg").is_ok());

    // A second account of the same name goes to the Trash beside the first.
    vfs.change_account("jan", add(false, "x"), 6, &mut quick)
        .unwrap();
    vfs.change_account("jan", Change::Remove, 7, &mut quick)
        .unwrap();
    assert!(vfs.stat("/user/trash/jan-1").is_ok());

    // Passwords: the own one only with the old one.
    let password = |old, new| Change::Password { old, new };
    assert_eq!(
        vfs.change_account("ola", password("kot", "mysz"), 8, &mut quick),
        Err(Error::Refused(Refusal::WrongPassword))
    );
    vfs.change_account("ola", password("pies", "mysz"), 8, &mut quick)
        .unwrap();
    vfs.log_in("", "", &mut quick).unwrap();
    assert_eq!(vfs.log_in("ola", "pies", &mut quick), Err(Error::Denied));
    vfs.log_in("ola", "mysz", &mut quick).unwrap();
}

#[test]
fn cache_returns_what_was_written() {
    let mut memory = vec![0; CACHE_BYTES];
    let mut disk = Cached::new(Ram::new(1), &mut memory);
    let mut sector = [0; SECTOR];
    for round in 0..3 {
        for lba in (0..2048).step_by(37) {
            disk.read(lba, &mut sector).unwrap();
            assert_eq!(
                sector,
                [if round == 0 {
                    0
                } else {
                    (lba + round - 1) as u8
                }; SECTOR]
            );
            disk.write(lba, &[(lba + round) as u8; SECTOR]).unwrap();
            disk.read(lba, &mut sector).unwrap();
            assert_eq!(sector, [(lba + round) as u8; SECTOR]);
        }
    }
}

#[test]
fn cache_of_long_reads_returns_what_was_written() {
    let (mut memory, mut large) = (vec![0; CACHE_BYTES], vec![0; 5 * LARGE_BYTES]);
    let mut copy = pattern(1024 * 1024, 3);
    let mut disk = Ram::new(1);
    disk.write(0, &copy).unwrap();
    let mut disk = Cached::new(disk, &mut memory);
    disk.keep_large(&mut large);
    let mut value = 1usize;
    let mut random = |limit: usize| {
        value = value.wrapping_mul(1_103_515_245).wrapping_add(12345) % (1 << 31);
        (value >> 8) % limit
    };
    for round in 0..2000 {
        let count = 1 + random(400);
        let lba = random(2048 - count);
        let bytes = lba * SECTOR..(lba + count) * SECTOR;
        if round % 5 == 0 {
            let data = pattern(count * SECTOR, round);
            disk.write(lba as u64, &data).unwrap();
            copy[bytes].copy_from_slice(&data);
        } else {
            let mut data = vec![0; count * SECTOR];
            disk.read(lba as u64, &mut data).unwrap();
            assert!(data == copy[bytes], "{round}");
        }
    }
}

#[test]
fn damaged_data_gives_errors() {
    for seed in 0..200 {
        let mut disk = partitioned();
        {
            let mut vfs = Vfs::mount([Some(&mut disk), None, None, None]);
            for dir in ["boot", "system"] {
                vfs.write(&format!("/{dir}/some file.txt"), &pattern(9000, 0))
                    .unwrap();
            }
        }
        // Damage metadata, but keep the checksum of DeltaFS valid.
        let mut value = seed * 7919 + 1;
        let mut random = |limit: u64| {
            value = (value * 1_103_515_245 + 12345) % (1 << 31);
            value / 16 % limit
        };
        for _ in 0..30 {
            let lba = match random(3) {
                0 => 2048 + random(40),
                1 => 2048 + 32 + random(1100),
                _ => 73728 + 8 + random(300),
            };
            let mut sector = [0; SECTOR];
            disk.read(lba, &mut sector).unwrap();
            sector[random(SECTOR as u64) as usize] = random(256) as u8;
            disk.write(lba, &sector).unwrap();
        }
        let mut vfs = Vfs::mount([Some(disk), None, None, None]);
        let mut out = vec![0; 10000];
        for dir in ["boot", "system"] {
            let file = format!("/{dir}/some file.txt");
            let _ = vfs.list(&format!("/{dir}"), &mut out);
            let _ = vfs.read(&file, 0, &mut out);
            let _ = vfs.write(&file, &out);
            let _ = vfs.make_dir(&format!("/{dir}/d"));
            let _ = vfs.remove(&file);
        }
    }
}

impl Disk for &mut Ram {
    fn sectors(&self) -> u64 {
        self.sectors
    }
    fn read(&mut self, lba: u64, data: &mut [u8]) -> Result<()> {
        (**self).read(lba, data)
    }
    fn write(&mut self, lba: u64, data: &[u8]) -> Result<()> {
        (**self).write(lba, data)
    }
    fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}

#[test]
fn ext2_files() {
    // 1 KiB blocks: superblock 1, descriptors 2, inodes 5, root directory 10, file 20...
    let mut disk = Ram::new(2);
    let mut block = |number: u64, data: &[u8]| {
        let mut full = [0; 1024];
        full[..data.len()].copy_from_slice(data);
        disk.write(number * 2, &full).unwrap();
    };
    let mut superblock = [0; 1024];
    put(&mut superblock, 20, 1u32.to_le_bytes());
    put(&mut superblock, 40, 16u32.to_le_bytes());
    put(&mut superblock, 56, 0xEF53u16.to_le_bytes());
    block(1, &superblock);
    let mut descriptor = [0; 32];
    put(&mut descriptor, 8, 5u32.to_le_bytes());
    block(2, &descriptor);

    // 300 blocks: 12 direct, 256 over one level, 32 over two levels.
    let data = pattern(300 * 1024 - 5, 0);
    let mut inodes = [0; 1024];
    put(&mut inodes, 128, 0x41EDu16.to_le_bytes());
    put(&mut inodes, 128 + 4, 1024u32.to_le_bytes());
    put(&mut inodes, 128 + 40, 10u32.to_le_bytes());
    put(&mut inodes, 256, 0x81A4u16.to_le_bytes());
    put(&mut inodes, 256 + 4, (data.len() as u32).to_le_bytes());
    for i in 0..12 {
        put(&mut inodes, 256 + 40 + i * 4, (20 + i as u32).to_le_bytes());
    }
    put(&mut inodes, 256 + 88, 11u32.to_le_bytes());
    put(&mut inodes, 256 + 92, 12u32.to_le_bytes());
    block(5, &inodes);
    let numbers =
        |start: u32| -> Vec<u8> { (start..start + 256).flat_map(u32::to_le_bytes).collect() };
    block(11, &numbers(32));
    block(12, &13u32.to_le_bytes());
    block(13, &numbers(288));
    for (i, part) in data.chunks(1024).enumerate() {
        block(20 + i as u64, part);
    }
    let mut dir = [0; 1024];
    put(&mut dir, 0, 3u32.to_le_bytes());
    put(&mut dir, 4, 1024u16.to_le_bytes());
    dir[6] = 4;
    put(&mut dir, 8, *b"file");
    block(10, &dir);

    let mut fs = Ext2::mount(&mut disk).unwrap();
    assert_eq!(names(&mut fs, &mut disk, ""), ["file"]);
    assert!(content(&mut fs, &mut disk, "/file").unwrap() == data);
    assert_eq!(fs.write(&mut disk, "file", b""), Err(Error::ReadOnly));
}

#[test]
fn formats_a_partition() {
    let mut vfs = Vfs::mount([Some(partitioned()), None, None, None]);
    vfs.attach(0, partitioned());
    assert_eq!(
        vfs.format("/user", PARTITION_FAT32, "X"),
        Err(Error::ReadOnly)
    );
    vfs.write("/usb1/old", b"old").unwrap();
    // The FAT32 partition becomes DeltaFS, and stays so.
    vfs.format("/usb1", PARTITION_DELTAFS, "DATA").unwrap();
    let mut out = [0; 400];
    assert_eq!(vfs.read("/usb1/old", 0, &mut out), Err(Error::NotFound));
    vfs.write("/usb1/new", b"new").unwrap();
    let disk = vfs.detach(0).unwrap();
    let kinds = |mut disk: Ram| partitions(&mut disk).map(|p| p.map(|p| p.0));
    vfs.attach(0, disk);
    assert_eq!(vfs.read("/usb1/new", 0, &mut out), Ok(3));
    // 10 MiB is too little for FAT32.
    assert!(vfs.format("/usb2", PARTITION_FAT32, "X").is_err());
    vfs.format("/usb3", PARTITION_DELTAFS, "DATA").unwrap();
    let disk = vfs.detach(0).unwrap();
    assert_eq!(kinds(disk)[..3], [Some(0xDF); 3]);
    // A data partition on a fixed disk takes no name of the system.
    let mut disk = partitioned();
    let mut part = Partition {
        disk: &mut disk,
        start: 2048,
        sectors: 70000,
    };
    DeltaFs::format(&mut part, deltafs::ROLE_DATA, "DATA").unwrap();
    let mut table = [0; SECTOR];
    disk.read(0, &mut table).unwrap();
    table[446 + 4] = PARTITION_DELTAFS;
    disk.write(0, &table).unwrap();
    let mut vfs = Vfs::mount([Some(disk), None, None, None]);
    let len = vfs.list("/", &mut out).unwrap();
    let names: Vec<_> = str::from_utf8(&out[..len]).unwrap().lines().collect();
    assert_eq!(
        names[..3],
        ["[DIR]  disk1/", "[DIR]  system/", "[DIR]  user/"]
    );
}

#[test]
fn disks_come_and_go() {
    let mut vfs = Vfs::mount([Some(partitioned()), None, None, None]);
    vfs.attach(1, partitioned());
    let mut whole = partitioned();
    Fat32::format(&mut whole, "STICK").unwrap();
    vfs.attach(0, whole);
    let mut out = [0; 400];
    let len = vfs.list("/", &mut out).unwrap();
    let expected = [
        "boot", "system", "user", "usb1", "usb2", "usb3", "usb4", "dev", "proc",
    ];
    let expected: String = expected.iter().map(|n| format!("[DIR]  {n}/\n")).collect();
    assert_eq!(str::from_utf8(&out[..len]), Ok(&*expected));
    vfs.write("/usb4/a", b"stick").unwrap();
    // The largest partition stands for the disk.
    let len = vfs.read("/proc/disks", 0, &mut out).unwrap();
    let text = str::from_utf8(&out[..len]).unwrap();
    let folders: Vec<_> = text.lines().filter_map(|l| l.split(' ').next()).collect();
    assert_eq!(folders, ["/user", "/usb4", "/usb1"]);

    assert_eq!(vfs.place_of("/usb1"), Ok(1));
    assert_eq!(vfs.place_of("/usb4/"), Ok(0));
    assert_eq!(vfs.place_of("/user"), Err(Error::ReadOnly));
    let disk = vfs.detach(0).unwrap();
    assert!(vfs.removable(0).is_none() && vfs.removable(1).is_some());
    assert_eq!(vfs.read("/usb4/a", 0, &mut out), Err(Error::NotFound));
    vfs.detach(1);
    vfs.attach(0, disk);
    assert_eq!(vfs.read("/usb1/a", 0, &mut out), Ok(5));
}

#[test]
fn cards_have_their_own_names() {
    struct Card(Ram);
    impl Disk for Card {
        fn sectors(&self) -> u64 {
            self.0.sectors()
        }
        fn is_card(&self) -> bool {
            true
        }
        fn read(&mut self, lba: u64, data: &mut [u8]) -> Result<()> {
            self.0.read(lba, data)
        }
        fn write(&mut self, lba: u64, data: &[u8]) -> Result<()> {
            self.0.write(lba, data)
        }
        fn flush(&mut self) -> Result<()> {
            Ok(())
        }
    }
    let mut vfs = Vfs::mount([None, None, None, None]);
    let mut card = Card(partitioned());
    Fat32::format(&mut card, "PHOTOS").unwrap();
    vfs.attach(2, card);
    vfs.write("/sd1/a", b"photo").unwrap();
    assert_eq!(vfs.place_of("/sd1"), Ok(2));
}

/// Writes a directory record of ISO 9660 at `at` and returns its length.
fn iso_record(
    block: &mut [u8],
    at: usize,
    extent: u32,
    size: u32,
    dir: bool,
    name: &[u8],
    system_use: &[u8],
) -> usize {
    let pad = usize::from(name.len() % 2 == 0);
    let len = 33 + name.len() + pad + system_use.len();
    let len = len + len % 2;
    block[at] = len as u8;
    put(block, at + 2, extent.to_le_bytes());
    put(block, at + 6, extent.to_be_bytes());
    put(block, at + 10, size.to_le_bytes());
    put(block, at + 14, size.to_be_bytes());
    block[at + 25] = if dir { 2 } else { 0 };
    block[at + 32] = name.len() as u8;
    block[at + 33..at + 33 + name.len()].copy_from_slice(name);
    let use_at = at + 33 + name.len() + pad;
    block[use_at..use_at + system_use.len()].copy_from_slice(system_use);
    len
}

fn nm(name: &str) -> Vec<u8> {
    let mut entry = vec![b'N', b'M', 5 + name.len() as u8, 1, 0];
    entry.extend_from_slice(name.as_bytes());
    entry
}

fn ucs2(name: &str) -> Vec<u8> {
    name.encode_utf16().flat_map(u16::to_be_bytes).collect()
}

/// A disc with `/README.TXT` (3000 bytes), `/DOCS/` and `/DOCS/A`, with Rock Ridge and Joliet
/// names when asked.
fn iso_disc(rock_ridge: bool, joliet: bool) -> Ram {
    const BLOCK: usize = 2048;
    let mut disc = Ram::new(1);
    let mut write = |block: u32, data: &[u8]| {
        let mut whole = data.to_vec();
        whole.resize(data.len().div_ceil(BLOCK) * BLOCK, 0);
        disc.write(u64::from(block) * 4, &whole).unwrap();
    };
    let descriptor = |kind: u8, root: u32| {
        let mut data = vec![0; BLOCK];
        data[0] = kind;
        data[1..6].copy_from_slice(b"CD001");
        data[6] = 1;
        if kind == 2 {
            data[88..91].copy_from_slice(&[0x25, 0x2F, 0x45]);
        }
        if kind != 255 {
            iso_record(&mut data, 156, root, BLOCK as u32, true, &[0], &[]);
        }
        data
    };
    let text: Vec<u8> = (0..3000).map(|i| (i % 251) as u8).collect();
    write(16, &descriptor(1, 20));
    if joliet {
        write(17, &descriptor(2, 22));
        write(18, &descriptor(255, 0));
    } else {
        write(17, &descriptor(255, 0));
    }
    let sp: &[u8] = if rock_ridge {
        &[b'S', b'P', 7, 1, 0xBE, 0xEF, 0]
    } else {
        &[]
    };
    let rr = |name: &str| if rock_ridge { nm(name) } else { Vec::new() };
    // Primary tree: root at 20, DOCS at 21. Joliet tree: root at 22, DOCS at 23.
    for (root, docs, joliet) in [(20, 21, false), (22, 23, true)] {
        let name = |plain: &[u8], long: &str| {
            if joliet { ucs2(long) } else { plain.to_vec() }
        };
        let mut data = vec![0; BLOCK];
        let mut at = iso_record(
            &mut data,
            0,
            root,
            BLOCK as u32,
            true,
            &[0],
            if joliet { &[] } else { sp },
        );
        at += iso_record(&mut data, at, root, BLOCK as u32, true, &[1], &[]);
        let use_area = if joliet { Vec::new() } else { rr("Docs") };
        at += iso_record(
            &mut data,
            at,
            docs,
            BLOCK as u32,
            true,
            &name(b"DOCS", "Docs"),
            &use_area,
        );
        let use_area = if joliet {
            Vec::new()
        } else {
            rr("Read me.txt")
        };
        let long = name(b"README.TXT;1", "Read me.txt;1");
        iso_record(&mut data, at, 24, 3000, false, &long, &use_area);
        write(root, &data);
        let mut data = vec![0; BLOCK];
        let mut at = iso_record(&mut data, 0, docs, BLOCK as u32, true, &[0], &[]);
        at += iso_record(&mut data, at, root, BLOCK as u32, true, &[1], &[]);
        iso_record(&mut data, at, 24, 5, false, &name(b"A.;1", "a"), &[]);
        write(docs, &data);
    }
    write(24, &text);
    disc
}

#[test]
fn iso9660_reads_discs() {
    let text: Vec<u8> = (0..3000).map(|i| (i % 251) as u8).collect();
    for (rock_ridge, joliet, name) in [
        (false, false, "readme.txt"),
        (true, false, "Read me.txt"),
        (false, true, "Read me.txt"),
        (true, true, "Read me.txt"),
    ] {
        let mut disc = iso_disc(rock_ridge, joliet);
        let mut fs = Iso9660::mount(&mut disc).unwrap();
        let mut names = Vec::new();
        fs.list(&mut disc, "", &mut |name, entry| {
            names.push((name.to_string(), entry));
        })
        .unwrap();
        let docs = if name == "readme.txt" { "docs" } else { "Docs" };
        assert_eq!(
            names,
            [
                (docs.to_string(), Entry::DIR),
                (
                    name.to_string(),
                    Entry {
                        size: 3000,
                        is_dir: false
                    }
                )
            ]
        );
        let mut out = vec![0; 4096];
        assert_eq!(fs.read(&mut disc, name, 0, &mut out), Ok(3000));
        assert_eq!(&out[..3000], &text[..]);
        // Not at the beginning of a sector, and names in other cases.
        assert_eq!(
            fs.read(&mut disc, "README.txt", 700, &mut out[..100]).ok(),
            (name == "readme.txt").then_some(100)
        );
        assert_eq!(fs.read(&mut disc, name, 700, &mut out[..1500]), Ok(1500));
        assert_eq!(&out[..1500], &text[700..2200]);
        assert_eq!(fs.read(&mut disc, name, 2990, &mut out), Ok(10));
        assert_eq!(fs.stat(&mut disc, "docs/a").map(|e| e.size), Ok(5));
        assert_eq!(fs.stat(&mut disc, "docs/b"), Err(Error::NotFound));
        assert_eq!(fs.read(&mut disc, "docs", 0, &mut out), Err(Error::IsDir));
        assert_eq!(fs.write(&mut disc, "new", b"x"), Err(Error::ReadOnly));
    }
}

#[test]
fn mounts_a_disc_as_cd() {
    let disc = iso_disc(true, false);
    let mut vfs = Vfs::mount([Some(disc), None, None, None]);
    let mut out = vec![0; 256];
    let len = vfs.list("/", &mut out).unwrap();
    assert!(
        std::str::from_utf8(&out[..len])
            .unwrap()
            .starts_with("[DIR]  cd/")
    );
    assert_eq!(vfs.stat("/cd/Docs"), Ok(Entry::DIR));
    // Another disc goes into the drive.
    *vfs.disk_mut(0).unwrap() = iso_disc(false, false);
    vfs.change_disc(0);
    assert_eq!(vfs.stat("/cd/docs/a").map(|e| e.size), Ok(5));
    *vfs.disk_mut(0).unwrap() = Ram::new(1);
    vfs.change_disc(0);
    assert_eq!(vfs.stat("/cd"), Err(Error::NotFound));
}

#[test]
fn partitions_win_over_an_old_disc_image() {
    // A disk that once held a disc image, now with a FAT32 partition over it.
    let mut disk = iso_disc(true, false);
    disk.sectors = 80 * 2048;
    let mut table = [0; SECTOR];
    put(&mut table, 446 + 4, [PARTITION_FAT32]);
    put(&mut table, 446 + 8, 2048u32.to_le_bytes());
    put(&mut table, 446 + 12, (70 * 2048u32).to_le_bytes());
    put(&mut table, 510, [0x55, 0xAA]);
    disk.write(0, &table).unwrap();
    let mut partition = Partition {
        disk: &mut disk,
        start: 2048,
        sectors: 70 * 2048,
    };
    Fat32::format(&mut partition, "boot").unwrap();
    let mut vfs = Vfs::mount([Some(disk), None, None, None]);
    assert_eq!(vfs.stat("/boot"), Ok(Entry::DIR));
    assert_eq!(vfs.stat("/cd"), Err(Error::NotFound));
}

/// `ISO_IMAGE=path cargo test ... -- --ignored` lists a real disc image.
#[test]
#[ignore]
fn lists_a_disc_image() {
    let path = std::env::var("ISO_IMAGE").unwrap();
    let bytes = std::fs::read(path).unwrap();
    let mut disc = Ram::new(bytes.len().div_ceil(1 << 20) as u64);
    for (i, sector) in bytes.chunks(SECTOR).enumerate() {
        let mut whole = [0; SECTOR];
        whole[..sector.len()].copy_from_slice(sector);
        disc.write(i as u64, &whole).unwrap();
    }
    let mut fs = Iso9660::mount(&mut disc).unwrap();
    let mut dirs = vec![String::new()];
    while let Some(dir) = dirs.pop() {
        let mut found = Vec::new();
        fs.list(&mut disc, &dir, &mut |name, entry| {
            found.push((format!("{dir}/{name}"), entry))
        })
        .unwrap();
        for (path, entry) in found {
            println!("{path} {}", entry.size);
            if entry.is_dir {
                dirs.push(path);
            } else {
                let mut out = vec![0; entry.size as usize];
                assert_eq!(fs.read(&mut disc, &path, 0, &mut out), Ok(out.len()));
            }
        }
    }
}

#[test]
fn fat32_renames_and_moves() {
    let mut disk = partitioned();
    Fat32::format(&mut disk, "boot").unwrap();
    let mut fs = Fat32::mount(&mut disk).unwrap();
    let disk = &mut disk;
    fs.write(disk, "a.txt", b"first").unwrap();
    fs.write(disk, "b.txt", b"second").unwrap();
    fs.make_dir(disk, "One").unwrap();
    fs.make_dir(disk, "One/Two").unwrap();
    assert_eq!(fs.rename(disk, "a.txt", "B.TXT"), Err(Error::Exists));
    fs.rename(disk, "a.txt", "A.txt").unwrap();
    fs.rename(disk, "A.txt", "One/Two/A longer name.txt")
        .unwrap();
    assert_eq!(fs.rename(disk, "One", "One/Two/One"), Err(Error::BadName));
    fs.rename(disk, "One/Two", "Three").unwrap();
    let mut out = [0; 9];
    let path = "Three/A longer name.txt";
    assert_eq!(fs.read(disk, path, 0, &mut out), Ok(5));
    assert_eq!(fs.stat(disk, "a.txt"), Err(Error::NotFound));
    fs.remove(disk, "One").unwrap();
    // The folder knows its new parent.
    fs.rename(disk, "Three", "Four").unwrap();
    fs.make_dir(disk, "Five").unwrap();
    fs.rename(disk, "Four", "Five/Four").unwrap();
    assert_eq!(fs.rename(disk, "Five", "Five/Four/x"), Err(Error::BadName));
}

#[test]
fn finds_partitions_of_a_gpt() {
    let mut disk = partitioned();
    let mut sector = [0; SECTOR];
    sector[450] = 0xEE;
    sector[454] = 1;
    sector[458] = 0xFF;
    sector[510..].copy_from_slice(&[0x55, 0xAA]);
    disk.write(0, &sector).unwrap();
    sector = [0; SECTOR];
    sector[..8].copy_from_slice(b"EFI PART");
    (sector[72], sector[80], sector[84]) = (2, 128, 128);
    disk.write(1, &sector).unwrap();
    for i in 2..34 {
        disk.write(i, &[0; SECTOR]).unwrap();
    }
    // The first entry only starts computers.
    sector = [0; SECTOR];
    sector[..4].copy_from_slice(&[0x28, 0x73, 0x2A, 0xC1]);
    (sector[32], sector[40]) = (40, 49);
    let data = [0xA2, 0xA0, 0xD0, 0xEB, 0xE5, 0xB9, 0x33, 0x44];
    sector[128..136].copy_from_slice(&data);
    (sector[160], sector[168]) = (50, 99);
    disk.write(2, &sector).unwrap();
    let expected = [Some((crate::PARTITION_FAT32, 50, 50)), None, None, None];
    assert_eq!(&crate::partitions(&mut disk)[..4], &expected);
}

#[test]
fn gpt_dual_boot_esp_and_many_partitions() {
    let mut disk = Ram::new(200);
    let mut sector = [0; SECTOR];
    sector[450] = 0xEE;
    sector[510..512].copy_from_slice(&0xAA55u16.to_le_bytes());
    disk.write(0, &sector).unwrap();

    let mut hdr = [0; SECTOR];
    hdr[..8].copy_from_slice(b"EFI PART");
    hdr[72..80].copy_from_slice(&2u64.to_le_bytes());
    hdr[80..84].copy_from_slice(&8u32.to_le_bytes());
    hdr[84..88].copy_from_slice(&128u32.to_le_bytes());
    disk.write(1, &hdr).unwrap();

    // Sector 2: 4 entries (ESP + 3 Linux partitions)
    let efi = [0x28, 0x73, 0x2A, 0xC1, 0x1F, 0xF8, 0xD2, 0x11];
    let linux = [0xAF, 0x3D, 0xC6, 0x0F, 0x83, 0x84, 0x72, 0x47];
    let mut s2 = [0; SECTOR];
    s2[0..8].copy_from_slice(&efi);
    s2[32..40].copy_from_slice(&10u64.to_le_bytes());
    s2[40..48].copy_from_slice(&19u64.to_le_bytes());
    for i in 1..4usize {
        let base = i * 128;
        s2[base..base + 8].copy_from_slice(&linux);
        let st = (20 + (i as u64 - 1) * 10) as u64;
        s2[base + 32..base + 40].copy_from_slice(&st.to_le_bytes());
        s2[base + 40..base + 48].copy_from_slice(&(st + 9).to_le_bytes());
    }
    disk.write(2, &s2).unwrap();

    // Sector 3: 2 DeltaFS partitions (5th and 6th partitions on the GPT disk!)
    let mut s3 = [0; SECTOR];
    for i in 0..2usize {
        let base = i * 128;
        s3[base..base + 16].copy_from_slice(&crate::table::GPT_DELTAFS);
        let st = (60 + i as u64 * 20) as u64;
        s3[base + 32..base + 40].copy_from_slice(&st.to_le_bytes());
        s3[base + 40..base + 48].copy_from_slice(&(st + 19).to_le_bytes());
    }
    disk.write(3, &s3).unwrap();

    let found = crate::partitions(&mut disk);
    assert_eq!(found[0], Some((crate::PARTITION_FAT32, 10, 10)));
    assert_eq!(found[4], Some((crate::PARTITION_DELTAFS, 60, 20)));
    assert_eq!(found[5], Some((crate::PARTITION_DELTAFS, 80, 20)));
    assert!(found[6].is_none());
}

mod install {
    use super::Ram;
    use crate::disk::{Disk, Error, Partition, SECTOR, put};
    use crate::fat32::Fat32;
    use crate::install::{
        Choice, Files, Grub, LEAST_SECTORS, Survey, Table, describe, install, other_systems, plan,
        survey,
    };
    use crate::{FileSystem, PARTITION_DELTAFS, PARTITION_FAT32, Vfs, partitions};

    fn grub() -> (Vec<u8>, Vec<u8>) {
        let mut boot = vec![0xB0; SECTOR];
        boot[510..].copy_from_slice(&[0x55, 0xAA]);
        let mut core = vec![0xC0; 3 * SECTOR];
        core[500..508].copy_from_slice(&2u64.to_le_bytes());
        (boot, core)
    }

    /// A disk with another system in the first 500 MiB, starting at sector 63 like Windows XP.
    fn with_other_system(mib: u64) -> Ram {
        let mut disk = Ram::new(mib);
        let mut table = [0; SECTOR];
        table[0..4].copy_from_slice(b"XPMB");
        table[440..444].copy_from_slice(&[1, 2, 3, 4]);
        table[446] = 0x80;
        put(&mut table, 446 + 4, [PARTITION_FAT32]);
        put(&mut table, 446 + 8, 63u32.to_le_bytes());
        put(&mut table, 446 + 12, (500 * 2048u32).to_le_bytes());
        put(&mut table, 510, [0x55, 0xAA]);
        disk.write(0, &table).unwrap();
        let mut partition = Partition {
            disk: &mut disk,
            start: 63,
            sectors: 500 * 2048,
        };
        Fat32::format(&mut partition, "WINDOWS").unwrap();
        let mut vfs = Vfs::mount([Some(&mut disk), None, None, None]);
        vfs.write("/boot/boot.ini", b"[boot loader]").unwrap();
        disk
    }

    /// A reinstall replaces the earlier system, with the free space after it, and keeps Windows.
    #[test]
    fn reinstalls_in_place_of_the_earlier_system() {
        let mut disk = with_other_system(1024);
        let (boot, core) = grub();
        let grub = Grub {
            boot_img: &boot,
            core_img: &core,
        };
        let found = survey(&mut disk).unwrap();
        assert!(plan(&found, Choice::Reinstall).is_err());
        // As before 0.7.16: `/user` stopped at 200 MiB, the rest stayed free.
        let mut first = plan(&found, Choice::FreeSpace).unwrap();
        first.user.1 = 200 * 2048;
        install(&mut disk, &first, &grub).unwrap();

        let found = survey(&mut disk).unwrap();
        let again = plan(&found, Choice::Reinstall).unwrap();
        assert_eq!(again.grub, first.grub);
        assert_eq!(again.user.0 + again.user.1, 1024 * 2048);
        assert_eq!(again.keep[0].map(|w| w.start), Some(63));
        install(&mut disk, &again, &grub).unwrap();
        let kinds = partitions(&mut disk).map(|p| p.map(|p| p.0));
        assert_eq!(
            &kinds[..4],
            &[
                Some(PARTITION_FAT32),
                Some(PARTITION_FAT32),
                Some(PARTITION_DELTAFS),
                Some(PARTITION_DELTAFS)
            ]
        );
        let mut windows = Partition {
            disk: &mut disk,
            start: 63,
            sectors: 500 * 2048,
        };
        let mut fs = Fat32::mount(&mut windows).unwrap();
        let mut out = [0; 16];
        let len = fs.read(&mut windows, "boot.ini", 0, &mut out).unwrap();
        assert_eq!(&out[..len], b"[boot loader]");
    }

    /// The files go to the new partitions, not to the FAT32 partition of the other system.
    #[test]
    fn writes_files_next_to_another_fat32() {
        let mut disk = with_other_system(1024);
        let found = survey(&mut disk).unwrap();
        let plan = plan(&found, Choice::FreeSpace).unwrap();
        let (boot, core) = grub();
        let grub = Grub {
            boot_img: &boot,
            core_img: &core,
        };
        let old = install(&mut disk, &plan, &grub).unwrap();
        let mut files = Files::open(&mut disk, &plan).unwrap();
        describe(&mut files, &plan, &old, Some("x86")).unwrap();
        files
            .write("/system/apps/A.hsapp/exec", b"program")
            .unwrap();

        let read = |disk: &mut Ram, (start, sectors), path| {
            let mut partition = Partition {
                disk,
                start,
                sectors,
            };
            let mut fs = Fat32::mount(&mut partition).unwrap();
            let mut out = [0; 256];
            let len = fs.read(&mut partition, path, 0, &mut out);
            len.map(|len| out[..len].to_vec())
        };
        let config = read(&mut disk, plan.boot, "hollow-star/arch.cfg").unwrap();
        assert_eq!(config, b"set arch=x86\nset one_arch=1\n");
        assert!(
            read(&mut disk, plan.boot, "hollow-star/installed")
                .unwrap()
                .is_empty()
        );
        let menu = read(&mut disk, plan.boot, "hollow-star/other.cfg").unwrap();
        assert!(String::from_utf8(menu).unwrap().contains("msdos1"));
        let windows = (63, 500 * 2048);
        assert_eq!(
            read(&mut disk, windows, "boot.ini").unwrap(),
            b"[boot loader]"
        );
        assert!(read(&mut disk, windows, "hollow-star/installed").is_err());
        let mut vfs = Vfs::mount([Some(&mut disk), None, None, None]);
        let mut out = [0; 16];
        let len = vfs.read("/system/apps/A.hsapp/exec", 0, &mut out).unwrap();
        assert_eq!(&out[..len], b"program");
    }

    #[test]
    fn user_fills_the_disk() {
        let empty = |sectors| Survey {
            table: Table::Empty,
            sectors,
            used: [None; 4],
            free: None,
        };
        // 16 GiB: `/user` takes everything after the system, apart from the MiB at the end.
        let plan16 = plan(&empty(32 << 20), Choice::WholeDisk).unwrap();
        assert_eq!(plan16.user.0 + plan16.user.1, 32 << 20);
        // 4 TiB: the MBR ends before 2 TiB.
        let big = plan(&empty(8 << 30), Choice::WholeDisk).unwrap();
        assert!(big.user.0 + big.user.1 <= u64::from(u32::MAX));
        assert!(big.user.1 > 3 << 30);
    }

    #[test]
    fn installs_on_an_empty_disk() {
        let mut disk = Ram::new(2048);
        let found = survey(&mut disk).unwrap();
        assert_eq!(found.table, Table::Empty);
        let plan = plan(&found, Choice::WholeDisk).unwrap();
        let (boot, core) = grub();
        install(
            &mut disk,
            &plan,
            &Grub {
                boot_img: &boot,
                core_img: &core,
            },
        )
        .unwrap();

        let kinds = partitions(&mut disk).map(|p| p.map(|p| p.0));
        assert_eq!(
            &kinds[..4],
            &[
                Some(PARTITION_FAT32),
                Some(PARTITION_DELTAFS),
                Some(PARTITION_DELTAFS),
                None
            ]
        );
        let mut first = [0; SECTOR];
        disk.read(0, &mut first).unwrap();
        assert_eq!(&first[..0x5C], &boot[..0x5C]);
        assert_eq!(first[0x5C..0x64], plan.grub.to_le_bytes());
        let mut core_start = [0; SECTOR];
        disk.read(plan.grub, &mut core_start).unwrap();
        assert_eq!(core_start[500..508], (plan.grub + 1).to_le_bytes());

        let mut vfs = Vfs::mount([Some(&mut disk), None, None, None]);
        vfs.write("/user/notes.txt", b"kept").unwrap();
        vfs.make_dir("/boot/hollow-star").unwrap();
        vfs.write("/system/apps.txt", b"apps").unwrap();
        // `/user` takes the rest of the disk, to the last whole MiB.
        assert_eq!(plan.user.0 + plan.user.1, disk.sectors() / 2048 * 2048);
    }

    #[test]
    fn keeps_the_other_system() {
        let mut disk = with_other_system(2048);
        let before: Vec<_> = (0..500 * 2048 + 63)
            .filter_map(|lba| disk.data.get(&lba).copied().map(|d| (lba, d)))
            .collect();
        let found = survey(&mut disk).unwrap();
        let other = found.used[0].unwrap();
        assert!(other.bootable && other.start == 63);
        let plan = plan(&found, Choice::FreeSpace).unwrap();
        assert_eq!(plan.slots, [1, 2, 3]);
        assert!(plan.grub >= 63 + 500 * 2048);
        let (boot, core) = grub();
        install(
            &mut disk,
            &plan,
            &Grub {
                boot_img: &boot,
                core_img: &core,
            },
        )
        .unwrap();

        for (lba, data) in before.iter().filter(|(lba, _)| *lba > 0) {
            assert_eq!(
                disk.data.get(lba),
                Some(data),
                "sector {lba} of the other system changed"
            );
        }
        let mut first = [0; SECTOR];
        disk.read(0, &mut first).unwrap();
        assert_eq!(first[440..444], [1, 2, 3, 4], "the disk signature stays");
        assert_eq!(first[446], 0, "GRUB starts the other system");
        assert_eq!(first[446 + 4..446 + 16], before[0].1[446 + 4..446 + 16]);
        let mut vfs = Vfs::mount([Some(&mut disk), None, None, None]);
        let mut out = [0; 32];
        let read = vfs.read("/disk1/boot.ini", 0, &mut out);
        assert!(read.is_ok() || vfs.read("/boot/boot.ini", 0, &mut out).is_ok());
        let mut menu = String::new();
        other_systems(&plan, &mut menu).unwrap();
        assert!(menu.contains("set root=(hd0,msdos1); chainloader +1"));
    }

    #[test]
    fn refuses_what_does_not_fit() {
        let mut small = Ram::new(LEAST_SECTORS / 2048 - 1);
        assert_eq!(
            plan(&survey(&mut small).unwrap(), Choice::WholeDisk),
            Err(Error::NoSpace)
        );

        let mut full = with_other_system(2048);
        let mut table = [0; SECTOR];
        full.read(0, &mut table).unwrap();
        for slot in 1..4u32 {
            let at = 446 + slot as usize * 16;
            put(&mut table, at + 4, [0x83]);
            put(&mut table, at + 8, (600 * 2048 + slot * 2048).to_le_bytes());
            put(&mut table, at + 12, 2048u32.to_le_bytes());
        }
        full.write(0, &table).unwrap();
        assert_eq!(
            plan(&survey(&mut full).unwrap(), Choice::FreeSpace),
            Err(Error::NoSpace)
        );

        let mut gpt = Ram::new(2048);
        let mut protective = [0; SECTOR];
        put(&mut protective, 446 + 4, [0xEE]);
        put(&mut protective, 510, [0x55, 0xAA]);
        gpt.write(0, &protective).unwrap();
        gpt.write(1, &[b'E'; SECTOR]).unwrap();
        let found = survey(&mut gpt).unwrap();
        assert_eq!(found.table, Table::Gpt);
        assert_eq!(plan(&found, Choice::FreeSpace), Err(Error::NoSpace));
        let whole = plan(&found, Choice::WholeDisk).unwrap();
        let (boot, core) = grub();
        install(
            &mut gpt,
            &whole,
            &Grub {
                boot_img: &boot,
                core_img: &core,
            },
        )
        .unwrap();
        let mut header = [0; SECTOR];
        gpt.read(1, &mut header).unwrap();
        assert_eq!(header, [0; SECTOR], "the old GPT is gone");
    }
}

mod accounts_tests {
    use super::{line, quick};
    use crate::accounts::{self, Account, Names, Session};

    fn opens(account: &Account, password: &str) -> bool {
        account.check(password, &mut quick).unwrap()
    }

    #[test]
    fn passwords_open_only_their_account() {
        let first = line("ola", true, "tajne hasło", 7);
        let second = line("jan", false, "", 8);
        let mut text = [0; 512];
        let len = accounts::change("", "ola", Some(&first), &mut text);
        let file = String::from_utf8(text[..len].to_vec()).unwrap();
        let len = accounts::change(&file, "jan", Some(&second), &mut text);
        let file = String::from_utf8(text[..len].to_vec()).unwrap();
        let ola = accounts::find(&file, "ola").unwrap();
        assert!(ola.admin && ola.has_password());
        assert!(opens(&ola, "tajne hasło"));
        assert!(!opens(&ola, "tajne haslo") && !opens(&ola, ""));
        let jan = accounts::find(&file, "jan").unwrap();
        assert!(!jan.admin && !jan.has_password() && opens(&jan, "") && !opens(&jan, "x"));
        // The same password has another hash with another salt.
        let again = line("ola", true, "tajne hasło", 9);
        assert_ne!(again.as_str(), first.as_str());
        // Removing one keeps the other.
        let len = accounts::change(&file, "ola", None, &mut text);
        let file = String::from_utf8(text[..len].to_vec()).unwrap();
        assert_eq!(
            accounts::all(&file).map(|a| a.name).collect::<Vec<_>>(),
            ["jan"]
        );
    }

    #[test]
    fn only_the_first_administrator_opens_the_console() {
        use accounts::{ConsoleRefusal, Guard, opens_console};
        let file = |all: &[(&str, bool, &str)]| {
            let lines = all.iter().map(|(name, admin, password)| {
                format!("{}\n", line(name, *admin, password, 7).as_str())
            });
            lines.collect::<String>()
        };
        let both = file(&[("ola", true, "tajne"), ("jan", true, "inne")]);
        assert_eq!(
            opens_console(&both, false, "ola", "tajne", &mut quick),
            Ok(())
        );
        for (name, password) in [("ola", ""), ("ola", "inne"), ("jan", "inne"), ("ewa", "")] {
            let answer = opens_console(&both, true, name, password, &mut quick);
            assert_eq!(answer, Err(ConsoleRefusal::Wrong));
        }
        let empty = file(&[("ola", true, "")]);
        let answer = opens_console(&empty, true, "ola", "", &mut quick);
        assert_eq!(answer, Err(ConsoleRefusal::NoPassword));
        // Without accounts only the system comes in, and not when the file is damaged.
        assert_eq!(opens_console("", true, "", "", &mut quick), Ok(()));
        for (text, system) in [("", false), (&*both, true), ("??", true)] {
            let answer = opens_console(text, system, "", "", &mut quick);
            assert_eq!(answer, Err(ConsoleRefusal::NeedsName));
        }

        let mut guard = Guard::default();
        guard.tried(0, false);
        guard.tried(0, false);
        assert_eq!(guard.wait(0), 0);
        guard.tried(100, false);
        assert_eq!((guard.wait(100), guard.wait(2_100)), (2_000, 0));
        for _ in 0..40 {
            guard.tried(5_000, false);
        }
        assert_eq!(guard.wait(5_000), 60_000);
        guard.tried(70_000, true);
        assert_eq!(guard.wait(70_000), 0);
    }

    #[test]
    fn only_administrators_change_others() {
        use accounts::{Change, Refusal, apply};
        let mut out = [0; 1024];
        let mut file = String::new();
        let mut run = |file: &mut String, me: Option<(&str, bool)>, name, change| {
            let session = me.and_then(|(n, a)| Session::new(n, a));
            let len = apply(
                file,
                session.as_ref(),
                name,
                change,
                5,
                &mut out,
                &mut quick,
            )?;
            *file = String::from_utf8(out[..len].to_vec()).unwrap();
            Ok::<(), Refusal>(())
        };
        let add = |admin, password| Change::Add { admin, password };
        run(&mut file, None, "ola", add(true, "a")).unwrap();
        let ola = Some(("ola", true));
        run(&mut file, ola, "jan", add(false, "b")).unwrap();
        let jan = Some(("jan", false));
        assert_eq!(
            run(&mut file, jan, "ewa", add(false, "")),
            Err(Refusal::NotAllowed)
        );
        assert_eq!(
            run(&mut file, jan, "ola", Change::Remove),
            Err(Refusal::NotAllowed)
        );
        assert_eq!(
            run(
                &mut file,
                jan,
                "ola",
                Change::Password { old: "", new: "x" }
            ),
            Err(Refusal::NotAllowed)
        );
        run(
            &mut file,
            jan,
            "jan",
            Change::Password { old: "b", new: "c" },
        )
        .unwrap();
        assert!(opens(&accounts::find(&file, "jan").unwrap(), "c"));
        // An administrator sets a forgotten password without the old one.
        run(
            &mut file,
            ola,
            "jan",
            Change::Password { old: "", new: "d" },
        )
        .unwrap();
        assert!(opens(&accounts::find(&file, "jan").unwrap(), "d"));
        // The kind changes, the password stays.
        run(&mut file, ola, "jan", Change::Kind { admin: true }).unwrap();
        let account = accounts::find(&file, "jan").unwrap();
        assert!(account.admin && opens(&account, "d"));
        // Nobody else changes the first administrator.
        let jan = Some(("jan", true));
        for change in [
            Change::Kind { admin: false },
            Change::Remove,
            Change::Password { old: "", new: "x" },
        ] {
            assert_eq!(run(&mut file, jan, "ola", change), Err(Refusal::Head));
        }
        assert!(opens(&accounts::find(&file, "ola").unwrap(), "a"));
        assert_eq!(
            run(
                &mut file,
                Some(("ola", false)),
                "jan",
                Change::Kind { admin: false }
            ),
            Err(Refusal::NotAllowed)
        );
        // An administrator that no longer exists in the file has no rights.
        assert_eq!(
            run(&mut file, Some(("ewa", true)), "ola", Change::Remove),
            Err(Refusal::NotAllowed)
        );
        // Requests survive the trip to the file server.
        for change in [
            add(true, "p"),
            Change::Remove,
            Change::Password { old: "a", new: "b" },
            Change::Kind { admin: false },
        ] {
            let mut secret = [0; 64];
            let (offset, len) = change.write(&mut secret);
            let secret = core::str::from_utf8(&secret[..len]).unwrap();
            assert_eq!(Change::read(offset, secret), Some(change));
        }
    }

    #[test]
    fn plain_accounts_keep_out_of_the_system_and_others() {
        use accounts::{Access, Caller, allowed};
        let names = Names::read("ola:admin::\njan:user::\n");
        let jan = Caller::Account(Session::new("jan", false).unwrap());
        let ola = Caller::Account(Session::new("ola", true).unwrap());
        let may = |caller: &Caller, path, access| allowed(caller, &names, path, access);
        for caller in [&Caller::System, &jan, &ola] {
            assert!(may(caller, "/system/apps/Paint.hsapp/exec", Access::Read));
            assert!(may(caller, "/user/config/os.cfg", Access::Write));
            assert!(may(caller, "/user/apps/x", Access::Write));
            assert!(may(caller, "/user/linux/bin/sh", Access::Read));
            assert!(may(caller, "/disk1/a", Access::Write));
        }
        assert!(!may(&jan, "/user/linux/bin/sh", Access::Write));
        assert!(!may(&jan, "/user/linux-systems/a/bin/sh", Access::Write));
        assert!(may(&ola, "/user/linux/bin/sh", Access::Write));
        // Memory of all programs, and what is needed to guess passwords.
        for path in [accounts::SWAP, accounts::FILE, "/user//./accounts"] {
            assert!(!may(&ola, path, Access::Read) && !may(&jan, path, Access::Read));
            assert!(may(&Caller::System, path, Access::Write));
        }
        assert!(may(&jan, accounts::LIST, Access::Read));
        assert!(!may(&jan, "/system/apps/x", Access::Write));
        assert!(!may(&jan, "system//apps", Access::Write));
        assert!(may(&ola, "/system/apps/x", Access::Write));
        // Guardian changes this for administrators.
        for path in ["/system/guardian", "/system//./guardian/keys", "/system/"] {
            assert!(may(&jan, path, Access::Read));
            assert!(!may(&jan, path, Access::Write) && !may(&ola, path, Access::Write));
            assert!(may(&Caller::System, path, Access::Write));
        }
        assert!(!may(&jan, "/user/ola/desktop/a.txt", Access::Read));
        assert!(!may(&jan, "/user//ola", Access::Write));
        assert!(may(&jan, "/user/jan/desktop", Access::Write));
        assert!(may(&ola, "/user/jan/desktop", Access::Read));
        assert!(!may(&jan, "/user/x/../ola", Access::Read));
        assert!(!may(&jan, "/user/config/../../system/a", Access::Write));
        // The file of the accounts changes only through the file server's rules.
        assert!(!may(&ola, "/user/accounts", Access::Write));
        assert!(may(&Caller::System, "/user/accounts", Access::Write));
        assert!(!may(&jan, "/disk1", Access::Disk));
        assert!(may(&ola, "/usb0", Access::Disk));
        assert!(!may(&Caller::Nobody, "/system/a", Access::Read));
    }

    #[test]
    fn names_of_accounts_are_simple() {
        assert!(accounts::valid_name("nataniel") && accounts::valid_name("a_1-b"));
        for bad in [
            "",
            "Ola",
            "1abc",
            "apps",
            "config",
            "ąb",
            "a b",
            "abcdefghijklmnopq",
        ] {
            assert!(!accounts::valid_name(bad), "{bad}");
        }
        assert_eq!(Account::parse("ola:root::"), None);
        assert_eq!(Account::parse("ola:user:12:34"), None);
    }

    #[test]
    fn user_is_the_folder_of_the_account() {
        let names = Names::read("ola:admin::\njan:user::\n");
        let session = Session::new("ola", true).unwrap();
        let mut buffer = [0; accounts::PLACE_BYTES];
        let mut place =
            |rest: &str| accounts::place(Some(&session), &names, rest, &mut buffer).to_string();
        assert_eq!(place(""), "ola");
        assert_eq!(place("config/os.cfg"), "ola/config/os.cfg");
        assert_eq!(place("apps/Paint.hsapp"), "apps/Paint.hsapp");
        assert_eq!(place("accounts"), "accounts");
        assert_eq!(place("jan/desktop"), "jan/desktop");
        assert_eq!(place("ola"), "ola");
        for (path, home) in [
            ("/user", true),
            ("/user/jan/", true),
            ("/user/apps", false),
            ("/user/jan/desktop", false),
            ("/jan", false),
        ] {
            assert_eq!(accounts::is_home(&names, path), home, "{path}");
        }
        assert_eq!(
            accounts::place(None, &names, "config", &mut [0; accounts::PLACE_BYTES]),
            "config"
        );
    }
}

#[test]
fn erases_whole_disks() {
    use crate::table::{FIRST, Table};
    let mut vfs = Vfs::mount([Some(partitioned()), None, None, None]);
    vfs.attach(0, partitioned());
    assert_eq!(
        vfs.format_disk("/user", Table::Mbr, PARTITION_FAT32, "X", 1),
        Err(Error::ReadOnly)
    );
    vfs.write("/usb1/old", b"old").unwrap();
    let mut out = [0; 400];
    for (table, kind, label) in [
        (Table::Gpt, PARTITION_FAT32, "STICK"),
        (Table::Gpt, PARTITION_DELTAFS, "DATA"),
        (Table::Mbr, PARTITION_DELTAFS, "DATA"),
        (Table::Mbr, PARTITION_FAT32, "CARD"),
    ] {
        vfs.format_disk("/usb1", table, kind, label, 7).unwrap();
        // One partition over the whole disk, mounted again with the same name.
        assert_eq!(vfs.read("/usb1/old", 0, &mut out), Err(Error::NotFound));
        vfs.write("/usb1/new", b"new").unwrap();
        let mut disk = vfs.detach(0).unwrap();
        let found = partitions(&mut disk);
        let (found_kind, start, sectors) = found[0].unwrap();
        assert_eq!((found_kind, start), (kind, FIRST));
        assert!(found[1].is_none());
        assert!(sectors > disk.sectors() - 2 * FIRST - 40 && start + sectors <= disk.sectors());
        let mut sector = [0; SECTOR];
        disk.read(1, &mut sector).unwrap();
        assert_eq!(sector.starts_with(b"EFI PART"), table == Table::Gpt);
        if table == Table::Gpt {
            // Both headers and the table have the right checksums.
            let mut entries = vec![0; 32 * SECTOR];
            disk.read(2, &mut entries).unwrap();
            let entries_crc = !crc32(!0, &entries);
            for lba in [1, disk.sectors() - 1] {
                disk.read(lba, &mut sector).unwrap();
                let mut header = sector;
                let stored = u32::from_le_bytes(header[16..20].try_into().unwrap());
                header[16..20].fill(0);
                assert_eq!(stored, !crc32(!0, &header[..92]));
                assert_eq!(sector[88..92], entries_crc.to_le_bytes());
                assert_eq!(sector[24..32], lba.to_le_bytes());
            }
        }
        vfs.attach(0, disk);
        assert_eq!(vfs.read("/usb1/new", 0, &mut out), Ok(3));
    }
}

#[test]
fn names_of_volumes() {
    let mut disk = Ram::new(40);
    Fat32::format(&mut disk, "Pendrive ż!").unwrap();
    let mut fat = Fat32::mount(&mut disk).unwrap();
    assert_eq!(fat.label(), "PENDRIVE Z!");
    fat.write(&mut disk, "/a.txt", b"one").unwrap();
    fat.set_label(&mut disk, "music").unwrap();
    let mut fat = Fat32::mount(&mut disk).unwrap();
    assert_eq!(fat.label(), "MUSIC");
    // The entry with the name is no file.
    assert_eq!(names(&mut fat, &mut disk, "/"), ["a.txt"]);
    fat.set_label(&mut disk, "").unwrap();
    assert_eq!(Fat32::mount(&mut disk).unwrap().label(), "");
    fat.set_label(&mut disk, "again").unwrap();
    assert_eq!(Fat32::mount(&mut disk).unwrap().label(), "AGAIN");

    let mut disk = Ram::new(8);
    DeltaFs::format(&mut disk, ROLE_USER, "USER").unwrap();
    let mut delta = DeltaFs::mount(&mut disk).unwrap();
    assert_eq!(delta.label(), "USER");
    delta
        .set_label(&mut disk, "Zdjęcia z wakacji 2026 i więcej słów")
        .unwrap();
    let delta = DeltaFs::mount(&mut disk).unwrap();
    assert_eq!(delta.label(), "Zdjęcia z wakacji 2026 i więc");
}

#[test]
fn special_characters_in_filenames() {
    let name = "€£°±≠—ß.txt";
    let path = "/€£°±≠—ß.txt";
    let payload = b"100\xE2\x82\xAC \xC2\xB1 5\xC2\xB0";

    let mut fat_disk = Ram::new(40);
    Fat32::format(&mut fat_disk, "FAT").unwrap();
    let mut fat = Fat32::mount(&mut fat_disk).unwrap();
    fat.write(&mut fat_disk, path, payload).unwrap();
    assert_eq!(names(&mut fat, &mut fat_disk, "/"), [name]);
    let mut fat = Fat32::mount(&mut fat_disk).unwrap();
    assert_eq!(names(&mut fat, &mut fat_disk, "/"), [name]);
    let mut buf = [0u8; 32];
    let n = fat.read(&mut fat_disk, path, 0, &mut buf).unwrap();
    assert_eq!(&buf[..n], payload);

    let mut delta_disk = Ram::new(8);
    DeltaFs::format(&mut delta_disk, ROLE_USER, "USER").unwrap();
    let mut delta = DeltaFs::mount(&mut delta_disk).unwrap();
    delta.write(&mut delta_disk, path, payload).unwrap();
    assert_eq!(names(&mut delta, &mut delta_disk, "/"), [name]);
    let mut delta = DeltaFs::mount(&mut delta_disk).unwrap();
    assert_eq!(names(&mut delta, &mut delta_disk, "/"), [name]);
    let n = delta.read(&mut delta_disk, path, 0, &mut buf).unwrap();
    assert_eq!(&buf[..n], payload);
}

/// Two programs: `init` of the system, and `bash` of a user with arguments.
struct MadeUp;

/// Programs made for Linux, one of them a script.
const FOREIGN: [(u32, &str, &[u8]); 3] = [
    (
        50,
        "linux-firefox-esr",
        b"linux\0-0\0/usr/bin/firefox-esr\0/user/linux/usr/bin/firefox-esr\0--new\0\0A=1\0\0",
    ),
    (
        51,
        "linux-a-script-with-a-na",
        b"linux\0-n\0/bin/a-script-with-a-name\0/bin/sh\0/bin/a-script-with-a-name\0x\0\0\0",
    ),
    (52, "linux-bash", b"linux\0-c\0ls\0\0\0"),
];

const START: &[u8] = b"bash\0-c\0ls -l\0\0HOME=/user/ola\0TERM=xterm\0\0";

impl proc::Kernel for MadeUp {
    fn programs(&self, visit: &mut dyn FnMut(u32)) {
        visit(1);
        visit(40);
    }

    fn program(&self, pid: u32, start: &mut [u8]) -> Option<(delta_abi::ProcessStatus, usize)> {
        let mut status = delta_abi::ProcessStatus {
            threads: 1,
            priority: 10,
            state: b'S',
            name_len: 4,
            ..Default::default()
        };
        match pid {
            1 => {
                status.name[..4].copy_from_slice(b"init");
                status.priority = 110;
                Some((status, 0))
            }
            40 => {
                status.name[..4].copy_from_slice(b"bash");
                (status.parent, status.group, status.user) = (1, 40, 1000);
                (status.ticks, status.started, status.memory_kib) = (250, 1234, 512);
                (status.threads, status.cpu, status.state) = (3, 1, b'R');
                let len = START.len().min(start.len());
                start[..len].copy_from_slice(&START[..len]);
                Some((status, len))
            }
            _ => {
                let (_, name, text) = FOREIGN.iter().find(|(number, ..)| *number == pid)?;
                status.name[..name.len()].copy_from_slice(name.as_bytes());
                status.name_len = name.len() as u8;
                let len = text.len().min(start.len());
                start[..len].copy_from_slice(&text[..len]);
                Some((status, len))
            }
        }
    }

    fn machine(&self) -> proc::Machine {
        proc::Machine {
            ram_total: 256 << 20,
            ram_free: 200 << 20,
            swap_total: 128 << 20,
            swap_free: 100 << 20,
            uptime_ms: 100_000,
            started: 1_700_000_000,
            cpus: 2,
            busy: [2_500, 1_000, 0, 0, 0, 0, 0, 0],
            load: [2048, 1024, 20, 2],
        }
    }

    fn files(&self, pid: u32) -> proc::FileUse {
        proc::FileUse {
            chars_read: u64::from(pid) * 100,
            writes: 3,
            read: 4096,
            ..Default::default()
        }
    }

    fn disks(&self, visit: &mut dyn FnMut(proc::DiskUse)) {
        visit(proc::DiskUse::default());
        visit(proc::DiskUse {
            reads: 5,
            read: 40,
            read_ms: 20,
            writes: 2,
            written: 16,
            write_ms: 30,
        });
    }

    fn processor(&self) -> proc::Processor {
        let mut processor = proc::Processor {
            maker: *b"GenuineIntel",
            family: 6,
            model: 28,
            stepping: 2,
            ..Default::default()
        };
        processor.name[..9].copy_from_slice(b"Atom N270");
        processor
    }
}

#[test]
fn proc_looks_as_on_linux() {
    let mut vfs = Vfs::mount([const { None::<Ram> }; 4]);
    vfs.set_kernel(&MadeUp);
    vfs.set_reader(proc::Reader {
        pid: 40,
        user: 1000,
    });
    let read = |vfs: &mut Vfs<Ram>, path: &str| {
        let mut out = [0; 4096];
        let size = vfs.stat(path)?.size as usize;
        let len = vfs.read(path, 0, &mut out)?;
        assert_eq!(len, size, "{path}");
        Ok::<_, Error>(String::from_utf8(out[..len].to_vec()).unwrap())
    };
    let stat = read(&mut vfs, "/proc/40/stat").unwrap();
    assert!(
        stat.starts_with("40 (bash) R 1 40 40 0 -1 0 0 0 0 0 250 0 0 0 20 0 3 0 1234 524288 128 ")
    );
    let fields: Vec<_> = stat.split_whitespace().collect();
    assert_eq!(fields.len(), 52);
    // The processor is number 39 of proc(5).
    assert_eq!(fields[38], "1");
    let init = read(&mut vfs, "/proc/1/stat").unwrap();
    let init: Vec<_> = init.split_whitespace().collect();
    // Priority, then the real-time one and its kind.
    assert_eq!((init[17], init[39], init[40]), ("-12", "11", "1"));

    assert_eq!(
        read(&mut vfs, "/proc/self/cmdline").unwrap(),
        "bash\0-c\0ls -l\0"
    );
    let variables = "HOME=/user/ola\0TERM=xterm\0";
    assert_eq!(read(&mut vfs, "/proc/40/environ").unwrap(), variables);
    assert_eq!(read(&mut vfs, "/proc/1/environ"), Err(Error::Denied));
    assert_eq!(read(&mut vfs, "/proc/1/cmdline").unwrap(), "init\0");
    assert_eq!(read(&mut vfs, "/proc/40/comm").unwrap(), "bash\n");
    assert_eq!(
        read(&mut vfs, "/proc/40/statm").unwrap(),
        "128 128 0 0 0 128 0\n"
    );
    assert_eq!(
        read(&mut vfs, "/proc/40/io").unwrap(),
        "rchar: 4000\nwchar: 0\nsyscr: 0\nsyscw: 3\nread_bytes: 4096\nwrite_bytes: 0\n\
         cancelled_write_bytes: 0\n"
    );
    assert_eq!(read(&mut vfs, "/proc/1/io"), Err(Error::Denied));
    assert_eq!(
        read(&mut vfs, "/proc/diskstats").unwrap(),
        "   8       0 sda 0 0 0 0 0 0 0 0 0 0 0\n   8      16 sdb 5 0 40 20 2 0 16 30 0 50 50\n"
    );
    assert_eq!(read(&mut vfs, "/proc/40/other"), Err(Error::NotFound));
    assert_eq!(read(&mut vfs, "/proc/41/stat"), Err(Error::NotFound));
    assert_eq!(read(&mut vfs, "/proc/040/stat"), Err(Error::NotFound));

    assert_eq!(read(&mut vfs, "/proc/uptime").unwrap(), "100.00 165.00\n");
    assert_eq!(
        read(&mut vfs, "/proc/loadavg").unwrap(),
        "1.00 0.50 0.01 2/4 40\n"
    );
    let stat = read(&mut vfs, "/proc/stat").unwrap();
    assert!(stat.starts_with("cpu  3500 0 0 16500 0 0 0 0 0 0\ncpu0 2500 0 0 7500 "));
    assert!(stat.contains("\nbtime 1700000000\nprocesses 40\nprocs_running 2\n"));
    let memory = read(&mut vfs, "/proc/meminfo").unwrap();
    assert!(memory.starts_with("MemTotal:         262144 kB\nMemFree:          204800 kB\n"));
    assert!(memory.contains("\nSwapTotal:        131072 kB\nSwapFree:         102400 kB\n"));
    let swaps = read(&mut vfs, "/proc/swaps").unwrap();
    assert!(swaps.lines().nth(1).unwrap().starts_with("/user/.swap "));
    let processors = read(&mut vfs, "/proc/cpuinfo").unwrap();
    assert_eq!(processors.matches("model name\t: Atom N270\n").count(), 2);
    let system = read(&mut vfs, "/proc/sys/kernel/ostype").unwrap();
    assert_eq!(system, "HollowStar\n");

    let mut out = [0; 1024];
    let len = vfs.list("/proc", &mut out).unwrap();
    let list = str::from_utf8(&out[..len]).unwrap();
    assert!(list.contains("[DIR]  1/\n[DIR]  40/\n[DIR]  self/\n"));
    assert_eq!(vfs.stat("/proc/40"), Ok(Entry::DIR));
    assert_eq!(vfs.read("/proc/40/", 0, &mut out), Err(Error::IsDir));
    assert_eq!(
        (vfs.owner("/proc/self"), vfs.owner("/proc/1/stat")),
        (1000, 0)
    );
    let len = vfs.list("/proc/self", &mut out).unwrap();
    assert_eq!(str::from_utf8(&out[..len]).unwrap().lines().count(), 8);
    let len = vfs.list("/proc/40/task", &mut out).unwrap();
    assert_eq!(&out[..len], b"[DIR]  40/\n");
    assert_eq!(vfs.stat("/proc/40/task/40"), Ok(Entry::DIR));
    assert_eq!(read(&mut vfs, "/proc/self/task/40/comm").unwrap(), "bash\n");
    assert_eq!(read(&mut vfs, "/proc/40/task/1/comm"), Err(Error::NotFound));
    assert_eq!(vfs.list("/proc/41/task", &mut out), Err(Error::NotFound));
    assert_eq!(vfs.list("/proc/uptime", &mut out), Err(Error::NotDir));
}

#[test]
fn proc_names_programs_for_linux() {
    let mut vfs = Vfs::mount([const { None::<Ram> }; 4]);
    vfs.set_kernel(&MadeUp);
    let mut read = |reader: u32, path: &str| {
        vfs.set_reader(proc::Reader {
            pid: reader,
            user: 1000,
        });
        let mut out = [0; 4096];
        let len = vfs.read(path, 0, &mut out).unwrap();
        String::from_utf8(out[..len].to_vec()).unwrap()
    };
    // Our programs see at once that they are for Linux, and those for Linux the names from there.
    assert_eq!(read(40, "/proc/50/comm"), "linux-firefox-esr\n");
    assert_eq!(read(52, "/proc/50/comm"), "firefox-esr\n");
    assert_eq!(read(51, "/proc/self/comm"), "a-script-with-a\n");
    assert!(read(40, "/proc/50/stat").starts_with("50 (linux-firefox-esr) S "));
    assert!(read(52, "/proc/50/stat").starts_with("50 (firefox-esr) S "));
    assert_eq!(read(52, "/proc/40/comm"), "bash\n");
    // Nobody sees how `lin-compat` starts them.
    let lines = [
        (40, 50, "linux-firefox-esr\0--new\0"),
        (52, 50, "/usr/bin/firefox-esr\0--new\0"),
        (
            40,
            51,
            "linux-a-script-with-a-na\0/bin/a-script-with-a-name\0x\0",
        ),
        (52, 51, "/bin/sh\0/bin/a-script-with-a-name\0x\0"),
        (40, 52, "linux-bash\0-c\0ls\0"),
        (52, 52, "bash\0-c\0ls\0"),
    ];
    for (reader, pid, line) in lines {
        assert_eq!(read(reader, &format!("/proc/{pid}/cmdline")), line);
    }
}

/// Compares a file that changes bit by bit with the same changes in memory.
fn changes_bit_by_bit(fs: &mut dyn FileSystem, disk: &mut dyn Disk) {
    let free = fs.free_bytes(disk).unwrap();
    fs.write(disk, "old", &[9; 70_000]).unwrap();
    fs.remove(disk, "old").unwrap();
    fs.write(disk, "file", b"").unwrap();
    let mut wanted = Vec::new();
    let mut random = 1u32;
    let mut next = |most: usize| {
        random = random.wrapping_mul(1_103_515_245).wrapping_add(12345);
        (random >> 8) as usize % most
    };
    for step in 0..400 {
        // The end most of the time, and sizes around those of blocks.
        let offset = match step % 3 {
            0 => next(wanted.len() + 1),
            _ => wanted.len(),
        };
        let len = match step % 4 {
            0 => next(5),
            1 => 4096 - offset % 4096 + next(3) * 4096,
            2 => next(40_000),
            _ => next(4096),
        };
        let data = pattern(len, step);
        fs.modify(disk, "file", offset as u64, &data).unwrap();
        let end = wanted.len().max(offset + len);
        wanted.resize(end, 0);
        wanted[offset..offset + len].copy_from_slice(&data);
        if step % 50 == 49 {
            let len = next(wanted.len());
            wanted.truncate(len);
            fs.shorten(disk, "file", len as u64).unwrap();
        }
        if step % 7 == 0 {
            // In the way, so that the file cannot just grow where it is.
            fs.write(disk, &format!("other {step}"), &pattern(5000, step))
                .unwrap();
        }
        assert_eq!(fs.stat(disk, "file").unwrap().size, wanted.len() as u64);
        if step % 10 == 0 {
            assert!(
                content(fs, disk, "file").unwrap() == wanted,
                "after {step} steps"
            );
        }
    }
    let size = wanted.len() as u64;
    assert_eq!(fs.modify(disk, "file", size + 1, b"x"), Err(Error::BadName));
    assert_eq!(fs.modify(disk, "file", u64::MAX, b"x"), Err(Error::BadName));
    // Longer than it is: only what it does not need goes.
    fs.shorten(disk, "file", u64::MAX).unwrap();
    assert!(content(fs, disk, "file").unwrap() == wanted);
    let before = fs.free_bytes(disk).unwrap();
    fs.write(disk, "copy", &wanted).unwrap();
    assert_eq!(before - fs.free_bytes(disk).unwrap(), {
        let after = fs.free_bytes(disk).unwrap();
        fs.remove(disk, "file").unwrap();
        fs.free_bytes(disk).unwrap() - after
    });
    fs.remove(disk, "copy").unwrap();
    for step in (0..400).step_by(7) {
        assert!(content(fs, disk, &format!("other {step}")).unwrap() == pattern(5000, step));
        fs.remove(disk, &format!("other {step}")).unwrap();
    }
    assert!(free - fs.free_bytes(disk).unwrap() <= 8192);
    assert_eq!(
        fs.modify(disk, "file", 0, b"x"),
        Err(Error::NotFound),
        "a file that is not there"
    );
}

#[test]
fn deltafs_changes_files_bit_by_bit() {
    let mut disk = Ram::new(64);
    DeltaFs::format(&mut disk, ROLE_USER, "USER").unwrap();
    let mut fs = DeltaFs::mount(&mut disk).unwrap();
    changes_bit_by_bit(&mut fs, &mut disk);
    let memory = Box::leak(Box::new(Waiting::EMPTY));
    let mut fs = Grouped::new(DeltaFs::mount(&mut disk).unwrap(), memory);
    changes_bit_by_bit(&mut fs, &mut disk);
    fs.sync(&mut disk).unwrap();
    let mut fs = DeltaFs::mount(&mut disk).unwrap();
    changes_bit_by_bit(&mut fs, &mut disk);
}

#[test]
fn fat32_changes_files_bit_by_bit() {
    let mut disk = Ram::new(64);
    Fat32::format(&mut disk, "boot").unwrap();
    let mut fs = Fat32::mount(&mut disk).unwrap();
    changes_bit_by_bit(&mut fs, &mut disk);
    let mut fs = Fat32::mount(&mut disk).unwrap();
    changes_bit_by_bit(&mut fs, &mut disk);
}

/// Growing until the disk is full leaves what was written before, and no free space gets lost.
#[test]
fn growing_files_can_fill_the_disk() {
    fn fill(fs: &mut dyn FileSystem, disk: &mut dyn Disk) {
        let free = fs.free_bytes(disk).unwrap();
        fs.write(disk, "a", b"").unwrap();
        let part = pattern(1 << 20, 3);
        let mut size = 0;
        loop {
            match fs.modify(disk, "a", size, &part) {
                Ok(()) => size += part.len() as u64,
                Err(error) => break assert_eq!(error, Error::NoSpace),
            }
        }
        assert!(size + 3 * part.len() as u64 > free, "{size} of {free}");
        assert_eq!(fs.stat(disk, "a").unwrap().size, size);
        fs.shorten(disk, "a", u64::MAX).unwrap();
        let mut last = vec![0; part.len()];
        fs.read(disk, "a", size - part.len() as u64, &mut last)
            .unwrap();
        assert!(last == part);
        fs.remove(disk, "a").unwrap();
        assert!(free - fs.free_bytes(disk).unwrap() <= 4096);
    }
    let mut disk = Ram::new(40);
    DeltaFs::format(&mut disk, ROLE_USER, "USER").unwrap();
    fill(&mut DeltaFs::mount(&mut disk).unwrap(), &mut disk);
    let mut disk = Ram::new(40);
    Fat32::format(&mut disk, "boot").unwrap();
    fill(&mut Fat32::mount(&mut disk).unwrap(), &mut disk);
}

/// A disk that forgets the contents of files, so that it can be large. Only its beginning counts.
struct Large {
    ram: Ram,
    kept: u64,
}

impl Disk for Large {
    fn sectors(&self) -> u64 {
        self.ram.sectors
    }

    fn read(&mut self, lba: u64, data: &mut [u8]) -> Result<()> {
        match lba < self.kept {
            true => self.ram.read(lba, data),
            false => {
                data.fill(0);
                Ok(())
            }
        }
    }

    fn write(&mut self, lba: u64, data: &[u8]) -> Result<()> {
        match lba < self.kept {
            true => self.ram.write(lba, data),
            false => Ok(()),
        }
    }

    fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}

/// The bitmaps of files of more than about a gibibyte do not fit into one change.
#[test]
fn deltafs_has_files_of_gigabytes() {
    let mut disk = Large {
        ram: Ram::new(8 * 1024),
        kept: 0,
    };
    disk.kept = disk.sectors();
    DeltaFs::format(&mut disk, ROLE_USER, "USER").unwrap();
    let mut fs = DeltaFs::mount(&mut disk).unwrap();
    fs.write(&mut disk, "a", b"text").unwrap();
    // The journal, the bitmaps, the inodes and the root directory.
    disk.kept = (1 + 16 + 64 + 8192 + 16) * 8;
    let memory = Box::leak(Box::new(Waiting::EMPTY));
    let mut fs = Grouped::new(fs, memory);
    let free = fs.free_bytes(&mut disk).unwrap();
    let part = vec![1; 4 << 20];
    let grow = |fs: &mut Grouped, disk: &mut Large| {
        fs.write(disk, "big", b"").unwrap();
        for i in 0..700 {
            fs.modify(disk, "big", i * part.len() as u64, &part)
                .unwrap();
        }
        assert_eq!(fs.stat(disk, "big").unwrap().size, 2800 << 20);
        fs.sync(disk).unwrap();
    };
    grow(&mut fs, &mut disk);
    // Only the spare room goes.
    fs.shorten(&mut disk, "big", u64::MAX).unwrap();
    assert_eq!(fs.stat(&mut disk, "big").unwrap().size, 2800 << 20);
    fs.shorten(&mut disk, "big", (2800 << 20) - 1).unwrap();
    assert_eq!(fs.stat(&mut disk, "big").unwrap().size, (2800 << 20) - 1);
    fs.sync(&mut disk).unwrap();
    assert_eq!(free - fs.free_bytes(&mut disk).unwrap(), 2800 << 20);
    fs.shorten(&mut disk, "big", 5).unwrap();
    assert_eq!(fs.stat(&mut disk, "big").unwrap().size, 5);
    fs.sync(&mut disk).unwrap();
    assert_eq!(free - fs.free_bytes(&mut disk).unwrap(), 4096);
    grow(&mut fs, &mut disk);
    fs.write(&mut disk, "big", b"small").unwrap();
    fs.sync(&mut disk).unwrap();
    assert_eq!(free - fs.free_bytes(&mut disk).unwrap(), 4096);
    grow(&mut fs, &mut disk);
    fs.remove(&mut disk, "big").unwrap();
    fs.sync(&mut disk).unwrap();
    assert_eq!(fs.free_bytes(&mut disk).unwrap(), free);
}

/// Whatever is written when the power fails: a growing file has only what was written into it, and
/// no part of the disk belongs to two files.
#[test]
fn growing_files_survive_power_failures() {
    let mut disk = Ram::new(4);
    DeltaFs::format(&mut disk, ROLE_USER, "USER").unwrap();
    let mut fs = DeltaFs::mount(&mut disk).unwrap();
    let (old, new) = (pattern(9000, 1), pattern(60_000, 2));
    fs.write(&mut disk, "other", &old).unwrap();
    fs.write(&mut disk, "file", &new[..10_000]).unwrap();
    for power in 0.. {
        let mut disk = disk.clone();
        disk.power = Some(power);
        let mut broken = fs;
        let mut run = || -> Result<()> {
            for (i, part) in new.chunks(10_000).enumerate().skip(1) {
                broken.modify(&mut disk, "file", i as u64 * 10_000, part)?;
                broken.write(&mut disk, &format!("between {i}"), &old)?;
            }
            broken.shorten(&mut disk, "file", 30_000)
        };
        let done = run().is_ok();
        disk.power = None;
        let mut fs = DeltaFs::mount(&mut disk).unwrap();
        let file = content(&mut fs, &mut disk, "file").unwrap();
        assert!(file.len() >= 10_000 && file == new[..file.len()], "{power}");
        // A new file does not change the others.
        let free = fs.free_bytes(&mut disk).unwrap();
        fs.write(&mut disk, "c", &vec![5; free as usize / 3])
            .unwrap();
        assert!(content(&mut fs, &mut disk, "file").unwrap() == file);
        for name in names(&mut fs, &mut disk, "") {
            if name.starts_with("between") || name == "other" {
                assert!(content(&mut fs, &mut disk, &name).unwrap() == old);
            }
        }
        if done {
            assert_eq!(file.len(), 30_000);
            break;
        }
    }
}

#[test]
fn deltafs_auto_expands_with_v2_growth_groups() {
    // Format a live-sized 24 MiB volume, write a file, then grow the underlying partition to
    // 1024 MiB (crossing 7 x 128 MiB DeltaFS v2 growth groups) and remount.
    let mut disk = Ram::new(24);
    DeltaFs::format(&mut disk, ROLE_SYSTEM, "system").unwrap();
    let sample = pattern(50_000, 7);
    {
        let mut fs = DeltaFs::mount(&mut disk).unwrap();
        fs.write(&mut disk, "keep.bin", &sample).unwrap();
        assert!(fs.free_bytes(&mut disk).unwrap() < 24 << 20);
    }

    disk.sectors = 1024 * 2048;
    let mut fs = DeltaFs::mount(&mut disk).unwrap();
    let free = fs.free_bytes(&mut disk).unwrap();
    assert!(
        free > 990 << 20,
        "expected >990 MiB free after auto-expand, got {} MiB",
        free >> 20
    );
    assert_eq!(content(&mut fs, &mut disk, "keep.bin").unwrap(), sample);

    // Write additional data and verify a subsequent mount is a no-op that preserves all data.
    let extra = pattern(120_000, 11);
    fs.write(&mut disk, "after.bin", &extra).unwrap();
    let mut fs2 = DeltaFs::mount(&mut disk).unwrap();
    assert!(!fs2.expand(&mut disk).unwrap());
    assert_eq!(content(&mut fs2, &mut disk, "keep.bin").unwrap(), sample);
    assert_eq!(content(&mut fs2, &mut disk, "after.bin").unwrap(), extra);
}
