//! Fluxer's objects as serde models, and the state the tracker keeps of them.
//!
//! Two rules run through every type here. A snowflake is a decimal string and
//! compares as an integer, never as a float. And the four cases of a field —
//! required, optional, nullable, and optional-nullable — are each their own
//! type, so an instance that sends `null` for a field Yapfast expected to be
//! absent is not the same as one that omits it.

pub mod account;
pub mod channel;
pub mod expression;
pub mod guild;
pub mod message;
pub mod snapshot;
pub mod tracker;

pub use account::{User, UserPresence};
pub use channel::{Channel, ChannelKind};
pub use expression::{Category, Expression, ExpressionKind, Gif};
pub use guild::{Guild, Member, Role};
pub use message::{Attachment, Message, Reaction};
pub use snapshot::Snapshot;
pub use tracker::{Applied, Tracker};

use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::error::Error;

/// A field the instance always sends, and that may be `null`.
///
/// `None` is that `null`, which is how a direct message's `guild_id` reads. A
/// field whose absence is an error is written without an `Option` at all, so
/// the two cannot be confused: only an `Option` reads a missing field.
pub type Nullable<T> = Option<T>;

/// Reads one object, refusing a payload that is not the shape it claims.
///
/// The error names the object, never the payload: a message carries a person's
/// words and a token may sit beside them.
pub fn read<T: DeserializeOwned>(what: &str, value: &serde_json::Value) -> Result<T, Error> {
    serde_json::from_value(value.clone())
        .map_err(|err| Error::api(format!("a {what} was not what Fluxer documents: {err}")))
}

/// A snowflake, as the string it is on the wire.
///
/// Fluxer numbers everything with them and sends them as strings, since a
/// 64-bit number would lose digits in a JSON parser that reads floats.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize, serde::Serialize)]
#[serde(transparent)]
pub struct Id(pub String);

impl Id {
    /// A snowflake from anything that spells one.
    #[must_use]
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    /// The snowflake as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The snowflake as its number, when it is one.
    #[must_use]
    pub fn number(&self) -> Option<i64> {
        self.0.parse().ok()
    }

    /// When the thing was made, from the snowflake's own timestamp.
    ///
    /// Fluxer, as Discord does, puts milliseconds since the Unix epoch in the
    /// snowflake's upper bits, shifted by 22.
    #[must_use]
    pub fn created_at_ms(&self) -> Option<u64> {
        let number = u64::try_from(self.number()?).ok()?;
        Some(number >> 22)
    }
}

/// A field an update may leave out, which is not the same as `null`.
///
/// An omitted field keeps what Yapfast had; a `null` clears it. This is the
/// type that tells the two apart.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
#[serde(transparent)]
pub struct Patch<T>(pub Option<Option<T>>);

/// Tells an omitted field from one sent as `null`.
///
/// `Option<T>` alone cannot: serde reads `null` and an absent field alike as
/// `None`, which is the difference this whole type exists to keep. A field
/// written `#[serde(default)]` calls `Default` for an absent one, so only a
/// field that was there reaches this.
impl<'de, T: Deserialize<'de>> Deserialize<'de> for Patch<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Option::<T>::deserialize(deserializer).map(|value| Self(Some(value)))
    }
}

impl<T> Patch<T> {
    /// Whether the field was left out of the answer.
    #[must_use]
    pub const fn is_absent(&self) -> bool {
        self.0.is_none()
    }

    /// Whether the field was sent as `null`, which clears it.
    #[must_use]
    pub const fn is_null(&self) -> bool {
        matches!(self.0, Some(None))
    }

    /// A value to keep, if one was sent.
    #[must_use]
    pub fn value(&self) -> Option<&T> {
        match &self.0 {
            Some(Some(value)) => Some(value),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_snowflake_is_a_string_that_names_a_time() {
        let id = Id::new("175928847299117063");
        assert_eq!(id.as_str(), "175928847299117063");
        assert_eq!(id.number(), Some(175_928_847_299_117_063));
        // The upper bits are milliseconds since the epoch.
        assert_eq!(id.created_at_ms(), Some(175_928_847_299_117_063u64 >> 22));
        assert_eq!(Id::new("0").created_at_ms(), Some(0));
        assert_eq!(Id::new("spam").number(), None);
        assert_eq!(Id::new("spam").created_at_ms(), None);
        // Reading one keeps it a string, digits intact.
        let read_back: Id = serde_json::from_value(json!("175928847299117063")).unwrap();
        assert_eq!(read_back, id);
        assert_eq!(
            serde_json::to_value(&read_back).unwrap(),
            json!("175928847299117063")
        );
    }

    #[test]
    fn an_absent_field_is_not_a_null_one() {
        #[derive(Deserialize)]
        struct Update {
            #[serde(default)]
            nickname: Patch<String>,
        }

        let absent: Update = serde_json::from_value(json!({})).unwrap();
        assert!(absent.nickname.is_absent());
        assert!(!absent.nickname.is_null());
        assert_eq!(absent.nickname.value(), None);

        let cleared: Update = serde_json::from_value(json!({"nickname": null})).unwrap();
        assert!(!cleared.nickname.is_absent());
        assert!(cleared.nickname.is_null());
        assert_eq!(cleared.nickname.value(), None);

        let set: Update = serde_json::from_value(json!({"nickname": "ann"})).unwrap();
        assert!(!set.nickname.is_absent());
        assert!(!set.nickname.is_null());
        assert_eq!(set.nickname.value().map(String::as_str), Some("ann"));
    }

    #[test]
    fn a_nullable_field_reads_null_and_a_required_one_cannot_be_left_out() {
        #[derive(Deserialize)]
        struct Optional {
            #[serde(default)]
            guild_id: Nullable<Id>,
        }
        let private: Optional = serde_json::from_value(json!({"guild_id": null})).unwrap();
        assert_eq!(private.guild_id, None);
        let unnamed: Optional = serde_json::from_value(json!({})).unwrap();
        assert_eq!(unnamed.guild_id, None);
        let guild: Optional = serde_json::from_value(json!({"guild_id": "1"})).unwrap();
        assert_eq!(guild.guild_id, Some(Id::new("1")));

        // A field with no `Option` at all is required, so leaving it out is an
        // answer that is not what was asked for, which `read` reports without
        // repeating the payload.
        #[derive(Deserialize)]
        struct Required {
            id: Id,
            #[serde(default)]
            guild_id: Nullable<Id>,
        }
        assert!(read::<Required>("message", &json!({})).is_err());
        let read_back: Required =
            read("message", &json!({"id": "1", "guild_id": null})).expect("a message");
        assert_eq!(read_back.guild_id, None);
        assert_eq!(read_back.id, Id::new("1"));
    }
}
