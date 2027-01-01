//! What a plugin is told about, and the filters that decide what reaches it.
//!
//! Events are shaped by network, with Discord first, so Matrix can follow
//! without a breaking change. The parent serializes one event
//! into an `Arc<[u8]>` and the helper hands the same bytes to each subscriber;
//! events nobody subscribed to are never serialized at all.

use serde::{Deserialize, Serialize};

use crate::limits;

/// Which network an event came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Network {
    Discord,
    Matrix,
}

/// The kinds of event a plugin may subscribe to.
///
/// The first group is sent as it happens. `typing`, `presence`, `speaking`,
/// `member_join`, `member_leave` and `composer_change` are opt-in and coalesced: a burst arrives as one call with several events,
/// at most every 250 ms.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    MessageCreate,
    MessageUpdate,
    MessageDelete,
    ReactionAdd,
    ReactionRemove,
    RoomSelected,
    VoiceState,
    AppFocus,
    AccountReady,
    /// Opt-in and coalesced.
    Typing,
    /// Opt-in and coalesced.
    Presence,
    /// Opt-in and coalesced.
    Speaking,
    /// Someone appeared in the open room's member list: opt-in and coalesced.
    MemberJoin,
    /// Someone left the open room's member list: opt-in and coalesced.
    MemberLeave,
    /// What the linked Spotify plays changed: a song, a pause, a seek.
    SpotifyState,
    /// How long this start of Yapfast took, once a session: `app.timing`.
    StartupTiming,
    /// Someone became a friend: `relationships.read`.
    RelationshipAdd,
    /// A friend, or a request, went: `relationships.read`.
    RelationshipRemove,
    /// A friend request arrived or was sent: `relationships.read`.
    RelationshipRequest,
    /// The account joined a server, or was added to one: `servers.read`.
    ServerJoin,
    /// A server left the account's list: it left, was kicked or banned, or the
    /// server was deleted. Not an outage, which keeps it listed: `servers.read`.
    ServerRemove,
    /// A group DM left the account's list: it left or was removed, or the
    /// group was deleted: `servers.read`.
    GroupDmRemove,
    /// The game Yapfast sees this account playing started: `activity.read`.
    GameStart,
    /// That game stopped: `activity.read`.
    GameStop,
    /// The text in a composer changed: `drafts.read`. Opt-in and coalesced.
    ComposerChange,
    /// A person's profile opened, as a card or full: whose, and in which
    /// server, so a plugin draws its `profile.badges` and `profile.section`
    /// for them: `people.read`.
    ProfileOpen,
    /// The person picked an emoji, a sticker or a GIF in the picker or the
    /// `:` suggestions: what, and where it went. A gesture for the plugins
    /// told: `drafts.read`.
    ExpressionPick,
    /// A message's picture opened in the viewer, or one of its videos, sound
    /// files or voice messages started playing: `media.read`.
    MediaOpen,
    /// The person clicked or double-clicked a message, with the keys they
    /// held: a gesture for the plugins told: `messages.read`.
    MessageClick,
    /// What shows in the panel beside the conversation changed: a room opened
    /// there (a thread, or a room in split view) or it closed: `servers.read`.
    BesideChange,
    /// Someone came into any voice channel or DM call the sidebar shows, not
    /// only the one this account is in: `voice.read`. Opt-in and coalesced.
    VoiceJoin,
    /// Someone left one: `voice.read`. Opt-in and coalesced.
    VoiceLeave,
    /// The rail's server list changed: a server moved, a folder was made,
    /// renamed, recoloured or taken apart, here or on another client:
    /// `servers.read`.
    FoldersChange,
    /// The person started a reply, with Reply or a plugin's
    /// `discord.start_reply`: the room, the message and its author, and the
    /// reply bar's @ as it starts. `messages.read`.
    ReplyStart,
    /// A DM's or group DM's call started ringing this account: the room,
    /// the caller (`caller`, a bare id, and `caller_name`) and whether it is
    /// a group's call (`group`). Told whether or not the person is on Do Not
    /// Disturb or the plugin ignores the room's calls. `voice.read`.
    CallIncoming,
    /// Streamer mode came on or went off, or its level or what it covers
    /// changed: the object `privacy.state` answers. No capability.
    PrivacyChange,
    /// Nobody has used Yapfast for a while, or someone is using it again,
    /// as Discord is told of it: `idle` and `since_ms` (Unix milliseconds
    /// of the last input, `null` when someone is back). Told as the absence
    /// starts and ends, and an absence `presence.idle_options` keeps past the
    /// return ends at `presence.wake`. `presence.write`.
    IdleChange,
    /// A folder of the rail opened or closed: `folder` (its id,
    /// `discord-folder:<n>`), `open`, and `servers` (its servers' bare ids,
    /// in the rail's order). Told for the person's click on the rail, a
    /// plugin's column, or a theme's tree; `servers.folders` also says which
    /// are open. `servers.read`.
    FolderToggle,
    /// A key went down while a Yapfast window had the keyboard, wherever the
    /// focus was in it, as a web page's `keydown` on `document`: `code` (the
    /// physical key, by the web's `KeyboardEvent.code` names), `key` (the
    /// web's `KeyboardEvent.key` for a key that types nothing, such as
    /// `Shift` or `ArrowUp`; never a typed character) and `repeat` (the
    /// key held down repeating). `keys.read`.
    KeyDown,
    /// That key came up again: `code` and `key` as `key_down`'s, and
    /// `repeat` false. `keys.read`.
    KeyUp,
    /// Typing moved into the composer of the room in split view (`beside:
    /// true`) or out of it, with that `room`: `servers.read`. A plugin marks
    /// the split with `ui.mark_beside` while typing is on the other side.
    BesideFocus,
    /// A pane the plugin folds (`ui.fold_panes`) unrolled, folded, was
    /// pinned or unpinned: `pane` (`sidebar` or `members`), `open` and
    /// `pinned`, so the plugin keeps the person's pin across restarts:
    /// `servers.read`.
    PaneFold,
}

impl EventKind {
    /// Every kind a manifest may name after `event:`.
    pub const ALL: [EventKind; 42] = [
        EventKind::MessageCreate,
        EventKind::MessageUpdate,
        EventKind::MessageDelete,
        EventKind::ReactionAdd,
        EventKind::ReactionRemove,
        EventKind::RoomSelected,
        EventKind::VoiceState,
        EventKind::AppFocus,
        EventKind::AccountReady,
        EventKind::Typing,
        EventKind::Presence,
        EventKind::Speaking,
        EventKind::MemberJoin,
        EventKind::MemberLeave,
        EventKind::SpotifyState,
        EventKind::StartupTiming,
        EventKind::RelationshipAdd,
        EventKind::RelationshipRemove,
        EventKind::RelationshipRequest,
        EventKind::ServerJoin,
        EventKind::ServerRemove,
        EventKind::GroupDmRemove,
        EventKind::GameStart,
        EventKind::GameStop,
        EventKind::ComposerChange,
        EventKind::ProfileOpen,
        EventKind::ExpressionPick,
        EventKind::MediaOpen,
        EventKind::MessageClick,
        EventKind::BesideChange,
        EventKind::VoiceJoin,
        EventKind::VoiceLeave,
        EventKind::FoldersChange,
        EventKind::ReplyStart,
        EventKind::CallIncoming,
        EventKind::PrivacyChange,
        EventKind::IdleChange,
        EventKind::FolderToggle,
        EventKind::KeyDown,
        EventKind::KeyUp,
        EventKind::BesideFocus,
        EventKind::PaneFold,
    ];

    /// The name written after `event:` in a manifest.
    pub fn as_str(self) -> &'static str {
        match self {
            EventKind::MessageCreate => "message_create",
            EventKind::MessageUpdate => "message_update",
            EventKind::MessageDelete => "message_delete",
            EventKind::ReactionAdd => "reaction_add",
            EventKind::ReactionRemove => "reaction_remove",
            EventKind::RoomSelected => "room_selected",
            EventKind::VoiceState => "voice_state",
            EventKind::AppFocus => "app_focus",
            EventKind::AccountReady => "account_ready",
            EventKind::Typing => "typing",
            EventKind::Presence => "presence",
            EventKind::Speaking => "speaking",
            EventKind::MemberJoin => "member_join",
            EventKind::MemberLeave => "member_leave",
            EventKind::SpotifyState => "spotify_state",
            EventKind::StartupTiming => "startup_timing",
            EventKind::RelationshipAdd => "relationship_add",
            EventKind::RelationshipRemove => "relationship_remove",
            EventKind::RelationshipRequest => "relationship_request",
            EventKind::ServerJoin => "server_join",
            EventKind::ServerRemove => "server_remove",
            EventKind::GroupDmRemove => "group_dm_remove",
            EventKind::GameStart => "game_start",
            EventKind::GameStop => "game_stop",
            EventKind::ComposerChange => "composer_change",
            EventKind::ProfileOpen => "profile_open",
            EventKind::ExpressionPick => "expression_pick",
            EventKind::MediaOpen => "media_open",
            EventKind::MessageClick => "message_click",
            EventKind::BesideChange => "beside_change",
            EventKind::VoiceJoin => "voice_join",
            EventKind::VoiceLeave => "voice_leave",
            EventKind::FoldersChange => "folders_change",
            EventKind::ReplyStart => "reply_start",
            EventKind::CallIncoming => "call_incoming",
            EventKind::PrivacyChange => "privacy_change",
            EventKind::IdleChange => "idle_change",
            EventKind::FolderToggle => "folder_toggle",
            EventKind::KeyDown => "key_down",
            EventKind::KeyUp => "key_up",
            EventKind::BesideFocus => "beside_focus",
            EventKind::PaneFold => "pane_fold",
        }
    }

    /// Whether a burst of these is batched rather than sent one by one.
    pub fn is_coalesced(self) -> bool {
        matches!(
            self,
            EventKind::Typing
                | EventKind::Presence
                | EventKind::Speaking
                | EventKind::MemberJoin
                | EventKind::MemberLeave
                | EventKind::ComposerChange
                | EventKind::VoiceJoin
                | EventKind::VoiceLeave
        )
    }
}

impl std::fmt::Display for EventKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One event, with everything a filter reads kept at the top.
///
/// `payload` is JSON because the wire format is JSON in v1: the same bytes go
/// to every subscriber, so nothing is decoded or copied per plugin.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventEnvelope {
    pub kind: EventKind,
    pub network: Network,
    /// Milliseconds since the Unix epoch.
    pub at: u64,
    /// The room it happened in, when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room: Option<String>,
    /// The person it is about, when it is about someone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// Whether the account did it itself.
    #[serde(default)]
    pub own: bool,
    pub payload: serde_json::Value,
}

impl EventEnvelope {
    /// The event as one batch entry: its bytes, with the long payload cut to
    /// [`limits::MAX_PAYLOAD_BYTES`] and flagged, so no event is dropped for
    /// being large.
    pub fn truncated(mut self) -> Self {
        cut_payload(&mut self.payload);
        self
    }
}

/// Cuts a payload whose JSON is over [`limits::MAX_PAYLOAD_BYTES`] to that many
/// bytes of its text, flagged with its whole size.
///
/// Measured by counting what the encoder writes, so the payload of every event
/// that fits, which is nearly all of them, is never copied into a string.
fn cut_payload(payload: &mut serde_json::Value) {
    struct Count(usize);
    impl std::io::Write for Count {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0 += bytes.len();
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut count = Count(0);
    if serde_json::to_writer(&mut count, payload).is_err() || count.0 <= limits::MAX_PAYLOAD_BYTES {
        return;
    }
    let text = payload.to_string();
    // On a character boundary: a byte offset that lands inside a multi-byte
    // character would panic, and a message in a script that isn't ASCII is
    // ordinary, not exceptional.
    let mut cut = limits::MAX_PAYLOAD_BYTES;
    while cut > 0 && !text.is_char_boundary(cut) {
        cut -= 1;
    }
    *payload = serde_json::json!({
        "truncated": true,
        "bytes": text.len(),
        "text": &text[..cut],
    });
}

/// One `plugin.publish`, as a plugin that subscribed to its topic receives it.
///
/// A topic event travels in the same `yf_event` batch as events, under
/// `topics`, but it is not one of [`EventKind`]: a plugin subscribes to a
/// topic by name from its own code, so the set of topics is the plugins' own
/// and not the ABI's.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TopicEvent {
    /// The topic the publisher named.
    pub topic: String,
    /// The plugin that published it.
    pub from: crate::ids::PluginId,
    /// Milliseconds since the Unix epoch.
    pub at: u64,
    /// The publisher's own JSON, cut and flagged as an event's payload is.
    pub payload: serde_json::Value,
}

impl TopicEvent {
    /// The topic event with a payload over [`limits::MAX_PAYLOAD_BYTES`] cut and
    /// flagged, so a subscriber still sees that the message was long.
    pub fn truncated(mut self) -> Self {
        cut_payload(&mut self.payload);
        self
    }
}

/// What a subscription lets through, applied in the parent before the helper
/// is woken.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct SubscriptionFilter {
    /// One room only, or every room.
    pub room: Option<String>,
    /// Leave the account's own messages out, as a plugin that only cares about
    /// what other people say does.
    pub exclude_own: bool,
}

impl SubscriptionFilter {
    /// Whether `event` passes this filter.
    pub fn allows(&self, event: &EventEnvelope) -> bool {
        if self.exclude_own && event.own {
            return false;
        }
        match (&self.room, &event.room) {
            (Some(wanted), Some(room)) => wanted == room,
            (Some(_), None) => false,
            (None, _) => true,
        }
    }
}

/// A message as a plugin sees it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageView {
    pub id: String,
    pub room: String,
    pub author: PersonView,
    pub body: String,
    /// The body as Discord holds it: a mention is `<@id>`, `<@&role>` or
    /// `<#channel>` where `body` reads the name the timeline shows. A Matrix
    /// message's is its `body`.
    #[serde(default)]
    pub body_raw: String,
    /// Milliseconds since the Unix epoch.
    pub at: u64,
    #[serde(default)]
    pub edited: bool,
    #[serde(default)]
    pub deleted: bool,
    #[serde(default)]
    pub attachments: Vec<AttachmentView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<String>,
    /// Whether this message mentions the account.
    #[serde(default)]
    pub mentions_me: bool,
    /// Among its conversation's pinned messages.
    #[serde(default)]
    pub pinned: bool,
    /// A Discord webhook sent it: `author` is the name and picture the
    /// webhook gave, not an account's, so `people.get` knows nobody by its id.
    #[serde(default)]
    pub webhook: bool,
    /// The stickers it carries.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stickers: Vec<StickerView>,
    /// Discord's message flags, as Discord writes them: `4` its embeds are
    /// suppressed, `4096` it was sent silently.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub flags: u64,
    /// Its link previews and bots' embeds, as the timeline shows them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub embeds: Vec<EmbedView>,
}

fn is_zero(value: &u64) -> bool {
    *value == 0
}

/// One embed of a message, or one `discord.unfurl` answered: its text and
/// where it leads. `kind` and the pictures come with an unfurl.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmbedView {
    #[serde(default, rename = "type", skip_serializing_if = "String::is_empty")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub url: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub provider: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub author: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub footer: String,
    /// The bar's colour, `0xRRGGBB`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<u32>,
    /// A video's poster leads to it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub video: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumbnail: Option<String>,
}

/// A sticker a message carries: its Discord id, which a sticker read or a
/// menu row names, and its name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StickerView {
    pub id: String,
    pub name: String,
}

impl StickerView {
    /// A sticker's id, read from its picture's address
    /// (`…/stickers/<id>.png`).
    pub fn id_of(url: &str) -> Option<&str> {
        let tail = url.split("/stickers/").nth(1)?;
        let id = tail.split(['.', '?', '/']).next()?;
        (!id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit())).then_some(id)
    }
}

/// A person, as every call and event names them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonView {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    /// Whether this is the account's own.
    #[serde(default)]
    pub own: bool,
    #[serde(default)]
    pub bot: bool,
    /// The address of their avatar, a Discord CDN `https` address an image
    /// cell can show as it is, when Yapfast has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
}

/// A file attached to a message.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentView {
    pub id: String,
    pub name: String,
    pub bytes: u64,
    /// A `discord://` or `matrix://` reference, which `media.get` reads; never
    /// an authenticated URL, since a plugin gets no token.
    pub media: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
}

/// A room a plugin can be shown or told about.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomView {
    pub id: String,
    pub name: String,
    pub network: Network,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    #[serde(default)]
    pub dm: bool,
    /// A DM with several people, a group chat, rather than one other person.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub group: bool,
    /// Age-restricted: Discord's NSFW channel.
    #[serde(default)]
    pub nsfw: bool,
    /// A Discord channel category itself, which `rooms.get` answers by its
    /// id: its `name` is the category's, and nothing is ever said in it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub category: bool,
    /// The Discord category a channel is listed under, by its id (what
    /// `rooms.get` and the `category` menu target name it with) and its name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category_name: Option<String>,
    /// Who is in it now, for a voice channel or a DM's call, as the sidebar
    /// shows them without joining: no one speaks here, since only the call
    /// this account is in says who talks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub voice: Vec<crate::call::VoicePerson>,
    /// Messages here this account hasn't read, as the sidebar counts them
    /// (Discord says whether there are any, not how many, so a Discord room
    /// says 1), and those that mention it, as the badge on its row counts.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub unread: u64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub mentions: u64,
    /// Muted in the account's notification settings.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub muted: bool,
    /// What kind of room it is, as its icon in the sidebar says: `text`,
    /// `voice`, `stage`, `announcement`, `forum`, `media`, `rules`, `thread`
    /// (a thread or a forum post, listed under its `parent`), `dm`, `group`
    /// or `category`. Empty from a build before round 20.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub kind: String,
    /// The channel or forum a thread is listed under, by room id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// The most people a Discord voice channel takes, when it has a limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_limit: Option<u8>,
    /// This account may not read it, or may not join its call, as the lock
    /// on its icon says.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
    /// Age-restricted, which a warning sign on its icon shows.
    /// Readable, but this account may not send here (an announcement
    /// channel it doesn't manage, a message request).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub read_only: bool,
    /// Everyone else in a group DM, by bare id, as Discord lists them:
    /// `people.get` says who they are. Empty for every other room.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub members: Vec<String>,
    /// A category folded shut in the channel list on this device, as the
    /// person left it (the fold is the window's, not Discord's). Only a
    /// category says it; the rooms are published again when a fold changes.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub collapsed: bool,
    /// A channel whose category is folded shut on this device.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub category_collapsed: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(kind: EventKind, room: Option<&str>, own: bool) -> EventEnvelope {
        EventEnvelope {
            kind,
            network: Network::Discord,
            at: 0,
            room: room.map(str::to_owned),
            author: None,
            own,
            payload: serde_json::Value::Null,
        }
    }

    #[test]
    fn a_filter_keeps_only_its_room_and_leaves_own_messages_behind() {
        let filter = SubscriptionFilter {
            room: Some("room-1".into()),
            exclude_own: true,
        };
        assert!(filter.allows(&event(EventKind::MessageCreate, Some("room-1"), false)));
        assert!(!filter.allows(&event(EventKind::MessageCreate, Some("room-1"), true)));
        assert!(!filter.allows(&event(EventKind::MessageCreate, Some("room-2"), false)));
        assert!(!filter.allows(&event(EventKind::MessageCreate, None, false)));
    }

    #[test]
    fn an_empty_filter_lets_everything_through() {
        let filter = SubscriptionFilter::default();
        assert!(filter.allows(&event(EventKind::MessageCreate, None, true)));
        assert!(filter.allows(&event(EventKind::AppFocus, None, false)));
    }

    #[test]
    fn a_large_payload_is_cut_and_flagged_rather_than_dropped() {
        let mut big = event(EventKind::MessageCreate, Some("room-1"), false);
        big.payload = serde_json::json!({ "body": "x".repeat(limits::MAX_PAYLOAD_BYTES * 2) });
        let original = big.payload.to_string();
        let cut = big.truncated();
        assert_eq!(cut.payload["truncated"], true);
        assert_eq!(cut.payload["bytes"], original.len());
        assert_eq!(
            cut.payload["text"].as_str(),
            Some(&original[..limits::MAX_PAYLOAD_BYTES])
        );
        assert_eq!(cut.room.as_deref(), Some("room-1"));
    }

    #[test]
    fn kind_names_are_the_manifest_s_names() {
        for kind in EventKind::ALL {
            let json = serde_json::to_string(&kind).unwrap();
            assert_eq!(json, format!("\"{}\"", kind.as_str()));
        }
        assert_eq!(EventKind::BesideFocus.as_str(), "beside_focus");
        assert_eq!(EventKind::PaneFold.as_str(), "pane_fold");
        assert_eq!(EventKind::FolderToggle.as_str(), "folder_toggle");
    }

    #[test]
    fn keys_are_told_as_they_go_down_and_up_never_batched() {
        // A sound for a key is late if it waits for a batch, as the web's
        // `keydown` and `keyup` are told at once.
        for (kind, name) in [
            (EventKind::KeyDown, "key_down"),
            (EventKind::KeyUp, "key_up"),
        ] {
            assert_eq!(kind.as_str(), name);
            assert!(EventKind::ALL.contains(&kind));
            assert!(!kind.is_coalesced(), "{name}");
            assert_eq!(
                serde_json::from_str::<EventKind>(&format!("\"{name}\"")).unwrap(),
                kind
            );
        }
    }
}

#[cfg(test)]
mod sticker_tests {
    use super::StickerView;

    #[test]
    fn a_stickers_id_is_read_from_its_address() {
        assert_eq!(
            StickerView::id_of("https://media.discordapp.net/stickers/8.gif?size=160"),
            Some("8")
        );
        assert_eq!(
            StickerView::id_of("https://cdn.discordapp.com/stickers/9.json"),
            Some("9")
        );
        assert_eq!(StickerView::id_of("https://example.com/cat.png"), None);
    }
}
