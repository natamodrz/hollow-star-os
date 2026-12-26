use std::string::{String, ToString};
use std::vec::Vec;
use std::{format, vec};

use crate::tar::{Archive, Kind};
use crate::{Error, Reader, Source};

// Made by tests/make.py.
const GZIP: &[u8] = include_bytes!("../tests/sample.tar.gz");
const XZ: &[u8] = include_bytes!("../tests/sample.tar.xz");

/// Gives a few bytes at a time.
struct Parts<'a>(&'a [u8], usize);

impl Source for Parts<'_> {
    fn read(&mut self, out: &mut [u8]) -> Result<usize, isize> {
        let len = out.len().min(self.0.len()).min(self.1);
        out[..len].copy_from_slice(&self.0[..len]);
        self.0 = &self.0[len..];
        Ok(len)
    }
}

fn reader(data: &[u8], part: usize) -> Result<Reader<Parts<'_>, Vec<u8>>, Error> {
    Reader::new(Parts(data, part), |bytes| Some(vec![0; bytes]))
}

fn unpack(data: &[u8], part: usize) -> Result<Vec<u8>, Error> {
    let mut reader = reader(data, part)?;
    let (mut out, mut buffer) = (Vec::new(), [0; 7777]);
    loop {
        match reader.read(&mut buffer)? {
            0 => return Ok(out),
            len => out.extend(&buffer[..len]),
        }
    }
}

/// As in tests/make.py.
fn mixed(length: usize) -> Vec<u8> {
    let words: [&[u8]; 7] = [
        b"star",
        b"kernel ",
        b"delta",
        b"\n",
        b"a",
        b"server of files ",
        &[0; 8],
    ];
    let (mut out, mut number) = (Vec::new(), 1u64);
    while out.len() < length {
        number = (number * 1_103_515_245 + 12345) & 0x7FFF_FFFF;
        out.extend(words[(number >> 16) as usize % 7]);
        if number >> 8 & 31 == 0 {
            out.push((number >> 16) as u8);
        }
    }
    out.truncate(length);
    out
}

fn check_archive(data: &[u8], part: usize) {
    let mut archive = Archive::new(reader(data, part).unwrap());
    let mut found: Vec<(Kind, String, String, Vec<u8>)> = Vec::new();
    while let Some(member) = archive.next_member().unwrap() {
        let mut contents = vec![0; member.size as usize];
        let mut done = 0;
        // The last one is only half read, which the archive has to deal with.
        while done < contents.len().min(200_000) {
            done += archive.read(&mut contents[done..]).unwrap();
        }
        contents.truncate(done);
        let text = |name: &crate::tar::Name| name.as_str().unwrap().to_string();
        found.push((
            member.kind,
            text(&member.name),
            text(&member.target),
            contents,
        ));
    }
    let names: Vec<_> = found.iter().map(|f| (f.0, f.1.as_str())).collect();
    let long = format!("./{}zażółć", "folder/".repeat(30));
    assert_eq!(
        names,
        [
            (Kind::Folder, names[0].1),
            (Kind::File, "./etc/issue"),
            (Kind::File, "./empty"),
            (Kind::Link, "./etc/link"),
            (Kind::SameFile, "./etc/same"),
            (Kind::Other, "./dev/zero"),
            (Kind::File, &long),
            (Kind::File, "./mixed"),
        ]
    );
    assert_eq!(names[0].1.trim_end_matches('/'), "./etc");
    assert_eq!(found[1].3, b"Hollow Star\n");
    assert_eq!(found[2].3, b"");
    assert_eq!(found[3].2, format!("../{}target", "long/".repeat(30)));
    assert_eq!(found[4].2, "./etc/issue");
    assert_eq!(found[6].3, mixed(1000));
    assert_eq!(found[7].3, mixed(300_000)[..found[7].3.len()]);
}

#[test]
fn reads_archives() {
    for part in [1, 13, 1 << 20] {
        check_archive(GZIP, part);
        check_archive(XZ, part);
    }
    check_archive(&unpack(GZIP, 4096).unwrap(), 100);
}

#[test]
fn reads_other_kinds_of_xz() {
    let read = |data: &[u8]| unpack(data, 1000).unwrap();
    assert_eq!(read(include_bytes!("../tests/crc32.xz")), b"");
    assert_eq!(read(include_bytes!("../tests/sha256.xz")), mixed(70_000));
    let all: Vec<u8> = (0..512).map(|i| i as u8).collect();
    assert_eq!(read(include_bytes!("../tests/stored.xz")), all);
}

#[test]
fn notices_damage() {
    for data in [GZIP, XZ, include_bytes!("../tests/sha256.xz").as_slice()] {
        let good = unpack(data, 4096).unwrap();
        // Behind the last block xz has only a list, which is not read.
        let end = data.len() - 64;
        for place in (12..end).step_by(end / 60) {
            let mut wrong = data.to_vec();
            wrong[place] ^= 0x10;
            assert_ne!(unpack(&wrong, 4096).as_ref(), Ok(&good), "byte {place}");
            assert!(unpack(&data[..place], 4096).is_err(), "up to {place}");
        }
    }
    assert_eq!(unpack(b"\x28\xB5\x2F\xFD....", 9), Err(Error::Unknown));
    let refused = Reader::new(Parts(XZ, 99), |_| None::<Vec<u8>>);
    assert_eq!(refused.err(), Some(Error::Memory));
}

/// `ARCHIVE=<file> cargo test -p libunpack --release -- --ignored --nocapture`
#[test]
#[ignore = "needs an archive"]
fn unpacks_a_real_archive() {
    let data = std::fs::read(std::env::var("ARCHIVE").unwrap()).unwrap();
    let start = std::time::Instant::now();
    let mut archive = Archive::new(reader(&data, 1 << 20).unwrap());
    let (mut files, mut bytes, mut buffer) = (0, 0, vec![0; 1 << 20]);
    let mut sum = vfs_core::sha256::Sha256::new();
    while let Some(member) = archive.next_member().unwrap() {
        files += 1;
        sum.update(member.name.as_str().unwrap().as_bytes());
        loop {
            match archive.read(&mut buffer).unwrap() {
                0 => break,
                len => {
                    bytes += len;
                    sum.update(&buffer[..len]);
                }
            }
        }
    }
    let sum: String = sum.finish().iter().map(|b| format!("{b:02x}")).collect();
    std::println!("{files} files, {bytes} bytes, {sum}, {:?}", start.elapsed());
}
