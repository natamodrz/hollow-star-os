//! Ways to confirm that the person at the computer is the owner of an account. Another one, such as
//! a fingerprint, is a new [`Proof`] and a new [`Method`] in [`METHODS`].

use vfs_core::accounts::Account;

/// What somebody has given to confirm.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Proof<'a> {
    /// A button that only a person at the computer can press.
    Presence,
    Password(&'a str),
}

pub trait Method: Sync {
    /// Whether the account can be confirmed this way.
    fn suits(&self, account: &Account) -> bool;

    /// Whether `proof` is right. A proof of another kind never is. `passwords` asks whether a
    /// password belongs to the account of that name.
    fn check(&self, account: &Account, proof: Proof, passwords: Passwords) -> Result<bool, isize>;
}

/// Asks the file server, which alone has the hashes. An error is its code when it cannot tell.
pub type Passwords<'a> = &'a dyn Fn(&str, &str) -> Result<bool, isize>;

/// The password of the account, as for logging in.
pub struct Password;

impl Method for Password {
    fn suits(&self, account: &Account) -> bool {
        account.has_password()
    }

    fn check(&self, account: &Account, proof: Proof, passwords: Passwords) -> Result<bool, isize> {
        match proof {
            Proof::Password(password) if self.suits(account) => passwords(account.name, password),
            _ => Ok(false),
        }
    }
}

/// For accounts without a password, which also log in without one.
pub struct Presence;

impl Method for Presence {
    fn suits(&self, account: &Account) -> bool {
        !account.has_password()
    }

    fn check(&self, account: &Account, proof: Proof, _: Passwords) -> Result<bool, isize> {
        Ok(self.suits(account) && matches!(proof, Proof::Presence | Proof::Password("")))
    }
}

/// All methods, the preferred one first.
pub static METHODS: [&dyn Method; 2] = [&Password, &Presence];

/// Whether any method that suits the account accepts `proof`.
pub fn confirm(account: &Account, proof: Proof, passwords: Passwords) -> Result<bool, isize> {
    let mut answer = Ok(false);
    for method in METHODS.iter().filter(|method| method.suits(account)) {
        match method.check(account, proof, passwords) {
            Ok(false) => {}
            Ok(true) => return Ok(true),
            error => answer = error,
        }
    }
    answer
}

#[cfg(test)]
mod tests {
    use super::*;
    use vfs_core::accounts::find;

    fn passwords(name: &str, password: &str) -> Result<bool, isize> {
        Ok((name, password) == ("bob", "zażółć 7"))
    }

    #[test]
    fn a_password_is_needed_where_there_is_one() {
        let account = find("bob:admin:*:", "bob").expect("a good line");
        let confirm = |proof| confirm(&account, proof, &passwords);
        assert_eq!(confirm(Proof::Password("zażółć 7")), Ok(true));
        for wrong in ["", "zażółć", "zażółć 7 ", "ZAŻÓŁĆ 7"] {
            assert_eq!(confirm(Proof::Password(wrong)), Ok(false));
        }
        assert_eq!(confirm(Proof::Presence), Ok(false));
        // The file server had no memory: that is not a wrong password.
        let busy = super::confirm(&account, Proof::Password("zażółć 7"), &|_, _| Err(-12));
        assert_eq!(busy, Err(-12));
    }

    #[test]
    fn a_button_is_enough_without_a_password() {
        let account = find("ann:admin::", "ann").expect("a good line");
        let confirm = |proof| confirm(&account, proof, &passwords);
        assert_eq!(confirm(Proof::Presence), Ok(true));
        assert_eq!(confirm(Proof::Password("")), Ok(true));
        assert_eq!(confirm(Proof::Password("guess")), Ok(false));
    }
}
