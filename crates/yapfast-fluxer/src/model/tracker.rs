//! Applying what the Gateway dispatches to one account's snapshot.
//!
//! The tracker is where the ordering rules live. An event is applied only when
//! its sequence is the next one, so a replay after a resume and a duplicate at
//! any other time change nothing twice. A guild's whole state replaces what was
//! kept; every other dispatch is a delta to it.

use serde_json::Value;

use super::{Channel, Guild, Id, Member, Snapshot, UserPresence};
use crate::error::Error;
use crate::gateway::{Event, Ready};

/// What applying an event did, which the caller acknowledges to the Gateway.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Applied {
    /// The event was applied.
    Now,
    /// The event was already applied, or is older than what was applied.
    AlreadyApplied,
    /// The event is live-only and changes no state.
    Ignored,
    /// The event could not be applied, with the reason, bounded so a malformed
    /// event does not end a session.
    Failed(String),
}

/// One account's tracker.
#[derive(Debug, Default)]
pub struct Tracker {
    /// Its state.
    pub snapshot: Snapshot,
    applied: Option<u64>,
}

impl Tracker {
    /// A tracker with a snapshot bounded by the given limits.
    #[must_use]
    pub fn new(max_messages: usize, max_open_rooms: usize, max_active_guilds: usize) -> Self {
        Self {
            snapshot: Snapshot::new(max_messages, max_open_rooms, max_active_guilds),
            applied: None,
        }
    }

    /// The sequence last applied.
    #[must_use]
    pub const fn applied_sequence(&self) -> Option<u64> {
        self.applied
    }

    /// Applies a dispatch, then records it as applied.
    ///
    /// A sequence at or behind the last applied one is reported as
    /// [`Applied::AlreadyApplied`] and changes nothing, which is what makes a
    /// resume's replay and a duplicate safe.
    pub fn apply(&mut self, sequence: Option<u64>, event: &Event) -> Applied {
        // READY starts a new session, whose sequence counts from one again.
        if matches!(event, Event::Ready(_)) {
            self.applied = None;
        }
        if let Some(sequence) = sequence
            && self.applied.is_some_and(|applied| sequence <= applied)
        {
            return Applied::AlreadyApplied;
        }
        let applied = self.apply_now(event);
        if matches!(applied, Applied::Now | Applied::Ignored)
            && let Some(sequence) = sequence
        {
            self.applied = Some(sequence);
        }
        applied
    }

    /// Applies an event without looking at a sequence.
    fn apply_now(&mut self, event: &Event) -> Applied {
        match event {
            Event::Ready(ready) => self.ready(ready),
            Event::Resumed(_) => Applied::Now,
            Event::GuildCreate(payload) | Event::GuildSync(payload) => match self.guild(payload) {
                Ok(()) => Applied::Now,
                Err(why) => Applied::Failed(why),
            },
            Event::GuildDelete(payload) => {
                let Some(id) = payload.get("id").and_then(id_of) else {
                    return Applied::Failed("a guild went without an id".to_owned());
                };
                self.snapshot.remove_guild(&id);
                Applied::Now
            }
            Event::ChannelCreate(payload) | Event::ChannelUpdate(payload) => {
                match super::read::<Channel>("channel", payload) {
                    Ok(channel) => {
                        self.snapshot.put_channel(channel);
                        Applied::Now
                    }
                    Err(error) => Applied::Failed(error.to_string()),
                }
            }
            Event::ChannelDelete(payload) => {
                let Some(id) = payload.get("id").and_then(id_of) else {
                    return Applied::Failed("a channel went without an id".to_owned());
                };
                self.snapshot.remove_channel(&id);
                Applied::Now
            }
            Event::MessageCreate(payload) | Event::MessageUpdate(payload) => {
                match super::read::<super::Message>("message", payload) {
                    Ok(message) => {
                        self.snapshot.put_message(message);
                        Applied::Now
                    }
                    // An update may carry only the id and the new text, which
                    // is not the whole message; the room already has it.
                    Err(error) if matches!(event, Event::MessageUpdate(_)) => {
                        Applied::Failed(error.to_string())
                    }
                    Err(error) => Applied::Failed(error.to_string()),
                }
            }
            Event::MessageDelete(payload) => {
                let Some((room, message)) = payload
                    .get("channel_id")
                    .and_then(id_of)
                    .zip(payload.get("id").and_then(id_of))
                else {
                    return Applied::Failed("a deleted message named no room".to_owned());
                };
                self.snapshot.remove_message(&room, &message);
                Applied::Now
            }
            Event::GuildMember(payload) => {
                let Some(guild) = payload.get("guild_id").and_then(id_of) else {
                    return Applied::Failed("a member came without a guild".to_owned());
                };
                match super::read::<Member>("member", payload) {
                    Ok(member) => {
                        self.snapshot.put_member(&guild, member);
                        Applied::Now
                    }
                    Err(error) => Applied::Failed(error.to_string()),
                }
            }
            Event::GuildMemberRemove(payload) => {
                let Some(guild) = payload.get("guild_id").and_then(id_of) else {
                    return Applied::Failed("a removed member named no guild".to_owned());
                };
                let Some(user) = payload
                    .get("user")
                    .and_then(|user| user.get("id"))
                    .and_then(id_of)
                else {
                    return Applied::Failed("a removed member named no user".to_owned());
                };
                self.snapshot.remove_member(&guild, &user);
                Applied::Now
            }
            Event::Call(payload) | Event::VoiceServerUpdate(payload) => {
                // Voice state is the voice layer's, not the snapshot's, but its
                // presences still say who is in a call.
                let _ = payload;
                Applied::Now
            }
            Event::Count(payload) => {
                let _ = payload;
                Applied::Ignored
            }
            Event::Unknown { .. } => Applied::Ignored,
            _ => Applied::Ignored,
        }
    }

    fn ready(&mut self, ready: &Ready) -> Applied {
        if let Some(user) = &ready.user {
            match super::read::<super::User>("user", user) {
                Ok(me) => self.snapshot.me = Some(me),
                Err(error) => return Applied::Failed(error.to_string()),
            }
        }
        for guild in &ready.guilds {
            if let Err(error) = self.guild(guild) {
                return Applied::Failed(error);
            }
        }
        Applied::Now
    }

    fn guild(&mut self, payload: &Value) -> Result<(), String> {
        let guild: Guild = super::read("guild", payload).map_err(|error| error.to_string())?;
        self.snapshot.put_guild(guild);
        if let Some(members) = payload.get("members").and_then(Value::as_array) {
            let id = payload
                .get("id")
                .and_then(id_of)
                .ok_or("a guild with no id")?;
            for member in members {
                if let Ok(member) = super::read::<Member>("member", member) {
                    self.snapshot.put_member(&id, member);
                }
            }
        }
        if let Some(presences) = payload.get("presences").and_then(Value::as_array) {
            for presence in presences {
                if let (Some(id), Ok(presence)) = (
                    presence
                        .get("user")
                        .and_then(|user| user.get("id"))
                        .and_then(id_of),
                    super::read::<UserPresence>("presence", presence),
                ) {
                    self.snapshot.put_presence(id, presence);
                }
            }
        }
        Ok(())
    }
}

/// The id in a JSON value, keeping it the string Fluxer sent.
fn id_of(value: &Value) -> Option<Id> {
    value.as_str().map(Id::new)
}

/// A tracker failure, bounded to what the window may show.
impl From<Error> for Applied {
    fn from(error: Error) -> Self {
        Self::Failed(error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn event(name: &str, payload: Value) -> Event {
        Event::parse(name, payload).expect("an event")
    }

    fn ready() -> Event {
        event(
            "READY",
            json!({
                "session_id": "s",
                "user": {"id": "1", "username": "me"},
                "guilds": [{
                    "id": "2",
                    "name": "a server",
                    "channels": [{"id": "3", "type": 0, "guild_id": "2"}],
                    "members": [{"user": {"id": "10", "username": "ann"}}],
                    "presences": [{"user": {"id": "10"}, "status": "online"}],
                }],
            }),
        )
    }

    #[test]
    fn a_ready_brings_the_account_its_guilds_and_its_people() {
        let mut tracker = Tracker::new(10, 2, 2);
        assert_eq!(tracker.apply(Some(1), &ready()), Applied::Now);
        assert_eq!(tracker.applied_sequence(), Some(1));
        assert_eq!(tracker.snapshot.me.as_ref().unwrap().username, "me");
        assert_eq!(tracker.snapshot.guilds().len(), 1);
        assert_eq!(tracker.snapshot.member_count(&Id::new("2")), 1);
        assert_eq!(
            tracker
                .snapshot
                .presence(&Id::new("10"))
                .unwrap()
                .status
                .as_deref(),
            Some("online")
        );
    }

    #[test]
    fn a_duplicate_or_replayed_dispatch_changes_nothing_twice() {
        let mut tracker = Tracker::new(10, 2, 2);
        tracker.apply(None, &ready());
        let message = event(
            "MESSAGE_CREATE",
            json!({"id": "40", "channel_id": "3", "author": {"id": "10", "username": "ann"}, "content": "hi"}),
        );
        tracker.snapshot.open_room(Id::new("3"));
        assert_eq!(tracker.apply(Some(2), &message), Applied::Now);
        assert_eq!(tracker.apply(Some(2), &message), Applied::AlreadyApplied);
        assert_eq!(tracker.apply(Some(1), &message), Applied::AlreadyApplied);
        assert_eq!(tracker.snapshot.messages(&Id::new("3")).len(), 1);
    }

    #[test]
    fn a_higher_sequence_applies_and_lifts_the_acknowledged_one() {
        let mut tracker = Tracker::new(10, 2, 2);
        tracker.snapshot.open_room(Id::new("3"));
        let first = event(
            "MESSAGE_CREATE",
            json!({"id": "40", "channel_id": "3", "author": {"id": "10", "username": "ann"}, "content": "a"}),
        );
        let second = event(
            "MESSAGE_CREATE",
            json!({"id": "41", "channel_id": "3", "author": {"id": "10", "username": "ann"}, "content": "b"}),
        );
        assert_eq!(tracker.apply(Some(5), &first), Applied::Now);
        assert_eq!(tracker.apply(Some(6), &second), Applied::Now);
        assert_eq!(tracker.applied_sequence(), Some(6));
        assert_eq!(tracker.snapshot.messages(&Id::new("3")).len(), 2);
    }

    #[test]
    fn a_guild_replace_takes_its_channels_with_it() {
        let mut tracker = Tracker::new(10, 2, 2);
        tracker.apply(None, &ready());
        assert!(tracker.snapshot.channel(&Id::new("3")).is_some());
        tracker.apply(
            Some(2),
            &event(
                "GUILD_SYNC",
                json!({"id": "2", "name": "new name", "channels": [{"id": "4", "type": 0, "guild_id": "2"}]}),
            ),
        );
        assert!(tracker.snapshot.channel(&Id::new("4")).is_some());
        assert_eq!(
            tracker.snapshot.guild(&Id::new("2")).unwrap().name,
            "new name"
        );
    }

    #[test]
    fn a_guild_that_goes_takes_its_state_and_a_message_can_be_deleted() {
        let mut tracker = Tracker::new(10, 2, 2);
        tracker.snapshot.open_room(Id::new("3"));
        tracker.apply(
            Some(1),
            &event(
                "MESSAGE_CREATE",
                json!({"id": "40", "channel_id": "3", "author": {"id": "10", "username": "ann"}, "content": "hi"}),
            ),
        );
        tracker.apply(
            Some(2),
            &event("MESSAGE_DELETE", json!({"id": "40", "channel_id": "3"})),
        );
        assert!(tracker.snapshot.messages(&Id::new("3")).is_empty());

        tracker.apply(None, &ready());
        tracker.apply(Some(3), &event("GUILD_DELETE", json!({"id": "2"})));
        assert!(tracker.snapshot.guild(&Id::new("2")).is_none());
        assert!(tracker.snapshot.channel(&Id::new("3")).is_none());
    }

    #[test]
    fn a_malformed_known_event_is_a_bounded_failure_not_a_panic() {
        let mut tracker = Tracker::new(10, 2, 2);
        let applied = tracker.apply(Some(1), &event("MESSAGE_CREATE", json!({"id": "1"})));
        assert!(matches!(applied, Applied::Failed(_)), "{applied:?}");
        // And the sequence is not acknowledged, so a resume would replay it.
        assert_eq!(tracker.applied_sequence(), None);

        let applied = tracker.apply(Some(2), &event("GUILD_CREATE", json!({"name": "no id"})));
        assert!(matches!(applied, Applied::Failed(_)), "{applied:?}");

        let applied = tracker.apply(Some(3), &event("CHANNEL_DELETE", json!({})));
        assert!(matches!(applied, Applied::Failed(_)), "{applied:?}");
    }

    #[test]
    fn an_unknown_event_applies_as_nothing_and_is_still_acknowledged() {
        let mut tracker = Tracker::new(10, 2, 2);
        assert_eq!(
            tracker.apply(Some(1), &event("FUTURE_THING", json!({}))),
            Applied::Ignored
        );
        assert_eq!(tracker.applied_sequence(), Some(1));
    }

    #[test]
    fn a_channel_that_arrives_and_goes() {
        let mut tracker = Tracker::new(10, 2, 2);
        tracker.apply(
            Some(1),
            &event(
                "CHANNEL_CREATE",
                json!({"id": "5", "type": 0, "guild_id": "2"}),
            ),
        );
        assert_eq!(
            tracker.snapshot.channel(&Id::new("5")).unwrap().kind,
            super::super::ChannelKind::Text
        );
        tracker.apply(Some(2), &event("CHANNEL_DELETE", json!({"id": "5"})));
        assert!(tracker.snapshot.channel(&Id::new("5")).is_none());
    }
}
