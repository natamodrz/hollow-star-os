//! The command `lin-compat`: turns on programs made for Linux, installs systems whose files they
//! see, and changes what `linux` does without options. The program Linux does the same in a window.

#![no_std]
#![no_main]

extern crate libdelta_posix;

use core::ffi::{CStr, c_char, c_int, c_void};
use core::fmt::{self, Write};

use libdelta::delta_abi::errno;
use libdelta::{fs, uptime_ms};
use libdelta_ui::Text;
use libdelta_ui::linux::{self, Root};
use linux_manager::files::{self, Path};
use linux_manager::install::{self, Offer};
use linux_manager::options::{self, CHOICES, Options};
use linux_manager::systems::{self, Partitions, State, System};
use linux_manager::{Failure, Step};

unsafe extern "C" {
    fn write(fd: c_int, data: *const c_void, count: usize) -> isize;
    fn read(fd: c_int, data: *mut c_void, count: usize) -> isize;
    fn isatty(fd: c_int) -> c_int;
    fn getcwd(buffer: *mut c_char, size: usize) -> *mut c_char;
    fn execve(path: *const c_char, argv: *const *const c_char, envp: *const *const c_char)
    -> c_int;
}

const USAGE: &str = "\
Usage: lin-compat [command]
Turns on programs made for Linux and looks after the systems whose files they see.
  status                       what is on and in use (also without a command)
  on | off                     let the programs run or not, also after a restart
  list                         systems on this computer, and those to download
  install [system] [folder]    install one: a name from the list, an address or
                               a file (tar, tar.gz, tar.xz). Asks for what is missing
  copy <folder>                copy the system in use there
  use <system>                 use another one: its number from the list or its folder
  remove <system>              delete one with everything in it
  set [option] [value]         change what programs get, or show it
  update | mesa | full         run linux -u, -m or -f
The program linux runs a program: see linux --help.";

const MOST_SYSTEMS: usize = 16;
const MOST_OFFERS: usize = 16;
const MOST_PLACES: usize = 8;
/// Time between two lines about the progress.
const PROGRESS_MS: u64 = 200;

struct Out(c_int);

impl Write for Out {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let mut rest = text.as_bytes();
        while !rest.is_empty() {
            // SAFETY: the pointer and length come from a live slice.
            let done = unsafe { write(self.0, rest.as_ptr().cast(), rest.len()) };
            if done <= 0 {
                return Err(fmt::Error);
            }
            rest = &rest[done as usize..];
        }
        Ok(())
    }
}

/// Prints a line at once, so that it stays together.
fn print(fd: c_int, line: fmt::Arguments, end: &str) {
    let mut text = Text::<1024>::default();
    let _ = text.write_fmt(line);
    text.push_str(end);
    let _ = Out(fd).write_str(&text);
}

macro_rules! say {
    ($($arg:tt)*) => { print(1, format_args!($($arg)*), "\n") };
}

macro_rules! complain {
    ($($arg:tt)*) => { print(2, format_args!("lin-compat: {}", format_args!($($arg)*)), "\n") };
}

/// Asks for a line. Empty at the end of the input.
fn ask(question: &str) -> Text<240> {
    print(1, format_args!("{question}"), " ");
    let mut line = [0u8; 240];
    // SAFETY: the pointer and length come from a live array.
    let len = unsafe { read(0, line.as_mut_ptr().cast(), line.len()) };
    let line = &line[..usize::try_from(len).unwrap_or(0)];
    Text::from(core::str::from_utf8(line).unwrap_or("").trim())
}

fn is_terminal() -> bool {
    // SAFETY: only looks at the descriptors.
    unsafe { isatty(0) != 0 && isatty(1) != 0 }
}

/// Shows how far something is, in one line.
fn progress() -> impl FnMut(Step) -> bool {
    let shows = is_terminal();
    let (mut last, mut before) = (0, "");
    move |step| {
        let (text, part) = step.describe();
        if !shows {
            if text != before {
                say!("{text}...");
            }
        } else if uptime_ms() - last >= PROGRESS_MS || text != before {
            last = uptime_ms();
            print(1, format_args!("\r{text}: {}%  \x1b[K", part / 10), "");
        }
        before = text;
        true
    }
}

fn end_progress() {
    if is_terminal() {
        print(1, format_args!("\r\x1b[K"), "");
    }
}

type Done = Result<(), Failure>;

/// # Safety
///
/// `argv` holds `argc` strings that end with zero, as `libdelta-posix` gives them, and `envp` is the
/// list of the variables.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn main(
    argc: c_int,
    argv: *const *const c_char,
    envp: *const *const c_char,
) -> c_int {
    let mut list = [""; 4];
    let count = argc.max(0) as usize;
    for (i, place) in list.iter_mut().enumerate().take(count) {
        // SAFETY: libdelta-posix gives `argc` strings that end with zero and live until `main`
        // returns.
        let text = unsafe { CStr::from_ptr(*argv.add(i)) };
        *place = text.to_str().unwrap_or("");
    }
    let [_, command, first, second] = list;
    if cfg!(target_arch = "x86") {
        complain!("programs made for Linux need a computer with 64 bits");
        return 1;
    }
    let result = match command {
        "" | "status" => status(),
        "on" => switch(true),
        "off" => switch(false),
        "list" => show_list(),
        "install" => install(first, second),
        "copy" if !first.is_empty() => copy(first),
        "use" if !first.is_empty() => select(first),
        "remove" if !first.is_empty() => remove(first),
        "set" => set(first, second),
        "update" => return run_linux(c"-u", envp),
        "mesa" => return run_linux(c"-m", envp),
        "full" => return run_linux(c"-f", envp),
        "help" | "-h" | "--help" => {
            say!("{USAGE}");
            return 0;
        }
        _ => {
            print(2, format_args!("{USAGE}"), "\n");
            return 2;
        }
    };
    match result {
        Ok(()) => 0,
        Err(failure) => {
            complain!("{}", &*failure.describe());
            1
        }
    }
}

/// Goes on as `linux` with this option.
fn run_linux(option: &CStr, envp: *const *const c_char) -> c_int {
    let name = c"/system/bin/linux";
    let arguments = [name.as_ptr(), option.as_ptr(), core::ptr::null()];
    // SAFETY: all strings end with zero and both lists with a null pointer.
    unsafe { execve(name.as_ptr(), arguments.as_ptr(), envp) };
    complain!("{} did not start", linux::PROGRAM);
    1
}

fn all_systems(partitions: &Partitions) -> ([System; MOST_SYSTEMS], usize) {
    systems::list(partitions)
}

fn status() -> Done {
    let on = if options::is_switched_on() {
        "on"
    } else {
        "off"
    };
    say!("Programs made for Linux: {on}");
    let root = linux::root();
    match systems::state(&root) {
        State::Ready => say!("System in use: {} in {}", &*systems::name(&root), &*root),
        State::Unfinished => say!("System in use: not complete, in {}", &*root),
        _ => say!("System in use: none. Install one with: lin-compat install"),
    }
    set("", "")
}

fn switch(on: bool) -> Done {
    let saved = options::switch(on)?;
    say!(
        "Programs made for Linux are {}{}.",
        if on { "on" } else { "off" },
        if saved {
            ""
        } else {
            " until the computer restarts"
        }
    );
    Ok(())
}

fn show_systems() -> usize {
    let (list, count) = all_systems(&Partitions::now());
    let mut shown = 0;
    for (i, system) in list[..count].iter().enumerate() {
        let state = match system.state {
            State::Ready if i == 0 => "in use",
            State::Ready => "",
            State::Unfinished => "not complete",
            // The place where one would be used.
            _ => continue,
        };
        let number = i + 1;
        say!(
            "{number:>3}  {:<34} {:<30} {state}",
            &*system.name,
            &*system.root
        );
        shown += 1;
    }
    shown
}

fn show_offers(offers: &[Offer]) {
    for offer in offers {
        let (id, name) = (&*offer.id, &*offer.name);
        say!("     {id:<12} {name:<24} {} MiB", offer.mib);
    }
}

fn show_list() -> Done {
    say!("On this computer:");
    if show_systems() == 0 {
        say!("     nothing yet");
    }
    let (offers, count) = install::offers::<MOST_OFFERS>();
    say!("To download with lin-compat install <name>:");
    show_offers(&offers[..count]);
    Ok(())
}

/// The folder of a system: its number in the list, or a path.
fn find(name: &str) -> Result<Root, Failure> {
    let (list, count) = all_systems(&Partitions::now());
    if let Ok(number) = name.parse::<usize>() {
        let system = list[..count].get(number.wrapping_sub(1));
        return Ok(system.ok_or(Failure::Code(errno::ENOENT))?.root);
    }
    whole_folder(name)
}

/// A path from the root folder on.
fn whole(path: &str) -> Result<Path, Failure> {
    if path.starts_with('/') {
        return Ok(Path::from(path));
    }
    let mut folder = [0; 256];
    // SAFETY: the pointer and length come from a live array.
    if unsafe { getcwd(folder.as_mut_ptr(), folder.len()) }.is_null() {
        return Err(Failure::Path);
    }
    // SAFETY: `getcwd` has put a zero behind the path.
    let folder = unsafe { CStr::from_ptr(folder.as_ptr()) };
    let folder = folder.to_str().map_err(|_| Failure::Path)?;
    let path = path.trim_start_matches("./");
    Ok(files::joined(folder.trim_end_matches('/'), path)?)
}

fn whole_folder(path: &str) -> Result<Root, Failure> {
    let path = whole(path)?;
    let path = path.trim_end_matches('/');
    match systems::is_place(path) {
        true => Ok(Root::from(path)),
        false => Err(Failure::Path),
    }
}

fn install(source: &str, folder: &str) -> Done {
    if !fs::session().is_none_or(|session| session.admin) {
        return Err(Failure::Code(errno::EPERM));
    }
    let (offers, count) = install::offers::<MOST_OFFERS>();
    let offers = &offers[..count];
    let mut source = Text::<240>::from(source);
    if source.is_empty() {
        show_offers(offers);
        source = ask("Name, address or file:");
        if source.is_empty() {
            return Err(Failure::Code(errno::EINTR));
        }
    }
    let offer = offers.iter().find(|offer| *offer.id == *source);
    let id = offer.map_or(Text::from("system"), |offer| offer.id);
    let source = match offer {
        Some(offer) => offer.url,
        None if install::is_address(&source) => source,
        None => Text::from(&*whole(&source)?),
    };
    let root = match folder {
        "" => choose_place(&id)?,
        folder => whole_folder(folder)?,
    };
    say!("From {}\nto   {}", &*source, &*root);
    let result = install::install(&source, &root, &mut progress());
    end_progress();
    result?;
    say!("{} is installed.", &*systems::name(&root));
    systems::select(&root)?;
    switch(true)?;
    say!("Its shell: linux    Its programs are also in Start, in the folder Linux.");
    Ok(())
}

fn choose_place(id: &str) -> Result<Root, Failure> {
    let partitions = Partitions::now();
    let (places, count) = systems::places::<MOST_PLACES>(&partitions, id);
    let places = &places[..count];
    let first = *places.first().ok_or(Failure::Path)?;
    if !is_terminal() {
        return Ok(first);
    }
    say!("Where to install it:");
    for (i, place) in places.iter().enumerate() {
        let free = partitions.free(place).unwrap_or(0) >> 20;
        say!("{:>3}  {:<32} {free} MiB free", i + 1, &**place);
    }
    let answer = ask("Number or another folder [1]:");
    if answer.is_empty() {
        return Ok(first);
    }
    match answer.parse::<usize>() {
        Ok(number) => {
            let place = places.get(number.wrapping_sub(1));
            place.copied().ok_or(Failure::Path)
        }
        Err(_) => whole_folder(&answer),
    }
}

fn copy(folder: &str) -> Done {
    let to = whole_folder(folder)?;
    if !matches!(systems::state(&to), State::Empty | State::Unfinished) {
        return Err(Failure::Taken);
    }
    let result = files::copy(&linux::root(), &to, &mut progress());
    end_progress();
    result?;
    say!("The copy is ready. Use it with: lin-compat use {}", &*to);
    Ok(())
}

fn select(name: &str) -> Done {
    let root = find(name)?;
    if systems::state(&root) != State::Ready {
        return Err(Failure::NoSystem);
    }
    systems::select(&root)?;
    say!("New programs use {} in {}.", &*systems::name(&root), &*root);
    Ok(())
}

fn remove(name: &str) -> Done {
    let root = find(name)?;
    if !matches!(systems::state(&root), State::Ready | State::Unfinished) {
        return Err(Failure::NoSystem);
    }
    let mut question = Text::<240>::default();
    let _ = write!(
        question,
        "Delete {} in {} with all its files? [y/N]",
        &*systems::name(&root),
        &*root
    );
    if !matches!(&*ask(&question), "y" | "Y" | "yes") {
        return Err(Failure::Code(errno::EINTR));
    }
    let result = files::remove(&root, &mut progress());
    end_progress();
    result?;
    systems::forget(&root)?;
    say!("{} was removed.", &*root);
    Ok(())
}

fn set(key: &str, wish: &str) -> Done {
    let mut options = Options::read();
    if key.is_empty() {
        say!("What programs get (lin-compat set <option> <value>):");
        for (i, choice) in CHOICES.iter().enumerate() {
            let [first, second] = choice.values;
            say!(
                "  {:<9} {:<6} {}",
                choice.key,
                options.value(i),
                choice.about
            );
            say!("  {:<9} {:<6} values: {first}, {second}", "", "");
        }
        return Ok(());
    }
    let choice = CHOICES.iter().position(|choice| choice.key == key);
    let value = choice.and_then(|i| CHOICES[i].values.iter().position(|value| *value == wish));
    let (Some(choice), Some(value)) = (choice, value) else {
        return Err(Failure::Option);
    };
    options.second[choice] = value == 1;
    options.save()?;
    say!("{key} is {wish} for programs that start from now on.");
    Ok(())
}
