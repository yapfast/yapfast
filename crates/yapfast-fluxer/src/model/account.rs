//! A person, and what they are doing.

use serde::{Deserialize, Serialize};

use super::Id;

/// A Fluxer user.
///
/// Only the fields the window shows or the tracker keys on are typed: an
/// instance may send more, and does, and none of it needs a field here.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct User {
    /// Who they are.
    pub id: Id,
    /// Their name, which is what a mention spells.
    pub username: String,
    /// What is shown beside their messages.
    #[serde(default)]
    pub global_name: Option<String>,
    /// The nickname this account gives them, when one was sent.
    #[serde(default)]
    pub nickname: Option<String>,
    /// Their avatar's hash, when they have one.
    #[serde(default)]
    pub avatar: Option<String>,
    /// Whether the account is a bot.
    #[serde(default)]
    pub bot: bool,
}

impl User {
    /// The name to show: the global name, the nickname, or the username.
    #[must_use]
    pub fn display_name(&self) -> &str {
        self.nickname
            .as_deref()
            .or(self.global_name.as_deref())
            .unwrap_or(&self.username)
    }
}

/// What a person is doing, as the instance last said.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct UserPresence {
    /// The status they show.
    pub status: Option<String>,
    /// What they are doing.
    pub activities: Vec<Activity>,
}

/// Something a person is doing.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Activity {
    /// Its name.
    #[serde(default)]
    pub name: String,
    /// Its kind, which the instance numbers.
    #[serde(rename = "type", default)]
    pub kind: Option<u8>,
    /// What it says, when it says anything.
    #[serde(default)]
    pub state: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_user_reads_with_only_what_it_requires() {
        let user: User = serde_json::from_value(json!({"id": "10", "username": "ann"})).unwrap();
        assert_eq!(user.display_name(), "ann");
        assert_eq!(user.global_name, None);
        assert!(!user.bot);

        let named: User = serde_json::from_value(json!({
            "id": "10",
            "username": "ann",
            "global_name": "Ann B",
            "nickname": "Annie",
            "unknown_field": {"nested": true},
        }))
        .unwrap();
        assert_eq!(named.display_name(), "Annie");
        let plain: User = serde_json::from_value(json!({
            "id": "10",
            "username": "ann",
            "global_name": "Ann B",
        }))
        .unwrap();
        assert_eq!(plain.display_name(), "Ann B");
    }

    #[test]
    fn a_user_without_a_name_or_id_is_refused() {
        assert!(serde_json::from_value::<User>(json!({"id": "10"})).is_err());
        assert!(serde_json::from_value::<User>(json!({"username": "ann"})).is_err());
        assert!(serde_json::from_value::<User>(json!({})).is_err());
        // Ids stay strings, so a number is not what Fluxer sends.
        assert!(serde_json::from_value::<User>(json!({"id": 10, "username": "ann"})).is_err());
    }

    #[test]
    fn a_presence_with_nothing_in_it_is_fine() {
        let presence: UserPresence = serde_json::from_value(json!({})).unwrap();
        assert_eq!(presence, UserPresence::default());
        let doing: UserPresence = serde_json::from_value(json!({
            "status": "online",
            "activities": [{"name": "a game", "type": 0, "state": "in a lobby"}],
        }))
        .unwrap();
        assert_eq!(doing.activities[0].kind, Some(0));
        assert_eq!(doing.activities[0].state.as_deref(), Some("in a lobby"));
    }
}
