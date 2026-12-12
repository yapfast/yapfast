//! Where a Fluxer account's session token lives, and what a snapshot of its
//! accounts may say about them.
//!
//! The token is in the OS credential store, under a key naming the account,
//! its instance and its user, so two accounts on one instance — or one user on
//! two — never share a key. On Linux with no credential store running it is in
//! a file in Yapfast's data folder that only its user reads, as Matrix's
//! sessions are. The listing beside it is a [`Kept`] per account: names,
//! origins and ids, and no secret at all.

use std::path::{Path, PathBuf};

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
    /// The instance is on the person's own network, which they allowed when
    /// signing in.
    #[serde(default)]
    pub local: bool,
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
            local: false,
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
    /// Where the listing is kept: in Yapfast's data folder, beside its other
    /// sessions, so `--data-dir` keeps a profile's Fluxer accounts apart.
    #[must_use]
    pub fn path(root: &Path) -> PathBuf {
        root.join("fluxer-accounts.json")
    }

    /// Where earlier builds kept the listing, whatever the data folder.
    fn legacy_path() -> Option<PathBuf> {
        directories::ProjectDirs::from("", "", "yapfast")
            .map(|base| base.data_dir().join("fluxer-accounts.json"))
    }

    /// Reads the listing, or an empty one when no account was ever added.
    ///
    /// In the default data folder, a listing an earlier build kept in its own
    /// folder is read until this one is first written.
    pub fn read(root: &Path) -> Result<Self, Error> {
        let path = Self::path(root);
        match read_listing(&path)? {
            Some(listing) => Ok(listing),
            None => match Self::legacy(root) {
                Some(legacy) => Ok(read_listing(&legacy)?.unwrap_or_default()),
                None => Ok(Self::default()),
            },
        }
    }

    /// The earlier build's listing, when `root` is the default data folder
    /// and that listing is there.
    fn legacy(root: &Path) -> Option<PathBuf> {
        let default = crate::default_directory().ok()?;
        (root == default)
            .then(Self::legacy_path)
            .flatten()
            .filter(|legacy| legacy.exists())
    }

    /// Writes the listing, which holds no secret.
    pub fn write(&self, root: &Path) -> Result<(), Error> {
        let path = Self::path(root);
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
            .map_err(|err| Error::File(format!("{}: {err}", path.display())))?;
        // This one is read from now on.
        if let Some(legacy) = Self::legacy(root) {
            let _ = std::fs::remove_file(legacy);
        }
        Ok(())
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

/// A listing at `path`, or none when there is no file.
fn read_listing(path: &Path) -> Result<Option<Listing>, Error> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|err| Error::File(format!("{} is not a listing: {err}", path.display()))),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(Error::File(format!("{}: {err}", path.display()))),
    }
}

/// The token store: the OS credential store, or on Linux with none
/// running, a file in Yapfast's data folder only its user reads, as Matrix's
/// sessions are kept there.
pub struct Tokens;

impl Tokens {
    /// Keeps `token` for `kept`, replacing whatever was there.
    pub fn save(root: &Path, kept: &Kept, token: &str) -> Result<(), Error> {
        if keyring::Entry::store_status().is_ok() {
            return Self::entry(kept)?
                .set_password(token)
                .map_err(|err| Error::Store(err.to_string()));
        }
        if !cfg!(target_os = "linux") {
            return Err(Error::Store(
                "the system's credential store is unavailable; unlock it and try again".to_owned(),
            ));
        }
        write_private(&Self::file(root, kept), token.as_bytes())
    }

    /// The token for `kept`, from wherever it was kept.
    pub fn load(root: &Path, kept: &Kept) -> Result<String, Error> {
        if keyring::Entry::store_status().is_ok() {
            match Self::entry(kept)?.get_password() {
                Err(keyring::Error::NoEntry) => {}
                found => return found.map_err(|err| Error::Store(err.to_string())),
            }
        }
        let path = Self::file(root, kept);
        check_private(&path)?;
        std::fs::read_to_string(&path)
            .map_err(|err| Error::Store(format!("{}: {err}", path.display())))
    }

    /// Deletes the token, which signs the account out of this device.
    pub fn forget(root: &Path, kept: &Kept) -> Result<(), Error> {
        if keyring::Entry::store_status().is_ok() {
            match Self::entry(kept)?.delete_credential() {
                // Already gone is what was asked for.
                Ok(()) | Err(keyring::Error::NoEntry) => {}
                Err(err) => return Err(Error::Store(err.to_string())),
            }
        }
        match std::fs::remove_file(Self::file(root, kept)) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => {
                Err(Error::Store(err.to_string()))
            }
            _ => Ok(()),
        }
    }

    fn entry(kept: &Kept) -> Result<keyring::Entry, Error> {
        keyring::Entry::new(SERVICE, &kept.entry()).map_err(|err| Error::Store(err.to_string()))
    }

    /// Where the token is kept without a credential store.
    fn file(root: &Path, kept: &Kept) -> PathBuf {
        root.join("fluxer-tokens").join(kept.account.to_string())
    }
}

/// Writes `bytes` to `path` so only this user can read it: the folder and
/// the file are made private, and the file is replaced whole.
fn write_private(path: &Path, bytes: &[u8]) -> Result<(), Error> {
    use std::io::Write as _;
    let folder = path
        .parent()
        .ok_or_else(|| Error::Store(format!("{} has no folder", path.display())))?;
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder
        .create(folder)
        .map_err(|err| Error::Store(format!("{}: {err}", folder.display())))?;
    let temporary = path.with_extension("new");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let written = options
        .open(&temporary)
        .and_then(|mut file| file.write_all(bytes).and_then(|()| file.sync_all()));
    written
        .and_then(|()| std::fs::rename(&temporary, path))
        .map_err(|err| Error::Store(format!("{}: {err}", path.display())))
}

/// Refuses a token file others could read, or a link in its place.
fn check_private(path: &Path) -> Result<(), Error> {
    let metadata = std::fs::symlink_metadata(path)
        .map_err(|err| Error::Store(format!("{}: {err}", path.display())))?;
    if metadata.file_type().is_symlink() {
        return Err(Error::Store(format!("{} is a link", path.display())));
    }
    #[cfg(unix)]
    if std::os::unix::fs::PermissionsExt::mode(&metadata.permissions()) & 0o077 != 0 {
        return Err(Error::Store(format!(
            "{} must be readable only by its owner",
            path.display()
        )));
    }
    Ok(())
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
    #[cfg(unix)]
    fn a_token_file_is_private_and_a_shared_one_is_refused() {
        let root = std::env::temp_dir().join(format!("yapfast-fluxer-{}", AccountId::new()));
        let path = root.join("fluxer-tokens").join("a");
        write_private(&path, b"token-ann").expect("written");
        assert!(check_private(&path).is_ok());
        assert_eq!(std::fs::read(&path).expect("read"), b"token-ann");
        std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o644))
            .expect("chmod");
        assert!(check_private(&path).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_listing_is_in_the_data_folder_it_is_given() {
        let root = std::env::temp_dir().join(format!("yapfast-fluxer-{}", AccountId::new()));
        assert_eq!(Listing::path(&root), root.join("fluxer-accounts.json"));
        assert_eq!(Listing::read(&root).expect("a listing"), Listing::default());
        let mut listing = Listing::default();
        let instance = "https://fluxer.com";
        listing.put(Kept::new(
            &key(AccountId::new(), instance, "10"),
            instance,
            "ann",
        ));
        listing.write(&root).expect("written");
        assert_eq!(Listing::read(&root).expect("a listing"), listing);
        let _ = std::fs::remove_dir_all(&root);
    }
}
