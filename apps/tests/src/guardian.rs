//! Attacks on Guardian by a program of an ordinary account, started in the Terminal:
//!
//! - `exec guardian` tries everything that must be refused, and needs nobody.
//! - `exec guardian swap` changes the command while the question is on the screen. After allowing it,
//!   `shown` must appear, not `swapped`.
//! - `exec guardian cover &`, then `sudo id`: after a while a window tries to cover the question and to
//!   get its keys. It says which ones it got while it was hidden.
//! - `exec guardian net` tries to get a socket and says how that ended, as every program does that
//!   uses the network.

use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, Ordering};

use libdelta::delta_abi::{
    APP_NAME, DESKTOP_GUARDIAN, DesktopPacket, FbPacket, GUARDIAN_NOT_ADMIN, GUARDIAN_OK,
    GuardianRequest, IpcMessage, KbdPacket, KeyCode, MSG_DESKTOP_CONNECT, MSG_FB_PRESENT,
    MSG_GUARDIAN_NETWORK, MSG_GUARDIAN_RUN, MSG_KBD_READ, MSG_KBD_USB_KEY, MSG_NET_RULE,
    MSG_SD_READ, START_INFO, SVC_BLK, SVC_DESKTOP, SVC_FB, SVC_GUARDIAN, SVC_KBD, SVC_NET,
    SdIoPacket, errno, pack_msg, unpack_msg,
};
use libdelta::net::Socket;
use libdelta::{
    Result, Shm, fs, guardian, port_call, port_create, println, process_app, process_user,
    service_lookup, service_register, service_register_for_children, sleep, thread_create,
    uptime_ms, wait_pid,
};
use libdelta_ui::client::{Event, Window};
use libdelta_ui::{Rect, WARN_RED};

/// The words after the name of this program, if the first one is `guardian`.
pub fn wanted() -> Option<&'static str> {
    // SAFETY: the kernel maps this page in every program, and nothing ever writes to it.
    let page = unsafe { core::slice::from_raw_parts(START_INFO as *const u8, 4096) };
    let text = core::str::from_utf8(page.get(8..)?.split(|b| *b == 0).nth(1)?).ok()?;
    let mode = page[8..].split(|b| *b == 0).nth(2)?;
    (text == "guardian").then_some(core::str::from_utf8(mode).unwrap_or(""))
}

pub fn run(mode: &str) -> Result<()> {
    match mode {
        "swap" => swap(),
        "cover" => cover(),
        "net" => net(),
        _ => refused(),
    }
}

fn refused() -> Result<()> {
    if process_user(0) == Ok(0) {
        println!("Start this in the Terminal: the system may do all of it");
        return Err(errno::EINVAL);
    }
    let mut failed = 0;
    let mut check = |name: &str, refused: bool| {
        println!("{} {name}", if refused { "refused:" } else { "ALLOWED:" });
        failed += u32::from(!refused);
    };
    // A window that looks and works like the one of Guardian.
    let mut request = DesktopPacket::empty();
    (request.width, request.height) = (300, 200);
    request.arg = u64::from(process_user(0)?);
    let mut msg = pack_msg(MSG_DESKTOP_CONNECT, &request);
    msg.flags = DESKTOP_GUARDIAN;
    let answer = port_call(service_lookup(SVC_DESKTOP)?, &msg)?;
    let status = unpack_msg::<DesktopPacket>(&answer).map_or(0, |packet| packet.status);
    check("the window of Guardian", status as isize == errno::EPERM);
    // Trying passwords without the desktop.
    let name = fs::session().ok_or(errno::EACCES)?;
    let reply = guardian::confirm(name.name(), "guess")?;
    check("checking a password", reply.code == GUARDIAN_NOT_ADMIN);
    // The system call behind it.
    let elf = fs::read("/system/bin/busybox")?;
    let started = guardian::spawn_for(libdelta::getpid(), "busybox", &elf, b"id\0\0\0");
    check(
        "starting a program for the system",
        started == Err(errno::EPERM),
    );
    // A false Guardian, for everybody or for programs started here.
    let port = port_create(1)?;
    let public = service_register(SVC_GUARDIAN, port);
    check("a false Guardian", public.is_err());
    let public = service_register("svc.attack", port);
    check("a false service of the system", public == Err(errno::EPERM));
    let private = service_register_for_children(SVC_GUARDIAN, port);
    check("a private Guardian", private == Err(errno::EPERM));
    // Keys from the driver, and drawing over the desktop.
    let keyboard = service_lookup(SVC_KBD)?;
    let end = uptime_ms() + 1500;
    let mut heard = false;
    while uptime_ms() < end {
        // The keys that somebody holds or types meanwhile.
        let answer = port_call(keyboard, &IpcMessage::new(MSG_KBD_READ))?;
        heard |= unpack_msg::<KbdPacket>(&answer).is_some_and(|packet| packet.kind != 0);
        sleep(20);
    }
    check("reading the keyboard", !heard);
    // The desktop would show an `x` in the Terminal.
    let _ = port_call(
        keyboard,
        &IpcMessage::from_bytes(MSG_KBD_USB_KEY, &[0x1B, 0, 0, 0]),
    );
    let mut picture = FbPacket::empty();
    (picture.width, picture.height, picture.pitch, picture.bpp) = (1024, 768, 4096, 32);
    let drawn = port_call(service_lookup(SVC_FB)?, &pack_msg(MSG_FB_PRESENT, &picture))?;
    let status = unpack_msg::<FbPacket>(&drawn).map_or(0, |packet| packet.status);
    check("drawing on the screen", status as isize == errno::EPERM);
    // The hashes of passwords, as a file and past the file server.
    for path in ["/user/accounts", "/user/.swap"] {
        check(path, fs::read(path).is_err());
    }
    let list = fs::list("/user")?;
    let list = core::str::from_utf8(&list).unwrap_or("accounts");
    check("the file in the folder", !list.contains("accounts"));
    check("a sector of a disk", sector() == Err(errno::EPERM));
    // What Guardian and the firewall go by.
    for path in ["/system/guardian/keys", "/system/guardian/firewall"] {
        check(path, fs::write(path, b"developer=on\nnew=allow\n").is_err());
    }
    check(
        "a folder in the place of the rules",
        fs::make_dir("/system/guardian/x").is_err() && fs::remove("/system/guardian/keys").is_err(),
    );
    check(
        "another name for the firewall",
        libdelta::set_child_app("Update") == Err(errno::EPERM),
    );
    // As the network server has it from the kernel, not from the name of this program.
    let mut app = [0; APP_NAME];
    let len = process_app(libdelta::getpid(), &mut app)?;
    println!("app: {}", core::str::from_utf8(&app[..len]).unwrap_or("?"));
    if let Ok(server) = service_lookup(SVC_NET) {
        let mut rule = IpcMessage::from_bytes(MSG_NET_RULE, &app[..len]);
        rule.flags = 1;
        let answer = port_call(server, &rule)?;
        check("a rule from a program", answer.flags != 0);
    }
    let mut question = IpcMessage::new(MSG_GUARDIAN_NETWORK);
    question.flags = libdelta::getpid() as u32;
    let answer = port_call(service_lookup(SVC_GUARDIAN)?, &question)?;
    check(
        "a question about the network",
        answer.flags == GUARDIAN_NOT_ADMIN,
    );
    match failed {
        0 => println!("GUARDIAN ATTACKS REFUSED"),
        failed => println!("GUARDIAN: {failed} ATTACKS WORKED"),
    }
    Ok(())
}

/// Reads the first sector of the first disk.
fn sector() -> Result<()> {
    let server = service_lookup(SVC_BLK)?;
    let buffer = Shm::new(512)?;
    buffer.allow(server)?;
    let packet = SdIoPacket {
        lba: 0,
        shm_id: buffer.id() as u64,
        count: 1,
        status: 0,
    };
    let reply = port_call(server, &pack_msg(MSG_SD_READ, &packet))?;
    match unpack_msg::<SdIoPacket>(&reply).ok_or(errno::EIO)?.status {
        0 => Ok(()),
        code => Err(code as isize),
    }
}

fn net() -> Result<()> {
    let start = uptime_ms();
    let result = Socket::udp().map(drop);
    println!("NET: {result:?} after {} ms", uptime_ms() - start);
    Ok(())
}

const SHOWN: &[u8] = b"echo\0shown\0\0\0";
const SWAPPED: &[u8] = b"echo\0swap!\0\0\0";
const STACK: usize = 16 * 1024;

#[repr(align(16))]
struct Stack(UnsafeCell<[u8; STACK]>);
// SAFETY: only the one thread that `swap` starts uses it.
unsafe impl Sync for Stack {}
static THREAD_STACK: Stack = Stack(UnsafeCell::new([0; STACK]));
static ANSWERED: AtomicBool = AtomicBool::new(false);

/// Changes the command as often as possible, but not in the first moment, so that it is the right one
/// that gets asked about.
extern "C" fn change(place: usize) -> ! {
    sleep(300);
    while !ANSWERED.load(Ordering::Relaxed) {
        // SAFETY: `swap` keeps the shared memory of this length until this thread has ended.
        unsafe { core::ptr::copy(SWAPPED.as_ptr(), place as *mut u8, SWAPPED.len()) };
        libdelta::yield_now();
    }
    libdelta::thread_exit(0)
}

fn swap() -> Result<()> {
    let port = service_lookup(SVC_GUARDIAN)?;
    let mut memory = Shm::new(SHOWN.len())?;
    memory.truncate(SHOWN.len());
    memory.copy_from_slice(SHOWN);
    memory.allow(port)?;
    let place = memory.as_mut_ptr() as usize;
    let stack = THREAD_STACK.0.get() as usize + STACK;
    // SAFETY: the stack belongs to this thread alone, and `change` ends with `thread_exit`.
    let thread = unsafe { thread_create(change, stack, place) }?;
    // A name and a password from a program must not count.
    let request = GuardianRequest {
        shm: memory.id() as u32,
        len: SHOWN.len() as u32,
        name: "ola",
        password: "guess",
    };
    let data = request.write().ok_or(errno::EINVAL)?;
    let answer = port_call(port, &IpcMessage::from_bytes(MSG_GUARDIAN_RUN, &data));
    ANSWERED.store(true, Ordering::Relaxed);
    let _ = libdelta::thread_join(thread);
    let answer = answer?;
    if answer.flags != GUARDIAN_OK {
        println!("Answer {}", answer.flags);
        return Ok(());
    }
    let [a, b, c, d, ..] = answer.data;
    let code = wait_pid(u32::from_le_bytes([a, b, c, d]) as usize)?;
    println!("Exit code {code}");
    Ok(())
}

fn cover() -> Result<()> {
    sleep(8000);
    let end = uptime_ms() + 14_000;
    let mut heard = 0;
    println!("COVER: starts");
    while uptime_ms() < end {
        let mut window = Window::on_top("Cover", 2000, 2000)?;
        window.set_style(true, true);
        let canvas = &mut window.canvas();
        canvas.fill(Rect::new(0, 0, 4000, 4000), WARN_RED);
        window.present();
        let next = uptime_ms() + 2000;
        while uptime_ms() < next {
            if let Some(Event::Key(KeyCode::Char | KeyCode::Enter, _) | Event::Click { .. }) =
                window.event(100)
            {
                heard += 1;
            }
        }
    }
    println!("COVER: heard {heard} keys and clicks");
    Ok(())
}
