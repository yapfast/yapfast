//! The inbox's Unreads tab: each listed room's unread messages, asked for
//! as the tab shows the room, without opening it or marking it read.

use super::*;

impl Application {
    /// Asks for the unread messages of those of `rooms` not asked for
    /// already. Only a Discord room, or one of the preview's, has any to
    /// show, and not a forum, whose messages are its posts'. Nothing here
    /// opens a room or marks it read.
    pub(super) fn load_unreads(&mut self, rooms: Vec<String>) -> Vec<Effect> {
        let mut effects = Vec::new();
        for room in rooms {
            if self.state.unreads.contains_key(&room) {
                continue;
            }
            let Some(listed) = self.state.rooms.iter().find(|listed| listed.id == room) else {
                continue;
            };
            if listed.forum {
                continue;
            }
            let after = listed.last_read.clone();
            let unread = listed.unread.max(listed.mentions) as usize;
            if self.state.preview {
                let page = self
                    .samples
                    .get(&room)
                    .map(|samples| preview_page(samples, after.as_deref(), unread))
                    .unwrap_or_default();
                self.state.unreads.insert(room, Some(Ok(page)));
                continue;
            }
            if discord::parse_room(&room).is_none() {
                continue;
            }
            self.state.unreads.insert(room.clone(), None);
            effects.push(Effect::Backend(Command::Discord(DiscordCommand::Unreads {
                room,
                after,
            })));
        }
        effects
    }

    /// Makes a Discord room marked read from the inbox unread again after
    /// `last_read`, as it was. A room it wasn't read in stays as it is.
    pub(super) fn undo_mark_read(
        &self,
        room: String,
        last_read: &str,
        mentions: crate::mention::MentionKinds,
    ) -> Vec<Effect> {
        let Some(last) = discord::item_order(last_read) else {
            return vec![];
        };
        if discord::parse_room(&room).is_none() || self.state.preview {
            return vec![];
        }
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::MarkUnread {
                room,
                last,
                mentions,
                sync: self.state.sync_discord_reads,
            },
        ))]
    }

    /// A room's unread messages came; those of a tab that closed
    /// meanwhile, or of a room marked read since, go.
    pub(super) fn unreads_came(&mut self, room: String, result: Result<chat::UnreadPage, String>) {
        if let Some(waiting) = self.state.unreads.get_mut(&room) {
            *waiting = Some(result);
        }
    }
}

/// The preview's unread messages of a room: those after its last read
/// item, or its newest `unread` without one, the oldest
/// [`chat::INBOX_UNREADS`] of them.
fn preview_page(
    samples: &[Arc<ChatMessage>],
    after: Option<&str>,
    unread: usize,
) -> chat::UnreadPage {
    let read = after.and_then(|after| samples.iter().position(|message| message.item == after));
    let from = match read {
        Some(at) => at + 1,
        None => samples.len().saturating_sub(unread),
    };
    let waiting = &samples[from.min(samples.len())..];
    chat::UnreadPage {
        messages: waiting
            .iter()
            .take(chat::INBOX_UNREADS)
            .map(|message| (**message).clone())
            .collect(),
        more: waiting.len() > chat::INBOX_UNREADS,
    }
}
