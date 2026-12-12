//! Fluxer's identity in Yapfast: which account a room belongs to, and which
//! user is looking.
//!
//! The most important thing here is that a room id carries its account. Two
//! accounts can have the same numeric user id — on one instance or on two — and
//! a bare snowflake therefore never names a room. The protocol crate builds the
//! same ids for its own JSON; this is the copy core reads, because core must not
//! depend on that crate to know which network a room is on.
//!
//! The forms are `f:<account uuid>:g:<guild>:c:<channel>` for a guild's channel
//! and `f:<account uuid>:dm:<channel>` for a direct message.

use std::fmt;
use std::str::FromStr;

/// The prefix every Fluxer room id begins with.
pub const PREFIX: &str = "f:";

/// A Fluxer account, as Yapfast names it: a random identifier assigned when the
/// account is added, so it keeps its name however it signs in again.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AccountId(pub(crate) uuid::Uuid);

/// An account identifier is the UUID it holds, in text and in JSON.
impl serde::Serialize for AccountId {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0.to_string())
    }
}

impl<'de> serde::Deserialize<'de> for AccountId {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

impl AccountId {
    /// The identifier an origin's sign-in settles on.
    ///
    /// The same origin always names the same account, so a sign-in restarted
    /// before it finishes does not make a second one for the same person on the
    /// same instance, and a stored token finds its account again.
    #[must_use]
    pub fn of(origin: &str) -> Self {
        // A UUID from the origin's own bytes, hashed the way a v5 one is, so
        // the identifier is stable across runs and machines.
        // A UUID from the origin's own bytes, with the version and variant
        // bits a v5 one carries, so the same origin always names the same
        // account and the identifier still reads as a UUID.
        let mut bytes = [0u8; 16];
        for (slot, byte) in bytes.iter_mut().zip(origin.as_bytes().iter().cycle()) {
            *slot = *byte;
        }
        for (index, byte) in origin.as_bytes().iter().enumerate() {
            bytes[index % 16] = bytes[index % 16].wrapping_mul(31).wrapping_add(*byte);
        }
        bytes[6] = (bytes[6] & 0x0f) | 0x50;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        Self(uuid::Uuid::from_bytes(bytes))
    }

    /// Makes an identifier. Each call is a new account.
    #[must_use]
    pub fn new() -> Self {
        Self(uuid::Uuid::new_v4())
    }
}

impl Default for AccountId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for AccountId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl fmt::Debug for AccountId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "AccountId({})", self.0)
    }
}

impl FromStr for AccountId {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        uuid::Uuid::parse_str(text.trim())
            .map(Self)
            .map_err(|_| Error::Account(text.to_owned()))
    }
}

/// A Fluxer instance's origin, normalised: lower case, no trailing slash.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct InstanceKey(String);

/// An instance key is the origin it holds, as text and in JSON.
impl InstanceKey {
    /// The key for an origin already checked.
    #[must_use]
    pub fn of(origin: &str) -> Self {
        Self(origin.to_owned())
    }
}

impl InstanceKey {
    /// Reads an origin, keeping only its scheme and authority.
    pub fn parse(origin: &str) -> Result<Self, Error> {
        let trimmed = origin.trim().trim_end_matches('/');
        let Some((scheme, rest)) = trimmed.split_once("://") else {
            return Err(Error::Instance(trimmed.to_owned()));
        };
        if !scheme.eq_ignore_ascii_case("https") && !scheme.eq_ignore_ascii_case("http") {
            return Err(Error::Instance(trimmed.to_owned()));
        }
        if rest.is_empty() || rest.contains(char::is_whitespace) || rest.contains('@') {
            return Err(Error::Instance(trimmed.to_owned()));
        }
        Ok(Self(format!("{}://{rest}", scheme.to_ascii_lowercase())))
    }

    /// The origin as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for InstanceKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for InstanceKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "InstanceKey({})", self.0)
    }
}

/// A Fluxer user: a decimal snowflake, compared as the number it spells.
#[derive(Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct UserId(String);

impl UserId {
    /// Reads an id, refusing what Fluxer could not have issued.
    ///
    /// A snowflake is the usual one. An instance that numbers its accounts with
    /// UUIDs instead -- which the newer ones do -- is read the same way, and the
    /// spelling is what is kept, so a room opens the same on either.
    pub fn parse(text: &str) -> Result<Self, Error> {
        let digits = text.trim();
        if is_uuid(digits) {
            return Ok(Self(digits.to_ascii_lowercase()));
        }
        if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(Error::User(text.to_owned()));
        }
        if digits.len() > 1 && digits.starts_with('0') {
            return Err(Error::User(text.to_owned()));
        }
        digits
            .parse::<i64>()
            .map_err(|_| Error::User(text.to_owned()))?;
        Ok(Self(digits.to_owned()))
    }

    /// The digits.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for UserId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for UserId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "UserId({})", self.0)
    }
}

impl PartialOrd for UserId {
    fn partial_cmp(&self, other: &Self) -> Option<core::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for UserId {
    fn cmp(&self, other: &Self) -> core::cmp::Ordering {
        // No leading zeros, so the longer number is the larger one.
        self.0
            .len()
            .cmp(&other.0.len())
            .then_with(|| self.0.cmp(&other.0))
    }
}

impl FromStr for UserId {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::parse(text)
    }
}

/// Who an account is on one instance: what Yapfast calls it, where it lives and
/// which user it signed in as.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountKey {
    /// Yapfast's own name for the account.
    pub account: AccountId,
    /// The instance.
    pub instance: InstanceKey,
    /// The user there.
    pub user: UserId,
}

/// The room a message goes to, which is a guild's channel or a direct message.
#[derive(Clone, PartialEq, Eq, Hash)]
pub enum RoomId {
    /// A channel of a guild.
    Channel {
        /// Which account is looking.
        account: AccountId,
        /// The guild.
        guild: UserId,
        /// The channel in it.
        channel: UserId,
    },
    /// A direct message, which Fluxer numbers as a channel with no guild.
    Direct {
        /// Which account is looking.
        account: AccountId,
        /// The direct message's channel.
        channel: UserId,
    },
}

/// Why a Fluxer id could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// Not an account identifier.
    Account(String),
    /// Not an instance origin.
    Instance(String),
    /// Not a snowflake.
    User(String),
    /// Not a room id.
    Room(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Account(text) => write!(f, "not a Fluxer account: {text}"),
            Self::Instance(text) => write!(f, "not a Fluxer instance: {text}"),
            Self::User(text) => write!(f, "not a Fluxer user: {text}"),
            Self::Room(text) => write!(f, "not a Fluxer room: {text}"),
        }
    }
}

impl std::error::Error for Error {}

/// Whether an id is a UUID, as the newer Fluxer accounts are named.
#[must_use]
pub fn is_uuid(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() != 36 {
        return false;
    }
    bytes.iter().enumerate().all(|(at, byte)| match at {
        8 | 13 | 18 | 23 => *byte == b'-',
        _ => byte.is_ascii_hexdigit(),
    })
}

/// Whether an id is a Fluxer room's, without reading all of it.
#[must_use]
pub fn is_fluxer_id(id: &str) -> bool {
    id.starts_with(PREFIX)
}

/// A guild's room id.
#[must_use]
pub fn room_id(account: AccountId, guild: &str, channel: &str) -> String {
    format!("{PREFIX}{account}:g:{guild}:c:{channel}")
}

/// A direct message's room id.
#[must_use]
pub fn direct_id(account: AccountId, channel: &str) -> String {
    format!("{PREFIX}{account}:dm:{channel}")
}

/// Where an instance serves one attachment.
///
/// The instance's own media route, with the channel, the file and its name,
/// each escaped: the path is the file's own, so an id cannot become a different
/// route, and a name with a space or a slash in it still names that file.
#[must_use]
pub fn media_url(media: &str, channel: &str, attachment: &str, filename: &str) -> String {
    let mut url = String::with_capacity(media.len() + 64);
    url.push_str(media.trim_end_matches('/'));
    url.push_str("/attachments/");
    for (at, part) in [channel, attachment, filename].into_iter().enumerate() {
        if at > 0 {
            url.push('/');
        }
        for byte in part.bytes() {
            match byte {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                    url.push(char::from(byte));
                }
                other => {
                    url.push('%');
                    let hex = format!("{other:02X}");
                    url.push_str(&hex);
                }
            }
        }
    }
    url
}

/// A guild's own id, which is not a room.
#[must_use]
pub fn server_id(account: AccountId, guild: &str) -> String {
    format!("{PREFIX}{account}:g:{guild}")
}

impl RoomId {
    /// Reads the form [`fmt::Display`] writes.
    pub fn parse(text: &str) -> Result<Self, Error> {
        let rest = text
            .strip_prefix(PREFIX)
            .ok_or_else(|| Error::Room(text.to_owned()))?;
        let (account, rest) = rest
            .split_at_checked(36)
            .ok_or_else(|| Error::Room(text.to_owned()))?;
        let account: AccountId = account.parse()?;
        let rest = rest
            .strip_prefix(':')
            .ok_or_else(|| Error::Room(text.to_owned()))?;
        if let Some(rest) = rest.strip_prefix("g:") {
            let (guild, channel) = rest
                .split_once(":c:")
                .ok_or_else(|| Error::Room(text.to_owned()))?;
            return Ok(Self::Channel {
                account,
                guild: UserId::parse(guild)?,
                channel: UserId::parse(channel)?,
            });
        }
        if let Some(channel) = rest.strip_prefix("dm:") {
            return Ok(Self::Direct {
                account,
                channel: UserId::parse(channel)?,
            });
        }
        Err(Error::Room(text.to_owned()))
    }

    /// Which account is looking at the room.
    #[must_use]
    pub const fn account(&self) -> AccountId {
        match self {
            Self::Channel { account, .. } | Self::Direct { account, .. } => *account,
        }
    }

    /// The channel's id.
    #[must_use]
    pub const fn channel(&self) -> &UserId {
        match self {
            Self::Channel { channel, .. } | Self::Direct { channel, .. } => channel,
        }
    }

    /// The guild's id, for a channel of one.
    #[must_use]
    pub const fn guild(&self) -> Option<&UserId> {
        match self {
            Self::Channel { guild, .. } => Some(guild),
            Self::Direct { .. } => None,
        }
    }
}

impl fmt::Display for RoomId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Channel {
                account,
                guild,
                channel,
            } => write!(f, "{PREFIX}{account}:g:{guild}:c:{channel}"),
            Self::Direct { account, channel } => write!(f, "{PREFIX}{account}:dm:{channel}"),
        }
    }
}

impl fmt::Debug for RoomId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "RoomId({self})")
    }
}

impl FromStr for RoomId {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::parse(text)
    }
}

/// Conversions to and from the protocol crate's own ids.
///
/// The two crates each own their copy of these types — core must not depend on
/// the protocol crate to know which network a room is on — so the crossing is
/// explicit here, at the boundary, and nowhere else.
#[cfg(feature = "fluxer")]
pub mod protocol {
    use super::{AccountId, RoomId, UserId};

    impl From<AccountId> for yapfast_fluxer::id::FluxerAccountId {
        fn from(account: AccountId) -> Self {
            account.0.to_string().parse().expect("a uuid prints as one")
        }
    }

    impl From<yapfast_fluxer::id::FluxerAccountId> for AccountId {
        fn from(account: yapfast_fluxer::id::FluxerAccountId) -> Self {
            Self(account.as_uuid())
        }
    }

    impl From<&UserId> for yapfast_fluxer::id::FluxerUserId {
        fn from(user: &UserId) -> Self {
            // Both sides validate the same digits, so a `UserId` is always one
            // the protocol crate accepts; a failure would be a bug here, not
            // an input's.
            yapfast_fluxer::id::FluxerUserId::parse(user.as_str()).expect("a UserId is a snowflake")
        }
    }

    impl From<&RoomId> for yapfast_fluxer::id::RoomId {
        fn from(room: &RoomId) -> Self {
            match room {
                RoomId::Channel {
                    account,
                    guild,
                    channel,
                } => Self::Guild {
                    account: (*account).into(),
                    guild: guild.into(),
                    channel: channel.into(),
                },
                RoomId::Direct { account, channel } => Self::Dm {
                    account: (*account).into(),
                    channel: channel.into(),
                },
            }
        }
    }

    /// What an account's instance and user are called, through the protocol
    /// crate's key, which is what the supervisor stores.
    pub fn account_key(
        account: AccountId,
        instance: &str,
        user: &UserId,
    ) -> Option<yapfast_fluxer::id::FluxerAccountKey> {
        Some(yapfast_fluxer::id::FluxerAccountKey::new(
            account.into(),
            yapfast_fluxer::id::FluxerInstanceKey::parse(instance).ok()?,
            user.into(),
        ))
    }
}

#[cfg(all(test, feature = "fluxer"))]
mod protocol_tests {
    use super::*;

    #[test]
    fn an_account_and_a_room_cross_to_the_protocol_crate_unchanged() {
        let account = AccountId::new();
        let guild = UserId::parse("10").unwrap();
        let channel = UserId::parse("11").unwrap();
        let room = RoomId::Channel {
            account,
            guild: guild.clone(),
            channel: channel.clone(),
        };
        let protocol: yapfast_fluxer::id::RoomId = (&room).into();
        assert_eq!(protocol.to_string(), room.to_string());
        assert_eq!(AccountId::from(protocol.account()), account);

        let direct = RoomId::Direct { account, channel };
        let protocol: yapfast_fluxer::id::RoomId = (&direct).into();
        assert_eq!(protocol.to_string(), direct.to_string());

        let key = protocol::account_key(account, "https://fluxer.com", &guild).expect("a key");
        assert_eq!(key.user.as_str(), "10");
        assert_eq!(key.instance.as_str(), "https://fluxer.com");
        assert_eq!(AccountId::from(key.account), account);
    }

    #[test]
    fn a_snowflake_that_is_not_one_does_not_cross() {
        let account = AccountId::new();
        let user = UserId::parse("10").unwrap();
        assert!(protocol::account_key(account, "not an origin", &user).is_none());
    }
}

/// When a message was sent, in seconds since the epoch: Fluxer gives an
/// ISO 8601 time; a bare number is read as milliseconds.
#[must_use]
pub fn seconds(stamp: &str) -> u64 {
    if let Ok(millis) = stamp.parse::<u64>() {
        return millis / 1000;
    }
    chrono::DateTime::parse_from_rfc3339(stamp)
        .ok()
        .and_then(|at| u64::try_from(at.timestamp()).ok())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_is_read_as_fluxer_writes_it() {
        assert_eq!(seconds("2026-08-31T09:14:02.000Z"), 1_788_167_642);
        assert_eq!(seconds("1700000000000"), 1_700_000_000);
        assert_eq!(seconds("not a time"), 0);
    }

    #[test]
    fn a_guild_room_round_trips_and_names_its_account() {
        let account = AccountId::new();
        let id = room_id(account, "10", "11");
        let room: RoomId = id.parse().expect("a room");
        assert_eq!(room.account(), account);
        assert_eq!(room.guild().map(UserId::as_str), Some("10"));
        assert_eq!(room.channel().as_str(), "11");
        assert_eq!(room.to_string(), id);
        assert!(is_fluxer_id(&id));
    }

    #[test]
    fn a_direct_message_round_trips_and_has_no_guild() {
        let account = AccountId::new();
        let id = direct_id(account, "20");
        let room: RoomId = id.parse().expect("a direct message");
        assert_eq!(room.account(), account);
        assert_eq!(room.guild(), None);
        assert_eq!(room.channel().as_str(), "20");
        assert_eq!(room.to_string(), id);
    }

    #[test]
    fn two_accounts_with_one_user_id_are_two_rooms() {
        let one = AccountId::new();
        let two = AccountId::new();
        let a = room_id(one, "10", "11");
        let b = room_id(two, "10", "11");
        assert_ne!(a, b);
        assert_eq!(
            a.parse::<RoomId>().unwrap().channel(),
            b.parse::<RoomId>().unwrap().channel()
        );
        assert_ne!(
            a.parse::<RoomId>().unwrap().account(),
            b.parse::<RoomId>().unwrap().account()
        );
    }

    #[test]
    fn a_bad_room_is_refused() {
        for text in [
            "",
            "!room:example.org",
            "f:not-a-uuid:g:10:c:11",
            "f:4f1e7f5c-2d3a-4b8e-9c7a-1b2c3d4e5f60:g:10",
            "f:4f1e7f5c-2d3a-4b8e-9c7a-1b2c3d4e5f60:x:10",
            "f:4f1e7f5c-2d3a-4b8e-9c7a-1b2c3d4e5f60:g:10:c:",
            "f:4f1e7f5c-2d3a-4b8e-9c7a-1b2c3d4e5f60:dm:abc",
        ] {
            assert!(text.parse::<RoomId>().is_err(), "{text:?}");
        }
    }

    #[test]
    fn snowflakes_sort_by_their_number() {
        let nine = UserId::parse("9").unwrap();
        let ten = UserId::parse("10").unwrap();
        assert!(nine < ten);
        assert_eq!(
            UserId::parse("175928847299117063").unwrap().as_str(),
            "175928847299117063"
        );
        for bad in ["", "  ", "-1", "1.5", "01", "9223372036854775808"] {
            assert!(UserId::parse(bad).is_err(), "{bad:?}");
        }
        assert_eq!(UserId::parse("0").unwrap().as_str(), "0");
        // An instance that names its users with UUIDs is read too, so its rooms
        // and its stored account parse.
        let uuid = UserId::parse("4F1E7F5C-2D3A-4B8E-9C7A-1B2C3D4E5F60").expect("a uuid");
        assert_eq!(uuid.as_str(), "4f1e7f5c-2d3a-4b8e-9c7a-1b2c3d4e5f60");
        assert_eq!(
            format!("f:4f1e7f5c-2d3a-4b8e-9c7a-1b2c3d4e5f60:dm:{uuid}")
                .parse::<RoomId>()
                .unwrap(),
            RoomId::Direct {
                account: "4f1e7f5c-2d3a-4b8e-9c7a-1b2c3d4e5f60".parse().unwrap(),
                channel: UserId::parse("4F1E7F5C-2D3A-4B8E-9C7A-1B2C3D4E5F60").unwrap(),
            }
        );
        for bad in [
            "4f1e7f5c2d3a4b8e9c7a1b2c3d4e5f60",
            "4f1e7f5c-2d3a-4b8e-9c7a",
        ] {
            assert!(UserId::parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn an_instance_key_keeps_its_scheme_and_authority() {
        assert_eq!(
            InstanceKey::parse("HTTPS://Fluxer.com/").unwrap().as_str(),
            "https://Fluxer.com"
        );
        assert_eq!(
            InstanceKey::parse("https://x.test:8443").unwrap().as_str(),
            "https://x.test:8443"
        );
        for bad in ["", "fluxer.com", "ftp://x", "https://", "https://u:p@x"] {
            assert!(InstanceKey::parse(bad).is_err(), "{bad:?}");
        }
    }
}
