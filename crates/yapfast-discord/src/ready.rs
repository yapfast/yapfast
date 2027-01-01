//! The parts of Discord's gateway payloads Yapfast reads. User accounts get a
//! different shape from bots, and capability bits change it further, so read
//! fields defensively.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use serde_json::Value;

use crate::{
    client,
    forum::{self, Forum, GUILD_FORUM, GUILD_MEDIA},
    notifications::{Level, Mute},
};

/// Discord serves pictures in powers of two; this covers the 80px avatar in a
/// call. Larger ones would cost memory for every person shown.
const PICTURE_SIZE: u32 = 128;

const GUILD_TEXT: u64 = 0;
const DM: u64 = 1;
const GUILD_VOICE: u64 = 2;
const GROUP_DM: u64 = 3;
const GUILD_CATEGORY: u64 = 4;
const GUILD_ANNOUNCEMENT: u64 = 5;
/// Thread channel types.
pub const ANNOUNCEMENT_THREAD: u64 = 10;
pub const PUBLIC_THREAD: u64 = 11;
pub const PRIVATE_THREAD: u64 = 12;
const GUILD_STAGE_VOICE: u64 = 13;

/// A channel flag: this account may not view the channel, whose name and
/// topic Discord sends as [`HIDDEN_NAME`]; see
/// <https://docs.discord.food/resources/channel#channel-flags>.
const OBFUSCATED: u64 = 1 << 17;
/// What Discord sends for a hidden channel's name and topic.
const HIDDEN_NAME: &str = "___hidden___";
/// The name a hidden channel shows, as Discord's client shows it.
pub const NO_ACCESS: &str = "No Access";

/// Discord's permission bits, as roles and channel overwrites carry them;
/// see <https://docs.discord.food/topics/permissions>.
pub mod permission {
    pub const CREATE_INSTANT_INVITE: u64 = 1 << 0;
    pub const KICK_MEMBERS: u64 = 1 << 1;
    pub const BAN_MEMBERS: u64 = 1 << 2;
    pub const ADMINISTRATOR: u64 = 1 << 3;
    pub const MANAGE_CHANNELS: u64 = 1 << 4;
    pub const MANAGE_GUILD: u64 = 1 << 5;
    /// Adding a reaction nobody has added to a message yet; adding to one
    /// already there needs only reading the channel's history.
    pub const ADD_REACTIONS: u64 = 1 << 6;
    pub const VIEW_AUDIT_LOG: u64 = 1 << 7;
    /// Deleting others' messages and removing their reactions.
    pub const MANAGE_MESSAGES: u64 = 1 << 13;
    pub const VIEW_CHANNEL: u64 = 1 << 10;
    pub const SEND_MESSAGES: u64 = 1 << 11;
    /// Links sent show their previews.
    pub const EMBED_LINKS: u64 = 1 << 14;
    pub const ATTACH_FILES: u64 = 1 << 15;
    pub const READ_MESSAGE_HISTORY: u64 = 1 << 16;
    pub const MENTION_EVERYONE: u64 = 1 << 17;
    pub const VIEW_GUILD_ANALYTICS: u64 = 1 << 19;
    pub const CONNECT: u64 = 1 << 20;
    pub const SPEAK: u64 = 1 << 21;
    /// Muting, deafening and moving members in voice channels; moving
    /// takes them out of voice too.
    pub const MUTE_MEMBERS: u64 = 1 << 22;
    pub const DEAFEN_MEMBERS: u64 = 1 << 23;
    pub const MOVE_MEMBERS: u64 = 1 << 24;
    pub const CHANGE_NICKNAME: u64 = 1 << 26;
    pub const MANAGE_NICKNAMES: u64 = 1 << 27;
    pub const MANAGE_ROLES: u64 = 1 << 28;
    pub const MANAGE_WEBHOOKS: u64 = 1 << 29;
    /// Changing and deleting any of a server's emoji, stickers and sounds.
    pub const MANAGE_GUILD_EXPRESSIONS: u64 = 1 << 30;
    /// Using another server's emoji, for those with Nitro.
    pub const USE_EXTERNAL_EMOJIS: u64 = 1 << 18;
    /// Editing and cancelling any of a server's scheduled events.
    pub const MANAGE_EVENTS: u64 = 1 << 33;
    /// Seeing every private thread, and sending in locked ones.
    pub const MANAGE_THREADS: u64 = 1 << 34;
    pub const CREATE_PUBLIC_THREADS: u64 = 1 << 35;
    pub const CREATE_PRIVATE_THREADS: u64 = 1 << 36;
    /// Sending another server's stickers, for those with Nitro.
    pub const USE_EXTERNAL_STICKERS: u64 = 1 << 37;
    pub const SEND_MESSAGES_IN_THREADS: u64 = 1 << 38;
    /// Timing members out.
    pub const MODERATE_MEMBERS: u64 = 1 << 40;
    /// Playing the soundboard's sounds in voice channels, with `SPEAK`.
    pub const USE_SOUNDBOARD: u64 = 1 << 42;
    /// Adding emoji, stickers and sounds, and changing one's own.
    pub const CREATE_GUILD_EXPRESSIONS: u64 = 1 << 43;
    /// Creating scheduled events, and editing and cancelling one's own.
    pub const CREATE_EVENTS: u64 = 1 << 44;
    /// Playing other servers' sounds, for those with Nitro.
    pub const USE_EXTERNAL_SOUNDS: u64 = 1 << 45;
    /// Sending voice messages, which Discord's client asks in a server's
    /// channels and not in DMs.
    pub const SEND_VOICE_MESSAGES: u64 = 1 << 46;
    /// Posting polls, besides sending messages.
    pub const SEND_POLLS: u64 = 1 << 49;
    /// Pinning messages and unpinning them, which `MANAGE_MESSAGES` once gave.
    pub const PIN_MESSAGES: u64 = 1 << 51;
    /// Sending without waiting out a channel's slowmode, which
    /// `MANAGE_MESSAGES` and `MANAGE_CHANNELS` give too.
    pub const BYPASS_SLOWMODE: u64 = 1 << 52;
    /// Every permission, as the owner and administrators hold.
    pub const ALL: u64 = u64::MAX;
    /// Any of these opens a server's settings, as Discord's client has it
    /// in `canAccessGuildSettings`.
    pub const SETTINGS: u64 = MANAGE_GUILD
        | MANAGE_ROLES
        | ADMINISTRATOR
        | BAN_MEMBERS
        | MANAGE_NICKNAMES
        | CREATE_GUILD_EXPRESSIONS
        | MANAGE_GUILD_EXPRESSIONS
        | MANAGE_WEBHOOKS
        | VIEW_AUDIT_LOG
        | VIEW_GUILD_ANALYTICS;
}

use permission::{
    ADMINISTRATOR, CONNECT, MANAGE_THREADS, MENTION_EVERYONE, SEND_MESSAGES,
    SEND_MESSAGES_IN_THREADS, VIEW_CHANNEL,
};

/// A member's timeout: until it ends, Discord leaves them only viewing
/// channels and reading their history, unless they own the server or are
/// administrators.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Timeout {
    pub user: String,
    /// When it ends, in Unix milliseconds.
    pub until: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Server {
    pub id: String,
    pub name: String,
    /// The address of the server's icon, if it has one.
    pub icon: Option<String>,
    /// The address of its banner, if it has one.
    pub banner: Option<String>,
    /// The tag its members can wear, if it offers one.
    #[serde(default)]
    pub tag: Option<crate::message::Tag>,
    /// Its vanity invite code, from `vanity_url_code`, if it has one:
    /// `https://discord.gg/{code}` invites to it without a new invite.
    #[serde(default)]
    pub vanity_url: Option<String>,
    /// How many members it has, as of READY or GUILD_CREATE.
    pub member_count: Option<u64>,
    /// Text and announcement channels, in Discord's order.
    pub text_channels: Vec<Channel>,
    pub voice_channels: Vec<Channel>,
    /// The threads Yapfast knows of in its text and announcement channels,
    /// the newest first: those this account joined that are still active,
    /// which Discord sends, and others it opened. Each has
    /// [`Channel::thread`], and its channel for [`Channel::parent`].
    #[serde(default)]
    pub threads: Arc<Vec<Channel>>,
    // The categories, roles and emoji are shared, as the channels' overwrites
    // are: a change to the server copies it while a snapshot holds it, and
    // they're most of a large server.
    /// Categories by id, which group and order the channels in them.
    pub categories: Arc<HashMap<String, Category>>,
    pub owner_id: Option<String>,
    /// Each role's permission bits, by role id. The @everyone role has the
    /// server's id.
    pub roles: Arc<HashMap<String, u64>>,
    /// Role names by id, for mentions.
    pub role_names: Arc<HashMap<String, String>>,
    /// The position and RGB colour of each coloured role, by id.
    pub role_colors: Arc<HashMap<String, (i64, u32)>>,
    /// The second colour of each role whose name is a gradient (its
    /// `colors.secondary_color`), by id: names run from the role's colour
    /// to this one.
    #[serde(default)]
    pub role_gradients: Arc<HashMap<String, (u32, Option<u32>)>>,
    /// The address of the picture of each role that has one, which a member
    /// list draws by the role's name.
    #[serde(default)]
    pub role_icons: Arc<HashMap<String, Arc<str>>>,
    /// Each role's position, by id: higher roles list first.
    pub role_positions: Arc<HashMap<String, i64>>,
    /// Roles anyone may mention, by id.
    pub mentionable_roles: Arc<HashSet<String>>,
    /// Roles an integration such as a bot or boosting manages, by id: nobody
    /// grants or takes them by hand.
    #[serde(default)]
    pub managed_roles: Arc<HashSet<String>>,
    /// Roles whose members a member list shows apart (`hoist`), by id.
    #[serde(default)]
    pub hoisted_roles: Arc<HashSet<String>>,
    /// Which messages notify its members unless they choose: Discord's
    /// `default_message_notifications`.
    #[serde(default)]
    pub default_level: Level,
    /// The server turned forwarding its messages off, a feature it lists
    /// as `FORWARDING_DISABLED`.
    #[serde(default)]
    pub forwarding_disabled: bool,
    /// Verified or Partnered, which Discord's client won't give away.
    #[serde(default)]
    pub verified: bool,
    /// A Community server, where the channel list may list only the
    /// channels this account follows; see
    /// [`crate::marked::MarkedServer::follows_only`].
    #[serde(default)]
    pub community: bool,
    /// Server onboarding is active with prompts (`GUILD_ONBOARDING` and
    /// `GUILD_ONBOARDING_HAS_PROMPTS`).
    #[serde(default)]
    pub onboarding: bool,
    /// Membership verification / rules screening is enabled
    /// (`MEMBER_VERIFICATION_GATE_ENABLED`).
    #[serde(default)]
    pub member_verification: bool,
    /// Its invites are paused with no end, a feature it lists as
    /// `INVITES_DISABLED`; see [`Server::invites_paused`].
    #[serde(default)]
    pub invites_disabled: bool,
    /// When its invites resume, in Unix seconds, while its Security
    /// Actions pause them for a while: its `incidents_data`.
    #[serde(default)]
    pub invites_paused_until: Option<u64>,
    /// The channel its rules are in, from `rules_channel_id`.
    #[serde(default)]
    pub rules_channel: Option<String>,
    /// Its inactive voice channel, from `afk_channel_id`, which Discord's
    /// server list leaves out of who is in voice.
    #[serde(default)]
    pub afk_channel: Option<String>,
    /// This account's timeout here while it lasts, set on a copy of the
    /// server when the service publishes it; see [`crate::marked`] for the
    /// rest of what's this account's.
    #[serde(default)]
    pub my_timeout: Option<Timeout>,
    /// Its boost level, from 0 to 3, which raises everyone's upload limit
    /// in it; see [`crate::api::upload_limit`].
    pub premium_tier: u8,
    /// Marked explicit or age-restricted as a whole (`nsfw_level` 1 or 3),
    /// which lets age-restricted commands into all its channels.
    #[serde(default)]
    pub age_restricted: bool,
    /// Whether its boosts, or Discord, let its roles have icons: the
    /// `ROLE_ICONS` feature, which boost level 2 gives. Discord keeps a
    /// role's icon after a server loses it, so without this a member list
    /// would go on drawing icons the client doesn't.
    #[serde(default)]
    pub role_icons_allowed: bool,
    /// Whether its roles' names may be gradients: the
    /// `ENHANCED_ROLE_COLORS` feature, a boost perk. Discord's client draws
    /// a role's second colour only while the server has it, and keeps the
    /// colours on the role after it goes.
    #[serde(default)]
    pub role_gradients_allowed: bool,
    /// What its owner chose about the member list's Activity panel; see
    /// [`crate::activity_feed::shown_in`].
    pub activity_feed: Option<bool>,
    /// 1 when its moderators need two-factor authentication, which its
    /// owner then needs to delete it or give it away.
    #[serde(default)]
    pub mfa_level: u8,
    /// Its custom emoji, by name.
    pub emojis: Arc<Vec<Emoji>>,
    /// Its stickers, as READY or GUILD_CREATE gives them, which the sticker
    /// picker offers.
    #[serde(default)]
    pub stickers: Arc<Vec<crate::stickers::Sticker>>,
    /// Its scheduled events that haven't ended, soonest first, which its
    /// header counts; see [`ScheduledEvent`].
    #[serde(default)]
    pub events: Arc<Vec<ScheduledEvent>>,
    /// How many boosts it has, and whether its owner shows the progress bar
    /// toward the next goal at the top of its channel list.
    #[serde(default)]
    pub boosts: u32,
    #[serde(default)]
    pub boost_bar: bool,
    /// When this account joined it, as Discord's ISO 8601 time.
    pub joined_at: Option<String>,
    /// Out of reach in a Discord outage: still listed, with what was last
    /// known of it, until Discord sends it again. Not saved, since the next
    /// start learns afresh.
    #[serde(skip)]
    pub unavailable: bool,
}

/// A server's custom emoji.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Emoji {
    pub id: String,
    pub name: String,
    pub animated: bool,
    /// Usable: a server that loses boosts keeps emoji it no longer has room for,
    /// unavailable.
    pub available: bool,
}

/// A server's scheduled event, which the header's "N Events" row counts and
/// lists; see <https://docs.discord.food/resources/guild-scheduled-event>.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ScheduledEvent {
    pub id: String,
    pub name: String,
    /// When it starts, as Discord's ISO 8601 time.
    pub start: String,
    /// When it ends, for one with an end.
    pub end: Option<String>,
    /// 1 scheduled, 2 active, 3 completed, 4 canceled.
    pub status: u8,
    /// Where it is, for one outside Discord, or the name of its channel.
    pub location: Option<String>,
    /// The channel of one in a voice or stage channel.
    pub channel: Option<String>,
    /// How many are interested.
    pub interested: u64,
}

impl ScheduledEvent {
    /// A guild scheduled event object, from a guild object, the REST API or
    /// a GUILD_SCHEDULED_EVENT_* dispatch.
    pub fn parse(value: &Value) -> Option<Self> {
        Some(Self {
            id: value["id"].as_str()?.to_owned(),
            name: value["name"].as_str()?.to_owned(),
            start: value["scheduled_start_time"].as_str()?.to_owned(),
            end: value["scheduled_end_time"].as_str().map(str::to_owned),
            status: value["status"]
                .as_u64()
                .map_or(1, |status| u8::try_from(status).unwrap_or(1)),
            location: value["entity_metadata"]["location"]
                .as_str()
                .map(str::to_owned),
            channel: value["channel_id"].as_str().map(str::to_owned),
            interested: value["user_count"].as_u64().unwrap_or(0),
        })
    }

    /// Scheduled or under way: the events Discord counts.
    pub fn counts(&self) -> bool {
        matches!(self.status, 1 | 2)
    }
}

/// A server's scheduled events that count, soonest first, from a guild
/// object's `guild_scheduled_events`.
pub fn scheduled_events(list: &Value) -> Vec<ScheduledEvent> {
    let mut events: Vec<ScheduledEvent> = list
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(ScheduledEvent::parse)
        .filter(ScheduledEvent::counts)
        .collect();
    events.sort_by(|a, b| a.start.cmp(&b.start));
    events
}

/// A server's emoji list, from a guild object or GUILD_EMOJIS_UPDATE.
pub fn emojis(list: &Value) -> Vec<Emoji> {
    let mut emojis: Vec<Emoji> = list
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|emoji| {
            Some(Emoji {
                id: emoji["id"].as_str()?.to_owned(),
                name: emoji["name"].as_str()?.to_owned(),
                animated: emoji["animated"].as_bool().unwrap_or(false),
                available: emoji["available"].as_bool().unwrap_or(true),
            })
        })
        .collect();
    emojis.sort_by_cached_key(|emoji| emoji.name.to_lowercase());
    emojis
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Channel {
    /// Discord's channel type, which an app's channel menu filters by.
    #[serde(default)]
    pub channel_type: Option<u8>,
    pub id: String,
    pub name: String,
    pub position: i64,
    /// The category the channel sits in.
    pub parent: Option<String>,
    /// What the channel is for, in Discord's markup, as its header shows
    /// it; shared by the server's copies.
    #[serde(default)]
    pub topic: Option<Arc<str>>,
    pub overwrites: Arc<Vec<Overwrite>>,
    /// What a thread has besides; none for a channel.
    #[serde(default)]
    pub thread: Option<Box<Thread>>,
    /// An announcement channel, whose threads are announcement threads and
    /// never private.
    #[serde(default)]
    pub announcement: bool,
    /// How many minutes of quiet archive a thread started here, as the
    /// channel's `default_auto_archive_duration` says; 0 when it doesn't.
    #[serde(default)]
    pub archive_after: u16,
    /// What a forum has besides, whose messages are its posts' own; none
    /// for another channel.
    #[serde(default)]
    pub forum: Option<Box<Forum>>,
    /// How many seconds each member waits between messages here, as
    /// `rate_limit_per_user` says; 0 without slowmode.
    #[serde(default)]
    pub slowmode: u32,
    /// A stage channel, among the voice channels, where no join sound plays.
    #[serde(default)]
    pub stage: bool,
    /// The participant limit of a regular voice channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice_limit: Option<std::num::NonZeroU8>,
    /// A voice channel's bitrate, in bit/s.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bitrate: Option<u32>,
    /// A media channel: a forum whose posts lead with pictures and videos.
    #[serde(default)]
    pub media: bool,
    /// Age-restricted, as its `nsfw` says.
    #[serde(default)]
    pub nsfw: bool,
    /// Hidden from this account, as Discord marks it with the
    /// `OBFUSCATED` flag; its name is [`NO_ACCESS`] and it has no topic.
    #[serde(default)]
    pub obfuscated: bool,
}

/// What a thread has that a channel doesn't; see
/// <https://docs.discord.food/topics/threads>.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Thread {
    /// Who started it.
    pub owner: Option<String>,
    /// Only those in it, and those who may manage threads, see it.
    pub private: bool,
    /// Closed for inactivity or by hand: Discord stops listing it until a
    /// message opens it again.
    pub archived: bool,
    /// Only those who may manage threads write in it or open it again.
    pub locked: bool,
    /// This account is a member, so it lists under its channel.
    pub joined: bool,
    /// This account's mute in it, from its thread member.
    pub mute: Mute,
    /// Which of its messages notify this account, from its thread member's
    /// flags; none for its channel's.
    pub level: Option<Level>,
    /// Its messages after the first, as Discord counts them.
    pub messages: u64,
    /// The snowflake of its newest message, or 0 before it has one.
    #[serde(default)]
    pub last_message: u64,
    /// How many minutes of quiet archive it, from its `auto_archive_duration`;
    /// 0 when Discord didn't say.
    #[serde(default)]
    pub archive_after: u16,
    /// When it was last archived or opened again, in Unix milliseconds, from
    /// its `archive_timestamp`; 0 when Discord didn't say.
    #[serde(default)]
    pub archive_changed: u64,
    /// How many are in it, as Discord counts them: up to 50.
    #[serde(default)]
    pub members: u32,
    /// A few of those in it, by user id, as Discord picks them: the first
    /// [`MEMBER_PREVIEW`], which a list of threads shows.
    #[serde(default)]
    pub member_preview: Vec<String>,
    /// A forum post's tags, by id, and whether it's pinned to the top.
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub pinned: bool,
    /// Its newest message, as a list of threads shows it, while Yapfast knows
    /// it: Discord sends it with a server's active threads, and Yapfast follows
    /// the messages that come after.
    #[serde(skip)]
    pub recent: Option<Arc<Recent>>,
}

/// A thread's newest message, as a list of threads shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Recent {
    /// Its snowflake.
    pub id: u64,
    /// Its author, by user id.
    pub author: String,
    /// Its text in Discord's markup, cut to [`RECENT_TEXT`] bytes.
    pub content: String,
}

/// How much of a thread's newest message Yapfast keeps: more than a list's
/// row shows on one line.
pub const RECENT_TEXT: usize = 200;

/// How many of a thread's members Yapfast keeps, as a list of threads shows
/// their avatars.
pub const MEMBER_PREVIEW: usize = 3;

/// The first [`MEMBER_PREVIEW`] ids of a `member_ids_preview`.
pub fn member_preview(ids: &Value) -> Option<Vec<String>> {
    Some(
        ids.as_array()?
            .iter()
            .filter_map(Value::as_str)
            .take(MEMBER_PREVIEW)
            .map(str::to_owned)
            .collect(),
    )
}

impl Recent {
    /// A message object as a thread's newest message; none for one without
    /// an author.
    pub fn of(message: &Value) -> Option<Self> {
        let mut content = message["content"].as_str().unwrap_or_default().to_owned();
        if content.len() > RECENT_TEXT {
            let mut end = RECENT_TEXT;
            while !content.is_char_boundary(end) {
                end -= 1;
            }
            content.truncate(end);
        }
        Some(Self {
            id: snowflake(message["id"].as_str()?),
            author: message["author"]["id"].as_str()?.to_owned(),
            content,
        })
    }
}

/// A snowflake as a number; 0 for none.
fn snowflake(id: &str) -> u64 {
    id.parse().unwrap_or_default()
}

/// Thread member flags that choose its notifications.
const THREAD_ALL_MESSAGES: u64 = 1 << 1;
const THREAD_ONLY_MENTIONS: u64 = 1 << 2;
const THREAD_NO_MESSAGES: u64 = 1 << 3;

impl Thread {
    /// Takes this account's thread member object: it's in the thread, and
    /// these are its settings there.
    pub fn join(&mut self, member: &Value) {
        self.joined = true;
        self.mute = Mute::read(member);
        let flags = member["flags"].as_u64().unwrap_or_default();
        self.level = if flags & THREAD_ALL_MESSAGES != 0 {
            Some(Level::All)
        } else if flags & THREAD_ONLY_MENTIONS != 0 {
            Some(Level::Mentions)
        } else if flags & THREAD_NO_MESSAGES != 0 {
            Some(Level::Nothing)
        } else {
            None
        };
    }

    /// This account left it, or was taken out.
    pub fn leave(&mut self) {
        self.joined = false;
        self.mute = Mute::default();
        self.level = None;
    }

    /// Takes in a message sent in it, which is its newest.
    pub fn sent(&mut self, message: &Value) {
        let Some(recent) = Recent::of(message).filter(|recent| recent.id >= self.last_message)
        else {
            return;
        };
        self.last_message = recent.id;
        self.recent = Some(Arc::new(recent));
    }

    /// When the thread `id` goes quiet, in Unix milliseconds: its
    /// [`Thread::archive_after`] after its newest message, its start or its
    /// last archiving or opening, whichever came last. Discord's client
    /// stops listing a thread under its channel then, unless it's unread,
    /// mentions this account or is on screen, rather than wait for Discord
    /// to archive it. Never for a thread without an archive duration.
    pub fn quiet_at(&self, id: &str) -> u64 {
        if self.archive_after == 0 {
            return u64::MAX;
        }
        let newest = match self.last_message {
            0 => snowflake(id),
            last => last,
        };
        let newest = (newest >> 22) + crate::message::DISCORD_EPOCH_MS;
        newest.max(self.archive_changed) + u64::from(self.archive_after) * 60_000
    }
}

/// Where a channel or category goes in its server's list: its position,
/// and for a channel moving to another category, that category, none for
/// none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placement {
    pub id: String,
    pub position: i64,
    pub parent: Option<Option<String>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Category {
    pub name: String,
    pub position: i64,
    /// Who may see and manage it, as a channel's overwrites say.
    #[serde(default)]
    pub overwrites: Arc<Vec<Overwrite>>,
}

/// What an account may do in a channel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Access {
    /// Connect to a voice channel, or send in a text channel.
    #[default]
    Join,
    /// Visible but closed: a voice channel shows a lock, as in Discord, and a
    /// text channel can only be read.
    Locked,
    /// Hidden from this account by the server's permissions.
    Hidden,
}

/// Whose messages an account may delete in a channel, as Discord's client
/// offers it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Deletes {
    /// Its own, as in a DM.
    #[default]
    Own,
    /// Anyone's, with Manage Messages.
    Any,
    /// None: the channel is an archived thread it may not open again.
    None,
}

impl Deletes {
    /// Whether `me` may delete `message`: it's theirs, or answers their
    /// command, unless they may delete anyone's; and Discord lets it be
    /// deleted at all.
    pub fn allow(self, message: &crate::message::Message, me: &str) -> bool {
        !message.undeletable
            && match self {
                Deletes::Any => true,
                Deletes::Own => message.author_id == me || message.invoker.as_deref() == Some(me),
                Deletes::None => false,
            }
    }
}

/// Where DMs and group DMs sit in place of a server, as in Discord's links.
pub const PRIVATE: &str = "@me";

/// A DM or group DM.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Private {
    pub id: String,
    pub group: bool,
    /// A group DM's own name, if it was given one.
    pub name: Option<String>,
    /// The address of a group DM's icon, if it has one.
    pub icon: Option<String>,
    /// Everyone in it besides this account.
    pub recipients: Vec<String>,
    /// Who made a group DM, whom its member list crowns.
    pub owner: Option<String>,
    /// A message request: someone outside this account's DMs wrote, and it
    /// waits to be accepted or ignored.
    pub request: bool,
    /// A request Discord thinks is spam.
    pub spam: bool,
}

/// Sorts Discord snowflake ids numerically ascending (falling back to
/// lexicographical order for non-numeric test ids) and removes duplicates.
pub fn sort_snowflakes(ids: &mut Vec<String>) {
    ids.sort_by(|a, b| match (a.parse::<u64>(), b.parse::<u64>()) {
        (Ok(a), Ok(b)) => a.cmp(&b),
        (Ok(_), Err(_)) => std::cmp::Ordering::Less,
        (Err(_), Ok(_)) => std::cmp::Ordering::Greater,
        (Err(_), Err(_)) => a.cmp(b),
    });
    ids.dedup();
}

/// A DM or group DM, or a message request, from a channel object.
pub fn private_channel(channel: &Value) -> Option<Private> {
    let group = match channel["type"].as_u64() {
        Some(DM) => false,
        Some(GROUP_DM) => true,
        _ => return None,
    };
    let spam = channel["is_spam"] == true;
    let id = channel["id"].as_str()?.to_owned();
    // With deduplicated users, READY gives ids and lists the users apart.
    let mut recipients: Vec<String> = match channel["recipient_ids"].as_array() {
        Some(ids) => ids
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        None => channel["recipients"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|user| user["id"].as_str().map(str::to_owned))
            .collect(),
    };
    sort_snowflakes(&mut recipients);
    Some(Private {
        group,
        name: channel["name"]
            .as_str()
            .filter(|name| !name.is_empty())
            .map(str::to_owned),
        icon: channel["icon"]
            .as_str()
            .filter(|hash| !hash.is_empty())
            .map(|hash| {
                format!(
                    "{}/channel-icons/{id}/{hash}.png?size={PICTURE_SIZE}",
                    cdn()
                )
            }),
        recipients,
        owner: group
            .then(|| channel["owner_id"].as_str().map(str::to_owned))
            .flatten(),
        request: spam || channel["is_message_request"] == true,
        spam,
        id,
    })
}

/// A channel's change to the permissions of one role or member.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Overwrite {
    pub id: String,
    pub member: bool,
    pub allow: u64,
    pub deny: u64,
}

impl Server {
    /// Keeps `event` as a GUILD_SCHEDULED_EVENT_CREATE or _UPDATE gives it, or
    /// forgets it for a delete or one that no longer counts.
    pub fn put_event(&mut self, event: ScheduledEvent, deleted: bool) {
        let events = Arc::make_mut(&mut self.events);
        events.retain(|known| known.id != event.id);
        if !deleted && event.counts() {
            events.push(event);
            events.sort_by(|a, b| a.start.cmp(&b.start));
        }
    }

    /// The parent whose member list a text-channel thread shares. Forum
    /// posts have their own lists.
    pub fn member_list_parent(&self, channel: &str) -> Option<&Channel> {
        let channel = self.channel(channel)?;
        channel.thread.as_ref()?;
        self.parent(channel).filter(|parent| parent.forum.is_none())
    }

    /// Key for a member list: a unique key for a forum post, else
    /// shared by channels with the same readers: `everyone` when @everyone sees
    /// it and no overwrite hides it, else a hash of the overwrites that allow
    /// or deny seeing it. Discord's client works it out the same way.
    pub fn readers(&self, channel: &str) -> String {
        let Some(mut channel) = self.channel(channel) else {
            return format!("channel:{channel}");
        };
        // Forum posts have their own participant lists, keyed by post id.
        // Text-channel threads list their parent channel's readers.
        if let Some(parent) = channel.thread.as_ref().and_then(|_| self.parent(channel)) {
            if parent.forum.is_some() {
                return format!("thread:{}", channel.id);
            }
            channel = parent;
        }
        // Without the server's roles, @everyone is taken to see channels,
        // as it does on most servers.
        let everyone_sees = self
            .roles
            .get(&self.id)
            .is_none_or(|permissions| permissions & VIEW_CHANNEL != 0);
        let hidden = channel
            .overwrites
            .iter()
            .any(|overwrite| overwrite.deny & VIEW_CHANNEL != 0);
        if everyone_sees && !hidden {
            return "everyone".into();
        }
        let mut readers: Vec<String> = channel
            .overwrites
            .iter()
            .filter_map(|overwrite| {
                if overwrite.allow & VIEW_CHANNEL != 0 {
                    Some(format!("allow:{}", overwrite.id))
                } else if overwrite.deny & VIEW_CHANNEL != 0 {
                    Some(format!("deny:{}", overwrite.id))
                } else {
                    None
                }
            })
            .collect();
        readers.sort();
        murmur3(readers.join(",").as_bytes()).to_string()
    }

    /// Whether `user`, holding `roles`, can see `channel` and connect to it,
    /// or send in it for a text channel. Computed as Discord does: the roles'
    /// permissions, then the channel's overwrites for @everyone, for the roles,
    /// and for the member.
    pub fn access(&self, channel: &Channel, user: &str, roles: &[String]) -> Access {
        // Discord says so itself.
        if channel.obfuscated {
            return Access::Hidden;
        }
        // Without the server's roles there is nothing to decide with.
        if self.roles.is_empty() {
            return Access::Join;
        }
        let permissions = self.channel_permissions(channel, user, roles);
        if let Some(thread) = &channel.thread {
            let manages = permissions & MANAGE_THREADS != 0;
            return if permissions & VIEW_CHANNEL == 0
                || thread.private && !thread.joined && !manages
            {
                Access::Hidden
            } else if permissions & SEND_MESSAGES_IN_THREADS == 0 || thread.locked && !manages {
                Access::Locked
            } else {
                Access::Join
            };
        }
        let act = if self.text_channels.iter().any(|text| text.id == channel.id) {
            SEND_MESSAGES
        } else {
            CONNECT
        };
        if permissions & VIEW_CHANNEL == 0 {
            Access::Hidden
        } else if permissions & act == 0 {
            Access::Locked
        } else {
            Access::Join
        }
    }

    /// Whether @everyone is kept out of `channel`, which Discord's client
    /// marks with a lock on its icon: the channel's own overwrite for
    /// @everyone denies viewing it, or for a voice or stage channel,
    /// @everyone may not connect to it. Other roles may still be let in.
    pub fn private(&self, channel: &Channel) -> bool {
        let everyone = channel
            .overwrites
            .iter()
            .find(|overwrite| !overwrite.member && overwrite.id == self.id);
        if everyone.is_some_and(|overwrite| overwrite.deny & VIEW_CHANNEL != 0) {
            return true;
        }
        let voice = self
            .voice_channels
            .iter()
            .any(|voice| voice.id == channel.id);
        // Without the server's roles, @everyone is taken to connect.
        voice
            && self.roles.get(&self.id).is_some_and(|base| {
                let connects =
                    everyone.map_or(*base, |overwrite| *base & !overwrite.deny | overwrite.allow);
                connects & CONNECT == 0
            })
    }

    /// Whether `user`, holding `roles`, may send in `channel`'s text. A voice
    /// channel's chat asks this apart from [`Self::access`], which is about
    /// connecting to it.
    pub fn may_send(&self, channel: &Channel, user: &str, roles: &[String]) -> bool {
        self.roles.is_empty() || self.channel_permissions(channel, user, roles) & SEND_MESSAGES != 0
    }

    /// Whether `user`, holding `roles`, may attach files in `channel`.
    pub fn may_attach(&self, channel: &Channel, user: &str, roles: &[String]) -> bool {
        self.roles.is_empty()
            || self.channel_permissions(channel, user, roles) & permission::ATTACH_FILES != 0
    }

    /// Whether `user`, holding `roles`, waits out `channel`'s slowmode
    /// between messages, as those who may bypass it don't.
    pub fn slowed(&self, channel: &Channel, user: &str, roles: &[String]) -> bool {
        use permission::{BYPASS_SLOWMODE, MANAGE_CHANNELS, MANAGE_MESSAGES};
        channel.slowmode > 0
            && self.channel_permissions(channel, user, roles)
                & (BYPASS_SLOWMODE | MANAGE_MESSAGES | MANAGE_CHANNELS)
                == 0
    }

    /// Whether `user`, holding `roles`, may forward `channel`'s messages, as
    /// Discord's client allows: the server lets its messages be forwarded,
    /// and they may read the channel's history. Without the server's roles,
    /// only the first is known.
    pub fn forwards_from(&self, channel: &Channel, user: &str, roles: &[String]) -> bool {
        !self.forwarding_disabled
            && (self.roles.is_empty()
                || self.channel_permissions(channel, user, roles)
                    & permission::READ_MESSAGE_HISTORY
                    != 0)
    }

    /// Whose messages `user`, holding `roles`, may delete in `channel`, as
    /// Discord's client decides: anyone's with Manage Messages, and none in
    /// an archived thread that's locked, or that they couldn't open again
    /// by sending in it. Without the server's roles, their own.
    pub fn deletes(&self, channel: &Channel, user: &str, roles: &[String]) -> Deletes {
        let permissions = self.channel_permissions(channel, user, roles);
        let reopens = SEND_MESSAGES | SEND_MESSAGES_IN_THREADS;
        match &channel.thread {
            Some(thread)
                if thread.archived
                    && (thread.locked
                        || !self.roles.is_empty() && permissions & reopens != reopens) =>
            {
                Deletes::None
            }
            _ if permissions & permission::MANAGE_MESSAGES != 0 => Deletes::Any,
            _ => Deletes::Own,
        }
    }

    /// Adds or replaces a channel or thread from a channel object.
    pub fn put_channel(&mut self, channel: &Value) {
        let Some(id) = channel["id"].as_str() else {
            return;
        };
        if is_thread(channel) {
            self.put_thread(channel);
            return;
        }
        self.forget(id);
        self.add_channel(channel);
        self.sort_channels();
    }

    /// Adds a channel or category from a channel object, where the lists
    /// end: one not known yet, for [`Self::sort_channels`] to place.
    fn add_channel(&mut self, channel: &Value) {
        let Some(id) = channel["id"].as_str() else {
            return;
        };
        match channel["type"].as_u64() {
            // A forum or media channel lists among the text channels, as in
            // Discord's client.
            Some(GUILD_TEXT | GUILD_ANNOUNCEMENT | GUILD_FORUM | GUILD_MEDIA) => {
                if let Some(channel) = parse_channel(channel) {
                    self.text_channels.push(channel);
                }
            }
            Some(GUILD_VOICE | GUILD_STAGE_VOICE) => {
                if let Some(channel) = parse_channel(channel) {
                    self.voice_channels.push(channel);
                }
            }
            Some(GUILD_CATEGORY) => {
                Arc::make_mut(&mut self.categories).insert(
                    id.to_owned(),
                    Category {
                        name: shown_name(channel, obfuscated(channel)),
                        position: channel["position"].as_i64().unwrap_or_default(),
                        overwrites: Arc::new(overwrites(channel)),
                    },
                );
            }
            _ => {}
        }
    }

    /// Puts channels and categories where `placements` say, as the
    /// CHANNEL_UPDATE for each would, and gives where they were.
    pub fn place(&mut self, placements: &[Placement]) -> Vec<Placement> {
        let mut was = Vec::with_capacity(placements.len());
        for placement in placements {
            let id = placement.id.as_str();
            if let Some(channel) = self
                .text_channels
                .iter_mut()
                .chain(&mut self.voice_channels)
                .find(|channel| channel.id == id)
            {
                was.push(Placement {
                    id: id.to_owned(),
                    position: std::mem::replace(&mut channel.position, placement.position),
                    parent: placement
                        .parent
                        .clone()
                        .map(|parent| std::mem::replace(&mut channel.parent, parent)),
                });
            } else if self.categories.contains_key(id)
                && let Some(category) = Arc::make_mut(&mut self.categories).get_mut(id)
            {
                was.push(Placement {
                    id: id.to_owned(),
                    position: std::mem::replace(&mut category.position, placement.position),
                    parent: None,
                });
            }
        }
        self.sort_channels();
        was
    }

    /// Removes a deleted channel, category or thread, and a channel's
    /// threads.
    pub fn remove_channel(&mut self, id: &str) {
        self.forget(id);
        if !self
            .threads
            .iter()
            .any(|thread| thread.id == id || thread.parent.as_deref() == Some(id))
        {
            return;
        }
        Arc::make_mut(&mut self.threads)
            .retain(|thread| thread.id != id && thread.parent.as_deref() != Some(id));
    }

    /// Takes a channel or category out of the lists, leaving its threads.
    fn forget(&mut self, id: &str) {
        self.text_channels.retain(|channel| channel.id != id);
        self.voice_channels.retain(|channel| channel.id != id);
        // Only a category's: a snapshot may share them, and they'd be copied.
        if self.categories.contains_key(id) {
            Arc::make_mut(&mut self.categories).remove(id);
        }
    }

    /// Adds or replaces a thread from a channel object. One without
    /// this account's thread member keeps whether it's in it, as
    /// THREAD_UPDATE leaves the member out.
    pub fn put_thread(&mut self, value: &Value) {
        let Some(mut thread) = parse_thread(value) else {
            return;
        };
        let known = self.threads.iter().position(|known| known.id == thread.id);
        if let Some(known) = known.map(|at| Arc::make_mut(&mut self.threads).remove(at))
            && let Some(was) = known.thread
            && let Some(details) = thread.thread.as_deref_mut()
        {
            if !details.joined {
                details.joined = was.joined;
                details.mute = was.mute;
                details.level = was.level;
            }
            // An update from an older payload doesn't count backwards.
            details.messages = details.messages.max(was.messages);
            if was.last_message >= details.last_message {
                details.last_message = was.last_message;
                details.recent = was.recent;
            }
            if details.member_preview.is_empty() {
                details.member_preview = was.member_preview;
            }
            if details.archive_after == 0 {
                details.archive_after = was.archive_after;
            }
            if details.archive_changed == 0 {
                details.archive_changed = was.archive_changed;
            }
        }
        // The newest first: a later thread has a larger snowflake.
        let order = |channel: &Channel| std::cmp::Reverse(channel.id.parse::<u64>().unwrap_or(0));
        let at = self
            .threads
            .partition_point(|known| order(known) < order(&thread));
        Arc::make_mut(&mut self.threads).insert(at, thread);
    }

    /// A known thread, to change.
    pub fn thread_mut(&mut self, id: &str) -> Option<&mut Thread> {
        let at = self.threads.iter().position(|thread| thread.id == id)?;
        Arc::make_mut(&mut self.threads)[at].thread.as_deref_mut()
    }

    /// A text or voice channel, or a thread, by id.
    pub fn channel(&self, id: &str) -> Option<&Channel> {
        self.text_channels
            .iter()
            .chain(&self.voice_channels)
            .chain(self.threads.iter())
            .find(|channel| channel.id == id)
    }

    /// The channel a thread is in.
    pub fn parent(&self, thread: &Channel) -> Option<&Channel> {
        let parent = thread.parent.as_deref()?;
        self.text_channels
            .iter()
            .find(|channel| channel.id == parent)
    }

    /// The channel's category, if it has one this server still lists; a
    /// thread's is its channel's.
    pub fn category(&self, channel: &Channel) -> Option<&Category> {
        let channel = match &channel.thread {
            Some(_) => self.parent(channel)?,
            None => channel,
        };
        self.categories.get(channel.parent.as_ref()?)
    }

    /// Where a channel's category comes in Discord's order: channels outside
    /// categories first, then each category by position.
    pub fn category_order(&self, channel: &Channel) -> (bool, i64, String) {
        match self.category(channel) {
            Some(category) => (
                true,
                category.position,
                channel.parent.clone().unwrap_or_default(),
            ),
            None => (false, 0, String::new()),
        }
    }

    /// Discord's order: by category, then by position.
    fn sort_channels(&mut self) {
        let text = self.order(&self.text_channels);
        let voice = self.order(&self.voice_channels);
        permute(&mut self.text_channels, text);
        permute(&mut self.voice_channels, voice);
    }

    /// Where each of `channels` was, in Discord's order: the keys borrow
    /// their ids, as [`Self::category_order`]'s copies would cost a large
    /// server two allocations a channel on each sort.
    fn order(&self, channels: &[Channel]) -> Vec<usize> {
        let mut keys: Vec<_> = channels
            .iter()
            .enumerate()
            .map(|(at, channel)| {
                // Channels outside categories first, as category_order has it.
                let category = self
                    .category(channel)
                    .map(|category| (category.position, channel.parent.as_deref()));
                (category, channel.position, channel.id.as_str(), at)
            })
            .collect();
        keys.sort_unstable();
        keys.into_iter().map(|(.., at)| at).collect()
    }

    /// A text or voice channel's name, or a thread's.
    pub fn channel_name(&self, id: &str) -> Option<&str> {
        self.channel(id).map(|channel| channel.name.as_str())
    }

    /// What `user`, holding `roles`, may do in the server as a whole: the
    /// @everyone role's permissions and their roles'. The owner and
    /// administrators may do everything.
    pub fn server_permissions(&self, user: &str, roles: &[String]) -> u64 {
        self.timed_out(user, self.role_permissions(user, roles))
    }

    /// What `user`'s roles give them, before a timeout takes it away.
    fn role_permissions(&self, user: &str, roles: &[String]) -> u64 {
        if self.owner_id.as_deref() == Some(user) {
            return permission::ALL;
        }
        let mut base = self.roles.get(&self.id).copied().unwrap_or_default();
        for role in roles {
            base |= self.roles.get(role).copied().unwrap_or_default();
        }
        if base & ADMINISTRATOR != 0 {
            return permission::ALL;
        }
        base
    }

    /// What `user`, holding `roles`, may do in `channel`, computed as Discord
    /// does: [`Self::server_permissions`], then the channel's overwrites for
    /// @everyone, for the roles, and for the member.
    /// A thread takes its channel's overwrites.
    pub fn channel_permissions(&self, channel: &Channel, user: &str, roles: &[String]) -> u64 {
        let overwrites = match &channel.thread {
            Some(_) => self
                .parent(channel)
                .map_or(&channel.overwrites, |parent| &parent.overwrites),
            None => &channel.overwrites,
        };
        self.overwritten(overwrites, user, roles)
    }

    /// What `user`, holding `roles`, may do in a category, as
    /// [`Self::channel_permissions`] works it out for a channel; none for
    /// one the server doesn't have.
    pub fn category_permissions(
        &self,
        category: &str,
        user: &str,
        roles: &[String],
    ) -> Option<u64> {
        let category = self.categories.get(category)?;
        Some(self.overwritten(&category.overwrites, user, roles))
    }

    /// [`Self::server_permissions`] with a channel's or category's
    /// overwrites applied: @everyone's, the roles', then the member's.
    /// Channel Permissions asks it of a draft's overwrites too.
    pub fn overwritten(&self, overwrites: &[Overwrite], user: &str, roles: &[String]) -> u64 {
        let mut permissions = self.role_permissions(user, roles);
        if permissions == permission::ALL {
            return permissions;
        }
        let mut apply = |allow: u64, deny: u64| {
            permissions &= !deny;
            permissions |= allow;
        };
        if let Some(everyone) = overwrites
            .iter()
            .find(|overwrite| !overwrite.member && overwrite.id == self.id)
        {
            apply(everyone.allow, everyone.deny);
        }
        let (allow, deny) = overwrites
            .iter()
            .filter(|overwrite| !overwrite.member && roles.contains(&overwrite.id))
            .fold((0, 0), |(allow, deny), overwrite| {
                (allow | overwrite.allow, deny | overwrite.deny)
            });
        apply(allow, deny);
        if let Some(member) = overwrites
            .iter()
            .find(|overwrite| overwrite.member && overwrite.id == user)
        {
            apply(member.allow, member.deny);
        }
        self.timed_out(user, permissions)
    }

    /// `permissions` as a timeout of `user`'s leaves them: viewing channels
    /// and reading their history, unless the owner or an administrator,
    /// as Discord's client works it out after the overwrites.
    fn timed_out(&self, user: &str, permissions: u64) -> u64 {
        match &self.my_timeout {
            Some(timeout) if timeout.user == user && permissions != permission::ALL => {
                permissions & (VIEW_CHANNEL | permission::READ_MESSAGE_HISTORY)
            }
            _ => permissions,
        }
    }

    /// The position of the highest of `roles`, which decides whom a member
    /// outranks; 0, @everyone's, with none.
    pub fn top_position(&self, roles: &[String]) -> i64 {
        roles
            .iter()
            .filter_map(|role| self.role_positions.get(role))
            .copied()
            .max()
            .unwrap_or_default()
    }

    /// Whether `me`, holding `my_roles`, outranks `target`, holding
    /// `target_roles`, as Discord requires before kicking, banning, timing
    /// out, renaming or changing the roles of someone: nobody outranks the
    /// owner, the owner outranks everyone else, and otherwise the highest
    /// role must be higher. Nobody outranks themselves; their own nickname
    /// takes [`permission::CHANGE_NICKNAME`] instead.
    pub fn outranks(
        &self,
        me: &str,
        my_roles: &[String],
        target: &str,
        target_roles: &[String],
    ) -> bool {
        let owner = self.owner_id.as_deref();
        if me == target || owner == Some(target) {
            return false;
        }
        owner == Some(me) || self.top_position(my_roles) > self.top_position(target_roles)
    }

    /// When its paused invites resume, in Unix seconds, while they're
    /// paused at `now`: by `INVITES_DISABLED`, which has no end
    /// ([`u64::MAX`]), or by its Security Actions until a time to come, as
    /// Discord's client asks (its module 347951).
    pub fn invites_paused(&self, now: u64) -> Option<u64> {
        if self.invites_disabled {
            return Some(u64::MAX);
        }
        self.invites_paused_until.filter(|&until| until > now)
    }

    /// Whether `me`, holding `my_roles`, may give `role` to someone or take
    /// it away: it takes [`permission::MANAGE_ROLES`] and a highest role
    /// above it, unless `me` owns the server. Nobody grants @everyone, a
    /// role an integration manages, or one the server doesn't have.
    pub fn may_grant(&self, me: &str, my_roles: &[String], role: &str) -> bool {
        let Some(position) = self.role_positions.get(role) else {
            return false;
        };
        if role == self.id || self.managed_roles.contains(role) {
            return false;
        }
        if self.owner_id.as_deref() == Some(me) {
            return true;
        }
        self.server_permissions(me, my_roles) & permission::MANAGE_ROLES != 0
            && self.top_position(my_roles) > *position
    }
}

/// Discord sends permission bits as decimal strings.
fn bits(value: &Value) -> u64 {
    value
        .as_str()
        .and_then(|bits| bits.parse().ok())
        .or_else(|| value.as_u64())
        .unwrap_or_default()
}

/// A role object as its id and permission bits.
pub fn role(role: &Value) -> Option<(String, u64)> {
    Some((role["id"].as_str()?.to_owned(), bits(&role["permissions"])))
}

impl Server {
    /// Adds or replaces a role from a role object.
    pub fn put_role(&mut self, value: &Value) {
        if let Some((id, permissions)) = role(value) {
            if let Some(name) = value["name"].as_str() {
                Arc::make_mut(&mut self.role_names).insert(id.clone(), name.to_owned());
            }
            if value["managed"].as_bool() == Some(true) {
                Arc::make_mut(&mut self.managed_roles).insert(id.clone());
            } else {
                Arc::make_mut(&mut self.managed_roles).remove(&id);
            }
            if value["mentionable"].as_bool() == Some(true) {
                Arc::make_mut(&mut self.mentionable_roles).insert(id.clone());
            } else {
                Arc::make_mut(&mut self.mentionable_roles).remove(&id);
            }
            if value["hoist"].as_bool() == Some(true) {
                Arc::make_mut(&mut self.hoisted_roles).insert(id.clone());
            } else {
                Arc::make_mut(&mut self.hoisted_roles).remove(&id);
            }
            match value["icon"].as_str().filter(|hash| !hash.is_empty()) {
                Some(hash) => {
                    Arc::make_mut(&mut self.role_icons)
                        .insert(id.clone(), role_icon(&id, hash).into());
                }
                None => {
                    Arc::make_mut(&mut self.role_icons).remove(&id);
                }
            }
            Arc::make_mut(&mut self.role_positions)
                .insert(id.clone(), value["position"].as_i64().unwrap_or_default());
            match value["color"].as_u64().filter(|color| *color != 0) {
                Some(color) => {
                    let position = value["position"].as_i64().unwrap_or_default();
                    Arc::make_mut(&mut self.role_colors)
                        .insert(id.clone(), (position, color as u32));
                }
                None => {
                    Arc::make_mut(&mut self.role_colors).remove(&id);
                }
            }
            match value["colors"]["secondary_color"].as_u64() {
                Some(color) => {
                    // A third colour makes it holographic, as Discord calls it.
                    let third = value["colors"]["tertiary_color"]
                        .as_u64()
                        .map(|third| third as u32);
                    Arc::make_mut(&mut self.role_gradients)
                        .insert(id.clone(), (color as u32, third));
                }
                None => {
                    Arc::make_mut(&mut self.role_gradients).remove(&id);
                }
            }
            Arc::make_mut(&mut self.roles).insert(id, permissions);
        }
    }

    /// Removes a deleted role.
    pub fn remove_role(&mut self, id: &str) {
        Arc::make_mut(&mut self.roles).remove(id);
        Arc::make_mut(&mut self.role_names).remove(id);
        Arc::make_mut(&mut self.role_colors).remove(id);
        Arc::make_mut(&mut self.role_gradients).remove(id);
        Arc::make_mut(&mut self.role_icons).remove(id);
        Arc::make_mut(&mut self.role_positions).remove(id);
        Arc::make_mut(&mut self.mentionable_roles).remove(id);
        Arc::make_mut(&mut self.managed_roles).remove(id);
        Arc::make_mut(&mut self.hoisted_roles).remove(id);
    }

    /// The highest of `roles` whose members a member list shows apart.
    pub fn hoisted_role<'a>(&self, roles: &'a [String]) -> Option<&'a str> {
        roles
            .iter()
            .filter(|role| self.hoisted_roles.contains(*role))
            .max_by_key(|role| self.role_positions.get(*role).copied().unwrap_or_default())
            .map(String::as_str)
    }

    /// Whether `user`, holding `roles`, may mention @everyone, @here and every role
    /// in `channel`.
    pub fn may_mention_everyone(&self, channel: &Channel, user: &str, roles: &[String]) -> bool {
        !self.roles.is_empty()
            && self.channel_permissions(channel, user, roles) & MENTION_EVERYONE != 0
    }

    /// The roles a message in a channel may mention, highest first, with their ids and
    /// colours: every named role with `everyone`, else those anyone may mention.
    pub fn mentionable(&self, everyone: bool) -> Vec<(String, String, Option<u32>)> {
        let mut roles: Vec<_> = self
            .role_names
            .iter()
            .filter(|(id, _)| **id != self.id && (everyone || self.mentionable_roles.contains(*id)))
            .map(|(id, name)| {
                let position = self.role_positions.get(id).copied().unwrap_or_default();
                let color = self.role_colors.get(id).map(|(_, color)| *color);
                (std::cmp::Reverse(position), id.clone(), name.clone(), color)
            })
            .collect();
        roles.sort();
        roles
            .into_iter()
            .map(|(_, id, name, color)| (id, name, color))
            .collect()
    }

    /// A member's named roles, highest first, each with its colour if it has one.
    /// [`Self::named_roles`] with each role's id first.
    pub fn named_roles_with_ids(&self, roles: &[String]) -> Vec<(String, String, Option<u32>)> {
        let mut named: Vec<_> = roles
            .iter()
            .filter(|role| **role != self.id)
            .filter_map(|role| {
                let name = self.role_names.get(role)?;
                let position = self.role_positions.get(role).copied().unwrap_or_default();
                let color = self.role_colors.get(role).map(|(_, color)| *color);
                Some((
                    std::cmp::Reverse(position),
                    name.clone(),
                    role.clone(),
                    color,
                ))
            })
            .collect();
        named.sort();
        named
            .into_iter()
            .map(|(_, name, id, color)| (id, name, color))
            .collect()
    }

    pub fn named_roles(&self, roles: &[String]) -> Vec<(String, Option<u32>)> {
        let mut named: Vec<_> = roles
            .iter()
            .filter(|role| **role != self.id)
            .filter_map(|role| {
                let name = self.role_names.get(role)?;
                let position = self.role_positions.get(role).copied().unwrap_or_default();
                let color = self.role_colors.get(role).map(|(_, color)| *color);
                // Two roles at one position rank by id, the older higher,
                // as Discord's client ranks them.
                let id = role.parse::<u64>().unwrap_or(u64::MAX);
                Some(((std::cmp::Reverse(position), id), name.clone(), color))
            })
            .collect();
        named.sort_by_key(|(rank, ..)| *rank);
        named
            .into_iter()
            .map(|(_, name, color)| (name, color))
            .collect()
    }

    /// The picture of a member's highest role that has one, as Discord draws
    /// it by their name.
    pub fn role_icon(&self, roles: &[String]) -> Option<Arc<str>> {
        if !self.role_icons_allowed {
            return None;
        }
        roles
            .iter()
            .filter(|role| self.role_icons.contains_key(*role))
            .max_by_key(|role| self.role_positions.get(*role).copied().unwrap_or_default())
            .and_then(|role| self.role_icons.get(role).cloned())
    }

    /// The picture beside a role's group in a member list, while the server
    /// may have role icons.
    pub fn group_role_icon(&self, role: &str) -> Option<Arc<str>> {
        self.role_icons_allowed
            .then(|| self.role_icons.get(role).cloned())
            .flatten()
    }

    /// The colour Discord gives a member's name: their highest coloured role's.
    pub fn color(&self, roles: &[String]) -> Option<u32> {
        roles
            .iter()
            .filter_map(|role| self.role_colors.get(role))
            .max_by_key(|(position, _)| *position)
            .map(|(_, color)| *color)
    }

    /// Where a member's name's gradient ends: the second colour of the
    /// highest coloured role they have, when that role's name is a
    /// gradient, as Discord's enhanced role colours draw it.
    pub fn gradient(&self, roles: &[String]) -> Option<(u32, Option<u32>)> {
        if !self.role_gradients_allowed {
            return None;
        }
        let top = roles
            .iter()
            .filter_map(|role| Some((role, self.role_colors.get(role)?)))
            .max_by_key(|(_, (position, _))| *position)?
            .0;
        self.role_gradients.get(top).copied()
    }
}

pub fn user_id(ready: &Value) -> Option<&str> {
    ready["user"]["id"].as_str()
}

/// Who the account READY came for is, as the account switcher lists it.
pub struct OwnAccount {
    pub username: String,
    pub name: String,
    pub avatar: String,
}

/// The account READY came for, or none if READY doesn't say.
pub fn own_account(ready: &Value) -> Option<OwnAccount> {
    let user = &ready["user"];
    let id = user["id"].as_str()?;
    let username = user["username"].as_str()?;
    Some(OwnAccount {
        username: username.to_owned(),
        name: display_name(user).unwrap_or(username).to_owned(),
        avatar: avatar(id, user["avatar"].as_str()),
    })
}

/// The login Discord refreshed this one to, which takes the place of the
/// one Yapfast identified with from now on. The web client's capabilities,
/// which Yapfast sends, ask for it.
pub fn auth_token(ready: &Value) -> Option<&str> {
    ready["auth_token"]
        .as_str()
        .filter(|token| !token.is_empty())
}

/// Version state from the last READY, sent in IDENTIFY's `client_state` so
/// Discord omits unchanged servers, read states and notification settings.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ClientState {
    #[serde(default)]
    pub guild_versions: HashMap<String, u64>,
    #[serde(default)]
    pub highest_last_message_id: u64,
    #[serde(default)]
    pub read_state_version: i64,
    #[serde(default)]
    pub user_guild_settings_version: i64,
    #[serde(default)]
    pub api_code_version: u64,
}

impl ClientState {
    /// The `client_state` object for IDENTIFY. Without cached versions, sends
    /// an empty `guild_versions` so Discord answers with a full READY.
    pub fn identify_json(&self) -> Value {
        if self.guild_versions.is_empty()
            && self.read_state_version == 0
            && self.user_guild_settings_version == 0
        {
            return serde_json::json!({ "guild_versions": {} });
        }
        serde_json::json!({
            "guild_versions": self.guild_versions,
            "highest_last_message_id": self.highest_last_message_id.to_string(),
            "read_state_version": self.read_state_version,
            "user_guild_settings_version": self.user_guild_settings_version,
            "user_settings_version": -1,
            "private_channels_version": "0",
            "api_code_version": self.api_code_version,
        })
    }

    /// Reads the versions from `ready`, keeping only servers currently held
    /// and available in `servers`.
    pub fn from_ready(
        ready: &Value,
        prev: &Self,
        highest_last_message_id: u64,
        servers: &[Arc<Server>],
    ) -> Self {
        let available: HashSet<&str> = servers
            .iter()
            .filter(|server| !server.unavailable)
            .map(|server| server.id.as_str())
            .collect();
        let mut guild_versions = HashMap::new();
        for guild in ready["guilds"].as_array().into_iter().flatten() {
            let Some(id) = guild["id"].as_str() else {
                continue;
            };
            // Discord couldn't say what was deleted since the version sent:
            // without its version, the next READY brings it in full.
            if !available.contains(id) || guild["unable_to_sync_deletes"].as_bool() == Some(true) {
                continue;
            }
            if let Some(version) = guild["version"]
                .as_u64()
                .or_else(|| prev.guild_versions.get(id).copied())
            {
                guild_versions.insert(id.to_owned(), version);
            }
        }
        Self {
            guild_versions,
            highest_last_message_id,
            read_state_version: ready["read_state"]["version"]
                .as_i64()
                .unwrap_or(prev.read_state_version),
            user_guild_settings_version: ready["user_guild_settings"]["version"]
                .as_i64()
                .unwrap_or(prev.user_guild_settings_version),
            api_code_version: ready["api_code_version"]
                .as_u64()
                .unwrap_or(prev.api_code_version),
        }
    }

    /// Drops versions for servers no longer held or currently unavailable, and
    /// updates `highest_last_message_id`.
    pub fn retain_servers(&mut self, servers: &[Arc<Server>], highest_last_message_id: u64) {
        let available: HashSet<&str> = servers
            .iter()
            .filter(|server| !server.unavailable)
            .map(|server| server.id.as_str())
            .collect();
        self.guild_versions
            .retain(|id, _| available.contains(id.as_str()));
        self.highest_last_message_id = highest_last_message_id;
    }
}

/// Servers from READY's guilds, in READY's order; the service orders them as
/// the account's settings say.
pub fn servers(ready: &Value) -> Vec<Server> {
    servers_with_cache(ready, &[])
}

/// Servers from READY's guilds, filling in unchanged data for `data_mode:
/// "partial"` guilds from `cached`.
pub fn servers_with_cache(ready: &Value, cached: &[crate::marked::MarkedServer]) -> Vec<Server> {
    ready["guilds"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|guild| server_from_ready(guild, cached))
        .collect()
}

fn server_from_ready(guild: &Value, cached: &[crate::marked::MarkedServer]) -> Option<Server> {
    if guild["data_mode"].as_str() == Some("partial")
        && let Some(id) = guild["id"].as_str()
        && let Some(known) = cached
            .iter()
            .find(|known| known.id == id && !known.unavailable)
    {
        return Some(apply_partial_server(&known.server, guild));
    }
    server(guild)
}

/// Merges a `data_mode: "partial"` READY guild onto its cached `Server`.
fn apply_partial_server(known: &Server, guild: &Value) -> Server {
    let mut server = known.clone();
    server.unavailable = false;
    server.my_timeout = None;
    if guild["properties"].is_object() {
        apply_guild_properties(&mut server, guild);
    }
    if let Some(count) = guild["member_count"].as_u64() {
        server.member_count = Some(count);
    }
    // Beside `properties`, which comes only when they changed.
    if let Some(count) = guild["premium_subscription_count"].as_u64() {
        server.boosts = u32::try_from(count).unwrap_or(u32::MAX);
    }
    if let Some(joined) = guild["joined_at"].as_str() {
        server.joined_at = Some(joined.to_owned());
    }
    if guild["guild_scheduled_events"].is_array() {
        server.events = Arc::new(scheduled_events(&guild["guild_scheduled_events"]));
    }
    if let Some(updates) = guild.get("partial_updates").filter(|v| v.is_object()) {
        for id in updates["deleted_channel_ids"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            server.remove_channel(id);
        }
        // Sorted once at the end, as `server` does, rather than for each
        // channel as `put_channel` would.
        for channel in updates["channels"].as_array().into_iter().flatten() {
            if is_thread(channel) {
                server.put_thread(channel);
            } else if let Some(id) = channel["id"].as_str() {
                server.forget(id);
                server.add_channel(channel);
            }
        }
        for id in updates["deleted_role_ids"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            server.remove_role(id);
        }
        for role in updates["roles"].as_array().into_iter().flatten() {
            server.put_role(role);
        }
        let deleted_emojis: HashSet<&str> = updates["deleted_emoji_ids"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let updated_emojis = emojis(&updates["emojis"]);
        if !deleted_emojis.is_empty() || !updated_emojis.is_empty() {
            let list = Arc::make_mut(&mut server.emojis);
            if !deleted_emojis.is_empty() {
                list.retain(|emoji| !deleted_emojis.contains(emoji.id.as_str()));
            }
            for emoji in updated_emojis {
                if let Some(existing) = list.iter_mut().find(|known| known.id == emoji.id) {
                    *existing = emoji;
                } else {
                    list.push(emoji);
                }
            }
            list.sort_by_cached_key(|emoji| emoji.name.to_lowercase());
        }
        let deleted_stickers: HashSet<&str> = updates["deleted_sticker_ids"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let updated_stickers = crate::stickers::parse_all(&updates["stickers"]);
        if !deleted_stickers.is_empty() || !updated_stickers.is_empty() {
            let list = Arc::make_mut(&mut server.stickers);
            if !deleted_stickers.is_empty() {
                list.retain(|sticker| !deleted_stickers.contains(sticker.id.as_str()));
            }
            for sticker in updated_stickers {
                if let Some(existing) = list.iter_mut().find(|known| known.id == sticker.id) {
                    *existing = sticker;
                } else {
                    list.push(sticker);
                }
            }
        }
    }
    if guild["threads"].is_array() {
        let mut threads: Vec<Channel> = guild["threads"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(parse_thread)
            .collect();
        for details in threads
            .iter_mut()
            .filter_map(|thread| thread.thread.as_deref_mut())
        {
            details.joined = true;
        }
        threads
            .sort_by_cached_key(|thread| std::cmp::Reverse(thread.id.parse::<u64>().unwrap_or(0)));
        threads.dedup_by(|later, earlier| later.id == earlier.id);
        server.threads = Arc::new(threads);
    }
    server.sort_channels();
    server
}

/// Applies guild-level properties (from a full guild, `GUILD_UPDATE`, or a
/// partial guild's `properties` object) onto `server`.
fn apply_guild_properties(server: &mut Server, guild: &Value) {
    let id = &server.id;
    let name = guild["name"]
        .as_str()
        .or_else(|| guild["properties"]["name"].as_str())
        .unwrap_or(id)
        .to_owned();
    let owner_id = guild["owner_id"]
        .as_str()
        .or_else(|| guild["properties"]["owner_id"].as_str())
        .map(str::to_owned);
    let icon = guild["icon"]
        .as_str()
        .or_else(|| guild["properties"]["icon"].as_str())
        .map(|hash| server_icon(id, hash));
    let banner = guild["banner"]
        .as_str()
        .or_else(|| guild["properties"]["banner"].as_str())
        .map(|hash| self::banner(id, hash));
    let features = guild["features"]
        .as_array()
        .or_else(|| guild["properties"]["features"].as_array());
    let has = |name: &str| {
        features
            .into_iter()
            .flatten()
            .any(|feature| feature.as_str() == Some(name))
    };
    let premium_tier = guild["premium_tier"]
        .as_u64()
        .or_else(|| guild["properties"]["premium_tier"].as_u64())
        .unwrap_or_default();
    server.tag = offered_tag(guild);
    // A GUILD_UPDATE clears the code to null; one left out keeps none too.
    server.vanity_url = vanity_url(guild);
    server.name = name;
    server.icon = icon;
    server.banner = banner;
    if owner_id.is_some() {
        server.owner_id = owner_id;
    }
    server.premium_tier = u8::try_from(premium_tier).unwrap_or(u8::MAX);
    server.age_restricted = matches!(
        guild["nsfw_level"]
            .as_u64()
            .or_else(|| guild["properties"]["nsfw_level"].as_u64()),
        Some(1 | 3)
    );
    server.role_icons_allowed = premium_tier >= 2 || has("ROLE_ICONS");
    server.role_gradients_allowed = has("ENHANCED_ROLE_COLORS");
    server.activity_feed = if has("ACTIVITY_FEED_ENABLED_BY_USER") {
        Some(true)
    } else if has("ACTIVITY_FEED_DISABLED_BY_USER") {
        Some(false)
    } else {
        None
    };
    server.mfa_level = guild["mfa_level"]
        .as_u64()
        .or_else(|| guild["properties"]["mfa_level"].as_u64())
        .map_or(0, |level| u8::try_from(level).unwrap_or(1));
    if let Some(count) = guild["premium_subscription_count"]
        .as_u64()
        .or_else(|| guild["properties"]["premium_subscription_count"].as_u64())
    {
        server.boosts = u32::try_from(count).unwrap_or(u32::MAX);
    }
    if let Some(bar) = guild["premium_progress_bar_enabled"]
        .as_bool()
        .or_else(|| guild["properties"]["premium_progress_bar_enabled"].as_bool())
    {
        server.boost_bar = bar;
    }
    if let Some(level) = Level::from(&guild["properties"]["default_message_notifications"])
        .or_else(|| Level::from(&guild["default_message_notifications"]))
    {
        server.default_level = level;
    }
    server.forwarding_disabled = has("FORWARDING_DISABLED");
    server.verified = has("VERIFIED") || has("PARTNERED");
    server.community = has("COMMUNITY");
    server.onboarding = has("GUILD_ONBOARDING") && has("GUILD_ONBOARDING_HAS_PROMPTS");
    server.member_verification = has("MEMBER_VERIFICATION_GATE_ENABLED");
    server.invites_disabled = has("INVITES_DISABLED");
    server.invites_paused_until =
        crate::server_settings::parse_incidents(if guild["incidents_data"].is_null() {
            &guild["properties"]["incidents_data"]
        } else {
            &guild["incidents_data"]
        })
        .0;
    server.rules_channel = guild["rules_channel_id"]
        .as_str()
        .or_else(|| guild["properties"]["rules_channel_id"].as_str())
        .map(str::to_owned);
    server.afk_channel = guild["afk_channel_id"]
        .as_str()
        .or_else(|| guild["properties"]["afk_channel_id"].as_str())
        .map(str::to_owned);
}

/// One guild object, from READY or GUILD_CREATE.
pub fn server(guild: &Value) -> Option<Server> {
    let id = guild["id"].as_str()?.to_owned();
    let name = guild["name"]
        .as_str()
        .or_else(|| guild["properties"]["name"].as_str())
        .unwrap_or(&id)
        .to_owned();
    let owner_id = guild["owner_id"]
        .as_str()
        .or_else(|| guild["properties"]["owner_id"].as_str())
        .map(str::to_owned);
    let icon = guild["icon"]
        .as_str()
        .or_else(|| guild["properties"]["icon"].as_str())
        .map(|hash| server_icon(&id, hash));
    let banner = guild["banner"]
        .as_str()
        .or_else(|| guild["properties"]["banner"].as_str())
        .map(|hash| self::banner(&id, hash));
    let features = guild["features"]
        .as_array()
        .or_else(|| guild["properties"]["features"].as_array());
    let has = |name: &str| {
        features
            .into_iter()
            .flatten()
            .any(|feature| feature.as_str() == Some(name))
    };
    let premium_tier = guild["premium_tier"]
        .as_u64()
        .or_else(|| guild["properties"]["premium_tier"].as_u64())
        .unwrap_or_default();
    let mut server = Server {
        tag: offered_tag(guild),
        vanity_url: vanity_url(guild),
        id,
        name,
        icon,
        banner,
        member_count: guild["member_count"].as_u64(),
        owner_id,
        premium_tier: u8::try_from(premium_tier).unwrap_or(u8::MAX),
        // EXPLICIT and AGE_RESTRICTED.
        age_restricted: matches!(
            guild["nsfw_level"]
                .as_u64()
                .or_else(|| guild["properties"]["nsfw_level"].as_u64()),
            Some(1 | 3)
        ),
        role_icons_allowed: premium_tier >= 2 || has("ROLE_ICONS"),
        role_gradients_allowed: has("ENHANCED_ROLE_COLORS"),
        activity_feed: if has("ACTIVITY_FEED_ENABLED_BY_USER") {
            Some(true)
        } else if has("ACTIVITY_FEED_DISABLED_BY_USER") {
            Some(false)
        } else {
            None
        },
        mfa_level: guild["mfa_level"]
            .as_u64()
            .or_else(|| guild["properties"]["mfa_level"].as_u64())
            .map_or(0, |level| u8::try_from(level).unwrap_or(1)),
        emojis: Arc::new(emojis(&guild["emojis"])),
        stickers: Arc::new(crate::stickers::parse_all(&guild["stickers"])),
        events: Arc::new(scheduled_events(&guild["guild_scheduled_events"])),
        boosts: guild["premium_subscription_count"]
            .as_u64()
            .or_else(|| guild["properties"]["premium_subscription_count"].as_u64())
            .map_or(0, |count| u32::try_from(count).unwrap_or(u32::MAX)),
        boost_bar: guild["premium_progress_bar_enabled"]
            .as_bool()
            .or_else(|| guild["properties"]["premium_progress_bar_enabled"].as_bool())
            .unwrap_or(false),
        joined_at: guild["joined_at"].as_str().map(str::to_owned),
        default_level: Level::from(&guild["properties"]["default_message_notifications"])
            .or_else(|| Level::from(&guild["default_message_notifications"]))
            .unwrap_or_default(),
        unavailable: guild["unavailable"].as_bool().unwrap_or(false),
        forwarding_disabled: has("FORWARDING_DISABLED"),
        verified: has("VERIFIED") || has("PARTNERED"),
        community: has("COMMUNITY"),
        onboarding: has("GUILD_ONBOARDING") && has("GUILD_ONBOARDING_HAS_PROMPTS"),
        member_verification: has("MEMBER_VERIFICATION_GATE_ENABLED"),
        invites_disabled: has("INVITES_DISABLED"),
        invites_paused_until: crate::server_settings::parse_incidents(
            if guild["incidents_data"].is_null() {
                &guild["properties"]["incidents_data"]
            } else {
                &guild["incidents_data"]
            },
        )
        .0,
        rules_channel: guild["rules_channel_id"]
            .as_str()
            .or_else(|| guild["properties"]["rules_channel_id"].as_str())
            .map(str::to_owned),
        afk_channel: guild["afk_channel_id"]
            .as_str()
            .or_else(|| guild["properties"]["afk_channel_id"].as_str())
            .map(str::to_owned),
        ..Default::default()
    };
    for role in guild["roles"].as_array().into_iter().flatten() {
        server.put_role(role);
    }
    let channels = guild["channels"].as_array().into_iter().flatten();
    // Sorted once all are in: one sort a channel, each copying every key,
    // took 10.7 ms for a server of 500 channels.
    for channel in channels {
        if is_thread(channel) {
            server.put_thread(channel);
        } else {
            server.add_channel(channel);
        }
    }
    server.sort_channels();
    // A user account hears only of the active threads it joined. The newest
    // first, as put_thread keeps them.
    let mut threads: Vec<Channel> = guild["threads"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(parse_thread)
        .collect();
    for details in threads
        .iter_mut()
        .filter_map(|thread| thread.thread.as_deref_mut())
    {
        details.joined = true;
    }
    threads.append(Arc::make_mut(&mut server.threads));
    threads.sort_by_cached_key(|thread| std::cmp::Reverse(thread.id.parse::<u64>().unwrap_or(0)));
    threads.dedup_by(|later, earlier| later.id == earlier.id);
    server.threads = Arc::new(threads);
    Some(server)
}

/// Reorders `list` to hold what was at each of `order` in turn, as
/// `sort_by_cached_key` applies its sorted indices.
fn permute<T>(list: &mut [T], mut order: Vec<usize>) {
    for at in 0..list.len() {
        let mut from = order[at];
        // What was there has moved on already, to where `from` was.
        while from < at {
            from = order[from];
        }
        order[at] = from;
        list.swap(at, from);
    }
}

/// Whether a channel object is a thread.
pub fn is_thread(channel: &Value) -> bool {
    matches!(
        channel["type"].as_u64(),
        Some(ANNOUNCEMENT_THREAD | PUBLIC_THREAD | PRIVATE_THREAD)
    )
}

/// A channel object's permission overwrites.
fn overwrites(channel: &Value) -> Vec<Overwrite> {
    channel["permission_overwrites"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|overwrite| {
            Some(Overwrite {
                id: overwrite["id"].as_str()?.to_owned(),
                // Type 1, or "member" in older payloads, targets one member.
                member: overwrite["type"].as_u64() == Some(1) || overwrite["type"] == "member",
                allow: bits(&overwrite["allow"]),
                deny: bits(&overwrite["deny"]),
            })
        })
        .collect()
}

/// A thread from its channel object, with this account's thread member
/// when it carries one; none for anything but a thread.
pub fn parse_thread(value: &Value) -> Option<Channel> {
    if !is_thread(value) {
        return None;
    }
    let mut thread = parse_channel(value)?;
    let metadata = &value["thread_metadata"];
    let mut details = Thread {
        owner: value["owner_id"].as_str().map(str::to_owned),
        private: value["type"].as_u64() == Some(PRIVATE_THREAD),
        archived: metadata["archived"].as_bool().unwrap_or(false),
        locked: metadata["locked"].as_bool().unwrap_or(false),
        messages: value["message_count"].as_u64().unwrap_or_default(),
        last_message: value["last_message_id"].as_str().map_or(0, snowflake),
        archive_after: metadata["auto_archive_duration"]
            .as_u64()
            .and_then(|minutes| u16::try_from(minutes).ok())
            .unwrap_or_default(),
        archive_changed: metadata["archive_timestamp"]
            .as_str()
            .and_then(crate::message::iso_ms)
            .unwrap_or_default(),
        members: value["member_count"]
            .as_u64()
            .and_then(|count| u32::try_from(count).ok())
            .unwrap_or_default(),
        member_preview: member_preview(&value["member_ids_preview"]).unwrap_or_default(),
        tags: forum::applied_tags(value),
        pinned: forum::pinned(value),
        ..Default::default()
    };
    if value["member"].is_object() {
        details.join(&value["member"]);
    }
    thread.thread = Some(Box::new(details));
    Some(thread)
}

/// Whether Discord hides `channel` from this account, as its `OBFUSCATED`
/// flag says.
fn obfuscated(channel: &Value) -> bool {
    channel["flags"]
        .as_u64()
        .is_some_and(|flags| flags & OBFUSCATED != 0)
}

/// A channel's or category's name: [`NO_ACCESS`] for a hidden one, or one
/// whose name Discord sends as [`HIDDEN_NAME`].
fn shown_name(channel: &Value, obfuscated: bool) -> String {
    let name = channel["name"].as_str().unwrap_or_default();
    if obfuscated || name == HIDDEN_NAME {
        NO_ACCESS
    } else {
        name
    }
    .to_owned()
}

fn parse_channel(channel: &Value) -> Option<Channel> {
    let obfuscated = obfuscated(channel);
    Some(Channel {
        channel_type: channel["type"]
            .as_u64()
            .and_then(|kind| u8::try_from(kind).ok()),
        id: channel["id"].as_str()?.to_owned(),
        name: shown_name(channel, obfuscated),
        position: channel["position"].as_i64().unwrap_or_default(),
        parent: channel["parent_id"].as_str().map(str::to_owned),
        topic: channel["topic"]
            .as_str()
            .filter(|topic| !obfuscated && *topic != HIDDEN_NAME && !topic.trim().is_empty())
            .map(Arc::from),
        obfuscated,
        overwrites: Arc::new(overwrites(channel)),
        announcement: channel["type"].as_u64() == Some(GUILD_ANNOUNCEMENT),
        stage: channel["type"].as_u64() == Some(GUILD_STAGE_VOICE),
        voice_limit: channel["user_limit"]
            .as_u64()
            .and_then(|limit| u8::try_from(limit).ok())
            .and_then(std::num::NonZeroU8::new)
            .filter(|_| !obfuscated && channel["type"].as_u64() == Some(GUILD_VOICE)),
        bitrate: channel["bitrate"]
            .as_u64()
            .and_then(|bitrate| u32::try_from(bitrate).ok()),
        media: channel["type"].as_u64() == Some(GUILD_MEDIA),
        nsfw: channel["nsfw"].as_bool().unwrap_or(false),
        archive_after: channel["default_auto_archive_duration"]
            .as_u64()
            .and_then(|minutes| u16::try_from(minutes).ok())
            .unwrap_or_default(),
        forum: forum::parse(channel),
        slowmode: channel["rate_limit_per_user"]
            .as_u64()
            .and_then(|seconds| u32::try_from(seconds).ok())
            .unwrap_or_default(),
        ..Default::default()
    })
}

/// The name Discord shows for a user object: their display name, else their
/// username.
pub fn display_name(user: &Value) -> Option<&str> {
    user["global_name"]
        .as_str()
        .filter(|name| !name.is_empty())
        .or_else(|| user["username"].as_str())
}

/// Discord's CDN, or the test server.
pub(crate) fn cdn() -> &'static str {
    client::test_server().unwrap_or("https://cdn.discordapp.com")
}

/// Discord's media proxy, or the test server.
pub(crate) fn media() -> &'static str {
    client::test_server().unwrap_or("https://media.discordapp.net")
}

/// Discord's sticker formats besides PNG and APNG: a Lottie animation, which
/// is JSON, and a GIF.
pub const STICKER_LOTTIE: u64 = 3;
pub const STICKER_GIF: u64 = 4;

/// A sticker's picture at the size Discord shows it in a message. Animated
/// GIF stickers come from the media proxy; Lottie stickers are JSON from the
/// CDN.
pub fn sticker(id: &str, format: u64) -> String {
    sticker_at(id, format, crate::stickers::MESSAGE_SIZE)
}

/// Whether `url` is a sticker's, of any size, as [`sticker`] and
/// [`sticker_at`] make them: Discord's CDN's or its media proxy's.
pub fn is_sticker(url: &str) -> bool {
    [cdn(), media()].iter().any(|base| {
        url.strip_prefix(*base)
            .and_then(|path| path.strip_prefix("/stickers/"))
            .is_some()
    })
}

/// A sticker's picture at `size` pixels: the message shows it at 160, and
/// the picker's tiles at [`crate::stickers::TILE_SIZE`].
pub fn sticker_at(id: &str, format: u64, size: u32) -> String {
    match format {
        STICKER_GIF => format!("{}/stickers/{id}.gif?size={size}", media()),
        STICKER_LOTTIE => format!("{}/stickers/{id}.json", cdn()),
        _ => format!("{}/stickers/{id}.png?size={size}", cdn()),
    }
}

/// Whether `url` is a Lottie sticker's, as [`sticker`] makes them: the only
/// pictures that decode as Lottie.
pub fn lottie_sticker(url: &str) -> bool {
    url.strip_prefix(cdn())
        .and_then(|path| path.strip_prefix("/stickers/"))
        .and_then(|file| file.strip_suffix(".json"))
        .is_some_and(|id| !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit()))
}

/// A custom emoji's picture, at `size` pixels at most.
pub fn custom_emoji(id: &str, animated: bool, size: u32) -> String {
    let format = if animated { "gif" } else { "png" };
    format!("{}/emojis/{id}.{format}?size={size}", cdn())
}

/// A server's vanity invite code, from `vanity_url_code`, which a user
/// account's READY puts under its `properties`; none without one.
fn vanity_url(guild: &Value) -> Option<String> {
    guild["vanity_url_code"]
        .as_str()
        .or_else(|| guild["properties"]["vanity_url_code"].as_str())
        .filter(|code| !code.is_empty())
        .map(str::to_owned)
}

/// The tag a server offers its members, from its `profile`, which a user
/// account's READY puts under its `properties`.
fn offered_tag(guild: &Value) -> Option<crate::message::Tag> {
    let id = guild["id"]
        .as_str()
        .or_else(|| guild["properties"]["id"].as_str())?;
    let guild_id = id.parse().ok()?;
    let profile = match &guild["properties"]["profile"] {
        Value::Null => &guild["profile"],
        profile => profile,
    };
    let text = profile["tag"]
        .as_str()
        .map(str::trim)
        .filter(|tag| !tag.is_empty())?;
    Some(crate::message::Tag {
        text: text.into(),
        badge: profile["badge"]
            .as_str()
            .filter(|badge| !badge.is_empty())
            .map(|badge| guild_tag_badge(id, badge).into()),
        guild: Some(guild_id),
    })
}

/// The badge of a server's tag, which people wearing it show by their name.
/// Shown at 14px; this is sharp at twice that.
pub fn guild_tag_badge(guild: &str, hash: &str) -> String {
    format!("{}/clan-badges/{guild}/{hash}.png?size=32", cdn())
}

/// The picture of a profile badge, such as HypeSquad Bravery, by the icon
/// hash its profile gives.
pub fn badge_icon(hash: &str) -> String {
    format!("{}/badge-icons/{hash}.png", cdn())
}

/// Whether an address is one of Discord's own SVG assets, as the large pictures
/// of its badges are. Nothing anyone uploads is served from there.
pub fn is_asset_svg(url: &str) -> bool {
    url.ends_with(".svg")
        && url
            .strip_prefix(cdn())
            .is_some_and(|path| path.starts_with("/assets/content/"))
}

pub fn server_icon(guild: &str, hash: &str) -> String {
    format!("{}/icons/{guild}/{hash}.png?size={PICTURE_SIZE}", cdn())
}

/// A user's avatar. Without one, Discord shows one of its default avatars,
/// picked from the account's id.
pub fn avatar(user: &str, hash: Option<&str>) -> String {
    match hash {
        Some(hash) => format!("{}/avatars/{user}/{hash}.png?size={PICTURE_SIZE}", cdn()),
        None => {
            let index = user.parse::<u64>().map_or(0, |id| (id >> 22) % 6);
            format!("{}/embed/avatars/{index}.png", cdn())
        }
    }
}

/// A role's picture, at twice the size a member list draws it.
pub fn role_icon(role: &str, hash: &str) -> String {
    format!("{}/role-icons/{role}/{hash}.png?size=64", cdn())
}

/// A profile or server banner, at the profile card's widest.
pub fn banner(user: &str, hash: &str) -> String {
    format!("{}/banners/{user}/{hash}.png?size=600", cdn())
}

/// A server's invite background, at the width its settings show it.
pub fn splash(guild: &str, hash: &str) -> String {
    format!("{}/splashes/{guild}/{hash}.png?size=600", cdn())
}

/// An application's icon, as authorizing it shows it.
pub fn application_icon(application: &str, hash: &str) -> String {
    format!(
        "{}/app-icons/{application}/{hash}.png?size={PICTURE_SIZE}",
        cdn()
    )
}

/// The banner a member set for one server.
pub fn member_banner(guild: &str, user: &str, hash: &str) -> String {
    format!(
        "{}/guilds/{guild}/users/{user}/banners/{hash}.png?size=600",
        cdn()
    )
}

/// The avatar a member set for one server, which Discord shows there instead.
pub fn member_avatar(guild: &str, user: &str, hash: &str) -> String {
    format!(
        "{}/guilds/{guild}/users/{user}/avatars/{hash}.png?size={PICTURE_SIZE}",
        cdn()
    )
}

/// MurmurHash3's 32-bit hash with seed 0, which Discord's client hashes
/// member list ids with.
fn murmur3(data: &[u8]) -> u32 {
    const C1: u32 = 0xcc9e_2d51;
    const C2: u32 = 0x1b87_3593;
    let scramble = |k: u32| k.wrapping_mul(C1).rotate_left(15).wrapping_mul(C2);
    let mut hash = 0u32;
    let (blocks, tail) = data.as_chunks::<4>();
    for &block in blocks {
        let k = u32::from_le_bytes(block);
        hash = (hash ^ scramble(k))
            .rotate_left(13)
            .wrapping_mul(5)
            .wrapping_add(0xe654_6b64);
    }
    if !tail.is_empty() {
        let k = tail
            .iter()
            .rev()
            .fold(0, |k, &byte| k << 8 | u32::from(byte));
        hash ^= scramble(k);
    }
    hash ^= data.len() as u32;
    hash ^= hash >> 16;
    hash = hash.wrapping_mul(0x85eb_ca6b);
    hash ^= hash >> 13;
    hash = hash.wrapping_mul(0xc2b2_ae35);
    hash ^ hash >> 16
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn channel_changes_share_threads_until_a_thread_changes() {
        let mut server = Server::default();
        server.put_thread(&serde_json::json!({"id":"123","type":11,"parent_id":"1","name":"thread","thread_metadata":{}}));
        let old = server.clone();
        server.put_channel(&serde_json::json!({"id":"1","type":0,"name":"renamed"}));
        assert!(Arc::ptr_eq(&old.threads, &server.threads));
        server.remove_channel("123");
        assert_eq!(old.threads.len(), 1);
        assert!(server.threads.is_empty());
    }

    #[test]
    fn emoji_names_keep_their_order_on_case_insensitive_ties() {
        let list = emojis(
            &serde_json::json!([{"name":"Z","id":"1"},{"name":"a","id":"2"},{"name":"A","id":"3"}]),
        );
        assert_eq!(
            list.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(),
            ["2", "3", "1"]
        );
    }

    #[test]
    fn preserves_exact_channel_types_for_component_filters() {
        for kind in [0, 2, 5, 10, 11, 12, 13, 15, 16] {
            let channel = parse_channel(&serde_json::json!({"id": "1", "type": kind})).unwrap();
            assert_eq!(channel.channel_type, Some(kind as u8));
        }
    }

    #[test]
    fn roles_at_one_position_rank_by_id_the_older_higher() {
        let names = [
            ("900", "Server Booster"),
            ("12", "contributor"),
            ("5", "Mods"),
        ];
        let server = Server {
            id: "1".into(),
            role_names: Arc::new(
                names
                    .iter()
                    .map(|(id, name)| (id.to_string(), name.to_string()))
                    .collect(),
            ),
            role_positions: Arc::new(
                [("900", 2), ("12", 2), ("5", 3)]
                    .iter()
                    .map(|(id, position)| (id.to_string(), *position))
                    .collect(),
            ),
            ..Server::default()
        };
        let roles: Vec<String> = ["900", "12", "5"].iter().map(|id| id.to_string()).collect();
        let named: Vec<String> = server
            .named_roles(&roles)
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        assert_eq!(named, ["Mods", "contributor", "Server Booster"]);
    }

    #[test]
    fn servers_offer_their_tag_from_their_profile() {
        let guild = json!({"id": "9", "properties": {"profile": {"tag": "GUYS", "badge": "abc"}}});
        let tag = offered_tag(&guild).unwrap();
        assert_eq!(&*tag.text, "GUYS");
        assert!(
            tag.badge
                .unwrap()
                .ends_with("/clan-badges/9/abc.png?size=32")
        );
        assert_eq!(offered_tag(&json!({"id": "9", "profile": null})), None);
    }

    #[test]
    fn servers_keep_their_vanity_url_code_from_guild_objects() {
        let club = json!({"id": "9", "name": "Club", "vanity_url_code": "club"});
        assert_eq!(server(&club).unwrap().vanity_url.as_deref(), Some("club"));
        assert_eq!(
            server(&json!({"id": "9", "name": "Club", "vanity_url_code": null}))
                .unwrap()
                .vanity_url,
            None
        );
        assert_eq!(
            server(&json!({"id": "9", "name": "Club", "vanity_url_code": ""}))
                .unwrap()
                .vanity_url,
            None
        );
        // READY puts it under the guild's properties.
        let ready = json!({
            "user": {"id": "1"},
            "guilds": [{"id": "10", "properties": {"name": "Test", "vanity_url_code": "test"}}],
        });
        assert_eq!(servers(&ready)[0].vanity_url.as_deref(), Some("test"));
        // A GUILD_UPDATE's change or removal applies to a known server too.
        let mut known = server(&json!({"id": "10", "name": "Test"})).unwrap();
        apply_guild_properties(
            &mut known,
            &json!({"id": "10", "name": "Test", "vanity_url_code": "test"}),
        );
        assert_eq!(known.vanity_url.as_deref(), Some("test"));
        apply_guild_properties(
            &mut known,
            &json!({"id": "10", "name": "Test", "vanity_url_code": null}),
        );
        assert_eq!(known.vanity_url, None);
    }

    #[test]
    fn only_lottie_sticker_addresses_are_lottie() {
        assert!(lottie_sticker(&sticker("9", STICKER_LOTTIE)));
        for url in [
            sticker("9", 1),
            sticker("9", STICKER_GIF),
            format!("{}/stickers/.json", cdn()),
            format!("{}/stickers/9.json?x=1", cdn()),
            format!("{}/attachments/1/2/9.json", cdn()),
            "https://example.com/stickers/9.json".into(),
        ] {
            assert!(!lottie_sticker(&url), "{url}");
        }
    }

    #[test]
    fn reads_user_ready_guilds() {
        let ready = json!({
            "user": {"id": "1"},
            "guilds": [{
                "id": "10",
                "properties": {"name": "Test", "icon": "abc"},
                "channels": [
                    {"id": "12", "name": "Second", "type": 2, "position": 2, "user_limit": 0},
                    {"id": "11", "name": "general", "type": 0, "position": 0},
                    {"id": "13", "name": "Lounge", "type": 2, "position": 1, "user_limit": 4},
                ],
            }],
        });
        assert_eq!(user_id(&ready), Some("1"));
        let mut servers = servers(&ready);
        assert_eq!(servers[0].name, "Test");
        assert_eq!(
            servers[0].icon.as_deref(),
            Some("https://cdn.discordapp.com/icons/10/abc.png?size=128")
        );
        let names: Vec<_> = servers[0]
            .voice_channels
            .iter()
            .map(|c| c.name.as_str())
            .collect();
        assert_eq!(names, ["Lounge", "Second"]);
        assert_eq!(servers[0].voice_channels[0].voice_limit.unwrap().get(), 4);
        assert_eq!(servers[0].voice_channels[1].voice_limit, None);
        servers[0].put_channel(
            &json!({"id": "13", "name": "Lounge", "type": 2, "position": 1, "user_limit": 0}),
        );
        assert_eq!(servers[0].voice_channels[0].voice_limit, None);
    }

    /// A role whose name is a gradient gives its members' names the
    /// second colour too, from the highest coloured role only.
    #[test]
    fn a_gradient_roles_second_colour_ends_its_members_names() {
        let mut server = Server {
            role_gradients_allowed: true,
            ..Server::default()
        };
        server.put_role(&json!({"id": "1", "name": "Fade", "position": 5, "color": 0xff0000,
            "colors": {"primary_color": 0xff0000, "secondary_color": 0x0000ff, "tertiary_color": null}}));
        server.put_role(
            &json!({"id": "2", "name": "Plain", "position": 9, "color": 0x00ff00,
            "colors": {"primary_color": 0x00ff00, "secondary_color": null}}),
        );
        server.put_role(
            &json!({"id": "3", "name": "Low", "position": 1, "color": 0x111111,
            "colors": {"primary_color": 0x111111, "secondary_color": 0x222222}}),
        );
        let has = |roles: &[&str]| {
            roles
                .iter()
                .map(|role| (*role).to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(server.gradient(&has(&["1"])), Some((0x0000ff, None)));
        assert_eq!(server.color(&has(&["1"])), Some(0xff0000));
        assert_eq!(
            server.gradient(&has(&["1", "2"])),
            None,
            "the plain role is higher"
        );
        assert_eq!(server.gradient(&has(&["1", "3"])), Some((0x0000ff, None)));
        server.put_role(&json!({"id": "4", "name": "Holo", "position": 20, "color": 0xa9c9ff,
            "colors": {"primary_color": 0xa9c9ff, "secondary_color": 0xffbbec, "tertiary_color": 0xffc3a0}}));
        assert_eq!(
            server.gradient(&has(&["4"])),
            Some((0xffbbec, Some(0xffc3a0))),
            "holographic: a third colour"
        );
        // Without the server's ENHANCED_ROLE_COLORS the role's colours
        // stay on it, but its name is the one colour, as in Discord's client.
        server.role_gradients_allowed = false;
        assert_eq!(server.gradient(&has(&["4"])), None, "the perk is gone");
        server.role_gradients_allowed = true;
        server.put_role(&json!({"id": "1", "name": "Fade", "position": 5, "color": 0xff0000}));
        assert_eq!(server.gradient(&has(&["1"])), None, "made plain again");
    }

    /// A server's roles may be gradients only with ENHANCED_ROLE_COLORS.
    #[test]
    fn role_gradients_follow_the_servers_feature() {
        let guild = |features: &[&str]| {
            json!({
                "id": "10",
                "properties": {"name": "Test", "features": features},
                "roles": [{"id": "20", "name": "Fade", "permissions": "0", "position": 2,
                    "color": 0xff0000, "colors": {"primary_color": 0xff0000, "secondary_color": 0x0000ff}}],
            })
        };
        let mine = ["20".to_owned()];
        let plain = server(&guild(&[])).unwrap();
        assert_eq!(plain.gradient(&mine), None);
        assert_eq!(plain.color(&mine), Some(0xff0000));
        let enhanced = server(&guild(&["ENHANCED_ROLE_COLORS"])).unwrap();
        assert_eq!(enhanced.gradient(&mine), Some((0x0000ff, None)));
    }

    #[test]
    fn role_icons_show_only_where_the_server_may_have_them() {
        let guild = |tier: u64, features: &[&str]| {
            json!({
                "id": "10",
                "properties": {"name": "Test", "premium_tier": tier, "features": features},
                "roles": [
                    {"id": "10", "name": "@everyone", "permissions": "0", "position": 0},
                    {"id": "20", "name": "Mods", "permissions": "0", "position": 2, "icon": "abc"},
                ],
            })
        };
        let mine = ["20".to_owned()];
        for (tier, features, shown) in [
            (0, &[][..], false),
            (1, &["BANNER"][..], false),
            (2, &[][..], true),
            (3, &[][..], true),
            (0, &["ROLE_ICONS"][..], true),
        ] {
            let server = server(&guild(tier, features)).unwrap();
            assert_eq!(server.role_icon(&mine).is_some(), shown, "tier {tier}");
            assert_eq!(server.group_role_icon("20").is_some(), shown, "tier {tier}");
        }
        let server = server(&guild(2, &[])).unwrap();
        assert!(
            server
                .role_icon(&mine)
                .unwrap()
                .contains("/role-icons/20/abc.png")
        );
    }

    #[test]
    fn channels_say_what_their_icons_mark() {
        let guild = json!({
            "id": "10",
            "properties": {"name": "Test", "rules_channel_id": "11", "afk_channel_id": "15"},
            "roles": [{"id": "10", "name": "@everyone", "permissions": (VIEW_CHANNEL | CONNECT).to_string(), "position": 0}],
            "channels": [
                {"id": "11", "name": "rules", "type": 0, "position": 0},
                {"id": "12", "name": "news", "type": 5, "position": 1, "nsfw": true},
                {"id": "13", "name": "art", "type": 16, "position": 2},
                {"id": "14", "name": "staff", "type": 0, "position": 3,
                 "permission_overwrites": [{"id": "10", "type": 0, "allow": "0", "deny": VIEW_CHANNEL.to_string()}]},
                {"id": "15", "name": "Lounge", "type": 2, "position": 0,
                 "permission_overwrites": [{"id": "10", "type": 0, "allow": "0", "deny": CONNECT.to_string()}]},
                {"id": "16", "name": "Talks", "type": 13, "position": 1},
            ],
        });
        let server = server(&guild).unwrap();
        assert_eq!(server.rules_channel.as_deref(), Some("11"));
        assert_eq!(server.afk_channel.as_deref(), Some("15"));
        let channel = |id: &str| server.channel(id).unwrap();
        assert!(channel("12").announcement && channel("12").nsfw);
        assert!(channel("13").media && !channel("13").nsfw);
        assert!(channel("16").stage);
        let private: Vec<_> = ["11", "12", "13", "14", "15", "16"]
            .into_iter()
            .filter(|id| server.private(channel(id)))
            .collect();
        assert_eq!(
            private,
            ["14", "15"],
            "@everyone may not see staff, nor connect to Lounge"
        );
    }

    #[test]
    fn channels_with_the_same_readers_share_a_list() {
        let overwrite = |id: &str, allow: u64, deny: u64| Overwrite {
            id: id.into(),
            member: false,
            allow,
            deny,
        };
        let channel = |id: &str, overwrites: Vec<Overwrite>| Channel {
            id: id.into(),
            overwrites: overwrites.into(),
            ..Default::default()
        };
        let mut server = Server {
            id: "10".into(),
            roles: HashMap::from([("10".into(), VIEW_CHANNEL)]).into(),
            text_channels: vec![
                channel("1", vec![]),
                // Only sending is changed: the readers stay everyone.
                channel("2", vec![overwrite("10", 0, SEND_MESSAGES)]),
                // Letting a role see what everyone sees changes nothing.
                channel("5", vec![overwrite("30", VIEW_CHANNEL, 0)]),
                // Hiding it from a role does.
                channel("6", vec![overwrite("10", 0, VIEW_CHANNEL)]),
                channel(
                    "3",
                    vec![
                        overwrite("10", 0, VIEW_CHANNEL),
                        overwrite("30", VIEW_CHANNEL, 0),
                    ],
                ),
                channel(
                    "4",
                    vec![
                        overwrite("30", VIEW_CHANNEL, 0),
                        overwrite("10", 0, VIEW_CHANNEL),
                    ],
                ),
            ],
            ..Default::default()
        };
        assert_eq!(server.readers("1"), "everyone");
        assert_eq!(server.readers("2"), "everyone");
        assert_eq!(server.readers("5"), "everyone");
        // Discord's ids: the hashes of "allow:30,deny:10" and "deny:10".
        assert_eq!(server.readers("3"), "3643570923");
        assert_eq!(server.readers("3"), server.readers("4"));
        assert_eq!(server.readers("6"), "3007946959");
        assert_ne!(
            server.readers("9"),
            server.readers("1"),
            "unknown channels share nothing"
        );
        // Where @everyone sees nothing, a role's overwrite is the list.
        server.roles = HashMap::from([("10".into(), 0)]).into();
        assert_eq!(server.readers("5"), murmur3(b"allow:30").to_string());
    }

    #[test]
    fn forum_posts_have_their_own_member_lists() {
        let mut server = Server {
            text_channels: vec![Channel {
                id: "forum".into(),
                forum: Some(Box::default()),
                ..Default::default()
            }],
            threads: Arc::new(
                ["first", "second"]
                    .into_iter()
                    .map(|id| Channel {
                        id: id.into(),
                        parent: Some("forum".into()),
                        thread: Some(Box::default()),
                        ..Default::default()
                    })
                    .collect(),
            ),
            ..Default::default()
        };
        assert_eq!(server.readers("first"), "thread:first");
        assert_eq!(server.readers("second"), "thread:second");
        assert!(server.member_list_parent("first").is_none());
        assert!(server.member_list_parent("second").is_none());
        assert_eq!(server.readers("forum"), "everyone");

        server.text_channels[0].forum = None;
        assert_eq!(server.readers("first"), "everyone");
        assert_eq!(server.member_list_parent("first").unwrap().id, "forum");
    }

    #[test]
    fn hashes_as_discords_client_does() {
        for (text, hash) in [
            ("", 0),
            ("a", 1_009_084_850),
            ("ab", 2_613_040_991),
            ("abc", 3_017_643_002),
            ("hello", 613_153_351),
        ] {
            assert_eq!(murmur3(text.as_bytes()), hash, "{text:?}");
        }
    }

    #[test]
    fn a_server_counts_its_events_that_have_not_ended() {
        let event = |id: &str, start: &str, status: u64| {
            json!({"id": id, "name": id, "scheduled_start_time": start, "status": status,
                "entity_metadata": {"location": "Here"}, "user_count": 3})
        };
        let mut server = Server {
            events: Arc::new(scheduled_events(&json!([
                event("b", "2026-11-02T10:00:00+00:00", 1),
                event("a", "2026-11-01T10:00:00+00:00", 2),
                event("done", "2026-10-01T10:00:00+00:00", 3),
                event("off", "2026-10-02T10:00:00+00:00", 4),
            ]))),
            ..Default::default()
        };
        let ids = |server: &Server| {
            server
                .events
                .iter()
                .map(|e| e.id.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(&server), ["a", "b"], "soonest first, only live ones");
        assert_eq!(server.events[0].location.as_deref(), Some("Here"));
        assert_eq!(server.events[0].interested, 3);
        let new = ScheduledEvent::parse(&event("c", "2026-11-01T12:00:00+00:00", 1)).unwrap();
        server.put_event(new, false);
        assert_eq!(ids(&server), ["a", "c", "b"]);
        let gone = ScheduledEvent::parse(&event("a", "2026-11-01T10:00:00+00:00", 2)).unwrap();
        server.put_event(gone, true);
        assert_eq!(ids(&server), ["c", "b"]);
        let ended = ScheduledEvent::parse(&event("c", "2026-11-01T12:00:00+00:00", 3)).unwrap();
        server.put_event(ended, false);
        assert_eq!(ids(&server), ["b"], "one that ended no longer counts");
    }

    #[test]
    fn channel_permissions_follow_roles_and_overwrites() {
        let everyone = VIEW_CHANNEL | CONNECT;
        let server = Server {
            id: "10".into(),
            owner_id: Some("99".into()),
            roles: HashMap::from([
                ("10".into(), everyone),
                ("20".into(), 0),
                ("30".into(), ADMINISTRATOR),
            ])
            .into(),
            ..Default::default()
        };
        let open = Channel::default();
        // Hidden from @everyone, shown to role 20.
        let staff = Channel {
            overwrites: vec![
                Overwrite {
                    id: "10".into(),
                    member: false,
                    allow: 0,
                    deny: VIEW_CHANNEL,
                },
                Overwrite {
                    id: "20".into(),
                    member: false,
                    allow: VIEW_CHANNEL,
                    deny: 0,
                },
            ]
            .into(),
            ..Default::default()
        };
        // Visible, but one member may not connect.
        let banned = Channel {
            overwrites: vec![Overwrite {
                id: "1".into(),
                member: true,
                allow: 0,
                deny: CONNECT,
            }]
            .into(),
            ..Default::default()
        };
        assert_eq!(server.access(&open, "1", &[]), Access::Join);
        assert_eq!(server.access(&staff, "1", &[]), Access::Hidden);
        assert_eq!(server.access(&staff, "1", &["20".into()]), Access::Join);
        assert_eq!(server.access(&banned, "1", &[]), Access::Locked);
        assert_eq!(server.access(&banned, "2", &[]), Access::Join);
        assert_eq!(
            server.access(&staff, "99", &[]),
            Access::Join,
            "the owner sees everything"
        );
        assert_eq!(
            server.access(&staff, "1", &["30".into()]),
            Access::Join,
            "administrators too"
        );
    }

    #[test]
    fn hidden_channels_come_as_no_access() {
        // As Discord sends a voice channel this account may not view, and
        // a category, with the OBFUSCATED flag and their names hidden.
        let mut server = server(&json!({
            "id": "10", "properties": {"name": "Test"},
            "roles": [{"id": "10", "permissions": (VIEW_CHANNEL | CONNECT).to_string()}],
            "channels": [
                {"id": "11", "type": 2, "name": "___hidden___", "topic": "___hidden___",
                 "flags": 1 << 17, "position": 0, "parent_id": "12", "permission_overwrites": []},
                {"id": "12", "type": 4, "name": "___hidden___", "flags": 1 << 17, "position": 0},
                {"id": "13", "type": 2, "name": "Lounge", "flags": 0, "position": 1},
            ],
        }))
        .unwrap();
        let hidden = server.channel("11").unwrap();
        assert_eq!(
            (hidden.name.as_str(), hidden.topic.as_deref()),
            ("No Access", None)
        );
        assert!(hidden.obfuscated);
        assert_eq!(server.categories["12"].name, "No Access");
        assert_eq!(
            server.access(hidden, "1", &[]),
            Access::Hidden,
            "hidden though no overwrite says so"
        );
        assert_eq!(
            server.access(server.channel("13").unwrap(), "1", &[]),
            Access::Join
        );
        // Shown again, it comes with its name.
        server.put_channel(
            &json!({"id": "11", "type": 2, "name": "Staff", "flags": 0, "guild_id": "10"}),
        );
        let shown = server.channel("11").unwrap();
        assert_eq!((shown.name.as_str(), shown.obfuscated), ("Staff", false));
        assert_eq!(server.access(shown, "1", &[]), Access::Join);
    }

    #[test]
    fn paused_invites_come_from_features_and_incidents() {
        let paused = server(&json!({
            "id": "10",
            "properties": {
                "name": "Test",
                "incidents_data": {"invites_disabled_until": "2030-01-01T00:00:00+00:00"},
            },
        }))
        .unwrap();
        let until = 1_893_456_000;
        assert_eq!(paused.invites_paused_until, Some(until));
        assert_eq!(paused.invites_paused(until - 1), Some(until));
        assert_eq!(paused.invites_paused(until), None, "resumed");
        let disabled = server(&json!({
            "id": "10", "properties": {"name": "Test", "features": ["INVITES_DISABLED"]},
        }))
        .unwrap();
        assert_eq!(disabled.invites_paused(until), Some(u64::MAX), "no end");
        let open = server(&json!({"id": "10", "properties": {"name": "Test"}})).unwrap();
        assert_eq!(open.invites_paused(0), None);
    }

    #[test]
    fn slowmode_and_forwarding_follow_permissions_and_features() {
        use permission::{MANAGE_MESSAGES, READ_MESSAGE_HISTORY};
        let mut server = server(&json!({
            "id": "10", "properties": {"name": "Test", "features": ["FORWARDING_DISABLED"]},
        }))
        .unwrap();
        assert!(server.forwarding_disabled);
        server.forwarding_disabled = false;
        server.roles = HashMap::from([
            ("10".into(), VIEW_CHANNEL | READ_MESSAGE_HISTORY),
            ("20".into(), MANAGE_MESSAGES),
        ])
        .into();
        let slow =
            parse_channel(&json!({"id": "11", "type": 0, "rate_limit_per_user": 30})).unwrap();
        assert_eq!(slow.slowmode, 30);
        assert!(server.slowed(&slow, "1", &[]));
        assert!(
            !server.slowed(&slow, "1", &["20".into()]),
            "moderators bypass it"
        );
        assert!(server.forwards_from(&slow, "1", &[]));
        let unread = Channel {
            overwrites: vec![Overwrite {
                id: "10".into(),
                member: false,
                allow: 0,
                deny: READ_MESSAGE_HISTORY,
            }]
            .into(),
            ..Default::default()
        };
        assert!(!server.forwards_from(&unread, "1", &[]));
    }

    #[test]
    fn a_timeout_leaves_its_member_viewing_and_reading() {
        use permission::{MANAGE_MESSAGES, READ_MESSAGE_HISTORY, SEND_MESSAGES};
        let mut server = Server {
            id: "10".into(),
            owner_id: Some("99".into()),
            roles: HashMap::from([
                (
                    "10".into(),
                    VIEW_CHANNEL | READ_MESSAGE_HISTORY | SEND_MESSAGES,
                ),
                ("20".into(), MANAGE_MESSAGES | permission::KICK_MEMBERS),
                ("30".into(), ADMINISTRATOR),
            ])
            .into(),
            my_timeout: Some(Timeout {
                user: "1".into(),
                until: u64::MAX,
            }),
            ..Default::default()
        };
        // Even a member's own overwrite doesn't give back what it takes.
        let general = Channel {
            overwrites: vec![Overwrite {
                id: "1".into(),
                member: true,
                allow: SEND_MESSAGES,
                deny: 0,
            }]
            .into(),
            ..Default::default()
        };
        let mods = ["20".to_owned()];
        assert_eq!(
            server.channel_permissions(&general, "1", &mods),
            VIEW_CHANNEL | READ_MESSAGE_HISTORY
        );
        assert_eq!(
            server.server_permissions("1", &mods),
            VIEW_CHANNEL | READ_MESSAGE_HISTORY
        );
        assert!(!server.may_send(&general, "1", &mods));
        assert_eq!(server.deletes(&general, "1", &mods), Deletes::Own);
        assert!(
            server.may_send(&general, "2", &mods),
            "only the one timed out"
        );
        assert_eq!(
            server.server_permissions("1", &["30".into()]),
            permission::ALL,
            "nor administrators"
        );
        server.my_timeout.as_mut().unwrap().user = "99".into();
        assert!(server.may_send(&general, "99", &[]), "nor the owner");
    }

    #[test]
    fn may_attach_follows_attach_files_and_overwrites() {
        use permission::{ATTACH_FILES, SEND_MESSAGES, VIEW_CHANNEL};
        let parent = Channel {
            id: "20".into(),
            overwrites: vec![Overwrite {
                id: "10".into(),
                member: false,
                allow: 0,
                deny: ATTACH_FILES,
            }]
            .into(),
            ..Default::default()
        };
        let allowed = Channel {
            id: "21".into(),
            ..Default::default()
        };
        let thread = Channel {
            id: "30".into(),
            parent: Some("20".into()),
            thread: Some(Box::new(Thread::default())),
            ..Default::default()
        };
        let server = Server {
            id: "10".into(),
            owner_id: Some("99".into()),
            roles: HashMap::from([("10".to_owned(), VIEW_CHANNEL | SEND_MESSAGES | ATTACH_FILES)])
                .into(),
            text_channels: vec![parent.clone(), allowed.clone()],
            ..Default::default()
        };
        assert!(server.may_attach(&allowed, "1", &[]));
        assert!(!server.may_attach(&parent, "1", &[]));
        assert!(
            !server.may_attach(&thread, "1", &[]),
            "a thread inherits its parent channel's overwrites"
        );
        assert!(server.may_attach(&parent, "99", &[]), "owner may attach");
    }

    #[test]
    fn deletes_follow_manage_messages_and_archived_threads() {
        use permission::{MANAGE_MESSAGES, SEND_MESSAGES};
        let mut server = Server {
            id: "10".into(),
            ..Default::default()
        };
        let general = Channel::default();
        assert_eq!(
            server.deletes(&general, "1", &["20".into()]),
            Deletes::Own,
            "without the roles"
        );
        server.roles = HashMap::from([
            (
                "10".into(),
                VIEW_CHANNEL | SEND_MESSAGES | SEND_MESSAGES_IN_THREADS,
            ),
            ("20".into(), MANAGE_MESSAGES),
        ])
        .into();
        assert_eq!(server.deletes(&general, "1", &[]), Deletes::Own);
        assert_eq!(server.deletes(&general, "1", &["20".into()]), Deletes::Any);
        let thread = |archived, locked| Channel {
            thread: Some(Box::new(Thread {
                archived,
                locked,
                ..Default::default()
            })),
            ..Default::default()
        };
        assert_eq!(
            server.deletes(&thread(false, true), "1", &["20".into()]),
            Deletes::Any,
            "an open thread, even locked"
        );
        assert_eq!(server.deletes(&thread(true, false), "1", &[]), Deletes::Own);
        assert_eq!(
            server.deletes(&thread(true, true), "1", &["20".into()]),
            Deletes::None
        );
        let quiet = Channel {
            overwrites: vec![Overwrite {
                id: "10".into(),
                member: false,
                allow: 0,
                deny: SEND_MESSAGES_IN_THREADS,
            }]
            .into(),
            ..thread(true, false)
        };
        assert_eq!(
            server.deletes(&quiet, "1", &["20".into()]),
            Deletes::None,
            "one it may not open again"
        );
        let message = |author: &str, invoker: Option<&str>| crate::message::Message {
            author_id: author.into(),
            invoker: invoker.map(str::to_owned),
            ..Default::default()
        };
        assert!(Deletes::Own.allow(&message("1", None), "1"));
        assert!(!Deletes::Own.allow(&message("2", None), "1"));
        assert!(
            Deletes::Own.allow(&message("2", Some("1")), "1"),
            "an app's answer to its command"
        );
        assert!(!Deletes::Own.allow(&message("2", Some("3")), "1"));
        assert!(Deletes::Any.allow(&message("2", None), "1"));
        assert!(!Deletes::None.allow(&message("1", None), "1"));
        let call = crate::message::Message {
            undeletable: true,
            ..message("1", None)
        };
        assert!(!Deletes::Any.allow(&call, "1"));
    }

    #[test]
    fn placing_channels_moves_them_and_says_where_they_were() {
        let mut server = server(&json!({
            "id": "10",
            "channels": [
                {"id": "4", "type": 4, "name": "Talk", "position": 0},
                {"id": "5", "type": 4, "name": "Games", "position": 1},
                {"id": "11", "type": 0, "name": "general", "position": 0, "parent_id": "4"},
                {"id": "12", "type": 0, "name": "news", "position": 1, "parent_id": "4"},
            ],
        }))
        .unwrap();
        let placement = |id: &str, position, parent: Option<Option<&str>>| Placement {
            id: id.into(),
            position,
            parent: parent.map(|parent| parent.map(str::to_owned)),
        };
        let was = server.place(&[
            placement("12", 0, Some(Some("5"))),
            placement("11", 1, None),
            placement("5", 0, None),
            placement("4", 1, None),
        ]);
        assert_eq!(
            was,
            [
                placement("12", 1, Some(Some("4"))),
                placement("11", 0, None),
                placement("5", 1, None),
                placement("4", 0, None),
            ]
        );
        let order: Vec<_> = server
            .text_channels
            .iter()
            .map(|channel| (channel.id.as_str(), channel.parent.as_deref()))
            .collect();
        assert_eq!(
            order,
            [("12", Some("5")), ("11", Some("4"))],
            "Games comes first"
        );
        server.place(&was);
        assert_eq!(server.text_channels[0].id, "11");
    }

    #[test]
    fn categories_keep_their_overwrites() {
        let mut server = server(&json!({
            "id": "10",
            "roles": [{"id": "10", "permissions": VIEW_CHANNEL.to_string()},
                      {"id": "20", "permissions": "0"}],
            "channels": [{"id": "4", "type": 4, "name": "Staff", "position": 0,
                          "permission_overwrites": [
                              {"id": "10", "type": 0, "allow": "0", "deny": VIEW_CHANNEL.to_string()},
                              {"id": "20", "type": 0, "allow": VIEW_CHANNEL.to_string(), "deny": "0"},
                          ]}],
        }))
        .unwrap();
        let sees = |server: &Server, roles: &[String]| {
            server
                .category_permissions("4", "1", roles)
                .map(|held| held & VIEW_CHANNEL != 0)
        };
        assert_eq!(sees(&server, &[]), Some(false));
        assert_eq!(sees(&server, &["20".into()]), Some(true));
        assert_eq!(server.category_permissions("5", "1", &[]), None);
        // CHANNEL_UPDATE opens it to everyone.
        server.put_channel(&json!({"id": "4", "type": 4, "name": "Staff", "position": 0}));
        assert_eq!(sees(&server, &[]), Some(true));
    }

    #[test]
    fn server_permissions_and_the_role_hierarchy() {
        use permission::*;
        let mut server = server(&json!({
            "id": "10", "owner_id": "99",
            "properties": {"name": "Test", "default_message_notifications": 0},
            "roles": [
                {"id": "10", "name": "@everyone", "permissions": "1024", "position": 0},
                {"id": "20", "name": "Mods", "permissions": (KICK_MEMBERS | MANAGE_ROLES).to_string(), "position": 3},
                {"id": "30", "name": "Helpers", "permissions": "0", "position": 2},
                {"id": "40", "name": "Admins", "permissions": ADMINISTRATOR.to_string(), "position": 5},
                {"id": "50", "name": "Bot", "permissions": "0", "position": 1, "managed": true},
            ],
        }))
        .unwrap();
        assert_eq!(server.default_level, Level::All);
        let mods = ["20".to_owned()];
        let helpers = ["30".to_owned()];
        let admins = ["40".to_owned()];
        let may = |user: &str, roles: &[String], bit: u64| {
            server.server_permissions(user, roles) & bit != 0
        };
        assert!(may("1", &mods, KICK_MEMBERS));
        assert!(!may("1", &mods, BAN_MEMBERS));
        assert!(!may("1", &[], KICK_MEMBERS));
        assert!(may("1", &[], VIEW_CHANNEL), "from @everyone");
        assert!(
            may("1", &admins, MODERATE_MEMBERS),
            "administrators may all"
        );
        assert!(may("99", &[], MANAGE_GUILD), "so may the owner");

        // A member acts on those below their highest role, never the owner
        // or themselves; the owner acts on everyone else.
        assert!(server.outranks("1", &mods, "2", &helpers));
        assert!(!server.outranks("2", &helpers, "1", &mods));
        assert!(!server.outranks("1", &mods, "3", &mods), "an equal");
        assert!(!server.outranks("1", &admins, "99", &[]));
        assert!(server.outranks("99", &[], "1", &admins));
        assert!(!server.outranks("1", &admins, "1", &admins));

        // Roles below one's highest, with Manage Roles, but not @everyone
        // or a managed one.
        assert!(server.may_grant("1", &mods, "30"));
        assert!(!server.may_grant("1", &mods, "20"), "not their own level");
        assert!(!server.may_grant("1", &mods, "40"));
        assert!(!server.may_grant("1", &mods, "50"), "managed");
        assert!(!server.may_grant("1", &mods, "10"), "@everyone");
        assert!(!server.may_grant("2", &helpers, "50"));
        assert!(!server.may_grant("2", &helpers, "10"));
        assert!(!server.may_grant("2", &["30".to_owned()], "10"));
        assert!(server.may_grant("99", &[], "40"), "the owner grants any");
        assert!(!server.may_grant("99", &[], "77"), "not one it lacks");
        assert!(server.may_grant("1", &admins, "20"));

        server.remove_role("50");
        assert!(server.managed_roles.is_empty());
    }

    #[test]
    fn falls_back_to_default_avatars() {
        assert_eq!(
            avatar("1", Some("abc")),
            "https://cdn.discordapp.com/avatars/1/abc.png?size=128"
        );
        // (1400000000000000200 >> 22) % 6 == 2
        assert_eq!(
            avatar("1400000000000000200", None),
            "https://cdn.discordapp.com/embed/avatars/2.png"
        );
    }

    #[test]
    fn prefers_display_names() {
        assert_eq!(
            display_name(&json!({"username": "ann", "global_name": "Ann"})),
            Some("Ann")
        );
        assert_eq!(
            display_name(&json!({"username": "ann", "global_name": null})),
            Some("ann")
        );
    }

    #[test]
    fn a_thread_goes_quiet_its_archive_duration_after_its_last_activity() {
        let at = |ms: u64| crate::message::snowflake_at(ms).to_string();
        let day = 86_400_000;
        let start = 1_760_000_000_000;
        let thread = parse_thread(&json!({
            "id": at(start), "type": 11, "name": "Plans", "parent_id": "11",
            "thread_metadata": {"archived": false, "auto_archive_duration": 1440,
                "archive_timestamp": "2025-10-09T08:53:20+00:00"},
        }))
        .unwrap();
        let details = thread.thread.as_deref().unwrap();
        assert_eq!(
            (details.archive_after, details.archive_changed),
            (1440, start)
        );
        // A day after it started, or after its newest message.
        assert_eq!(details.quiet_at(&thread.id), start + day);
        let mut later = details.clone();
        later.last_message = at(start + 2 * day).parse().unwrap();
        assert_eq!(later.quiet_at(&thread.id), start + 3 * day);
        // Opened again after its newest message, a day after that.
        later.archive_changed = start + 4 * day;
        assert_eq!(later.quiet_at(&thread.id), start + 5 * day);
        // Without a duration, never.
        later.archive_after = 0;
        assert_eq!(later.quiet_at(&thread.id), u64::MAX);
    }

    #[test]
    fn a_group_dm_knows_who_made_it_and_a_dm_has_no_maker() {
        let group = private_channel(&json!({
            "id": "5", "type": 3, "owner_id": "2", "recipient_ids": ["2", "3"],
        }))
        .unwrap();
        assert_eq!(group.owner.as_deref(), Some("2"));
        let dm = private_channel(&json!({
            "id": "6", "type": 1, "owner_id": "2", "recipient_ids": ["2"],
        }))
        .unwrap();
        assert_eq!(dm.owner, None);
    }

    #[test]
    fn a_group_dm_sorts_recipients_deterministically_by_snowflake() {
        let from_ids = private_channel(&json!({
            "id": "5", "type": 3, "icon": "", "recipient_ids": ["10", "2", "3", "2"],
        }))
        .unwrap();
        assert_eq!(from_ids.recipients, ["2", "3", "10"]);
        assert_eq!(from_ids.icon, None);

        let from_users = private_channel(&json!({
            "id": "5",
            "type": 3,
            "recipients": [{"id": "30"}, {"id": "5"}, {"id": "12"}],
        }))
        .unwrap();
        assert_eq!(from_users.recipients, ["5", "12", "30"]);
    }

    #[test]
    fn client_state_and_partial_ready_guilds_merge_onto_cached_servers() {
        let initial_ready = json!({
            "api_code_version": 1,
            "read_state": {"version": 7, "partial": false, "entries": []},
            "user_guild_settings": {"version": 3, "partial": false, "entries": []},
            "guilds": [{
                "id": "10",
                "version": 42,
                "data_mode": "full",
                "properties": {"name": "Alpha", "premium_tier": 1, "features": []},
                "member_count": 5,
                "channels": [
                    {"id": "11", "name": "general", "type": 0, "position": 0},
                    {"id": "12", "name": "old", "type": 0, "position": 1},
                ],
                "roles": [
                    {"id": "10", "name": "@everyone", "permissions": "1024", "position": 0},
                    {"id": "20", "name": "Mods", "permissions": "8", "position": 1},
                ],
                "emojis": [
                    {"id": "100", "name": "old_emoji", "animated": false},
                    {"id": "101", "name": "keep_emoji", "animated": true},
                ],
                "stickers": [
                    {"id": "200", "name": "Old", "format_type": 1, "tags": "x"},
                ],
            }],
        });
        let full = servers(&initial_ready);
        let full_arcs: Vec<Arc<Server>> = full.into_iter().map(Arc::new).collect();
        let state =
            ClientState::from_ready(&initial_ready, &ClientState::default(), 999, &full_arcs);
        assert_eq!(state.guild_versions.get("10"), Some(&42));
        assert_eq!(state.read_state_version, 7);
        assert_eq!(state.user_guild_settings_version, 3);
        assert_eq!(state.highest_last_message_id, 999);
        assert_eq!(state.api_code_version, 1);

        let identify = state.identify_json();
        assert_eq!(identify["guild_versions"]["10"], 42);
        assert_eq!(identify["highest_last_message_id"], "999");
        assert_eq!(identify["read_state_version"], 7);
        assert_eq!(identify["user_guild_settings_version"], 3);
        assert_eq!(identify["user_settings_version"], -1);
        assert_eq!(identify["private_channels_version"], "0");
        assert_eq!(identify["api_code_version"], 1);
        assert_eq!(
            ClientState::default().identify_json(),
            json!({"guild_versions": {}})
        );

        let cached = vec![crate::marked::MarkedServer {
            server: full_arcs[0].clone(),
            ..Default::default()
        }];
        let partial_ready = json!({
            "guilds": [{
                "id": "10",
                "version": 43,
                "data_mode": "partial",
                "member_count": 6,
                "premium_subscription_count": 3,
                "partial_updates": {
                    "deleted_channel_ids": ["12"],
                    "channels": [{"id": "13", "name": "new-room", "type": 0, "position": 1}],
                    "deleted_role_ids": ["20"],
                    "roles": [{"id": "21", "name": "Helpers", "permissions": "0", "position": 2}],
                    "deleted_emoji_ids": ["100"],
                    "emojis": [{"id": "102", "name": "wave", "animated": false}],
                    "deleted_sticker_ids": ["200"],
                    "stickers": [{"id": "201", "name": "Hi", "format_type": 1, "tags": "hi"}],
                },
            }],
        });
        let merged = servers_with_cache(&partial_ready, &cached);
        assert_eq!(merged.len(), 1);
        let s = &merged[0];
        assert_eq!(s.name, "Alpha");
        assert_eq!(s.member_count, Some(6));
        let ch_names: Vec<&str> = s.text_channels.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(ch_names, ["general", "new-room"]);
        assert!(!s.roles.contains_key("20"));
        assert!(s.roles.contains_key("21"));
        let emoji_names: Vec<&str> = s.emojis.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(emoji_names, ["keep_emoji", "wave"]);
        let sticker_names: Vec<&str> = s.stickers.iter().map(|st| st.name.as_str()).collect();
        assert_eq!(sticker_names, ["Hi"]);
        assert_eq!(s.boosts, 3, "beside properties, which didn't come");

        // Discord couldn't say what was deleted: the next READY asks for
        // the server in full.
        let merged_arcs: Vec<Arc<Server>> = merged.into_iter().map(Arc::new).collect();
        let unsynced = json!({"guilds": [{
            "id": "10",
            "version": 44,
            "data_mode": "partial",
            "unable_to_sync_deletes": true,
        }]});
        let state = ClientState::from_ready(&unsynced, &state, 999, &merged_arcs);
        assert!(state.guild_versions.is_empty());
    }
}
