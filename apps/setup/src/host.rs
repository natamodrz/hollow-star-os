//! Hollow Star VM: the app that runs this system in a window on a Mac.

use libdelta::delta_abi::{HostAbout, MSG_HOST_ABOUT, SVC_HOST, pack_msg, unpack_msg};
use libdelta::{fs, port_call, println, service_lookup};
use libdelta_ui::Text;
use libdelta_ui::i18n;
use libdelta_ui::settings;

#[derive(Default)]
pub struct Host {
    /// The system runs in the app.
    pub is_here: bool,
    /// What the app has told about its computer.
    about: Option<HostAbout>,
}

impl Host {
    /// Whether everything is known that there is to know. The driver and the app may need a moment
    /// after the start.
    pub fn is_known(&self) -> bool {
        self.about.is_some()
    }

    /// Asks again. Returns whether the app has told about its computer just now.
    pub fn look(&mut self) -> bool {
        if self.is_known() {
            return false;
        }
        let Ok(port) = service_lookup(SVC_HOST) else {
            return false;
        };
        self.is_here = true;
        // Drivers of older versions answer everything they do not know with another message.
        let reply = port_call(port, &pack_msg(MSG_HOST_ABOUT, &HostAbout::empty()));
        let reply = reply.ok().filter(|reply| reply.tag == MSG_HOST_ABOUT);
        let about = reply.and_then(|reply| unpack_msg::<HostAbout>(&reply));
        self.about = about.filter(|about| about.known != 0);
        self.is_known()
    }

    /// Speaks the language of the Mac.
    pub fn use_language(&self) {
        if let Some(about) = &self.about {
            i18n::set_polish(about.language == *b"pl");
        }
    }

    /// The setting for the time zone of the Mac.
    pub fn timezone(&self) -> Option<Text<40>> {
        let about = self.about.as_ref()?;
        Some(settings::timezone_like(about.zone(), about.utc_offset))
    }
}

/// Whether the system was started from a USB stick, disc or the network and forgets everything.
/// Then the disk with its files is in memory.
pub fn is_live() -> bool {
    let mut live = false;
    let found = fs::disks(|disk| {
        live |= matches!(disk.path, "/user" | "/system") && disk.name == "RAM disk";
    });
    found.is_ok() && live
}

/// Removes the installer. The app has put the live system on the disk of the virtual machine, so it
/// is installed already, and the app can also install it again.
pub fn remove_installer(folders: [&str; 2]) {
    for folder in folders {
        let Ok(list) = fs::list(folder) else { continue };
        let names = core::str::from_utf8(&list).unwrap_or("").lines();
        for name in names.filter_map(crate::account::entry_name) {
            let mut path = Text::<64>::from(folder);
            path.push_str("/");
            path.push_str(name);
            let _ = fs::remove(&path);
        }
        if let Err(code) = fs::remove(folder) {
            println!("{folder} stays: error {code}");
        }
    }
}
