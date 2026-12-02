//! What names a Fluxer account, the instance it lives on, its user, and the
//! room a message goes to.

use std::fmt;
use std::str::FromStr;

use crate::error::Error;

/// A Fluxer account, as Yapfast stores it: a random identifier, so an account
/// keeps its name however it signs in again.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FluxerAccountId(uuid::Uuid);

impl FluxerAccountId {
    /// Makes an account identifier. Each call is a new account.
    #[must_use]
    pub fn new() -> Self {
        Self(uuid::Uuid::new_v4())
    }

    /// The identifier's bytes, for storage.
    #[must_use]
    pub const fn as_uuid(self) -> uuid::Uuid {
        self.0
    }
}

impl Default for FluxerAccountId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for FluxerAccountId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

impl fmt::Debug for FluxerAccountId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "FluxerAccountId({})", self.0)
    }
}

impl From<uuid::Uuid> for FluxerAccountId {
    fn from(uuid: uuid::Uuid) -> Self {
        Self(uuid)
    }
}

impl From<FluxerAccountId> for uuid::Uuid {
    fn from(id: FluxerAccountId) -> Self {
        id.0
    }
}

impl FromStr for FluxerAccountId {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        uuid::Uuid::parse_str(text.trim())
            .map(Self)
            .map_err(|err| Error::validation(format!("not an account id: {err}")))
    }
}

/// The origin of a Fluxer instance, normalised: lower case, no trailing slash.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FluxerInstanceKey(String);

impl FluxerInstanceKey {
    /// Fluxer's own instance, which a shortcut fills in and nothing special
    /// cases: it discovers itself as any other instance does.
    #[must_use]
    pub fn official() -> Self {
        Self("https://fluxer.com".to_owned())
    }

    /// Reads an instance origin, keeping it only if it is one.
    ///
    /// The origin is lower-cased and its trailing slashes dropped, so
    /// `https://Fluxer.App/` and `https://fluxer.app` are the same instance.
    pub fn parse(origin: &str) -> Result<Self, Error> {
        let trimmed = origin.trim();
        if trimmed.is_empty() {
            return Err(Error::validation("the instance origin is empty"));
        }
        let lower = trimmed.to_ascii_lowercase();
        let Some((scheme, authority)) = lower.split_once("://") else {
            return Err(Error::validation("the instance origin has no scheme"));
        };
        if scheme != "http" && scheme != "https" {
            return Err(Error::validation(
                "the instance origin is not http or https",
            ));
        }
        let authority = authority.trim_end_matches('/');
        if authority.is_empty() {
            return Err(Error::validation("the instance origin has no host"));
        }
        if authority.chars().any(char::is_whitespace) {
            return Err(Error::validation("the instance origin has a space in it"));
        }
        Ok(Self(format!("{scheme}://{authority}")))
    }

    /// The normalised origin.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for FluxerInstanceKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for FluxerInstanceKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "FluxerInstanceKey({})", self.0)
    }
}

impl FromStr for FluxerInstanceKey {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::parse(text)
    }
}

/// Whether an id is a UUID, as the newer accounts are named.
///
/// A UUID has no meaning beyond its spelling, so nothing about it is checked
/// here: Fluxer issues the name, and all Yapfast does with it is store it and
/// ask for it back.
fn is_uuid(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() != 36 {
        return false;
    }
    bytes.iter().enumerate().all(|(at, byte)| match at {
        8 | 13 | 18 | 23 => *byte == b'-',
        _ => byte.is_ascii_hexdigit(),
    })
}

/// A Fluxer user, which Fluxer numbers as a decimal snowflake.
///
/// The digits are kept as they came, and compared as the number they spell, so
/// sorting is by age: the smallest snowflake is the oldest user.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct FluxerUserId(String);

impl FluxerUserId {
    /// Reads an id, refusing anything Fluxer could not have issued.
    ///
    /// Fluxer numbers a user twice over: its own instance issues a snowflake, a
    /// decimal that has to fit an `i64`, and one that has moved to the newer
    /// accounts names them with a UUID instead. Both are ids here; which one an
    /// instance uses is its own business, and a room or a stored account is
    /// keyed by whichever it sent.
    pub fn parse(text: &str) -> Result<Self, Error> {
        let id = text.trim();
        if id.is_empty() {
            return Err(Error::validation("the user id is empty"));
        }
        if is_uuid(id) {
            return Ok(Self(id.to_ascii_lowercase()));
        }
        if id.len() > 1 && id.starts_with('0') {
            return Err(Error::validation("the user id has a leading zero"));
        }
        if !id.bytes().all(|b| b.is_ascii_digit()) {
            return Err(Error::validation("the user id is not an id"));
        }
        id.parse::<i64>()
            .map_err(|_| Error::validation("the user id is larger than i64::MAX"))?;
        Ok(Self(id.to_owned()))
    }

    /// The snowflake's digits.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl PartialOrd for FluxerUserId {
    fn partial_cmp(&self, other: &Self) -> Option<core::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for FluxerUserId {
    fn cmp(&self, other: &Self) -> core::cmp::Ordering {
        // No leading zeros, so the longer number is the larger one.
        self.0
            .len()
            .cmp(&other.0.len())
            .then_with(|| self.0.cmp(&other.0))
    }
}

impl fmt::Display for FluxerUserId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for FluxerUserId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "FluxerUserId({})", self.0)
    }
}

impl FromStr for FluxerUserId {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::parse(text)
    }
}

/// Who an account is on one instance: the account, the instance and the user.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct FluxerAccountKey {
    /// Yapfast's own name for the account.
    pub account: FluxerAccountId,
    /// The instance the account is on.
    pub instance: FluxerInstanceKey,
    /// The user the account signed in as there.
    pub user: FluxerUserId,
}

impl FluxerAccountKey {
    /// Puts a key together.
    #[must_use]
    pub const fn new(
        account: FluxerAccountId,
        instance: FluxerInstanceKey,
        user: FluxerUserId,
    ) -> Self {
        Self {
            account,
            instance,
            user,
        }
    }
}

/// The room a message goes to: a channel on an instance, or a direct message.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum RoomId {
    /// A channel of a guild.
    Guild {
        /// The account that is looking.
        account: FluxerAccountId,
        /// The guild the channel belongs to.
        guild: FluxerUserId,
        /// The channel itself.
        channel: FluxerUserId,
    },
    /// A direct message, which Fluxer numbers as a channel and has no guild for.
    Dm {
        /// The account that is looking.
        account: FluxerAccountId,
        /// The direct message's channel.
        channel: FluxerUserId,
    },
}

impl RoomId {
    /// The account that is looking at the room.
    #[must_use]
    pub const fn account(&self) -> FluxerAccountId {
        match self {
            Self::Guild { account, .. } | Self::Dm { account, .. } => *account,
        }
    }

    /// The channel, guild or direct message, that Fluxer numbers.
    #[must_use]
    pub const fn channel(&self) -> &FluxerUserId {
        match self {
            Self::Guild { channel, .. } | Self::Dm { channel, .. } => channel,
        }
    }

    /// Reads the form `Display` writes:
    /// `f:<account>:g:<guild>:c:<channel>` or `f:<account>:dm:<channel>`.
    pub fn parse(text: &str) -> Result<Self, Error> {
        let rest = text
            .strip_prefix("f:")
            .ok_or_else(|| Error::validation("the room id does not start with f:"))?;
        let (account, rest) = rest
            .split_at_checked(36)
            .ok_or_else(|| Error::validation("the room id has no account in it"))?;
        let account: FluxerAccountId = account.parse()?;
        let rest = rest
            .strip_prefix(':')
            .ok_or_else(|| Error::validation("the room id has no separator after its account"))?;
        if let Some(rest) = rest.strip_prefix("g:") {
            let (guild, channel) = rest
                .split_once(":c:")
                .ok_or_else(|| Error::validation("the guild room id has no channel in it"))?;
            return Ok(Self::Guild {
                account,
                guild: FluxerUserId::parse(guild)?,
                channel: FluxerUserId::parse(channel)?,
            });
        }
        if let Some(channel) = rest.strip_prefix("dm:") {
            return Ok(Self::Dm {
                account,
                channel: FluxerUserId::parse(channel)?,
            });
        }
        Err(Error::validation(
            "the room id names neither a guild nor a direct message",
        ))
    }
}

impl fmt::Display for RoomId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Guild {
                account,
                guild,
                channel,
            } => write!(f, "f:{account}:g:{guild}:c:{channel}"),
            Self::Dm { account, channel } => write!(f, "f:{account}:dm:{channel}"),
        }
    }
}

impl FromStr for RoomId {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::parse(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_snowflake_may_be_zero() {
        let id = FluxerUserId::parse("0").expect("zero is a snowflake");
        assert_eq!(id.as_str(), "0");
    }

    #[test]
    fn the_largest_snowflake_is_i64_max() {
        let id = FluxerUserId::parse("9223372036854775807").expect("i64::MAX fits");
        assert_eq!(id.as_str(), "9223372036854775807");
    }

    #[test]
    fn a_snowflake_above_i64_max_is_refused() {
        assert!(FluxerUserId::parse("9223372036854775808").is_err());
    }

    #[test]
    fn a_leading_zero_is_refused() {
        assert!(FluxerUserId::parse("0123").is_err());
    }

    #[test]
    fn a_non_digit_is_refused() {
        assert!(FluxerUserId::parse("123a").is_err());
        assert!(FluxerUserId::parse("-1").is_err());
        // Almost a UUID is not one, and is not a snowflake either.
        assert!(FluxerUserId::parse("123e4567-e89b-12d3-a456-42661417400").is_err());
        assert!(FluxerUserId::parse("123e4567xe89b-12d3-a456-426614174000").is_err());
    }

    #[test]
    fn a_uuid_names_a_user_too() {
        // An instance that numbers its accounts with UUIDs: the spritzig one
        // this was reported against does, and nothing about it is a number.
        let id = FluxerUserId::parse("4F1E7F5C-2D3A-4B8E-9C7A-1B2C3D4E5F60").expect("a uuid");
        assert_eq!(id.as_str(), "4f1e7f5c-2d3a-4b8e-9c7a-1b2c3d4e5f60");
        // Its order is its spelling's, which only has to hold still.
        assert!(
            FluxerUserId::parse("4f1e7f5c-2d3a-4b8e-9c7a-1b2c3d4e5f60").unwrap()
                < FluxerUserId::parse("5f1e7f5c-2d3a-4b8e-9c7a-1b2c3d4e5f60").unwrap()
        );
    }

    #[test]
    fn an_empty_snowflake_is_refused() {
        assert!(FluxerUserId::parse("").is_err());
    }

    #[test]
    fn snowflakes_sort_by_their_number() {
        let nine = FluxerUserId::parse("9").expect("valid");
        let ten = FluxerUserId::parse("10").expect("valid");
        let big = FluxerUserId::parse("9223372036854775807").expect("valid");
        assert!(nine < ten);
        assert!(ten < big);
    }

    #[test]
    fn an_instance_origin_is_normalised() {
        let key = FluxerInstanceKey::parse(" https://Fluxer.App/ ").expect("an origin");
        assert_eq!(key.as_str(), "https://fluxer.app");
        assert!(FluxerInstanceKey::parse("fluxer.app").is_err());
        assert!(FluxerInstanceKey::parse("").is_err());
    }

    #[test]
    fn a_guild_room_id_round_trips() {
        let account = FluxerAccountId::new();
        let room = RoomId::Guild {
            account,
            guild: FluxerUserId::parse("1").expect("valid"),
            channel: FluxerUserId::parse("2").expect("valid"),
        };
        let text = room.to_string();
        assert_eq!(text, format!("f:{account}:g:1:c:2"));
        assert_eq!(RoomId::parse(&text).expect("a room id"), room);
    }

    #[test]
    fn a_direct_message_room_id_round_trips() {
        let account = FluxerAccountId::new();
        let room = RoomId::Dm {
            account,
            channel: FluxerUserId::parse("9223372036854775807").expect("valid"),
        };
        let text = room.to_string();
        assert_eq!(text, format!("f:{account}:dm:9223372036854775807"));
        assert_eq!(RoomId::parse(&text).expect("a room id"), room);
    }

    #[test]
    fn a_bad_room_id_is_refused() {
        let account = FluxerAccountId::new();
        assert!(RoomId::parse("").is_err());
        assert!(RoomId::parse("g:1:c:2").is_err());
        assert!(RoomId::parse(&format!("f:{account}")).is_err());
        assert!(RoomId::parse(&format!("f:{account}:dm:")).is_err());
        assert!(RoomId::parse(&format!("f:{account}:dm:01")).is_err());
        assert!(RoomId::parse(&format!("f:{account}:dm:x")).is_err());
        assert!(RoomId::parse(&format!("f:{account}:g:1")).is_err());
        assert!(RoomId::parse(&format!("f:{account}:x:1")).is_err());
        assert!(RoomId::parse("f:nonsense:dm:1").is_err());
    }
}
