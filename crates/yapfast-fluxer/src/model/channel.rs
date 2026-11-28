//! A channel: a room in a guild, or a direct message.

use serde::{Deserialize, Serialize};

use super::Id;

/// What a channel is for.
///
/// The kinds are what the window acts on: a text channel takes messages, a
/// voice channel takes a call, a category holds channels and takes neither.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(from = "u8", into = "u8")]
pub enum ChannelKind {
    /// A guild's text channel.
    #[default]
    Text,
    /// A direct message.
    Dm,
    /// A group direct message.
    GroupDm,
    /// A guild's voice channel.
    Voice,
    /// A category of channels.
    Category,
    /// A thread.
    Thread,
    /// A forum, whose threads are its posts.
    Forum,
    /// A kind this build does not know, kept as the number it came as.
    Other(u8),
}

impl From<u8> for ChannelKind {
    fn from(kind: u8) -> Self {
        match kind {
            0 => Self::Text,
            1 => Self::Dm,
            3 => Self::GroupDm,
            2 => Self::Voice,
            4 => Self::Category,
            5 => Self::Thread,
            6 => Self::Forum,
            other => Self::Other(other),
        }
    }
}

impl From<ChannelKind> for u8 {
    fn from(kind: ChannelKind) -> Self {
        match kind {
            ChannelKind::Text => 0,
            ChannelKind::Dm => 1,
            ChannelKind::GroupDm => 3,
            ChannelKind::Voice => 2,
            ChannelKind::Category => 4,
            ChannelKind::Thread => 5,
            ChannelKind::Forum => 6,
            ChannelKind::Other(other) => other,
        }
    }
}

impl ChannelKind {
    /// Whether messages go here.
    #[must_use]
    pub const fn takes_messages(self) -> bool {
        matches!(self, Self::Text | Self::Dm | Self::GroupDm | Self::Thread)
    }

    /// Whether a call goes here.
    #[must_use]
    pub const fn takes_calls(self) -> bool {
        matches!(self, Self::Voice | Self::Dm | Self::GroupDm)
    }

    /// Whether this holds other channels.
    #[must_use]
    pub const fn holds_channels(self) -> bool {
        matches!(self, Self::Category)
    }
}

/// A channel.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Channel {
    /// The channel.
    pub id: Id,
    /// What it is for.
    #[serde(rename = "type")]
    pub kind: ChannelKind,
    /// Its name, which a direct message has none of.
    #[serde(default)]
    pub name: Option<String>,
    /// The guild it is in, which a direct message has none of.
    #[serde(default)]
    pub guild_id: Option<Id>,
    /// The category it sits in, if any.
    #[serde(default)]
    pub parent_id: Option<Id>,
    /// Its position in that category.
    #[serde(default)]
    pub position: i32,
    /// The people in a direct message, besides this account.
    #[serde(default)]
    pub recipients: Vec<super::User>,
    /// The topic, shown above the messages.
    #[serde(default)]
    pub topic: Option<String>,
    /// How many messages a thread holds, which the instance counts for it.
    #[serde(default)]
    pub message_count: Option<u32>,
    /// Whether a thread is archived, which a live one is not.
    #[serde(default)]
    pub archived: Option<bool>,
    /// When a thread was last active.
    #[serde(default)]
    pub last_message_id: Option<Id>,
}

impl Channel {
    /// The name to show, which a direct message takes from its people.
    #[must_use]
    pub fn display_name(&self) -> String {
        if let Some(name) = &self.name {
            return name.clone();
        }
        if self.recipients.is_empty() {
            return "Direct message".to_owned();
        }
        self.recipients
            .iter()
            .map(super::User::display_name)
            .collect::<Vec<_>>()
            .join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn every_kind_round_trips_through_its_number() {
        for (kind, number) in [
            (ChannelKind::Text, 0),
            (ChannelKind::Dm, 1),
            (ChannelKind::Voice, 2),
            (ChannelKind::GroupDm, 3),
            (ChannelKind::Category, 4),
            (ChannelKind::Thread, 5),
            (ChannelKind::Forum, 6),
            (ChannelKind::Other(200), 200),
        ] {
            assert_eq!(u8::from(kind), number);
            assert_eq!(ChannelKind::from(number), kind);
        }
    }

    #[test]
    fn what_a_kind_is_for() {
        assert!(ChannelKind::Text.takes_messages());
        assert!(!ChannelKind::Voice.takes_messages());
        assert!(ChannelKind::Voice.takes_calls());
        assert!(ChannelKind::Dm.takes_calls());
        assert!(ChannelKind::Dm.takes_messages());
        assert!(ChannelKind::Category.holds_channels());
        assert!(!ChannelKind::Category.takes_messages());
        assert!(!ChannelKind::Other(200).takes_messages());
    }

    #[test]
    fn a_channel_reads_with_only_its_id_and_kind() {
        let channel: Channel = serde_json::from_value(json!({"id": "1", "type": 0})).unwrap();
        assert_eq!(channel.kind, ChannelKind::Text);
        assert_eq!(channel.display_name(), "Direct message");
        assert!(serde_json::from_value::<Channel>(json!({"id": "1"})).is_err());
    }

    #[test]
    fn a_direct_message_is_named_by_its_people() {
        let dm: Channel = serde_json::from_value(json!({
            "id": "1",
            "type": 1,
            "recipients": [
                {"id": "10", "username": "ann", "global_name": "Ann"},
                {"id": "11", "username": "bob"},
            ],
        }))
        .unwrap();
        assert_eq!(dm.kind, ChannelKind::Dm);
        assert_eq!(dm.display_name(), "Ann, bob");
        assert!(dm.guild_id.is_none());
        assert_eq!(dm.parent_id, None);
    }

    #[test]
    fn a_kind_this_build_does_not_know_is_kept() {
        let channel: Channel = serde_json::from_value(json!({"id": "1", "type": 200})).unwrap();
        assert_eq!(channel.kind, ChannelKind::Other(200));
        assert_eq!(serde_json::to_value(&channel).unwrap()["type"], 200);
    }
}
