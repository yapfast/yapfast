//! The payloads of the calls added for the plugins ported from Vencord,
//! Equicord and BetterDiscord in round 14b, one section per call.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// `ui.mark_place`: what a plugin puts on a place Yapfast lists that isn't a
/// channel's row. `place` is `server`, `folder`, `home` (no `id`),
/// `rail_item` (the plugin's own rail button, by its action) or `friend`.
///
/// `badges` are member badges' shapes (`text`, `tone`, `look`, `icon`,
/// `colour`, `text_colour`) and `tooltip` some lines on hover; both are the
/// plugin's own marks and need no capability. `hidden`, `name`, `icon`,
/// `unread`, `colour` and `order` change Yapfast's own list and need
/// `ui.modify`. A place marked with nothing takes the plugin's mark away.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarkPlace {
    pub place: String,
    #[serde(default)]
    pub id: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub badges: Vec<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tooltip: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// The name shown in place of the place's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// An `https://` picture (Discord's CDN, or a host the plugin's
    /// `images.web` reaches) or one of the kit's icons, by name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// The unread dot forced on (`true`) or off (`false`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unread: Option<bool>,
    /// A folder's colour, or a tile's ground: `#rrggbb`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<String>,
    /// Where it sorts in its list, lowest first: the friends page's rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<i32>,
}

impl MarkPlace {
    /// How many badges one plugin puts on one place.
    pub const BADGES: usize = 3;
    /// The longest tooltip, in characters.
    pub const TOOLTIP_CHARS: usize = 200;
    /// The most lines a tooltip runs to.
    pub const TOOLTIP_LINES: usize = 4;
    /// The longest name, in characters: Discord's own for a server.
    pub const NAME_CHARS: usize = 100;
    /// The longest id or icon address, in bytes.
    pub const ID_BYTES: usize = 512;
}

/// `ui.clear_places`: everything the plugin marked, every place of one list,
/// or one place.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClearPlaces {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

/// `ui.picker_options`: how the expression picker and the `:` suggestions
/// behave while the plugin runs, with `ui.modify`. Each field left out stays
/// as Yapfast has it; where two plugins ask, the first wins, and the servers
/// they hide add up. A call replaces the plugin's last; `{}` takes it back.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PickerOptions {
    /// `send` (Yapfast's) or `insert`: a picked GIF's link goes into the
    /// composer instead of being sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gif_pick: Option<String>,
    /// `send` or `insert`: a picked sticker's link goes into the composer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sticker_pick: Option<String>,
    /// Emoji this account can't use where it is are left out of the picker.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hide_unavailable: Option<bool>,
    /// Servers whose emoji are left out of the picker and the suggestions.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hide_servers: Vec<String>,
    /// Which emoji `:` suggests: `all`, `unicode` or `here` (Unicode's and
    /// the open server's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggest: Option<String>,
    /// The account's favourite emoji first among the suggestions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub favourites_first: Option<bool>,
    /// `trending` (Yapfast's) or `favourites`: what the GIF tab opens on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gif_tab: Option<String>,
}

impl PickerOptions {
    /// The most servers one plugin hides.
    pub const SERVERS: usize = 512;
}

/// `ui.set_suggestions`: what the plugin offers after `:` and two letters,
/// among Yapfast's emoji, in place of its last list; an empty list takes
/// them away. Needs no capability: choosing one writes its `insert` where
/// the person was typing, and nothing else.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetSuggestions {
    #[serde(default)]
    pub items: Vec<SuggestionItem>,
}

/// One suggestion: its `name` (what the typing matches, letters, digits,
/// `_`, `-` and `+`, as an emoji's), what choosing it writes, and a few
/// words beside it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SuggestionItem {
    pub name: String,
    pub insert: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
}

impl SuggestionItem {
    /// The longest name, in characters, as a `:name` Yapfast looks up.
    pub const NAME_CHARS: usize = 32;
    /// The most a suggestion writes, in characters: Discord's message.
    pub const INSERT_CHARS: usize = 2000;
    /// The longest line beside it.
    pub const DETAIL_CHARS: usize = 64;
}

/// `ui.media_options`: how the picture viewer and the players behave while
/// the plugin runs, with `ui.modify`. Each field left out stays as Yapfast
/// has it; the first plugin to set one wins. `{}` takes them back.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MediaOptions {
    /// The viewer zooms with the wheel, around the pointer, and pans with a
    /// drag while zoomed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub viewer_zoom: Option<bool>,
    /// How much a notch of the wheel zooms: 0.1 to 5, 0.5 by default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zoom_speed: Option<f32>,
    /// The most it zooms in: 1 to 50 times, 10 by default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_zoom: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invert_scroll: Option<bool>,
    /// A video or a sound file in the timeline starts again when it ends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video_loop: Option<bool>,
    /// A voice message starts again when it ends, until it is paused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice_loop: Option<bool>,
    /// How fast voice messages play: 0.5 to 2 times, the range Yapfast's
    /// player keeps its pitch over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice_speed: Option<f32>,
}

/// `messages.suppress_embeds`: hide a message's embeds for everyone, as the
/// X on Discord's own embed does, or show them again; the person's own
/// message, or one they may manage messages in.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SuppressEmbeds {
    pub room: String,
    pub message: String,
    #[serde(default = "yes")]
    pub suppress: bool,
}

fn yes() -> bool {
    true
}

/// `discord.unfurl`: the embeds Discord would make for these links, as its
/// client asks before sending them, answered later as `[{ url, embeds }]`
/// with each embed an [`EmbedView`](crate::event::EmbedView).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Unfurl {
    pub urls: Vec<String>,
}

impl Unfurl {
    /// The most links one call asks about.
    pub const URLS: usize = 10;
}

/// `messages.reveal_spoilers`: shows the spoilers of one message, or of every
/// message of the room on screen, as clicking each would.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RevealSpoilers {
    pub room: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// `messages.pin`: pins a message to its channel, or unpins it, as its menu
/// does, where the person may.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PinMessage {
    pub room: String,
    pub message: String,
    #[serde(default = "yes")]
    pub pinned: bool,
}

/// `voice.set_person_volume`: how loud a person sounds in calls, or their
/// stream's sound with `stream`, on Yapfast's own volume slider's scale:
/// 0 to 400 percent, 100 as they come. With `voice.control`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PersonVolume {
    pub person: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stream: bool,
    pub percent: u16,
}

/// `voice.person_volume`: how loud a person sounds now, answered as
/// `{ percent, muted }`. With `voice.read`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PersonVolumeGet {
    pub person: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stream: bool,
}

/// What `servers.details` says of a server besides its roles, emoji and
/// stickers: as Discord sent it to the account, nothing fetched.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerAbout {
    /// The owner's id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    /// When it was made, in Unix milliseconds, from its id.
    #[serde(default)]
    pub created_ms: u64,
    /// When this account joined it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub joined_ms: Option<u64>,
    /// How many members Discord last said it has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member_count: Option<u64>,
    /// Its banner's address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub banner: Option<String>,
    /// Its boosts and its boost level, 0 to 3.
    #[serde(default)]
    pub boosts: u32,
    #[serde(default)]
    pub boost_tier: u8,
    /// Verified or Partnered, a Community server, its invites paused for
    /// good, marked age-restricted as a whole, moderators need two-factor.
    #[serde(default)]
    pub verified: bool,
    #[serde(default)]
    pub community: bool,
    #[serde(default)]
    pub invites_disabled: bool,
    /// When paused invites resume, in Unix seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invites_paused_until: Option<u64>,
    #[serde(default)]
    pub age_restricted: bool,
    #[serde(default)]
    pub mfa: bool,
    /// How many text and voice channels, categories and roles it has.
    #[serde(default)]
    pub text_channels: u32,
    #[serde(default)]
    pub voice_channels: u32,
    #[serde(default)]
    pub categories: u32,
    #[serde(default)]
    pub role_count: u32,
    /// Its rules and inactive channels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules_channel: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub afk_channel: Option<String>,
}

/// `discord.reaction_users`: who reacted to a message with one emoji, as
/// Discord's reaction list shows them, a page of up to 100 `after` a user's
/// id; `burst` for super reactions. Answered later as `[{ id, name,
/// username, avatar? }]`, with `messages.read`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReactionUsers {
    pub room: String,
    pub message: String,
    /// The emoji as Discord writes it: the emoji itself, or `name:id`.
    pub emoji: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub burst: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// `ui.time_options`: the patterns a message's time is shown in on its
/// author line, by its day, in moment.js's tokens (`YYYY`, `MMMM`, `MMM`,
/// `MM`, `M`, `DD`, `D`, `Do`, `dddd`, `ddd`, `HH`, `H`, `hh`, `h`, `mm`,
/// `m`, `ss`, `s`, `A`, `a`, words in `[brackets]`), with `ui.modify`. A day
/// left out keeps Yapfast's own words; `{}` takes them all back.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimeOptions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub same_day: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_day: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_week: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other: Option<String>,
}

impl TimeOptions {
    /// The longest pattern, in characters.
    pub const PATTERN_CHARS: usize = 64;
}

/// `rooms.overwrites`: a server channel's (or category's) permission
/// overwrites, and what the account may do there. With `servers.read`,
/// answered later as [`RoomAccess`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoomOverwrites {
    pub room: String,
}

/// A channel's overwrites and what the account may do in it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomAccess {
    pub overwrites: Vec<OverwriteView>,
    /// The account's permissions there, Discord's bit field as a decimal
    /// string, the server's roles and these overwrites together.
    pub permissions: String,
    /// The account can't see it: Discord sends it with no name or topic.
    pub hidden: bool,
}

/// One overwrite: a role's (`kind` `role`, the server's id for @everyone)
/// or a member's, with the bits it allows and denies as decimal strings.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OverwriteView {
    pub id: String,
    pub kind: String,
    pub allow: String,
    pub deny: String,
}

/// `rooms.hidden`: the channels of a server the account can't see, which
/// its channel list leaves out. With `servers.read`, answered later as
/// `[{ room, name, kind, parent?, position, voice }]`, `name` empty where
/// Discord sends none.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HiddenRooms {
    pub server: String,
}

/// `relationships.add`: a friend request to `person` (by id) or to whoever
/// has `username`, or accepting theirs; with `relationships.write` and a
/// click, answered later.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RelationshipAdd {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub person: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
}

/// `relationships.remove`: ends a friendship, ignores a request to the
/// account or cancels one it sent; with `relationships.write` and a click.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RelationshipRemove {
    pub person: String,
}

/// `channels.create`: a new channel in a server, as Create Channel makes
/// one: `kind` `text`, `voice`, `category`, `announcement`, `stage` or
/// `forum`, in the category `parent`, with `overwrites` as
/// [`OverwriteView`]s. With `servers.manage` and a click; Discord's Manage
/// Channels decides.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChannelCreate {
    pub server: String,
    pub name: String,
    #[serde(default = "text_kind")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topic: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overwrites: Vec<OverwriteView>,
}

fn text_kind() -> String {
    "text".to_owned()
}

/// `channels.delete`: deletes a server channel or category, with
/// `servers.manage` and a click.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChannelDelete {
    pub room: String,
}

/// `invites.create`: an invite to a channel, as Invite People makes one:
/// `max_age` seconds (0 never ends), `max_uses` (0 for any), `temporary`
/// membership. With `servers.manage` and a click; answered with its code.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InviteCreate {
    pub room: String,
    #[serde(default = "a_week")]
    pub max_age: u32,
    #[serde(default)]
    pub max_uses: u32,
    #[serde(default)]
    pub temporary: bool,
}

fn a_week() -> u32 {
    604_800
}

/// `invites.get`: what an invite code leads to, as its embed shows: the
/// server, the channel, who made it and when it ends. With `servers.read`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InviteGet {
    pub code: String,
}

/// `servers.set_invites_disabled`: pauses a server's invites for good, or
/// lets them in again, as the `INVITES_DISABLED` feature; with
/// `servers.manage` and a click.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InvitesDisabled {
    pub server: String,
    pub disabled: bool,
}

/// `voice.set_camera`: this account's camera on or off in the call it is in,
/// with `voice.control`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetCamera {
    pub on: bool,
}

/// `voice.go_live`: shares a screen, a window or a camera in the call, with
/// `voice.control`: `resolution` `480`, `720`, `1080`, `1440` or `source`,
/// `fps` from 1 to 120, as the encoder takes them; `source` what to share
/// and `audio` the share's sound, `all`, `off` or `window` (the shared
/// window's program's). Left out, what the person chose last: the screen or
/// window picked last, in a Wayland session what the system's dialog picks.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoLive {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolution: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fps: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<ShareSource>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<String>,
}

/// What `voice.go_live` shares: a `kind`, `screen`, `window` or `camera`,
/// and which one, by the `id` Go Live's menu lists it with or a `name` its
/// title (a window's, or its program's) or a camera's name contains, any
/// case. A screen with neither is the whole screen; a camera with neither
/// the first. In a Wayland session the system's dialog picks a screen or
/// window, whatever is named.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShareSource {
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl ShareSource {
    /// The kinds a source is.
    pub const KINDS: [&'static str; 3] = ["screen", "window", "camera"];
    /// The audio a share may carry.
    pub const AUDIO: [&'static str; 3] = ["all", "off", "window"];
}

/// `voice.hide_video`, with `voice.control`: other people's cameras in the
/// call stop showing, and stop coming, while the plugin runs: everyone's with
/// `all`, or those of the `people` listed by their ids. Each call takes the
/// place of the plugin's last; `{}` shows them again. This account's own
/// camera and screen shares stay as they are.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VoiceHideVideo {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub all: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub people: Vec<String>,
}

impl VoiceHideVideo {
    /// The most people one plugin hides by name.
    pub const MAX_PEOPLE: usize = 256;
}

/// `composer.reply_ping`, with `messages.intercept`: the reply bar's @ in
/// `room` on (`ping`, the reply pings the person it answers) or off, as a
/// click on it sets it, for the reply being written there. Answers `true`,
/// or `false` when no reply is being written there.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComposerReplyPing {
    pub room: String,
    pub ping: bool,
}

/// `people.platforms`, with `people.read`: where each person is signed in
/// (desktop, mobile, web or a console), as the last presence Discord sent
/// about them said, answered later as `[{ id, platforms: { desktop?: status,
/// mobile?, web?, embedded? } }]`; someone no presence named answers `{}`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PeoplePlatforms {
    /// Person ids, bare or `discord:<id>`, at most [`PeoplePlatforms::MOST`].
    pub people: Vec<String>,
}

impl PeoplePlatforms {
    /// People asked about at once: a member list's screenful and more.
    pub const MOST: usize = 200;
}

/// `ui.link_options`, with `ui.modify`: how links open while the plugin
/// runs. `ask_masked: false` opens a masked link (words that aren't its
/// address) at once rather than asking first, as Vencord's AlwaysTrust does;
/// `{}` takes the plugin's ask back. Answers `true`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiLinkOptions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask_masked: Option<bool>,
}

/// `voice.decline`, with `voice.control`: declines the call ringing this
/// account in `room` (a DM or group DM, as `call_incoming` named it), as the
/// Decline button does; the room's call goes on for the others. Answers
/// `true`, or an error when nothing rings there.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VoiceDecline {
    pub room: String,
}

/// `voice.ignore_call`, with `voice.control`: with `ignore` (the default), a
/// call in `room` neither rings nor notifies on this device while Yapfast
/// runs (the room still shows the call, and `call_incoming` is still told,
/// so the plugin may decline it); `false` takes it back. The list is the
/// plugin's to keep across runs. Answers `true`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VoiceIgnoreCall {
    pub room: String,
    #[serde(default = "yes", skip_serializing_if = "std::ops::Not::not")]
    pub ignore: bool,
}

/// `ui.open_page`: opens one of Yapfast's own pages, as a click on it does.
/// `page` is one of [`Self::PAGES`], or `settings/<section>` with a section
/// of [`Self::SETTINGS`]. Behind a click, as `discord.open_room` is; a plugin
/// with `startup.open` opens one page once as Yapfast starts (what
/// StartUpPage does). Answers `true`. Yapfast has no Discover, Shop or Quests
/// page.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiOpenPage {
    pub page: String,
}

impl UiOpenPage {
    /// The pages: the friends list, friend and message requests, the DM home,
    /// Favorites, and Settings on its first section.
    pub const PAGES: [&str; 5] = ["friends", "requests", "dms", "favorites", "settings"];
    /// Settings' sections, for `settings/<section>`.
    pub const SETTINGS: [&str; 14] = [
        "account",
        "voice",
        "messages",
        "accessibility",
        "notifications",
        "discord",
        "sounds",
        "advanced",
        "appearance",
        "themes",
        "games",
        "keybinds",
        "plugins",
        "about",
    ];

    /// The Settings section it names, if it names one: `settings` is the
    /// first, `settings/<section>` that one.
    pub fn settings_section(&self) -> Option<&str> {
        match self.page.as_str() {
            "settings" => Some(Self::SETTINGS[0]),
            page => page
                .strip_prefix("settings/")
                .filter(|section| Self::SETTINGS.contains(section)),
        }
    }

    /// Whether `page` is one Yapfast has.
    pub fn known(&self) -> bool {
        self.page == "favourites"
            || Self::PAGES.contains(&self.page.as_str())
            || self.settings_section().is_some()
    }
}
/// `privacy.request`: the plugin's say in streamer mode while it runs.
/// `on: true` holds it on (as a capture app running does), with
/// `ui.modify`; `on: false` keeps it off even while the screen is shared or
/// other plugins hold it on, with `privacy.override` (the person's own
/// switch still wins); `{}` or `on: null` takes the plugin's say back. A
/// stopped plugin's say goes with it. `reason` is what Settings shows as
/// why (at most [`PrivacyRequest::REASON`] characters). Answers `true`;
/// the window takes the say up as it next draws, and `privacy_change`
/// tells what came of it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrivacyRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl PrivacyRequest {
    /// The longest reason kept, in characters; longer is cut.
    pub const REASON: usize = 120;
}

/// `privacy.state`, no capability: whether streamer mode is on, why
/// (`hand`, `sharing`, `capture_app`, `plugin`), the level each covered
/// surface has (1 Soft, 2 Strong, 3 Hidden, 4 Redacted; a surface it
/// leaves alone is absent), and whether sounds and notifications are
/// silenced. The same object `privacy_change` carries. Takes `{}`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrivacyState {}

/// `ui.hide_parts`, with `ui.modify`: the parts of the window the plugin
/// hides while it runs, by the ids a manifest's `ui.parts.hide` takes
/// (`composer.gif`, `composer.sticker`, `composer.emoji`, `composer.plus`,
/// `timeline.typing`, `sidebar.banner`, `message.actions.reply`,
/// `message.actions.react`, `message.actions.more`, and the window's panes
/// `rail`, `sidebar`, `header`, `account.panel`), in place of its last list;
/// `{}` or an empty list shows them again, as the plugin stopping does. Answers `true`; an id that isn't a part, or one no plugin may hide,
/// is an error naming it, and nothing changes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiHideParts {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<String>,
}

impl UiHideParts {
    /// The most parts one call names: more than the window has.
    pub const MAX_PARTS: usize = 64;
}

/// `ui.set_colors`, with `ui.modify`: the theme's colours by token, as a
/// manifest's `ui.colors` writes them (`#rgb`, `#rrggbb` or `#rrggbbaa`),
/// laid over the person's theme while the plugin runs, in place of its last;
/// `{}` takes them back. A colour that would leave text hard to read is left
/// out as a manifest's is, and the screens no plugin may restyle keep the
/// person's own. Answers `true`; a token Yapfast has no colour by, a locked
/// one (the danger tones) or a value that isn't a colour is an error naming
/// it, and nothing changes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiSetColors {
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub colors: std::collections::BTreeMap<String, String>,
}

/// `ui.colors`, with no capability: the person's theme's colours by token,
/// each `#rrggbb` (`#rrggbbaa` when it has an alpha), as the theme has them
/// without any plugin's over it, so a plugin derives its own from them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiColors {}

/// `presence.idle_options`, with `presence.write`: how the account goes
/// idle while the plugin runs, as Vencord's CustomIdle has it.
/// `after_minutes` is how long after the person's last input Discord shows
/// them idle (Discord's client: 10; `0` never shows idle; left out keeps
/// Yapfast's), and `stay` keeps them shown idle once they're back until the
/// plugin calls `presence.wake` (or its options go). `{}` takes the options
/// back. Answers `true`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PresenceIdleOptions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after_minutes: Option<u32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stay: bool,
}

impl PresenceIdleOptions {
    /// The longest a plugin may put off idle: a day, as a number that no
    /// longer means anything.
    pub const MAX_MINUTES: u32 = 24 * 60;
}

/// `presence.wake`, with `presence.write`: the account stops showing idle
/// as `presence.idle_options`'s `stay` kept it, and shows as the window
/// sees the person. Answers `true` (also when nothing was kept).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PresenceWake {}

#[cfg(test)]
mod tests {
    use crate::message::Decoration;

    #[test]
    fn a_decoration_may_hide_just_the_embeds() {
        let parsed = Decoration::parse(serde_json::json!({ "hide_embeds": true })).unwrap();
        assert!(parsed.hide_embeds && !parsed.hide && !parsed.hide_media);
        assert!(Decoration::parse(serde_json::json!({ "hide_embeds": false })).is_none());
    }

    #[test]
    fn a_message_without_flags_or_embeds_writes_neither() {
        let view = crate::event::EmbedView {
            url: "https://example.com".into(),
            colour: Some(0x5865f2),
            ..Default::default()
        };
        let written = serde_json::to_value(&view).unwrap();
        assert_eq!(
            written,
            serde_json::json!({ "url": "https://example.com", "colour": 5793266 })
        );
    }
}
