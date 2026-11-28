//! A guild, its members and its roles.

use serde::{Deserialize, Serialize};

use super::Id;

/// A guild: what the window shows as a server.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Guild {
    /// The guild.
    pub id: Id,
    /// Its name.
    pub name: String,
    /// The icon's hash, when it has one.
    #[serde(default)]
    pub icon: Option<String>,
    /// The channel shown when the guild is opened.
    #[serde(default)]
    pub system_channel_id: Option<Id>,
    /// Its channels, when the instance sent them with it.
    #[serde(default)]
    pub channels: Vec<super::Channel>,
    /// Its roles.
    #[serde(default)]
    pub roles: Vec<Role>,
    /// Its emoji.
    #[serde(default)]
    pub emojis: Vec<Emoji>,
}

/// A role.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Role {
    /// The role.
    pub id: Id,
    /// Its name.
    pub name: String,
    /// Its colour, as a number.
    #[serde(default)]
    pub color: u32,
    /// Whether it is shown apart from the others in a member list.
    #[serde(default)]
    pub hoist: bool,
    /// Its position, which decides which colour wins.
    #[serde(default)]
    pub position: i32,
    /// Its permissions, as a bitset.
    #[serde(default)]
    pub permissions: String,
}

/// A member of a guild.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Member {
    /// The person.
    pub user: super::User,
    /// Their nickname there.
    #[serde(default)]
    pub nick: Option<String>,
    /// Their roles.
    #[serde(default)]
    pub roles: Vec<Id>,
    /// When they joined, as a timestamp in milliseconds.
    #[serde(default)]
    pub joined_at: Option<String>,
}

/// An emoji, or a sticker, which Fluxer models alike.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Emoji {
    /// The emoji.
    pub id: Id,
    /// Its name.
    #[serde(default)]
    pub name: Option<String>,
    /// Whether it animates.
    #[serde(default)]
    pub animated: bool,
    /// Whether only this guild may use it.
    #[serde(default)]
    pub available: bool,
}

impl Member {
    /// The name to show for the member in the guild.
    #[must_use]
    pub fn display_name(&self) -> &str {
        self.nick.as_deref().unwrap_or(&self.user.username)
    }

    /// Whether the member has a role.
    #[must_use]
    pub fn has_role(&self, role: &Id) -> bool {
        self.roles.contains(role)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_guild_reads_with_only_its_id_and_name() {
        let guild: Guild = serde_json::from_value(json!({"id": "1", "name": "A server"})).unwrap();
        assert!(guild.channels.is_empty());
        assert!(guild.roles.is_empty());
        assert_eq!(guild.icon, None);
        assert!(serde_json::from_value::<Guild>(json!({"id": "1"})).is_err());
    }

    #[test]
    fn a_member_shows_their_nickname_when_they_have_one() {
        let member: Member = serde_json::from_value(json!({
            "user": {"id": "10", "username": "ann"},
            "nick": "Annie",
            "roles": ["1", "2"],
        }))
        .unwrap();
        assert_eq!(member.display_name(), "Annie");
        assert!(member.has_role(&Id::new("1")));
        assert!(!member.has_role(&Id::new("3")));

        let plain: Member =
            serde_json::from_value(json!({"user": {"id": "10", "username": "ann"}})).unwrap();
        assert_eq!(plain.display_name(), "ann");
        assert!(plain.roles.is_empty());
    }

    #[test]
    fn a_role_keeps_its_permissions_as_the_string_they_came_as() {
        let role: Role = serde_json::from_value(json!({
            "id": "1",
            "name": "moderator",
            "permissions": "18446744073709551615",
            "color": 16711680,
        }))
        .unwrap();
        // A bitset beyond a float's precision survives as text.
        assert_eq!(role.permissions, "18446744073709551615");
        assert_eq!(role.color, 16_711_680);
        assert!(!role.hoist);
    }
}
