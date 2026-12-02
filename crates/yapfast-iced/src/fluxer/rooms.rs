//! The rooms Fluxer's accounts know, and the timeline each one's messages make.
//!
//! A room is kept while it is open and only then: the same bound the core's
//! tracker keeps, so a window that shows one room costs one room's messages.
//! Rows are built from the model the core already parsed, so nothing here
//! re-reads a payload.

use std::collections::HashMap;

use yapfast_fluxer::model::Message;

/// How many messages one room keeps in the window.
pub const KEPT: usize = 200;

/// One room, as the window shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Room {
    /// Its name: a channel's, or its people's for a direct message.
    pub name: String,
    /// The account it belongs to, by Yapfast's own id.
    pub account: String,
    /// Its messages, oldest first.
    pub timeline: Timeline,
}

/// A room's messages, in the order they were sent.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Timeline {
    messages: Vec<Row>,
}

/// One message row: who, what, when and what it carries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// The message's id, which is what a reply or a deletion names.
    pub id: String,
    /// Who wrote it, as the window shows the name.
    pub author: String,
    /// What it says, already the text the core parsed.
    pub body: String,
    /// When it was sent, as a timestamp in milliseconds.
    pub at: Option<String>,
    /// Whether the author changed it.
    pub edited: bool,
    /// What it carries besides its text.
    pub attachments: usize,
    /// How many reacted, when anyone did.
    pub reactions: Vec<(String, u32)>,
}

impl Row {
    /// A row from the model the core parsed.
    #[must_use]
    pub fn of(message: &Message) -> Self {
        Self {
            id: message.id.as_str().to_owned(),
            author: message.author.display_name().to_owned(),
            body: message.content.clone(),
            at: message.timestamp.clone(),
            edited: message.is_edited(),
            attachments: message.attachments.len(),
            reactions: message
                .reactions
                .iter()
                .map(|reaction| (reaction.emoji.text().to_owned(), reaction.count))
                .collect(),
        }
    }
}

impl Timeline {
    /// The rows, oldest first.
    #[must_use]
    pub fn rows(&self) -> &[Row] {
        &self.messages
    }

    /// Whether the timeline is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.messages.is_empty()
    }

    /// Adds a message, keeping the order by id and replacing an edit.
    ///
    /// A message already here is replaced rather than added twice, which is
    /// what makes a replay after a resume, and an edit, both harmless.
    pub fn put(&mut self, row: Row) {
        if let Some(existing) = self.messages.iter_mut().find(|kept| kept.id == row.id) {
            *existing = row;
            return;
        }
        let at = self
            .messages
            .iter()
            .position(|kept| kept.id > row.id)
            .unwrap_or(self.messages.len());
        self.messages.insert(at, row);
        while self.messages.len() > KEPT {
            self.messages.remove(0);
        }
    }

    /// Removes a message, as a deletion does.
    pub fn remove(&mut self, id: &str) {
        self.messages.retain(|kept| kept.id != id);
    }

    /// Replaces the whole timeline, as a room's history does.
    pub fn fill(&mut self, rows: impl IntoIterator<Item = Row>) {
        self.messages.clear();
        for row in rows {
            self.put(row);
        }
    }
}

/// Every room known, and which one is open.
#[derive(Debug, Default)]
pub struct Rooms {
    rooms: HashMap<String, Room>,
    /// The rooms, in the order an account listed them.
    order: Vec<String>,
    /// The open room's key, if one is.
    open: Option<String>,
}

impl Rooms {
    /// Every room, in the order the accounts listed them.
    #[must_use]
    pub fn all(&self) -> Vec<(&String, &Room)> {
        self.order
            .iter()
            .filter_map(|key| self.rooms.get_key_value(key))
            .collect()
    }

    /// Makes a room known, or updates what it is called.
    pub fn put(&mut self, key: String, room: Room) {
        if !self.order.contains(&key) {
            self.order.push(key.clone());
        }
        self.rooms.insert(key, room);
    }

    #[must_use]
    pub fn open(&self) -> Option<&Room> {
        self.open.as_deref().and_then(|key| self.rooms.get(key))
    }

    /// The open room's key.
    #[must_use]
    pub fn open_key(&self) -> Option<&str> {
        self.open.as_deref()
    }

    /// Opens a room, which is what keeps its messages.
    pub fn open_room(&mut self, key: &str) {
        self.open = Some(key.to_owned());
        self.rooms.entry(key.to_owned()).or_default();
        if !self.order.iter().any(|kept| kept == key) {
            self.order.push(key.to_owned());
        }
    }
    /// Closes the open room, forgetting its messages: the bound is one room.
    pub fn close(&mut self) {
        if let Some(key) = self.open.take()
            && let Some(room) = self.rooms.get_mut(&key)
        {
            room.timeline = Timeline::default();
        }
    }

    /// Adds a message to the room it names, if that room is known.
    pub fn message(&mut self, key: &str, row: Row) {
        if let Some(room) = self.rooms.get_mut(key) {
            room.timeline.put(row);
        }
    }

    /// Removes a message from the room it names.
    pub fn deleted(&mut self, key: &str, id: &str) {
        if let Some(room) = self.rooms.get_mut(key) {
            room.timeline.remove(id);
        }
    }

    /// Replaces a room's history.
    pub fn history(&mut self, key: &str, rows: impl IntoIterator<Item = Row>) {
        if let Some(room) = self.rooms.get_mut(key) {
            room.timeline.fill(rows);
        }
    }

    /// An account's guilds, as its instance listed them.
    ///
    /// A guild becomes a room-bearing entry when its channels arrive, so what
    /// this adds is the guild's own name: a channel's room is built from the
    /// guild and channel ids together, which is what keeps two accounts on one
    /// instance apart.
    pub fn guilds(
        &mut self,
        account: yapfast_core::fluxer::AccountId,
        guilds: &yapfast_core::fluxer_chat::GuildRooms,
        direct: &[(String, String)],
    ) {
        for (channel, name) in direct {
            let id = yapfast_core::fluxer::direct_id(account, channel);
            match self.rooms.get_mut(&id) {
                Some(existing) => existing.name.clone_from(name),
                None => self.put(
                    id,
                    Room {
                        name: name.clone(),
                        account: account.to_string(),
                        timeline: Timeline::default(),
                    },
                ),
            }
        }
        for (guild, name, channels) in guilds {
            let key = yapfast_core::fluxer::server_id(account, guild);
            let room = Room {
                name: name.clone(),
                account: account.to_string(),
                timeline: Timeline::default(),
            };
            // A room whose name changed keeps its messages.
            match self.rooms.get_mut(&key) {
                Some(existing) => existing.name = room.name,
                None => self.put(key, room),
            }
            // Its channels are the rooms a person opens, so each is listed by
            // its own id: a guild's row is a heading, a channel's row a room.
            for (channel, channel_name) in channels {
                let id = yapfast_core::fluxer::room_id(account, guild, channel);
                match self.rooms.get_mut(&id) {
                    Some(existing) => existing.name.clone_from(channel_name),
                    None => self.put(
                        id,
                        Room {
                            name: channel_name.clone(),
                            account: account.to_string(),
                            timeline: Timeline::default(),
                        },
                    ),
                }
            }
        }
    }
}

/// The timeline's drawing state, which the view reads once the composer lands:
/// which rows are hovered or picked.
#[expect(
    dead_code,
    reason = "the hover and menu state a timeline reads is the composer's next step"
)]
#[derive(Debug, Default)]
pub struct Lanes {
    /// The row the pointer is on, if any.
    pub pointed: Option<String>,
    /// The row whose menu is open, if any.
    pub picked: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, body: &str) -> Row {
        Row {
            id: id.to_owned(),
            author: "ann".to_owned(),
            body: body.to_owned(),
            at: None,
            edited: false,
            attachments: 0,
            reactions: Vec::new(),
        }
    }

    #[test]
    fn a_timeline_keeps_its_rows_in_order_and_replaces_edits() {
        let mut timeline = Timeline::default();
        timeline.put(row("30", "c"));
        timeline.put(row("10", "a"));
        timeline.put(row("20", "b"));
        let ids: Vec<&str> = timeline.rows().iter().map(|row| row.id.as_str()).collect();
        assert_eq!(ids, vec!["10", "20", "30"]);
        // An edit replaces the row it names rather than adding a second.
        timeline.put(Row {
            edited: true,
            ..row("20", "b, again")
        });
        assert_eq!(timeline.rows().len(), 3);
        assert_eq!(timeline.rows()[1].body, "b, again");
        assert!(timeline.rows()[1].edited);
        timeline.remove("20");
        assert_eq!(timeline.rows().len(), 2);
        timeline.remove("nope");
        assert_eq!(timeline.rows().len(), 2);
    }

    #[test]
    fn a_timeline_is_bounded_at_the_newest() {
        let mut timeline = Timeline::default();
        for index in 0..(KEPT + 5) {
            let id = format!("{index:06}");
            timeline.put(row(&id, "x"));
        }
        assert_eq!(timeline.rows().len(), KEPT);
        assert_eq!(timeline.rows()[0].id, "000005");
        assert_eq!(timeline.rows()[KEPT - 1].id, format!("{:06}", KEPT + 4));
    }

    #[test]
    fn only_the_open_room_keeps_its_messages() {
        let mut rooms = Rooms::default();
        rooms.put("a".to_owned(), Room::default());
        rooms.put("b".to_owned(), Room::default());
        rooms.open_room("a");
        rooms.message("a", row("1", "hi"));
        assert_eq!(rooms.open().unwrap().timeline.rows().len(), 1);
        // Closing forgets the open room's messages, which is the bound: one
        // room's messages at a time. A message for a room nobody opened is
        // still kept, so a dispatch that arrives before the room is shown is
        // not lost.
        rooms.close();
        assert!(rooms.open().is_none());
        assert!(rooms.all()[0].1.timeline.rows().is_empty());

        rooms.open_room("b");
        rooms.message("b", row("2", "there"));
        assert_eq!(rooms.open().unwrap().timeline.rows().len(), 1);
    }

    #[test]
    fn a_message_for_an_unknown_room_is_ignored_rather_than_inventing_one() {
        let mut rooms = Rooms::default();
        rooms.message("nowhere", row("1", "hi"));
        assert!(rooms.open().is_none());
        assert!(rooms.all().is_empty());
    }

    #[test]
    fn history_replaces_what_was_kept() {
        let mut rooms = Rooms::default();
        rooms.put("a".to_owned(), Room::default());
        rooms.open_room("a");
        rooms.message("a", row("1", "old"));
        rooms.history("a", [row("2", "new"), row("3", "newer")]);
        let ids: Vec<&str> = rooms
            .open()
            .unwrap()
            .timeline
            .rows()
            .iter()
            .map(|row| row.id.as_str())
            .collect();
        assert_eq!(ids, vec!["2", "3"]);
    }

    #[test]
    fn a_row_takes_what_the_core_parsed() {
        let message: Message = serde_json::from_value(serde_json::json!({
            "id": "40",
            "channel_id": "2",
            "author": {"id": "10", "username": "ann", "global_name": "Ann"},
            "content": "hi",
            "timestamp": "1700000000000",
            "edited_timestamp": "1700000001000",
            "attachments": [{"id": "1", "filename": "a.png"}],
            "reactions": [{"emoji": {"name": "👍"}, "count": 2, "me": true}],
        }))
        .expect("a message");
        let row = Row::of(&message);
        assert_eq!(row.author, "Ann");
        assert_eq!(row.body, "hi");
        assert!(row.edited);
        assert_eq!(row.attachments, 1);
        assert_eq!(row.reactions, vec![("👍".to_owned(), 2)]);
    }
}
