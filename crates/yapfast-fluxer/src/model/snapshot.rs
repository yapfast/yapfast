//! What one account knows: its guilds, their channels and members, and the
//! messages of the rooms it has open, bounded so a long-lived session does not
//! grow without one.

use std::collections::HashMap;
use std::collections::VecDeque;

use super::{Channel, Guild, Id, Member, Message, UserPresence};

/// One account's state, as the tracker has applied it.
///
/// Only what is being looked at is kept whole: a guild's channels and roles,
/// the members of the guilds that are open, and the messages of the rooms that
/// are open. Everything else is a name and an id, which is what a guild list
/// needs.
#[derive(Debug, Default)]
pub struct Snapshot {
    /// This account's own user.
    pub me: Option<super::User>,
    guilds: HashMap<Id, Guild>,
    /// The order the guild list shows them in.
    order: Vec<Id>,
    channels: HashMap<Id, Channel>,
    members: HashMap<Id, HashMap<Id, Member>>,
    messages: HashMap<Id, VecDeque<Message>>,
    presences: HashMap<Id, UserPresence>,
    /// The rooms whose messages are kept.
    open: VecDeque<Id>,
    /// The guilds whose members are kept.
    active: VecDeque<Id>,
    /// How many messages one room keeps.
    max_messages: usize,
    /// How many rooms may be open at once.
    max_open_rooms: usize,
    /// How many guilds may be active at once.
    max_active_guilds: usize,
}

impl Snapshot {
    /// A snapshot bounded to what the given limits allow.
    #[must_use]
    pub fn new(max_messages: usize, max_open_rooms: usize, max_active_guilds: usize) -> Self {
        Self {
            max_messages,
            max_open_rooms: max_open_rooms.max(1),
            max_active_guilds: max_active_guilds.max(1),
            ..Self::default()
        }
    }

    /// The guilds, in the order the window lists them.
    #[must_use]
    pub fn guilds(&self) -> Vec<&Guild> {
        self.order
            .iter()
            .filter_map(|id| self.guilds.get(id))
            .collect()
    }

    /// One guild.
    #[must_use]
    pub fn guild(&self, id: &Id) -> Option<&Guild> {
        self.guilds.get(id)
    }

    /// One channel.
    #[must_use]
    pub fn channel(&self, id: &Id) -> Option<&Channel> {
        self.channels.get(id)
    }

    /// The channels of a guild, in the order they sit in.
    #[must_use]
    pub fn channels_of(&self, guild: &Id) -> Vec<&Channel> {
        let mut channels: Vec<&Channel> = self
            .channels
            .values()
            .filter(|channel| channel.guild_id.as_ref() == Some(guild))
            .collect();
        channels.sort_by_key(|channel| (channel.position, channel.id.clone()));
        channels
    }

    /// Adds or replaces a guild, keeping where it sat in the list.
    pub fn put_guild(&mut self, guild: Guild) {
        for channel in &guild.channels {
            self.channels.insert(channel.id.clone(), channel.clone());
        }
        if !self.order.contains(&guild.id) {
            self.order.push(guild.id.clone());
        }
        self.guilds.insert(guild.id.clone(), guild);
    }

    /// Removes a guild, its channels and its members.
    pub fn remove_guild(&mut self, id: &Id) {
        self.guilds.remove(id);
        self.order.retain(|kept| kept != id);
        self.channels
            .retain(|_, channel| channel.guild_id.as_ref() != Some(id));
        self.members.remove(id);
        self.active.retain(|kept| kept != id);
    }

    /// Adds or replaces a channel.
    pub fn put_channel(&mut self, channel: Channel) {
        self.channels.insert(channel.id.clone(), channel);
    }

    /// Removes a channel.
    pub fn remove_channel(&mut self, id: &Id) {
        self.channels.remove(id);
        self.messages.remove(id);
        self.open.retain(|kept| kept != id);
    }

    /// Adds or replaces a member, keeping their presence as it was.
    pub fn put_member(&mut self, guild: &Id, member: Member) {
        // The guild moves to the newest end once, however many of its
        // members arrive, so only the guilds least recently touched are let go.
        if self.active.back() != Some(guild) {
            self.active.retain(|kept| kept != guild);
            self.active.push_back(guild.clone());
        }
        while self.active.len() > self.max_active_guilds {
            if let Some(forgotten) = self.active.pop_front() {
                self.members.remove(&forgotten);
            }
        }
        self.members
            .entry(guild.clone())
            .or_default()
            .insert(member.user.id.clone(), member);
    }

    /// Removes a member who left a guild.
    pub fn remove_member(&mut self, guild: &Id, user: &Id) {
        if let Some(members) = self.members.get_mut(guild) {
            members.remove(user);
        }
    }

    /// One member of a guild.
    #[must_use]
    pub fn member(&self, guild: &Id, user: &Id) -> Option<&Member> {
        self.members
            .get(guild)
            .and_then(|members| members.get(user))
    }

    /// How many members of a guild are known.
    #[must_use]
    pub fn member_count(&self, guild: &Id) -> usize {
        self.members.get(guild).map_or(0, HashMap::len)
    }

    /// Records what a person is doing.
    pub fn put_presence(&mut self, user: Id, presence: UserPresence) {
        self.presences.insert(user, presence);
    }

    /// What a person is doing, if the instance said.
    #[must_use]
    pub fn presence(&self, user: &Id) -> Option<&UserPresence> {
        self.presences.get(user)
    }

    /// Opens a room, which starts keeping its messages and bounds how many
    /// rooms are kept.
    pub fn open_room(&mut self, room: Id) {
        self.open.retain(|kept| kept != &room);
        self.open.push_back(room.clone());
        self.messages.entry(room).or_default();
        while self.open.len() > self.max_open_rooms {
            if let Some(closed) = self.open.pop_front() {
                self.messages.remove(&closed);
            }
        }
    }

    /// The rooms whose messages are being kept, in the order they were opened.
    #[must_use]
    pub fn open_rooms(&self) -> Vec<&Id> {
        self.open.iter().collect()
    }

    /// Whether a room's messages are being kept.
    #[must_use]
    pub fn is_open(&self, room: &Id) -> bool {
        self.open.contains(room)
    }

    /// Closes a room, forgetting its messages.
    pub fn close_room(&mut self, room: &Id) {
        self.open.retain(|kept| kept != room);
        self.messages.remove(room);
    }

    /// Keeps a message, in id order, dropping the oldest past the bound.
    ///
    /// A message already kept is replaced rather than added twice, which is
    /// what makes an edit and a replay of the same dispatch harmless.
    pub fn put_message(&mut self, message: Message) {
        let room = message.channel_id.clone();
        if !self.is_open(&room) {
            return;
        }
        let kept = self.messages.entry(room).or_default();
        if let Some(existing) = kept.iter_mut().find(|kept| kept.id == message.id) {
            *existing = message;
            return;
        }
        let position = kept
            .iter()
            .position(|kept| kept.id > message.id)
            .unwrap_or(kept.len());
        kept.insert(position, message);
        while kept.len() > self.max_messages {
            kept.pop_front();
        }
    }

    /// The messages of a room, oldest first.
    #[must_use]
    pub fn messages(&self, room: &Id) -> Vec<&Message> {
        self.messages
            .get(room)
            .map(|kept| kept.iter().collect())
            .unwrap_or_default()
    }

    /// Removes a message, as a deletion does.
    pub fn remove_message(&mut self, room: &Id, message: &Id) {
        if let Some(kept) = self.messages.get_mut(room) {
            kept.retain(|kept| &kept.id != message);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn guild(id: &str) -> Guild {
        serde_json::from_value(json!({"id": id, "name": format!("server {id}")})).unwrap()
    }

    fn channel(id: &str, guild_id: &str) -> Channel {
        serde_json::from_value(json!({"id": id, "type": 0, "guild_id": guild_id, "position": 1}))
            .unwrap()
    }

    fn message(id: &str, channel_id: &str) -> Message {
        serde_json::from_value(json!({
            "id": id,
            "channel_id": channel_id,
            "author": {"id": "10", "username": "ann"},
            "content": format!("message {id}"),
        }))
        .unwrap()
    }

    fn member(id: &str) -> Member {
        serde_json::from_value(json!({"user": {"id": id, "username": format!("user {id}")}}))
            .unwrap()
    }

    #[test]
    fn guilds_keep_the_order_they_arrived_in() {
        let mut snapshot = Snapshot::new(10, 2, 2);
        snapshot.put_guild(guild("2"));
        snapshot.put_guild(guild("1"));
        let ids: Vec<&str> = snapshot
            .guilds()
            .iter()
            .map(|guild| guild.id.as_str())
            .collect();
        assert_eq!(ids, vec!["2", "1"]);
        // A guild sent again keeps its place.
        snapshot.put_guild(guild("2"));
        let ids: Vec<&str> = snapshot
            .guilds()
            .iter()
            .map(|guild| guild.id.as_str())
            .collect();
        assert_eq!(ids, vec!["2", "1"]);
        assert_eq!(snapshot.guilds().len(), 2);
    }

    #[test]
    fn a_guilds_channels_come_and_go_with_it() {
        let mut snapshot = Snapshot::new(10, 2, 2);
        snapshot.put_guild(guild("1"));
        snapshot.put_channel(channel("2", "1"));
        snapshot.put_channel(channel("3", "1"));
        assert_eq!(snapshot.channels_of(&Id::new("1")).len(), 2);
        // Sorted by position, then id, so the list does not jump about.
        snapshot.channel(&Id::new("3")).unwrap();
        snapshot.remove_guild(&Id::new("1"));
        assert!(snapshot.guild(&Id::new("1")).is_none());
        assert!(snapshot.channel(&Id::new("2")).is_none());
        assert!(snapshot.channels_of(&Id::new("1")).is_empty());
    }

    #[test]
    fn only_the_active_guilds_keep_their_members() {
        let mut snapshot = Snapshot::new(10, 2, 1);
        snapshot.put_member(&Id::new("1"), member("10"));
        assert_eq!(snapshot.member_count(&Id::new("1")), 1);
        // Opening a second guild forgets the first one's members.
        snapshot.put_member(&Id::new("2"), member("11"));
        assert_eq!(snapshot.member_count(&Id::new("1")), 0);
        assert_eq!(snapshot.member_count(&Id::new("2")), 1);
        assert!(snapshot.member(&Id::new("2"), &Id::new("11")).is_some());
    }

    #[test]
    fn a_room_keeps_its_messages_in_order_and_replaces_edits() {
        let mut snapshot = Snapshot::new(3, 1, 1);
        snapshot.open_room(Id::new("2"));
        snapshot.put_message(message("30", "2"));
        snapshot.put_message(message("10", "2"));
        snapshot.put_message(message("20", "2"));
        let ids: Vec<&str> = snapshot
            .messages(&Id::new("2"))
            .iter()
            .map(|m| m.id.as_str())
            .collect();
        assert_eq!(ids, vec!["10", "20", "30"]);

        // The same id again replaces rather than duplicates.
        let edited = message("20", "2");
        snapshot.put_message(edited);
        assert_eq!(snapshot.messages(&Id::new("2")).len(), 3);

        // Past the bound the oldest goes.
        snapshot.put_message(message("40", "2"));
        let ids: Vec<&str> = snapshot
            .messages(&Id::new("2"))
            .iter()
            .map(|m| m.id.as_str())
            .collect();
        assert_eq!(ids, vec!["20", "30", "40"]);
    }

    #[test]
    fn a_closed_room_keeps_nothing_and_an_unopened_one_is_ignored() {
        let mut snapshot = Snapshot::new(3, 1, 1);
        snapshot.open_room(Id::new("2"));
        snapshot.put_message(message("10", "2"));
        snapshot.remove_message(&Id::new("2"), &Id::new("10"));
        assert!(snapshot.messages(&Id::new("2")).is_empty());

        snapshot.put_message(message("20", "2"));
        snapshot.close_room(&Id::new("2"));
        assert!(!snapshot.is_open(&Id::new("2")));
        assert!(snapshot.messages(&Id::new("2")).is_empty());

        // A message for a room that is not open costs nothing and is not kept.
        snapshot.put_message(message("30", "3"));
        assert!(snapshot.messages(&Id::new("3")).is_empty());
        assert!(!snapshot.is_open(&Id::new("3")));
    }

    #[test]
    fn opening_another_room_forgets_the_one_that_was_open() {
        let mut snapshot = Snapshot::new(3, 1, 1);
        snapshot.open_room(Id::new("2"));
        snapshot.put_message(message("10", "2"));
        snapshot.open_room(Id::new("3"));
        assert!(!snapshot.is_open(&Id::new("2")));
        assert!(snapshot.messages(&Id::new("2")).is_empty());
        assert!(snapshot.is_open(&Id::new("3")));
    }

    #[test]
    fn a_presence_is_kept_by_user() {
        let mut snapshot = Snapshot::new(3, 1, 1);
        let presence: UserPresence = serde_json::from_value(json!({"status": "idle"})).unwrap();
        snapshot.put_presence(Id::new("10"), presence);
        assert_eq!(
            snapshot.presence(&Id::new("10")).unwrap().status.as_deref(),
            Some("idle")
        );
        assert!(snapshot.presence(&Id::new("11")).is_none());
    }
}
