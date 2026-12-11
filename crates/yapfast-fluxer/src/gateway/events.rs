//! What the instance dispatches, and what Yapfast does with it.
//!
//! An event this build knows is typed; one it does not is kept whole, without
//! its secrets, so a newer instance does not end a session and a diagnostic can
//! still say what arrived. A known event whose payload is malformed is a
//! bounded protocol error, never a panic.

use serde::Deserialize;
use serde_json::Value;

use crate::error::Error;

/// A dispatched event.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The session is ready: the account, its guilds and its direct messages.
    Ready(Ready),
    /// A dropped session came back.
    Resumed(Resumed),
    /// A guild the account is in, whole.
    GuildCreate(Value),
    /// A guild's channels, roles and emoji replaced wholesale.
    GuildSync(Value),
    /// A guild changed.
    GuildUpdate(Value),
    /// A guild the account left or was removed from.
    GuildDelete(Value),
    /// A channel was made or changed.
    ChannelCreate(Value),
    /// A channel changed.
    ChannelUpdate(Value),
    /// A channel was deleted.
    ChannelDelete(Value),
    /// A message arrived.
    MessageCreate(Value),
    /// A message was edited.
    MessageUpdate(Value),
    /// A message was deleted.
    MessageDelete(Value),
    /// Someone typed, or stopped typing.
    TypingStart(Value),
    /// A reaction was added or taken away.
    Reaction(Value),
    /// Someone took a reaction back.
    ReactionRemove(Value),
    /// A message was pinned or unpinned.
    Pins(Value),
    /// A member joined, changed or left.
    GuildMember(Value),
    /// A member was removed, banned or timed out.
    GuildMemberRemove(Value),
    /// A role changed.
    GuildRole(Value),
    /// The account's own relationships changed.
    Relationship(Value),
    /// The account's own settings changed.
    Settings(Value),
    /// A call's state changed.
    Call(Value),
    /// A voice server answered with what to connect to.
    VoiceServerUpdate(Value),
    /// The account's sessions changed.
    AuthSessionChange(Value),
    /// A thread changed.
    Thread(Value),
    /// A thread's members changed.
    ThreadMembers(Value),
    /// A poll was voted in or closed.
    Poll(Value),
    /// A scheduled event changed.
    ScheduledEvent(Value),
    /// A server's commands or application changed.
    Application(Value),
    /// An unfurl was made ready.
    Unfurl(Value),
    /// A count the client asked for.
    Count(Value),
    /// An event this build does not know, kept whole for diagnostics.
    Unknown {
        /// The event's name.
        name: String,
        /// Its payload, kept without any secret in it.
        payload: Value,
    },
}

/// The session's first event.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Ready {
    /// The session id, which a resume names.
    pub session_id: Option<String>,
    /// The account's own user.
    pub user: Option<Value>,
    /// The guilds the account is in, as the instance lists them.
    pub guilds: Vec<Value>,
    /// The account's direct messages.
    pub private_channels: Vec<Value>,
}

/// A resumed session.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Resumed {
    /// The session id, which is the one that was resumed.
    pub session_id: Option<String>,
}

impl Event {
    /// The name the instance sent it under.
    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            Self::Ready(_) => "READY",
            Self::Resumed(_) => "RESUMED",
            Self::GuildCreate(_) => "GUILD_CREATE",
            Self::GuildSync(_) => "GUILD_SYNC",
            Self::GuildUpdate(_) => "GUILD_UPDATE",
            Self::GuildDelete(_) => "GUILD_DELETE",
            Self::ChannelCreate(_) => "CHANNEL_CREATE",
            Self::ChannelUpdate(_) => "CHANNEL_UPDATE",
            Self::ChannelDelete(_) => "CHANNEL_DELETE",
            Self::MessageCreate(_) => "MESSAGE_CREATE",
            Self::MessageUpdate(_) => "MESSAGE_UPDATE",
            Self::MessageDelete(_) => "MESSAGE_DELETE",
            Self::TypingStart(_) => "TYPING_START",
            Self::Reaction(_) => "MESSAGE_REACTION_ADD",
            Self::ReactionRemove(_) => "MESSAGE_REACTION_REMOVE",
            Self::Pins(_) => "CHANNEL_PINS_UPDATE",
            Self::GuildMember(_) => "GUILD_MEMBER_UPDATE",
            Self::GuildMemberRemove(_) => "GUILD_MEMBER_REMOVE",
            Self::GuildRole(_) => "GUILD_ROLE_UPDATE",
            Self::Relationship(_) => "RELATIONSHIP_UPDATE",
            Self::Settings(_) => "USER_SETTINGS_UPDATE",
            Self::Call(_) => "CALL_UPDATE",
            Self::VoiceServerUpdate(_) => "VOICE_SERVER_UPDATE",
            Self::AuthSessionChange(_) => "AUTH_SESSION_CHANGE",
            Self::Thread(_) => "THREAD_UPDATE",
            Self::ThreadMembers(_) => "THREAD_MEMBERS_UPDATE",
            Self::Poll(_) => "MESSAGE_POLL_VOTE_ADD",
            Self::ScheduledEvent(_) => "GUILD_SCHEDULED_EVENT_UPDATE",
            Self::Application(_) => "APPLICATION_COMMAND_INDEX_UPDATE",
            Self::Unfurl(_) => "MESSAGE_EMBEDS_UPDATE",
            Self::Count(_) => "GUILD_MEMBER_COUNT_UPDATE",
            Self::Unknown { name, .. } => name,
        }
    }

    /// Reads a dispatch by its name.
    pub fn parse(name: &str, payload: Value) -> Result<Self, Error> {
        Ok(match name {
            "READY" => Self::Ready(from(payload)?),
            "RESUMED" => Self::Resumed(from(payload)?),
            "GUILD_CREATE" => Self::GuildCreate(payload),
            "GUILD_SYNC" => Self::GuildSync(payload),
            "GUILD_UPDATE" => Self::GuildUpdate(payload),
            "GUILD_DELETE" => Self::GuildDelete(payload),
            "CHANNEL_CREATE" => Self::ChannelCreate(payload),
            "CHANNEL_UPDATE" => Self::ChannelUpdate(payload),
            "CHANNEL_DELETE" => Self::ChannelDelete(payload),
            "MESSAGE_CREATE" => Self::MessageCreate(payload),
            "MESSAGE_UPDATE" => Self::MessageUpdate(payload),
            "MESSAGE_DELETE" => Self::MessageDelete(payload),
            "TYPING_START" => Self::TypingStart(payload),
            "MESSAGE_REACTION_REMOVE" => Self::ReactionRemove(payload),
            name if name.starts_with("MESSAGE_REACTION_") => Self::Reaction(payload),
            "CHANNEL_PINS_UPDATE" => Self::Pins(payload),
            name if name.starts_with("GUILD_MEMBER_UPDATE") => Self::GuildMember(payload),
            "GUILD_MEMBER_ADD" => Self::GuildMember(payload),
            "GUILD_MEMBER_REMOVE" => Self::GuildMemberRemove(payload),
            "GUILD_BAN_ADD" | "GUILD_BAN_REMOVE" => Self::GuildMemberRemove(payload),
            name if name.starts_with("GUILD_ROLE_") => Self::GuildRole(payload),
            name if name.starts_with("RELATIONSHIP_") => Self::Relationship(payload),
            name if name.starts_with("USER_SETTINGS_") => Self::Settings(payload),
            name if name.starts_with("CALL_") => Self::Call(payload),
            "VOICE_SERVER_UPDATE" => Self::VoiceServerUpdate(payload),
            "VOICE_STATE_UPDATE" => Self::Call(payload),
            "AUTH_SESSION_CHANGE" => Self::AuthSessionChange(payload),
            name if name.starts_with("THREAD_MEMBERS_") => Self::ThreadMembers(payload),
            name if name.starts_with("THREAD_") => Self::Thread(payload),
            name if name.starts_with("MESSAGE_POLL_") => Self::Poll(payload),
            name if name.starts_with("GUILD_SCHEDULED_EVENT_") => Self::ScheduledEvent(payload),
            name if name.starts_with("APPLICATION_") => Self::Application(payload),
            "MESSAGE_EMBEDS_UPDATE" => Self::Unfurl(payload),
            "GUILD_MEMBER_COUNT_UPDATE" | "CHANNEL_MEMBER_COUNT_UPDATE" => Self::Count(payload),
            name => Self::Unknown {
                name: name.to_owned(),
                payload: redact(payload),
            },
        })
    }

    /// Whether the tracker can apply this event without asking anything else.
    #[must_use]
    pub const fn is_live_only(&self) -> bool {
        matches!(
            self,
            Self::TypingStart(_) | Self::Count(_) | Self::Unknown { .. }
        )
    }
}

fn from<T: serde::de::DeserializeOwned>(payload: Value) -> Result<T, Error> {
    // A ready with no payload at all is an instance saying nothing rather than
    // a malformed event, so it reads as the empty one.
    let payload = if payload.is_null() {
        Value::Object(serde_json::Map::new())
    } else {
        payload
    };
    serde_json::from_value(payload).map_err(|err| {
        Error::api(format!(
            "a known event's payload was not what it should be: {err}"
        ))
    })
}

/// The parts of an unknown payload that could carry a secret, removed.
///
/// An unknown event is kept for diagnostics and nothing else, so the token
/// fields an instance might add have no reason to survive.
fn redact(mut payload: Value) -> Value {
    const SECRETS: &[&str] = &[
        "token",
        "secret",
        "password",
        "session_token",
        "access_token",
    ];
    fn walk(value: &mut Value) {
        match value {
            Value::Object(map) => {
                for (key, value) in map.iter_mut() {
                    if SECRETS
                        .iter()
                        .any(|secret| key.eq_ignore_ascii_case(secret))
                    {
                        *value = Value::String("<redacted>".to_owned());
                    } else {
                        walk(value);
                    }
                }
            }
            Value::Array(items) => {
                for item in items {
                    walk(item);
                }
            }
            _ => {}
        }
    }
    walk(&mut payload);
    payload
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ready_and_resumed_are_read() {
        let ready = Event::parse(
            "READY",
            json!({"session_id": "abc", "user": {"id": "10"}, "guilds": [], "private_channels": []}),
        )
        .expect("ready");
        match &ready {
            Event::Ready(ready) => assert_eq!(ready.session_id.as_deref(), Some("abc")),
            other => panic!("{other:?}"),
        }
        assert_eq!(ready.name(), "READY");

        // A ready with nothing in it is still a ready, not an error.
        let empty = Event::parse("READY", json!({})).expect("an empty ready");
        assert!(matches!(empty, Event::Ready(_)));
        assert!(Event::parse("READY", json!(null)).is_ok());

        let resumed = Event::parse("RESUMED", json!({"session_id": "abc"})).unwrap();
        assert_eq!(resumed.name(), "RESUMED");

        // A ready that is not an object is a bounded error.
        assert!(Event::parse("READY", json!("nope")).is_err());
    }

    #[test]
    fn known_events_keep_their_payload_whole() {
        let event = Event::parse("MESSAGE_CREATE", json!({"id": "1", "content": "hi"})).unwrap();
        assert_eq!(event.name(), "MESSAGE_CREATE");
        match &event {
            Event::MessageCreate(payload) => assert_eq!(payload["content"], "hi"),
            other => panic!("{other:?}"),
        }
        assert!(!event.is_live_only());
    }

    #[test]
    fn reaction_and_relationship_families_are_recognised() {
        for (name, expected) in [
            ("MESSAGE_REACTION_ADD", "MESSAGE_REACTION_ADD"),
            ("MESSAGE_REACTION_REMOVE", "MESSAGE_REACTION_REMOVE"),
            ("MESSAGE_REACTION_REMOVE_ALL", "MESSAGE_REACTION_ADD"),
            ("RELATIONSHIP_ADD", "RELATIONSHIP_UPDATE"),
            ("GUILD_ROLE_CREATE", "GUILD_ROLE_UPDATE"),
            ("CALL_CREATE", "CALL_UPDATE"),
            ("THREAD_CREATE", "THREAD_UPDATE"),
            ("THREAD_MEMBERS_UPDATE", "THREAD_MEMBERS_UPDATE"),
            ("MESSAGE_POLL_VOTE_ADD", "MESSAGE_POLL_VOTE_ADD"),
            (
                "GUILD_SCHEDULED_EVENT_CREATE",
                "GUILD_SCHEDULED_EVENT_UPDATE",
            ),
            (
                "APPLICATION_COMMAND_INDEX_UPDATE",
                "APPLICATION_COMMAND_INDEX_UPDATE",
            ),
            ("GUILD_BAN_ADD", "GUILD_MEMBER_REMOVE"),
        ] {
            let event = Event::parse(name, json!({})).unwrap();
            assert_eq!(event.name(), expected, "{name}");
        }
    }

    #[test]
    fn an_unknown_event_is_kept_without_its_secrets() {
        let event = Event::parse(
            "FUTURE_THING",
            json!({"id": "1", "token": "very-secret", "nested": {"Password": "hunter2", "ok": true}}),
        )
        .unwrap();
        assert_eq!(event.name(), "FUTURE_THING");
        match &event {
            Event::Unknown { payload, .. } => {
                let text = payload.to_string();
                assert!(!text.contains("very-secret"), "{text}");
                assert!(!text.contains("hunter2"), "{text}");
                assert_eq!(payload["id"], "1");
                assert_eq!(payload["nested"]["ok"], true);
            }
            other => panic!("{other:?}"),
        }
        assert!(event.is_live_only());
    }

    #[test]
    fn typing_and_counts_are_live_only() {
        for name in [
            "TYPING_START",
            "GUILD_MEMBER_COUNT_UPDATE",
            "CHANNEL_MEMBER_COUNT_UPDATE",
        ] {
            assert!(
                Event::parse(name, json!({})).unwrap().is_live_only(),
                "{name}"
            );
        }
    }
}
