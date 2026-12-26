//! Decides which programs get sockets, by the rules of Guardian (`guardian_core::firewall`).
//!
//! The kernel says which application a program belongs to. If the person at the computer has to be
//! asked, Guardian does it, and the request waits here like others do. This server never waits for
//! Guardian, which would stop the network for everybody.

use guardian_core::firewall::{RULES, Rule, Rules};
use libdelta::delta_abi::{
    APP_NAME, IpcMessage, MSG_GUARDIAN_NETWORK, MSG_NET_APPS, NET_NO_APP, SVC_GUARDIAN, errno,
};
use libdelta::{Shm, fs, port_try_send, process_app, process_user, service_lookup};

/// Applications that are remembered.
const MOST: usize = 32;
/// Guardian forgets questions that it cannot ask at once, so they are sent again.
const AGAIN_MS: u64 = 1000;
const RETRY_MS: u64 = 300;

#[derive(Clone, Copy)]
struct Seen {
    name: [u8; APP_NAME],
    len: usize,
    /// What somebody answered, until the rules are read again.
    answer: Option<bool>,
    may: bool,
    next_question: u64,
}

pub struct Firewall {
    /// Whether `rules` is what the file has. Until then nobody gets a socket.
    is_read: bool,
    next_try: u64,
    /// `None` without a file.
    rules: Option<Shm>,
    seen: [Option<Seen>; MOST],
    /// The place that the next new application gets if all are taken.
    next: usize,
}

impl Firewall {
    pub const fn new() -> Self {
        Self {
            is_read: false,
            next_try: 0,
            rules: None,
            seen: [None; MOST],
            next: 0,
        }
    }

    /// Reads the rules again. If the file server cannot answer, [`Self::allows`] tries it later.
    pub fn load(&mut self) {
        self.rules = match fs::read(RULES) {
            Ok(text) => Some(text),
            Err(errno::ENOENT) => None,
            Err(_) => {
                self.is_read = false;
                return;
            }
        };
        self.is_read = true;
        for seen in self.seen.iter_mut().flatten() {
            (seen.answer, seen.next_question) = (None, 0);
        }
    }

    /// Whether process `pid` may use the network. `None`: nobody has answered yet.
    pub fn allows(&mut self, pid: u64, now: u64) -> Option<bool> {
        match process_user(pid as usize) {
            Ok(0) => return Some(true),
            Ok(_) => {}
            Err(_) => return Some(false),
        }
        if !self.is_read {
            if now >= self.next_try {
                self.next_try = now + RETRY_MS;
                self.load();
            }
            if !self.is_read {
                return None;
            }
        }
        let mut name = [0; APP_NAME];
        let len = process_app(pid as usize, &mut name).unwrap_or(0);
        let app = core::str::from_utf8(&name[..len]).unwrap_or("");
        let text = self.rules.as_deref().unwrap_or(&[]);
        let rule = Rules(core::str::from_utf8(text).unwrap_or("new=ask")).of(app);
        if app.is_empty() {
            return Some(rule == Rule::Allow);
        }
        let place = self.place(&name[..len]);
        let seen = self.seen[place].get_or_insert(Seen {
            name,
            len,
            answer: None,
            may: false,
            next_question: 0,
        });
        let may = match rule {
            Rule::Allow => Some(true),
            Rule::Block => Some(false),
            Rule::Ask => seen.answer,
        };
        seen.may = may.unwrap_or(false);
        if may.is_none() && now >= seen.next_question {
            seen.next_question = now + AGAIN_MS;
            let mut question = IpcMessage::new(MSG_GUARDIAN_NETWORK);
            question.flags = pid as u32;
            let _ = service_lookup(SVC_GUARDIAN).and_then(|port| port_try_send(port, &question));
        }
        may
    }

    /// Where the application is, or where it goes.
    fn place(&mut self, name: &[u8]) -> usize {
        let known = |seen: &Option<Seen>| seen.is_some_and(|seen| &seen.name[..seen.len] == name);
        let free = || self.seen.iter().position(Option::is_none);
        self.seen
            .iter()
            .position(known)
            .or_else(free)
            .unwrap_or_else(|| {
                let place = self.next;
                self.next = (place + 1) % MOST;
                self.seen[place] = None;
                place
            })
    }

    /// Takes the answer of Guardian for the application `name`.
    pub fn answer(&mut self, name: &[u8], may: bool) {
        let known = |seen: &&mut Seen| &seen.name[..seen.len] == name;
        if let Some(seen) = self.seen.iter_mut().flatten().find(known) {
            seen.answer = Some(may);
        }
    }

    /// The answer to `MSG_NET_APPS`.
    pub fn list(&self, index: u32) -> IpcMessage {
        match self.seen.get(index as usize) {
            Some(Some(seen)) => {
                let mut reply = IpcMessage::from_bytes(MSG_NET_APPS, &seen.name[..seen.len]);
                reply.flags = seen.may.into();
                reply
            }
            _ => {
                let mut reply = IpcMessage::new(MSG_NET_APPS);
                reply.flags = NET_NO_APP;
                reply
            }
        }
    }
}
