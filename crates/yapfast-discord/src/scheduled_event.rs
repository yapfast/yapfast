//! A server's scheduled events: what one shows, making and changing one,
//! being interested in it, and starting or ending it. Discord's client
//! resolves an event with `GET /guilds/{guild}/scheduled-events/{event}`,
//! lists a server's with `GET /guilds/{guild}/scheduled-events` (with
//! `with_user_count=true` for how many are interested), reads this account's
//! subscriptions with `GET /users/@me/scheduled-events`, subscribes or
//! unsubscribes with `PUT` or `DELETE` on
//! `/guilds/{guild}/scheduled-events/{event}/users/@me`, and makes, changes
//! or deletes them with `POST`, `PATCH` or `DELETE` on
//! `/guilds/{guild}/scheduled-events`; see
//! https://docs.discord.food/resources/guild-scheduled-event.

use serde_json::{Value, json};

/// An event that hasn't started yet, and one going on now.
const SCHEDULED: u64 = 1;
const ACTIVE: u64 = 2;
/// The response of a subscription the Interested button makes.
pub const INTERESTED: u64 = 1;
/// An event only a server's members see, as Discord's client makes them.
const GUILD_ONLY: u64 = 2;

/// Where a scheduled event happens.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Kind {
    /// In a stage channel.
    Stage,
    /// In a voice channel.
    Voice,
    /// Somewhere else: a place or a link outside Discord's channels.
    External,
}

impl Kind {
    /// The `entity_type` Discord names the kind by.
    pub fn entity_type(self) -> u64 {
        match self {
            Self::Stage => 1,
            Self::Voice => 2,
            Self::External => 3,
        }
    }

    /// The kind an `entity_type` names; none for one Yapfast doesn't know.
    pub fn of(entity_type: u64) -> Option<Self> {
        match entity_type {
            1 => Some(Self::Stage),
            2 => Some(Self::Voice),
            3 => Some(Self::External),
            _ => None,
        }
    }
}

/// What a scheduled event shows from its link or the Events row, from
/// `GET /guilds/{guild}/scheduled-events/{event}` with its user count.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preview {
    pub id: String,
    pub guild: String,
    pub name: String,
    /// What the event says about itself, when it says anything.
    pub description: Option<String>,
    /// When it starts and ends, as Discord timestamps them; an event
    /// somewhere else always says when it ends.
    pub starts_at: String,
    pub ends_at: Option<String>,
    /// The voice or stage channel it happens in, when it happens in one.
    pub channel: Option<String>,
    /// Where it happens, when it happens somewhere else.
    pub location: Option<String>,
    /// Where it happens: a stage channel, a voice channel or somewhere else.
    pub kind: Kind,
    /// Who made the event, by their user id, when Discord says.
    pub creator_id: Option<String>,
    /// Who made the event, by the name Discord shows for them, when it
    /// says.
    pub creator: Option<String>,
    /// How many people are interested, when Discord counts them.
    pub interested_count: Option<u64>,
    /// Its cover image's hash, when it has one; see [`Preview::cover_url`].
    pub image: Option<String>,
    /// The event is going on now.
    pub active: bool,
    /// The event has ended or was canceled, so interest can't change.
    pub over: bool,
    /// This account is interested in the event.
    pub interested: bool,
}

impl Preview {
    /// The preview of a scheduled event object, with whether this
    /// account is interested in it.
    pub fn of(event: &Value, interested: bool) -> Option<Self> {
        let status = event["status"].as_u64().unwrap_or_default();
        let creator = &event["creator"];
        Some(Self {
            id: event["id"].as_str()?.to_owned(),
            guild: event["guild_id"].as_str()?.to_owned(),
            name: event["name"].as_str().unwrap_or_default().to_owned(),
            description: event["description"].as_str().map(str::to_owned),
            starts_at: event["scheduled_start_time"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            ends_at: event["scheduled_end_time"].as_str().map(str::to_owned),
            channel: event["channel_id"].as_str().map(str::to_owned),
            location: event["entity_metadata"]["location"]
                .as_str()
                .map(str::to_owned),
            kind: event["entity_type"]
                .as_u64()
                .and_then(Kind::of)
                .unwrap_or(Kind::External),
            creator_id: event["creator_id"]
                .as_str()
                .or_else(|| creator["id"].as_str())
                .map(str::to_owned),
            creator: creator["global_name"]
                .as_str()
                .or_else(|| creator["username"].as_str())
                .map(str::to_owned),
            interested_count: event["user_count"].as_u64(),
            image: event["image"].as_str().map(str::to_owned),
            active: status == ACTIVE,
            over: !matches!(status, SCHEDULED | ACTIVE),
            interested,
        })
    }

    /// Whether the event hasn't started yet.
    pub fn scheduled(&self) -> bool {
        !self.active && !self.over
    }

    /// The address of its cover image, a square `size` pixels on a side,
    /// when it has one.
    pub fn cover_url(&self, size: u16) -> Option<String> {
        let image = self.image.as_deref()?;
        Some(format!(
            "https://cdn.discordapp.com/guild-events/{}/{image}.png?size={size}",
            self.id
        ))
    }
}

/// A server's scheduled events, as `GET /guilds/{guild}/scheduled-events`
/// with `with_user_count=true` lists them and `subscriptions` (from
/// `GET /users/@me/scheduled-events`) says which this account is interested
/// in, in Discord's order.
pub fn list(events: &Value, subscriptions: &Value) -> Vec<Preview> {
    events
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|event| {
            let id = event["id"].as_str()?;
            Preview::of(event, interested_in(subscriptions, id))
        })
        .collect()
}

/// Whether the event `id` is among this account's subscriptions, from
/// `GET /users/@me/scheduled-events`: subscribed with an interested
/// response, as Discord's Interested button leaves it. A subscription to
/// one occurrence of a recurring event, with its exception id, is an
/// answer of its own and doesn't count for the series.
pub fn interested_in(subscriptions: &Value, id: &str) -> bool {
    subscriptions.as_array().is_some_and(|subscriptions| {
        subscriptions.iter().any(|subscription| {
            subscription["guild_scheduled_event_id"].as_str() == Some(id)
                && subscription["guild_scheduled_event_exception_id"].is_null()
                && subscription["response"].as_u64() == Some(INTERESTED)
        })
    })
}

/// What Discord takes to make a scheduled event or change one, as its editor
/// holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    pub name: String,
    /// What it says about itself; none for nothing.
    pub description: Option<String>,
    pub kind: Kind,
    /// The voice or stage channel it happens in, by its Discord id; none for
    /// one somewhere else.
    pub channel: Option<String>,
    /// Where it happens, for one somewhere else.
    pub location: Option<String>,
    /// When it starts and ends, as ISO 8601 UTC timestamps; an event
    /// somewhere else always ends.
    pub starts_at: String,
    pub ends_at: Option<String>,
}

impl Draft {
    /// The body `POST /guilds/{id}/scheduled-events` takes.
    pub fn create_body(&self) -> Value {
        let mut body = json!({
            "name": self.name,
            "privacy_level": GUILD_ONLY,
            "scheduled_start_time": self.starts_at,
            "entity_type": self.kind.entity_type(),
        });
        if let Some(description) = &self.description {
            body["description"] = json!(description);
        }
        match self.kind {
            Kind::External => {
                body["entity_metadata"] =
                    json!({ "location": self.location.as_deref().unwrap_or_default() });
                body["scheduled_end_time"] = json!(self.ends_at.as_deref().unwrap_or_default());
            }
            Kind::Voice | Kind::Stage => {
                body["channel_id"] = json!(self.channel.as_deref().unwrap_or_default());
                if let Some(ends_at) = &self.ends_at {
                    body["scheduled_end_time"] = json!(ends_at);
                }
            }
        }
        body
    }

    /// The body `PATCH /guilds/{id}/scheduled-events/{event}` takes: every
    /// field the editor holds, null where the event no longer has one, so an
    /// event moved to another kind leaves what the old kind had behind.
    pub fn edit_body(&self) -> Value {
        let mut body = json!({
            "name": self.name,
            "description": self.description,
            "privacy_level": GUILD_ONLY,
            "scheduled_start_time": self.starts_at,
            "scheduled_end_time": self.ends_at,
            "entity_type": self.kind.entity_type(),
        });
        match self.kind {
            Kind::External => {
                body["channel_id"] = Value::Null;
                body["entity_metadata"] =
                    json!({ "location": self.location.as_deref().unwrap_or_default() });
            }
            Kind::Voice | Kind::Stage => {
                body["channel_id"] = json!(self.channel.as_deref().unwrap_or_default());
                body["entity_metadata"] = Value::Null;
            }
        }
        body
    }
}

/// The body that starts (`active` true, status 2) or ends (`active` false,
/// status 3) an event, as Start Event and End Event send it.
pub(crate) fn status_body(active: bool) -> Value {
    json!({ "status": if active { ACTIVE } else { 3 } })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn event(status: u64) -> Value {
        json!({
            "id": "1059954443799498922",
            "guild_id": "1046920999469330512",
            "name": "Alien meetup",
            "description": "Aliens only!",
            "channel_id": null,
            "creator_id": "10",
            "creator": {"id": "10", "username": "dziurwa", "global_name": "Dziurwa"},
            "scheduled_start_time": "2023-12-31T23:00:00+00:00",
            "scheduled_end_time": "2024-01-01T23:00:00+00:00",
            "status": status,
            "entity_type": 3,
            "entity_metadata": {"location": "somewhere in ocean"},
            "image": "4b07ee3046773e8f2c8be856a70bd1a7",
            "user_count": 7,
        })
    }

    #[test]
    fn reads_what_an_event_shows_from_its_link() {
        let preview = Preview::of(&event(1), true).unwrap();
        assert_eq!(preview.name, "Alien meetup");
        assert_eq!(preview.location.as_deref(), Some("somewhere in ocean"));
        assert_eq!(preview.creator.as_deref(), Some("Dziurwa"));
        assert_eq!(preview.creator_id.as_deref(), Some("10"));
        assert_eq!(preview.interested_count, Some(7));
        assert_eq!(preview.kind, Kind::External);
        assert!(preview.interested && !preview.active && !preview.over && preview.scheduled());
        assert_eq!(
            preview.cover_url(1024).as_deref(),
            Some(
                "https://cdn.discordapp.com/guild-events/1059954443799498922/4b07ee3046773e8f2c8be856a70bd1a7.png?size=1024"
            )
        );
        assert!(
            Preview::of(&event(1), false)
                .unwrap()
                .cover_url(512)
                .is_some()
        );
        let mut plain = event(1);
        plain["image"] = Value::Null;
        plain["entity_type"] = json!(2);
        plain["channel_id"] = json!("11");
        let voice = Preview::of(&plain, false).unwrap();
        assert_eq!(voice.kind, Kind::Voice);
        assert_eq!(voice.cover_url(512), None);
    }

    #[test]
    fn an_ended_or_canceled_event_is_over() {
        assert!(Preview::of(&event(3), false).unwrap().over);
        assert!(Preview::of(&event(4), false).unwrap().over);
        assert!(!Preview::of(&event(3), false).unwrap().scheduled());
        let live = Preview::of(&event(2), false).unwrap();
        assert!(live.active && !live.over && !live.scheduled());
    }

    #[test]
    fn a_listing_reads_each_event_with_whether_this_account_is_interested() {
        let subscriptions = json!([
            {"guild_scheduled_event_id": "11", "user_id": "99", "response": 1},
            {"guild_scheduled_event_id": "12", "user_id": "99", "response": 0},
        ]);
        let listing = json!([
            {"id": "11", "guild_id": "1", "name": "One", "scheduled_start_time": "2026-12-31T19:00:00Z", "status": 1, "entity_type": 2, "channel_id": "20"},
            {"id": "12", "guild_id": "1", "name": "Two", "scheduled_start_time": "2027-01-01T19:00:00Z", "status": 2, "entity_type": 3, "entity_metadata": {"location": "Park"}},
        ]);
        let events = list(&listing, &subscriptions);
        assert_eq!(events.len(), 2);
        assert!(events[0].interested && !events[1].interested);
        assert_eq!(
            (events[0].kind, events[0].channel.as_deref()),
            (Kind::Voice, Some("20"))
        );
        assert_eq!(
            (
                events[1].kind,
                events[1].location.as_deref(),
                events[1].active
            ),
            (Kind::External, Some("Park"), true)
        );
        assert!(list(&json!([]), &subscriptions).is_empty());
    }

    #[test]
    fn interest_reads_from_the_accounts_subscriptions() {
        let subscriptions = json!([
            {"guild_scheduled_event_id": "11", "user_id": "99", "response": 1},
            {"guild_scheduled_event_id": "12", "user_id": "99", "response": 0},
            // Interested in one occurrence of a recurring event only.
            {"guild_scheduled_event_id": "14", "guild_scheduled_event_exception_id": "15",
             "user_id": "99", "response": 1},
        ]);
        assert!(interested_in(&subscriptions, "11"));
        assert!(!interested_in(&subscriptions, "12"));
        assert!(!interested_in(&subscriptions, "14"));
        assert!(!interested_in(&subscriptions, "13"));
        assert!(!interested_in(&json!([]), "11"));
    }

    fn draft(kind: Kind) -> Draft {
        Draft {
            name: "Movie night".into(),
            description: Some("Bring popcorn".into()),
            kind,
            channel: match kind {
                Kind::Voice | Kind::Stage => Some("123".into()),
                Kind::External => None,
            },
            location: (kind == Kind::External).then(|| "The park".into()),
            starts_at: "2026-12-31T19:00:00Z".into(),
            ends_at: Some("2026-12-31T21:00:00Z".into()),
        }
    }

    #[test]
    fn a_voice_event_is_created_in_its_channel() {
        let body = draft(Kind::Voice).create_body();
        assert_eq!(
            body,
            json!({
                "name": "Movie night",
                "description": "Bring popcorn",
                "privacy_level": 2,
                "scheduled_start_time": "2026-12-31T19:00:00Z",
                "scheduled_end_time": "2026-12-31T21:00:00Z",
                "entity_type": 2,
                "channel_id": "123",
            })
        );
        // Without an end time, a voice event leaves it out.
        let mut open = draft(Kind::Voice);
        open.ends_at = None;
        open.description = None;
        assert!(open.create_body().get("scheduled_end_time").is_none());
        assert!(open.create_body().get("description").is_none());
        assert_eq!(draft(Kind::Stage).create_body()["entity_type"], json!(1));
    }

    #[test]
    fn an_external_event_is_created_with_its_place_and_end() {
        let body = draft(Kind::External).create_body();
        assert_eq!(
            body,
            json!({
                "name": "Movie night",
                "description": "Bring popcorn",
                "privacy_level": 2,
                "scheduled_start_time": "2026-12-31T19:00:00Z",
                "scheduled_end_time": "2026-12-31T21:00:00Z",
                "entity_type": 3,
                "entity_metadata": {"location": "The park"},
            })
        );
        assert!(body.get("channel_id").is_none());
    }

    #[test]
    fn changing_an_event_clears_what_its_old_kind_had() {
        // A voice event made somewhere else: no channel, a place, an end.
        let mut event = draft(Kind::Voice);
        event.kind = Kind::External;
        event.channel = None;
        event.location = Some("The park".into());
        event.description = None;
        let body = event.edit_body();
        assert_eq!(
            body,
            json!({
                "name": "Movie night",
                "description": null,
                "privacy_level": 2,
                "scheduled_start_time": "2026-12-31T19:00:00Z",
                "scheduled_end_time": "2026-12-31T21:00:00Z",
                "entity_type": 3,
                "channel_id": null,
                "entity_metadata": {"location": "The park"},
            })
        );
        // And back into a voice channel: no place, its channel, no end.
        let mut voice = draft(Kind::External);
        voice.kind = Kind::Voice;
        voice.channel = Some("123".into());
        voice.location = None;
        voice.ends_at = None;
        let body = voice.edit_body();
        assert_eq!(body["entity_type"], json!(2));
        assert_eq!(body["channel_id"], json!("123"));
        assert_eq!(body["entity_metadata"], Value::Null);
        assert_eq!(body["scheduled_end_time"], Value::Null);
        assert_eq!(status_body(true), json!({"status": 2}));
        assert_eq!(status_body(false), json!({"status": 3}));
    }
}
