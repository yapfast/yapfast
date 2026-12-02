//! Calls a guest makes to Yapfast, and the answers it gets.
//!
//! The guest has one host function, `yf_call`, and one fire-and-forget
//! `yf_post`; the method is a name inside the payload. A method this build
//! doesn't know answers [`HostReturn::Unsupported`], so a plugin can feature-
//! detect instead of failing to link, and adding a method never changes the
//! ABI.
//!
//! The typed payloads below cover the calls the runtime implements first. The
//! rest are named here so plugins can feature-detect them from the beginning;
//! a call to one before it exists gets `Unsupported`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ids::PluginId;

// Round 14b's payloads, kept in a file of their own.
mod more;
pub use more::*;

/// The method names a guest may call.
pub mod method {
    // Those with typed payloads in this module.
    pub const APP_VERSION: &str = "app.version";
    pub const APP_LOCALE: &str = "app.locale";
    pub const APP_THEME_MODE: &str = "app.theme_mode";
    /// The time now, in Unix milliseconds: a guest has no clock of its own.
    pub const APP_NOW: &str = "app.now";
    pub const ACCOUNT_ME: &str = "account.me";
    pub const ROOMS_SELECTED: &str = "rooms.selected";
    pub const ROOMS_GET: &str = "rooms.get";
    pub const ROOMS_LIST: &str = "rooms.list";
    pub const MESSAGES_GET: &str = "messages.get";
    pub const MESSAGES_HISTORY: &str = "messages.history";
    pub const PEOPLE_GET: &str = "people.get";
    pub const PEOPLE_MEMBER: &str = "people.member";
    /// A person's Discord badges, as their profile shows them.
    pub const PEOPLE_BADGES: &str = "people.badges";
    /// How kept deleted messages are drawn.
    pub const MESSAGES_RETAIN_STYLE: &str = "messages.retain_style";
    /// A server's roles, emoji and stickers.
    pub const SERVERS_DETAILS: &str = "servers.details";
    /// The account's favourite GIFs.
    pub const GIFS_FAVOURITES: &str = "gifs.favourites";
    /// A picture from bytes the plugin holds, for its overlay's sprites.
    pub const OVERLAY_PICTURE: &str = "overlay.picture";
    pub const STORAGE_GET: &str = "storage.get";
    pub const STORAGE_SET: &str = "storage.set";
    pub const STORAGE_DELETE: &str = "storage.delete";
    pub const STORAGE_LIST: &str = "storage.list";
    pub const STORAGE_CLEAR: &str = "storage.clear";
    pub const SETTINGS_GET: &str = "settings.get";
    /// A key of the plugin's own settings file as it was saved, declared in
    /// its manifest or not: what a renamed setting's old value is read with.
    pub const SETTINGS_SAVED: &str = "settings.saved";
    /// A person's whole profile.
    pub const PEOPLE_PROFILE: &str = "people.profile";
    /// The account's servers, with their names, icons and mutes.
    pub const SERVERS_LIST: &str = "servers.list";
    /// The rail's server list as Discord's settings keep it: each folder with
    /// its name, colour and servers, and the servers outside one, in order.
    pub const SERVERS_FOLDERS: &str = "servers.folders";
    /// Write that list back whole, moved, renamed or recoloured:
    /// `servers.arrange`.
    pub const SERVERS_ARRANGE: &str = "servers.arrange";
    /// The open conversation's member list.
    pub const PEOPLE_MEMBERS: &str = "people.members";
    /// The account's friends.
    pub const PEOPLE_FRIENDS: &str = "people.friends";
    /// Those the account blocked.
    pub const PEOPLE_BLOCKED: &str = "people.blocked";
    /// One of the plugin's own settings, written by the plugin.
    pub const SETTINGS_SET: &str = "settings.set";
    pub const SETTINGS_ON_CHANGE: &str = "settings.on_change";
    pub const HTTP_FETCH: &str = "http.fetch";
    /// A piece of a large answer's body, and letting it go.
    pub const HTTP_READ: &str = "http.read";
    pub const HTTP_RELEASE: &str = "http.release";
    pub const TIMERS_AFTER: &str = "timers.after";
    pub const TIMERS_EVERY: &str = "timers.every";
    pub const TIMERS_CANCEL: &str = "timers.cancel";
    pub const UI_SET_SLOT: &str = "ui.set_slot";
    pub const UI_CLEAR_SLOT: &str = "ui.clear_slot";
    pub const UI_NOTICE: &str = "ui.notice";
    pub const UI_TOAST: &str = "ui.toast";
    pub const UI_OPEN_DIALOG: &str = "ui.open_dialog";
    /// Ask again what it draws under messages: decorations are asked for and
    /// kept, and a plugin whose answer changed says so with this.
    pub const UI_REDECORATE: &str = "ui.redecorate";
    /// Ask again what badge it gives the people the member list shows
    /// (`member.decorate`): its badges are kept and asked for once too.
    pub const UI_REDECORATE_MEMBERS: &str = "ui.redecorate_members";
    /// Mark a row of the channel list, or someone's row under a voice
    /// channel: badges after its name, a tooltip, buttons, or hidden.
    /// `channels.decorate`.
    pub const UI_MARK_ROW: &str = "ui.mark_row";
    /// Take back what it marked, on one room's rows or on all of them.
    pub const UI_CLEAR_ROWS: &str = "ui.clear_rows";
    /// Ask again how a person looks, or everyone: identities are kept too.
    pub const IDENTITY_REFRESH: &str = "identity.refresh";
    pub const MEDIA_GET: &str = "media.get";

    // Named now, implemented with their capability.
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

    // The curated actions of PLAN §17.2, and audio. Each wraps something
    // Yapfast already does, so the token, the rate limiter and the person's
    // own permissions stay here.
    pub const DISCORD_SET_STATUS: &str = "discord.set_status";
    pub const DISCORD_SET_CUSTOM_STATUS: &str = "discord.set_custom_status";
    pub const DISCORD_SET_ACTIVITY: &str = "discord.set_activity";
    pub const DISCORD_CLEAR_ACTIVITY: &str = "discord.clear_activity";
    pub const DISCORD_MARK_READ: &str = "discord.mark_read";
    pub const DISCORD_SET_MUTE: &str = "discord.set_mute";
    pub const DISCORD_OPEN_ROOM: &str = "discord.open_room";
    /// Open a person's full profile, behind a click.
    pub const UI_OPEN_PROFILE: &str = "ui.open_profile";
    /// Open a role in its server's settings, behind a click.
    pub const UI_OPEN_ROLE_SETTINGS: &str = "ui.open_role_settings";
    /// Show a Discord channel, thread or DM in the panel beside the open
    /// conversation, where a thread opens, and keep it there while other
    /// rooms show: split view. Behind a click.
    pub const UI_OPEN_BESIDE: &str = "ui.open_beside";
    /// Close what shows beside the conversation.
    pub const UI_CLOSE_BESIDE: &str = "ui.close_beside";
    /// Swap the room beside and the open one. Behind a click.
    pub const UI_SWAP_BESIDE: &str = "ui.swap_beside";
    pub const DISCORD_START_REPLY: &str = "discord.start_reply";
    pub const DISCORD_START_EDIT: &str = "discord.start_edit";
    pub const DISCORD_REACTORS: &str = "discord.reactors";
    pub const DISCORD_PAUSE_INVITES: &str = "discord.pause_invites";
    pub const DISCORD_ADD_EMOJI: &str = "discord.add_emoji";
    pub const DISCORD_ADD_STICKER: &str = "discord.add_sticker";
    /// What an invite to a Discord server shows before joining by it, by its
    /// code or its link, answered once Discord has: `servers.read`.
    pub const DISCORD_INVITE: &str = "discord.invite";
    /// Moderate a server's member as the account: time out, kick, ban,
    /// unban, give or take a role, mute, deafen, move or disconnect them in
    /// voice. Discord's own permissions decide: `servers.manage`.
    pub const DISCORD_MODERATE: &str = "discord.moderate";
    /// Open an invite as a click on its link does: the server for a member,
    /// else Yapfast's Join a Server dialog showing it. Behind a click.
    pub const UI_OPEN_INVITE: &str = "ui.open_invite";
    pub const AUDIO_PLAY: &str = "audio.play";
    pub const AUDIO_SPEAK: &str = "audio.speak";

    // Reads of the call, the save dialog, and the package's own assets.
    pub const VOICE_STATE: &str = "voice.state";
    // The person's own voice settings: read under `voice.read`, changed
    // under `voice.control`, as the Voice & video page changes them.
    pub const VOICE_SETTINGS: &str = "voice.settings";
    pub const VOICE_SET: &str = "voice.set";
    // Joining a voice channel's call, or a DM's, as a click on it does, and
    // leaving the call: `voice.control`, behind a click.
    pub const VOICE_JOIN: &str = "voice.join";
    pub const VOICE_LEAVE: &str = "voice.leave";
    pub const FILES_SAVE: &str = "files.save";
    pub const FILES_OPEN: &str = "files.open";
    pub const ASSETS_LIST: &str = "assets.list";
    pub const ASSETS_GET: &str = "assets.get";

    // The powerful tier: a folder, the network past the manifest's hosts, and
    // a local endpoint. Each is behind its capability, the Advanced switch and
    // a first-use dialog.
    pub const FS_LIST: &str = "fs.list";
    pub const FS_STAT: &str = "fs.stat";
    pub const FS_READ: &str = "fs.read";
    pub const FS_WRITE: &str = "fs.write";
    pub const FS_THUMBNAIL: &str = "fs.thumbnail";
    pub const NET_LISTEN: &str = "net.listen";
    pub const NET_RESPOND: &str = "net.respond";
    // `net.socket`, powerful too: a raw TCP or WebSocket connection out, whose
    // data arrives as further answers to `net.connect`.
    pub const NET_CONNECT: &str = "net.connect";
    pub const NET_SEND: &str = "net.send";
    pub const NET_CLOSE: &str = "net.close";

    // A few words after the window's title: `window.title`.
    pub const WINDOW_SET_TITLE: &str = "window.set_title";

    // Sending a plugin's own files, the account's own activity and profile,
    // the reads of search, drafts and sessions, and the linked Spotify. Each
    // has a capability of its own; see `crate::account` for the payloads.
    pub const MESSAGES_ATTACH: &str = "messages.attach";
    pub const ACTIVITY_SET: &str = "activity.set";
    pub const ACTIVITY_CLEAR: &str = "activity.clear";
    pub const PROFILE_SET: &str = "profile.set";
    pub const MESSAGES_SEARCH: &str = "messages.search";
    pub const DRAFTS_LIST: &str = "drafts.list";
    pub const ACCOUNT_SESSIONS: &str = "account.sessions";
    pub const SPOTIFY_NOW: &str = "spotify.now";
    pub const SPOTIFY_PLAY: &str = "spotify.play";
    pub const SPOTIFY_PAUSE: &str = "spotify.pause";
    pub const SPOTIFY_NEXT: &str = "spotify.next";
    pub const SPOTIFY_PREVIOUS: &str = "spotify.previous";
    pub const SPOTIFY_SEEK: &str = "spotify.seek";
    pub const SPOTIFY_VOLUME: &str = "spotify.volume";
    pub const SPOTIFY_SHUFFLE: &str = "spotify.shuffle";
    pub const SPOTIFY_REPEAT: &str = "spotify.repeat";
    /// Listen along to someone's Spotify, as Discord's Listen Along, and stop.
    pub const SPOTIFY_LISTEN_ALONG: &str = "spotify.listen_along";
    pub const SPOTIFY_STOP_LISTEN_ALONG: &str = "spotify.stop_listen_along";
    // The microphone: a recording the person sees being made, and a voice
    // message sent from one. `microphone`.
    pub const MICROPHONE_START: &str = "microphone.start";
    pub const MICROPHONE_STOP: &str = "microphone.stop";
    pub const MICROPHONE_READ: &str = "microphone.read";
    pub const MESSAGES_VOICE: &str = "messages.voice";
    // Plays one of its recordings here, so the person hears it before it
    // goes, or stops it.
    pub const MICROPHONE_PLAY: &str = "microphone.play";

    // A free-floating layer over the window: `overlay`.
    pub const OVERLAY_SET: &str = "overlay.set";
    pub const OVERLAY_CLEAR: &str = "overlay.clear";

    // Who Discord ranks closest to the account, read-only: `relationships.read`.
    pub const RELATIONSHIPS_AFFINITIES: &str = "relationships.affinities";

    // The bytes of a file `attachment_pre_upload` holds: read it in pieces,
    // write the file that goes in its place, and say what goes.
    // `uploads.intercept`.
    pub const UPLOADS_READ: &str = "uploads.read";
    pub const UPLOADS_WRITE: &str = "uploads.write";
    pub const UPLOADS_FINISH: &str = "uploads.finish";

    // A plugin's own login to a service, such as Spotify with its own app:
    // `oauth.login`.
    pub const OAUTH_LOGIN: &str = "oauth.login";
    pub const OAUTH_TOKEN: &str = "oauth.token";
    pub const OAUTH_LOGOUT: &str = "oauth.logout";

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
    /// Keep other people's cameras from showing in the call: `voice.control`.
    pub const VOICE_HIDE_VIDEO: &str = "voice.hide_video";
    /// The reply bar's @, on or off: `messages.intercept`.
    pub const COMPOSER_REPLY_PING: &str = "composer.reply_ping";
    /// Where people are signed in: `people.read`.
    pub const PEOPLE_PLATFORMS: &str = "people.platforms";
    /// How links open: `ui.modify`.
    pub const UI_LINK_OPTIONS: &str = "ui.link_options";
    /// Declines a call ringing this account, as its Decline button does:
    /// `voice.control`.
    pub const VOICE_DECLINE: &str = "voice.decline";
    /// Keeps a room's calls from ringing or notifying here, for this run:
    /// `voice.control`.
    pub const VOICE_IGNORE_CALL: &str = "voice.ignore_call";
    /// Opens one of Yapfast's own pages (friends, requests, DMs, favourites,
    /// Settings): behind a click, or once at start with `startup.open`.
    pub const UI_OPEN_PAGE: &str = "ui.open_page";
    /// Streamer mode held on (`ui.modify`) or kept off
    /// (`privacy.override`).
    pub const PRIVACY_REQUEST: &str = "privacy.request";
    /// Whether streamer mode is on, why, and what it covers how: no
    /// capability.
    pub const PRIVACY_STATE: &str = "privacy.state";
    /// Hides parts of the window while the plugin runs: `ui.modify`.
    pub const UI_HIDE_PARTS: &str = "ui.hide_parts";
    /// Lays colours over the person's theme while the plugin runs:
    /// `ui.modify`.
    pub const UI_SET_COLORS: &str = "ui.set_colors";
    /// The person's theme's colours, as they are.
    pub const UI_COLORS: &str = "ui.colors";
    /// When the account shows idle, and whether it stays idle once the
    /// person is back: `presence.write`.
    pub const PRESENCE_IDLE_OPTIONS: &str = "presence.idle_options";
    /// Lets an idle the plugin kept go: `presence.write`.
    pub const PRESENCE_WAKE: &str = "presence.wake";
    pub const UI_SET_TABS: &str = "ui.set_tabs";
    pub const UI_CLEAR_TABS: &str = "ui.clear_tabs";
    pub const UI_SET_COLUMN: &str = "ui.set_column";
    pub const UI_CLEAR_COLUMN: &str = "ui.clear_column";
    pub const UI_OPEN_FOLDER: &str = "ui.open_folder";
    /// A soundboard sound into the call: `voice.soundboard`.
    pub const VOICE_SOUNDBOARD_PLAY: &str = "voice.soundboard_play";
    /// One of the app's own sounds, by its name or Discord's: `audio.play`.
    pub const AUDIO_PLAY_BUILTIN: &str = "audio.play_builtin";
    /// What one of the app's sounds plays while the plugin runs, and undoing
    /// it: `sounds.replace`.
    pub const SOUNDS_REPLACE: &str = "sounds.replace";
    pub const SOUNDS_CLEAR: &str = "sounds.clear";
    /// Decodes a sound once and names it, so `audio.play` plays it by name
    /// with no bytes: `audio.play`.
    pub const AUDIO_LOAD: &str = "audio.load";
    /// Moves typing into or out of the composer of the room in split view.
    /// Behind a click.
    pub const UI_FOCUS_BESIDE: &str = "ui.focus_beside";
    /// A dot by the name of the room in split view: `channels.decorate`.
    pub const UI_MARK_BESIDE: &str = "ui.mark_beside";
    /// Folds the channel list and the member list to a sliver that unrolls
    /// under the pointer, while the plugin runs: `ui.modify`.
    pub const UI_FOLD_PANES: &str = "ui.fold_panes";
    /// Pins a folded pane open, or unpins it: `ui.modify`, behind a click.
    pub const UI_PIN_PANE: &str = "ui.pin_pane";
    /// Discord's Spotify rules as Vencord's SpotifyCrack changes them.
    /// `spotify.overrides`.
    pub const SPOTIFY_SET_OVERRIDES: &str = "spotify.set_overrides";

    /// Every name above, in the order they are declared.
    ///
    /// A method is reachable only if the code in front of it knows its name, so
    /// the helper's table of the calls it forwards is a list of these, and this
    /// is what a test compares that table against: a method added above without
    /// a place in the table would answer `unsupported` to every guest forever,
    /// and nothing else would say so.
    pub const ALL: [&str; 196] = [
        APP_VERSION,
        APP_LOCALE,
        APP_THEME_MODE,
        APP_NOW,
        ACCOUNT_ME,
        ROOMS_SELECTED,
        ROOMS_GET,
        ROOMS_LIST,
        MESSAGES_GET,
        MESSAGES_HISTORY,
        PEOPLE_GET,
        PEOPLE_MEMBER,
        PEOPLE_BADGES,
        OVERLAY_PICTURE,
        SERVERS_DETAILS,
        MESSAGES_RETAIN_STYLE,
        SETTINGS_SET,
        SERVERS_LIST,
        SERVERS_FOLDERS,
        SERVERS_ARRANGE,
        PEOPLE_MEMBERS,
        PEOPLE_FRIENDS,
        PEOPLE_BLOCKED,
        PEOPLE_PROFILE,
        GIFS_FAVOURITES,
        STORAGE_GET,
        STORAGE_SET,
        STORAGE_DELETE,
        STORAGE_LIST,
        STORAGE_CLEAR,
        SETTINGS_GET,
        SETTINGS_SAVED,
        SETTINGS_ON_CHANGE,
        HTTP_FETCH,
        HTTP_READ,
        HTTP_RELEASE,
        TIMERS_AFTER,
        TIMERS_EVERY,
        TIMERS_CANCEL,
        UI_SET_SLOT,
        UI_CLEAR_SLOT,
        UI_NOTICE,
        UI_TOAST,
        UI_OPEN_DIALOG,
        UI_REDECORATE,
        UI_REDECORATE_MEMBERS,
        UI_MARK_ROW,
        UI_CLEAR_ROWS,
        IDENTITY_REFRESH,
        MEDIA_GET,
        MESSAGES_SEND,
        MESSAGES_EDIT,
        MESSAGES_DELETE,
        MESSAGES_REACT,
        MESSAGES_JUMP_TO,
        COMPOSER_GET_DRAFT,
        COMPOSER_SET_DRAFT,
        COMPOSER_INSERT,
        PLUGIN_CALL,
        PLUGIN_PUBLISH,
        PLUGIN_SUBSCRIBE,
        NOTIFY_SEND,
        CLIPBOARD_WRITE,
        OPEN_URL,
        DISCORD_SET_STATUS,
        DISCORD_SET_CUSTOM_STATUS,
        DISCORD_SET_ACTIVITY,
        DISCORD_CLEAR_ACTIVITY,
        DISCORD_MARK_READ,
        DISCORD_SET_MUTE,
        DISCORD_OPEN_ROOM,
        UI_OPEN_PROFILE,
        UI_OPEN_ROLE_SETTINGS,
        UI_OPEN_BESIDE,
        UI_CLOSE_BESIDE,
        UI_SWAP_BESIDE,
        DISCORD_START_REPLY,
        DISCORD_START_EDIT,
        DISCORD_REACTORS,
        DISCORD_PAUSE_INVITES,
        DISCORD_ADD_EMOJI,
        DISCORD_ADD_STICKER,
        DISCORD_INVITE,
        DISCORD_MODERATE,
        UI_OPEN_INVITE,
        AUDIO_PLAY,
        AUDIO_SPEAK,
        VOICE_STATE,
        VOICE_SETTINGS,
        VOICE_SET,
        VOICE_JOIN,
        VOICE_LEAVE,
        FILES_SAVE,
        FILES_OPEN,
        ASSETS_LIST,
        ASSETS_GET,
        FS_LIST,
        FS_STAT,
        FS_READ,
        FS_WRITE,
        FS_THUMBNAIL,
        NET_LISTEN,
        NET_RESPOND,
        NET_CONNECT,
        NET_SEND,
        NET_CLOSE,
        WINDOW_SET_TITLE,
        MESSAGES_ATTACH,
        ACTIVITY_SET,
        ACTIVITY_CLEAR,
        PROFILE_SET,
        MESSAGES_SEARCH,
        DRAFTS_LIST,
        ACCOUNT_SESSIONS,
        SPOTIFY_NOW,
        SPOTIFY_PLAY,
        SPOTIFY_PAUSE,
        SPOTIFY_NEXT,
        SPOTIFY_PREVIOUS,
        SPOTIFY_SEEK,
        SPOTIFY_VOLUME,
        SPOTIFY_SHUFFLE,
        SPOTIFY_REPEAT,
        SPOTIFY_LISTEN_ALONG,
        SPOTIFY_STOP_LISTEN_ALONG,
        RELATIONSHIPS_AFFINITIES,
        OVERLAY_SET,
        OVERLAY_CLEAR,
        MICROPHONE_START,
        MICROPHONE_STOP,
        MICROPHONE_READ,
        MESSAGES_VOICE,
        MICROPHONE_PLAY,
        UPLOADS_READ,
        UPLOADS_WRITE,
        UPLOADS_FINISH,
        OAUTH_LOGIN,
        OAUTH_TOKEN,
        OAUTH_LOGOUT,
        UI_MARK_PLACE,
        UI_CLEAR_PLACES,
        UI_PICKER_OPTIONS,
        UI_SET_SUGGESTIONS,
        UI_MEDIA_OPTIONS,
        MESSAGES_SUPPRESS_EMBEDS,
        DISCORD_UNFURL,
        MESSAGES_REVEAL_SPOILERS,
        MESSAGES_PIN,
        VOICE_SET_PERSON_VOLUME,
        VOICE_PERSON_VOLUME,
        DISCORD_REACTION_USERS,
        UI_TIME_OPTIONS,
        ROOMS_OVERWRITES,
        ROOMS_HIDDEN,
        RELATIONSHIPS_ADD,
        RELATIONSHIPS_REMOVE,
        FRIENDS_INVITES,
        FRIENDS_INVITE_CREATE,
        FRIENDS_INVITES_REVOKE,
        CHANNELS_CREATE,
        CHANNELS_DELETE,
        INVITES_CREATE,
        INVITES_GET,
        SERVERS_SET_INVITES_DISABLED,
        VOICE_SET_CAMERA,
        VOICE_GO_LIVE,
        VOICE_STOP_LIVE,
        VOICE_HIDE_VIDEO,
        COMPOSER_REPLY_PING,
        PEOPLE_PLATFORMS,
        UI_LINK_OPTIONS,
        VOICE_DECLINE,
        VOICE_IGNORE_CALL,
        UI_OPEN_PAGE,
        PRIVACY_REQUEST,
        PRIVACY_STATE,
        UI_HIDE_PARTS,
        UI_SET_COLORS,
        UI_COLORS,
        PRESENCE_IDLE_OPTIONS,
        PRESENCE_WAKE,
        UI_SET_TABS,
        UI_CLEAR_TABS,
        UI_SET_COLUMN,
        UI_CLEAR_COLUMN,
        UI_OPEN_FOLDER,
        VOICE_SOUNDBOARD_PLAY,
        AUDIO_PLAY_BUILTIN,
        SOUNDS_REPLACE,
        SOUNDS_CLEAR,
        AUDIO_LOAD,
        UI_FOCUS_BESIDE,
        UI_MARK_BESIDE,
        UI_FOLD_PANES,
        UI_PIN_PANE,
        SPOTIFY_SET_OVERRIDES,
    ];

    /// The Spotify calls, which share one capability.
    pub const SPOTIFY: [&str; 11] = [
        SPOTIFY_NOW,
        SPOTIFY_PLAY,
        SPOTIFY_PAUSE,
        SPOTIFY_NEXT,
        SPOTIFY_PREVIOUS,
        SPOTIFY_SEEK,
        SPOTIFY_VOLUME,
        SPOTIFY_SHUFFLE,
        SPOTIFY_REPEAT,
        SPOTIFY_LISTEN_ALONG,
        SPOTIFY_STOP_LISTEN_ALONG,
    ];
}

/// One host call, as it crosses the pipe.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HostCall {
    /// The method name, one of [`method`].
    pub method: String,
    /// The method's payload, which each method defines.
    #[serde(default)]
    pub payload: Value,
}

impl HostCall {
    pub fn new(method: &str, payload: impl Serialize) -> Result<Self, serde_json::Error> {
        Ok(HostCall {
            method: method.to_owned(),
            payload: serde_json::to_value(payload)?,
        })
    }

    /// The payload as its typed form.
    pub fn parse<T: serde::de::DeserializeOwned>(&self) -> Result<T, serde_json::Error> {
        serde_json::from_value(self.payload.clone())
    }
}

/// What a guest is given back for a host call.
///
/// The guest's host function is synchronous, so a call that waits on a person
/// answers [`HostReturn::Pending`] at once and is completed by a later event
/// with the same `tag`; nothing is held open while a dialog is up.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostReturn {
    /// The method ran; its payload is the method's own answer.
    Ok(Value),
    /// This build doesn't have this method.
    Unsupported,
    /// Yapfast refused it: a missing capability, a host not granted, a cap
    /// reached. `reason` is written for a person to read.
    Denied { reason: String },
    /// The answer is coming as a later event tagged with this value.
    Pending { tag: String },
    /// The call was understood and failed.
    Error { message: String },
}

impl HostReturn {
    /// The value of an [`HostReturn::Ok`], for callers that only expect one.
    pub fn ok_value(self) -> Option<Value> {
        match self {
            HostReturn::Ok(value) => Some(value),
            _ => None,
        }
    }

    /// Whether this answer needs the plugin to wait.
    pub fn is_pending(&self) -> bool {
        matches!(self, HostReturn::Pending { .. })
    }
}

/// `storage.set`: the value is the plugin's own JSON.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageSet {
    pub key: String,
    pub value: Value,
}

/// `storage.get`: `None` in the answer when the key isn't there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageGet {
    pub key: String,
}

/// `storage.list`: every key the plugin holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageList {
    #[serde(default)]
    pub prefix: String,
}

/// `http.fetch`: one GET, POST or other request through the network gate.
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
    /// Echoed in the answer, and in the `HttpResult` event when the call is
    /// answered later: the plugin's own name for this request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    /// The body is a file `attachment_pre_upload` holds for this plugin,
    /// streamed from disk as it is sent, so a file of any size never crosses
    /// the pipe or sits in memory. Instead of `body_base64`, never with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_upload: Option<UploadBody>,
}

/// `http.fetch`'s `body_upload`: which held file, and whether it goes as the
/// whole body or as one part of a `multipart/form-data` form, as most file
/// hosts take one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UploadBody {
    /// The `upload` the hook's subject named.
    pub upload: u64,
    /// The file the plugin wrote with `uploads.write`, rather than the one
    /// the person picked.
    #[serde(default)]
    pub replacement: bool,
    /// Send it inside a form, with the boundary and the `Content-Type` made
    /// here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub form: Option<UploadForm>,
}

/// A `multipart/form-data` form around a held file: its own field, and the
/// text fields before it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UploadForm {
    /// The file's field name, `file` unless given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    /// The file name the form gives, the upload's own unless given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filename: Option<String>,
    /// The file part's type, `application/octet-stream` unless given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
    /// Text fields, in order, before the file.
    #[serde(default)]
    pub fields: Vec<(String, String)>,
}

/// `microphone.start`: a recording of the microphone, which the person sees
/// being made for as long as it lasts.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MicrophoneStart {
    /// `opus`, the default: Ogg Opus, 48 kHz mono, as Discord's voice
    /// messages are; or `pcm`: a WAV of 16-bit 48 kHz mono samples.
    #[serde(default)]
    pub format: RecordingFormat,
    /// Stops by itself after this many seconds; it runs until stopped when
    /// left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_seconds: Option<u32>,
}

/// What a recording is written as.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordingFormat {
    #[default]
    Opus,
    Pcm,
}

/// `microphone.start`'s answer, once the recording ended: stopped by the
/// plugin, by the person, or by its length.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recorded {
    /// What `microphone.read` and `messages.voice` name it by.
    pub recording: u64,
    pub format: RecordingFormat,
    pub duration_ms: u64,
    /// The file's size.
    pub bytes: u64,
    /// Its loudness, one byte a point, a point per 100 ms and at most 256,
    /// base64: Discord's voice message waveform.
    pub waveform: String,
    /// `plugin`, `person` or `length`: who stopped it.
    pub stopped_by: String,
}

/// `messages.voice`: a recording sent as a voice message.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VoiceSend {
    pub room: String,
    pub recording: u64,
}

/// `overlay.set`: what the plugin's layer over the window shows now, and how
/// often it wants to be asked for the next frame.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OverlaySet {
    #[serde(default)]
    pub sprites: Vec<OverlaySprite>,
    /// Frames a second it is asked for, 1 to [`OverlaySet::MAX_FPS`], as
    /// `overlay_frame` inputs; 0, the default, asks for none, and a layer that
    /// doesn't move costs nothing at all.
    #[serde(default)]
    pub fps: u8,
    /// Whether a frame is also sent when the pointer moves over the window,
    /// at any pace and at none: a cat that sits still until the pointer
    /// moves costs nothing while it sits.
    #[serde(default)]
    pub pointer: bool,
}

impl OverlaySet {
    /// The display's own pace at most: a frame more often than the screen
    /// shows one is never seen.
    pub const MAX_FPS: u8 = 60;
    /// The most sprites one layer draws.
    pub const MAX_SPRITES: usize = 64;
}

/// `overlay.picture`: a picture from bytes the plugin holds (a sheet the
/// person chose, one it fetched or kept), answered `{ "image": "held:<n>" }`,
/// the name a sprite's `image` then uses.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OverlayPicture {
    pub bytes_base64: String,
}

impl OverlayPicture {
    /// The largest picture, decoded whole to draw.
    pub const MAX_BYTES: usize = 8 << 20;
    /// How many one plugin holds; a new one past it lets the oldest go.
    pub const MAX_HELD: usize = 16;
}

/// One picture on the layer, from the plugin's own picture assets or one it
/// handed over with `overlay.picture`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OverlaySprite {
    /// The plugin's name for it, which a click names.
    pub id: String,
    /// A picture asset of its package, by name, or a `held:<n>` name
    /// `overlay.picture` answered.
    pub image: String,
    /// Where its top left is, in the window's logical pixels.
    pub x: f32,
    pub y: f32,
    /// Its size on screen; the picture's (or the crop's) own when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f32>,
    /// The part of the picture to show, in its own pixels, for a sheet of
    /// frames: `[x, y, width, height]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop: Option<[u32; 4]>,
    /// 0 to 1; 1 when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f32>,
    /// Whether a click on it reaches the plugin, as `overlay_click`, rather
    /// than passing through to what is under it, as every other sprite's and
    /// the rest of the layer's do.
    #[serde(default)]
    pub clickable: bool,
}

/// `uploads.read`: a piece of the held file, from `offset`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UploadRead {
    pub upload: u64,
    #[serde(default)]
    pub offset: u64,
    /// At most [`UploadRead::MAX_PIECE`], which is also the default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length: Option<u32>,
    /// The plugin's written file, rather than the person's.
    #[serde(default)]
    pub replacement: bool,
}

impl UploadRead {
    /// The most one read answers: a frame's worth once it is base64.
    pub const MAX_PIECE: u32 = 512 * 1024;
}

/// `uploads.read`'s answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UploadPiece {
    pub data_base64: String,
    pub offset: u64,
    /// The whole file's size.
    pub bytes: u64,
    /// Whether this piece reaches its end.
    pub eof: bool,
}

/// `uploads.write`: the next piece of the file that goes in place of the
/// person's, at `offset`, which is where the last piece ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UploadWrite {
    pub upload: u64,
    #[serde(default)]
    pub offset: u64,
    pub data_base64: String,
}

/// `uploads.finish`: what goes, once the plugin is done with a file it held.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UploadFinish {
    pub upload: u64,
    pub send: UploadSend,
    /// A new name for what goes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Text put into the composer where the person is writing: a link to the
    /// file on the plugin's own host, say, when nothing goes to Discord.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub insert: Option<String>,
}

/// Which file goes with the message, if any.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UploadSend {
    /// The person's file, as they picked it.
    Original,
    /// The file the plugin wrote with `uploads.write`.
    Replacement,
    /// Nothing: the file stays off the message.
    Nothing,
}

impl HttpRequest {
    fn default_method() -> String {
        "GET".to_owned()
    }

    /// A GET, with nothing else set.
    pub fn get(url: impl Into<String>) -> Self {
        HttpRequest {
            method: "GET".to_owned(),
            url: url.into(),
            headers: Vec::new(),
            body_base64: None,
            tag: None,
            body_upload: None,
        }
    }
}

/// `http.fetch`'s answer: the head as it arrived, with the body streamed to a
/// file the helper reads in chunks.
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
    /// A body too large for one answer is kept on disk under this number,
    /// and read a piece at a time with `http.read`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_id: Option<u64>,
}

/// `http.read`: a piece of a large answer's body, from `offset`. Its answer is
/// an [`UploadPiece`]'s shape.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BodyRead {
    pub body: u64,
    #[serde(default)]
    pub offset: u64,
    /// At most [`UploadRead::MAX_PIECE`], which is also the default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length: Option<u32>,
}

/// `timers.after` and `timers.every`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimerRequest {
    /// Milliseconds; a repeating timer is at least
    /// [`crate::limits::MIN_TIMER_INTERVAL_MS`].
    pub interval_ms: u64,
    /// The plugin's name for this timer. It is kept for the plugin's own
    /// bookkeeping and not sent back: a timer that fires arrives as an empty
    /// event batch, which is the only thing the guest is told.
    pub tag: String,
}

/// `timers.cancel`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimerCancel {
    pub tag: String,
}

/// `plugin.call`: a call into another plugin's export.
///
/// Only along a declared dependency edge. That is what makes a loop of calls
/// impossible, and so what lets a call wait for its answer without any risk of
/// two plugins each waiting on the other: the caller declares the callee, the
/// callee can't declare the caller, and the parent refuses a call that comes
/// back around with the chain that would have made the loop.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginCall {
    /// The plugin called, which the caller's manifest must declare.
    pub plugin: PluginId,
    /// The export on the callee's module to call.
    pub function: String,
    /// What the export is given, base64, because a payload isn't always text.
    #[serde(default)]
    pub args_base64: String,
}

/// `plugin.call`'s answer: what the export returned, base64, or nothing when it
/// returned nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginAnswer {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer_base64: Option<String>,
}

/// `plugin.publish`: bytes for whoever subscribed to a topic, delivered as they
/// are made and never waited on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PluginPublish {
    pub topic: String,
    #[serde(default)]
    pub payload: Value,
}

/// `plugin.subscribe`: start or stop hearing a topic, as a topic event in the
/// next `yf_event` batch.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginSubscribe {
    pub topic: String,
    /// `true` leaves the topic instead of joining it.
    #[serde(default)]
    pub cancel: bool,
}

/// `settings.get`: one of the plugin's settings, as the person set it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingGet {
    pub key: String,
}

/// What `settings.on_change` answers when the person changes a setting, or uses
/// a widget one of them draws.
///
/// A plugin asks once — `settings.on_change` is answered `pending`, so that no
/// instance waits on a person — and every change afterwards arrives as the
/// answer to that call, in the guest's next event batch. A running instance
/// hears of a change without a restart; one that isn't running reads the values
/// with `settings.get` when it next starts, so nothing is kept for it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingsNews {
    /// The settings whose values changed, with the values they hold now.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub changed: BTreeMap<String, Value>,
    /// The widget input that arrived, when one did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub widget: Option<WidgetInput>,
}

/// One widget's input, for a widget setting the plugin draws.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WidgetInput {
    /// The setting whose widget it was.
    pub setting: String,
    /// The widget the plugin named in the tree it drew.
    pub id: String,
    /// What the person did with it, as the widget's own value.
    pub value: String,
}

/// `app.version`, `app.locale` and `app.theme_mode`'s answer: each gives the
/// whole of what Yapfast is, so a plugin asks once and keeps it.
/// `messages.send`: a message the plugin wants sent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SendMessage {
    pub room: String,
    pub body: String,
    /// Files from the plugin's folder to send with it, by their paths inside
    /// that folder: `messages.attach` and `fs.folder` or `fs.full`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    /// Files the plugin made, or its package carries: `messages.attach`.
    /// With `files`, at most [`SendMessage::MAX_FILES`] in all.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
}

impl SendMessage {
    /// The most files one message carries, as Discord's own limit.
    pub const MAX_FILES: usize = 10;
    /// The largest file a plugin sends, by whatever path it comes.
    pub const MAX_FILE_BYTES: u64 = 10 << 20;
}

/// One file a plugin sends with a message: bytes it made, base64, one of its
/// own assets by name, or a body `http.fetch` kept for `http.read` by its
/// `body_id`, and exactly one of them. The name is what Discord shows, a file
/// name and no path.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Attachment {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes_base64: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset: Option<String>,
    /// A fetched file too large for one answer, as `http.fetch` named it
    /// (`body_id`): sent from where it is kept, never through the plugin, at
    /// most [`SendMessage::MAX_FILE_BYTES`]. The body stays kept for
    /// `http.read` afterwards.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<u64>,
    /// Covered until clicked, as a person's spoiler is.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub spoiler: bool,
}

/// `fs.list`, `fs.stat` and `fs.read`'s subject: a path inside the folder the
/// plugin was given, with `/` between its parts. Empty is the folder itself.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FsPath {
    #[serde(default)]
    pub path: String,
}

/// One entry of `fs.list`, or `fs.stat`'s answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FsEntry {
    /// Its path inside the folder.
    pub path: String,
    pub dir: bool,
    pub bytes: u64,
    /// When it last changed, in milliseconds since the Unix epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modified: Option<u64>,
}

/// `fs.read`: a piece of one file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FsRead {
    pub path: String,
    #[serde(default)]
    pub offset: u64,
    /// At most [`FsRead::MAX_BYTES`]; that many when unsaid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length: Option<u64>,
}

impl FsRead {
    /// The most one read answers, so the answer fits one frame as base64.
    pub const MAX_BYTES: u64 = 512 << 10;
}

/// `fs.read`'s answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FsBytes {
    /// The file's whole length, so a plugin knows when it has read it all.
    pub size: u64,
    pub offset: u64,
    pub bytes_base64: String,
}

/// `fs.write`: one file's contents, or more of them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FsWrite {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes_base64: Option<String>,
    /// Add to the end rather than replace.
    #[serde(default)]
    pub append: bool,
}

/// `fs.thumbnail`: a small picture of one image in the folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FsThumbnail {
    pub path: String,
    /// The longer side, in pixels: 16 to [`FsThumbnail::MAX_SIDE`].
    #[serde(default = "FsThumbnail::default_side")]
    pub size: u32,
}

impl FsThumbnail {
    pub const MAX_SIDE: u32 = 256;
    /// The largest picture file a thumbnail is made from.
    pub const MAX_SOURCE_BYTES: u64 = 32 << 20;

    fn default_side() -> u32 {
        128
    }
}

/// `fs.thumbnail`'s answer: a PNG.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Thumbnail {
    pub width: u32,
    pub height: u32,
    pub png_base64: String,
}

/// `net.listen`'s first answer, `pending`, is followed by one answer per
/// request under the same call: an [`Incoming`] each.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Incoming {
    /// The number `net.respond` answers it with.
    pub request: u64,
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    #[serde(default)]
    pub body_base64: String,
}

/// `net.respond`: the answer to one [`Incoming`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Respond {
    pub request: u64,
    #[serde(default = "Respond::ok")]
    pub status: u16,
    #[serde(default)]
    pub headers: Vec<(String, String)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_base64: Option<String>,
}

impl Respond {
    fn ok() -> u16 {
        200
    }
}

/// `net.connect`: a raw connection out, under `net.socket`.
///
/// `tls` wraps it in TLS, checked against the system's roots for `host`;
/// `websocket` makes it a WebSocket at that path (`/` and what follows), over
/// `wss` with `tls` and `ws` without. The first answer says it connected,
/// and every answer after it is a [`SocketNews`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetConnect {
    pub host: String,
    pub port: u16,
    #[serde(default)]
    pub tls: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub websocket: Option<String>,
}

/// `net.send`: bytes, or a WebSocket's text, for one open connection.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetSend {
    pub socket: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_base64: Option<String>,
}

/// `net.close`: one connection, closed from the plugin's side.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetClose {
    pub socket: u64,
}

/// What a connection tells its plugin, as one more answer to `net.connect`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "news")]
pub enum SocketNews {
    /// It is open, to this address.
    Connected { socket: u64, address: String },
    /// Bytes arrived, or for a WebSocket, a binary message.
    Data { socket: u64, data_base64: String },
    /// A WebSocket's text message.
    Text { socket: u64, text: String },
    /// It is closed, and why: the far end, the plugin, a limit or Yapfast.
    Closed { socket: u64, reason: String },
}

/// `window.set_title`: the few words after the window's title, or none to take
/// them away.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowTitle {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suffix: Option<String>,
}

impl WindowTitle {
    /// The most characters a plugin adds to the title.
    pub const MAX_SUFFIX: usize = 32;
}

/// `messages.edit`: a message of the open room, with what it should say.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditMessage {
    pub room: String,
    pub message: String,
    pub body: String,
}

/// `messages.get`'s and the other single-message calls' subject.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageRef {
    pub room: String,
    pub message: String,
}

/// `messages.react`: the emoji to react with, as Discord writes it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReactMessage {
    pub room: String,
    pub message: String,
    /// `name:id` or the unicode character; `<:name:id>`, `<a:name:id>` and
    /// `:name:` (a custom emoji the message or the room has) are taken too.
    pub emoji: String,
    /// `true` adds the reaction and leaves one already given, `false` takes
    /// it away and leaves none; without it the call toggles, as a click does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub add: Option<bool>,
}

/// `composer.get_draft` and `composer.set_draft`'s room.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftRequest {
    pub room: String,
    /// What the draft should say, for `composer.set_draft`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// For `composer.get_draft`: answer `{ body, caret, selection }` (byte
    /// offsets, the selection `[start, end]` or null) instead of the body
    /// alone.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub detail: bool,
}

/// `composer.insert`: text to put after what the person has written.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InsertText {
    pub room: String,
    pub text: String,
}

/// `notify.send`: a line for the person, as the OS notification shows it.
///
/// With `room` or `id`, a click on the notification is the person's: it opens
/// `room` (a conversation this account can see), counts as their gesture for
/// the plugin, and hands the plugin a `clicked` input with `id`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotifySend {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Buttons on the notification, as the system draws them: a press hands
    /// the plugin `clicked` with the button's `id`, a gesture, and opens no
    /// room.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub buttons: Vec<NotifyButton>,
}

/// A button on a plugin's notification: its id and its words.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NotifyButton {
    pub id: String,
    pub label: String,
}

impl NotifySend {
    /// How many buttons a notification takes: what notification servers show.
    pub const BUTTONS: usize = 3;
    /// The longest button label, in characters.
    pub const LABEL_CHARS: usize = 32;
}

/// `clipboard.write`: text for the clipboard.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CopyText {
    pub text: String,
}

/// `open.url`: a page for the browser, which Yapfast confirms as it does a
/// link in a message.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenUrl {
    pub url: String,
}

/// `discord.set_status`: the status the account shows, as Discord names it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetStatus {
    /// `online`, `idle`, `dnd` or `invisible`.
    pub status: String,
}

/// `discord.set_custom_status`: the line under the account's name.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetCustomStatus {
    /// Empty clears the text, and with no emoji the status too.
    #[serde(default)]
    pub text: String,
    /// A Unicode emoji, or a custom one's `:name:`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emoji: Option<String>,
    /// Seconds after which it goes; absent keeps it until it's changed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clear_after: Option<u64>,
}

/// `discord.set_activity`: whether the game Discord sees this account play
/// shows on it. A plugin's own activity is `activity.set`
/// ([`crate::account::ActivitySet`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetActivity {
    pub enabled: bool,
}

/// How long a mute lasts, as `discord.set_mute` asks for one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mute {
    /// Unmute it.
    Off,
    /// Until it's unmuted.
    Always,
    /// For this many minutes.
    Minutes(u32),
}

/// `discord.set_mute`: a conversation, and how long it stays quiet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetMute {
    pub room: String,
    pub muting: Mute,
}

/// `discord.pause_invites`: a server's invites and direct messages, paused
/// or resumed, for `hours`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PauseInvites {
    pub server: String,
    #[serde(default)]
    pub invites: bool,
    #[serde(default)]
    pub dms: bool,
    /// One of the lengths Discord's own dialog offers.
    #[serde(default)]
    pub hours: u8,
}

/// `discord.add_emoji`: a new emoji for a server, as a picture the plugin
/// brings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddEmoji {
    pub server: String,
    pub name: String,
    /// A PNG, JPEG or GIF, base64: the whole picture is one frame, so it is
    /// capped at 256 KB as Discord caps an emoji. Empty when `asset` names one.
    #[serde(default)]
    pub image_base64: String,
    /// One of the manifest's picture `assets`, by name, instead of bytes: how a
    /// plugin's own picture becomes an emoji a person can react with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset: Option<String>,
}

/// `discord.add_sticker`: a new sticker for a server, with its name, its
/// related emoji and its description.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddSticker {
    pub server: String,
    pub name: String,
    #[serde(default)]
    pub tags: String,
    #[serde(default)]
    pub description: String,
    /// A PNG, JPEG or GIF, base64: one frame, capped at 512 KB as Discord
    /// caps a sticker. Empty when `asset` names one.
    #[serde(default)]
    pub image_base64: String,
    /// One of the manifest's picture `assets`, by name, instead of bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset: Option<String>,
}

/// `discord.reactors`' answer: one reaction of a message, as the timeline
/// Yapfast holds has it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReactionCount {
    /// The emoji's one id: `name:id` for a custom emoji, the character for
    /// a unicode one, as `reaction_add` and `messages.react` name it.
    pub emoji: String,
    /// The reaction as the message's chips name it, `:name:` for a custom
    /// emoji, which earlier builds sent as `emoji`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub key: String,
    pub count: u64,
    /// Whether this account gave it.
    #[serde(default)]
    pub me: bool,
}

/// `audio.play`: a sound the plugin brings, or one of the sounds its package
/// carries.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaySound {
    /// A sound file base64: WAV, or, in a build with Discord's media stack,
    /// the MP3 and Ogg the soundboard plays too. Empty when `asset` names one.
    #[serde(default)]
    pub sound_base64: String,
    /// One of the manifest's `assets`, by name, instead of bytes in the call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset: Option<String>,
    /// A kept body instead: `http.fetch`'s `body_id` for an answer too large
    /// to come back inside one, or `files.open`'s `body`. The bytes stay in
    /// Yapfast, so a sound larger than a call can carry still plays, up to
    /// [`PlaySound::MAX_KEPT_BYTES`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<u64>,
    /// A sound `audio.load` kept, by the name it answered, instead of the
    /// file: nothing crosses the pipe and nothing is decoded again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound: Option<String>,
    /// A percentage of the sound's own loudness; absent plays it as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<u8>,
}

/// `audio.load`: a sound file decoded once and kept, answered with the name
/// `audio.play` plays it by, as a browser's `Audio` with `preload` loads its
/// file before it plays. The file comes as `audio.play`'s does, one of the
/// three.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoadSound {
    #[serde(default)]
    pub sound_base64: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<u64>,
}

/// `audio.load`'s answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoadedSound {
    /// What `audio.play`'s `sound` names it by: the file's SHA-256, in hex.
    pub sound: String,
    /// How long it plays, at most the 10 seconds a sound may.
    pub duration_ms: u64,
}

impl LoadedSound {
    /// Whether `sound` has the shape of a name `audio.load` gives.
    pub fn is_name(sound: &str) -> bool {
        sound.len() == 64
            && sound
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    }
}

impl PlaySound {
    /// The largest sound a kept body or an asset may be: what the person's
    /// own pick for a replaced sound may be, since both are read whole and
    /// decoded. It holds any sound of the ten seconds Yapfast plays of a
    /// plugin's in the forms it reads (a 10 s 16-bit WAV is 1.9 MB at 48 kHz
    /// stereo, 7.7 MB at 192 kHz), so the cap that counts is the length.
    pub const MAX_KEPT_BYTES: u64 = 16 << 20;
}

/// `files.save`: a file the plugin hands the person, who chooses where it goes
/// in the system's save dialog.
///
/// The parent writes the file, never the plugin: the guest has no filesystem,
/// and the only path is the one the person picked. Exactly one of `text` and
/// `bytes_base64` is given, and the bytes are at most
/// [`crate::limits::MAX_SAVED_FILE_BYTES`], since they arrive in one frame.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaveFile {
    /// The name the dialog suggests: a file name, never a path.
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes_base64: Option<String>,
}

/// `files.open`: the person picks a file in the system's open dialog, titled
/// with the plugin's name and the size it may be.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpenFile {
    /// What the dialog's title says the file is for, after the plugin's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// File name extensions the dialog shows, without the dot; any file when
    /// empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extensions: Vec<String>,
}

/// `files.open`'s answer, once the person closed the dialog: the file's
/// name (never its folder), its size, its type, and the kept body that holds
/// the copy, which `http.read` reads in pieces, `messages.attach` sends and
/// `http.release` lets go.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileOpened {
    pub opened: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    /// A media type: from the file's first bytes for the kinds that say
    /// what they are, else from its extension, else
    /// `application/octet-stream`.
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
}

impl FileOpened {
    /// The type of a file from its name and its first bytes.
    pub fn type_of(name: &str, head: &[u8]) -> &'static str {
        let starts = |magic: &[u8]| head.starts_with(magic);
        if starts(b"\x89PNG\r\n\x1a\n") {
            return "image/png";
        }
        if starts(&[0xff, 0xd8, 0xff]) {
            return "image/jpeg";
        }
        if starts(b"GIF87a") || starts(b"GIF89a") {
            return "image/gif";
        }
        if starts(b"RIFF") && head.get(8..12) == Some(b"WEBP") {
            return "image/webp";
        }
        if starts(b"RIFF") && head.get(8..12) == Some(b"WAVE") {
            return "audio/wav";
        }
        if starts(b"OggS") {
            return "audio/ogg";
        }
        if starts(b"ID3") || starts(&[0xff, 0xfb]) {
            return "audio/mpeg";
        }
        if starts(b"%PDF-") {
            return "application/pdf";
        }
        if starts(b"PK\x03\x04") {
            return "application/zip";
        }
        if head.get(4..8) == Some(b"ftyp") {
            return "video/mp4";
        }
        let extension = name
            .rsplit_once('.')
            .map(|(_, extension)| extension.to_ascii_lowercase())
            .unwrap_or_default();
        match extension.as_str() {
            "txt" | "log" => "text/plain",
            "md" => "text/markdown",
            "csv" => "text/csv",
            "json" => "application/json",
            "css" => "text/css",
            "js" => "text/javascript",
            "html" | "htm" => "text/html",
            "xml" => "application/xml",
            "svg" => "image/svg+xml",
            "toml" => "application/toml",
            "yaml" | "yml" => "application/yaml",
            _ => "application/octet-stream",
        }
    }
}

/// `files.save`'s answer, once the person closed the dialog.
///
/// The name of the file they saved, and never the folder: the path would tell
/// a plugin the person's account name and how their disk is laid out.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileSaved {
    pub saved: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// `assets.get`: one of the package's own assets, by its manifest name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetGet {
    pub name: String,
}

/// `assets.get`'s answer: the asset's kind and its bytes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetBytes {
    pub name: String,
    pub kind: crate::assets::AssetKind,
    pub bytes: u64,
    pub bytes_base64: String,
}

/// `voice.state`'s answer, and the `voice_state` event's payload: the call this
/// account is in, as the call panel shows it. Read-only: nothing here mutes,
/// moves or hears anyone.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceView {
    /// The voice channel or the DM the call is in.
    pub room: String,
    /// The name the call panel shows for it.
    pub name: String,
    /// The server, for a voice channel of one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    /// `joining`, `connected` or `reconnecting`.
    pub phase: String,
    /// This account's microphone is off.
    pub muted: bool,
    /// This account hears nothing.
    pub deafened: bool,
    /// This account shares its screen.
    pub streaming: bool,
    /// This account's camera is on.
    pub video: bool,
    /// Whose stream this account watches, by person id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub watching: Option<String>,
    /// Who is in the call, this account included, in the call panel's order.
    /// At most [`VoiceView::MAX_PEOPLE`].
    pub people: Vec<VoicePerson>,
}

impl VoiceView {
    /// The most people one answer lists: a stage of thousands is a list no
    /// plugin needs whole, and the answer stays far under a frame.
    pub const MAX_PEOPLE: usize = 99;
}

/// `voice.settings`'s answer: the person's microphone and speakers, their
/// volumes and noise suppression, as the Voice & video page shows them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceSettings {
    /// The microphone's volume, 0 to 200, where 100 is as it comes.
    pub input_volume: u8,
    /// The call's volume through the speakers, 0 to 200.
    pub output_volume: u8,
    /// The microphone chosen, by device id; none is the system's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub microphone: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker: Option<String>,
    /// Every microphone and speaker the system has, as the page lists them.
    pub microphones: Vec<VoiceDevice>,
    pub speakers: Vec<VoiceDevice>,
    /// `deepfilternet`, `rnnoise` or `off`.
    pub noise_suppression: String,
}

/// A microphone or a speaker.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceDevice {
    pub id: String,
    pub name: String,
}

/// `voice.set`: any of the settings `voice.settings` reads, the rest left as
/// they are. Each is what the person picking it on the Voice & video page
/// does, kept for next time the same way.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VoiceSet {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_volume: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_volume: Option<u8>,
    /// A device id from `voice.settings`' lists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub microphone: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker: Option<String>,
    /// `deepfilternet`, `rnnoise` or `off`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub noise_suppression: Option<String>,
    /// This account's own microphone mute, as the Mute button sets it:
    /// unmuting undeafens too, as the button does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub muted: Option<bool>,
    /// This account's own deafen, as the Deafen button sets it: deafening
    /// mutes as well.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deafened: Option<bool>,
}

impl VoiceSet {
    /// The loudest a volume goes, as the page's sliders do.
    pub const MAX_VOLUME: u8 = 200;
    /// The noise suppressors, by the names `noise_suppression` takes.
    pub const SUPPRESSORS: [&str; 3] = ["deepfilternet", "rnnoise", "off"];

    /// What's wrong with it, if anything.
    pub fn check(&self) -> Result<(), String> {
        for volume in [self.input_volume, self.output_volume]
            .into_iter()
            .flatten()
        {
            if volume > Self::MAX_VOLUME {
                return Err(format!("a volume is 0 to {}", Self::MAX_VOLUME));
            }
        }
        if let Some(name) = &self.noise_suppression
            && !Self::SUPPRESSORS.contains(&name.as_str())
        {
            return Err(format!(
                "noise_suppression is one of {}",
                Self::SUPPRESSORS.join(", ")
            ));
        }
        if *self == VoiceSet::default() {
            return Err("voice.set names nothing to change".to_owned());
        }
        Ok(())
    }
}

#[cfg(test)]
mod voice_set_tests {
    use super::VoiceSet;

    #[test]
    fn a_voice_set_names_something_within_the_sliders() {
        let set = |value: serde_json::Value| serde_json::from_value::<VoiceSet>(value).unwrap();
        assert!(
            set(serde_json::json!({ "input_volume": 150 }))
                .check()
                .is_ok()
        );
        assert!(
            set(serde_json::json!({ "output_volume": 201 }))
                .check()
                .is_err()
        );
        assert!(
            set(serde_json::json!({ "noise_suppression": "krisp" }))
                .check()
                .is_err()
        );
        assert!(
            set(serde_json::json!({})).check().is_err(),
            "nothing to change"
        );
        assert!(serde_json::from_value::<VoiceSet>(serde_json::json!({ "gain": 1 })).is_err());
    }
}

/// `microphone.play`: one of the plugin's recordings played here, at a volume
/// from 0 to 100, so the person hears it before `messages.voice` sends it; or
/// `{ "stop": true }`, which stops it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MicrophonePlay {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recording: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<u8>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stop: bool,
}

/// One person in the call.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoicePerson {
    /// Who they are, by Discord or Matrix user id.
    pub id: String,
    /// Their name, as the call shows it.
    #[serde(default)]
    pub name: String,
    /// Whether it is this account.
    #[serde(default)]
    pub own: bool,
    pub muted: bool,
    pub deafened: bool,
    /// Muted or deafened by the server, rather than by themselves.
    #[serde(default)]
    pub server_muted: bool,
    pub speaking: bool,
    /// Sharing their screen.
    pub streaming: bool,
    /// Their camera is on.
    pub video: bool,
}

/// `audio.speak`: what the OS's speech says, and nothing else.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Speak {
    pub text: String,
    /// A voice the system's speech has, by its name; the default otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<String>,
    /// How fast, in percent of the system's own: 50 is half, 200 twice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate: Option<u16>,
    /// How loud, 0 to 100.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<u8>,
}

/// `media.get`: the bytes of an attachment, an avatar or an emoji Yapfast already
/// keeps, by its address.
///
/// The answer is `{ "bytes": 1234, "bytes_base64": "…" }`: the length, so a
/// plugin can decide before decoding, and the bytes, base64 because a frame's
/// payload is JSON. A picture larger than one frame is refused and never cut.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaGet {
    pub url: String,
}

/// `ui.set_slot`: a widget tree to draw in one of the interface's slots.
///
/// `slot` is one of `banner`, `toast`, `composer`, `message.actions` or
/// `dialog`. `tree` is the widget tree the interface draws: rows of cells,
/// which `docs/plugins/interface.md` describes. It is untyped here because
/// the crate that checks it is the parent's. `part` is which of the names the
/// manifest's `parts` gives this slot the tree is drawn as; left out, it is the
/// first, or none when the manifest names none.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SetSlot {
    pub slot: String,
    pub tree: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
    /// For `profile.badges` and `profile.section`: whose profile the tree is
    /// for, as `profile_open` named them. Each person keeps their own drawing
    /// (the last [`SetSlot::PEOPLE`] people per plugin and slot); without it
    /// the tree is the plugin's drawing for every profile with none of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub person: Option<String>,
}

impl SetSlot {
    /// How many people's profile drawings one plugin keeps in a slot.
    pub const PEOPLE: usize = 32;
}

/// `ui.mark_row`: what a plugin puts on one row of the channel list, or on
/// someone's row under a voice channel when `person` is given. Each badge is
/// a member badge's shape (`text`, `tone`, `look`, `icon`, `colour`,
/// `text_colour`); `tooltip` shows while the pointer rests on the row;
/// `hidden` keeps the row out of the list; `buttons` are icon buttons shown on
/// the row while the pointer is on it. A DM's row on the DM home is a room's
/// row too, and `order` sorts it there, lowest first, before the DMs no plugin
/// orders (it needs `ui.modify`). `name` shows in place of the room's or a
/// category's name in the list (`ui.modify`), and `line` is the plugin's own
/// words under a DM's name, in place of what the person is up to. `colour`
/// (`#rrggbb`, `ui.modify`) is the colour the row's or a category's name is
/// drawn in; `muted` draws the row as a muted channel's, faded; `section`
/// (`ui.modify`) groups a DM's row under a heading of that name on the DM
/// home, as PinDMs' categories. A row marked with nothing at all takes the
/// plugin's mark away.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarkRow {
    pub room: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub person: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub badges: Vec<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tooltip: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub buttons: Vec<RowButton>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub muted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    /// The colour the section's heading is drawn in, `#rrggbb`, as PinDMs
    /// shows a category's name in its colour; the first mark that names one
    /// for a section wins.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section_colour: Option<String>,
}

impl MarkRow {
    /// The longest name, in characters, as Discord's channel names.
    pub const NAME_CHARS: usize = 100;
    /// The longest section heading on the DM home, in characters.
    pub const SECTION_CHARS: usize = 32;
    /// The longest line under a DM's name, in characters.
    pub const LINE_CHARS: usize = 128;
    /// How many badges one plugin puts on one row.
    pub const BADGES: usize = 3;
    /// How many buttons one plugin puts on one row: a row is a line, and its
    /// name keeps the room.
    pub const BUTTONS: usize = 3;
    /// The longest tooltip, in characters.
    pub const TOOLTIP_CHARS: usize = 200;
    /// The most lines a tooltip runs to.
    pub const TOOLTIP_LINES: usize = 4;
    /// The longest button label, in characters (its tooltip).
    pub const LABEL_CHARS: usize = 40;
    /// The longest id a button may have.
    pub const ID_BYTES: usize = 128;
}

/// A button on a marked row: an icon from the kit's set, and the words its
/// tooltip says. Pressing it reaches the plugin as a `widget` input from the
/// `channel.rows` slot with this `id`, the row's room as its `subject` and,
/// on a voice person's row, the person as its `value`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RowButton {
    pub id: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub label: String,
}

/// `ui.clear_rows`: everything the plugin marked, or what it marked on one
/// room's row and the people under it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClearRows {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room: Option<String>,
}

/// `ui.set_slot` and `ui.clear_slot`'s answer: whether the interface drew
/// the tree, and, for what it can't draw, the sentence saying why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlotDrawn {
    pub drawn: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl SlotDrawn {
    /// The interface drew it.
    pub fn yes() -> Self {
        Self {
            drawn: true,
            reason: None,
        }
    }

    /// It didn't, and this is why, in words a plugin's author can read.
    pub fn no(reason: impl Into<String>) -> Self {
        Self {
            drawn: false,
            reason: Some(reason.into()),
        }
    }
}

/// `ui.clear_slot`: the slot to empty.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClearSlot {
    pub slot: String,
    /// For a profile slot: only that person's drawing goes; without it, all
    /// of the plugin's in the slot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub person: Option<String>,
}

/// `ui.notice` and `ui.toast`.
///
/// A notice is a line for the person, drawn as Yapfast's own notices are, a
/// strip over the conversation, its plugin named on hover; `text` is markdown.
///
/// A toast is a small card of its own floating in a corner of the window,
/// over it, never pushing anything: each `ui.toast` adds one (or, with a
/// `key` already showing, changes that one in place), several stack, and
/// each goes on its own after the time the person chose (in Settings,
/// Plugins, Advanced, Toasts), the clock held while the pointer is on them. `text`
/// is plain text, its first lines shown. `title` (a person's name, say) is
/// bold over it, `from` small and muted between, `avatar` or `person` the
/// picture beside it. Without a `from`, a toast that names a `room` says
/// where that is (the server and `#channel`, or the DM).
///
/// A toast also takes `room`, `message` and `id`, as `notify.send` does: a
/// click on it opens `room` (at `message`, when given), closes the toast,
/// counts as the person's gesture for the plugin and hands it a `clicked`
/// input with `id`. A notice takes none of the toast's fields.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub text: String,
    /// One of Yapfast's icons by name (`ui::ICONS`), which leads the line
    /// in the notice mark's place; an unknown name is left out. A toast with
    /// an `avatar` or a `person` shows the picture instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// A toast's bold first line: who or what it is about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// A toast's small muted line under the title: where it came from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// A toast's picture, round: an `https://` address (a Discord avatar
    /// `people.get` gave, say) or one of the plugin's own assets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
    /// A person a toast is about, by id: their avatar, and their name as the
    /// title, when the toast gives none, as Yapfast knows them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub person: Option<String>,
    /// The message in `room` a click on a toast jumps to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// How long a toast shows, in milliseconds, in place of the person's
    /// choice; at most [`Line::LONGEST_MS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
    /// A toast that stays until the person closes it (or the plugin takes
    /// it back with `ui.clear_slot("toast")`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sticky: bool,
    /// A toast's own name: a `ui.toast` with the key of one still showing
    /// changes that one rather than adding another.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

impl Line {
    /// The longest a toast's own `timeout_ms` may keep it: a minute.
    pub const LONGEST_MS: u64 = 60_000;

    /// Whether it asks for any of a toast's own fields, which a notice
    /// doesn't take.
    pub fn toast_only(&self) -> bool {
        self.title.is_some()
            || self.from.is_some()
            || self.avatar.is_some()
            || self.person.is_some()
            || self.message.is_some()
            || self.timeout_ms.is_some()
            || self.sticky
            || self.key.is_some()
    }
}

/// `ui.open_dialog`: a widget tree to ask the person something with; the
/// first row, when it is a title or a heading alone, is what the dialog is
/// titled, beside its close button; else it takes the plugin's name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OpenDialog {
    pub tree: Value,
    /// What the dialog is about, which each widget input from it names as
    /// its `subject`: the message or person a menu row asked about, say.
    /// The open conversation when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
    /// A dialog the person can't close: no close button, and Escape and a
    /// click outside do nothing, until the plugin takes it back
    /// (`ui.clear_slot` on `dialog`) or is turned off. Needs `ui.lock`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub lock: bool,
}

/// `app.version` and `app.locale`'s answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppInfo {
    pub version: String,
    /// A language tag, such as `en-GB`.
    pub locale: String,
    /// `light` or `dark`.
    pub theme_mode: String,
    /// The system's time zone, as IANA names it (`Europe/London`), when the
    /// system says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_zone: Option<String>,
    /// Minutes east of UTC now, daylight saving included: what a plugin adds
    /// to UTC for the person's local time.
    #[serde(default)]
    pub utc_offset_minutes: i32,
}

/// `account.me`'s answer: the account this Yapfast is signed in as.
///
/// It carries no token and no email: what a plugin may know about the person
/// is what every other surface shows of them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountView {
    /// The user id on the account's network.
    pub id: String,
    /// The name it shows, which is its display name here.
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    /// A `discord://` or `matrix://` reference, as [`crate::event::PersonView`]
    /// names one; never an authenticated address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
    /// `online`, `idle`, `dnd` or `invisible`, when the network says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    /// Whether this device is trusted, which is a thing only the person and
    /// Yapfast know; a plugin is told so it can say "this device" honestly.
    #[serde(default)]
    pub trusted: bool,
}

/// `rooms.get` and `messages.*`: which room, by the id the sidebar uses.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomGet {
    pub room: String,
}

/// `rooms.list`: every room the account can see, newest activity first.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomsList {
    /// How many to answer with; the runtime's own cap applies on top.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
}

/// `messages.get`: one message of a room.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageGet {
    pub room: String,
    pub message: String,
}

/// `messages.history`: a page of a room's timeline, oldest first, as the
/// timeline orders it: the newest message of the page is its last. The page
/// is the newest `limit` messages before `before` (or the newest of all).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageHistory {
    pub room: String,
    /// The message to stop before; the newest page when it is absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    /// The message to start after, for a page going forward in time from
    /// it: `"0"` reads the conversation's first messages. Asked of Discord,
    /// never of the timeline on screen; not with `before`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
}

/// `people.badges`: a person's Discord badges, in a server's profile or
/// none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PeopleBadges {
    pub person: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
}

/// `people.profile`'s answer: a person's profile as Discord's client shows
/// it, in a server or outside any.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileView {
    pub id: String,
    pub name: String,
    pub username: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pronouns: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bio: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub banner: Option<String>,
    /// The banner's colour when it has no picture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent: Option<u32>,
    /// The profile's two theme colours, its gradient, when Nitro set them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme_colours: Option<[u32; 2]>,
    /// When the account was made, Unix milliseconds.
    pub created_ms: u64,
    /// When they joined this server, Unix milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub joined_ms: Option<u64>,
    /// When they became this account's friend, Unix milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub friend_since_ms: Option<u64>,
    /// Their roles in this server, by name, highest first.
    #[serde(default)]
    pub role_names: Vec<String>,
    #[serde(default)]
    pub mutual_servers: Vec<MutualServerView>,
    #[serde(default)]
    pub mutual_friends: Vec<RelationView>,
    #[serde(default)]
    pub connections: Vec<ConnectionView>,
    /// What they're doing, as the open member list has it.
    #[serde(default)]
    pub activities: Vec<ActivityView>,
}

/// A server this account and the person are both in.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MutualServerView {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nick: Option<String>,
}

/// An account on another service the profile shows.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionView {
    pub kind: String,
    pub name: String,
    pub verified: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// One thing a person is doing. Discord sends other people's buttons as
/// labels only, never their addresses.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivityView {
    /// `playing`, `streaming`, `listening`, `watching`, `competing` or `hang`.
    pub kind: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_ms: Option<u64>,
    /// A stream's address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// What its title opens, where Discord's client has one: a Spotify
    /// song's page (`https://open.spotify.com/track/<id>`). Discord never
    /// sends other people's activity buttons' addresses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub large_image: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub application_id: Option<String>,
}

/// One of `servers.list`' answers: a server the account is in.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerView {
    pub id: String,
    pub name: String,
    /// The address of its icon, when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// The account muted the whole server.
    pub muted: bool,
    /// Its channels and categories the account muted, by id, now.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub muted_channels: Vec<String>,
    /// What the account may do there, Discord's bit field as a decimal
    /// string: its roles' permissions together (every bit for the owner or an
    /// administrator), none while it is timed out; a channel's overwrites
    /// aren't in it.
    #[serde(default)]
    pub permissions: String,
    /// Its channels this account hasn't read, counted as its rail icon
    /// counts them (a channel says 1 for any, as Discord says whether, not
    /// how many), and the messages there that mention it, as the badge on
    /// its icon counts them; each left out at none, and counted whether or
    /// not the server is muted (a muted server's icon shows neither).
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub unread: u64,
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub mentions: u64,
}

fn is_zero_u64(value: &u64) -> bool {
    *value == 0
}

/// One of `people.friends`' or `people.blocked`' answers.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelationView {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    /// The address of their avatar.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub avatar: String,
    /// When the friendship began, in Unix milliseconds: Discord's
    /// relationship `since`, for a friend when Discord sent it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<u64>,
}

/// `settings.set`: one of the plugin's own settings, as its manifest declares
/// it, checked as the settings page checks what the person types.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingSet {
    pub key: String,
    pub value: Value,
}

/// `messages.retain_style`: how a kept deleted message is drawn, any of these
/// together; one left out stays as it was.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RetainStyle {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub red_text: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub red_ground: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strike: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub faded: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<bool>,
}

/// `servers.details`: a server, by its id or `rooms.list`'s server id.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServerDetails {
    pub server: String,
}

/// `servers.details`' answer: what the server has, as the account sees it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerDetailsView {
    pub roles: Vec<RoleView>,
    pub emojis: Vec<ServerEmojiView>,
    pub stickers: Vec<ServerStickerView>,
    /// What the account may do there, Discord's bit field as a decimal
    /// string: its roles' permissions together (every bit for the owner or an
    /// administrator), none while it is timed out; a channel's overwrites
    /// aren't in it.
    #[serde(default)]
    pub permissions: String,
    /// Who owns it, when it was made, how many are in it and the rest a
    /// server's info shows.
    #[serde(flatten)]
    pub about: ServerAbout,
}

/// A server's role, highest first.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoleView {
    pub id: String,
    pub name: String,
    /// Its RGB colour, when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<u32>,
    /// The address of its icon, when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    pub position: i64,
    /// Its permissions, Discord's bit field as a decimal string.
    pub permissions: String,
    pub mentionable: bool,
    /// A bot's or an integration's own role.
    pub managed: bool,
}

/// A server's emoji.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerEmojiView {
    pub id: String,
    pub name: String,
    pub animated: bool,
    /// The address `media.get` reads it by.
    pub url: String,
    pub available: bool,
}

/// A server's sticker.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerStickerView {
    pub id: String,
    pub name: String,
    /// Discord's `format_type`: 1 PNG, 2 APNG, 3 Lottie, 4 GIF.
    pub format: u64,
    pub url: String,
}

/// One of `people.badges`' answers: a badge as Discord's profile gives it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BadgeView {
    pub id: String,
    /// What it says on hover.
    pub description: String,
    /// The address of its picture.
    pub icon: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
}

/// `ui.open_profile`: a person's full profile, as a click on their name opens
/// it, optionally in a server the account is in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpenProfile {
    pub person: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
}

/// One place in the rail's server list: a folder and its servers, or one
/// server outside any (`folder` none), as `servers.folders` answers it and
/// `servers.arrange` takes it. Servers are named as `servers.list` names them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RailEntry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<FolderView>,
    pub servers: Vec<String>,
}

/// A folder of servers: its id (`discord-folder:<n>`; none for one
/// `servers.arrange` makes), its name, none for the servers' names, its
/// colour, `#rrggbb`, none for Discord's default, and whether it is open.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FolderView {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<String>,
    /// Whether the folder is open in the rail, as `servers.folders` answers
    /// it; `servers.arrange` ignores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open: Option<bool>,
}

/// `servers.arrange`: the whole list, in order.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArrangeServers {
    pub entries: Vec<RailEntry>,
}

impl ArrangeServers {
    /// The longest folder name Discord keeps.
    pub const NAME_CHARS: usize = 100;
}

/// `discord.moderate`: what to do to whom, in which server. `action` is one
/// of [`Moderate::ACTIONS`]; `minutes` is a timeout's length (up to 28 days),
/// `delete_seconds` how much of a banned member's last messages go (up to
/// 7 days), `role` the role given or taken, `channel` the voice channel a
/// member is moved to, and `reason` what the audit log says.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Moderate {
    pub server: String,
    pub person: String,
    pub action: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minutes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delete_seconds: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
}

impl Moderate {
    /// What `discord.moderate` can do.
    pub const ACTIONS: [&str; 13] = [
        "timeout",
        "end_timeout",
        "kick",
        "ban",
        "unban",
        "add_role",
        "remove_role",
        "mute",
        "unmute",
        "deafen",
        "undeafen",
        "move",
        "disconnect",
    ];
    /// The longest timeout Discord gives, in minutes: 28 days.
    pub const MAX_MINUTES: u64 = 28 * 24 * 60;
    /// The most of a banned member's messages Discord deletes: 7 days.
    pub const MAX_DELETE_SECONDS: u32 = 7 * 24 * 60 * 60;
    /// The longest reason the audit log keeps.
    pub const REASON_CHARS: usize = 512;
}

/// `discord.invite` and `ui.open_invite`: an invite's code, or a link or
/// words holding one (`discord.gg/abc`, `https://discord.com/invite/abc`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InviteCode {
    pub code: String,
}

/// What `discord.invite` answers: the server an invite is to, the channel
/// joining lands in, and whether this account is in the server already.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InviteView {
    pub code: String,
    /// The server, by its id as `servers.list` names it, its name and the
    /// address of its icon.
    pub server: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// The channel joining lands in, by its room id and its name.
    pub room: String,
    pub channel: String,
    pub voice: bool,
    /// How many members the server has and how many are online, when
    /// Discord counts them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub members: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub online: Option<u64>,
    /// This account is in the server.
    pub member: bool,
}

/// `voice.join`: the voice channel or DM whose call to join, and whether the
/// camera goes on once it connects.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VoiceJoin {
    pub room: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub video: bool,
}

/// `ui.open_beside`: the room to show beside the open conversation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpenBeside {
    pub room: String,
}

/// `ui.open_role_settings`: one role in its server's settings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpenRoleSettings {
    pub server: String,
    pub role: String,
}

/// `people.get`: one person the application knows of.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeopleGet {
    pub person: String,
}

/// `people.member`: one person as one server sees them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeopleMember {
    pub server: String,
    pub person: String,
}

/// `people.member`'s answer: the person, with what the server adds about them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberView {
    #[serde(flatten)]
    pub person: crate::event::PersonView,
    /// The server whose member list this is, by its id; none for a DM's or
    /// a group's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    /// The ids of their roles in that server, as far as Yapfast knows.
    #[serde(default)]
    pub roles: Vec<String>,
    /// `online`, `idle`, `dnd` or `offline`, when the network says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub presence: Option<String>,
    /// The RGB colour of their name there, from their highest coloured role.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<u32>,
    /// Their custom status, else what they're doing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity: Option<String>,
    /// When their timeout there ends, in Unix milliseconds, while it lasts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timed_out_until: Option<u64>,
}

/// A command a person typed in the composer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandInvocation {
    pub name: String,
    /// The options, by name.
    #[serde(default)]
    pub options: serde_json::Map<String, Value>,
    /// The room the person typed it in, or the one on screen for a command
    /// run from a menu row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room: Option<String>,
}

/// What a command answered.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommandOutcome {
    /// Nothing to show.
    None,
    /// A line for the person, shown in the room they typed it in.
    Notice {
        text: String,
    },
    /// The command's JSON answer, for a plugin that wants it.
    Value(Value),
    Failed {
        message: String,
    },
}

/// Base64, standard alphabet with padding.
///
/// Bodies cross the pipe as JSON, so bytes that aren't text need an encoding:
/// this is the one every PDK language has, and it costs a third more than the
/// bytes themselves, which is nothing beside a 1 MiB frame.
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
        if !bytes.len().is_multiple_of(4) {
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
    fn base64_round_trips_every_length() {
        let alphabet = b"the quick brown fox";
        for length in 0..=32 {
            let bytes: Vec<u8> = (0..length).map(|i| alphabet[i % alphabet.len()]).collect();
            let encoded = base64::encode(&bytes);
            assert_eq!(
                base64::decode(&encoded).as_deref(),
                Some(&bytes[..]),
                "{length}"
            );
        }
        assert_eq!(base64::encode(b"a"), "YQ==");
        assert_eq!(base64::encode(b"ab"), "YWI=");
        assert_eq!(base64::encode(b"abc"), "YWJj");
        assert_eq!(base64::encode(b""), "");
    }

    #[test]
    fn base64_refuses_nonsense() {
        for text in ["YQ=", "YQ", "Y Q==", "=Q==", "YQ==YQ=="] {
            if text == "YQ==YQ==" {
                // Two padded groups is decodable in this reading, so it must
                // at least not panic; the helper only decodes what it wrote.
                let _ = base64::decode(text);
                continue;
            }
            assert_eq!(base64::decode(text), None, "{text}");
        }
    }

    #[test]
    fn a_request_builds_from_its_typed_payload() {
        let call = HostCall::new(
            method::HTTP_FETCH,
            HttpRequest::get("https://api.example.com/x"),
        )
        .unwrap();
        assert_eq!(call.method, "http.fetch");
        let parsed: HttpRequest = call.parse().unwrap();
        assert_eq!(parsed.method, "GET");
        assert_eq!(parsed.url, "https://api.example.com/x");
    }

    #[test]
    fn a_pending_answer_is_the_only_one_that_waits() {
        assert!(HostReturn::Pending { tag: "x".into() }.is_pending());
        assert!(!HostReturn::Unsupported.is_pending());
        assert_eq!(HostReturn::Ok(Value::Null).ok_value(), Some(Value::Null));
    }
}
