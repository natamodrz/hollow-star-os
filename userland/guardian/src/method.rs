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

    /// Whether `proof` is right. A proof of another kind never is.
    fn check(&self, account: &Account, proof: Proof) -> bool;
}

/// The password of the account, as for logging in.
pub struct Password;

impl Method for Password {
    fn suits(&self, account: &Account) -> bool {
        account.has_password()
    }

    fn check(&self, account: &Account, proof: Proof) -> bool {
        matches!(proof, Proof::Password(password) if account.has_password() && account.check(password))
    }
}

/// For accounts without a password, which also log in without one.
pub struct Presence;

impl Method for Presence {
    fn suits(&self, account: &Account) -> bool {
        !account.has_password()
    }

    fn check(&self, account: &Account, proof: Proof) -> bool {
        self.suits(account) && matches!(proof, Proof::Presence | Proof::Password(""))
    }
}

/// All methods, the preferred one first.
pub static METHODS: [&dyn Method; 2] = [&Password, &Presence];

/// Whether any method that suits the account accepts `proof`.
pub fn confirm(account: &Account, proof: Proof) -> bool {
    let mut methods = METHODS.iter().filter(|method| method.suits(account));
    methods.any(|method| method.check(account, proof))
}

#[cfg(test)]
mod tests {
    use super::*;
    use vfs_core::accounts::{self, find};

    #[test]
    fn a_password_is_needed_where_there_is_one() {
        let line = accounts::line("bob", true, "zażółć 7", 5);
        let account = find(line.as_str(), "bob").expect("just made");
        assert!(confirm(&account, Proof::Password("zażółć 7")));
        for wrong in ["", "zażółć", "zażółć 7 ", "ZAŻÓŁĆ 7"] {
            assert!(!confirm(&account, Proof::Password(wrong)));
        }
        assert!(!confirm(&account, Proof::Presence));
    }

    #[test]
    fn a_button_is_enough_without_a_password() {
        let account = find("ann:admin::", "ann").expect("a good line");
        assert!(confirm(&account, Proof::Presence));
        assert!(confirm(&account, Proof::Password("")));
        assert!(!confirm(&account, Proof::Password("guess")));
    }
}
