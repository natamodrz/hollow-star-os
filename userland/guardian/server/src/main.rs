#![no_std]
#![no_main]

//! Guardian (`svc.guardian`): asks an administrator before a program runs with the rights of the
//! system. The rules are in `guardian-core`.
//!
//! What a caller says is only the command. Who it is comes from the kernel, the account from the
//! file server, and the password from the keyboard, in a window that only Guardian can open
//! (`userland/desktop/src/guard.rs`). Everything that the answer is about is read before the
//! question, and nothing is read again after it.
//!
//! It also asks for the firewall whether an application may use the network (`network.rs`).

mod network;
mod programs;
mod question;

use core::fmt::Write;

use guardian_core::access::{self, Asker, Present, Way};
use guardian_core::command::{self, Command, Start};
use guardian_core::files::{self, Refused};
use guardian_core::limits::Limits;
use guardian_core::method::{self, Proof};
use libdelta::delta_abi::{
    GUARDIAN_ASK, GUARDIAN_AWAY, GUARDIAN_BUSY, GUARDIAN_CANCELLED, GUARDIAN_FAILED,
    GUARDIAN_FILES, GUARDIAN_NOT_ADMIN, GUARDIAN_NOT_FOUND, GUARDIAN_OK, GUARDIAN_WAIT,
    GUARDIAN_WRONG, GuardianRequest, IpcMessage, MSG_GUARDIAN_CONFIRM, MSG_GUARDIAN_NETWORK,
    MSG_GUARDIAN_RUN, START_INFO_MAX, SVC_GUARDIAN, errno, signal,
};
use libdelta::{
    Result, Shm, fs, guardian, port_create, port_recv_timeout, port_reply, println, process_status,
    process_user, send_signal, service_register, uptime_ms,
};
use libdelta_ui::Text;
use programs::Program;
use question::Question;
use vfs_core::accounts::{self, Access, Caller, Names, Session};

/// Process number of `init`, above which there is nothing.
const INIT: usize = 1;
/// How often ended programs are looked for.
const SWEEP_MS: usize = 500;
/// Most commands that run at the same time for programs of accounts.
const MOST: usize = 16;
/// How far up the programs above one are looked at.
const DEPTH: usize = 16;

/// An answer: one of `GUARDIAN_*`, and what belongs to it.
type Answer = (u32, u32);

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    match serve() {
        Ok(()) => 0,
        Err(code) => {
            println!("[guard]  Guardian ends: error {code}");
            1
        }
    }
}

fn serve() -> Result<()> {
    let port = port_create(8)?;
    service_register(SVC_GUARDIAN, port)?;
    let mut server = Server {
        port,
        limits: Limits::default(),
        running: [None; MOST],
        asks: false,
    };
    loop {
        server.sweep();
        let idle = server.running.iter().all(Option::is_none);
        // Without a limit if nothing runs.
        server.next(if idle { 0 } else { SWEEP_MS });
    }
}

pub struct Server {
    port: usize,
    limits: Limits,
    /// Programs that asked, and the ones that run for them.
    running: [Option<(usize, usize)>; MOST],
    /// A question is on the screen.
    asks: bool,
}

/// Where a program was started.
struct Origin {
    asker: Asker,
    /// The names of the programs above it and its own, as they call themselves.
    line: Text<160>,
}

/// Whether the file server says that `password` belongs to the account.
fn is_password(name: &str, password: &str) -> Result<bool> {
    match fs::check_password(name, password) {
        Ok(()) => Ok(true),
        Err(errno::EACCES) => Ok(false),
        Err(code) => Err(code),
    }
}

impl Server {
    /// Answers the next request, if one comes within `ms` milliseconds (0: waits for it).
    fn next(&mut self, ms: usize) {
        let Ok(mut msg) = port_recv_timeout(self.port, ms) else {
            return;
        };
        if msg.tag == MSG_GUARDIAN_NETWORK {
            // From the network server, which does not wait. Others could only annoy.
            return match process_user(msg.sender_pid as usize) {
                Ok(0) => self.network(msg.flags as usize),
                _ => self.answer(&msg, (GUARDIAN_NOT_ADMIN, 0)),
            };
        }
        let mut data = msg.data;
        // The password does not stay in memory.
        clear(&mut msg.data);
        let Some(request) = GuardianRequest::read(&data) else {
            return self.answer(&msg, (GUARDIAN_FAILED, errno::EINVAL as u32));
        };
        match msg.tag {
            MSG_GUARDIAN_CONFIRM => {
                let answer = self.confirm(msg.sender_pid as usize, &request);
                self.answer(&msg, answer);
            }
            MSG_GUARDIAN_RUN => self.run(&msg, &request),
            _ => self.answer(&msg, (GUARDIAN_FAILED, errno::ENOSYS as u32)),
        }
        clear(&mut data);
    }

    fn answer(&self, msg: &IpcMessage, (code, number): Answer) {
        let mut reply = IpcMessage::from_bytes(msg.tag, &number.to_le_bytes());
        reply.flags = code;
        let _ = port_reply(msg, &reply);
    }

    /// For the login screen: whether the password is right.
    fn confirm(&mut self, sender: usize, request: &GuardianRequest) -> Answer {
        if process_user(sender) != Ok(0) {
            return (GUARDIAN_NOT_ADMIN, 0);
        }
        let file = fs::read(accounts::LIST);
        let text = file.as_deref().map_or("", text_of);
        self.check(text, request.name, Proof::Password(request.password))
    }

    /// Whether `proof` is right for the account, counting the wrong ones.
    fn check(&mut self, text: &str, name: &str, proof: Proof) -> Answer {
        let Some(account) = accounts::find(text, name) else {
            return (GUARDIAN_WRONG, 0);
        };
        let now = uptime_ms();
        let wait = self.limits.wait_password(name, now);
        if wait > 0 {
            return (GUARDIAN_WAIT, wait as u32);
        }
        let right = match method::confirm(&account, proof, &is_password) {
            Ok(right) => right,
            Err(code) => return (GUARDIAN_FAILED, code as u32),
        };
        self.limits.tried(name, now, right);
        match right {
            true => (GUARDIAN_OK, 0),
            false => (GUARDIAN_WRONG, 0),
        }
    }

    fn run(&mut self, msg: &IpcMessage, request: &GuardianRequest) {
        let sender = msg.sender_pid as usize;
        // Copied before anything in it is looked at, as the caller could change it any time.
        let mut info = [0; START_INFO_MAX];
        let len = request.len as usize;
        let copied = Shm::open(request.shm as usize).ok().and_then(|memory| {
            let place = info.get_mut(..len)?;
            place.copy_from_slice(memory.get(..len)?);
            Some(())
        });
        let command = copied.and_then(|()| Command::read(&info[..len]));
        let Some(command) = command else {
            return self.answer(msg, (GUARDIAN_FAILED, errno::EINVAL as u32));
        };
        let Ok(origin) = origin(sender) else {
            return self.answer(msg, (GUARDIAN_FAILED, errno::ESRCH as u32));
        };
        let file = fs::read(accounts::LIST);
        let text = file.as_deref().map_or("", text_of);
        let session = fs::session();
        let present = session.as_ref().map(|session| Present {
            name: session.name(),
            admin: session.admin,
            user: session.user,
        });
        let way = match access::way(origin.asker, present, text) {
            Ok(way) => way,
            Err(code) => return self.answer(msg, (code, 0)),
        };
        // A name or password from a program of an account is not even looked at.
        if let Way::Console(account) = &way
            && account.has_password()
        {
            if request.name.is_empty() {
                let mut reply = IpcMessage::from_bytes(msg.tag, account.name.as_bytes());
                reply.flags = GUARDIAN_ASK;
                let _ = port_reply(msg, &reply);
                return;
            }
            let proof = Proof::Password(request.password);
            let answer = match request.name == account.name {
                true => self.check(text, account.name, proof),
                false => (GUARDIAN_WRONG, 0),
            };
            if answer.0 != GUARDIAN_OK {
                return self.answer(msg, answer);
            }
        }
        let caller = match (&way, &session) {
            (Way::Window(account), _) => {
                Session::new(account.name, account.admin).map_or(Caller::Nobody, Caller::Account)
            }
            _ => Caller::System,
        };
        let name = match &way {
            Way::Window(account) | Way::Console(account) => account.name,
            Way::Free => session.as_ref().map_or("", |session| session.name()),
        };
        let (program, start) = match prepare(&command, &caller, text, name) {
            Ok(ready) => ready,
            Err(answer) => return self.answer(msg, answer),
        };
        if let Way::Window(account) = &way {
            if self.asks {
                return self.answer(msg, (GUARDIAN_BUSY, 0));
            }
            let now = uptime_ms();
            let wait = self.limits.wait_window(account.name, now);
            if wait > 0 {
                return self.answer(msg, (GUARDIAN_WAIT, wait as u32));
            }
            let Asker::Account(user) = origin.asker else {
                return self.answer(msg, (GUARDIAN_AWAY, 0));
            };
            self.asks = true;
            let question = Question {
                command: &command,
                program: &program,
                asker: &origin.line,
                sender,
                user,
                account,
            };
            let code = question.ask(self);
            self.asks = false;
            println!(
                "[guard]  {} for {}: {}",
                program.path.as_str(),
                account.name,
                word(code)
            );
            if code != GUARDIAN_OK {
                return self.answer(msg, (code, 0));
            }
            // The account may have left while the last key was on its way.
            if fs::session().is_none_or(|now| now.user != user || !now.admin) {
                return self.answer(msg, (GUARDIAN_AWAY, 0));
            }
        }
        let started = guardian::spawn_for(sender, program.name(), &program.elf, start.as_bytes());
        let answer = match started {
            Ok(pid) => {
                let free = self.running.iter_mut().find(|place| place.is_none());
                if let Some(place) = free {
                    *place = Some((sender, pid));
                }
                (GUARDIAN_OK, pid as u32)
            }
            Err(code) => (GUARDIAN_FAILED, code as u32),
        };
        self.answer(msg, answer);
    }

    /// Ends programs whose `sudo` is gone, as with a closed terminal: nobody could stop them.
    fn sweep(&mut self) {
        for place in &mut self.running {
            let Some((sudo, program)) = *place else {
                continue;
            };
            if process_user(program).is_err() {
                *place = None;
            } else if process_user(sudo).is_err() {
                let _ = send_signal(program as isize, signal::HUP);
                *place = None;
            }
        }
    }
}

/// Reads the program and makes what it gets at its start.
fn prepare(
    command: &Command,
    caller: &Caller,
    accounts: &str,
    name: &str,
) -> core::result::Result<(Program, Start), Answer> {
    let failed = |code: isize| (GUARDIAN_FAILED, code as u32);
    let program = programs::find(command).map_err(|code| match code {
        errno::ENOENT => (GUARDIAN_NOT_FOUND, 0),
        code => failed(code),
    })?;
    let names = Names::read(accounts);
    let may = |path: &str, writes: bool| {
        let access = if writes { Access::Write } else { Access::Read };
        accounts::allowed(caller, &names, path, access)
    };
    let mut passed = guardian_core::Buffer::<1024>::default();
    let all = command.variable("DELTA_FDS").unwrap_or("");
    files::pass(all, may, &mut passed).map_err(|refused| match refused {
        Refused::File => (GUARDIAN_FILES, 0),
        Refused::NoRoom => failed(errno::EINVAL),
    })?;
    let path = program.path.as_str();
    let start = command::start(command, path, program.tool, name, passed.as_str());
    let start = start.map_err(|_| failed(errno::EINVAL))?;
    Ok((program, start))
}

/// Who asks, from what the kernel knows about the program and those above it.
fn origin(sender: usize) -> Result<Origin> {
    let user = process_user(sender)?;
    let mut names = [Text::<48>::default(); DEPTH];
    let mut count = 0;
    let (mut pid, mut console) = (sender, false);
    while let Some(place) = names.get_mut(count) {
        let Ok((status, _)) = process_status(pid, &mut []) else {
            break;
        };
        // What works for the system started the first program of the account.
        if status.user != user {
            break;
        }
        let name = &status.name[..usize::from(status.name_len).min(status.name.len())];
        let name = text_of(name);
        let _ = command::show(name, place);
        count += 1;
        let parent = status.parent as usize;
        console = parent == INIT && name == "shell";
        if parent <= INIT {
            break;
        }
        pid = parent;
    }
    let mut line = Text::default();
    // The latest ones, if there are too many.
    let shown = count.min(4);
    for (i, name) in names[..shown].iter().rev().enumerate() {
        let _ = write!(line, "{}{}", if i > 0 { " > " } else { "" }, &**name);
    }
    let asker = match user {
        0 if console => Asker::Console,
        0 => Asker::System,
        user => Asker::Account(user),
    };
    Ok(Origin { asker, line })
}

/// For the system log.
fn word(code: u32) -> &'static str {
    match code {
        GUARDIAN_OK => "allowed",
        GUARDIAN_CANCELLED => "refused",
        GUARDIAN_WRONG => "wrong passwords",
        _ => "not answered",
    }
}

fn text_of(bytes: &[u8]) -> &str {
    core::str::from_utf8(bytes).unwrap_or("")
}

/// Overwrites a password so that the compiler does not leave it out.
fn clear(bytes: &mut [u8]) {
    bytes.fill(0);
    core::hint::black_box(bytes);
}
