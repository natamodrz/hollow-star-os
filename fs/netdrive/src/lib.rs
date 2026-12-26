#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

//! Clients of file servers, for network drives: FTP (RFC 959) and SMB 2 (Windows, Samba, macOS).
//! Without a heap; the connections come from a [`Network`], so that tests can use real ones.

pub mod ftp;
pub mod ntlm;
pub mod smb;
pub mod text;

#[cfg(test)]
mod tests;

use delta_abi::errno;
use text::Text;

/// Errors are the codes of `delta_abi::errno`.
pub type Result<T> = core::result::Result<T, isize>;

/// Codes without a name in `delta-abi`, as in `vfs-core`.
pub const EXISTS: isize = -17;
pub const IS_DIR: isize = -21;
pub const FULL: isize = -28;
pub const READ_ONLY: isize = -30;
pub const NOT_EMPTY: isize = -39;

/// Longest path inside a drive.
pub const PATH: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry {
    pub size: u64,
    pub is_dir: bool,
}

impl Entry {
    pub const DIR: Self = Self {
        size: 0,
        is_dir: true,
    };
}

pub type Visit<'a> = &'a mut dyn FnMut(&str, Entry);

/// One open TCP connection, which ends when it is dropped.
pub trait Link {
    fn send(&mut self, data: &[u8]) -> Result<()>;
    /// Waits for data: how much came, 0 at the end. `EAGAIN` or `ETIMEDOUT` after a while.
    fn receive(&mut self, out: &mut [u8]) -> Result<usize>;
    /// Nothing more will be sent.
    fn finish(&mut self);
}

pub trait Network {
    type Link: Link;
    fn connect(&mut self, host: &str, port: u16) -> Result<Self::Link>;
    /// Milliseconds since some moment.
    fn now(&self) -> u64;
    /// 100 ns since 1601, the time of Windows.
    fn date(&self) -> u64;
    fn random(&mut self, out: &mut [u8]);
}

/// Where a drive is, and who opens it.
#[derive(Clone, Default)]
pub struct Address {
    pub host: Text<96>,
    pub port: u16,
    /// For SMB the name of the share comes first. Without slashes at both ends.
    pub folder: Text<PATH>,
    pub user: Text<64>,
    pub password: Text<64>,
}

impl Drop for Address {
    fn drop(&mut self) {
        self.password.wipe();
    }
}

impl Address {
    /// Understands `host`, `host:port`, `host/folder` and `scheme://user:password@host:port/folder`,
    /// also with the backslashes of Windows.
    pub fn parse(text: &str, port: u16) -> Result<Self> {
        let mut plain = Text::<{ PATH + 160 }>::default();
        for character in text.trim().chars() {
            plain.push(if character == '\\' { '/' } else { character })?;
        }
        let rest = plain.split_once("://").map_or(&*plain, |p| p.1);
        let rest = rest.trim_start_matches('/');
        let (place, folder) = rest.split_once('/').unwrap_or((rest, ""));
        let (who, place) = place.rsplit_once('@').unwrap_or(("", place));
        let (user, password) = who.split_once(':').unwrap_or((who, ""));
        let (host, port) = match place.rsplit_once(':') {
            Some((host, port)) => (host, port.parse().map_err(|_| errno::EINVAL)?),
            None => (place, port),
        };
        if host.is_empty() || port == 0 || text.chars().any(char::is_control) {
            return Err(errno::EINVAL);
        }
        Ok(Self {
            host: Text::new(host)?,
            port,
            folder: Text::new(folder.trim_matches('/'))?,
            user: Text::new(user)?,
            password: Text::new(password)?,
        })
    }
}

/// What a network drive can do. Paths have no slash at the start; the drive itself is "".
pub trait Drive {
    /// Connects now, to find out whether the address and the password are right.
    fn open(&mut self) -> Result<()>;
    fn stat(&mut self, path: &str) -> Result<Entry>;
    /// Always asks the server.
    fn list(&mut self, path: &str, visit: Visit) -> Result<()>;
    fn read(&mut self, path: &str, offset: u64, out: &mut [u8]) -> Result<usize>;
    fn write(&mut self, path: &str, data: &[u8]) -> Result<()>;
    /// A file of `size` bytes, which come later from [`Drive::write_at`] in their order.
    fn create(&mut self, path: &str, size: u64) -> Result<()>;
    fn write_at(&mut self, path: &str, offset: u64, data: &[u8]) -> Result<()>;
    /// As `MSG_VFS_MODIFY`. `EOPNOTSUPP` if the server cannot do it.
    fn modify(&mut self, path: &str, offset: u64, data: &[u8]) -> Result<()>;
    /// As `MSG_VFS_SHORTEN`.
    fn shorten(&mut self, path: &str, size: u64) -> Result<()>;
    fn make_dir(&mut self, path: &str) -> Result<()>;
    fn remove(&mut self, path: &str) -> Result<()>;
    fn rename(&mut self, from: &str, to: &str) -> Result<()>;
    /// Size and free space in bytes, or zeros if the server does not tell.
    fn space(&mut self) -> Result<(u64, u64)>;
    /// Ends the connections. The next request opens them again.
    fn close(&mut self);
}

/// Whether an error means that the connection is gone, and a new one may help.
fn is_lost(code: isize) -> bool {
    matches!(
        code,
        errno::ECONNRESET | errno::EPIPE | errno::ENOTCONN | errno::EBADF | errno::ENOTSOCK
    )
}
