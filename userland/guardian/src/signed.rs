//! Who signed a driver, a package or an update, and whether the system trusts them.
//!
//! The signature is the last line of a text, `signature=<public key> <signature>`, and covers the
//! kind of text and all lines before it. Everything else is in the text as SHA-256 digests: the files
//! of a package in its manifest, those of a driver in its file `Signature`, those of an update in
//! `sums`. `tools/sign.py` makes signatures.

use core::fmt::{self, Write};

use libcrypto::ed25519;
use vfs_core::sha256;

use crate::Buffer;

/// Public keys of Hollow Star OS. Each private one stays on the computer that made it, so that one of
/// them can be lost, or stolen and taken off this list, without the other.
const SYSTEM: [&str; 2] = [
    "3164c567ce52e20fa047d4c44d04e9c8c062b61d1faee359adc7e6df4718729a",
    "f7ca2546abd20ddf6da84d24ac8ed84dda16fea2f7cae8e1eaa252dcfd591f23",
];
/// What only the system may change (`vfs_core::accounts::allowed`).
pub const FOLDER: &str = "/system/guardian";
/// Developer mode and the keys that the owner of the computer trusts, see [`Own`].
pub const OWN_KEYS: &str = "/system/guardian/keys";
/// In the bundle of a driver, next to `Info` and `exec`.
pub const DRIVER_SIGNATURE: &str = "Signature";
const MARK: &str = "signature=";

/// What is signed. A signature for one kind is none for another.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Driver,
    Package,
    Update,
    Catalog,
}

impl Kind {
    fn mark(self) -> &'static str {
        match self {
            Self::Driver => "Hollow Star OS driver\n",
            Self::Package => "Hollow Star OS package\n",
            Self::Update => "Hollow Star OS update\n",
            Self::Catalog => "Hollow Star OS catalog\n",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Author<'a> {
    /// Hollow Star OS.
    System,
    /// A key that the owner of this computer trusts, by its name.
    Own(&'a str),
    /// The signature is right, but nobody knows the key.
    Unknown(&'a str),
    /// There is no signature.
    Nobody,
    /// The signature is wrong, or something changed after it was made.
    Forged,
}

impl Author<'_> {
    pub fn is_trusted(self) -> bool {
        matches!(self, Self::System | Self::Own(_))
    }
}

/// The file [`OWN_KEYS`]: a line `developer=on`, and `key=<public key> <name>` for each key. They count
/// only while developer mode is on.
#[derive(Clone, Copy, Default)]
pub struct Own<'a>(pub &'a str);

impl<'a> Own<'a> {
    pub fn developer(self) -> bool {
        self.0.lines().any(|line| line.trim() == "developer=on")
    }

    /// Public keys with their names.
    pub fn keys(self) -> impl Iterator<Item = (&'a str, &'a str)> {
        self.0
            .lines()
            .filter_map(|line| line.trim().strip_prefix("key=")?.split_once(' '))
    }

    /// Writes the file with developer mode on or off.
    pub fn with_developer(self, on: bool, out: &mut impl Write) -> fmt::Result {
        writeln!(out, "developer={}", if on { "on" } else { "off" })?;
        self.copy("", out)
    }

    /// Writes the file with `key` under `name`, or without it.
    pub fn with(self, key: &str, name: Option<&str>, out: &mut impl Write) -> fmt::Result {
        writeln!(
            out,
            "developer={}",
            if self.developer() { "on" } else { "off" }
        )?;
        self.copy(key, out)?;
        name.map_or(Ok(()), |name| writeln!(out, "key={key} {name}"))
    }

    /// Writes all keys but one.
    fn copy(self, but: &str, out: &mut impl Write) -> fmt::Result {
        let mut keys = self.keys().filter(|(key, _)| *key != but);
        keys.try_for_each(|(key, name)| writeln!(out, "key={key} {name}"))
    }

    fn name(self, key: &str) -> Option<&'a str> {
        let mut keys = self.keys().filter(|_| self.developer());
        keys.find(|(known, _)| *known == key).map(|(_, name)| name)
    }
}

/// Whether `text` can be a public key: 64 hexadecimal digits, no capital letters.
pub fn is_key(text: &str) -> bool {
    sha256::parse_hex::<32>(text).is_some() && !text.bytes().any(|c| c.is_ascii_uppercase())
}

/// Whether `text` can be the name of a key.
pub fn is_name(text: &str) -> bool {
    (1..=40).contains(&text.chars().count()) && !text.chars().any(char::is_control)
}

/// What is signed, the public key and the signature.
type Parts<'a> = (&'a str, &'a str, [u8; ed25519::SIGNATURE]);

/// Splits `text`. `None` if there is no signature, an error if there is one that does not end it.
fn split(text: &str) -> Result<Option<Parts<'_>>, ()> {
    let start = match text.find("\nsignature=") {
        Some(end) => end + 1,
        None if text.starts_with(MARK) => return Err(()),
        None => return Ok(None),
    };
    let line = text[start + MARK.len()..].strip_suffix('\n').ok_or(())?;
    let (key, signature) = line.split_once(' ').ok_or(())?;
    if !is_key(key) || signature.len() != 128 || !signature.is_ascii() {
        return Err(());
    }
    let mut bytes = [0; 64];
    let (first, second) = signature.split_at(64);
    bytes[..32].copy_from_slice(&sha256::parse_hex::<32>(first).ok_or(())?);
    bytes[32..].copy_from_slice(&sha256::parse_hex::<32>(second).ok_or(())?);
    Ok(Some((&text[..start], key, bytes)))
}

/// Who signed `text`.
pub fn author<'a>(kind: Kind, text: &'a str, own: Own<'a>) -> Author<'a> {
    let (body, key, signature) = match split(text) {
        Ok(Some(parts)) => parts,
        Ok(None) => return Author::Nobody,
        Err(()) => return Author::Forged,
    };
    let message = [kind.mark().as_bytes(), body.as_bytes()];
    let right = sha256::parse_hex(key).is_some_and(|k| ed25519::verify(&k, &message, &signature));
    match own.name(key) {
        _ if !right => Author::Forged,
        _ if SYSTEM.contains(&key) => Author::System,
        Some(name) => Author::Own(name),
        None => Author::Unknown(key),
    }
}

/// Who signed the driver in the folder `bundle` (`<Name>.dkex`), with what its files contain.
/// `signature` is its [`DRIVER_SIGNATURE`], empty if it has none.
pub fn driver<'a>(
    signature: &'a str,
    bundle: &str,
    info: &[u8],
    program: &[u8],
    own: Own<'a>,
) -> Author<'a> {
    if signature.is_empty() {
        return Author::Nobody;
    }
    let mut expected = Buffer::<512>::default();
    let mut written = writeln!(expected, "driver={bundle}");
    for (name, data) in [("Info", info), ("exec", program)] {
        written = written.and_then(|()| {
            write!(expected, "file={} ", data.len())?;
            let digest = sha256::digest(data);
            digest
                .iter()
                .try_for_each(|byte| write!(expected, "{byte:02x}"))?;
            writeln!(expected, " {name}")
        });
    }
    let same = match split(signature) {
        Ok(Some((body, _, _))) => written.is_ok() && body == expected.as_str(),
        Ok(None) => return Author::Nobody,
        Err(()) => false,
    };
    match same {
        true => author(Kind::Driver, signature, own),
        false => Author::Forged,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The key of the first example in RFC 8032, whose private part everybody knows.
    const EXAMPLE: &str = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a";
    const OWN: &str = "developer=on\n\
        key=d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a Ann\n";
    const PACKAGE: &str = "name=example\nversion=1\n\
        signature=d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a \
        2435f77af6f95b2cd63ff0f17b0058018e47780b1abd137ade13bb3c76cb1ad3\
        91015b9a2ab636fc0ee99724c514cc57b0427badcd11fa2ff227f47c5f68a60a\n";
    const DRIVER: &str = "driver=Edu.dkex\n\
        file=25 3b9c5b0ac8c4cc842186961e706e6e6927242d2c28e8da8c239ca49e9c09d998 Info\n\
        file=12 45097f6a663c462c74713f58fec5812b00cf94d8a89672da8ea431f006944066 exec\n\
        signature=d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a \
        5df776cabae646c7e013e62f1450e4b29ac238c0ecd611d02279a26cca35f00e\
        84d4d03379dfd836013da1aad22450bcca37106f7623566e243913f7cd2ea80a\n";
    /// The same text as in [`PACKAGE`], signed with both private keys of the system.
    const OFFICIAL: [&str; 2] = [
        "name=example\nversion=1\n\
        signature=3164c567ce52e20fa047d4c44d04e9c8c062b61d1faee359adc7e6df4718729a \
        7f74a75172f1801a2ec57edeb05f8ae3d83ef80d45aa6a471e2ffa167927ba16\
        0645e641213f9c453c3c18e95139efb184587e803e79cbaf115be9f876acb207\n",
        "name=example\nversion=1\n\
        signature=f7ca2546abd20ddf6da84d24ac8ed84dda16fea2f7cae8e1eaa252dcfd591f23 \
        567fba87d5015ff38c3d062be840beffdac180698689bc5ac6019c49da21936b\
        18c093edf93d10583c03daa7d6462bbfd969e92d0e1399ce867a7eac5ef7d902\n",
    ];

    fn package(text: &str) -> Author<'_> {
        author(Kind::Package, text, Own(OWN))
    }

    #[test]
    fn knows_the_keys_of_the_system() {
        for text in OFFICIAL {
            assert_eq!(package(text), Author::System);
            assert_eq!(author(Kind::Package, text, Own("")), Author::System);
            assert_eq!(package(&text.replace("=1\n", "=2\n")), Author::Forged);
        }
        // Nobody becomes the system by using its name.
        let own = format!("developer=on\nkey={EXAMPLE} Hollow Star OS\n");
        assert!(!matches!(
            author(Kind::Package, PACKAGE, Own(&own)),
            Author::System
        ));
    }

    #[test]
    fn own_keys_count_in_developer_mode() {
        assert_eq!(package(PACKAGE), Author::Own("Ann"));
        let off = OWN.replace("on\n", "off\n");
        let unknown = author(Kind::Package, PACKAGE, Own(&off));
        assert_eq!(unknown, Author::Unknown(EXAMPLE));
        assert!(!unknown.is_trusted());
        assert_eq!(
            author(Kind::Package, PACKAGE, Own("")),
            Author::Unknown(EXAMPLE)
        );
    }

    #[test]
    fn notices_every_change() {
        // Another kind of text with the same words.
        assert_eq!(author(Kind::Update, PACKAGE, Own(OWN)), Author::Forged);
        for i in 0..PACKAGE.len() {
            let mut bytes = PACKAGE.as_bytes().to_vec();
            bytes[i] ^= 1;
            let changed = String::from_utf8(bytes).unwrap();
            let found = package(&changed);
            assert!(!found.is_trusted(), "byte {i}: {found:?}");
        }
        for end in 0..PACKAGE.len() {
            assert!(!package(&PACKAGE[..end]).is_trusted(), "{end} bytes");
        }
    }

    #[test]
    fn nothing_follows_a_signature() {
        for more in ["file=1 00 /system/bin/x\n", "\n", " ", PACKAGE] {
            assert_eq!(package(&format!("{PACKAGE}{more}")), Author::Forged);
        }
        assert_eq!(package("name=example\nversion=1\n"), Author::Nobody);
        assert_eq!(package(""), Author::Nobody);
        assert_eq!(package("name=a\nsignature=\n"), Author::Forged);
        assert_eq!(
            package("signature=x y\nname=a\nsignature=x y\n"),
            Author::Forged
        );
    }

    #[test]
    fn drivers_are_what_was_signed() {
        const INFO: &[u8] = b"name=Edu\nmatch=1234:11e8\n";
        const PROGRAM: &[u8] = b"\x7fELF program";
        let of = |text, bundle, info, program| driver(text, bundle, info, program, Own(OWN));
        assert_eq!(of(DRIVER, "Edu.dkex", INFO, PROGRAM), Author::Own("Ann"));
        assert_eq!(of(DRIVER, "Other.dkex", INFO, PROGRAM), Author::Forged);
        assert_eq!(of(DRIVER, "Edu.dkex", b"match=*", PROGRAM), Author::Forged);
        assert_eq!(
            of(DRIVER, "Edu.dkex", INFO, b"\x7fELF Program"),
            Author::Forged
        );
        assert_eq!(of("", "Edu.dkex", INFO, PROGRAM), Author::Nobody);
        // The signature of a package is none for a driver.
        assert_eq!(of(PACKAGE, "Edu.dkex", INFO, PROGRAM), Author::Forged);
    }

    #[test]
    fn reads_public_keys() {
        assert!(is_key(EXAMPLE));
        assert!(SYSTEM.iter().all(|key| is_key(key)));
        assert!(!is_key(&EXAMPLE.to_uppercase()));
        assert!(!is_key(&EXAMPLE[1..]));
        let own = Own("key=1 a\nkey=broken\n key=2 b c\n");
        assert_eq!(own.keys().collect::<Vec<_>>(), [("1", "a"), ("2", "b c")]);
        assert!(!own.developer());
    }

    #[test]
    fn changes_the_keys_of_the_owner() {
        let mut text = String::new();
        Own("").with(EXAMPLE, Some("Ann"), &mut text).unwrap();
        // A key alone does not turn on developer mode.
        assert_eq!(
            author(Kind::Package, PACKAGE, Own(&text)),
            Author::Unknown(EXAMPLE)
        );
        let mut on = String::new();
        Own(&text).with_developer(true, &mut on).unwrap();
        assert_eq!(on, OWN);
        let mut renamed = String::new();
        Own(&on)
            .with(EXAMPLE, Some("Bob B."), &mut renamed)
            .unwrap();
        assert_eq!(
            author(Kind::Package, PACKAGE, Own(&renamed)),
            Author::Own("Bob B.")
        );
        let mut gone = String::new();
        Own(&renamed).with(EXAMPLE, None, &mut gone).unwrap();
        assert_eq!(gone, "developer=on\n");
        assert!(is_name("Bob B.") && !is_name("") && !is_name("a\nkey=b"));
    }
}
