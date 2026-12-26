use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream};
use std::time::{Duration, Instant};

use delta_abi::errno;

use crate::ftp::{self, Ftp, Kind};
use crate::ntlm::{self, Login};
use crate::smb::{self, Smb};
use crate::{Address, Drive, Entry, Link, Network, Result};

#[test]
fn addresses() {
    let a = Address::parse("ftp://ola:pies@example.org:2121/files/music/", 21).unwrap();
    assert_eq!(
        (&*a.host, a.port, &*a.folder),
        ("example.org", 2121, "files/music")
    );
    assert_eq!((&*a.user, &*a.password), ("ola", "pies"));
    let a = Address::parse(r"\\nas\Public", 445).unwrap();
    assert_eq!((&*a.host, a.port, &*a.folder), ("nas", 445, "Public"));
    assert!(Address::parse("", 21).is_err());
    assert!(Address::parse("host:port", 21).is_err());
    assert!(Address::parse("host/a\r\nDELE b", 21).is_err());
}

#[test]
fn lines_of_ftp_lists() {
    let parse = ftp::parse_line;
    let line = "drwxr-xr-x    2 1000     1000         4096 Dec 16 15:00 My music\r";
    assert_eq!(parse(line), Some(("My music", Kind::Dir, 4096)));
    let line = "-rw-r--r-- 1 u 12345 Dec 16  2025  space.txt";
    assert_eq!(parse(line), Some((" space.txt", Kind::File, 12345)));
    let line = "-rw-r--r-- 1 u 100 5000000000 Dec 16 2025 zażółć.bin";
    assert_eq!(parse(line), Some(("zażółć.bin", Kind::File, 5_000_000_000)));
    let line = "lrwxrwxrwx 1 u g 7 Dec 16 15:00 bin -> usr/bin";
    assert_eq!(parse(line), Some(("bin", Kind::Link, 7)));
    let line = "12-16-26  03:00PM       <DIR>          Program Files";
    assert_eq!(parse(line), Some(("Program Files", Kind::Dir, 0)));
    let line = "12-16-26  03:00PM                 1234 a.txt";
    assert_eq!(parse(line), Some(("a.txt", Kind::File, 1234)));
    assert_eq!(parse("total 12"), None);
    assert_eq!(parse(""), None);
}

#[test]
fn passive_answers() {
    let port = ftp::passive_port;
    assert_eq!(
        port("227 Entering Passive Mode (10,0,2,2,195,80)."),
        Some(50000)
    );
    assert_eq!(port("227 =10,0,2,2,4,1"), Some(1025));
    assert_eq!(port("227 no"), None);
    assert_eq!(port("227 (1,2,3)"), None);
}

/// The example of MS-NLMP, 4.2.4.
#[test]
fn ntlm_version_2() {
    let hex = |text: &str| -> Vec<u8> {
        let digits = |i| u8::from_str_radix(&text[i..i + 2], 16).unwrap();
        (0..text.len()).step_by(2).map(digits).collect()
    };
    let key = ntlm::user_key("Domain", "User", "Password").unwrap();
    assert_eq!(key[..], hex("0c868a403bfd7a93a3001ef22ef02e3f"));
    let login = Login {
        user: "User",
        password: "Password",
        random: [0xaa; 8],
        date: 0,
    };
    let info =
        hex("02000c0044006f006d00610069006e0001000c005300650072007600650072000000000000000000");
    let challenge = [0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef];
    let (proof, _, session) = ntlm::prove(&key, &challenge, &login, &info[..36]);
    assert_eq!(proof[..], hex("68cd0ab851e51c96aabc927bebef6a1c"));
    assert_eq!(session[..], hex("8de40ccadbc14a82f15cb0ad0de95ca3"));
}

#[test]
fn damaged_lists_are_refused() {
    let mut list = [0xff; 100];
    assert!(smb::entries(&list, &mut |_, _| {}).is_err());
    list[..64].fill(0);
    assert!(smb::entries(&list[..60], &mut |_, _| {}).is_err());
}

struct Tcp(TcpStream);

impl Link for Tcp {
    fn send(&mut self, data: &[u8]) -> Result<()> {
        self.0.write_all(data).map_err(|_| errno::ECONNRESET)
    }
    fn receive(&mut self, out: &mut [u8]) -> Result<usize> {
        self.0.read(out).map_err(|error| match error.kind() {
            std::io::ErrorKind::WouldBlock => errno::EAGAIN,
            _ => errno::ECONNRESET,
        })
    }
    fn finish(&mut self) {
        let _ = self.0.shutdown(Shutdown::Write);
    }
}

struct Real(Instant);

impl Network for Real {
    type Link = Tcp;
    fn connect(&mut self, host: &str, port: u16) -> Result<Tcp> {
        let link = TcpStream::connect((host, port)).map_err(|_| errno::ECONNREFUSED)?;
        link.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        Ok(Tcp(link))
    }
    fn now(&self) -> u64 {
        self.0.elapsed().as_millis() as u64
    }
    fn date(&self) -> u64 {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        (now.unwrap().as_secs() + 11_644_473_600) * 10_000_000
    }
    fn random(&mut self, out: &mut [u8]) {
        let mut file = std::fs::File::open("/dev/urandom").unwrap();
        file.read_exact(out).unwrap();
    }
}

fn names(drive: &mut dyn Drive, path: &str) -> Vec<(String, Entry)> {
    let mut found = Vec::<(String, Entry)>::new();
    drive
        .list(path, &mut |name, entry| found.push((name.into(), entry)))
        .unwrap();
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found
}

/// Everything a drive can do, in an empty folder of a real server.
fn use_drive(drive: &mut dyn Drive) {
    drive.open().unwrap();
    assert!(names(drive, "").is_empty(), "the folder must be empty");
    drive.make_dir("Zażółć gęślą").unwrap();
    drive.make_dir("Zażółć gęślą").unwrap();
    assert!(drive.stat("Zażółć gęślą").unwrap().is_dir);
    assert_eq!(drive.stat("nothing"), Err(errno::ENOENT));

    drive.write("Zażółć gęślą/a b.txt", b"Hello").unwrap();
    let file = Entry {
        size: 5,
        is_dir: false,
    };
    assert_eq!(drive.stat("Zażółć gęślą/a b.txt"), Ok(file));
    let list = names(drive, "Zażółć gęślą");
    assert_eq!(list, [("a b.txt".into(), file)]);
    drive.write("Zażółć gęślą/a b.txt", b"").unwrap();
    assert_eq!(drive.stat("Zażółć gęślą/a b.txt").unwrap().size, 0);
    assert!(drive.remove("Zażółć gęślą").is_err());

    // A large file in parts, as Files copies it, with other questions in between.
    let part = 1 << 20;
    let data: Vec<u8> = (0..5 * part / 2).map(|i| (i * 7 / 5) as u8).collect();
    drive.create("large.bin", data.len() as u64).unwrap();
    for (i, block) in data.chunks(part).enumerate() {
        drive
            .write_at("large.bin", (i * part) as u64, block)
            .unwrap();
        names(drive, "");
    }
    assert_eq!(drive.stat("large.bin").unwrap().size, data.len() as u64);
    let mut read = Vec::new();
    let mut block = vec![0; part];
    loop {
        let count = drive
            .read("large.bin", read.len() as u64, &mut block)
            .unwrap();
        read.extend_from_slice(&block[..count]);
        drive.stat("Zażółć gęślą").unwrap();
        if count < part {
            break;
        }
    }
    assert!(read == data);
    let mut few = [0; 10];
    assert_eq!(drive.read("large.bin", 1_000_003, &mut few), Ok(10));
    assert_eq!(few, data[1_000_003..][..10]);
    assert!(drive.read("nothing", 0, &mut few).is_err());

    // A file that becomes longer, as programs write it.
    drive.write("grows.bin", &data[..100_000]).unwrap();
    for start in (100_000..data.len()).step_by(part) {
        let end = data.len().min(start + part);
        let result = drive.modify("grows.bin", start as u64, &data[start..end]);
        result.unwrap();
        names(drive, "");
    }
    drive.shorten("grows.bin", u64::MAX).unwrap();
    assert_eq!(drive.stat("grows.bin").unwrap().size, data.len() as u64);
    let mut whole = vec![0; data.len()];
    assert_eq!(drive.read("grows.bin", 0, &mut whole), Ok(data.len()));
    assert!(whole == data);
    // Only some servers can also change the middle of it.
    match drive.modify("grows.bin", 1000, b"new") {
        Ok(()) => {
            drive.shorten("grows.bin", 1005).unwrap();
            assert_eq!(drive.read("grows.bin", 995, &mut few), Ok(10));
            assert_eq!((&few[..5], &few[5..8]), (&data[995..1000], &b"new"[..]));
            assert_eq!(drive.stat("grows.bin").unwrap().size, 1005);
        }
        result => assert_eq!(result, Err(errno::EOPNOTSUPP)),
    }
    assert!(drive.modify("grows.bin", 1 << 40, b"x").is_err());
    drive.remove("grows.bin").unwrap();

    assert!(drive.rename("large.bin", "Zażółć gęślą").is_err());
    drive.rename("large.bin", "Zażółć gęślą/moved.bin").unwrap();
    assert_eq!(drive.stat("large.bin"), Err(errno::ENOENT));
    drive.close();
    assert_eq!(names(drive, "Zażółć gęślą").len(), 2);

    // More names than fit into one answer.
    drive.make_dir("many").unwrap();
    for i in 0..700 {
        drive
            .write(&format!("many/A file with a long name, number {i}"), b"x")
            .unwrap();
    }
    assert_eq!(names(drive, "many").len(), 700);
    for i in 0..700 {
        drive
            .remove(&format!("many/A file with a long name, number {i}"))
            .unwrap();
    }
    drive.remove("many").unwrap();
    drive.remove("Zażółć gęślą/moved.bin").unwrap();
    drive.remove("Zażółć gęślą/a b.txt").unwrap();
    drive.remove("Zażółć gęślą").unwrap();
    assert!(names(drive, "").is_empty());
}

/// `DELTA_FTP=user:password@host:port/folder cargo test -p netdrive -- --ignored ftp_server`
#[test]
#[ignore = "needs a server"]
fn ftp_server() {
    let address = Address::parse(&std::env::var("DELTA_FTP").unwrap(), ftp::PORT).unwrap();
    let mut memory = vec![0; ftp::LIST];
    let mut wrong = address.clone();
    wrong.password = crate::text::Text::new("wrong").unwrap();
    if std::env::var("DELTA_ANY_PASSWORD").is_err() {
        let mut drive = Ftp::new(Real(Instant::now()), wrong, &mut memory);
        assert_eq!(drive.open(), Err(errno::EACCES));
    }
    use_drive(&mut Ftp::new(Real(Instant::now()), address, &mut memory));
}

/// The same with `DELTA_SMB=user:password@host:port/share/folder`.
#[test]
#[ignore = "needs a server"]
fn smb_server() {
    let address = Address::parse(&std::env::var("DELTA_SMB").unwrap(), smb::PORT).unwrap();
    let mut memory = vec![0; smb::BUFFER];
    let mut wrong = address.clone();
    wrong.password = crate::text::Text::new("wrong").unwrap();
    let mut drive = Smb::new(Real(Instant::now()), wrong, &mut memory);
    assert_eq!(drive.open(), Err(errno::EACCES));
    let mut wrong = address.clone();
    wrong.folder = crate::text::Text::new("nothing").unwrap();
    let mut drive = Smb::new(Real(Instant::now()), wrong, &mut memory);
    assert_eq!(drive.open(), Err(errno::ENOENT));
    let mut drive = Smb::new(Real(Instant::now()), address, &mut memory);
    use_drive(&mut drive);
    let (size, free) = drive.space().unwrap();
    assert!(size >= free && free > 0);
}
