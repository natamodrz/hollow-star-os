//! Who may run something as the system, and where Guardian asks.

use delta_abi::{GUARDIAN_AWAY, GUARDIAN_NOT_ADMIN};
use vfs_core::accounts::{self, Account};

/// What the kernel knows about the program that asks. Nothing of this comes from the program.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Asker {
    /// It was started on the kernel console `star>` (serial port), below nothing but the system.
    Console,
    /// Another program with the rights of the system. It could do everything without asking.
    System,
    /// A program of an account, with its user number.
    Account(u32),
}

/// The account that uses the computer now.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Present<'a> {
    pub name: &'a str,
    pub admin: bool,
    pub user: u32,
}

/// Where the question is asked, and which account answers.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Way<'a> {
    /// Nothing to ask.
    Free,
    /// `sudo` asks in the console, where nobody else reads along.
    Console(Account<'a>),
    /// In a window of Guardian.
    Window(Account<'a>),
}

/// `file` is `/user/accounts`. An error is one of `GUARDIAN_*`.
pub fn way<'a>(asker: Asker, now: Option<Present>, file: &'a str) -> Result<Way<'a>, u32> {
    match asker {
        Asker::System => Ok(Way::Free),
        // Before the first account there is nobody who could answer.
        Asker::Console if file.trim().is_empty() => Ok(Way::Free),
        Asker::Console => {
            let head = accounts::head(file).ok_or(GUARDIAN_NOT_ADMIN)?;
            Ok(Way::Console(head))
        }
        Asker::Account(user) => {
            // Programs go on while the screen is locked or another account uses the computer.
            let now = now.filter(|now| now.user == user && user != 0);
            let now = now.ok_or(GUARDIAN_AWAY)?;
            // The file is newer than the login: the account may be a plain one by now.
            let account = accounts::find(file, now.name).filter(|a| a.admin && now.admin);
            Ok(Way::Window(account.ok_or(GUARDIAN_NOT_ADMIN)?))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "ann:user::\nbob:admin::\ncid:admin::\n";

    fn now(name: &str, admin: bool, user: u32) -> Option<Present<'_>> {
        Some(Present { name, admin, user })
    }

    #[test]
    fn administrators_answer_for_themselves() {
        let way_of = |present, user| way(Asker::Account(user), present, FILE);
        let Ok(Way::Window(account)) = way_of(now("cid", true, 1002), 1002) else {
            panic!("cid is an administrator");
        };
        assert_eq!(account.name, "cid");
        assert_eq!(
            way_of(now("ann", false, 1000), 1000),
            Err(GUARDIAN_NOT_ADMIN)
        );
        // Made a plain account since the login, and one that is gone.
        assert_eq!(
            way_of(now("ann", true, 1000), 1000),
            Err(GUARDIAN_NOT_ADMIN)
        );
        assert_eq!(
            way_of(now("dan", true, 1000), 1000),
            Err(GUARDIAN_NOT_ADMIN)
        );
        // Made an administrator since the login: only after the next one.
        assert_eq!(
            way_of(now("bob", false, 1001), 1001),
            Err(GUARDIAN_NOT_ADMIN)
        );
    }

    #[test]
    fn programs_of_others_wait_for_their_account() {
        let asks = |present| way(Asker::Account(1001), present, FILE);
        assert_eq!(asks(None), Err(GUARDIAN_AWAY));
        assert_eq!(asks(now("cid", true, 1002)), Err(GUARDIAN_AWAY));
        // Nothing passes for the system by having no number.
        let zero = way(Asker::Account(0), now("bob", true, 0), FILE);
        assert_eq!(zero, Err(GUARDIAN_AWAY));
    }

    #[test]
    fn the_console_belongs_to_the_head_administrator() {
        let Ok(Way::Console(head)) = way(Asker::Console, now("cid", true, 1002), FILE) else {
            panic!("asks for a password");
        };
        assert_eq!(head.name, "bob");
        assert_eq!(way(Asker::Console, None, " \n"), Ok(Way::Free));
        // A damaged file is not the same as none.
        assert_eq!(
            way(Asker::Console, None, "bob:king::"),
            Err(GUARDIAN_NOT_ADMIN)
        );
        assert_eq!(way(Asker::System, None, FILE), Ok(Way::Free));
    }
}
