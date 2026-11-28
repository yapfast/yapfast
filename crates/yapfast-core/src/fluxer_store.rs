//! Where a Fluxer account's session token lives, and what a snapshot of its
//! accounts may say about them.
//!
//! The token is only ever in the OS credential store, under a key naming the
//! account, its instance and its user, so two accounts on one instance — or one
//! user on two — never share a key. What is written to disk beside it is a
//! [`Kept`]: names, origins and ids, and no secret at all.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::fluxer::{AccountId, AccountKey, InstanceKey, UserId};

/// The credential store's service name, which is what the OS shows.
pub const SERVICE: &str = "yapfast-fluxer";

/// Why a token could not be stored or read.
#[derive(Debug)]
pub enum Error {
    /// The OS credential store refused.
    Store(String),
    /// The file the accounts are kept in could not be read or written.
    File(String),
    /// The account is not one this device knows.
    NotFound(AccountId),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Store(why) => write!(f, "the system's credential store refused: {why}"),
            Self::File(why) => write!(f, "the Fluxer accounts could not be read or written: {why}"),
            Self::NotFound(account) => write!(f, "no Fluxer account is kept as {account}"),
        }
    }
}

impl std::error::Error for Error {}

/// What is kept about one account: everything but its token.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    /// Yapfast's own name for it.
    pub account: AccountId,
    /// The instance it signed in to.
    pub instance: InstanceKey,
    /// The user there.
    pub user: UserId,
    /// The origin as it was typed, for the Settings list.
    pub origin: String,
    /// The name to show beside the account.
    pub name: String,
}

impl Kept {
    /// An account with nothing but what sign-in learned.
    #[must_use]
    pub fn new(key: &AccountKey, origin: &str, name: &str) -> Self {
        Self {
            account: key.account,
            instance: key.instance.clone(),
            user: key.user.clone(),
            origin: origin.to_owned(),
            name: name.to_owned(),
        }
    }

    /// The key the token lives under.
    #[must_use]
    pub fn entry(&self) -> String {
        format!("{}:{}:{}", self.account, self.instance, self.user)
    }
}

/// Every account this device keeps, in the order they were added.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listing {
    /// The accounts.
    pub accounts: Vec<Kept>,
}

impl Listing {
    /// Where the listing is kept.
    ///
    /// It is beside the window's other state, under the same directory the rest
    /// of Yapfast uses, so a portable install carries it.
    pub fn path() -> Result<PathBuf, Error> {
        let base = directories::ProjectDirs::from("", "", "yapfast")
            .ok_or_else(|| Error::File("this system has no state directory".to_owned()))?;
        Ok(base.data_dir().join("fluxer-accounts.json"))
    }

    /// Reads the listing, or an empty one when no account was ever added.
    pub fn read() -> Result<Self, Error> {
        let path = Self::path()?;
        match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|err| Error::File(format!("{} is not a listing: {err}", path.display()))),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(Error::File(format!("{}: {err}", path.display()))),
        }
    }

    /// Writes the listing, which holds no secret.
    pub fn write(&self) -> Result<(), Error> {
        let path = Self::path()?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|err| Error::File(format!("{}: {err}", parent.display())))?;
        }
        let bytes = serde_json::to_vec_pretty(self)
            .map_err(|err| Error::File(format!("the listing cannot be written: {err}")))?;
        // Written beside the file and renamed over it, so a crash halfway
        // through leaves the old listing rather than half of a new one.
        let temporary = path.with_extension("json.new");
        std::fs::write(&temporary, &bytes)
            .map_err(|err| Error::File(format!("{}: {err}", temporary.display())))?;
        std::fs::rename(&temporary, &path)
            .map_err(|err| Error::File(format!("{}: {err}", path.display())))
    }

    /// Adds an account, replacing one with the same id.
    pub fn put(&mut self, kept: Kept) {
        match self
            .accounts
            .iter_mut()
            .find(|account| account.account == kept.account)
        {
            Some(existing) => *existing = kept,
            None => self.accounts.push(kept),
        }
    }

    /// Removes an account, returning whether it was there.
    pub fn remove(&mut self, account: AccountId) -> bool {
        let before = self.accounts.len();
        self.accounts.retain(|kept| kept.account != account);
        self.accounts.len() != before
    }

    /// One account.
    #[must_use]
    pub fn get(&self, account: AccountId) -> Option<&Kept> {
        self.accounts.iter().find(|kept| kept.account == account)
    }

    /// Whether two accounts are the same person on two instances, which they
    /// are not: this is what the plan's separation rule comes down to.
    #[must_use]
    pub fn same_user(&self, user: &UserId) -> Vec<&Kept> {
        self.accounts
            .iter()
            .filter(|kept| &kept.user == user)
            .collect()
    }
}

/// The token store: the OS credential store, and nothing else.
pub struct Tokens;

impl Tokens {
    /// Keeps `token` for `kept`, replacing whatever was there.
    pub fn save(kept: &Kept, token: &str) -> Result<(), Error> {
        let entry = keyring::Entry::new(SERVICE, &kept.entry())
            .map_err(|err| Error::Store(err.to_string()))?;
        entry
            .set_password(token)
            .map_err(|err| Error::Store(err.to_string()))
    }

    /// The token for `kept`, if the store has one.
    pub fn load(kept: &Kept) -> Result<String, Error> {
        let entry = keyring::Entry::new(SERVICE, &kept.entry())
            .map_err(|err| Error::Store(err.to_string()))?;
        entry
            .get_password()
            .map_err(|err| Error::Store(err.to_string()))
    }

    /// Deletes the token, which signs the account out of this device.
    pub fn forget(kept: &Kept) -> Result<(), Error> {
        let entry = keyring::Entry::new(SERVICE, &kept.entry())
            .map_err(|err| Error::Store(err.to_string()))?;
        match entry.delete_credential() {
            Ok(()) => Ok(()),
            // Already gone is what was asked for.
            Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(Error::Store(err.to_string())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(account: AccountId, instance: &str, user: &str) -> AccountKey {
        AccountKey {
            account,
            instance: InstanceKey::parse(instance).expect("an origin"),
            user: UserId::parse(user).expect("a snowflake"),
        }
    }

    #[test]
    fn two_accounts_never_share_a_credential_entry() {
        let instance = "https://fluxer.com";
        let one = Kept::new(&key(AccountId::new(), instance, "10"), instance, "ann");
        let two = Kept::new(
            &key(AccountId::new(), instance, "10"),
            instance,
            "ann again",
        );
        let three = Kept::new(&key(AccountId::new(), instance, "11"), instance, "bob");
        assert_ne!(
            one.entry(),
            two.entry(),
            "same user, one instance, two accounts"
        );
        assert_ne!(one.entry(), three.entry());
        assert!(one.entry().contains("https://fluxer.com"));
        assert!(one.entry().contains("10"));
    }

    #[test]
    fn a_listing_adds_replaces_and_removes() {
        let mut listing = Listing::default();
        let account = AccountId::new();
        let instance = "https://fluxer.com";
        listing.put(Kept::new(&key(account, instance, "10"), instance, "ann"));
        assert_eq!(listing.accounts.len(), 1);
        // Adding it again replaces it rather than making a second row.
        listing.put(Kept::new(&key(account, instance, "10"), instance, "ann b"));
        assert_eq!(listing.accounts.len(), 1);
        assert_eq!(listing.accounts[0].name, "ann b");
        assert!(listing.get(account).is_some());
        assert!(listing.remove(account));
        assert!(!listing.remove(account));
        assert!(listing.accounts.is_empty());
    }

    #[test]
    fn one_user_on_two_instances_is_two_accounts_and_the_listing_says_so() {
        let mut listing = Listing::default();
        let user = UserId::parse("10").expect("a snowflake");
        listing.put(Kept::new(
            &key(AccountId::new(), "https://fluxer.com", "10"),
            "https://fluxer.com",
            "ann",
        ));
        listing.put(Kept::new(
            &key(AccountId::new(), "https://chat.example.com", "10"),
            "https://chat.example.com",
            "ann",
        ));
        // The same numeric user id on two instances is two accounts, which is
        // exactly the separation the plan requires.
        assert_eq!(listing.same_user(&user).len(), 2);
        assert_eq!(listing.accounts.len(), 2);
        let entries: std::collections::HashSet<String> =
            listing.accounts.iter().map(Kept::entry).collect();
        assert_eq!(entries.len(), 2);
    }

    #[test]
    fn a_listing_holds_no_token() {
        let instance = "https://fluxer.com";
        let kept = Kept::new(&key(AccountId::new(), instance, "10"), instance, "ann");
        let mut listing = Listing::default();
        listing.put(kept);
        let written = serde_json::to_string(&listing).expect("JSON");
        assert!(!written.contains("token"));
        assert!(!written.contains("secret"));
        // And what it does hold is what a restart needs.
        let read: Listing = serde_json::from_str(&written).expect("read back");
        assert_eq!(read, listing);
    }

    #[test]
    fn the_listing_is_under_the_windows_own_state_directory() {
        let path = Listing::path().expect("a path");
        assert!(path.ends_with("fluxer-accounts.json"), "{}", path.display());
        let text = path.to_string_lossy();
        assert!(text.contains("yapfast"), "{text}");
    }
}
