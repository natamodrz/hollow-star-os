#![no_std]
#![no_main]

//! `update`: installs a newer system from the command line, without the desktop. It does the same as
//! the window of Update and checks the same signature. The kernel console `star>` runs it too, so a
//! computer can be updated over its serial port.

#[path = "../../update/src/engine.rs"]
#[allow(dead_code, reason = "shared with Update, which has more states")]
mod engine;
#[path = "../../nettools/src/https.rs"]
#[allow(dead_code, reason = "shared with wget, which uses all of it")]
mod https;
#[path = "../../update/src/source.rs"]
#[allow(dead_code, reason = "shared with Update, which uses all of it")]
mod source;

use engine::{Answer, Part, Screen, State, Update};
use guardian_core::command::Command;
use libdelta::delta_abi::POWER_CMD_REBOOT;
use libdelta::{fs, net, println, process_user, reboot, start_info};
use libdelta_ui::Text;
use libdelta_ui::client;
use libdelta_ui::i18n::tr;
use source::version_text;

const FAILED: usize = 1;
const USAGE: usize = 2;
/// The progress has a new line for each part, and after so much, of 1000.
const STEP: usize = 100;

const HELP: &str = "\
update                  installs the newest system from a USB stick or from GitHub
update check            only looks whether there is a newer one
update <address>        takes it from there: http://... or https://...
       --restart        restarts the computer afterwards";
const HELP_PL: &str = "\
update                  instaluje najnowszy system z pendrive'a albo z GitHuba
update check            tylko sprawdza, czy jest nowszy
update <adres>          bierze go stamtąd: http://... albo https://...
       --restart        uruchamia potem komputer ponownie";

/// Lines of text, few enough for a serial port.
#[derive(Default)]
struct Lines {
    line: Text<96>,
    done: usize,
}

impl Screen for Lines {
    fn show(&mut self, line: &str, done: usize, part: Part) {
        let is_new = match part {
            Part::Begins => *self.line != *line,
            Part::GoesOn => done >= self.done + STEP,
            Part::Ends => false,
        };
        if is_new {
            println!("{:3}%  {line}", done / 10);
            (self.line, self.done) = (Text::from(line), done);
        }
    }
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    libdelta_ui::settings::load();
    let (mut only_look, mut restarts, mut address) = (false, false, None);
    let Some(own) = Command::read(start_info()) else {
        return usage();
    };
    for word in own.rest() {
        match word {
            "check" => only_look = true,
            "--restart" => restarts = true,
            _ if word.starts_with("http://") || word.starts_with("https://") => {
                let text = Text::from(word);
                if *text != *word || address.replace(text).is_some() {
                    return usage();
                }
            }
            _ => return usage(),
        }
    }
    if process_user(0) != Ok(0) && fs::session().is_some_and(|session| !session.admin) {
        println!(
            "{}",
            tr(
                "Only an administrator can update the system. Try: sudo update",
                "Tylko administrator może aktualizować system. Spróbuj: sudo update",
            )
        );
        return FAILED;
    }
    let mut update = Update::new();
    println!(
        "{}: {}",
        tr("This system", "Ten system"),
        &*version_text(update.current)
    );
    if update.state == State::Live {
        println!(
            "{}",
            tr(
                "Updates are for installed systems, not for one from a stick, a disc or the network.",
                "Aktualizacje są dla zainstalowanych systemów, a nie dla systemu z pendrive'a, płyty lub sieci.",
            )
        );
        return FAILED;
    }
    let result = match only_look {
        true => look(&mut update, address),
        false => install(&mut update, address),
    };
    match result {
        Ok(true) if restarts && !only_look => {
            println!("{}", tr("Restarting...", "Ponowne uruchamianie..."));
            // Logs out first. Without somebody at the desktop it restarts at once.
            if client::power(POWER_CMD_REBOOT).is_err() && reboot().is_err() {
                return FAILED;
            }
            0
        }
        Ok(_) => 0,
        Err(why) => {
            println!("{why}");
            FAILED
        }
    }
}

fn usage() -> usize {
    println!("{}", tr(HELP, HELP_PL));
    USAGE
}

/// Whether a stick has what this system needs. An address says that the user does not want it.
fn is_on_stick(update: &Update, address: Option<Text<128>>) -> bool {
    if address.is_some() || update.state != State::Ready || !update.is_needed(update.offered) {
        return false;
    }
    let trusted = update.check_stick();
    if let Err(why) = trusted {
        println!("{}: {why}", &*update.source);
    }
    trusted.is_ok()
}

fn go_online(update: &mut Update, address: Option<Text<128>>) -> Answer<()> {
    update.address = address;
    match net::status() {
        Ok(status) if status.link != 0 => Ok(()),
        _ => Err(tr(
            "There is no network, and no USB stick with a newer system.",
            "Nie ma sieci ani pendrive'a z nowszym systemem.",
        )),
    }
}

/// Returns whether there is a newer system.
fn look(update: &mut Update, address: Option<Text<128>>) -> Answer<bool> {
    let on_stick = is_on_stick(update, address);
    if !on_stick {
        go_online(update, address)?;
        if update.ask(&mut Lines::default())?.is_none() {
            say_current();
            return Ok(false);
        }
    }
    let place = match on_stick {
        true => tr("on the stick", "na pendrivie"),
        false => tr("on the network", "w sieci"),
    };
    println!(
        "{} {place}: {}. {}",
        tr("Newer system", "Nowszy system"),
        &*version_text(update.offered),
        tr("Install it with: update", "Zainstaluje go: update")
    );
    Ok(true)
}

/// Returns whether a newer system was installed.
fn install(update: &mut Update, address: Option<Text<128>>) -> Answer<bool> {
    if !is_on_stick(update, address) {
        go_online(update, address)?;
        println!("{}", tr("Downloading", "Pobieranie"));
        if !update.download(&mut Lines::default())? {
            say_current();
            return Ok(false);
        }
    }
    println!(
        "{} {}",
        tr("Installing", "Instalowanie"),
        &*version_text(update.offered)
    );
    update.run(&mut Lines::default())?;
    println!(
        "{}",
        match update.is_vm {
            true => tr(
                "Done. The old system stays in the menu Machine of Hollow Star VM.",
                "Gotowe. Stary system zostaje w menu Maszyna aplikacji Hollow Star VM.",
            ),
            false => tr(
                "Done. The old system stays in the boot menu as \"Previous version\".",
                "Gotowe. Stary system zostaje w menu startowym jako \"Poprzednia wersja\".",
            ),
        }
    );
    println!(
        "{}",
        tr(
            "Restart the computer to use the new one.",
            "Uruchom komputer ponownie, aby używać nowego.",
        )
    );
    Ok(true)
}

fn say_current() {
    println!(
        "{}",
        tr(
            "This system is up to date: the network offers no newer one.",
            "System jest aktualny: w sieci nie ma nowszego.",
        )
    );
}
