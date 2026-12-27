//! Accounts of the people who use the computer, kept in `/user/accounts`.
//!
//! One line per account: `name:admin|user:salt:hash:method`. The salt is 32 hexadecimal digits and
//! the hash 64. All three are empty when the account has no password. Lines from before 0.7.187 have
//! no method and a hash that is quick to compute; they get a new one when the password is typed.
//! Only the system reads the file. Programs get [`LIST`], without salts and hashes.
//!
//! After logging in, `/user/...` means
//! the folder `/user/<name>/...` of the account, except for the names in [`SHARED`], which all
//! accounts share, and the folders of the accounts themselves.

use crate::sha256::{Sha256, parse_hex};

/// The longest path of a request, with the name of an account in front.
pub const PLACE_BYTES: usize = 256 + 32;
/// The file with the accounts, outside the folders of the accounts.
pub const FILE: &str = "/user/accounts";
/// The accounts for programs: the lines of [`FILE`] with [`SECRET`] in place of salt, hash and method,
/// and `?` for a damaged line.
pub const LIST: &str = "/proc/accounts";
/// Salt of an account whose password only the file server can check.
const SECRET: &str = "*";
/// The swap file, which only the system may open.
pub const SWAP: &str = "/user/.swap";
/// Names in `/user` that are the same for all accounts: programs, packages, fonts and sounds that
/// were added, commands, the folder of the computer that runs a virtual machine (`drv-host`),
/// systems for programs made for Linux, downloads of updates, temporary files and the swap file.
pub const SHARED: [&str; 13] = [
    ".swap",
    "accounts",
    "apps",
    "bin",
    "Fonts",
    "linux",
    "linux-systems",
    "Mac",
    "packages",
    "run",
    "sounds",
    "tmp",
    "update",
];
/// Those of them that only the system may open. Programs do not see them in `/user` either.
const HIDDEN: [&str; 2] = [".swap", "accounts"];
/// Longest name of an account.
pub const NAME_MAX: usize = 16;
/// Most accounts.
pub const MAX: usize = 16;
/// Longest password.
pub const PASSWORD_MAX: usize = 64;
/// Times the old hash is computed again.
const ROUNDS: u32 = 2000;
/// The hash of new passwords: Argon2id (RFC 9106) with [`SLOW_KIB`] of memory, which is filled
/// [`SLOW_PASSES`] times. OWASP recommends these numbers where memory is short.
const METHOD: &str = "argon2id,m=7168,t=5,p=1";
pub const SLOW_KIB: usize = 7168;
pub const SLOW_PASSES: u32 = 5;

pub type Salt = [u8; 16];
pub type Hash = [u8; 32];
/// Computes the slow hash of a password ([`METHOD`]). `None` if it is not known yet: then nothing
/// is changed, the answer is `Later`, and the same request is made again when it is.
pub type Slow<'a> = &'a mut dyn FnMut(&Salt, &str) -> Option<Hash>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Account<'a> {
    pub name: &'a str,
    pub admin: bool,
    salt: &'a str,
    hash: &'a str,
    /// [`METHOD`], or nothing for an old hash.
    method: &'a str,
}

impl<'a> Account<'a> {
    /// Reads one line of the file.
    pub fn parse(line: &'a str) -> Option<Self> {
        let mut parts = line.trim().split(':');
        let name = parts.next().filter(|name| valid_name(name))?;
        let admin = match parts.next()? {
            "admin" => true,
            "user" => false,
            _ => return None,
        };
        let salt = parts.next().unwrap_or("");
        let hash = parts.next().unwrap_or("");
        let method = parts.next().unwrap_or("");
        let shape = match (salt, hash) {
            ("" | SECRET, "") => method.is_empty(),
            _ => {
                let salt = parse_hex(salt).map(|_: Salt| ());
                let hash = parse_hex(hash).map(|_: Hash| ());
                salt.and(hash).is_some() && matches!(method, "" | METHOD)
            }
        };
        shape.then_some(Self {
            name,
            admin,
            salt,
            hash,
            method,
        })
    }

    pub fn has_password(&self) -> bool {
        !self.salt.is_empty()
    }

    /// Whether `password` opens the account. Without a password, only an empty one does. `None`:
    /// later (see [`Slow`]).
    pub fn check(&self, password: &str, slow: Slow) -> Option<bool> {
        if !self.has_password() {
            return Some(password.is_empty());
        }
        let expected: Option<Hash> = parse_hex(self.hash);
        let (Some(expected), true) = (expected, password.len() <= PASSWORD_MAX) else {
            return Some(false);
        };
        let found = match self.method {
            METHOD => slow(&parse_hex(self.salt)?, password)?,
            _ => old_hash(self.salt, password),
        };
        // Compared in full, so that the time says nothing about the first wrong byte.
        let differences = expected.iter().zip(found);
        Some(differences.fold(0, |all, (a, b)| all | (a ^ b)) == 0)
    }

    /// Whether the hash of the password is one from before 0.7.187.
    pub fn is_old(&self) -> bool {
        !self.hash.is_empty() && self.method.is_empty()
    }

    /// The line with a new hash of `password`, which must be the right one. `None`: later.
    pub fn renewed(&self, password: &str, slow: Slow) -> Option<Line> {
        let salt = parse_hex(self.salt)?;
        let mut line = Line::start(self.name, self.admin);
        line.push_password(&salt, &slow(&salt, password)?);
        Some(line)
    }

    /// The line for [`LIST`].
    pub fn public(&self) -> Line {
        let mut line = Line::start(self.name, self.admin);
        if self.has_password() {
            line.push(SECRET.as_bytes());
        }
        line.push(b":");
        line
    }
}

/// Names in `/user` that all accounts share and that programs see.
pub fn shared<'a>() -> impl Iterator<Item = &'a str> {
    SHARED.into_iter().filter(|name| !HIDDEN.contains(name))
}

/// All accounts of the file, in its order.
pub fn all(text: &str) -> impl Iterator<Item = Account<'_>> {
    text.lines().filter_map(Account::parse).take(MAX)
}

pub fn find<'a>(text: &'a str, name: &str) -> Option<Account<'a>> {
    all(text).find(|account| account.name == name)
}

/// The head administrator: the administrator whose account was made first. Accounts keep their place
/// in the file. Only this one opens the kernel console, so other administrators may not change it.
pub fn head(text: &str) -> Option<Account<'_>> {
    all(text).find(|account| account.admin)
}

/// Whether `name` and `password` open the kernel console. `system`: a program of the system asks
/// (the serial port), which may use it as long as there are no accounts, with an empty `name`.
pub fn opens_console(
    text: &str,
    system: bool,
    name: &str,
    password: &str,
    slow: Slow,
) -> Result<(), ConsoleRefusal> {
    if name.is_empty() {
        // A damaged file is not the same as none.
        return match system && text.trim().is_empty() {
            true => Ok(()),
            false => Err(ConsoleRefusal::NeedsName),
        };
    }
    let head = head(text).filter(|head| head.name == name);
    match head {
        Some(head) if !head.has_password() => Err(ConsoleRefusal::NoPassword),
        Some(head) => match head.check(password, slow) {
            Some(true) => Ok(()),
            Some(false) => Err(ConsoleRefusal::Wrong),
            None => Err(ConsoleRefusal::Later),
        },
        None => Err(ConsoleRefusal::Wrong),
    }
}

/// Why the kernel console stays closed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ConsoleRefusal {
    NeedsName,
    /// The head administrator has no password, so anybody could come in.
    NoPassword,
    /// The name is not the one of the head administrator, or the password is wrong.
    Wrong,
    /// See [`Slow`].
    Later,
}

impl ConsoleRefusal {
    pub const fn errno(self) -> isize {
        match self {
            Self::NeedsName => -2,
            Self::NoPassword => -1,
            Self::Wrong => -13,
            Self::Later => -11,
        }
    }
}

/// Makes guessing a password slow: after the third wrong one in a row, each
/// makes everybody wait twice as long, up to a minute.
#[derive(Clone, Copy, Default)]
pub struct Guard {
    wrong: u32,
    until: u64,
}

impl Guard {
    /// Milliseconds until the next try is allowed.
    pub fn wait(&self, now: u64) -> u64 {
        self.until.saturating_sub(now)
    }

    pub fn tried(&mut self, now: u64, right: bool) {
        if right {
            *self = Self::default();
            return;
        }
        self.wrong += 1;
        if self.wrong >= 3 {
            self.until = now + (2_000 << (self.wrong - 3).min(5)).min(60_000);
        }
    }
}

/// Small letters, digits, `-` and `_`, starting with a letter, and not a name that all accounts
/// share.
pub fn valid_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    let first = bytes.next().is_some_and(|b| b.is_ascii_lowercase());
    let rest =
        bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_');
    first && rest && name.len() <= NAME_MAX && !SHARED.contains(&name) && name != "config"
}

/// Hash of a password from before 0.7.187: SHA-256, computed again [`ROUNDS`] times.
fn old_hash(salt: &str, password: &str) -> [u8; 32] {
    let mut sum = Sha256::new();
    sum.update(salt.as_bytes());
    sum.update(password.as_bytes());
    let mut digest = sum.finish();
    for _ in 0..ROUNDS {
        let mut sum = Sha256::new();
        sum.update(&digest);
        sum.update(salt.as_bytes());
        sum.update(password.as_bytes());
        digest = sum.finish();
    }
    digest
}

/// Line of the file without its end. `seed` makes the salt, so it should differ every time. `None`:
/// later (see [`Slow`]).
pub fn line(name: &str, admin: bool, password: &str, seed: u64, slow: Slow) -> Option<Line> {
    let mut line = Line::start(name, admin);
    if !password.is_empty() {
        let mut sum = Sha256::new();
        sum.update(&seed.to_le_bytes());
        sum.update(name.as_bytes());
        let mut salt = [0; 16];
        salt.copy_from_slice(&sum.finish()[..16]);
        line.push_password(&salt, &slow(&salt, password)?);
    }
    Some(line)
}

/// The file with one account changed: `new` replaces the line of its name, or is added. `None`
/// removes the account `name`.
pub fn change(text: &str, name: &str, new: Option<&Line>, out: &mut [u8]) -> usize {
    let mut len = 0;
    let mut put = |bytes: &[u8]| {
        let end = (len + bytes.len()).min(out.len());
        out[len..end].copy_from_slice(&bytes[..end - len]);
        len = end;
    };
    let mut replaced = false;
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        if Account::parse(line).is_some_and(|account| account.name == name) {
            if let Some(new) = new.filter(|_| !replaced) {
                put(new.as_bytes());
                put(b"\n");
            }
            replaced = true;
        } else {
            put(line.as_bytes());
            put(b"\n");
        }
    }
    if let Some(new) = new.filter(|_| !replaced) {
        put(new.as_bytes());
        put(b"\n");
    }
    len
}

const LINE_MAX: usize = NAME_MAX + 8 + 32 + 1 + 64 + 1 + METHOD.len();

/// One line of the file.
#[derive(Clone, Copy)]
pub struct Line {
    bytes: [u8; LINE_MAX],
    len: usize,
}

impl Line {
    /// The name and kind of an account.
    fn start(name: &str, admin: bool) -> Self {
        let mut line = Self {
            bytes: [0; LINE_MAX],
            len: 0,
        };
        line.push(name.as_bytes());
        line.push(if admin { b":admin:" } else { b":user:" });
        line
    }

    fn push_password(&mut self, salt: &Salt, hash: &Hash) {
        self.push_hex(salt);
        self.push(b":");
        self.push_hex(hash);
        self.push(b":");
        self.push(METHOD.as_bytes());
    }

    fn push_hex(&mut self, bytes: &[u8]) {
        const DIGITS: &[u8; 16] = b"0123456789abcdef";
        for byte in bytes {
            let digits = [byte >> 4, byte & 15].map(|digit| DIGITS[usize::from(digit)]);
            self.push(&digits);
        }
    }

    fn push(&mut self, bytes: &[u8]) {
        let end = (self.len + bytes.len()).min(self.bytes.len());
        self.bytes[self.len..end].copy_from_slice(&bytes[..end - self.len]);
        self.len = end;
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }

    pub fn as_str(&self) -> &str {
        core::str::from_utf8(self.as_bytes()).unwrap_or("")
    }
}

/// Names of the accounts, which the file server keeps to find their folders.
#[derive(Clone, Copy, Default)]
pub struct Names {
    names: [([u8; NAME_MAX], u8); MAX],
    count: usize,
}

impl Names {
    pub fn read(text: &str) -> Self {
        let mut names = Self::default();
        for account in all(text) {
            let slot = &mut names.names[names.count];
            slot.0[..account.name.len()].copy_from_slice(account.name.as_bytes());
            slot.1 = account.name.len() as u8;
            names.count += 1;
        }
        names
    }

    pub fn iter(&self) -> impl Iterator<Item = &str> {
        let names = self.names[..self.count].iter();
        names.map(|(bytes, len)| core::str::from_utf8(&bytes[..usize::from(*len)]).unwrap_or(""))
    }

    pub fn contains(&self, name: &str) -> bool {
        self.iter().any(|n| n == name)
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }
}

/// The account that is logged in.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Session {
    name: [u8; NAME_MAX],
    len: u8,
    pub admin: bool,
}

impl Session {
    pub fn new(name: &str, admin: bool) -> Option<Self> {
        if !valid_name(name) {
            return None;
        }
        let mut session = Self {
            admin,
            len: name.len() as u8,
            ..Self::default()
        };
        session.name[..name.len()].copy_from_slice(name.as_bytes());
        Some(session)
    }

    pub fn name(&self) -> &str {
        core::str::from_utf8(&self.name[..usize::from(self.len)]).unwrap_or("")
    }
}

/// Where `rest`, a path inside `/user` without its leading `/`, is for the account `session`:
/// `<name>/rest`, or `rest` itself for shared names and folders of accounts.
pub fn place<'a>(
    session: Option<&Session>,
    names: &Names,
    rest: &'a str,
    buffer: &'a mut [u8; PLACE_BYTES],
) -> &'a str {
    let Some(session) = session else {
        return rest;
    };
    let first = rest.split('/').next().unwrap_or("");
    if SHARED.contains(&first) || names.contains(first) {
        return rest;
    }
    let name = session.name().as_bytes();
    let tail = rest.as_bytes();
    let len = name.len() + usize::from(!tail.is_empty()) + tail.len();
    if len > buffer.len() {
        return rest;
    }
    buffer[..name.len()].copy_from_slice(name);
    if !tail.is_empty() {
        buffer[name.len()] = b'/';
        buffer[name.len() + 1..len].copy_from_slice(tail);
    }
    core::str::from_utf8(&buffer[..len]).unwrap_or(rest)
}

/// A change of the accounts that a program asks the file server for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Change<'a> {
    /// A new account. The first one of all must be an administrator.
    Add { admin: bool, password: &'a str },
    /// Removes the account. Its folder goes to the Trash of the one who removes it.
    Remove,
    /// A new password. The account itself must give the old one; an administrator may set the
    /// password of others without it.
    Password { old: &'a str, new: &'a str },
    /// Makes the account an administrator or a plain user.
    Kind { admin: bool },
}

/// Numbers of the changes in `MSG_VFS_ACCOUNT` (low byte of `offset`).
pub const ADD: u64 = 1;
pub const REMOVE: u64 = 2;
pub const PASSWORD: u64 = 3;
pub const KIND: u64 = 4;
/// Bit of `offset` in `MSG_VFS_ACCOUNT`: the account is an administrator.
pub const ADMIN: u64 = 1 << 8;

impl<'a> Change<'a> {
    /// Reads a request: `offset` has the number and [`ADMIN`], `secret` the password, or the old
    /// and the new one separated by a zero byte.
    pub fn read(offset: u64, secret: &'a str) -> Option<Self> {
        let admin = offset & ADMIN != 0;
        Some(match offset & 0xFF {
            ADD => Self::Add {
                admin,
                password: secret,
            },
            REMOVE => Self::Remove,
            PASSWORD => {
                let (old, new) = secret.split_once('\0').unwrap_or(("", secret));
                Self::Password { old, new }
            }
            KIND => Self::Kind { admin },
            _ => return None,
        })
    }

    /// The opposite of [`Change::read`]: `offset`, and the secret written into `out`.
    pub fn write(&self, out: &mut [u8]) -> (u64, usize) {
        let mut len = 0;
        let mut put = |bytes: &[u8]| {
            let end = (len + bytes.len()).min(out.len());
            out[len..end].copy_from_slice(&bytes[..end - len]);
            len = end;
        };
        let offset = match *self {
            Self::Add { admin, password } => {
                put(password.as_bytes());
                ADD | if admin { ADMIN } else { 0 }
            }
            Self::Remove => REMOVE,
            Self::Password { old, new } => {
                put(old.as_bytes());
                put(b"\0");
                put(new.as_bytes());
                PASSWORD
            }
            Self::Kind { admin } => KIND | if admin { ADMIN } else { 0 },
        };
        (offset, len)
    }
}

/// Why a change was refused.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refusal {
    /// Only administrators may do it.
    NotAllowed,
    /// The old password was wrong.
    WrongPassword,
    Exists,
    NotFound,
    BadName,
    TooLong,
    /// Nobody else changes the head administrator ([`head`]).
    Head,
    /// The last administrator must stay one.
    LastAdmin,
    /// Nobody removes their own account or changes its kind.
    Yourself,
    /// Programs of the account are still running.
    LoggedIn,
    /// There are [`MAX`] accounts.
    Full,
    /// See [`Slow`].
    Later,
}

impl Refusal {
    /// Error code for programs.
    pub const fn errno(self) -> isize {
        match self {
            Self::NotAllowed => -1,
            Self::WrongPassword => -13,
            Self::Exists => -17,
            Self::NotFound => -2,
            Self::BadName | Self::TooLong => -22,
            Self::LastAdmin | Self::Yourself | Self::LoggedIn => -16,
            Self::Full => -28,
            Self::Head => -95,
            Self::Later => -11,
        }
    }
}

/// The file with `change` made to the account `name` by the one logged in as `session` (`None`
/// before anybody logged in). Returns the length of the new file in `out`.
pub fn apply(
    text: &str,
    session: Option<&Session>,
    name: &str,
    change: Change,
    seed: u64,
    out: &mut [u8],
    slow: Slow,
) -> Result<usize, Refusal> {
    let found = find(text, name);
    let admins = all(text).filter(|account| account.admin).count();
    let empty = all(text).next().is_none();
    // Before the first account, anyone may make it, as an administrator.
    let first = empty && matches!(change, Change::Add { admin: true, .. });
    let admin = first || session.is_some_and(|s| s.admin && find(text, s.name()).is_some());
    let yourself = session.is_some_and(|s| s.name() == name);
    // Otherwise another administrator could set its password, or take its place.
    if admin && !yourself && head(text).is_some_and(|head| head.name == name) {
        return match change {
            Change::Add { .. } => Err(Refusal::Exists),
            _ => Err(Refusal::Head),
        };
    }
    let new = match change {
        Change::Add {
            admin: kind,
            password,
        } => {
            if !admin {
                return Err(Refusal::NotAllowed);
            }
            if !valid_name(name) {
                return Err(Refusal::BadName);
            }
            if found.is_some() {
                return Err(Refusal::Exists);
            }
            if all(text).count() >= MAX {
                return Err(Refusal::Full);
            }
            if password.len() > PASSWORD_MAX {
                return Err(Refusal::TooLong);
            }
            Some(line(name, kind, password, seed, slow).ok_or(Refusal::Later)?)
        }
        Change::Remove => {
            let account = found.ok_or(Refusal::NotFound)?;
            if !admin {
                return Err(Refusal::NotAllowed);
            }
            if yourself {
                return Err(Refusal::Yourself);
            }
            if account.admin && admins <= 1 {
                return Err(Refusal::LastAdmin);
            }
            None
        }
        Change::Password { old, new } => {
            let account = found.ok_or(Refusal::NotFound)?;
            if new.len() > PASSWORD_MAX {
                return Err(Refusal::TooLong);
            }
            if yourself {
                if !account.check(old, slow).ok_or(Refusal::Later)? {
                    return Err(Refusal::WrongPassword);
                }
            } else if !admin {
                return Err(Refusal::NotAllowed);
            }
            Some(line(name, account.admin, new, seed, slow).ok_or(Refusal::Later)?)
        }
        Change::Kind { admin: kind } => {
            let account = found.ok_or(Refusal::NotFound)?;
            if !admin {
                return Err(Refusal::NotAllowed);
            }
            if yourself {
                return Err(Refusal::Yourself);
            }
            if account.admin && !kind && admins <= 1 {
                return Err(Refusal::LastAdmin);
            }
            if account.admin == kind {
                return Ok(change_same(text, out));
            }
            // The password stays: only the kind in the line changes.
            let mut new = Line::start(name, kind);
            for part in [account.salt, ":", account.hash, ":", account.method] {
                new.push(part.as_bytes());
            }
            Some(new)
        }
    };
    Ok(self::change(text, name, new.as_ref(), out))
}

/// The file unchanged.
fn change_same(text: &str, out: &mut [u8]) -> usize {
    let len = text.len().min(out.len());
    out[..len].copy_from_slice(&text.as_bytes()[..len]);
    len
}

/// Who asks the file server, as the kernel says (`ProcessUser`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Caller {
    /// Programs of the system (user number 0): drivers, the desktop, the login screen, the
    /// console on the serial port. They may do everything and see `/user` of the account that
    /// is logged in.
    System,
    /// A program started for an account after logging in.
    Account(Session),
    /// A program of an account that has logged out since. It may do nothing.
    Nobody,
}

/// What a request does with its path.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Access {
    Read,
    Write,
    /// Formats or ejects a whole disk.
    Disk,
}

/// Whether `path` is the folder of an account, or `/user`, and not something in it. Those are only
/// made and removed together with the account.
pub fn is_home(names: &Names, path: &str) -> bool {
    let mut parts = path
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".");
    parts.next() == Some("user")
        && parts.next().is_none_or(|name| names.contains(name))
        && parts.next().is_none()
}

/// Whether `caller` may do `access` on `path`. `names` are the accounts. Plain accounts may not
/// change `/system` and `/user/linux`, look into the folders of other accounts or format and eject
/// disks; administrators may all of it except changing `/system/guardian`. Only the system opens the
/// swap file and `/user/accounts`, which others change through `MSG_VFS_ACCOUNT`.
pub fn allowed(caller: &Caller, names: &Names, path: &str, access: Access) -> bool {
    let session = match caller {
        Caller::System => return true,
        Caller::Nobody => return false,
        Caller::Account(session) => session,
    };
    let mut parts = path
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".");
    // `..` could lead out of a folder that is checked here.
    if path.split('/').any(|part| part == "..") {
        return false;
    }
    let admin = session.admin;
    match (parts.next().unwrap_or(""), parts.next()) {
        _ if access == Access::Disk => admin,
        // Whose signatures count and what the firewall lets through: only what Guardian started. Nor
        // does anybody put another folder in the place of the one above.
        ("system", None | Some("guardian")) => access == Access::Read,
        ("system", _) => admin || access == Access::Read,
        // Memory of all programs, also of other accounts, and what is needed to guess passwords.
        ("user", Some(name)) if HIDDEN.contains(&name) => false,
        // Programs that all accounts run.
        ("user", Some("linux" | "linux-systems")) => admin || access == Access::Read,
        ("user", Some(other)) if names.contains(other) && other != session.name() => admin,
        _ => true,
    }
}
