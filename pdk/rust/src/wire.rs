//! The JSON that crosses the guest boundary, as the shapes it has in api 1.
//!
//! Every type here is a copy of one Yapfast and its plugin helper agree on, so
//! a plugin built against this crate never pulls in Yapfast's own crates: the
//! PDK is published and the app is not. The copies are kept byte-compatible
//! with the app's: the same field names, the same `snake_case` tags, and the
//! same optional fields left out when they are `None`.
//!
//! Reading this module is how to find out what a plugin is handed. Writing to
//! it is not: nothing here is a stabilised API of its own, and a shape that
//! changes in a breaking way changes `api` in the plugin's manifest.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The guest ABI version a plugin is built for, which its manifest repeats.
pub const API_VERSION: u32 = 1;

/// A plugin's identifier: reverse-DNS, lowercase, stable forever.
///
/// The helper validates ids before a plugin runs, so this copy only carries
/// one: it is here because activation is handed its own id.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PluginId(Box<str>);

impl PluginId {
    /// The id as written in a manifest.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for PluginId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Which network an event came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Network {
    Discord,
    Matrix,
}

/// The kinds of event a plugin may be told about.
///
/// A kind this copy doesn't know is kept rather than refused: the wire names
/// kinds as strings, and a plugin built for api 1 should see a new kind as
/// [`EventKind::Other`] instead of trapping because it can't decode its batch.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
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
    /// Opt-in and coalesced: a burst arrives as one call.
    Typing,
    /// Opt-in and coalesced.
    Presence,
    /// Opt-in and coalesced.
    Speaking,
    /// A kind this version of the PDK doesn't know by name.
    Other(String),
}

impl EventKind {
    /// The kinds this copy has a name for, in the manifest's order.
    pub const NAMED: [EventKind; 12] = [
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
    ];

    /// The kind with this wire name, as `Other` when it isn't one we know.
    pub fn from_name(name: &str) -> Self {
        match name {
            "message_create" => EventKind::MessageCreate,
            "message_update" => EventKind::MessageUpdate,
            "message_delete" => EventKind::MessageDelete,
            "reaction_add" => EventKind::ReactionAdd,
            "reaction_remove" => EventKind::ReactionRemove,
            "room_selected" => EventKind::RoomSelected,
            "voice_state" => EventKind::VoiceState,
            "app_focus" => EventKind::AppFocus,
            "account_ready" => EventKind::AccountReady,
            "typing" => EventKind::Typing,
            "presence" => EventKind::Presence,
            "speaking" => EventKind::Speaking,
            other => EventKind::Other(other.to_owned()),
        }
    }

    /// The name this kind has on the wire.
    pub fn as_str(&self) -> &str {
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
            EventKind::Other(name) => name,
        }
    }

    /// Whether a burst of these is batched rather than sent one by one.
    pub fn is_coalesced(&self) -> bool {
        matches!(
            self,
            EventKind::Typing | EventKind::Presence | EventKind::Speaking
        )
    }
}

impl std::fmt::Display for EventKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl Serialize for EventKind {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for EventKind {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(EventKind::from_name(&String::deserialize(deserializer)?))
    }
}

/// One event, with everything a filter reads kept at the top.
///
/// The kind's own fields are in `payload`, as that kind's JSON: the same bytes
/// go to every plugin subscribed, so nothing is reshaped per plugin.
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
    /// The kind's own fields, or `{"truncated": true, ...}` when they were too
    /// large to send whole.
    pub payload: Value,
}

/// What `yf_activate` is given.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivatePayload {
    /// The API version the helper speaks.
    pub api: u32,
    pub plugin: PluginId,
    /// What the last deactivation handed on, if anything.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
}

/// What `yf_deactivate` returns: its hand-off to the next activation.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeactivatePayload {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
}

/// What the person did with something a plugin drew, as `yf_input` is given it.
///
/// The ABI's shape, written again here because this crate stands on its own: its
/// only runtime dependency is Extism's PDK, so a plugin author depends on this
/// crate and nothing of Yapfast's. The names are the interface's own — `slot` is
/// a slot's id, `id` a widget's, `target` what a menu row was clicked on, and
/// `subject` what a widget was drawn on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum InputEvent {
    /// A menu row the plugin added was chosen.
    Menu {
        /// The row's `action`, as the manifest declares it.
        action: String,
        /// What the menu was about: a person's, conversation's or server's id.
        target: String,
    },
    /// A widget the plugin drew was clicked or changed.
    Widget {
        slot: String,
        id: String,
        /// Its value after the change; empty for a button.
        value: String,
        /// What it was drawn on: the message, or the open conversation.
        subject: String,
    },
    /// A notice or toast the plugin drew was closed.
    Dismissed { slot: String },
    /// The person pressed the keys they bound to one of the manifest's
    /// `keybinds`; which keys is never said.
    Keybind { action: String },
    /// The overlay is due its next frame: the time, the pointer over the
    /// window if it is, and the window's size.
    OverlayFrame {
        at_ms: u64,
        #[serde(default)]
        pointer: Option<(i32, i32)>,
        width: u32,
        height: u32,
    },
    /// A clickable sprite of the overlay was clicked.
    OverlayClick { id: String },
    /// The plugin's own toast or notification that named a `room` or an `id`
    /// was clicked: `from` is `toast` or `notification`, `id` the one given
    /// (empty for a room alone). It is the person's gesture.
    Clicked { from: String, id: String },
    /// A channel or DM row of the sidebar was clicked in one of the ways the
    /// manifest's `row_clicks` takes (`ctrl`, `shift`, `alt`, `ctrl+shift`,
    /// `middle`), in place of the room opening. It is the person's gesture.
    RowClick { room: String, click: String },
    /// A channel, thread or DM row of the sidebar was dragged onto a drop
    /// zone the manifest's `row_drags` names (`beside`, the conversation's
    /// right half) and let go there. It is the person's gesture.
    RowDrop { room: String, zone: String },
    /// A tab of this plugin's strip (`ui.set_tabs`) was clicked, or a
    /// bookmark under it when `bookmark` is true. The window opened the
    /// tab's room already unless the strip said `opens_rooms: false`. A
    /// gesture.
    TabSelect {
        id: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        bookmark: bool,
    },
    /// A tab was closed: its X or a middle click. The strip keeps the tab
    /// until the plugin sets the strip again without it. A gesture.
    TabClose { id: String },
    /// A tab was dragged to index `to` among the tabs, before the strip
    /// changes. A gesture.
    TabReorder { id: String, to: usize },
    /// The strip's plus button was clicked. A gesture.
    TabAdd {},
    /// An entry of this plugin's column (`ui.set_column`) was clicked:
    /// `entry` is `server`, `folder` or `item`, `id` the entry's (a server's
    /// bare). A server's click opened it and a folder's toggled it already.
    /// A gesture.
    ColumnClick { entry: String, id: String },
}

/// What `yf_event` is given, in one call.
///
/// Events are batched, so a burst of typing is one call. Answers to host calls
/// that were left pending travel in the same call, keyed by their call id.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct EventBatch {
    #[serde(default)]
    pub events: Vec<EventEnvelope>,
    #[serde(default)]
    pub results: Vec<CallResult>,
    /// What other plugins published to topics this one subscribed to.
    #[serde(default)]
    pub topics: Vec<TopicEvent>,
    /// The timers that fired, by the tag each was set with.
    #[serde(default)]
    pub timers: Vec<String>,
}

/// One `plugin.publish`, as a plugin that subscribed to its topic receives it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TopicEvent {
    pub topic: String,
    pub from: String,
    /// Milliseconds since the Unix epoch.
    pub at: u64,
    #[serde(default)]
    pub payload: Value,
}

/// The answer to one host call that was left pending.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CallResult {
    /// The id the host gave the call when it answered `pending`.
    pub call: u64,
    pub answer: HostReturn,
}

/// One host call: a method name and that method's payload.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HostCall {
    pub method: String,
    #[serde(default)]
    pub payload: Value,
}

/// What a host call is answered with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostReturn {
    /// The method ran; the payload is that method's own answer.
    Ok(Value),
    /// This build doesn't have this method.
    Unsupported,
    /// Yapfast refused it: a missing capability, a host not granted, a cap
    /// reached. `reason` is written for a person to read.
    Denied { reason: String },
    /// The answer is coming in a later call, tagged with this value.
    Pending { tag: String },
    /// The call was understood and failed.
    Error { message: String },
}

/// The method names a plugin may call.
///
/// The first group has a typed wrapper in this crate. The rest are named by the
/// ABI so a plugin can feature-detect them: a build that lacks one answers
/// `unsupported`, which arrives as an error naming the method. Every name
/// Yapfast's own list has is here, so a plugin built against this crate can name
/// anything the app might answer.
pub mod method {
    pub const APP_VERSION: &str = "app.version";
    pub const APP_NOW: &str = "app.now";
    pub const UI_REDECORATE: &str = "ui.redecorate";
    pub const UI_REDECORATE_MEMBERS: &str = "ui.redecorate_members";
    pub const PEOPLE_BADGES: &str = "people.badges";
    pub const OVERLAY_PICTURE: &str = "overlay.picture";
    pub const SERVERS_DETAILS: &str = "servers.details";
    pub const MESSAGES_RETAIN_STYLE: &str = "messages.retain_style";
    pub const SETTINGS_SET: &str = "settings.set";
    pub const SERVERS_LIST: &str = "servers.list";
    pub const PEOPLE_MEMBERS: &str = "people.members";
    pub const PEOPLE_FRIENDS: &str = "people.friends";
    pub const PEOPLE_BLOCKED: &str = "people.blocked";
    pub const PEOPLE_PROFILE: &str = "people.profile";
    pub const GIFS_FAVOURITES: &str = "gifs.favourites";
    // The calls the PDK has no wrapper for yet, named for `call::call`.
    pub const VOICE_STATE: &str = "voice.state";
    pub const VOICE_SETTINGS: &str = "voice.settings";
    pub const VOICE_SET: &str = "voice.set";
    pub const VOICE_JOIN: &str = "voice.join";
    pub const VOICE_LEAVE: &str = "voice.leave";
    pub const FILES_SAVE: &str = "files.save";
    pub const FILES_OPEN: &str = "files.open";
    pub const ASSETS_LIST: &str = "assets.list";
    pub const FS_LIST: &str = "fs.list";
    pub const FS_STAT: &str = "fs.stat";
    pub const FS_READ: &str = "fs.read";
    pub const FS_WRITE: &str = "fs.write";
    pub const FS_THUMBNAIL: &str = "fs.thumbnail";
    pub const NET_LISTEN: &str = "net.listen";
    pub const NET_RESPOND: &str = "net.respond";
    pub const NET_CONNECT: &str = "net.connect";
    pub const NET_SEND: &str = "net.send";
    pub const NET_CLOSE: &str = "net.close";
    pub const WINDOW_SET_TITLE: &str = "window.set_title";
    pub const OVERLAY_SET: &str = "overlay.set";
    pub const MICROPHONE_START: &str = "microphone.start";
    pub const MICROPHONE_STOP: &str = "microphone.stop";
    pub const MICROPHONE_READ: &str = "microphone.read";
    pub const MESSAGES_VOICE: &str = "messages.voice";
    pub const MICROPHONE_PLAY: &str = "microphone.play";
    pub const OVERLAY_CLEAR: &str = "overlay.clear";
    pub const HTTP_READ: &str = "http.read";
    pub const HTTP_RELEASE: &str = "http.release";
    pub const IDENTITY_REFRESH: &str = "identity.refresh";
    pub const APP_LOCALE: &str = "app.locale";
    pub const APP_THEME_MODE: &str = "app.theme_mode";
    pub const ACCOUNT_ME: &str = "account.me";
    pub const ROOMS_SELECTED: &str = "rooms.selected";
    pub const ROOMS_GET: &str = "rooms.get";
    pub const ROOMS_LIST: &str = "rooms.list";
    pub const MESSAGES_GET: &str = "messages.get";
    pub const MESSAGES_HISTORY: &str = "messages.history";
    pub const PEOPLE_GET: &str = "people.get";
    pub const STORAGE_GET: &str = "storage.get";
    pub const STORAGE_SET: &str = "storage.set";
    pub const STORAGE_DELETE: &str = "storage.delete";
    pub const STORAGE_LIST: &str = "storage.list";
    pub const STORAGE_CLEAR: &str = "storage.clear";
    pub const SETTINGS_GET: &str = "settings.get";
    pub const SETTINGS_SAVED: &str = "settings.saved";
    pub const HTTP_FETCH: &str = "http.fetch";
    pub const TIMERS_AFTER: &str = "timers.after";
    pub const TIMERS_EVERY: &str = "timers.every";
    pub const TIMERS_CANCEL: &str = "timers.cancel";

    // Implemented with their capability, and named here so a plugin can call
    // them: `messages.send` needs `messages.send`, `open.url` needs
    // `open.app`, and so on.
    pub const MESSAGES_SEND: &str = "messages.send";
    pub const MESSAGES_EDIT: &str = "messages.edit";
    pub const MESSAGES_DELETE: &str = "messages.delete";
    pub const MESSAGES_REACT: &str = "messages.react";
    pub const MESSAGES_JUMP_TO: &str = "messages.jump_to";
    pub const COMPOSER_GET_DRAFT: &str = "composer.get_draft";
    pub const COMPOSER_SET_DRAFT: &str = "composer.set_draft";
    pub const COMPOSER_INSERT: &str = "composer.insert";
    pub const PLUGIN_CALL: &str = "plugin.call";
    pub const PLUGIN_PUBLISH: &str = "plugin.publish";
    pub const PLUGIN_SUBSCRIBE: &str = "plugin.subscribe";
    pub const NOTIFY_SEND: &str = "notify.send";
    pub const CLIPBOARD_WRITE: &str = "clipboard.write";
    pub const OPEN_URL: &str = "open.url";

    // The rest of what a plugin reads from the app: who a person is, a setting
    // as it changes, and the interface's slots, notices and dialogs, which the
    // parent draws. A call to one is an ask, so the answer says whether this
    // build has a place for it.
    pub const PEOPLE_MEMBER: &str = "people.member";
    pub const SETTINGS_ON_CHANGE: &str = "settings.on_change";
    pub const UI_SET_SLOT: &str = "ui.set_slot";
    pub const UI_CLEAR_SLOT: &str = "ui.clear_slot";
    pub const UI_NOTICE: &str = "ui.notice";
    pub const UI_TOAST: &str = "ui.toast";
    pub const UI_OPEN_DIALOG: &str = "ui.open_dialog";
    pub const UI_MARK_ROW: &str = "ui.mark_row";
    pub const UI_CLEAR_ROWS: &str = "ui.clear_rows";
    pub const MEDIA_GET: &str = "media.get";

    // The curated actions, which Yapfast does as itself: its own token, its own
    // rate limiter and the person's own permissions, so a plugin asks for the
    // action rather than for the account.
    pub const DISCORD_SET_STATUS: &str = "discord.set_status";
    pub const DISCORD_SET_CUSTOM_STATUS: &str = "discord.set_custom_status";
    pub const DISCORD_SET_ACTIVITY: &str = "discord.set_activity";
    pub const DISCORD_CLEAR_ACTIVITY: &str = "discord.clear_activity";
    pub const DISCORD_MARK_READ: &str = "discord.mark_read";
    pub const DISCORD_SET_MUTE: &str = "discord.set_mute";
    pub const DISCORD_OPEN_ROOM: &str = "discord.open_room";
    pub const UI_OPEN_PROFILE: &str = "ui.open_profile";
    pub const UI_OPEN_ROLE_SETTINGS: &str = "ui.open_role_settings";
    pub const UI_OPEN_BESIDE: &str = "ui.open_beside";
    pub const UI_CLOSE_BESIDE: &str = "ui.close_beside";
    pub const UI_SWAP_BESIDE: &str = "ui.swap_beside";
    pub const DISCORD_START_REPLY: &str = "discord.start_reply";
    pub const DISCORD_START_EDIT: &str = "discord.start_edit";
    pub const DISCORD_REACTORS: &str = "discord.reactors";
    pub const DISCORD_PAUSE_INVITES: &str = "discord.pause_invites";
    pub const DISCORD_ADD_EMOJI: &str = "discord.add_emoji";
    pub const DISCORD_ADD_STICKER: &str = "discord.add_sticker";
    pub const DISCORD_INVITE: &str = "discord.invite";
    pub const DISCORD_MODERATE: &str = "discord.moderate";
    pub const SERVERS_FOLDERS: &str = "servers.folders";
    pub const SERVERS_ARRANGE: &str = "servers.arrange";
    pub const UI_OPEN_INVITE: &str = "ui.open_invite";
    pub const AUDIO_PLAY: &str = "audio.play";
    pub const AUDIO_SPEAK: &str = "audio.speak";
    // A plugin's own files, the account's activity and profile, the reads of
    // search, drafts and sessions, and the linked Spotify.
    pub const ASSETS_GET: &str = "assets.get";
    pub const MESSAGES_ATTACH: &str = "messages.attach";
    pub const ACTIVITY_SET: &str = "activity.set";
    pub const ACTIVITY_CLEAR: &str = "activity.clear";
    pub const PROFILE_SET: &str = "profile.set";
    pub const MESSAGES_SEARCH: &str = "messages.search";
    pub const DRAFTS_LIST: &str = "drafts.list";
    pub const ACCOUNT_SESSIONS: &str = "account.sessions";
    pub const RELATIONSHIPS_AFFINITIES: &str = "relationships.affinities";
    pub const UPLOADS_READ: &str = "uploads.read";
    pub const UPLOADS_WRITE: &str = "uploads.write";
    pub const UPLOADS_FINISH: &str = "uploads.finish";
    pub const OAUTH_LOGIN: &str = "oauth.login";
    pub const OAUTH_TOKEN: &str = "oauth.token";
    pub const OAUTH_LOGOUT: &str = "oauth.logout";
    pub const SPOTIFY_NOW: &str = "spotify.now";
    pub const SPOTIFY_PLAY: &str = "spotify.play";
    pub const SPOTIFY_PAUSE: &str = "spotify.pause";
    pub const SPOTIFY_NEXT: &str = "spotify.next";
    pub const SPOTIFY_PREVIOUS: &str = "spotify.previous";
    pub const SPOTIFY_SEEK: &str = "spotify.seek";
    pub const SPOTIFY_VOLUME: &str = "spotify.volume";
    pub const SPOTIFY_SHUFFLE: &str = "spotify.shuffle";
    pub const SPOTIFY_REPEAT: &str = "spotify.repeat";
    // Round 14b: more of what ported plugins need.
    pub const UI_MARK_PLACE: &str = "ui.mark_place";
    pub const UI_CLEAR_PLACES: &str = "ui.clear_places";
    pub const UI_PICKER_OPTIONS: &str = "ui.picker_options";
    pub const UI_SET_SUGGESTIONS: &str = "ui.set_suggestions";
    pub const UI_MEDIA_OPTIONS: &str = "ui.media_options";
    pub const MESSAGES_SUPPRESS_EMBEDS: &str = "messages.suppress_embeds";
    pub const DISCORD_UNFURL: &str = "discord.unfurl";
    pub const MESSAGES_REVEAL_SPOILERS: &str = "messages.reveal_spoilers";
    pub const MESSAGES_PIN: &str = "messages.pin";
    pub const VOICE_SET_PERSON_VOLUME: &str = "voice.set_person_volume";
    pub const VOICE_PERSON_VOLUME: &str = "voice.person_volume";
    pub const DISCORD_REACTION_USERS: &str = "discord.reaction_users";
    pub const UI_TIME_OPTIONS: &str = "ui.time_options";
    pub const ROOMS_OVERWRITES: &str = "rooms.overwrites";
    pub const ROOMS_HIDDEN: &str = "rooms.hidden";
    pub const RELATIONSHIPS_ADD: &str = "relationships.add";
    pub const RELATIONSHIPS_REMOVE: &str = "relationships.remove";
    pub const FRIENDS_INVITES: &str = "friends.invites";
    pub const FRIENDS_INVITE_CREATE: &str = "friends.invite_create";
    pub const FRIENDS_INVITES_REVOKE: &str = "friends.invites_revoke";
    pub const CHANNELS_CREATE: &str = "channels.create";
    pub const CHANNELS_DELETE: &str = "channels.delete";
    pub const INVITES_CREATE: &str = "invites.create";
    pub const INVITES_GET: &str = "invites.get";
    pub const SERVERS_SET_INVITES_DISABLED: &str = "servers.set_invites_disabled";
    pub const VOICE_SET_CAMERA: &str = "voice.set_camera";
    pub const VOICE_GO_LIVE: &str = "voice.go_live";
    pub const VOICE_STOP_LIVE: &str = "voice.stop_live";
    pub const VOICE_HIDE_VIDEO: &str = "voice.hide_video";
    pub const COMPOSER_REPLY_PING: &str = "composer.reply_ping";
    pub const PEOPLE_PLATFORMS: &str = "people.platforms";
    pub const UI_LINK_OPTIONS: &str = "ui.link_options";
    pub const VOICE_DECLINE: &str = "voice.decline";
    pub const VOICE_IGNORE_CALL: &str = "voice.ignore_call";
    pub const UI_OPEN_PAGE: &str = "ui.open_page";
    pub const PRIVACY_REQUEST: &str = "privacy.request";
    pub const PRIVACY_STATE: &str = "privacy.state";
    pub const UI_HIDE_PARTS: &str = "ui.hide_parts";
    pub const UI_SET_COLORS: &str = "ui.set_colors";
    pub const UI_COLORS: &str = "ui.colors";
    pub const PRESENCE_IDLE_OPTIONS: &str = "presence.idle_options";
    pub const PRESENCE_WAKE: &str = "presence.wake";
    pub const UI_SET_TABS: &str = "ui.set_tabs";
    pub const UI_CLEAR_TABS: &str = "ui.clear_tabs";
    pub const UI_SET_COLUMN: &str = "ui.set_column";
    pub const UI_CLEAR_COLUMN: &str = "ui.clear_column";
    pub const UI_OPEN_FOLDER: &str = "ui.open_folder";
    /// A soundboard sound into the call: `voice.soundboard`.
    pub const VOICE_SOUNDBOARD_PLAY: &str = "voice.soundboard_play";
    /// One of the app's own sounds, by name: `audio.play`.
    pub const AUDIO_PLAY_BUILTIN: &str = "audio.play_builtin";
    /// What one of the app's sounds plays while the plugin runs:
    /// `sounds.replace`.
    pub const SOUNDS_REPLACE: &str = "sounds.replace";
    pub const SOUNDS_CLEAR: &str = "sounds.clear";
    /// Decodes a sound once and names it for `audio.play`: `audio.play`.
    pub const AUDIO_LOAD: &str = "audio.load";
    pub const UI_FOCUS_BESIDE: &str = "ui.focus_beside";
    pub const UI_MARK_BESIDE: &str = "ui.mark_beside";
    pub const UI_FOLD_PANES: &str = "ui.fold_panes";
    pub const UI_PIN_PANE: &str = "ui.pin_pane";
}

/// `storage.set`: the value is the plugin's own JSON.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StorageSet {
    pub key: String,
    pub value: Value,
}

/// `storage.get`: `null` in the answer when the key isn't there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageGet {
    pub key: String,
}

/// `storage.list`: every key the plugin holds under `prefix`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageList {
    #[serde(default)]
    pub prefix: String,
}

/// `settings.get`: one of the plugin's settings, by the key its manifest gave.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingGet {
    pub key: String,
}

/// `timers.after` and `timers.every`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimerRequest {
    /// Milliseconds; a repeating timer is at least
    /// [`MIN_TIMER_INTERVAL_MS`].
    pub interval_ms: u64,
    /// The plugin's own name for this timer, echoed when it fires.
    pub tag: String,
}

/// `timers.cancel`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimerCancel {
    pub tag: String,
}

/// The shortest interval a repeating timer may ask for.
pub const MIN_TIMER_INTERVAL_MS: u64 = 1_000;

/// `app.version`'s answer: which Yapfast is running this plugin.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppInfo {
    pub version: String,
    pub locale: String,
    pub theme_mode: String,
}

/// `http.fetch`: one request through the network gate.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HttpRequest {
    #[serde(default = "HttpRequest::default_method")]
    pub method: String,
    pub url: String,
    #[serde(default)]
    pub headers: Vec<(String, String)>,
    /// The body, base64, because a body isn't always text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_base64: Option<String>,
    /// The plugin's own name for this request, echoed in its answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    /// A held upload as the body, streamed from disk by Yapfast.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_upload: Option<UploadBody>,
}

/// `http.fetch`'s `body_upload`: a file `attachment_pre_upload` holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UploadBody {
    pub upload: u64,
    #[serde(default)]
    pub replacement: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub form: Option<UploadForm>,
}

/// A `multipart/form-data` form around a held file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UploadForm {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filename: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
    #[serde(default)]
    pub fields: Vec<(String, String)>,
}

/// `uploads.read`'s answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UploadPiece {
    pub data_base64: String,
    pub offset: u64,
    pub bytes: u64,
    pub eof: bool,
}

impl HttpRequest {
    fn default_method() -> String {
        "GET".to_owned()
    }
}

/// `http.fetch`'s answer: the head as it arrived.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HttpResponse {
    pub status: u16,
    #[serde(default)]
    pub headers: Vec<(String, String)>,
    /// The final URL, after redirects.
    pub url: String,
    pub bytes: u64,
    /// The body, base64, when it fit in one answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_base64: Option<String>,
    /// A larger body's number, for `http.read`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_id: Option<u64>,
}

/// A command a person typed in the composer, with its options.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandInvocation {
    pub name: String,
    #[serde(default)]
    pub options: serde_json::Map<String, Value>,
    /// The room it was typed in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room: Option<String>,
}

/// What a command answered.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommandOutcome {
    /// Nothing to show.
    None,
    /// A line for the person, in the room they typed the command in.
    Notice { text: String },
    /// The command's own JSON.
    Value(Value),
    /// The command failed; `message` is shown to the person.
    Failed { message: String },
}

/// A hook a plugin can intercept.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HookKind {
    /// Before an outgoing message is sent.
    MessagePreSend,
    /// Before an edit is sent.
    MessagePreEdit,
    /// The typing indicator, before it is sent.
    TypingPreSend,
    /// A file, before it is uploaded.
    AttachmentPreUpload,
    /// An activity, before it is published.
    ActivityPrePublish,
    /// A link the person clicked, before the leaving dialog (`links.offer`).
    LinkOpen,
    /// What the quick switcher found for a search (`switcher.rank`).
    SwitcherRank,
    /// A notification about a message, before it shows
    /// (`notifications.intercept`).
    NotificationPreShow,
    /// A toast or notification another plugin posts, before it shows
    /// (`notifications.intercept`).
    ToastPreShow,
    /// The person leaving the call, before it closes (`voice.soundboard`): play a
    /// soundboard sound into it first with `voice.soundboard_play`.
    VoicePreLeave,
}

/// The thing a hook is about.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HookSubject {
    /// Text about to be sent.
    Draft(Draft),
    /// A typing indicator about to be sent, which a plugin may withhold.
    Typing(TypingPending),
    Attachment(AttachmentPending),
    /// An activity about to be published, as its JSON.
    Activity(Value),
    /// A link the person clicked, and the app a plugin offers to open it in.
    Link(LinkPending),
    /// The quick switcher's search and what it found, in Yapfast's order.
    Switcher(SwitcherPending),
    /// A notification about to show: answer `changed` with its `title`,
    /// `body`, `show` (true shows it through Do Not Disturb) and `quiet`
    /// (no sound), or `block`.
    Notification(NotificationPending),
    /// A toast or notification another plugin posts, about to show: answer
    /// `changed` with its `title`, `text`, `from`, `avatar`, `icon`,
    /// `timeout_ms`, `sticky` and `show`, or `block`.
    Toast(ToastPending),
    /// The call the person is leaving: answer `unchanged`, the call closes
    /// whatever the plugin answers.
    VoiceLeave(VoiceLeavePending),
}

/// `voice_pre_leave`'s subject: the call the person is leaving.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceLeavePending {
    /// `discord:<guild>:<channel>`, or `discord:@me:<channel>` for a DM's
    /// call.
    pub room: String,
}

/// A toast (`ui.toast`) or notification (`notify.send`) another plugin
/// posts, before it shows.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToastPending {
    /// The plugin posting it, by id.
    pub plugin: String,
    /// `toast` for a `ui.toast` card, `notification` for a `notify.send`
    /// system notification.
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub text: String,
    /// A toast's small line under the title.
    #[serde(default)]
    pub from: String,
    /// A toast's picture, by address; empty for none.
    #[serde(default)]
    pub avatar: String,
    /// One of Yapfast's icons by name, leading a toast with no picture.
    #[serde(default)]
    pub icon: String,
    /// The room a click opens and the message it jumps to; empty for none.
    #[serde(default)]
    pub room: String,
    #[serde(default)]
    pub message: String,
    /// A toast's own time on screen in milliseconds, none for the person's
    /// choice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
    /// A toast that stays until it is closed.
    #[serde(default)]
    pub sticky: bool,
    /// A toast's own name, under which a later one replaces it.
    #[serde(default)]
    pub key: String,
    /// Whether it shows; `false` in an answer keeps it from showing.
    #[serde(default = "on")]
    pub show: bool,
}

/// A notification about a message, before it shows.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationPending {
    pub room: String,
    #[serde(default)]
    pub message: String,
    /// Its author's id, and the name the notification shows.
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub author_name: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub body: String,
    /// It shows the author's avatar; `false` in an answer leaves the
    /// picture out.
    #[serde(default = "on")]
    pub avatar: bool,
    #[serde(default)]
    pub mention: bool,
    /// In a DM or a group DM.
    #[serde(default)]
    pub direct: bool,
    /// Do Not Disturb is on.
    #[serde(default)]
    pub dnd: bool,
    /// The account's status: `online`, `idle`, `dnd`, `invisible`, or empty.
    #[serde(default)]
    pub status: String,
    /// Sent @silent.
    #[serde(default)]
    pub silent: bool,
    /// Who the message it replies to is by: their id and name, or empty.
    #[serde(default)]
    pub reply_author: String,
    #[serde(default)]
    pub reply_author_name: String,
    #[serde(default)]
    pub show: bool,
    /// Shown without its sound.
    #[serde(default)]
    pub quiet: bool,
    /// Its sound's loudness, in percent of what the settings say (0 to 100);
    /// none is as loud as they say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<u8>,
    /// In an answer, up to 3 buttons after Open (words up to 32 characters):
    /// a press hands this plugin `clicked { from: "notification", id }`, and
    /// opens no room. Linux draws them; Windows keeps Open alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub buttons: Vec<crate::ui::NotifyButton>,
}

/// A link on its way to the leaving dialog. Answer with the same `url` and an
/// `offer`; the link itself can't change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkPending {
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offer: Option<LinkOffer>,
}

/// A button's words and the address it opens, whose scheme the manifest's
/// `schemes` lists.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkOffer {
    pub label: String,
    pub uri: String,
}

/// The switcher's search and the places it found. Answer with `places` in the
/// order to show them, leaving out any to hide.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwitcherPending {
    pub query: String,
    pub places: Vec<SwitcherPlace>,
}

/// One place the switcher found; `kind` is `dm`, `channel`, `voice`, `thread`
/// or `server`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwitcherPlace {
    pub id: String,
    pub name: String,
    pub kind: String,
}

/// An outgoing message, as a hook may change it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Draft {
    pub room: String,
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<String>,
    #[serde(default)]
    pub attachments: Vec<AttachmentView>,
    /// For a reply, whether it pings the person it replies to; an answer
    /// sets it either way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_ping: Option<bool>,
    /// For a sticker picked in the picker, which goes as a message of its
    /// own: its id, `body` empty. Answer `Some(vec![])` to send `body`
    /// alone in its place; `None` keeps it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stickers: Option<Vec<String>>,
    /// The custom emoji in `body` this account can't use where it goes,
    /// written there as `<:name:id>` (`<a:name:id>`): only while the plugin
    /// asked the picker to offer them (`picker::Options::locked_emoji`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub locked_emoji: Vec<LockedEmoji>,
    /// Of `stickers`, those this account can't send where it goes
    /// (`picker::Options::locked_stickers`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub locked_stickers: Vec<LockedSticker>,
    /// With locked emoji or stickers: whether links sent there show their
    /// previews (Embed Links), and whether files may go (Attach Files).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub embed_links: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attach_files: Option<bool>,
}

/// A custom emoji a draft carries that this account can't use where it goes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockedEmoji {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub animated: bool,
    /// Its server's Discord id.
    #[serde(default)]
    pub server: String,
}

/// A sticker a draft carries that this account can't send where it goes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockedSticker {
    pub id: String,
    pub name: String,
    /// Discord's `format_type`: 1 PNG, 2 APNG, 3 Lottie, 4 GIF.
    #[serde(default)]
    pub format: u64,
    /// Its server's Discord id.
    #[serde(default)]
    pub server: String,
}

/// A typing indicator on its way out. Answering `block` withholds it, which is
/// what `typing.intercept` is for; the room tells one conversation from another.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TypingPending {
    pub room: String,
}

/// A file on its way up, as a hook may rename or strip it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentPending {
    pub room: String,
    pub name: String,
    pub bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
    /// The number the `uploads` calls name this file by while it is held.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub upload: u64,
    /// In an answer: keep the file past the chain, and finish it later.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hold: bool,
}

fn on() -> bool {
    true
}

fn is_zero(value: &u64) -> bool {
    *value == 0
}

/// A hook's question to the plugin.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HookRequest {
    pub hook: HookKind,
    pub subject: HookSubject,
}

/// What a plugin answers a hook with.
///
/// A hook is on the path the person is waiting on, so it fails open: a plugin
/// that traps, answers late or answers nonsense leaves the message as it was.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HookOutcome {
    /// It touched nothing, or doesn't handle this hook.
    Unchanged,
    /// The new subject; the next plugin in the chain sees this one.
    Changed(HookSubject),
    /// Stop the send. Only respected where the plugin may intercept.
    Block { reason: String },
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
    /// A Discord webhook sent it: the author is the name the webhook gave.
    #[serde(default)]
    pub webhook: bool,
    /// Discord's message flags: `4` embeds suppressed, `4096` silent.
    #[serde(default)]
    pub flags: u64,
    /// Its embeds: `{ url, title, description, provider, author, footer,
    /// colour, video }`.
    #[serde(default)]
    pub embeds: Vec<serde_json::Value>,
}

/// A person, as events and calls name them.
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
    /// A `discord://` or `matrix://` reference: a plugin never gets a URL that
    /// carries the account's token.
    pub media: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
}

/// A room a plugin can be told about.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomView {
    pub id: String,
    pub name: String,
    pub network: Network,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    #[serde(default)]
    pub dm: bool,
    /// A DM with several people, a group chat.
    #[serde(default)]
    pub group: bool,
    /// Age-restricted: Discord's NSFW channel.
    #[serde(default)]
    pub nsfw: bool,
    /// A Discord category itself, as `rooms.get` answers its id.
    #[serde(default)]
    pub category: bool,
    /// The Discord category a channel is listed under: its id and name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category_name: Option<String>,
    /// Messages this account hasn't read there (a Discord room says 1 for
    /// any), those that mention it, and whether it is muted.
    #[serde(default)]
    pub unread: u64,
    #[serde(default)]
    pub mentions: u64,
    #[serde(default)]
    pub muted: bool,
    /// `text`, `voice`, `stage`, `announcement`, `forum`, `media`, `rules`,
    /// `thread`, `dm`, `group` or `category`; empty from an older build.
    #[serde(default)]
    pub kind: String,
    /// A thread's channel, by room id.
    #[serde(default)]
    pub parent: Option<String>,
    /// A voice channel's user limit, when it has one.
    #[serde(default)]
    pub user_limit: Option<u8>,
    /// This account may not read it or join its call.
    #[serde(default)]
    pub locked: bool,
    /// This account may not send here.
    #[serde(default)]
    pub read_only: bool,
    /// Everyone else in a group DM, by id.
    #[serde(default)]
    pub members: Vec<String>,
    /// A category folded shut in the channel list on this device.
    #[serde(default)]
    pub collapsed: bool,
    /// A channel whose category is folded shut on this device.
    #[serde(default)]
    pub category_collapsed: bool,
}

/// A server, as `servers.list` answers each.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerView {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// The account muted the whole server.
    #[serde(default)]
    pub muted: bool,
    /// Its channels and categories the account muted, by id, now.
    #[serde(default)]
    pub muted_channels: Vec<String>,
    /// What the account may do there, Discord's bit field as a decimal string.
    #[serde(default)]
    pub permissions: String,
    /// Its channels this account hasn't read (1 each, threads too) and the
    /// messages there that mention it, as its rail icon would count them
    /// unmuted; left out at none, counted whether or not the server is muted.
    #[serde(default)]
    pub unread: u64,
    #[serde(default)]
    pub mentions: u64,
}

/// A row on screen, as `yf_decorate` is asked about it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DecorateRequest {
    pub room: String,
    pub message: String,
    /// The author's id (a bare Discord snowflake), never their name.
    pub author: String,
    /// The name the row shows for them.
    pub author_name: String,
    /// What it says as the row shows it; empty without `messages.read`.
    pub body: String,
    /// What it says as Discord holds it (`<@id>`, `<:name:id>`); empty
    /// without `messages.read`.
    pub body_raw: String,
    /// Whether this account wrote it.
    pub own: bool,
    /// Among its conversation's pinned messages.
    pub pinned: bool,
    /// The ids of the stickers it carries.
    pub stickers: Vec<String>,
    /// The row above it, by message and by its author's id; empty for the
    /// first row kept, or under a notice (a join, a pin).
    pub previous_message: String,
    pub previous_author: String,
    /// The row starts a group: it shows its author's name and avatar rather
    /// than following one of the same author's within seven minutes.
    pub first_of_group: bool,
}

/// What `yf_decorate` answers; every part is optional, and `null` is none.
/// `marks`, `pictures`, `tooltips`, `emoji` and `replace` need
/// `messages.read`; `hide`, `hide_media`, `blur_media`, `collapse`,
/// `hide_embeds`, `hide_links`, `sticker_links` and `replace` need
/// `messages.filter`; the rest `decorate`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Decoration {
    /// A small widget tree drawn under the message.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tree: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub annotation: Option<Annotation>,
    /// `[{ "from", "to", "style" }]` over the text's characters.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub marks: Option<Value>,
    /// Badges on the author's line.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<Value>,
    /// Pictures beside mentions: `[{ "mention", "url", "tooltip"? }]`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pictures: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tooltips: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emoji: Option<Value>,
    /// Words shown as other words on this screen.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replace: Option<Value>,
    /// Pictures and words on the message's reaction chips.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub reactions: Vec<ReactionChip>,
    pub hide: bool,
    pub hide_media: bool,
    pub blur_media: bool,
    /// What the cover says in place of "SPOILER", with `blur_media`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub blur_label: String,
    /// With `hide`: a muted "blocked message" line in the row's place.
    pub collapse: bool,
    pub hide_embeds: bool,
    /// Links of the message whose previews are hidden (`messages.filter`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hide_links: Vec<String>,
    /// Links of the message whose pictures show as its stickers
    /// (`messages.filter`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sticker_links: Vec<String>,
}

/// One (person, server), as `yf_identity` is asked about it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct IdentityRequest {
    pub person: String,
    pub server: Option<String>,
    pub name: String,
    pub username: Option<String>,
    pub own: bool,
}

/// What `yf_identity` answers: how a person looks everywhere Yapfast draws
/// them, every field optional, `null` for nobody changed them. A text is one
/// line of at most 64 characters, a colour `0xRRGGBB`, an address `https`;
/// `places`, `name_places`, `colour_places` and `avatar_places` name where
/// it applies (`message`, `mention`, `member_list`, `voice`, `typing`,
/// `profile`), empty for everywhere.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Identity {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name_colour: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub banner: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decoration: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pronouns: Option<String>,
    /// The two colours of their profile card's theme, top and bottom.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme_colours: Option<[u32; 2]>,
    /// Up to 8 badges on their profile, in place of theirs.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub badges: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub places: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub name_places: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub colour_places: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub avatar_places: Vec<String>,
}

/// One line under a message's text, a plugin's own words: at most 280
/// characters, in `normal`, `muted`, `accent`, `success` or `warning`, or a
/// `#rrggbb` colour of its own. Takes `decorate` alone.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Annotation {
    pub text: String,
    #[serde(default)]
    pub tone: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<String>,
}

/// What a decoration adds to one reaction chip: `key` the reaction as the
/// message's reactions name it (the emoji, or `name:id` for a custom one),
/// `avatars` up to 8 Discord CDN addresses or `emoji:<id>` drawn round after
/// the count, `text` up to 24 characters after them, `tooltip` one line on
/// hover. A chip whose key no reaction has draws nothing; 20 chips at most.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReactionChip {
    pub key: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub avatars: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tooltip: String,
}

/// Base64, standard alphabet with padding.
///
/// Only bodies need it: everything else on the wire is JSON, and a body isn't
/// always text.
pub mod base64 {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

    /// Encodes bytes as base64, padded.
    pub fn encode(bytes: &[u8]) -> String {
        let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
        for chunk in bytes.chunks(3) {
            let b = [
                chunk[0],
                *chunk.get(1).unwrap_or(&0),
                *chunk.get(2).unwrap_or(&0),
            ];
            let packed = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
            out.push(ALPHABET[(packed >> 18) as usize & 0x3f] as char);
            out.push(ALPHABET[(packed >> 12) as usize & 0x3f] as char);
            out.push(if chunk.len() > 1 {
                ALPHABET[(packed >> 6) as usize & 0x3f] as char
            } else {
                '='
            });
            out.push(if chunk.len() > 2 {
                ALPHABET[packed as usize & 0x3f] as char
            } else {
                '='
            });
        }
        out
    }

    /// Decodes padded base64; `None` if it isn't.
    pub fn decode(text: &str) -> Option<Vec<u8>> {
        let bytes = text.as_bytes();
        if bytes.len() % 4 != 0 {
            return None;
        }
        let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
        for chunk in bytes.chunks(4) {
            let mut packed = 0u32;
            let mut padding = 0;
            for (index, byte) in chunk.iter().enumerate() {
                let sextet = if *byte == b'=' {
                    if index < 2 {
                        return None;
                    }
                    padding += 1;
                    0
                } else {
                    if padding > 0 {
                        return None;
                    }
                    ALPHABET.iter().position(|a| a == byte)? as u32
                };
                packed = (packed << 6) | sextet;
            }
            out.push((packed >> 16) as u8);
            if padding < 2 {
                out.push((packed >> 8) as u8);
            }
            if padding < 1 {
                out.push(packed as u8);
            }
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kind_this_copy_knows_round_trips_by_name() {
        for kind in EventKind::NAMED {
            let text = serde_json::to_string(&kind).unwrap();
            assert_eq!(text, format!("\"{}\"", kind.as_str()));
            assert_eq!(serde_json::from_str::<EventKind>(&text).unwrap(), kind);
        }
    }

    #[test]
    fn a_kind_from_a_later_api_decodes_instead_of_failing() {
        let kind: EventKind = serde_json::from_str("\"something_new\"").unwrap();
        assert_eq!(kind, EventKind::Other("something_new".into()));
        assert_eq!(kind.as_str(), "something_new");
    }

    #[test]
    fn a_payload_is_the_shape_the_app_writes() {
        let text = r#"{
            "kind": "message_create",
            "network": "discord",
            "at": 17,
            "room": "room-1",
            "own": false,
            "payload": {"body": "hi"}
        }"#;
        let envelope: EventEnvelope = serde_json::from_str(text).unwrap();
        assert_eq!(envelope.kind, EventKind::MessageCreate);
        assert_eq!(envelope.room.as_deref(), Some("room-1"));
        assert!(envelope.author.is_none());
    }

    #[test]
    fn a_pending_answer_is_the_round_trip_the_helper_writes() {
        let answer = HostReturn::Pending {
            tag: "12".to_owned(),
        };
        assert_eq!(
            serde_json::to_string(&answer).unwrap(),
            r#"{"pending":{"tag":"12"}}"#
        );
        let denied = HostReturn::Denied {
            reason: "no messages.send".to_owned(),
        };
        assert_eq!(
            serde_json::to_string(&denied).unwrap(),
            r#"{"denied":{"reason":"no messages.send"}}"#
        );
    }

    #[test]
    fn base64_round_trips() {
        for length in 0..=16 {
            let bytes: Vec<u8> = (0..length).map(|i| b"wasm"[i % 4]).collect();
            assert_eq!(
                base64::decode(&base64::encode(&bytes)).as_deref(),
                Some(&bytes[..])
            );
        }
    }
}
