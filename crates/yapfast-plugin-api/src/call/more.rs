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
    /// Custom emoji this account can't use where it writes (another
    /// server's without Nitro, an animated one, one the server's boosts no
    /// longer cover) are offered as any other in the message composer's
    /// picker, its `:` suggestions and an edit's, and a message carrying
    /// them reaches `message_pre_send` and `message_pre_edit` with
    /// [`Draft::locked_emoji`](crate::hook::Draft::locked_emoji). Reactions,
    /// a status and a poll keep Discord's rule. Needs `messages.intercept`
    /// (alone or with the fields above, which need `ui.modify`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locked_emoji: Option<bool>,
    /// Stickers this account can't send where it is are offered as any
    /// other in the sticker picker, and one picked reaches
    /// `message_pre_send` as [`Draft::stickers`](crate::hook::Draft::stickers)
    /// with [`Draft::locked_stickers`](crate::hook::Draft::locked_stickers).
    /// Needs `messages.intercept`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locked_stickers: Option<bool>,
}

impl PickerOptions {
    /// Whether it sets anything `ui.modify` grants, beside what
    /// `messages.intercept` does (`locked_emoji`, `locked_stickers`).
    pub fn modifies_ui(&self) -> bool {
        *self
            != Self {
                locked_emoji: self.locked_emoji,
                locked_stickers: self.locked_stickers,
                ..Self::default()
            }
    }

    /// Whether it asks for locked emoji or stickers.
    pub fn unlocks(&self) -> bool {
        self.locked_emoji.is_some() || self.locked_stickers.is_some()
    }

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
/// mobile?, web?, embedded?, vr? } }]`; someone no presence named answers `{}`.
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

/// `ui.set_tabs`, with `ui.modify`: the tab strip a plugin keeps over the
/// conversation (or under it), as a browser's tabs. The window draws it in
/// Yapfast's own look, scrolls it when the tabs outgrow the window, and tells
/// the plugin what the person does with it: `tab_select` (a click, or a
/// bookmark's), `tab_close` (its close button or a middle click),
/// `tab_reorder` (a drag) and `tab_add` (the plus button), each an input of
/// the plugin's own; a tab's right-click menu takes the plugin's rows on the
/// `tab` menu target. One plugin's strip shows at a time, the first to set
/// one. A tab that names a `room` takes the room's own icon, unread dot and
/// mention count unless the plugin gives its own, and a click on it opens the
/// room too unless `opens_rooms` is false. The strip is the plugin's until
/// `ui.clear_tabs` or the plugin stops. Answers `true`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiSetTabs {
    #[serde(default)]
    pub tabs: Vec<TabView>,
    /// A second, lower row of smaller pills under the tabs; none hides it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bookmarks: Vec<TabView>,
    /// `top`, over the conversation's header (the default), or `bottom`,
    /// under its composer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<String>,
    /// A plus button after the tabs, whose click is `tab_add`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub add_button: Option<bool>,
    /// Close buttons on the tabs; on unless turned off (a middle click still
    /// closes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub close_buttons: Option<bool>,
    /// Number badges on the first nine tabs, for keybinds: `left` of the
    /// icon, `right` after the words, or none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub numbers: Option<String>,
    /// A click on a tab that names a room opens the room (the default);
    /// false leaves the opening to the plugin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opens_rooms: Option<bool>,
    /// How wide a tab is, in percent of Yapfast's own width (50 to 200).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width_percent: Option<u16>,
}

impl UiSetTabs {
    /// The most tabs, and bookmarks, one strip takes: a wider strip scrolls
    /// past any screen, and a plugin that opens tabs in a loop stops here.
    pub const MOST: usize = 64;
    /// The positions the strip takes.
    pub const POSITIONS: [&str; 2] = ["top", "bottom"];
    /// Where the number badges go.
    pub const NUMBERS: [&str; 3] = ["none", "left", "right"];
    /// How wide a tab may be made, in percent.
    pub const WIDTH_PERCENT: std::ops::RangeInclusive<u16> = 50..=200;
}

/// One tab, or one bookmark, of a plugin's strip. `id` is the plugin's own
/// (what its inputs name); `label` is the words on it; `room` the
/// conversation it stands for, whose icon, unread dot and mention count the
/// window draws unless `icon`, `unread` or `mentions` say otherwise; `icon`
/// one of the kit's icons or a picture's address (`https://`, from the
/// plugin's `images.web` hosts or Discord's CDN); `compact` draws the icon
/// alone; `active` lights it as the open tab; `closable` false leaves its
/// close button out; `tooltip` is what shows on hover, else the label.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TabView {
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unread: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mentions: Option<u32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub compact: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub active: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closable: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tooltip: Option<String>,
    /// A tab's own colour for its words or dot, `#rrggbb`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<String>,
}

impl TabView {
    /// The longest id, in bytes.
    pub const ID_BYTES: usize = 128;
    /// The longest label, in characters: a tab is a line.
    pub const LABEL_CHARS: usize = 64;
    /// The longest tooltip, in characters.
    pub const TOOLTIP_CHARS: usize = 200;
}

/// `ui.clear_tabs`, with `ui.modify`: takes the plugin's strip away.
/// Answers `true` (also when it had none).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiClearTabs {}

/// `ui.set_column`, with `ui.modify`: a narrow column of the plugin's own
/// between the server rail and the channel list, drawn as the rail is, with
/// the rail's tiles: a folder (its face, open, over its servers as the rail
/// nests them), a server, a line, or an item of the plugin's own (a label,
/// an icon or picture, a badge). A folder listed here stays closed in the
/// rail, its servers shown here instead, as BetterFolders does; a click on
/// a server or folder does what the rail's does, and the plugin hears
/// `column_click` for every click. One plugin's column shows at a time. The
/// column is the plugin's until `ui.clear_column` or it stops. Answers
/// `true`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiSetColumn {
    #[serde(default)]
    pub items: Vec<ColumnItem>,
    /// Whether a folder's own face shows over its servers (the default).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_faces: Option<bool>,
    /// Words for the column's tooltip when it is empty of items; the column
    /// hides without items unless `keep_open`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_open: Option<bool>,
}

impl UiSetColumn {
    /// The most items one column takes.
    pub const MOST: usize = 256;
}

/// One entry of a plugin's column: `kind` is `folder` (its `id` the folder's,
/// `discord-folder:<n>`), `server` (a server's id, bare or `discord:`),
/// `divider`, or `item` (the plugin's own: `label`, `icon` as a kit icon or
/// a picture's address, `badge` a few characters, `unread`, `selected`,
/// `tooltip`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ColumnItem {
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unread: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub selected: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tooltip: Option<String>,
    /// An item's tile colour, `#rrggbb`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<String>,
}

impl ColumnItem {
    /// The kinds an entry may be.
    pub const KINDS: [&str; 4] = ["folder", "server", "divider", "item"];
    /// The longest id, in bytes.
    pub const ID_BYTES: usize = 128;
    /// The longest label, in characters.
    pub const LABEL_CHARS: usize = 64;
    /// The longest badge, in characters.
    pub const BADGE_CHARS: usize = 4;
    /// The longest tooltip, in characters.
    pub const TOOLTIP_CHARS: usize = 200;
}

/// `ui.clear_column`, with `ui.modify`: takes the plugin's column away.
/// Answers `true` (also when it had none).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiClearColumn {}

/// `ui.open_folder`, with `ui.modify`: opens or closes one of the rail's
/// folders (`discord-folder:<n>`) as the person's click on it would, so a
/// plugin keeps the folders as it means (BetterFolders' close others, force
/// open). The window applies it and tells every plugin `folder_toggle`.
/// Answers `true`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiOpenFolder {
    pub folder: String,
    pub open: bool,
}

impl UiOpenFolder {
    /// The longest folder id, in bytes.
    pub const ID_BYTES: usize = 128;
}

/// `voice.soundboard_play`, with `voice.soundboard`: plays a soundboard
/// sound into the call the account is in, as Discord's soundboard does, so
/// everyone there hears it, and this account too. The sound must be one the
/// soundboard offers in that call (Discord's own, the call's server's, and
/// with Nitro the account's other servers'), and the account may not be
/// deafened or muted by the server: Discord's client refuses both. Answers
/// `true` once the sound is sent; Discord's own refusal later shows as the
/// soundboard's does. A leave the `voice_pre_leave` hook holds waits for the
/// sounds sent before it, as Discord's ExitSounds awaits its request.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VoiceSoundboardPlay {
    /// The sound's id, the bare snowflake.
    pub sound: String,
    /// The server the sound is from, its bare guild id; absent for one of
    /// Discord's own, and for any sound the call offers when the plugin
    /// doesn't say. A sound that isn't that server's is refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
}

/// `audio.play_builtin`, with `audio.play`: plays one of the app's own sounds
/// by name, as it plays them itself: through the person's sound set, the
/// theme's sounds and a plugin's `sounds.replace`, at Settings > Sounds'
/// volume, quiet while the call is deafened or streamer mode silences sounds.
/// `sound` is one of [`crate::account::SOUND_EVENTS`] or a Discord sound's
/// name ([`crate::account::builtin_sound`]); `volume` is a percentage of that
/// loudness, 100 when absent. Answers `true`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AudioPlayBuiltin {
    pub sound: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<u8>,
}

/// `sounds.replace`, with `sounds.replace`: what one of the app's sounds plays
/// from now on, while the plugin is on: a file (base64 in the call, one of the
/// package's sound assets, or a kept body from `http.fetch` or `files.open`),
/// another of the app's sounds (`builtin`, named as `audio.play_builtin` names
/// them), or with none of those the event's own sound, at `volume` percent of
/// it (100 when absent). It replaces the plugin's earlier answer for `event`
/// and, for this plugin, its manifest's `sounds`; a file the person picked
/// for it on the plugin's page still comes first. The plugin first in the
/// registry's order wins an event two replace. Answers `true`; a plugin that
/// stops takes its replacements with it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoundsReplace {
    /// One of [`crate::account::SOUND_EVENTS`].
    pub event: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound_base64: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub builtin: Option<String>,
}

/// `sounds.clear`, with `sounds.replace`: undoes the plugin's `sounds.replace`
/// for `event`, or for every event when absent, so the sound is what it was
/// (the manifest's `sounds`, else the app's own). Answers `true`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoundsClear {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<String>,
}

/// `ui.focus_beside`, with no capability and behind a gesture (a keybind, a
/// widget, a menu row): typing goes to the composer of the room in split
/// view (`to: "beside"`), the conversation's (`"main"`), or the other one
/// (`"other"`), as the owner's split view moves it with Ctrl+Tab. Answers
/// `true`; an error while no room shows in split view.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiFocusBeside {
    pub to: String,
}

impl UiFocusBeside {
    /// Where typing may go.
    pub const TO: [&str; 3] = ["beside", "main", "other"];
}

/// `ui.mark_beside`, with `channels.decorate`: a dot by the name of the room
/// in split view (`dot: true`), as the owner's split view marks a message
/// there while typing is on the other side, or none. Kept while the plugin
/// runs, drawn while a room shows in split view. Answers `true`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiMarkBeside {
    pub dot: bool,
}

/// `ui.fold_panes`, with `ui.modify`: the channel list (`sidebar`) and the
/// member list (`members`) fold to a sliver while the plugin runs, in place
/// of its last ask, and unroll while the pointer rests on them, as the
/// owner's folding panels did; `{}` unfolds them. The window does the
/// hover, the timing and the drawing. Answers `true`, or `{ "refused":
/// { pane: why } }` naming each pane the theme keeps from folding (a server
/// tree in place of the channel list, a member list it hides or puts on the
/// left), the others folding. Two plugins: the first in the plugin list wins
/// each pane.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiFoldPanes {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidebar: Option<PaneFoldAsk>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub members: Option<PaneFoldAsk>,
}

/// How one pane folds; each field left out is the owner's default.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaneFoldAsk {
    /// The sliver left while it's folded, [`PaneFoldAsk::WIDTH`] px: 34 for
    /// the channel list, 56 for the member list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    /// How long the pointer rests on it before it unrolls (120 ms), and how
    /// long after it leaves before it folds (300 ms).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_ms: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub close_ms: Option<u32>,
    /// Unrolled, it lies over the chat (`true`, the default) or takes its
    /// room.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub over: Option<bool>,
    /// Lying over the chat, it casts the theme's shadow on it (`true`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow: Option<bool>,
    /// How long it takes to unroll or fold (250 ms); 0 snaps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub animate_ms: Option<u32>,
    /// What the channel list's sliver shows, each on unless `false`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sliver: Option<FoldSliver>,
    /// The pin at the top of the unrolled pane (`true`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pin_button: Option<bool>,
    /// It starts pinned, open and taking its room, as the plugin kept the
    /// person's pin: a pin restored at start, with no click behind it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned: Option<bool>,
}

/// What a folded channel list's sliver shows.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FoldSliver {
    /// An unread channel's icon bright, its notch at the edge and its
    /// mentions on the icon's corner.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unread: Option<bool>,
    /// Up to three faces of who's in a voice channel under its icon.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<bool>,
    /// The open server's icon, or the logo on the DM home, where the header
    /// was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_icon: Option<bool>,
}

impl PaneFoldAsk {
    /// How wide a sliver may be.
    pub const WIDTH: std::ops::RangeInclusive<u32> = 24..=96;
    /// The longest delays and slide, in ms.
    pub const OPEN_MS: u32 = 1000;
    pub const CLOSE_MS: u32 = 1500;
    pub const ANIMATE_MS: u32 = 1000;
    /// The owner's defaults.
    pub const SIDEBAR_WIDTH: u32 = 34;
    pub const MEMBERS_WIDTH: u32 = 56;
    pub const DEFAULT_OPEN_MS: u32 = 120;
    pub const DEFAULT_CLOSE_MS: u32 = 300;
    pub const DEFAULT_ANIMATE_MS: u32 = 250;

    /// Why it can't be taken, if it can't: a width or a time out of range.
    pub fn refusal(&self, pane: &str) -> Option<String> {
        if let Some(width) = self.width
            && !Self::WIDTH.contains(&width)
        {
            return Some(format!(
                "{pane}'s width is {} to {} px",
                Self::WIDTH.start(),
                Self::WIDTH.end()
            ));
        }
        for (name, value, most) in [
            ("open_ms", self.open_ms, Self::OPEN_MS),
            ("close_ms", self.close_ms, Self::CLOSE_MS),
            ("animate_ms", self.animate_ms, Self::ANIMATE_MS),
        ] {
            if value.is_some_and(|value| value > most) {
                return Some(format!("{pane}'s {name} is 0 to {most}"));
            }
        }
        None
    }
}

/// `ui.pin_pane`, with `ui.modify` and behind a gesture (the plugin's
/// keybind, a widget, a menu row): pins a pane the plugin folds open,
/// taking its room, or unpins it so it folds again, as the pin at its top
/// does. Answers `true`; an error for a pane no plugin folds.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiPinPane {
    /// `sidebar` or `members`.
    pub pane: String,
    pub pinned: bool,
}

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
