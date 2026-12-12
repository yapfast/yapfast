//! A message, its attachments and its reactions.

use serde::{Deserialize, Serialize};

use super::{Id, User};

/// A message, as the instance sends it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Message {
    /// The message.
    pub id: Id,
    /// The channel it is in.
    pub channel_id: Id,
    /// Who wrote it.
    pub author: User,
    /// What it says, which an attachment-only message leaves empty.
    #[serde(default)]
    pub content: String,
    /// When it was sent, as a timestamp in milliseconds.
    #[serde(default)]
    pub timestamp: Option<String>,
    /// When it was last edited, if it was.
    #[serde(default)]
    pub edited_timestamp: Option<String>,
    /// The message this one answers, if it answers one.
    #[serde(default)]
    pub referenced_message: Option<Box<Message>>,
    /// What it carries besides its text.
    #[serde(default)]
    pub attachments: Vec<Attachment>,
    /// What people reacted with.
    #[serde(default)]
    pub reactions: Vec<Reaction>,
    /// The message that started a thread here, if one did.
    #[serde(default)]
    pub thread: Option<Id>,
    /// Whether it is a poll.
    #[serde(default)]
    pub poll: Option<Poll>,
}

impl Message {
    /// Whether the author changed the text since sending it.
    #[must_use]
    pub fn is_edited(&self) -> bool {
        self.edited_timestamp.is_some()
    }

    /// Whether the message carries nothing but its attachments.
    #[must_use]
    pub fn is_attachment_only(&self) -> bool {
        self.content.trim().is_empty() && !self.attachments.is_empty()
    }
}

/// A file a message carries.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Attachment {
    /// The attachment.
    pub id: Id,
    /// Its name, as the person gave it.
    pub filename: String,
    /// Its size in bytes.
    #[serde(default)]
    pub size: u64,
    /// What it is, as the sender said.
    #[serde(default)]
    pub content_type: Option<String>,
    /// Its width, for a picture.
    #[serde(default)]
    pub width: Option<u32>,
    /// Its height, for a picture.
    #[serde(default)]
    pub height: Option<u32>,
    /// A description written for people who cannot see it.
    #[serde(default)]
    pub description: Option<String>,
}

/// A reaction to a message.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Reaction {
    /// What was reacted with: a unicode emoji, or an emoji's id.
    pub emoji: EmojiRef,
    /// How many reacted.
    #[serde(default)]
    pub count: u32,
    /// Whether this account is one of them.
    #[serde(default)]
    pub me: bool,
}

/// Which emoji a reaction used.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct EmojiRef {
    /// The emoji's id, for one the instance stores.
    #[serde(default)]
    pub id: Option<Id>,
    /// The emoji itself, for a unicode one.
    #[serde(default)]
    pub name: Option<String>,
}

impl EmojiRef {
    /// What to show, and what to send back to react.
    #[must_use]
    pub fn text(&self) -> &str {
        self.name.as_deref().unwrap_or_default()
    }

    /// What names it in a reaction's route: `name:id` for one the instance
    /// stores, the emoji itself otherwise.
    #[must_use]
    pub fn key(&self) -> String {
        match &self.id {
            Some(id) => format!("{}:{}", self.text(), id.as_str()),
            None => self.text().to_owned(),
        }
    }

    /// Whether this is one the instance stores rather than a unicode emoji.
    #[must_use]
    pub const fn is_custom(&self) -> bool {
        self.id.is_some()
    }
}

/// A poll attached to a message.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Poll {
    /// The answers.
    #[serde(default)]
    pub answers: Vec<PollAnswer>,
    /// When it closes, as a timestamp in milliseconds.
    #[serde(default)]
    pub expiry: Option<String>,
    /// Whether people may choose more than one answer.
    #[serde(default)]
    pub multiple: bool,
}

/// One answer of a poll.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct PollAnswer {
    /// The answer.
    pub answer_id: u32,
    /// The answer's text.
    #[serde(default)]
    pub text: String,
    /// How many chose it.
    #[serde(default)]
    pub count: u32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn message() -> serde_json::Value {
        json!({
            "id": "100",
            "channel_id": "200",
            "author": {"id": "10", "username": "ann"},
            "content": "hi",
            "timestamp": "1700000000000",
        })
    }

    #[test]
    fn a_message_reads_with_only_its_required_fields() {
        let message: Message = serde_json::from_value(message()).unwrap();
        assert_eq!(message.content, "hi");
        assert!(!message.is_edited());
        assert!(!message.is_attachment_only());
        assert!(message.attachments.is_empty());
        assert!(message.reactions.is_empty());
        assert!(serde_json::from_value::<Message>(json!({"id": "1"})).is_err());
    }

    #[test]
    fn an_edit_and_a_reply_are_kept() {
        let mut payload = message();
        payload["edited_timestamp"] = json!("1700000001000");
        payload["referenced_message"] = message();
        let edited: Message = serde_json::from_value(payload).unwrap();
        assert!(edited.is_edited());
        let reply = edited.referenced_message.expect("a reply");
        assert_eq!(reply.id, Id::new("100"));
    }

    #[test]
    fn an_attachment_only_message_says_so() {
        let mut payload = message();
        payload["content"] = json!("   ");
        payload["attachments"] = json!([{
            "id": "1",
            "filename": "a.png",
            "size": 12,
            "content_type": "image/png",
            "width": 4,
            "height": 3,
        }]);
        let only: Message = serde_json::from_value(payload).unwrap();
        assert!(only.is_attachment_only());
        assert_eq!(only.attachments[0].width, Some(4));
        assert_eq!(only.attachments[0].description, None);

        // A message with neither text nor a file is not attachment-only: it is
        // empty, which the window shows rather than hides.
        let empty: Message = serde_json::from_value(
            json!({"id": "1", "channel_id": "2", "author": {"id": "3", "username": "a"}}),
        )
        .unwrap();
        assert!(!empty.is_attachment_only());
    }

    #[test]
    fn a_reaction_names_a_unicode_or_a_stored_emoji() {
        let unicode: EmojiRef = serde_json::from_value(json!({"name": "👍"})).unwrap();
        assert_eq!(unicode.text(), "👍");
        assert!(!unicode.is_custom());
        let stored: EmojiRef = serde_json::from_value(json!({"id": "9", "name": "wave"})).unwrap();
        assert!(stored.is_custom());
        assert_eq!(stored.text(), "wave");
        let nameless: EmojiRef = serde_json::from_value(json!({"id": "9"})).unwrap();
        assert_eq!(nameless.text(), "");
        assert_eq!(
            serde_json::from_value::<EmojiRef>(json!({})).unwrap(),
            EmojiRef {
                id: None,
                name: None
            }
        );
    }

    #[test]
    fn a_poll_keeps_its_answers_and_whether_more_than_one_may_be_chosen() {
        let poll: Poll = serde_json::from_value(json!({
            "answers": [{"answer_id": 1, "text": "yes", "count": 2}],
            "multiple": true,
        }))
        .unwrap();
        assert_eq!(poll.answers[0].text, "yes");
        assert!(poll.multiple);
        assert_eq!(poll.expiry, None);
        let empty: Poll = serde_json::from_value(json!({})).unwrap();
        assert!(empty.answers.is_empty());
    }
}
