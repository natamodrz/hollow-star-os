//! Built-in FTP client for Files (PASV binary browsing and downloading to `/user/desktop`).

use core::fmt::Write;

use libdelta::delta_abi::{KeyCode, LAUNCH_PACKAGE, errno};
use libdelta::net::{self, Ip, Socket};
use libdelta::{Result, Shm, fs, uptime_ms};
use libdelta_ui::client::{Event, Window, open_path};
use libdelta_ui::i18n::tr;
use libdelta_ui::scroll::{self, ScrollBar};
use libdelta_ui::sound::{self, Sound};
use libdelta_ui::theme::{OK_GREEN, WARN_RED};
use libdelta_ui::{
    ACCENT, ACCENT_AMBER, BG, BORDER, Canvas, MUTED, PANEL, PANEL_ALT, Rect, TEXT, Text, font,
    icons,
};

use crate::items::{DESKTOP, Kind};

const MAX_ENTRIES: usize = 160;
const ROW_H: i32 = 28;
const DOUBLE_CLICK_MS: u64 = 450;
const RECV_TIMEOUT_MS: u64 = 8000;
const DATA_TIMEOUT_MS: u64 = 15_000;

#[derive(Clone, Copy)]
struct RemoteEntry {
    name: Text<60>,
    is_dir: bool,
    size: u64,
}

impl RemoteEntry {
    fn kind(&self) -> Kind {
        Kind::of(&self.name, self.is_dir)
    }
}

struct Layout {
    host: Rect,
    user: Rect,
    pass: Rect,
    connect: Rect,
    up: Rect,
    path: Rect,
    refresh: Rect,
    list: Rect,
    download: Rect,
    install: Rect,
}

struct FtpClient {
    ctrl: Socket,
    server_ip: Ip,
    pending: [u8; 2048],
    pending_len: usize,
}

impl FtpClient {
    fn connect(host: &str, port: u16, user: &str, pass: &str) -> Result<Self> {
        let ip = net::resolve(host)?;
        let ctrl = Socket::tcp()?;
        ctrl.connect(ip, port)?;
        let mut client = Self {
            ctrl,
            server_ip: ip,
            pending: [0; 2048],
            pending_len: 0,
        };
        let mut line = Text::<160>::default();
        let code = client.read_reply(&mut line)?;
        if code != 220 {
            return Err(errno::EIO);
        }
        let user = if user.is_empty() { "anonymous" } else { user };
        let pass = if pass.is_empty() { "anonymous@" } else { pass };
        let code = client.command("USER", user, &mut line)?;
        if code == 331 {
            let code = client.command("PASS", pass, &mut line)?;
            if code != 230 && code != 202 {
                return Err(errno::EACCES);
            }
        } else if code != 230 && code != 202 {
            return Err(errno::EACCES);
        }
        let _ = client.command("TYPE", "I", &mut line);
        Ok(client)
    }

    fn read_line(&mut self, out: &mut Text<160>) -> Result<()> {
        *out = Text::default();
        loop {
            if let Some(pos) = self.pending[..self.pending_len]
                .iter()
                .position(|&b| b == b'\n')
            {
                let mut end = pos;
                if end > 0 && self.pending[end - 1] == b'\r' {
                    end -= 1;
                }
                if let Ok(s) = core::str::from_utf8(&self.pending[..end]) {
                    let _ = out.write_str(s);
                }
                let rem = self.pending_len - (pos + 1);
                self.pending.copy_within(pos + 1..self.pending_len, 0);
                self.pending_len = rem;
                return Ok(());
            }
            if self.pending_len >= self.pending.len() {
                self.pending_len = 0;
            }
            let got = self
                .ctrl
                .recv_timeout(&mut self.pending[self.pending_len..], RECV_TIMEOUT_MS)?;
            if got == 0 {
                return Err(errno::ECONNRESET);
            }
            self.pending_len += got;
        }
    }

    fn read_reply(&mut self, last: &mut Text<160>) -> Result<u16> {
        let mut multi_code: Option<[u8; 3]> = None;
        loop {
            self.read_line(last)?;
            let b = last.as_bytes();
            if b.len() >= 4
                && b[0].is_ascii_digit()
                && b[1].is_ascii_digit()
                && b[2].is_ascii_digit()
            {
                let code_bytes = [b[0], b[1], b[2]];
                if b[3] == b' ' && (multi_code.is_none() || multi_code == Some(code_bytes)) {
                    let code = u16::from(b[0] - b'0') * 100
                        + u16::from(b[1] - b'0') * 10
                        + u16::from(b[2] - b'0');
                    return Ok(code);
                }
                if b[3] == b'-' && multi_code.is_none() {
                    multi_code = Some(code_bytes);
                }
            }
        }
    }

    fn command(&mut self, cmd: &str, arg: &str, reply: &mut Text<160>) -> Result<u16> {
        let mut buf = Text::<200>::default();
        if arg.is_empty() {
            let _ = write!(buf, "{cmd}\r\n");
        } else {
            let _ = write!(buf, "{cmd} {arg}\r\n");
        }
        self.ctrl.send_all(buf.as_bytes())?;
        self.read_reply(reply)
    }

    fn pwd(&mut self) -> Result<Text<128>> {
        let mut line = Text::<160>::default();
        let code = self.command("PWD", "", &mut line)?;
        if code != 257 {
            return Ok(Text::from("/"));
        }
        if let Some(start) = line.find('"')
            && let Some(end) = line[start + 1..].find('"')
        {
            return Ok(Text::from(&line[start + 1..start + 1 + end]));
        }
        Ok(Text::from("/"))
    }

    fn cwd(&mut self, path: &str) -> Result<()> {
        let mut line = Text::<160>::default();
        let code = self.command("CWD", path, &mut line)?;
        if code == 250 || code == 200 {
            Ok(())
        } else {
            Err(errno::ENOENT)
        }
    }

    fn cdup(&mut self) -> Result<()> {
        let mut line = Text::<160>::default();
        let code = self.command("CDUP", "", &mut line)?;
        if code == 250 || code == 200 {
            Ok(())
        } else {
            self.cwd("..")
        }
    }

    fn size(&mut self, name: &str) -> Option<u64> {
        let mut line = Text::<160>::default();
        let code = self.command("SIZE", name, &mut line).ok()?;
        if code != 213 {
            return None;
        }
        line.get(4..)?.trim().parse().ok()
    }

    fn pasv(&mut self) -> Result<Socket> {
        let mut line = Text::<160>::default();
        let code = self.command("PASV", "", &mut line)?;
        if code != 227 {
            return Err(errno::EIO);
        }
        let (mut ip, port) = parse_pasv(&line).ok_or(errno::EIO)?;
        if ip == [0, 0, 0, 0] {
            ip = self.server_ip;
        }
        let data = Socket::tcp()?;
        data.connect(ip, port)?;
        Ok(data)
    }

    fn list(&mut self, out: &mut [Option<RemoteEntry>; MAX_ENTRIES]) -> Result<usize> {
        let data = self.pasv()?;
        let mut line = Text::<160>::default();
        let code = self.command("LIST", "", &mut line)?;
        if code != 150 && code != 125 {
            return Err(errno::EIO);
        }
        let mut buf = Shm::new(128 * 1024)?;
        let mut total = 0usize;
        let mut chunk = [0u8; 4096];
        loop {
            match data.recv_timeout(&mut chunk, DATA_TIMEOUT_MS) {
                Ok(0) => break,
                Ok(n) => {
                    let keep = n.min(buf.len() - total);
                    buf[total..total + keep].copy_from_slice(&chunk[..keep]);
                    total += keep;
                    if total >= buf.len() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        drop(data);
        let _ = self.read_reply(&mut line);

        let text = core::str::from_utf8(&buf[..total]).unwrap_or("");
        let mut count = 0usize;
        for raw in text.lines() {
            if count >= MAX_ENTRIES {
                break;
            }
            if let Some(entry) = parse_list_line(raw)
                && &*entry.name != "."
                && &*entry.name != ".."
            {
                out[count] = Some(entry);
                count += 1;
            }
        }
        // Sort folders first, then alphabetically (case-insensitive).
        for i in 1..count {
            let Some(key) = out[i] else { continue };
            let mut j = i;
            while j > 0 && out[j - 1].is_some_and(|prev| entry_gt(&prev, &key)) {
                out[j] = out[j - 1];
                j -= 1;
            }
            out[j] = Some(key);
        }
        Ok(count)
    }

    fn download<F>(
        &mut self,
        remote_name: &str,
        hint_size: u64,
        dest_path: &str,
        mut progress: F,
    ) -> Result<u64>
    where
        F: FnMut(u64, u64),
    {
        let total = self.size(remote_name).unwrap_or(hint_size);
        let data = self.pasv()?;
        let mut line = Text::<160>::default();
        let code = self.command("RETR", remote_name, &mut line)?;
        if code != 150 && code != 125 {
            return Err(errno::ENOENT);
        }

        let mut received = 0u64;
        let mut last_draw = 0u64;
        let mut chunk = [0u8; 16 * 1024];

        if total > 0 {
            let _ = fs::remove(dest_path);
            fs::create(dest_path, total)?;
            let mut part = Shm::new(fs::PART)?;
            let mut part_len = 0usize;
            let mut file_off = 0u64;
            let mut failed = None;

            loop {
                let n = match data.recv_timeout(&mut chunk, DATA_TIMEOUT_MS) {
                    Ok(0) => break,
                    Ok(n) => n,
                    Err(e) => {
                        failed = Some(e);
                        break;
                    }
                };
                let mut pos = 0usize;
                while pos < n {
                    let room = fs::PART - part_len;
                    let take = (n - pos).min(room);
                    part[part_len..part_len + take].copy_from_slice(&chunk[pos..pos + take]);
                    part_len += take;
                    pos += take;
                    if part_len == fs::PART {
                        if let Err(e) = fs::write_part(dest_path, file_off, &part[..part_len]) {
                            failed = Some(e);
                            break;
                        }
                        file_off += part_len as u64;
                        part_len = 0;
                    }
                }
                if failed.is_some() {
                    break;
                }
                received += n as u64;
                let now = uptime_ms();
                if now.saturating_sub(last_draw) >= 120 {
                    last_draw = now;
                    progress(received, total);
                }
            }
            if failed.is_none()
                && part_len > 0
                && let Err(e) = fs::write_part(dest_path, file_off, &part[..part_len])
            {
                failed = Some(e);
            }
            drop(data);
            let _ = self.read_reply(&mut line);
            if let Some(e) = failed {
                let _ = fs::remove(dest_path);
                return Err(e);
            }
            progress(received, total);
            Ok(received)
        } else {
            let mut buf = Shm::new(fs::MAX_FILE)?;
            let mut len = 0usize;
            let mut failed = None;
            loop {
                match data.recv_timeout(&mut chunk, DATA_TIMEOUT_MS) {
                    Ok(0) => break,
                    Ok(n) => {
                        if len + n > buf.len() {
                            failed = Some(errno::ENOMEM);
                            break;
                        }
                        buf[len..len + n].copy_from_slice(&chunk[..n]);
                        len += n;
                        received = len as u64;
                        let now = uptime_ms();
                        if now.saturating_sub(last_draw) >= 120 {
                            last_draw = now;
                            progress(received, 0);
                        }
                    }
                    Err(e) => {
                        failed = Some(e);
                        break;
                    }
                }
            }
            drop(data);
            let _ = self.read_reply(&mut line);
            if let Some(e) = failed {
                return Err(e);
            }
            fs::write(dest_path, &buf[..len])?;
            progress(received, received);
            Ok(received)
        }
    }
}

fn entry_gt(a: &RemoteEntry, b: &RemoteEntry) -> bool {
    if a.is_dir != b.is_dir {
        return !a.is_dir && b.is_dir;
    }
    let mut ai = a.name.bytes().map(|c| c.to_ascii_lowercase());
    let mut bi = b.name.bytes().map(|c| c.to_ascii_lowercase());
    loop {
        match (ai.next(), bi.next()) {
            (Some(x), Some(y)) if x != y => return x > y,
            (Some(_), None) => return true,
            (None, _) => return false,
            _ => {}
        }
    }
}

fn parse_pasv(line: &str) -> Option<(Ip, u16)> {
    let start = line.find('(')? + 1;
    let end = line[start..].find(')')? + start;
    let mut nums = [0u8; 6];
    let mut it = line[start..end].split(',');
    for slot in &mut nums {
        *slot = it.next()?.trim().parse().ok()?;
    }
    if it.next().is_some() {
        return None;
    }
    let port = (u16::from(nums[4]) << 8) | u16::from(nums[5]);
    Some(([nums[0], nums[1], nums[2], nums[3]], port))
}

fn parse_list_line(raw: &str) -> Option<RemoteEntry> {
    let line = raw.trim_end_matches('\r').trim_start();
    if line.is_empty() || line.starts_with("total ") {
        return None;
    }
    // Unix `ls -l`: drwxr-xr-x 2 user group 4096 Dec 16 15:00 filename
    let first = line.as_bytes()[0];
    if matches!(first, b'd' | b'-' | b'l') && line.len() > 10 {
        let is_dir = first == b'd';
        let mut rest = line;
        let mut size = 0u64;
        for field in 0..8 {
            rest = rest.trim_start();
            let end = rest.find(|c: char| c.is_ascii_whitespace())?;
            if field == 4 {
                size = rest[..end].parse().unwrap_or(0);
            }
            rest = &rest[end..];
        }
        let mut name = rest.trim_start();
        if first == b'l'
            && let Some((left, _)) = name.split_once(" -> ")
        {
            name = left;
        }
        if name.is_empty() {
            return None;
        }
        return Some(RemoteEntry {
            name: Text::from(name),
            is_dir,
            size,
        });
    }
    // DOS / IIS style: 12-16-26  03:00PM  <DIR>  FolderName
    let mut parts = line.split_whitespace();
    let _date = parts.next()?;
    let _time = parts.next()?;
    let size_or_dir = parts.next()?;
    if size_or_dir == "<DIR>" || size_or_dir.bytes().all(|b| b.is_ascii_digit()) {
        let is_dir = size_or_dir == "<DIR>";
        let size = if is_dir {
            0
        } else {
            size_or_dir.parse().unwrap_or(0)
        };
        let pos = line.find(size_or_dir)? + size_or_dir.len();
        let name = line[pos..].trim_start();
        if !name.is_empty() {
            return Some(RemoteEntry {
                name: Text::from(name),
                is_dir,
                size,
            });
        }
    }
    // Fallback: plain filename (NLST-style).
    Some(RemoteEntry {
        name: Text::from(line),
        is_dir: false,
        size: 0,
    })
}

fn format_size(bytes: u64) -> Text<24> {
    let mut t = Text::default();
    let _ = match bytes {
        0..1024 => write!(t, "{bytes} B"),
        1024..1_048_576 => write!(t, "{} KiB", bytes.div_ceil(1024)),
        _ => write!(t, "{}.{} MiB", bytes >> 20, ((bytes & 0xF_FFFF) * 10) >> 20),
    };
    t
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Host,
    User,
    Pass,
}

struct FtpUi {
    host: Text<64>,
    user: Text<32>,
    pass: Text<32>,
    focus: Field,
    client: Option<FtpClient>,
    remote_dir: Text<128>,
    entries: [Option<RemoteEntry>; MAX_ENTRIES],
    count: usize,
    selected: Option<usize>,
    scroll: i32,
    bar: ScrollBar,
    last_click: (usize, u64),
    status: Text<128>,
    status_color: u32,
    downloaded_pkg: Option<Text<64>>,
}

impl FtpUi {
    fn new(initial: &str) -> Self {
        let mut ui = Self {
            host: Text::default(),
            user: Text::from("anonymous"),
            pass: Text::default(),
            focus: Field::Host,
            client: None,
            remote_dir: Text::from("/"),
            entries: [None; MAX_ENTRIES],
            count: 0,
            selected: None,
            scroll: 0,
            bar: ScrollBar::default(),
            last_click: (0, 0),
            status: Text::from(tr(
                "Enter FTP host (e.g. ftp.example.com or host:2121) and press Connect.",
                "Wpisz adres serwera FTP (np. ftp.example.com lub adres:2121) i kliknij Połącz.",
            )),
            status_color: MUTED,
            downloaded_pkg: None,
        };
        if let Some(rest) = initial.strip_prefix("ftp://")
            && !rest.is_empty()
        {
            let rest = rest.trim_end_matches('/');
            if let Some((creds, host)) = rest.split_once('@') {
                if let Some((u, p)) = creds.split_once(':') {
                    ui.user = Text::from(u);
                    ui.pass = Text::from(p);
                } else {
                    ui.user = Text::from(creds);
                }
                ui.host = Text::from(host);
            } else {
                ui.host = Text::from(rest);
            }
        }
        ui
    }

    fn host_port(&self) -> (&str, u16) {
        let raw = self.host.trim();
        let raw = raw.strip_prefix("ftp://").unwrap_or(raw);
        let raw = raw.split('/').next().unwrap_or(raw);
        if let Some((h, p)) = raw.rsplit_once(':')
            && let Ok(port) = p.parse::<u16>()
        {
            return (h, port);
        }
        (raw, 21)
    }

    fn set_status(&mut self, msg: &str, color: u32) {
        self.status = Text::from(msg);
        self.status_color = color;
    }

    fn connect(&mut self, window: &mut Window) {
        let (host, port) = self.host_port();
        if host.is_empty() {
            self.set_status(
                tr(
                    "Enter a server address first.",
                    "Najpierw wpisz adres serwera.",
                ),
                WARN_RED,
            );
            return;
        }
        let host_copy = Text::<64>::from(host);
        let user_copy = self.user;
        let pass_copy = self.pass;
        let mut msg = Text::<128>::default();
        let _ = write!(
            msg,
            "{} {}:{port}...",
            tr("Connecting to", "Łączenie z"),
            &*host_copy
        );
        self.set_status(&msg, ACCENT_AMBER);
        self.draw(window);

        match FtpClient::connect(&host_copy, port, &user_copy, &pass_copy) {
            Ok(mut client) => {
                self.remote_dir = client.pwd().unwrap_or(Text::from("/"));
                self.client = Some(client);
                self.reload(window);
            }
            Err(code) => {
                self.client = None;
                self.count = 0;
                self.selected = None;
                let mut err = Text::<128>::default();
                let _ = write!(
                    err,
                    "{} ({code})",
                    tr("Connection failed", "Nie udało się połączyć")
                );
                self.set_status(&err, WARN_RED);
                sound::play(Sound::Exclamation);
            }
        }
    }

    fn reload(&mut self, window: &mut Window) {
        if self.client.is_none() {
            return;
        }
        self.set_status(
            tr("Loading folder...", "Wczytywanie folderu..."),
            ACCENT_AMBER,
        );
        self.draw(window);
        let Some(client) = self.client.as_mut() else {
            return;
        };
        match client.list(&mut self.entries) {
            Ok(count) => {
                self.count = count;
                self.selected = None;
                self.scroll = 0;
                let mut msg = Text::<128>::default();
                let _ = write!(
                    msg,
                    "{}: {count}  |  {}",
                    tr("Items", "Elementy"),
                    tr(
                        "Double-click a file to save it to Desktop.",
                        "Kliknij plik dwa razy, aby zapisać go na Pulpicie."
                    )
                );
                self.set_status(&msg, MUTED);
            }
            Err(code) => {
                let mut err = Text::<128>::default();
                let _ = write!(
                    err,
                    "{} ({code})",
                    tr("Could not list folder", "Błąd odczytu listy")
                );
                self.set_status(&err, WARN_RED);
                sound::play(Sound::Exclamation);
            }
        }
    }

    fn open_selected(&mut self, window: &mut Window) {
        let Some(entry) = self
            .selected
            .and_then(|i| self.entries.get(i).copied())
            .flatten()
        else {
            return;
        };
        if entry.is_dir {
            if let Some(client) = self.client.as_mut() {
                if client.cwd(&entry.name).is_ok() {
                    self.remote_dir = client.pwd().unwrap_or(self.remote_dir);
                    self.reload(window);
                } else {
                    self.set_status(
                        tr("Could not open folder.", "Nie można otworzyć folderu."),
                        WARN_RED,
                    );
                }
            }
            return;
        }
        self.download_entry(window, entry);
    }

    fn download_entry(&mut self, window: &mut Window, entry: RemoteEntry) {
        let mut dest = Text::<128>::default();
        let _ = write!(dest, "{DESKTOP}/{}", &*entry.name);
        if dest.len() >= 64 {
            self.set_status(
                tr(
                    "Filename is too long for Desktop.",
                    "Nazwa pliku jest za długa dla Pulpitu.",
                ),
                WARN_RED,
            );
            return;
        }
        self.downloaded_pkg = None;
        let mut msg = Text::<128>::default();
        let _ = write!(
            msg,
            "{} {}...",
            tr("Downloading", "Pobieranie"),
            &*entry.name
        );
        self.set_status(&msg, ACCENT_AMBER);
        self.draw(window);

        let Some(mut client) = self.client.take() else {
            return;
        };
        let result = client.download(&entry.name, entry.size, &dest, |done, total| {
            let mut progress = Text::<128>::default();
            if let Some(pct) = done.saturating_mul(100).checked_div(total) {
                let pct = pct.min(100);
                let _ = write!(
                    progress,
                    "{} {} ({} / {}, {pct}%)",
                    tr("Downloading", "Pobieranie"),
                    &*entry.name,
                    &*format_size(done),
                    &*format_size(total)
                );
            } else {
                let _ = write!(
                    progress,
                    "{} {} ({})",
                    tr("Downloading", "Pobieranie"),
                    &*entry.name,
                    &*format_size(done)
                );
            }
            self.set_status(&progress, ACCENT_AMBER);
            self.draw(window);
        });
        self.client = Some(client);

        match result {
            Ok(bytes) => {
                let mut ok = Text::<128>::default();
                let _ = write!(
                    ok,
                    "{}: {} ({})",
                    tr("Saved to Desktop", "Zapisano na Pulpicie"),
                    &*entry.name,
                    &*format_size(bytes)
                );
                self.set_status(&ok, OK_GREEN);
                if entry.name.ends_with(".hspkg") {
                    self.downloaded_pkg = Some(Text::from(&*dest));
                }
                sound::play(Sound::Notice);
            }
            Err(code) => {
                let mut err = Text::<128>::default();
                let _ = write!(
                    err,
                    "{} ({code})",
                    tr("Download failed", "Pobieranie nie powiodło się")
                );
                self.set_status(&err, WARN_RED);
                sound::play(Sound::Exclamation);
            }
        }
    }

    fn layout(&self, w: i32, h: i32) -> Layout {
        let host = Rect::new(10, 10, (w - 370).max(150), 26);
        let user = Rect::new(host.x + host.w + 8, 10, 115, 26);
        let pass = Rect::new(user.x + user.w + 8, 10, 115, 26);
        let pass_right = pass.x + pass.w;
        let connect = Rect::new(pass_right + 8, 10, (w - pass_right - 18).max(96), 26);

        let up = Rect::new(10, 44, 30, 26);
        let refresh = Rect::new(w - 94, 44, 84, 26);
        let path = Rect::new(48, 44, (refresh.x - 56).max(80), 26);

        let list = Rect::new(10, 78, w - 20, (h - 78 - 48).max(80));
        let download = Rect::new(w - 126, h - 38, 116, 28);
        let install = Rect::new(download.x - 116, h - 38, 108, 28);
        Layout {
            host,
            user,
            pass,
            connect,
            up,
            path,
            refresh,
            list,
            download,
            install,
        }
    }

    fn rows(&self, list: Rect) -> scroll::View {
        let inner = list.grow(-2);
        scroll::View {
            area: Rect::new(
                inner.x + inner.w - scroll::WIDTH,
                inner.y,
                scroll::WIDTH,
                inner.h,
            ),
            total: self.count as i32,
            visible: (inner.h / ROW_H).max(1),
            first: self.scroll,
        }
    }

    fn draw_field(
        canvas: &mut Canvas,
        area: Rect,
        placeholder: &str,
        value: &str,
        masked: bool,
        focused: bool,
    ) {
        canvas.rounded(area, 6, BG, 255);
        canvas.outline(area, 6, if focused { ACCENT } else { BORDER });
        let clip = canvas.clip();
        canvas.set_clip(clip.intersect(area.grow(-3)));
        if value.is_empty() && !focused {
            canvas.text(&font::TEXT, area.x + 8, area.y + 7, placeholder, MUTED);
        } else {
            let mut stars = Text::<32>::default();
            let shown = if masked {
                for _ in value.chars() {
                    let _ = stars.write_char('*');
                }
                &*stars
            } else {
                value
            };
            let room = area.w - 16;
            let x = area.x + 8 + (room - font::TEXT.width(shown)).min(0);
            let end = canvas.text(&font::TEXT, x, area.y + 7, shown, TEXT);
            if focused {
                canvas.fill(Rect::new(end + 1, area.y + 5, 1, 16), ACCENT);
            }
        }
        canvas.set_clip(clip);
    }

    fn draw(&self, window: &mut Window) {
        let mut canvas = window.canvas();
        let (w, h) = (canvas.width(), canvas.height());
        let l = self.layout(w, h);

        canvas.fill(Rect::new(0, 0, w, h), BG);
        canvas.fill(Rect::new(0, 0, w, 76), PANEL);
        canvas.fill(Rect::new(0, 75, w, 1), BORDER);

        Self::draw_field(
            &mut canvas,
            l.host,
            tr("Host (e.g. host:21)", "Serwer (np. adres:21)"),
            &self.host,
            false,
            self.focus == Field::Host,
        );
        Self::draw_field(
            &mut canvas,
            l.user,
            tr("User", "Użytkownik"),
            &self.user,
            false,
            self.focus == Field::User,
        );
        Self::draw_field(
            &mut canvas,
            l.pass,
            tr("Password", "Hasło"),
            &self.pass,
            true,
            self.focus == Field::Pass,
        );

        let connected = self.client.is_some();
        canvas.rounded(
            l.connect,
            6,
            if connected { PANEL_ALT } else { ACCENT },
            255,
        );
        if connected {
            canvas.outline(l.connect, 6, BORDER);
        }
        canvas.text_centered(
            &font::BOLD,
            l.connect,
            if connected {
                tr("Disconnect", "Rozłącz")
            } else {
                tr("Connect", "Połącz")
            },
            if connected { TEXT } else { BG },
        );

        canvas.rounded(l.up, 6, PANEL_ALT, 255);
        canvas.text_centered(
            &font::BOLD,
            l.up,
            "↑",
            if connected { ACCENT } else { MUTED },
        );

        canvas.rounded(l.path, 6, BG, 255);
        canvas.outline(l.path, 6, BORDER);
        canvas.text(
            &font::TEXT,
            l.path.x + 10,
            l.path.y + 7,
            if connected {
                &self.remote_dir
            } else {
                "ftp://"
            },
            if connected { TEXT } else { MUTED },
        );

        canvas.rounded(l.refresh, 6, PANEL_ALT, 255);
        canvas.outline(l.refresh, 6, BORDER);
        canvas.text_centered(
            &font::TEXT,
            l.refresh,
            tr("Refresh", "Odśwież"),
            if connected { TEXT } else { MUTED },
        );

        // Remote file list.
        canvas.rounded(l.list, 6, PANEL, 255);
        canvas.outline(l.list, 6, BORDER);
        let clip = canvas.clip();
        let inner = l.list.grow(-2);
        canvas.set_clip(clip.intersect(inner));
        if connected && self.count == 0 {
            canvas.text_centered(
                &font::TEXT,
                inner,
                tr("Empty folder", "Pusty folder"),
                MUTED,
            );
        } else {
            for i in 0..self.count {
                let y = inner.y + (i as i32 - self.scroll) * ROW_H;
                if y + ROW_H < inner.y || y > inner.y + inner.h {
                    continue;
                }
                let row = Rect::new(inner.x + 2, y, inner.w - scroll::WIDTH - 4, ROW_H - 2);
                let selected = self.selected == Some(i);
                if selected {
                    canvas.rounded(row, 5, ACCENT, 255);
                } else if i % 2 == 1 {
                    canvas.fill(row, PANEL_ALT);
                }
                let Some(entry) = self.entries[i] else {
                    continue;
                };
                let icon = match entry.kind() {
                    Kind::Folder => &icons::FOLDER,
                    Kind::Package => &icons::PACKAGES,
                    Kind::App => &icons::APP,
                    Kind::Sound | Kind::SoundTheme => &icons::SOUND,
                    Kind::Picture => &icons::PICTURE,
                    Kind::Font => &icons::FONTS,
                    Kind::Text => &icons::TEXT,
                    _ => &icons::FILE,
                };
                canvas.icon(icon, row.x + 6, row.y + 3, 20);
                let fg = if selected { BG } else { TEXT };
                let sub = if selected { BG } else { MUTED };
                let name_w = (row.w - 130).max(80);
                let shown = font::TEXT.shorten(&entry.name, name_w);
                canvas.text(&font::TEXT, row.x + 32, row.y + 7, &shown, fg);
                let size_str = if entry.is_dir {
                    Text::from(tr("<DIR>", "<FOLDER>"))
                } else {
                    format_size(entry.size)
                };
                let sx = row.x + row.w - font::TEXT.width(&size_str) - 10;
                canvas.text(&font::TEXT, sx, row.y + 7, &size_str, sub);
            }
        }
        canvas.set_clip(clip);
        self.rows(l.list).draw(&mut canvas, self.bar.held());

        // Footer bar.
        canvas.fill(Rect::new(0, h - 46, w, 46), PANEL);
        canvas.fill(Rect::new(0, h - 46, w, 1), BORDER);
        let msg_limit = if self.downloaded_pkg.is_some() {
            l.install.x - 18
        } else {
            l.download.x - 18
        };
        let short_status = font::TEXT.shorten(&self.status, msg_limit.max(80));
        canvas.text(&font::TEXT, 12, h - 29, &short_status, self.status_color);

        if self.downloaded_pkg.is_some() {
            canvas.rounded(l.install, 6, OK_GREEN, 255);
            canvas.text_centered(&font::BOLD, l.install, tr("Install", "Zainstaluj"), BG);
        }

        let can_dl = self
            .selected
            .filter(|&i| i < self.count)
            .and_then(|i| self.entries[i])
            .is_some_and(|e| !e.is_dir);
        canvas.rounded(l.download, 6, if can_dl { ACCENT } else { PANEL_ALT }, 255);
        if !can_dl {
            canvas.outline(l.download, 6, BORDER);
        }
        canvas.text_centered(
            &font::BOLD,
            l.download,
            tr("Download", "Pobierz"),
            if can_dl { BG } else { MUTED },
        );

        window.present();
    }

    fn type_char(&mut self, ch: char) {
        match self.focus {
            Field::Host => {
                let _ = self.host.write_char(ch);
            }
            Field::User => {
                let _ = self.user.write_char(ch);
            }
            Field::Pass => {
                let _ = self.pass.write_char(ch);
            }
        }
    }

    fn backspace(&mut self) {
        match self.focus {
            Field::Host => self.host.pop(),
            Field::User => self.user.pop(),
            Field::Pass => self.pass.pop(),
        };
    }
}

pub fn run(initial: &str) -> Result<()> {
    let mut window = Window::resizable(tr("Files — FTP", "Pliki — FTP"), 720, 460)?;
    let mut ui = FtpUi::new(initial);
    ui.draw(&mut window);
    if !ui.host.is_empty() {
        ui.connect(&mut window);
        ui.draw(&mut window);
    }

    loop {
        let Some(event) = window.event(60_000) else {
            continue;
        };
        let (w, h) = {
            let c = window.canvas();
            (c.width(), c.height())
        };
        let l = ui.layout(w, h);
        match event {
            Event::Resize { .. } => {}
            Event::Scroll(steps) => {
                let last = ui.rows(l.list).last();
                ui.scroll = (ui.scroll - i32::from(steps)).clamp(0, last);
            }
            Event::Drag { y, .. } => {
                if let Some(scroll) = ui.bar.drag(&ui.rows(l.list), y) {
                    ui.scroll = scroll;
                }
            }
            Event::Release { .. } => {
                ui.bar.release();
            }
            Event::Click { x, y, .. } => {
                if let Some(scroll) = ui.bar.press(&ui.rows(l.list), x, y) {
                    ui.scroll = scroll;
                } else if l.host.contains(x, y) {
                    ui.focus = Field::Host;
                } else if l.user.contains(x, y) {
                    ui.focus = Field::User;
                } else if l.pass.contains(x, y) {
                    ui.focus = Field::Pass;
                } else if l.connect.contains(x, y) {
                    if ui.client.is_some() {
                        ui.client = None;
                        ui.count = 0;
                        ui.selected = None;
                        ui.set_status(tr("Disconnected.", "Rozłączono."), MUTED);
                    } else {
                        ui.connect(&mut window);
                    }
                } else if l.up.contains(x, y) && ui.client.is_some() {
                    if let Some(client) = ui.client.as_mut()
                        && client.cdup().is_ok()
                    {
                        ui.remote_dir = client.pwd().unwrap_or(Text::from("/"));
                        ui.reload(&mut window);
                    }
                } else if l.refresh.contains(x, y) && ui.client.is_some() {
                    ui.reload(&mut window);
                } else if l.install.contains(x, y)
                    && let Some(pkg) = ui.downloaded_pkg
                {
                    let _ = open_path(LAUNCH_PACKAGE, &pkg);
                } else if l.download.contains(x, y)
                    && let Some(entry) = ui
                        .selected
                        .filter(|&i| i < ui.count)
                        .and_then(|i| ui.entries[i])
                        .filter(|e| !e.is_dir)
                {
                    ui.download_entry(&mut window, entry);
                } else if l.list.contains(x, y) && ui.client.is_some() {
                    let rel = y - (l.list.y + 2);
                    if rel >= 0 {
                        let idx = ui.scroll as usize + (rel / ROW_H) as usize;
                        if idx < ui.count {
                            let now = uptime_ms();
                            let double = ui.last_click.0 == idx
                                && now.saturating_sub(ui.last_click.1) <= DOUBLE_CLICK_MS;
                            ui.selected = Some(idx);
                            ui.last_click = (idx, now);
                            if double {
                                ui.open_selected(&mut window);
                            }
                        } else {
                            ui.selected = None;
                        }
                    }
                }
            }
            Event::Key(KeyCode::Tab, _) => {
                ui.focus = match ui.focus {
                    Field::Host => Field::User,
                    Field::User => Field::Pass,
                    Field::Pass => Field::Host,
                };
            }
            Event::Key(KeyCode::Enter, _) => {
                if ui.client.is_none() {
                    ui.connect(&mut window);
                } else if ui.selected.is_some() {
                    ui.open_selected(&mut window);
                } else {
                    ui.connect(&mut window);
                }
            }
            Event::Key(KeyCode::Backspace, _) => {
                if ui.client.is_some() && ui.selected.is_some() {
                    if let Some(client) = ui.client.as_mut()
                        && client.cdup().is_ok()
                    {
                        ui.remote_dir = client.pwd().unwrap_or(Text::from("/"));
                        ui.reload(&mut window);
                    }
                } else {
                    ui.backspace();
                }
            }
            Event::Key(KeyCode::Char, ch) if ch >= ' ' => {
                ui.type_char(ch);
            }
            Event::Key(KeyCode::Up, _) => {
                if let Some(i) = ui.selected {
                    if i > 0 {
                        ui.selected = Some(i - 1);
                    }
                } else if ui.count > 0 {
                    ui.selected = Some(0);
                }
            }
            Event::Key(KeyCode::Down, _) => {
                if let Some(i) = ui.selected {
                    if i + 1 < ui.count {
                        ui.selected = Some(i + 1);
                    }
                } else if ui.count > 0 {
                    ui.selected = Some(0);
                }
            }
            _ => continue,
        }
        ui.draw(&mut window);
    }
}
