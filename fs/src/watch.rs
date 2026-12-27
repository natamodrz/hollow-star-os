//! Tells programs about changes of files (`MSG_VFS_WATCH`, `inotify` in `libdelta-posix`).
//!
//! A program has a list with paths to watch, and the list has the number of its counter in
//! `svc.pipe`. That counter can be read as long as there are events that the program did not get.

use delta_abi::{
    MSG_VFS_CREATE, MSG_VFS_MKDIR, MSG_VFS_MODIFY, MSG_VFS_REMOVE, MSG_VFS_SHORTEN,
    MSG_VFS_WRITE_AT, MSG_VFS_WRITE_FILE, WATCH_ACCESS, WATCH_CLOSE_READ, WATCH_CLOSE_WRITE,
    WATCH_CREATE, WATCH_DELETE, WATCH_DELETE_SELF, WATCH_EVENTS, WATCH_IGNORED, WATCH_IS_DIR,
    WATCH_MASK_ADD, WATCH_MASK_CREATE, WATCH_MODIFY, WATCH_MOVE_SELF, WATCH_MOVED_FROM,
    WATCH_MOVED_TO, WATCH_ONE_SHOT, WATCH_ONLY_DIR, WATCH_OPENED, WATCH_OVERFLOW, errno,
};

/// As many as there are counters in `svc.pipe`.
const LISTS: usize = 64;
const PATHS: usize = 4096;
const EVENTS: usize = 512;
const NAME: usize = 255;
/// Bytes in front of the name of an event.
const HEAD: usize = 16;

const EEXIST: isize = -17;
const ENOTDIR: isize = -20;
const ENOSPC: isize = -28;

type Result<T> = core::result::Result<T, isize>;

/// What the file server does not see itself, so that programs must say it.
pub const QUIET: u32 = WATCH_OPENED | WATCH_ACCESS | WATCH_CLOSE_READ | WATCH_CLOSE_WRITE;

/// What a request changes, as `WATCH_*`. `size` and `offset` are those of the request, `before` is the
/// size of the file or folder that was there.
pub fn kinds(tag: u64, size: u32, offset: u64, before: Option<u64>) -> u32 {
    let new = if before.is_some() { 0 } else { WATCH_CREATE };
    match tag {
        MSG_VFS_WRITE_FILE => new | written(before.is_some(), size as usize),
        MSG_VFS_CREATE if before.is_some() => WATCH_MODIFY,
        MSG_VFS_WRITE_AT if offset + u64::from(size) >= before.unwrap_or(0) => {
            WATCH_MODIFY | WATCH_CLOSE_WRITE
        }
        MSG_VFS_WRITE_AT | MSG_VFS_MODIFY => WATCH_MODIFY,
        // The end of many changes; the size stays.
        MSG_VFS_SHORTEN if offset == u64::MAX => WATCH_CLOSE_WRITE,
        MSG_VFS_SHORTEN => WATCH_MODIFY,
        MSG_VFS_CREATE | MSG_VFS_MKDIR => new,
        MSG_VFS_REMOVE => WATCH_DELETE,
        _ => 0,
    }
}

/// Files are written as a whole when a program closes them. An empty new one was only opened.
pub fn written(before: bool, len: usize) -> u32 {
    match before || len > 0 {
        true => WATCH_MODIFY | WATCH_CLOSE_WRITE,
        false => 0,
    }
}

/// All zero is an unused one, for all structures here.
#[repr(C)]
#[derive(Clone, Copy)]
struct Watch {
    key: u64,
    mask: u32,
    number: i32,
    list: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Event {
    /// One more than the list, or 0 when it was read.
    list: u32,
    watch: i32,
    mask: u32,
    cookie: u32,
    len: u8,
    name: [u8; NAME],
}

/// Memory for paths and events, which only programs that watch something need.
#[repr(C)]
pub struct Store {
    watches: [Watch; PATHS],
    /// Event `n` is at `n % EVENTS`.
    events: [Event; EVENTS],
}

impl Store {
    pub const EMPTY: Self = Self {
        watches: [Watch {
            key: 0,
            mask: 0,
            number: 0,
            list: 0,
        }; PATHS],
        events: [Event {
            list: 0,
            watch: 0,
            mask: 0,
            cookie: 0,
            len: 0,
            name: [0; NAME],
        }; EVENTS],
    };
}

#[derive(Clone, Copy)]
struct List {
    used: bool,
    /// Tells this counter from later ones with its number.
    serial: u32,
    user: u32,
    /// The process that asked last.
    pid: u64,
    /// Number of the last watch.
    last: i32,
    /// Events that were not read, and the numbers of the first and the last one.
    unread: usize,
    first: u64,
    newest: u64,
    /// Some events were pushed out before the program read them.
    lost: bool,
    /// The counter can be read.
    told: bool,
}

impl List {
    const EMPTY: Self = Self {
        used: false,
        serial: 0,
        user: 0,
        pid: 0,
        last: 0,
        unread: 0,
        first: 0,
        newest: 0,
        lost: false,
        told: false,
    };

    fn has_news(&self) -> bool {
        self.used && (self.unread > 0 || self.lost)
    }
}

pub struct Watches<'a> {
    lists: [List; LISTS],
    store: Option<&'a mut Store>,
    /// The first `count` ones are used.
    count: usize,
    /// Number of the next event.
    next: u64,
    cookie: u32,
}

/// What stands for a path as `Vfs::whole_path` gives it.
fn key(path: &str) -> u64 {
    path.bytes().fold(0xCBF2_9CE4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01B3)
    })
}

fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

impl<'a> Watches<'a> {
    pub const fn new() -> Self {
        Self {
            lists: [List::EMPTY; LISTS],
            store: None,
            count: 0,
            next: 0,
            cookie: 0,
        }
    }

    /// Whether [`Self::give`] must come before the first path.
    pub fn needs_memory(&self) -> bool {
        self.store.is_none()
    }

    pub fn give(&mut self, store: &'a mut Store) {
        self.store = Some(store);
    }

    /// The counter `id` (its place in `svc.pipe`) is a new one.
    pub fn open(&mut self, id: usize, serial: u32, user: u32, pid: u64) -> Result<()> {
        if id >= LISTS {
            return Err(errno::EINVAL);
        }
        // If there was one, its counter is gone.
        self.end(id);
        self.lists[id] = List {
            used: true,
            serial,
            user,
            pid,
            ..List::EMPTY
        };
        Ok(())
    }

    /// Checks that a list belongs to `user`.
    pub fn check(&mut self, id: usize, user: u32, pid: u64) -> Result<()> {
        let list = self.lists.get_mut(id).filter(|list| list.used);
        let list = list.ok_or(errno::EINVAL)?;
        if list.user != user {
            return Err(errno::EPERM);
        }
        list.pid = pid;
        Ok(())
    }

    /// The process that used a list last, so that one without it can go when room is needed.
    pub fn users(&self) -> impl Iterator<Item = (usize, u64)> {
        let lists = self.lists.iter().enumerate();
        lists.filter(|(_, l)| l.used).map(|(id, l)| (id, l.pid))
    }

    pub fn is_full(&self) -> bool {
        self.count == PATHS
    }

    pub fn end(&mut self, id: usize) {
        let mut place = 0;
        while place < self.count {
            match self.watch(place) {
                Some(watch) if watch.list as usize == id => self.drop_watch(place),
                _ => place += 1,
            }
        }
        if let Some(store) = &mut self.store {
            let events = store.events.iter_mut();
            events
                .filter(|event| event.list as usize == id + 1)
                .for_each(|event| event.list = 0);
        }
        if let Some(list) = self.lists.get_mut(id) {
            *list = List::EMPTY;
        }
    }

    fn watch(&mut self, place: usize) -> Option<&mut Watch> {
        self.store.as_mut()?.watches[..self.count].get_mut(place)
    }

    fn drop_watch(&mut self, place: usize) {
        if let Some(store) = &mut self.store {
            self.count -= 1;
            store.watches.swap(place, self.count);
        }
    }

    /// Watches `path`, and returns the number of the watch.
    pub fn add(&mut self, id: usize, path: &str, mask: u32, is_dir: bool) -> Result<i32> {
        let events = mask & (WATCH_EVENTS | WATCH_ONE_SHOT);
        if events & WATCH_EVENTS == 0 {
            return Err(errno::EINVAL);
        }
        if mask & WATCH_ONLY_DIR != 0 && !is_dir {
            return Err(ENOTDIR);
        }
        let (key, count) = (key(path), self.count);
        let store = self.store.as_mut().ok_or(errno::ENOMEM)?;
        let mut known = store.watches[..count].iter_mut();
        if let Some(watch) = known.find(|w| w.list as usize == id && w.key == key) {
            if mask & WATCH_MASK_CREATE != 0 {
                return Err(EEXIST);
            }
            let old = if mask & WATCH_MASK_ADD != 0 {
                watch.mask
            } else {
                0
            };
            watch.mask = old | events;
            return Ok(watch.number);
        }
        let watch = store.watches.get_mut(count).ok_or(ENOSPC)?;
        self.lists[id].last += 1;
        *watch = Watch {
            key,
            mask: events,
            number: self.lists[id].last,
            list: id as u32,
        };
        self.count += 1;
        Ok(self.lists[id].last)
    }

    pub fn remove(&mut self, id: usize, number: i32) -> Result<()> {
        let count = self.count;
        let store = self.store.as_mut().ok_or(errno::EINVAL)?;
        let mut watches = store.watches[..count].iter();
        let place = watches.position(|w| w.list as usize == id && w.number == number);
        let place = place.ok_or(errno::EINVAL)?;
        self.drop_watch(place);
        self.push(id, number, WATCH_IGNORED, 0, "");
        Ok(())
    }

    pub fn has_paths(&self) -> bool {
        self.count > 0
    }

    /// Whether somebody wants to know about `path`.
    pub fn is_watched(&self, path: &str) -> bool {
        self.wanted(path) != 0
    }

    /// What somebody wants to know about `path`.
    pub fn wanted(&self, path: &str) -> u32 {
        let Some(store) = self.store.as_ref().filter(|_| self.count > 0) else {
            return 0;
        };
        let keys = [key(path), key(split(path).0)];
        store.watches[..self.count]
            .iter()
            .filter(|w| keys.contains(&w.key))
            .fold(0, |all, w| all | w.mask)
    }

    /// `path` was changed: `kinds` are `WATCH_*` for the folder it is in.
    pub fn changed(&mut self, path: &str, kinds: u32, is_dir: bool) {
        let order = [
            WATCH_CREATE,
            WATCH_OPENED,
            WATCH_ACCESS,
            WATCH_MODIFY,
            WATCH_CLOSE_WRITE,
            WATCH_CLOSE_READ,
            WATCH_DELETE,
        ];
        for kind in order {
            if kinds & kind != 0 {
                self.inside(path, kind, is_dir, 0);
                match is_dir && kind & QUIET != 0 {
                    true => self.tell(key(path), kind, kind | WATCH_IS_DIR, 0, ""),
                    false => self.itself(path, kind),
                }
            }
        }
    }

    /// `from` is now `to`. `replaced`: there was a file before.
    pub fn moved(&mut self, from: &str, to: &str, is_dir: bool, replaced: bool) {
        self.cookie = self.cookie.wrapping_add(1).max(1);
        if replaced {
            self.itself(to, WATCH_DELETE);
        }
        self.inside(from, WATCH_MOVED_FROM, is_dir, self.cookie);
        self.inside(to, WATCH_MOVED_TO, is_dir, self.cookie);
        self.itself(from, WATCH_MOVED_FROM);
        // Watches stay with their file.
        let (old, new) = (key(from), key(to));
        for place in 0..self.count {
            if let Some(watch) = self.watch(place).filter(|w| w.key == old) {
                watch.key = new;
            }
        }
    }

    /// Tells those that watch the folder of `path`.
    fn inside(&mut self, path: &str, kind: u32, is_dir: bool, cookie: u32) {
        let (folder, name) = split(path);
        let mask = if is_dir { kind | WATCH_IS_DIR } else { kind };
        self.tell(key(folder), kind, mask, cookie, name);
    }

    /// Tells those that watch `path`.
    fn itself(&mut self, path: &str, kind: u32) {
        let kind = match kind {
            WATCH_CREATE => return,
            WATCH_DELETE => WATCH_DELETE_SELF,
            WATCH_MOVED_FROM => WATCH_MOVE_SELF,
            kind => kind,
        };
        self.tell(key(path), kind, kind, 0, "");
    }

    fn tell(&mut self, key: u64, kind: u32, mask: u32, cookie: u32, name: &str) {
        let mut place = 0;
        while let Some(watch) = self.watch(place).map(|w| *w) {
            place += 1;
            if watch.key != key {
                continue;
            }
            let wanted = watch.mask & kind != 0;
            let id = watch.list as usize;
            if wanted {
                self.push(id, watch.number, mask, cookie, name);
            }
            if kind == WATCH_DELETE_SELF || (wanted && watch.mask & WATCH_ONE_SHOT != 0) {
                self.push(id, watch.number, WATCH_IGNORED, 0, "");
                // Another one is in its place now.
                place -= 1;
                self.drop_watch(place);
            }
        }
    }

    fn push(&mut self, id: usize, watch: i32, mask: u32, cookie: u32, name: &str) {
        let Some(store) = &mut self.store else {
            return;
        };
        let mut event = Event {
            list: id as u32 + 1,
            watch,
            mask,
            cookie,
            len: name.len().min(NAME) as u8,
            name: [0; NAME],
        };
        let len = usize::from(event.len);
        event.name[..len].copy_from_slice(&name.as_bytes()[..len]);
        let list = &mut self.lists[id];
        // The same thing twice in a row is one event, as on Linux.
        if list.unread > 0 {
            let old = &store.events[(list.newest % EVENTS as u64) as usize];
            let same = |e: &Event| (e.list, e.watch, e.mask, e.cookie);
            if same(old) == same(&event) && old.name == event.name {
                return;
            }
        }
        if list.unread == 0 {
            list.first = self.next;
        }
        list.unread += 1;
        list.newest = self.next;
        let place = &mut store.events[(self.next % EVENTS as u64) as usize];
        let pushed_out = core::mem::replace(place, event).list as usize;
        self.next += 1;
        if let Some(other) = pushed_out.checked_sub(1) {
            self.lists[other].unread -= 1;
            self.lists[other].lost = true;
        }
    }

    /// Calls `act` with the places of the events of a list that were not read, in their order, until
    /// it returns `false`.
    fn unread(&mut self, id: usize, mut act: impl FnMut(&mut Event) -> bool) {
        let first = self.lists[id].first;
        let first = first.max(self.next.saturating_sub(EVENTS as u64));
        let Some(store) = &mut self.store else {
            return;
        };
        for number in first..self.next {
            if self.lists[id].unread == 0 {
                return;
            }
            let event = &mut store.events[(number % EVENTS as u64) as usize];
            if event.list as usize != id + 1 {
                continue;
            }
            let more = act(event);
            if event.list == 0 {
                self.lists[id].unread -= 1;
                self.lists[id].first = number + 1;
            }
            if !more {
                return;
            }
        }
    }

    /// Gives events as `read` of `inotify` does, as many as `out` has room for. `EINVAL` if there is
    /// no room for the first one.
    pub fn read(&mut self, id: usize, out: &mut [u8]) -> Result<usize> {
        let mut len = 0;
        let mut full = false;
        if self.lists[id].lost {
            let none = Event {
                list: 0,
                watch: -1,
                mask: WATCH_OVERFLOW,
                cookie: 0,
                len: 0,
                name: [0; NAME],
            };
            match write(&none, out) {
                Some(count) => {
                    len = count;
                    self.lists[id].lost = false;
                }
                None => full = true,
            }
        }
        if !full {
            self.unread(id, |event| {
                match write(event, &mut out[len..]) {
                    Some(count) => {
                        len += count;
                        event.list = 0;
                    }
                    None => full = true,
                }
                !full
            });
        }
        // Those that are left must be told again.
        self.lists[id].told = false;
        match full && len == 0 {
            true => Err(errno::EINVAL),
            false => Ok(len),
        }
    }

    /// How many bytes [`Self::read`] would give.
    pub fn bytes(&mut self, id: usize) -> usize {
        let mut bytes = if self.lists[id].lost { HEAD } else { 0 };
        let mut left = self.lists[id].unread;
        self.unread(id, |event| {
            bytes += size(event);
            left -= 1;
            left > 0
        });
        bytes
    }

    /// The lists whose counter must be made ready, with its serial number.
    pub fn untold(&self) -> impl Iterator<Item = (usize, u32)> {
        let lists = self.lists.iter().enumerate();
        lists
            .filter(|(_, list)| list.has_news() && !list.told)
            .map(|(id, list)| (id, list.serial))
    }

    pub fn told(&mut self, id: usize) {
        self.lists[id].told = true;
    }
}

impl Default for Watches<'_> {
    fn default() -> Self {
        Self::new()
    }
}

/// With the name and zeros behind it.
fn size(event: &Event) -> usize {
    match event.len {
        0 => HEAD,
        len => HEAD + (usize::from(len) + 1).next_multiple_of(HEAD),
    }
}

/// `struct inotify_event`, if there is room for it.
fn write(event: &Event, out: &mut [u8]) -> Option<usize> {
    let size = size(event);
    let (head, name) = out.get_mut(..size)?.split_at_mut(HEAD);
    let numbers = [
        event.watch as u32,
        event.mask,
        event.cookie,
        name.len() as u32,
    ];
    for (place, number) in head.chunks_mut(4).zip(numbers) {
        place.copy_from_slice(&number.to_le_bytes());
    }
    name.fill(0);
    let len = usize::from(event.len);
    name[..len].copy_from_slice(&event.name[..len]);
    Some(size)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: u32 = WATCH_EVENTS;

    fn watches() -> Watches<'static> {
        let mut watches = Watches::new();
        assert!(watches.needs_memory());
        watches.give(Box::leak(Box::new(Store::EMPTY)));
        watches.open(3, 77, 1000, 5).unwrap();
        watches
    }

    /// Number, mask, cookie and name of all events.
    fn read(watches: &mut Watches, id: usize) -> Vec<(i32, u32, u32, String)> {
        let mut out = [0xFF; 4096];
        let expected = watches.bytes(id);
        let len = watches.read(id, &mut out).unwrap();
        assert!(len == expected || len + 300 > out.len());
        let (mut rest, mut found) = (&out[..len], Vec::new());
        while !rest.is_empty() {
            let word = |at: usize| u32::from_le_bytes(rest[at..at + 4].try_into().unwrap());
            let end = 16 + word(12) as usize;
            let name = rest[16..end].split(|b| *b == 0).next().unwrap();
            let name = String::from_utf8(name.to_vec()).unwrap();
            found.push((word(0) as i32, word(4), word(8), name));
            rest = &rest[end..];
        }
        found
    }

    fn event(watch: i32, mask: u32, name: &str) -> (i32, u32, u32, String) {
        (watch, mask, 0, name.into())
    }

    #[test]
    fn folders_and_files_tell_their_changes() {
        let mut all = watches();
        assert_eq!(all.add(3, "user/a", ALL, true), Ok(1));
        assert_eq!(all.add(3, "user/a/file", WATCH_MODIFY, false), Ok(2));
        assert!(all.is_watched("user/a/new") && all.is_watched("user/a"));
        assert!(!all.is_watched("user/a/b/c") && !all.is_watched("user/b"));
        all.changed("user/a/b/c", WATCH_CREATE, false);
        assert_eq!(all.untold().count(), 0);
        all.changed("user/a/file", WATCH_CREATE | WATCH_MODIFY, false);
        all.changed("user/a/b", WATCH_CREATE, true);
        assert_eq!(all.untold().collect::<Vec<_>>(), [(3, 77)]);
        all.told(3);
        assert_eq!(all.untold().count(), 0);
        let expected = [
            event(1, WATCH_CREATE, "file"),
            event(1, WATCH_MODIFY, "file"),
            event(2, WATCH_MODIFY, ""),
            event(1, WATCH_CREATE | WATCH_IS_DIR, "b"),
        ];
        assert_eq!(read(&mut all, 3), expected);
        assert_eq!(read(&mut all, 3), []);
        assert_eq!(all.untold().count(), 0);
    }

    #[test]
    fn the_same_event_comes_once_until_it_is_read() {
        let mut all = watches();
        all.add(3, "a", ALL, true).unwrap();
        for _ in 0..5 {
            all.changed("a/x", WATCH_MODIFY, false);
        }
        assert_eq!(read(&mut all, 3), [event(1, WATCH_MODIFY, "x")]);
        all.changed("a/x", WATCH_MODIFY, false);
        assert_eq!(read(&mut all, 3).len(), 1);
    }

    #[test]
    fn a_watch_moves_with_its_file_and_ends_with_it() {
        let mut all = watches();
        all.add(3, "a", ALL, true).unwrap();
        all.add(3, "b/file", ALL, false).unwrap();
        all.moved("b/file", "a/other", false, false);
        let found = read(&mut all, 3);
        assert_eq!(found[0], (1, WATCH_MOVED_TO, 1, "other".into()));
        assert_eq!(found[1], event(2, WATCH_MOVE_SELF, ""));
        all.changed("a/other", WATCH_DELETE, false);
        let expected = [
            event(1, WATCH_DELETE, "other"),
            event(2, WATCH_DELETE_SELF, ""),
            event(2, WATCH_IGNORED, ""),
        ];
        assert_eq!(read(&mut all, 3), expected);
        assert_eq!(all.remove(3, 2), Err(errno::EINVAL));
        // An editor puts a new file in the place of the old one.
        all.add(3, "a/text", ALL, false).unwrap();
        all.moved("a/new", "a/text", false, true);
        let masks: Vec<_> = read(&mut all, 3).iter().map(|e| (e.0, e.1)).collect();
        let expected = [
            (3, WATCH_DELETE_SELF),
            (3, WATCH_IGNORED),
            (1, WATCH_MOVED_FROM),
            (1, WATCH_MOVED_TO),
        ];
        assert_eq!(masks, expected);
    }

    #[test]
    fn what_programs_say_about_files() {
        let mut all = watches();
        all.add(3, "a", ALL, true).unwrap();
        all.add(3, "b/file", WATCH_ACCESS, false).unwrap();
        assert_eq!(all.wanted("a/x") & QUIET, QUIET);
        assert_eq!(all.wanted("b/file"), WATCH_ACCESS);
        assert_eq!(all.wanted("b/other") | all.wanted("b"), 0);
        all.changed("a/x", QUIET, false);
        all.changed("a", WATCH_OPENED, true);
        all.changed("b/file", QUIET, false);
        let expected = [
            event(1, WATCH_OPENED, "x"),
            event(1, WATCH_ACCESS, "x"),
            event(1, WATCH_CLOSE_WRITE, "x"),
            event(1, WATCH_CLOSE_READ, "x"),
            event(1, WATCH_OPENED | WATCH_IS_DIR, ""),
            event(2, WATCH_ACCESS, ""),
        ];
        assert_eq!(read(&mut all, 3), expected);
    }

    #[test]
    fn requests_change_files() {
        let both = WATCH_MODIFY | WATCH_CLOSE_WRITE;
        let write = |size, before| kinds(MSG_VFS_WRITE_FILE, size, 0, before);
        assert_eq!(write(0, None), WATCH_CREATE);
        assert_eq!(write(5, None), WATCH_CREATE | both);
        assert_eq!(write(0, Some(5)), both);
        assert_eq!(kinds(MSG_VFS_WRITE_AT, 10, 0, Some(20)), WATCH_MODIFY);
        assert_eq!(kinds(MSG_VFS_WRITE_AT, 10, 10, Some(20)), both);
        assert_eq!(kinds(MSG_VFS_SHORTEN, 0, u64::MAX, None), WATCH_CLOSE_WRITE);
        assert_eq!(kinds(MSG_VFS_MKDIR, 0, 0, None), WATCH_CREATE);
        assert_eq!(kinds(MSG_VFS_MKDIR, 0, 0, Some(0)), 0);
    }

    #[test]
    fn masks_and_errors_are_those_of_linux() {
        let mut all = watches();
        assert_eq!(all.add(3, "a", 0, true), Err(errno::EINVAL));
        let only = WATCH_MODIFY | WATCH_ONLY_DIR;
        assert_eq!(all.add(3, "a", only, false), Err(ENOTDIR));
        all.add(3, "a", WATCH_CREATE, true).unwrap();
        let more = WATCH_DELETE | WATCH_MASK_ADD;
        assert_eq!(all.add(3, "a", more, true), Ok(1));
        let new = WATCH_DELETE | WATCH_MASK_CREATE;
        assert_eq!(all.add(3, "a", new, true), Err(EEXIST));
        all.changed("a/x", WATCH_CREATE | WATCH_MODIFY | WATCH_DELETE, false);
        assert_eq!(read(&mut all, 3).len(), 2);
        all.add(3, "a", WATCH_CREATE | WATCH_ONE_SHOT, true)
            .unwrap();
        all.changed("a/x", WATCH_CREATE, false);
        all.changed("a/y", WATCH_CREATE, false);
        let expected = [event(1, WATCH_CREATE, "x"), event(1, WATCH_IGNORED, "")];
        assert_eq!(read(&mut all, 3), expected);
        assert_eq!(all.check(3, 1001, 5), Err(errno::EPERM));
        assert_eq!(all.check(4, 1000, 5), Err(errno::EINVAL));
        assert_eq!(all.open(64, 0, 0, 0), Err(errno::EINVAL));
    }

    #[test]
    fn little_room_and_lost_events() {
        let mut all = watches();
        all.open(9, 1, 1000, 6).unwrap();
        all.add(3, "a", ALL, true).unwrap();
        all.add(9, "b", ALL, true).unwrap();
        all.changed("a/x", WATCH_CREATE | WATCH_MODIFY, false);
        assert_eq!(all.read(3, &mut [0; 31]), Err(errno::EINVAL));
        assert_eq!(all.read(3, &mut [0; 33]), Ok(32));
        assert_eq!(all.untold().count(), 1);
        for number in 0..EVENTS {
            all.changed(&format!("b/{number}"), WATCH_CREATE, false);
        }
        assert_eq!(read(&mut all, 3), [event(-1, WATCH_OVERFLOW, "")]);
        let mut found = Vec::new();
        loop {
            match read(&mut all, 9) {
                more if more.is_empty() => break,
                more => found.extend(more),
            }
        }
        assert_eq!(found.len(), EVENTS);
        assert_eq!(found[EVENTS - 1].3, format!("{}", EVENTS - 1));
        for number in 0..=EVENTS {
            all.changed(&format!("b/{number}"), WATCH_CREATE, false);
        }
        let found = read(&mut all, 9);
        assert_eq!(found[0].1, WATCH_OVERFLOW);
        assert_eq!(found[1].3, "1");
    }

    #[test]
    fn a_new_list_takes_the_place_of_a_lost_one() {
        let mut all = watches();
        all.add(3, "a", ALL, true).unwrap();
        all.changed("a/x", WATCH_CREATE, false);
        all.open(3, 78, 1001, 6).unwrap();
        assert_eq!(all.untold().count(), 0);
        assert!(!all.is_watched("a/x"));
        for number in 0..PATHS {
            all.add(3, &format!("d{number}"), ALL, true).unwrap();
        }
        assert!(all.is_full());
        assert_eq!(all.add(3, "more", ALL, true), Err(ENOSPC));
        assert_eq!(all.users().collect::<Vec<_>>(), [(3, 6)]);
        all.end(3);
        assert!(!all.is_full() && !all.is_watched("d0"));
    }
}
