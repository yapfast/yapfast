//! Yapfast's Discord connection: one gateway session kept open while Yapfast runs.
//! It tracks the account's servers, their channels and who is in voice,
//! passes on live message events, and hands the voice server details for a
//! join to the voice worker.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, RwLock},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use tokio::sync::{broadcast, mpsc, oneshot, watch};

use crate::{
    activity, activity_feed,
    api::{self, Api, PAGE, Span},
    cache, commands, forum, gift, guild, interactions, invite, limits,
    marked::MarkedServer,
    member_list::{ListedMember, Presence, Rows},
    mention_kind::MentionKinds,
    message::{self, Message, Names, Page, Reply},
    mfa,
    notifications::Change,
    oauth,
    profile::{self, Badge, Profile},
    profile_effect,
    ready::{self, PRIVATE, Server},
    scheduled_event, search, server_settings,
    settings::{self, CustomStatus},
    soundboard,
    stream::StreamServer,
};

mod history;
mod live;
mod marks;
mod member_lists;
mod member_search;
mod plugin_rest;
mod publisher;
mod read_acks;
mod session;
mod stream_openings;
mod tracker;
mod voice_join;

/// A voice assignment, pending or in use, ended with its gateway session.
#[derive(Debug)]
pub struct GatewayLost;

impl std::fmt::Display for GatewayLost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Lost the connection to Discord. Join again when it's back.")
    }
}
impl std::error::Error for GatewayLost {}

use member_lists::MemberLists;
use session::Shared;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Connecting,
    Online,
    /// Disconnected, with a reason a person can act on; Yapfast reconnects.
    Offline(String),
    /// Disconnected for good, as reconnecting can't help, with what to do.
    /// `relink`: Discord refused the saved login, so only linking the
    /// account again brings it back.
    Stopped {
        reason: String,
        relink: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VoiceMember {
    pub user_id: String,
    pub name: String,
    /// The address of the avatar Discord shows for them on this server.
    pub avatar: String,
    /// Muted or deafened, by themselves or by the server.
    pub muted: bool,
    pub deafened: bool,
    /// Muted or deafened by the server, which a moderator chose, and
    /// Discord's client shows in red.
    pub server_muted: bool,
    /// Suppressed by Discord (permissions, AFK or stage audience), or
    /// still waiting to accept an invitation to speak on a stage.
    pub speaking_blocked: bool,
    pub server_deafened: bool,
    /// Sharing their screen with Go Live.
    pub streaming: bool,
    /// Their camera is on.
    pub video: bool,
    /// This account, in the call on another client, such as Discord's app
    /// on a phone, rather than on this gateway session.
    pub elsewhere: bool,
    /// When this session saw them join the channel, in Unix seconds; none
    /// for those already there when it started.
    pub joined: Option<u64>,
    /// The display name style they draw their name with in the call's
    /// server, or everywhere, and the server tag they wear by it, as their
    /// member row has them: voice states carry neither.
    pub style: Option<crate::collectibles::Style>,
    pub tag: Option<crate::message::Tag>,
}

/// The linked account, as Discord shows it outside any server.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Account {
    pub name: String,
    /// Its username, such as `derfayberr`, which the account card shows
    /// under the pointer; empty while unknown.
    #[serde(default)]
    pub username: String,
    /// The address of its avatar.
    pub avatar: String,
    /// The decoration it wears around its avatar, and its nameplate.
    #[serde(default)]
    pub decoration: Option<Arc<str>>,
    #[serde(default)]
    pub nameplate: Option<crate::collectibles::Nameplate>,
    /// Its Nitro: 0 none, 1 Nitro Classic, 2 Nitro, 3 Nitro Basic; see
    /// [`crate::api::upload_limit`].
    pub premium_type: u8,
    /// It has two-factor authentication on, which a server owner needs to
    /// change whether moderators do.
    #[serde(default)]
    pub mfa_enabled: bool,
    /// It has an email address, to which Discord sends the code that gives
    /// a server away when two-factor authentication is off; only whether,
    /// not the address.
    #[serde(default)]
    pub has_email: bool,
    /// Discord lets it see age-restricted content, as its `nsfw_allowed`
    /// says: an adult's, by the birthday it gave. Apps' age-restricted
    /// commands are offered to no other.
    #[serde(default)]
    pub nsfw_allowed: bool,
    /// Its settings offer apps' age-restricted commands in DMs.
    #[serde(default)]
    pub nsfw_commands_in_dms: bool,
}

/// One of the two members shown on a group DM's fallback icon when it has no
/// custom icon and more than two members.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct GroupMemberAvatar {
    pub id: String,
    pub name: String,
    pub avatar: String,
}

/// A DM or group DM, as the DM list shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Conversation {
    pub id: String,
    pub name: String,
    /// The other person's avatar in a DM, or a group DM's custom icon.
    pub avatar: Option<String>,
    /// When a group DM has no custom icon and more than two members, the first
    /// two other members (sorted by user id) whose avatars layer to form its
    /// fallback icon.
    #[serde(default)]
    pub group_avatars: Option<[GroupMemberAvatar; 2]>,
    /// The decoration the other person in a DM wears around their avatar.
    #[serde(default)]
    pub decoration: Option<Arc<str>>,
    /// The nameplate the other person in a DM equips.
    #[serde(default)]
    pub nameplate: Option<crate::collectibles::Nameplate>,
    /// The display name style of the other person in a DM.
    #[serde(default)]
    pub style: Option<crate::collectibles::Style>,
    pub group: bool,
    /// A group DM given a name of its own, which `name` is; without one,
    /// `name` lists its members.
    #[serde(default)]
    pub named: bool,
    /// The server tag the other person in a DM wears by their name.
    #[serde(default)]
    pub tag: Option<crate::message::Tag>,
    /// The other person is Discord's own account, which is marked as official.
    #[serde(default)]
    pub official: bool,
    /// A one-to-one DM nobody has written in yet, where the DM list offers to
    /// wave.
    #[serde(default)]
    pub empty: bool,
    /// Everyone in it, this account included.
    pub people: usize,
    /// Everyone else in a group DM, by user id, as Discord lists them.
    #[serde(default)]
    pub members: Vec<String>,
    /// Who made a group DM; its member list crowns them.
    #[serde(default)]
    pub owner: Option<String>,
    /// A message request, waiting to be accepted or ignored. Requests count
    /// no mentions, and spam isn't unread either.
    pub request: bool,
    /// A request Discord thinks is spam.
    pub spam: bool,
    /// The other person in a DM; none in a group.
    pub person: Option<String>,
    pub unread: bool,
    /// Unread messages, as every message in a DM counts as a mention.
    pub mentions: u64,
    /// The snowflake of the last message this account read here, or 0.
    #[serde(default)]
    pub last_read: u64,
    /// Muted in this account's notification settings, for now or for good.
    #[serde(default)]
    pub muted: bool,
    /// A call is going on here. Who is in it is in [`Snapshot::voice`].
    pub call: bool,
    #[serde(skip)]
    pub call_region: Option<Arc<str>>,
    /// Whom Discord is ringing for the call, this account perhaps among them.
    #[serde(skip)]
    pub ringing: Vec<VoiceMember>,
    /// A one-to-one DM's other person: whether they're around, when Discord
    /// says so of a friend, and their custom status or what they're doing.
    /// Not saved, since it's stale by the next start.
    #[serde(skip)]
    pub presence: Option<Presence>,
    #[serde(skip)]
    pub activity: Option<String>,
    #[serde(skip)]
    pub activities: crate::activity::Activities,
    /// A message request's latest message, as the requests list shows it.
    #[serde(default)]
    pub preview: Option<Preview>,
}

/// A message request's latest message, in short.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct Preview {
    /// Its snowflake, which says when it came.
    pub id: String,
    /// Discord Markdown, its mentions as names.
    pub text: String,
    /// How many files it carries, said when it has no text.
    pub files: usize,
}

/// A friend request, sent to this account or by it.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FriendRequest {
    pub user_id: String,
    pub name: String,
    pub avatar: String,
    /// Sent to this account, rather than by it.
    pub incoming: bool,
    /// Discord took it for spam.
    pub spam: bool,
}

/// Someone this account blocked, as the blocked list shows them.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BlockedUser {
    pub user_id: String,
    pub name: String,
    /// Their username, such as `ann`, when their name is a display name.
    pub username: Option<String>,
    pub avatar: String,
}

/// A friend as the friends list shows them.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Friend {
    pub user_id: String,
    /// The nickname this account gave them, else their name.
    pub name: String,
    pub avatar: String,
    /// The address of the decoration they wear around their avatar.
    #[serde(default)]
    pub decoration: Option<Arc<str>>,
    /// The nickname this account gave them.
    #[serde(default)]
    pub nickname: Option<String>,
    /// When they became friends, in Unix milliseconds, from the
    /// relationship's `since`.
    #[serde(default)]
    pub since: Option<u64>,
    /// Whether they're around and their custom status or what they're doing,
    /// when Discord says. Not saved, since it's stale by the next start.
    #[serde(skip)]
    pub presence: Option<Presence>,
    #[serde(skip)]
    pub activity: Option<String>,
    #[serde(skip)]
    pub activities: crate::activity::Activities,
    /// Their display name style, as `Names` knows it.
    #[serde(skip)]
    pub style: Option<crate::collectibles::Style>,
}

/// Someone this account can start a DM with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Person {
    pub id: String,
    pub name: String,
    pub avatar: String,
    /// A Discord friend, rather than someone known from a server or a message.
    pub friend: bool,
}

/// A page of a channel's list of threads, in the order Discord gave it:
/// each has [`ready::Channel::thread`], and its access set, and those this
/// account may not see are left out.
#[derive(Debug, Default)]
pub struct ThreadPage {
    pub threads: Vec<ready::Channel>,
    /// Discord has more after these.
    pub more: bool,
    /// In a forum, each post's first message, by post, as its card shows
    /// it; none where it was deleted.
    pub starters: Starters,
}

/// Forum posts' first messages, by post id; none for one deleted.
pub type Starters = Vec<(String, Option<forum::Starter>)>;

/// Someone who reacted to a message, as a list of them shows them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reactor {
    pub id: String,
    /// Their name where the message is: a server nickname, a display name
    /// or a username.
    pub name: String,
    pub username: String,
    pub avatar: String,
    /// It's this account.
    pub me: bool,
}

/// Messages a search found: one page, and how many it found in all.
#[derive(Debug, Default)]
pub struct Found {
    pub total: u32,
    pub messages: Vec<Message>,
    /// Discord is still indexing older messages, so it may find more
    /// later: its `doing_deep_historical_index`.
    pub indexing_older: bool,
    /// The words it was asked to find, its `content`.
    pub words: String,
    /// The threads its messages are in, as Discord sends them with it: each
    /// one's id, name and channel.
    pub threads: Vec<(String, String, Option<String>)>,
}

/// Which of Discord's affinity lists to read (docs.discord.food,
/// resources/user).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Affinities {
    /// `GET /users/@me/affinities/users`: `{ user_id, affinity }` each.
    Users,
    /// `GET /users/@me/affinities/v2/users`: the probabilities and ranks.
    UsersDetailed,
    /// `GET /users/@me/affinities/guilds`: `{ guild_id, affinity }` each.
    Servers,
}

impl Affinities {
    pub(crate) fn path(self) -> &'static str {
        match self {
            Affinities::Users => "/users/@me/affinities/users",
            Affinities::UsersDetailed => "/users/@me/affinities/v2/users",
            Affinities::Servers => "/users/@me/affinities/guilds",
        }
    }
}

/// What a search came to: messages, or Discord still indexing what it
/// searches after the client would have stopped asking.
#[derive(Debug)]
pub enum Searched {
    Found(Found),
    Indexing,
}

/// How many times a search asks again while Discord indexes what it
/// searches, as its client does, and how long it waits when Discord
/// doesn't say; and the longest it waits for one try whatever Discord says.
const SEARCH_ATTEMPTS: u32 = 5;
const SEARCH_RETRY: Duration = Duration::from_secs(5);
const SEARCH_RETRY_MOST: Duration = Duration::from_secs(60);

/// What a search's text is checked against: see [`Service::search_query`].
/// Without `people`, it notes who's named and takes them all, to look them
/// up before reading the text again.
struct Lookup {
    server: bool,
    channels: Vec<(String, String)>,
    me: Option<String>,
    people: Option<HashMap<search::Who, Option<String>>>,
    asked: std::cell::RefCell<Vec<search::Who>>,
}

impl search::Context for Lookup {
    fn has_channels(&self) -> bool {
        self.server
    }

    fn channels_named(&self, name: &str) -> Vec<String> {
        self.channels
            .iter()
            .filter(|(known, _)| known == name)
            .map(|(_, id)| id.clone())
            .collect()
    }

    fn person(&self, who: &search::Who) -> Option<String> {
        if *who == search::Who::Me {
            return self.me.clone();
        }
        match &self.people {
            Some(people) => people.get(who).cloned().flatten(),
            None => {
                let mut asked = self.asked.borrow_mut();
                if !asked.contains(who) {
                    asked.push(who.clone());
                }
                Some(String::new())
            }
        }
    }
}

/// The longest a search waits in all while Discord indexes what it
/// searches, asking again as often as Discord says.
const SEARCH_PATIENCE: Duration = Duration::from_secs(30);

/// How long to wait before searching again, as Discord's answer that it's
/// still indexing asks, or `None` once that would wait past
/// [`SEARCH_PATIENCE`] in all.
fn index_wait(answer: &Value, waited: &mut Duration) -> Option<Duration> {
    let wait = answer["retry_after"].as_f64().unwrap_or(1.0);
    let wait = crate::limits::sent_seconds(wait, Duration::from_millis(500), SEARCH_PATIENCE);
    *waited += wait;
    (*waited <= SEARCH_PATIENCE).then_some(wait)
}
/// How many minutes of quiet archive a thread, unless its channel says.
const DEFAULT_ARCHIVE: u16 = 4320;
/// Discord's answer to a search of a DM it hasn't indexed yet.
const INDEX_NOT_READY: u64 = 110000;

/// What the account looks like now. [`crate::cache`] keeps all but the live
/// parts, the connection and voice, to show on the next start.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Snapshot {
    /// Changes on READY, never on RESUMED. No session credentials leave the tracker.
    #[serde(skip)]
    pub gateway_epoch: u64,
    #[serde(skip)]
    pub status: Status,
    pub user_id: Option<String>,
    pub account: Option<Account>,
    /// Each server and this account's marks in it, each shared between
    /// snapshots while unchanged, so a change of the marks alone copies
    /// none of the server.
    pub servers: Vec<MarkedServer>,
    /// The folders in the account's server list. Their servers sit together
    /// in [`Self::servers`], in the folder's order.
    #[serde(default)]
    pub folders: Vec<settings::Folder>,
    /// Shared until the account's Favorites change, including empty updates.
    #[serde(default)]
    pub favorites: Arc<crate::favorites::Favorites>,
    /// DMs and group DMs, the latest conversation first. Each DM, and each
    /// list of people below, is shared between snapshots while it stays the
    /// same.
    pub conversations: Vec<Arc<Conversation>>,
    /// The account's friends, by user id.
    pub friends: Arc<[String]>,
    /// The same friends by name, as the friends list shows them.
    #[serde(default)]
    pub friend_list: Arc<[Friend]>,
    /// Those this account blocked, by user id. Their messages show collapsed,
    /// and they don't notify.
    pub blocked: Arc<[String]>,
    /// The same people by name, as the blocked list shows them.
    #[serde(default)]
    pub blocked_list: Arc<[BlockedUser]>,
    /// Those this account ignores, by user id.
    #[serde(default)]
    pub ignored: Arc<[String]>,
    /// The same ignored people by name, as Settings lists them.
    #[serde(default)]
    pub ignored_list: Arc<[BlockedUser]>,
    /// This account's status: `online`, `idle`, `dnd` or `invisible`.
    pub presence: String,
    /// This account's custom status, until it ends.
    pub custom_status: Option<CustomStatus>,
    /// Whether this account shares the game it plays, as its settings say:
    /// not before Discord has said.
    #[serde(default)]
    pub show_game: bool,
    /// Goes up each time Discord says this account's linked accounts
    /// changed, as linking one on Discord's site does.
    #[serde(skip)]
    pub connections_changed: u64,
    /// The settings' `status` as Discord last sent it, its protobuf bytes:
    /// what this account's next change to it starts from. Not kept, as
    /// READY sends it again.
    #[serde(skip)]
    pub status_settings: Option<Arc<[u8]>>,
    /// Per-server privacy restriction lists from `PreloadedUserSettings.privacy`.
    #[serde(default)]
    pub privacy: Arc<settings::PrivacySettings>,
    /// The game this account shows it plays now.
    #[serde(skip)]
    pub playing: Option<Arc<crate::own_activity::Playing>>,
    /// What this account shows it's doing, here and on its other devices, as
    /// its own profile shows it.
    #[serde(skip)]
    pub own_activities: crate::activity::Activities,
    /// The soundboard's volume, from 0 to 100 on the power curve of the
    /// other volumes, and the sounds that play as this account joins
    /// voice, as its settings keep them; the volume is none until they say,
    /// which is [`soundboard::DEFAULT_VOLUME`].
    #[serde(skip)]
    pub soundboard_volume: Option<f32>,
    #[serde(skip)]
    pub join_sounds: Arc<[soundboard::JoinSound]>,
    /// Friend requests waiting for an answer: those sent to this account
    /// first, then those it sent, the newest first in each.
    pub friend_requests: Arc<[FriendRequest]>,
    /// Who is in each voice channel, by channel id and then by name.
    #[serde(skip)]
    pub voice: HashMap<String, Vec<VoiceMember>>,
    /// When each busy server voice channel's session started, in Unix
    /// seconds, by channel id, as Discord says: the time its first person
    /// joined, which a channel's row counts from.
    #[serde(skip)]
    pub voice_started: Arc<HashMap<String, u64>>,
    /// The channel whose member list is on screen, and how many people can
    /// read it.
    #[serde(skip)]
    pub listed: Option<(String, u64)>,
    /// The server channel or thread on screen, and a thread beside it, by
    /// id: a thread this account isn't in lists while it shows.
    #[serde(skip)]
    pub viewing: Vec<String>,
    /// Who is who, as the service knows them; see [`SharedNames`].
    #[serde(skip)]
    pub names: SharedNames,
}

/// The service's [`Names`], shared with each snapshot rather than copied
/// into it, so a menu can read a member's roles and timeout when it opens.
#[derive(Clone, Default)]
pub struct SharedNames(Arc<RwLock<Names>>);

impl SharedNames {
    pub fn new(names: Arc<RwLock<Names>>) -> Self {
        Self(names)
    }

    pub fn read(&self) -> std::sync::RwLockReadGuard<'_, Names> {
        self.0
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl std::fmt::Debug for SharedNames {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("SharedNames")
    }
}

/// A message event from the gateway, for any channel.
#[derive(Clone, Debug)]
pub enum Live {
    /// INTERACTION_CREATE: Discord passed this account's interaction to its
    /// app, which gave it `id`. A message that answers it names that id in
    /// its `interaction_metadata`.
    InteractionCreated {
        nonce: String,
        id: String,
    },
    /// INTERACTION_MODAL_CREATE: an app answered with a form, as Discord
    /// sends it, with the interaction's `nonce`.
    InteractionModal(Value),
    /// INTERACTION_IFRAME_MODAL_CREATE: an app answered with a web page to
    /// show in a window, as Discord sends it. Yapfast doesn't show those.
    InteractionPage(Value),
    /// INTERACTION_FAILURE, with Discord's `reason_code`; see
    /// [`interactions::failure_reason`].
    InteractionFailure {
        nonce: String,
        reason: u64,
    },
    /// INTERACTION_SUCCESS: the app answered.
    InteractionSuccess {
        nonce: String,
    },
    /// APPLICATION_COMMAND_AUTOCOMPLETE_RESPONSE: an app's choices for the
    /// option being typed, as Discord sends them; [`Discord::autocomplete`]
    /// waits for its own.
    AutocompleteChoices {
        nonce: String,
        choices: Value,
    },
    /// Kept command indexes are out of date, which
    /// [`Discord::command_index`] then fetches again: a new gateway
    /// session's, GUILD_APPLICATION_COMMAND_INDEX_UPDATE's or
    /// USER_APPLICATION_UPDATE's.
    CommandIndexStale(commands::Stale),
    /// The Activity panel's feed has something new, to fetch after this long.
    ActivityFeedStale {
        refresh_after_ms: Option<u64>,
    },
    Created(Message),
    /// A new message that should notify this account, by its notification settings,
    /// in a server or, with none, a DM.
    Notify {
        guild: Option<String>,
        message: Message,
    },
    Updated(Message),
    Deleted {
        channel: String,
        id: String,
    },
    Reaction {
        channel: String,
        message: String,
        key: String,
        emoji: String,
        animated: bool,
        me: bool,
        added: bool,
        /// Who reacted, or took theirs back, by id.
        user: String,
    },
    /// Someone voted for an answer of a poll, or took their vote back.
    Vote {
        channel: String,
        message: String,
        answer: u64,
        me: bool,
        added: bool,
    },
    /// Every reaction, or every one with `key`, was removed.
    ReactionsCleared {
        channel: String,
        message: String,
        key: Option<String>,
    },
    /// Someone else started typing; it lasts about ten seconds unless they type on.
    Typing {
        guild: Option<String>,
        channel: String,
        user: String,
        name: String,
    },
    /// Names were learned, so mentions and authors may render differently.
    Names,
    /// The member list of the channel last viewed, as it stands now, and
    /// for a server's, where its members fall in it, sized to its full
    /// count.
    Members {
        channel: String,
        members: Vec<ListedMember>,
        rows: Option<Rows>,
    },
    /// The account's favourite GIFs, all of them, as another client or this
    /// one changed them.
    FavoriteGifs(Vec<crate::gifs::Favorite>),
    /// The servers and channels this account used, as another client counted
    /// them; see [`crate::frecency`].
    PlacesUsed(Vec<(String, crate::frecency::Uses)>),
    /// The account's favourite emoji and the emoji it uses, as another
    /// client changed them; see [`crate::frecency::Emojis`].
    Emojis(crate::frecency::Emojis),
    /// Who watches a stream this account is in, and whether it's paused.
    StreamUpdated {
        stream_key: String,
        viewers: Vec<String>,
        paused: bool,
    },
    /// A stream this account shared or watched ended, with Discord's reason
    /// such as "user_requested" or "stream_full".
    StreamEnded {
        stream_key: String,
        reason: Option<String>,
    },
    /// Discord asked for a captcha on an API request: `Some(url)` opens the
    /// local challenge page in the browser, and `None` signals waiting ended.
    Captcha(Option<String>),
    /// Someone started a Discord Activity in `channel`.
    ActivityStarted {
        channel: String,
    },
    /// This account is in `channel`, a voice channel of `guild`: where it
    /// joined, or where someone such as a bot moved it.
    VoiceChannel {
        guild: String,
        channel: String,
    },
    /// This account joined voice in `guild`, or with [`PRIVATE`] a DM call,
    /// on another client, such as Discord's app on a phone. That takes over
    /// from a call Yapfast has, which ends without leaving: leaving would end
    /// the other client's call too.
    VoiceElsewhere {
        guild: String,
    },
    /// Discord moved this account's call in `guild`, or with [`PRIVATE`] its
    /// DM call, to another voice server, which the call connects to.
    VoiceMoved {
        guild: String,
        server: VoiceServer,
    },
    /// Discord moved a stream this account shares or watches to another
    /// server.
    StreamMoved(StreamServer),
    /// Discord holds a request back until this account confirms with
    /// two-factor authentication, by one of `methods`; the prompt is
    /// answered by [`Discord::finish_mfa`] or [`Discord::cancel_mfa`] with
    /// its id.
    MfaRequired {
        id: u64,
        methods: Vec<mfa::Method>,
    },
    /// A server's settings changed, as GUILD_UPDATE gives them, for its
    /// settings' pages while they're open.
    ServerSettings {
        guild: String,
        settings: Box<server_settings::GuildSettings>,
    },
    /// A role was made or changed, as GUILD_ROLE_CREATE and
    /// GUILD_ROLE_UPDATE give it, for Roles while it's open.
    ServerRole {
        guild: String,
        role: Box<server_settings::Role>,
    },
    /// A role was deleted, by id.
    ServerRoleDeleted {
        guild: String,
        role: String,
    },
    /// Someone was banned, as GUILD_BAN_ADD gives them, without a reason,
    /// or unbanned, for Bans while it's open.
    ServerBan {
        guild: String,
        ban: Box<server_settings::Ban>,
        banned: bool,
    },
    /// A server's stickers, as GUILD_STICKERS_UPDATE gives them all, for
    /// Stickers while it's open.
    ServerStickers {
        guild: String,
        stickers: Vec<server_settings::GuildSticker>,
    },
    /// A server's soundboard sounds, all of them: Discord's answer to
    /// [`Discord::request_soundboard`], or GUILD_SOUNDBOARD_SOUNDS_UPDATE.
    SoundboardSounds {
        guild: String,
        sounds: Vec<soundboard::Sound>,
    },
    /// A server's sound was added or changed.
    SoundboardSound(soundboard::Sound),
    /// A server's sound was deleted, by id.
    SoundboardSoundDeleted {
        guild: String,
        sound: String,
    },
    /// Someone played a sound in a call this account is in, this account
    /// among them.
    SoundPlayed(soundboard::Played),
    /// The account's favourite sounds, all of them in order, as another
    /// client or this one changed them.
    FavoriteSounds(Vec<String>),
}

/// Someone's presence in a server, as [`Discord::member_presence`] asks for it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MemberPresence {
    pub presence: Presence,
    /// Their custom status, else what they're doing, on one line.
    pub activity: Option<String>,
    pub activities: crate::activity::Activities,
}

/// What a call needs to open the voice connection Discord assigned.
#[derive(Clone)]
pub struct VoiceServer {
    pub user_id: String,
    pub session_id: String,
    pub token: String,
    pub endpoint: String,
}

/// Leaves out the token, which no log should show.
impl std::fmt::Debug for VoiceServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VoiceServer")
            .field("user_id", &self.user_id)
            .field("session_id", &self.session_id)
            .field("endpoint", &self.endpoint)
            .finish_non_exhaustive()
    }
}

struct ServerListWrite {
    patch: String,
    previous: Arc<settings::ServerList>,
    shown: Arc<settings::ServerList>,
}

enum Request {
    Reconnect,
    FileServer {
        server: String,
        source_folder: bool,
        target: String,
        folder: bool,
        before: Option<bool>,
        reply: oneshot::Sender<Option<ServerListWrite>>,
    },
    EditFolder {
        folder: String,
        name: Option<String>,
        color: Option<u32>,
        delete: bool,
        reply: oneshot::Sender<Option<ServerListWrite>>,
    },
    RestoreServerList(ServerListWrite),
    Favorites(String),
    /// A thread about to open, from its channel object, for the tracker to
    /// know and list: in place of the channel on screen, or beside it.
    OpenThread {
        guild: String,
        id: String,
        /// Its channel object; none for one the server's snapshot has.
        thread: Option<Value>,
        beside: bool,
    },
    /// Who the voice server says is connected to this account's call.
    Heard(Option<tracker::Heard>),
    /// The thread shown beside the channel on screen, or none.
    Beside {
        guild: String,
        thread: Option<String>,
    },
    Join {
        guild: String,
        channel: String,
        reply: oneshot::Sender<Result<VoiceServer>>,
    },
    Leave {
        guild: String,
    },
    SelfState {
        guild: String,
        channel: String,
        mute: bool,
        deaf: bool,
        video: bool,
    },
    View {
        guild: String,
        channel: Option<String>,
    },
    /// The rows of the member list on screen in view.
    MemberRows {
        guild: String,
        channel: String,
        first: usize,
        last: usize,
    },
    /// Asks for someone's presence in a server; `reply` hears it, or none.
    Presence {
        guild: String,
        user: String,
        reply: oneshot::Sender<Option<Value>>,
    },
    /// Asks for these members' server profiles; with `reply`, says when
    /// they arrived.
    Members {
        guild: String,
        users: Vec<String>,
        reply: Option<oneshot::Sender<Vec<String>>>,
    },
    MemberRole {
        guild: String,
        users: Vec<String>,
        role: String,
        add: bool,
    },
    Search {
        guild: String,
        query: String,
        reply: oneshot::Sender<Vec<String>>,
    },
    MarkRead {
        guild: String,
        channel: String,
        sync: bool,
    },
    MarkUnread {
        channel: String,
        last: u64,
        mentions: MentionKinds,
        sync: bool,
    },
    GoLive {
        guild: String,
        channel: String,
        reply: oneshot::Sender<Result<StreamServer>>,
    },
    Watch {
        stream_key: String,
        reply: oneshot::Sender<Result<StreamServer>>,
    },
    EndStream {
        stream_key: String,
    },
    PauseStream {
        stream_key: String,
        paused: bool,
    },
    /// The custom status changed in the settings; this session shows it.
    CustomStatus(Option<CustomStatus>),
    /// The status changed in the settings; this session shows it.
    Status(String),
    /// Sharing the game played changed in the settings.
    ShowGame(bool),
    /// Device-local consent, scoped to a Discord user.
    ActivityHistory(Option<String>),
    /// The activity a plugin shows beside the game and the song, as the
    /// gateway takes it, or none.
    PluginActivity(Option<Arc<Value>>),
    /// What the session asks before it publishes activities, or none.
    PresenceFilter(Option<crate::presence_filter::Filter>),
    /// Nobody has used Yapfast since then, in Unix milliseconds, or someone
    /// is using it again; and whether it may show idle.
    Inactive(Option<u64>, bool, Option<u64>),
    /// This gateway session's id, from READY.
    Session(oneshot::Sender<Option<String>>),
    /// Asks for these servers' soundboard sounds.
    Soundboard {
        guilds: Vec<String>,
    },
    /// Channels and categories moved, shown before Discord confirms it;
    /// `reply` gives where they were.
    Place {
        guild: String,
        placements: Vec<ready::Placement>,
        reply: Option<oneshot::Sender<Vec<ready::Placement>>>,
    },
}

/// A voice server region available for manual selection.
#[derive(Clone, Debug, serde::Deserialize, PartialEq, Eq)]
pub struct VoiceRegion {
    pub id: String,
    pub name: String,
    #[serde(default)]
    deprecated: bool,
    #[serde(default)]
    hidden: bool,
}

/// What a channel's dialog edits; see [`Discord::channel_settings`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChannelSettings {
    pub name: String,
    pub topic: String,
    pub slowmode: u32,
    pub nsfw: bool,
    pub rtc_region: Option<String>,
}

impl ChannelSettings {
    fn of(channel: &Value) -> Self {
        Self {
            name: channel["name"].as_str().unwrap_or_default().to_owned(),
            topic: channel["topic"].as_str().unwrap_or_default().to_owned(),
            slowmode: channel["rate_limit_per_user"]
                .as_u64()
                .and_then(|seconds| u32::try_from(seconds).ok())
                .unwrap_or_default(),
            nsfw: channel["nsfw"].as_bool().unwrap_or(false),
            rtc_region: channel["rtc_region"].as_str().map(str::to_owned),
        }
    }
}

/// A handle to the connection. It ends when every handle is dropped.
/// Where the Activity panel's feed last left off.
#[derive(Default)]
struct FeedPlace {
    /// What the next request sends.
    token: Option<String>,
    /// How long after Discord says it's stale to ask again.
    stale_after_ms: Option<u64>,
}

#[derive(Clone)]
pub struct Discord {
    requests: mpsc::UnboundedSender<Request>,
    snapshots: watch::Receiver<Arc<Snapshot>>,
    live: broadcast::Sender<Live>,
    api: Arc<Api>,
    names: Arc<RwLock<Names>>,
    /// Profiles fetched lately, oldest first.
    profiles: Arc<Mutex<Vec<Kept>>>,
    /// Servers' profiles fetched lately for server tags' cards, oldest first.
    tag_servers: Arc<Mutex<Vec<KeptServer>>>,
    /// Where the Activity panel's feed last left off.
    feed_place: Arc<Mutex<FeedPlace>>,
    /// This account's notes it has read, by user: none is an empty text. The
    /// session keeps them current; see [`session::Shared::notes`].
    notes: Notes,
    /// Profile effects fetched lately, oldest first.
    effects: Arc<Mutex<Vec<Arc<profile_effect::Effect>>>>,
    /// The layers of the profile frames asked for, by SKU; none for one the
    /// shop has no frame for. They're a few addresses each.
    frames: Frames,
    /// The threads a list of a channel's threads found, by id, while it's
    /// open: one opens from what Discord gave rather than asking again.
    listed_threads: Arc<Mutex<HashMap<String, Value>>>,
    /// New DMs started lately, which Discord limits; see [`Self::dm_with`].
    new_dms: Arc<Mutex<limits::Window>>,
    /// The addresses of the icons of applications activities showed, by
    /// id; none for one without an icon.
    application_icons: Arc<Mutex<HashMap<String, Option<String>>>>,
    /// Requests held back for two-factor authentication, waiting for the
    /// person; see [`Self::stepping_up`].
    mfa: Arc<mfa::Prompts>,
    /// Discord's own soundboard sounds, once a call asked for them: Discord's
    /// client asks once a session too.
    default_sounds: Arc<tokio::sync::Mutex<Option<Arc<[soundboard::Sound]>>>>,
    /// The command indexes fetched, until Discord says they changed; see
    /// [`Self::command_index`].
    commands: commands::Kept,
    /// The newest autocomplete, the only one whose answer is wanted.
    autocompletes: interactions::Autocompletes,
    /// Changes to the status settings on their way; see
    /// [`Self::change_status_settings`].
    status_writes: Arc<StatusWrites>,
    /// A slow artwork lookup must never publish over a later change or clear.
    activity_writes: Arc<Mutex<ActivityWrites>>,
    /// The linked Spotify's player, for a plugin's controls.
    spotify_control: Arc<crate::spotify::Control>,
    /// The song the session shares, for a plugin's `spotify_state`.
    shared_music: crate::spotify::Music,
    folder_writes: Arc<tokio::sync::Mutex<()>>,
    favorite_writes: Arc<tokio::sync::Mutex<()>>,
}

impl Discord {
    /// The same account, its HTTP requests made for `asker` (a plugin): they
    /// count against the same limits, and each tells the asker how it met
    /// them. What goes through the gateway is the session's, and isn't told.
    pub fn asking_for(&self, asker: crate::limits::Asker) -> Discord {
        Discord {
            api: Arc::new(self.api.asking_for(asker)),
            ..self.clone()
        }
    }
}

/// Only the newest request may publish after resolving Discord artwork.
/// A plugin can stop while a different plugin still owns the visible activity.
#[derive(Default)]
struct ActivityWrites {
    pending: Option<Arc<str>>,
    shown: Option<Arc<str>>,
}

/// This account's changes to the settings' `status` on their way.
#[derive(Default)]
struct StatusWrites {
    pending: std::sync::Mutex<PendingStatus>,
    /// Held through each PATCH, so they go one at a time.
    sending: tokio::sync::Mutex<()>,
}

#[derive(Default)]
struct PendingStatus {
    /// `status` with this session's changes, and the snapshot's it started
    /// from: once Discord sends other settings, changes start from those.
    status: Option<Vec<u8>>,
    seen: Option<Arc<[u8]>>,
    /// What the last PATCH that went through carried.
    sent: Option<Vec<u8>>,
    /// Changes made and not yet sent or refused.
    writing: usize,
}

impl StatusWrites {
    fn lock(&self) -> std::sync::MutexGuard<'_, PendingStatus> {
        self.pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Discord allows starting 10 new DMs with people in 10 minutes, and treats
/// many more as spam; Yapfast keeps a margin.
const NEW_DMS: usize = 8;
const NEW_DM_SPAN: Duration = Duration::from_secs(10 * 60);

/// The most profile effects kept: a few cards' worth.
const EFFECTS: usize = 8;

/// A profile fetched lately, for a user in a server.
struct Kept {
    user: String,
    guild: String,
    at: Instant,
    /// Whether [`Discord::badge_levels`] asked for its badges' levels.
    levels_asked: bool,
    /// Their server nickname and avatar when it was fetched: once
    /// GUILD_MEMBER_UPDATE changes either, it's fetched again, with the
    /// rest of what they changed in their server profile.
    member: (Option<String>, String),
    profile: Profile,
}

/// A server's profile fetched lately for a server tag's card, or none for one
/// Discord keeps private.
struct KeptServer {
    guild: String,
    at: Instant,
    profile: Option<guild::Profile>,
}

const LIVE_BACKLOG: usize = 256;
/// Profiles are fetched again after this long; Discord limits how often.
const PROFILE_AGE: Duration = Duration::from_secs(5 * 60);
const PROFILES: usize = 32;
/// A server tag's card asks again after this long, as Discord's client does.
const TAG_SERVER_AGE: Duration = Duration::from_secs(60);
/// Discord's code for a server's profile it shows only to its members.
const MISSING_ACCESS: u64 = 50001;

/// How many users' notes are kept before they're read afresh.
const NOTES: usize = 256;

type Notes = Arc<Mutex<HashMap<String, String>>>;

/// Profile frames' layers by SKU, as [`Discord::kept_frame`] gives them.
type Frames = Arc<Mutex<HashMap<String, Option<Arc<[profile::FrameLayer]>>>>>;

/// Keeps a note this account has on `user`.
fn keep_note(notes: &Notes, user: &str, note: &str) {
    let mut notes = notes
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if notes.len() >= NOTES && !notes.contains_key(user) {
        notes.clear();
    }
    notes.insert(user.to_owned(), note.to_owned());
}

/// A login becomes active only after a full READY. Keep that connection for
/// the chat actor so it doesn't identify twice or load another account's cache.
pub struct LinkedSession {
    api: Api,
    gateway: crate::gateway::Gateway,
    ready: Value,
    reconnects: crate::gateway::Reconnects,
}

impl LinkedSession {
    pub async fn confirm_qr(token: String) -> Result<Self> {
        Self::confirm(Api::new(token)?, crate::token::Origin::Qr).await
    }

    /// Identify with a pasted login before making authenticated HTTP requests.
    /// READY may supply a refreshed token that the API must use from then on.
    pub async fn confirm_pasted(pasted: &str) -> Result<Self> {
        let api = Api::new(crate::token::clean(pasted)?.to_owned())?;
        api.learn_build_number().await;
        Self::confirm(api, crate::token::Origin::Pasted).await
    }

    async fn confirm(api: Api, origin: crate::token::Origin) -> Result<Self> {
        let token = api.current_token();
        let mut reconnects = crate::gateway::Reconnects::default();
        let presence = settings::presence("online", None, now_ms(), settings::Away::default());
        let (gateway, ready) = tokio::time::timeout(
            Duration::from_secs(60),
            crate::gateway::Gateway::connect(
                &token,
                presence,
                ready::ClientState::default().identify_json(),
                &mut reconnects,
            ),
        )
        .await
        .context("Timed out connecting to Discord.")??;
        let user = ready::user_id(&ready).context("Discord's READY had no user")?;
        let refreshed =
            ready::auth_token(&ready).is_some_and(|refreshed| api.relogin(&token, refreshed));
        if origin == crate::token::Origin::Pasted {
            tracing::info!(
                refreshed,
                "Discord accepted the pasted login on the gateway"
            );
            let account = api.me().await?;
            anyhow::ensure!(
                account.id == user,
                "Discord returned different accounts while linking. Try again."
            );
            tracing::info!("Discord confirmed the pasted login over HTTP");
        }
        crate::token::store_as(&api.current_token(), origin)?;
        Ok(Self {
            api,
            gateway,
            ready,
            reconnects,
        })
    }

    pub fn start(self) -> Discord {
        let Self {
            api,
            gateway,
            ready,
            reconnects,
        } = self;
        Discord::with_gateway(api, Some((gateway, ready)), reconnects)
    }
}

impl Discord {
    /// Connects on the current Tokio runtime and keeps reconnecting until
    /// Discord rejects the token.
    pub fn start(token: String) -> Result<Self> {
        Ok(Self::with_gateway(
            Api::new(token)?,
            None,
            crate::gateway::Reconnects::default(),
        ))
    }

    fn with_gateway(
        api: Api,
        first: Option<(crate::gateway::Gateway, Value)>,
        reconnects: crate::gateway::Reconnects,
    ) -> Self {
        let (live, _) = broadcast::channel(LIVE_BACKLOG);
        let captcha_live = live.clone();
        let api = Arc::new(api.with_captcha(move |page| {
            let _ = captcha_live.send(Live::Captcha(page.map(str::to_owned)));
        }));
        let (requests, receiver) = mpsc::unbounded_channel();
        // The account as last seen shows while Yapfast connects.
        let key = crate::token::cache_key()
            .inspect_err(|error| tracing::warn!(%error, "Discord's files won't be kept"))
            .ok();
        let cache::Loaded {
            snapshot: cached,
            names,
            lists,
            client_state,
            unreads: saved_unreads,
        } = cache::load(&api.current_token(), key);
        let presence = settings::presence(
            if cached.presence.is_empty() {
                "online"
            } else {
                &cached.presence
            },
            cached.custom_status.as_ref(),
            now_ms(),
            settings::Away::default(),
        );
        let names = Arc::new(RwLock::new(names));
        let mut cached = cached;
        cached.names = SharedNames::new(names.clone());
        let (snapshots, watcher) = watch::channel(Arc::new(cached));
        let notes = Notes::default();
        // Sharing waits for READY unless an earlier session's settings said.
        let (show_game, shown) = watch::channel(watcher.borrow().show_game);
        let activity = crate::own_activity::start(api.clone(), watcher.clone(), shown);
        crate::quest_play::start(api.clone(), activity.clone());
        // Nothing is known of a linked Spotify until READY.
        let (spotify, accounts) = watch::channel(crate::spotify::Accounts::default());
        let spotify_control = Arc::new(crate::spotify::Control::new(api.clone(), accounts.clone()));
        let music = crate::spotify::start(api.clone(), accounts);
        let shared_music = music.clone();
        tokio::spawn(cache::keep(watcher.clone(), names.clone()));
        tokio::spawn(session::run(
            first,
            reconnects,
            receiver,
            Shared {
                snapshots,
                live: live.clone(),
                names: names.clone(),
                notes: notes.clone(),
                api: api.clone(),
                lists: MemberLists::new(
                    lists,
                    live.clone(),
                    names.clone(),
                    Presence::parse(&presence),
                ),
                presence,
                activity,
                show_game,
                music,
                spotify,
                history_user: None,
                plugin_activity: None,
                presence_filter: None,
                inactive: None,
                viewing: None,
                beside: None,
                heard: None,
                client_state,
                saved_unreads,
            },
        ));
        let kept_commands = commands::Kept::watching(live.subscribe());
        Self {
            requests,
            snapshots: watcher,
            live,
            api,
            names,
            profiles: Arc::default(),
            tag_servers: Arc::default(),
            feed_place: Arc::default(),
            notes,
            effects: Arc::default(),
            frames: Arc::default(),
            listed_threads: Arc::default(),
            new_dms: Arc::new(Mutex::new(limits::Window::new(NEW_DMS, NEW_DM_SPAN))),
            application_icons: Arc::default(),
            mfa: Arc::default(),
            default_sounds: Arc::default(),
            commands: kept_commands,
            autocompletes: interactions::Autocompletes::default(),
            status_writes: Arc::default(),
            activity_writes: Arc::default(),
            spotify_control,
            shared_music,
            folder_writes: Arc::default(),
            favorite_writes: Arc::default(),
        }
    }

    /// Asks the linked Spotify's player something, or tells it to do
    /// something, with the token Discord lends: the token stays here.
    pub async fn spotify(
        &self,
        command: crate::spotify::Command,
    ) -> Result<Value, crate::spotify::Refusal> {
        self.spotify_control.run(&command).await
    }

    /// The song this session shares as "Listening to Spotify", as it changes.
    pub fn shared_music(&self) -> crate::spotify::Music {
        self.shared_music.clone()
    }

    /// The devices signed in to this account, as Discord's Devices page lists
    /// them: `GET /auth/sessions` (docs.discord.food, authentication, Get
    /// Auth Sessions), `{ user_sessions: [...] }`.
    pub async fn auth_sessions(&self) -> Result<Value> {
        self.api.auth_sessions().await
    }

    /// Discord's affinity scores for this account, read-only: who it is most
    /// likely to talk to, or which servers it uses most (docs.discord.food,
    /// resources/user). `{ user_affinities: [...] }` or `{ guild_affinities:
    /// [...] }`, as Discord answers.
    pub async fn affinities(&self, which: Affinities) -> Result<Value> {
        self.api.affinities(which.path()).await
    }

    /// Changes this account's bio and pronouns, as the profile editor does:
    /// `PATCH /users/@me/profile` (docs.discord.food, resources/user, Modify
    /// User Profile).
    pub async fn set_bio_and_pronouns(
        &self,
        bio: Option<&str>,
        pronouns: Option<&str>,
    ) -> Result<()> {
        let mut body = serde_json::json!({});
        if let Some(bio) = bio {
            body["bio"] = serde_json::json!(bio);
        }
        if let Some(pronouns) = pronouns {
            body["pronouns"] = serde_json::json!(pronouns);
        }
        self.api.modify_profile_me(&body).await.map(drop)
    }

    pub fn snapshots(&self) -> watch::Receiver<Arc<Snapshot>> {
        self.snapshots.clone()
    }

    pub fn reconnect(&self) {
        if matches!(&self.snapshots.borrow().status, Status::Offline(_)) {
            let _ = self.requests.send(Request::Reconnect);
        }
    }

    /// Message events for every channel, from now on.
    pub fn live(&self) -> broadcast::Receiver<Live> {
        self.live.subscribe()
    }

    /// The apps' commands for a channel: its server's index, or the DM
    /// with a bot's, merged with this account's own. Discord's client asks
    /// for no other DM's or group DM's. Each index is fetched when first
    /// asked for, which the person typing `/` or opening a menu with Apps
    /// does, and kept until Discord's client would count it out of date
    /// ([`commands::Stale`]). A DM's that can't be had leaves the account's
    /// own.
    pub async fn command_index(
        &self,
        guild: Option<&str>,
        channel: &str,
    ) -> Result<Arc<commands::CommandIndex>> {
        let fetch = |resource: String| async move { self.api.command_index(&resource).await };
        let place = match guild {
            Some(guild) => {
                let owner = commands::Owner::Guild(guild.to_owned());
                Some(self.commands.get(owner, None, fetch).await?)
            }
            None => match self.dm_bot(channel) {
                Some(bot) => {
                    let owner = commands::Owner::Channel(channel.to_owned());
                    self.commands
                        .get(owner, Some(&bot), fetch)
                        .await
                        .inspect_err(|error| tracing::debug!(%error, "no command index for a DM"))
                        .ok()
                }
                None => None,
            },
        };
        let own = self
            .commands
            .get(commands::Owner::User, None, fetch)
            .await?;
        Ok(match place {
            // The account's own come first: a command in both is theirs,
            // as Discord's client takes it.
            Some(place) => Arc::new(own.merged(&place)),
            None => own,
        })
    }

    /// The bot a one-to-one DM is with, if it's with one.
    fn dm_bot(&self, channel: &str) -> Option<String> {
        let person = self
            .snapshots
            .borrow()
            .conversations
            .iter()
            .find(|dm| dm.id == channel && !dm.group)?
            .person
            .clone()?;
        self.read_names().is_bot(&person).then_some(person)
    }

    /// Tells Discord a server's channel is on screen, so its messages arrive
    /// live. With a text `channel`, its member list arrives as [`Live::Members`].
    /// DMs arrive live anyway; with [`PRIVATE`] as the server, a group DM's
    /// members arrive the same way.
    pub fn view(&self, guild: &str, channel: Option<&str>) {
        let _ = self.requests.send(Request::View {
            guild: guild.into(),
            channel: channel.map(str::to_owned),
        });
    }

    /// Says which rows of the channel's member list on screen are in view,
    /// `first` to `last` of [`Rows`], so Discord sends them and those near,
    /// as [`Live::Members`].
    pub fn member_rows(&self, guild: &str, channel: &str, first: usize, last: usize) {
        let _ = self.requests.send(Request::MemberRows {
            guild: guild.into(),
            channel: channel.into(),
            first,
            last,
        });
    }

    /// Marks a channel read in Yapfast, and on Discord too with `sync`.
    pub fn mark_read(&self, guild: &str, channel: &str, sync: bool) {
        let _ = self.requests.send(Request::MarkRead {
            guild: guild.into(),
            channel: channel.into(),
            sync,
        });
    }

    /// Marks a channel unread in Yapfast after the message `last`, with
    /// `mentions` of those after it calling on this account, and on Discord
    /// too with `sync`, as Mark Unread in Discord's client does.
    pub fn mark_unread(&self, channel: &str, last: u64, mentions: MentionKinds, sync: bool) {
        let _ = self.requests.send(Request::MarkUnread {
            channel: channel.into(),
            last,
            mentions,
            sync,
        });
    }

    /// A page of a channel's messages.
    pub async fn history(&self, guild: &str, channel: &str, span: Span<'_>) -> Result<Page> {
        let around = match span {
            Span::Around(id) => id.parse::<u64>().ok(),
            _ => None,
        };
        let values = self.api.messages(channel, span).await?;
        // The open channel shows them again once their authors arrive.
        let (mut messages, _) = self.learn(guild, &values, false);
        messages.sort_by_key(Message::order);
        let ids = || {
            values
                .iter()
                .filter_map(|value| value["id"].as_str()?.parse::<u64>().ok())
        };
        // Discord sends up to half a page from before the snowflake and
        // half from it on. Its client takes fewer than that before it, less
        // one, as the channel's start, and fewer from it on as its newest.
        let (full, newest) = match around {
            Some(around) => {
                let before = ids().filter(|&id| id < around).count();
                (
                    before + 1 >= PAGE.div_ceil(2),
                    values.len() - before < PAGE / 2,
                )
            }
            None => (values.len() >= PAGE, false),
        };
        Ok(Page {
            messages,
            oldest: ids().min(),
            full,
            newest,
        })
    }

    /// The quote of the message `id` a reply answers, learning its author,
    /// or none once it's gone.
    pub async fn original(&self, guild: &str, channel: &str, id: &str) -> Result<Option<Reply>> {
        let Some(original) = self.api.message(channel, id).await? else {
            return Ok(None);
        };
        self.learn(guild, std::slice::from_ref(&original), false);
        Ok(Some(Reply::of(&original)))
    }

    /// Messages from a server's channel, or with [`PRIVATE`] a DM, learning
    /// their authors. Messages fetched over HTTP carry no server profiles,
    /// so the nicknames, server avatars and roles of authors not known yet
    /// are asked for; they arrive as [`Live::Names`], and with `wait` the
    /// receiver returned, if any, hears when.
    fn learn(
        &self,
        guild: &str,
        values: &[serde_json::Value],
        wait: bool,
    ) -> (Vec<Message>, Option<oneshot::Receiver<Vec<String>>>) {
        let server = server(guild);
        let mut unknown = HashSet::new();
        {
            let mut names = self.write_names();
            for value in values {
                names.learn_message(server, value);
                if let (Some(guild), Some(author)) = (server, value["author"]["id"].as_str())
                    && !value["webhook_id"].is_string()
                    && !names.knows_member(guild, author)
                {
                    unknown.insert(author.to_owned());
                }
            }
        }
        let mut arrived = None;
        if !unknown.is_empty() {
            let reply = wait.then(|| {
                let (reply, receiver) = oneshot::channel();
                arrived = Some(receiver);
                reply
            });
            let _ = self.requests.send(Request::Members {
                guild: guild.into(),
                users: unknown.into_iter().collect(),
                reply,
            });
        }
        (values.iter().filter_map(message::parse).collect(), arrived)
    }

    /// [`Self::learn`], waiting a while for the authors' server profiles,
    /// for messages shown once rather than kept up to date.
    async fn learn_authors(&self, guild: &str, values: &[serde_json::Value]) -> Vec<Message> {
        let (messages, arrived) = self.learn(guild, values, true);
        if let Some(arrived) = arrived {
            let _ = tokio::time::timeout(SEARCH_TIMEOUT, arrived).await;
        }
        messages
    }

    /// Who reacted to the message `id` with `emoji`, in the API's form: up
    /// to `limit`, by user id, after the user `after`, named as
    /// [`Self::people`] names them.
    pub async fn reactors(
        &self,
        guild: &str,
        channel: &str,
        id: &str,
        emoji: &str,
        after: Option<&str>,
        limit: u32,
    ) -> Result<Vec<Reactor>> {
        let users = self.api.reactors(channel, id, emoji, after, limit).await?;
        Ok(self.people(guild, &users).await)
    }

    /// Who voted for `answer` of the poll of the message `id`, as
    /// [`Self::reactors`] lists who reacted.
    pub async fn voters(
        &self,
        guild: &str,
        channel: &str,
        id: &str,
        answer: u64,
        after: Option<&str>,
        limit: u32,
    ) -> Result<Vec<Reactor>> {
        let users = self.api.voters(channel, id, answer, after, limit).await?;
        Ok(self.people(guild, &users).await)
    }

    /// Votes for `answers` of a message's poll; none takes the vote back.
    pub async fn vote(&self, channel: &str, id: &str, answers: &[u64]) -> Result<()> {
        self.api.vote(channel, id, answers).await
    }

    /// Uses a bot's message component or submits its form in this gateway
    /// session, as the person just did. Discord takes the request at once
    /// and tells the app's answer over the gateway, as
    /// [`Live::InteractionSuccess`], [`Live::InteractionFailure`] or
    /// [`Live::InteractionModal`]; this waits for it, up to
    /// [`interactions::UNANSWERED`], and says whether it came. It is never
    /// sent again.
    pub async fn interact(&self, interaction: &interactions::Interaction) -> Result<bool> {
        self.interact_with_files(interaction, Vec::new()).await
    }

    /// Runs an app's command as the person just sent it, with the paths
    /// to its files, in the order its `files` names them, uploaded first
    /// as Discord's client does. Like [`Self::interact`], this waits for
    /// the app's answer; the answer's message then comes as any other,
    /// naming the [`Live::InteractionCreated`] id in its
    /// `interaction_metadata`.
    pub async fn run_command(
        &self,
        run: interactions::CommandUse,
        files: Vec<PathBuf>,
    ) -> Result<bool> {
        if files.len() != run.files.len() {
            bail!("Yapfast lost a file of this command. Choose it again.");
        }
        let files = run.files.iter().cloned().zip(files).collect();
        self.interact_with_files(&interactions::Interaction::Command(run), files)
            .await
    }

    /// Submits a bot's form as the person just did, with the paths to
    /// the files its file uploads carry, in the order its `files` names
    /// them, uploaded first. Like [`Self::interact`], this waits for the
    /// app's answer.
    pub async fn submit_form(
        &self,
        form: &interactions::Interaction,
        files: Vec<PathBuf>,
    ) -> Result<bool> {
        let interactions::Interaction::Modal { files: names, .. } = form else {
            bail!("Only a form carries files.");
        };
        if files.len() != names.len() {
            bail!("Yapfast lost a file of this form. Choose it again.");
        }
        let files = names.iter().cloned().zip(files).collect();
        self.interact_with_files(form, files).await
    }

    /// Asks an app for its choices for the option being typed: at once, or
    /// within [`interactions::AUTOCOMPLETE_PAUSE`] of another, once typing
    /// pauses that long, as Discord's client. Only the newest is answered:
    /// this gives `None` for one a newer one replaced, before or after it
    /// was sent, and for one Discord said nothing more of within
    /// [`interactions::UNANSWERED`]. It is never sent again.
    pub async fn autocomplete(&self, run: interactions::CommandUse) -> Result<Option<Value>> {
        let (turn, at_once) = self.autocompletes.start(std::time::Instant::now());
        if !at_once {
            while let Some(due) = self.autocompletes.due()
                && due > std::time::Instant::now()
            {
                tokio::time::sleep_until(due.into()).await;
                if !self.autocompletes.newest(turn) {
                    return Ok(None);
                }
            }
            self.autocompletes.went(turn);
        }
        let session = self.session().await?;
        let mut live = self.live.subscribe();
        let interaction = interactions::Interaction::Autocomplete(run);
        self.api
            .interact(&interaction.body(&session, &[]), false)
            .await?;
        let nonce = interaction.nonce();
        let answered = async {
            loop {
                match live.recv().await {
                    Ok(Live::AutocompleteChoices {
                        nonce: answered,
                        choices,
                    }) if answered == nonce => return Ok(choices),
                    Ok(Live::InteractionFailure {
                        nonce: answered,
                        reason,
                    }) if answered == nonce => {
                        return Err(anyhow!(interactions::failure_reason(reason)));
                    }
                    Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => {
                        std::future::pending::<()>().await;
                    }
                }
            }
        };
        let Ok(choices) = tokio::time::timeout(interactions::UNANSWERED, answered).await else {
            return Ok(None);
        };
        let choices = choices?;
        Ok(self.autocompletes.newest(turn).then_some(choices))
    }

    /// This gateway session's id, which an interaction names.
    async fn session(&self) -> Result<String> {
        let (reply, answer) = oneshot::channel();
        self.requests
            .send(Request::Session(reply))
            .map_err(|_| anyhow!("Discord isn't connected. Restart Yapfast and try again."))?;
        answer
            .await
            .ok()
            .flatten()
            .context("Discord isn't connected yet. Try again in a moment.")
    }

    async fn interact_with_files(
        &self,
        interaction: &interactions::Interaction,
        files: Vec<(String, PathBuf)>,
    ) -> Result<bool> {
        let session = self.session().await?;
        let uploads = self.upload_paths(interaction.channel(), files).await?;
        // Listening before sending, so an answer that comes first is heard.
        let mut live = self.live.subscribe();
        let body = interaction.body(&session, &uploads);
        let sent = self
            .api
            .interact(&body, interaction.again_when_limited())
            .await;
        if sent.is_err() {
            self.discard(&uploads).await;
        }
        sent?;
        let nonce = interaction.nonce();
        let answered = async {
            loop {
                match live.recv().await {
                    Ok(
                        Live::InteractionSuccess { nonce: answered }
                        | Live::InteractionFailure {
                            nonce: answered, ..
                        },
                    ) if answered == nonce => return,
                    Ok(Live::InteractionModal(form) | Live::InteractionPage(form))
                        if form["nonce"] == nonce =>
                    {
                        return;
                    }
                    Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => std::future::pending::<()>().await,
                }
            }
        };
        Ok(tokio::time::timeout(interactions::UNANSWERED, answered)
            .await
            .is_ok())
    }

    /// Closes this account's poll now.
    pub async fn end_poll(&self, channel: &str, id: &str) -> Result<()> {
        self.api.end_poll(channel, id).await
    }

    /// Users as a list of people shows them, by their names in `guild`. In
    /// a server, the nicknames and avatars of those not known there are
    /// asked for first, waiting a while for them.
    async fn people(&self, guild: &str, users: &[serde_json::Value]) -> Vec<Reactor> {
        let in_server = server(guild);
        let unknown: Vec<String> = {
            let mut names = self.write_names();
            for user in users {
                names.learn_user(user);
            }
            users
                .iter()
                .filter_map(|user| user["id"].as_str())
                .filter(|user| in_server.is_some_and(|guild| !names.knows_member(guild, user)))
                .map(str::to_owned)
                .collect()
        };
        if !unknown.is_empty() {
            let (reply, arrived) = oneshot::channel();
            let _ = self.requests.send(Request::Members {
                guild: guild.into(),
                users: unknown,
                reply: Some(reply),
            });
            let _ = tokio::time::timeout(SEARCH_TIMEOUT, arrived).await;
        }
        let me = self.snapshots.borrow().user_id.clone();
        let names = self.read_names();
        users
            .iter()
            .filter_map(|user| {
                let id = user["id"].as_str()?;
                let username = names.username(id).unwrap_or_default().to_owned();
                Some(Reactor {
                    id: id.to_owned(),
                    name: in_server
                        .and_then(|guild| names.name(guild, id))
                        .or_else(|| names.user_name(id))
                        .map_or_else(|| username.clone(), str::to_owned),
                    username,
                    avatar: names.avatar(in_server, id),
                    me: me.as_deref() == Some(id),
                })
            })
            .collect()
    }

    /// A channel's newest `limit` messages, oldest first, to peek at: a
    /// server's channel, or with [`PRIVATE`] a DM. It reads nothing, and
    /// keeps nothing of them but their authors' names.
    pub async fn peek(&self, guild: &str, channel: &str, limit: usize) -> Result<Vec<Message>> {
        let values = self.api.newest(channel, limit).await?;
        let mut messages = self.learn_authors(guild, &values).await;
        messages.sort_by_key(Message::order);
        Ok(messages)
    }

    /// A channel's unread messages for the inbox, oldest first: the oldest
    /// `limit` after the message `after` (the last one read), or its newest
    /// `limit` without one; and whether more are unread than those. A
    /// server's channel, or with [`PRIVATE`] a DM. It reads nothing, and
    /// keeps nothing of them but their authors' names.
    pub async fn unreads(
        &self,
        guild: &str,
        channel: &str,
        after: Option<&str>,
        limit: usize,
    ) -> Result<(Vec<Message>, bool)> {
        // One more than shown says whether there are more.
        let values = match after {
            Some(after) => self.api.after(channel, after, limit + 1).await?,
            None => self.api.newest(channel, limit + 1).await?,
        };
        let more = values.len() > limit;
        let mut messages = self.learn_authors(guild, &values).await;
        messages.sort_by_key(Message::order);
        if more {
            if after.is_some() {
                messages.truncate(limit);
            } else {
                messages.remove(0);
            }
        }
        Ok((messages, more))
    }

    /// A channel's pinned messages, the latest pinned first: a server's
    /// channel, or with [`PRIVATE`] a DM.
    pub async fn pins(&self, guild: &str, channel: &str) -> Result<Vec<Message>> {
        let values = self.api.pins(channel).await?;
        Ok(self.learn_authors(guild, &values).await)
    }

    /// This account's recent mentions, the newest first: the messages that
    /// called on it in the past week, up to [`api::MENTIONS_PAGE`], counting
    /// @everyone and role mentions as `everyone` and `roles` say, and only
    /// those in `guild` with one; Discord's Mentions inbox. Each author is
    /// learned in the server of their message, so names, avatars and
    /// colours show there.
    pub async fn recent_mentions(
        &self,
        everyone: bool,
        roles: bool,
        guild: Option<&str>,
    ) -> Result<Vec<Message>> {
        let values = self.api.recent_mentions(everyone, roles, guild).await?;
        // A page comes from many servers, or from DMs: ask each server for
        // its authors' profiles, all at once, then wait for them.
        let mut by_guild: HashMap<String, Vec<Value>> = HashMap::new();
        for value in values {
            let guild = value["guild_id"].as_str().unwrap_or(PRIVATE).to_owned();
            by_guild.entry(guild).or_default().push(value);
        }
        let mut messages = Vec::new();
        let mut waits = Vec::new();
        for (guild, values) in by_guild {
            let (found, arrived) = self.learn(&guild, &values, true);
            messages.extend(found);
            waits.extend(arrived);
        }
        for arrived in waits {
            let _ = tokio::time::timeout(SEARCH_TIMEOUT, arrived).await;
        }
        // Discord lists them newest first; every page does, wherever it's from.
        messages.sort_by_key(|message| std::cmp::Reverse(message.order()));
        Ok(messages)
    }

    /// A page of the messages a search finds, in `sort`'s order, from the
    /// `offset`th: in the DM `channel` with [`PRIVATE`], or across a
    /// server. `text` is what the search box took, filters and all, read as
    /// [`search::Query`] reads it. Discord indexes a DM or a server the
    /// first time it's searched and answers that it is, after which this
    /// calls `indexing` and asks again, as often and as long as Discord's
    /// client does.
    pub async fn search(
        &self,
        guild: &str,
        channel: Option<&str>,
        text: &str,
        sort: search::Sort,
        offset: u32,
        indexing: &(dyn Fn() + Send + Sync),
    ) -> Result<Searched> {
        let in_server = server(guild);
        let channel = match (in_server, channel) {
            (Some(_), _) => "",
            (None, Some(channel)) => channel,
            (None, None) => bail!("Yapfast can't tell which DM to search."),
        };
        let params = self.search_query(guild, text).await.params();
        if params.is_empty() {
            bail!("Type something to search for.");
        }
        let words = params
            .iter()
            .find(|(name, _)| *name == "content")
            .map(|(_, words)| words.clone())
            .unwrap_or_default();
        let mut attempts = 0;
        loop {
            let answer = self
                .api
                .search(in_server, channel, &params, sort, offset, attempts)
                .await?;
            let mut answer = match answer {
                crate::api::Searched::Page(answer) => answer,
                crate::api::Searched::Indexing(seconds) => {
                    attempts += 1;
                    if attempts > SEARCH_ATTEMPTS {
                        return Ok(Searched::Indexing);
                    }
                    indexing();
                    let wait = seconds
                        .filter(|seconds| *seconds > 0)
                        .map_or(SEARCH_RETRY, Duration::from_secs);
                    tokio::time::sleep(wait.min(SEARCH_RETRY_MOST)).await;
                    continue;
                }
            };
            let threads = answer["threads"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|thread| {
                    Some((
                        thread["id"].as_str()?.to_owned(),
                        thread["name"].as_str()?.to_owned(),
                        thread["parent_id"].as_str().map(str::to_owned),
                    ))
                })
                .collect();
            let serde_json::Value::Array(pages) = answer["messages"].take() else {
                bail!("could not understand Discord's answer");
            };
            // Each result came with the messages around it, which Discord
            // no longer sends; the first is the one found.
            let values: Vec<_> = pages
                .into_iter()
                .filter_map(|mut page| page.get_mut(0).map(serde_json::Value::take))
                .collect();
            return Ok(Searched::Found(Found {
                total: answer["total_results"].as_u64().unwrap_or_default() as u32,
                indexing_older: answer["doing_deep_historical_index"]
                    .as_bool()
                    .unwrap_or_default(),
                words,
                threads,
                messages: self.learn_authors(guild, &values).await,
            }));
        }
    }

    /// Reads a search's text against what Yapfast knows here, as Discord's
    /// box checks it: a server's channels and threads by name, and people
    /// by username, those Yapfast doesn't know looked for among the
    /// server's members.
    async fn search_query(&self, guild: &str, text: &str) -> search::Query {
        let in_server = server(guild);
        let channels = in_server
            .and_then(|guild| {
                let snapshot = self.snapshots.borrow();
                let server = snapshot.servers.iter().find(|server| server.id == guild)?;
                let channels = server
                    .text_channels
                    .iter()
                    .chain(&server.voice_channels)
                    .chain(server.threads.iter());
                Some(
                    channels
                        .map(|channel| (channel.name.clone(), channel.id.clone()))
                        .collect(),
                )
            })
            .unwrap_or_default();
        let mut lookup = Lookup {
            server: in_server.is_some(),
            channels,
            me: self.snapshots.borrow().user_id.clone(),
            people: None,
            asked: std::cell::RefCell::new(Vec::new()),
        };
        let now = chrono::Local::now();
        search::Query::parse(text, &lookup, &now);
        let mut people = HashMap::new();
        for who in lookup.asked.take() {
            let user = self.person_called(guild, &who).await;
            people.insert(who, user);
        }
        lookup.people = Some(people);
        search::Query::parse(text, &lookup, &now)
    }

    /// The user a search's `from:` or `mentions:` names by username: one
    /// Yapfast knows, or in a server, a member Discord finds by it.
    async fn person_called(&self, guild: &str, who: &search::Who) -> Option<String> {
        let name = match who {
            search::Who::Username(name) | search::Who::Tag(name, _) => name,
            search::Who::Me => return self.snapshots.borrow().user_id.clone(),
            search::Who::Id(id) => return Some(id.clone()),
        };
        if let Some(user) = self.read_names().user_called(name) {
            return Some(user);
        }
        let found = self.search_members(server(guild)?, name).await.ok()?;
        let names = self.read_names();
        found.into_iter().find(|user| {
            names
                .username(user)
                .is_some_and(|known| known.eq_ignore_ascii_case(name))
        })
    }

    /// Fetches public discoverable servers for Server Discovery.
    pub async fn discover_servers(
        &self,
        category: Option<u32>,
        query: &str,
        limit: u32,
        offset: u32,
    ) -> Result<crate::api::DiscoveryPage> {
        self.api
            .discoverable_guilds(category, query, limit, offset)
            .await
    }

    /// Creates a new Discord server and returns its guild id.
    pub async fn create_server(&self, name: &str, icon: Option<&str>) -> Result<String> {
        self.api.create_guild(name, icon).await
    }

    /// Makes a group DM with `users`; returns its channel id. The DM list
    /// has it once Discord's CHANNEL_CREATE arrives.
    pub async fn create_group(&self, users: &[String]) -> Result<String> {
        self.api.create_group(users).await
    }

    /// Adds `users` to a group DM, one at a time, as Discord's client does.
    pub async fn add_to_group(&self, channel: &str, users: &[String]) -> Result<()> {
        for user in users {
            self.api.add_recipient(channel, user).await?;
        }
        Ok(())
    }

    /// Renames a group DM and/or changes its icon (`None` leaves a field
    /// unchanged; `Some("")` clears the custom name; `Some(None)` removes the
    /// custom icon).
    pub async fn edit_group_dm(
        &self,
        channel: &str,
        name: Option<&str>,
        icon: Option<Option<&str>>,
    ) -> Result<()> {
        let mut body = serde_json::Map::new();
        if let Some(name) = name {
            body.insert("name".into(), serde_json::Value::String(name.to_owned()));
        }
        if let Some(icon) = icon {
            body.insert(
                "icon".into(),
                match icon {
                    Some(data_uri) => serde_json::Value::String(data_uri.to_owned()),
                    None => serde_json::Value::Null,
                },
            );
        }
        if body.is_empty() {
            return Ok(());
        }
        self.api
            .edit_channel(channel, &serde_json::Value::Object(body))
            .await
    }

    /// Removes `user` from a group DM owned by this account.
    pub async fn remove_from_group(&self, channel: &str, user: &str) -> Result<()> {
        self.api.remove_recipient(channel, user).await
    }

    /// Transfers ownership of a group DM to `owner`.
    pub async fn transfer_group_ownership(&self, channel: &str, owner: &str) -> Result<()> {
        self.api
            .edit_channel(channel, &serde_json::json!({ "owner": owner }))
            .await
    }

    /// Sends a message, or a reply in the same channel as `options` says,
    /// with files given as their names and contents.
    pub async fn send(
        &self,
        guild: &str,
        channel: &str,
        content: &str,
        options: crate::api::Sending<'_>,
        files: Vec<(String, Vec<u8>)>,
    ) -> Result<Message> {
        let uploads = self.upload(channel, files).await?;
        self.send_uploaded(guild, channel, content, options, uploads)
            .await
    }

    /// Sends a message with files read from disk as their uploads proceed.
    pub async fn send_files(
        &self,
        guild: &str,
        channel: &str,
        content: &str,
        options: crate::api::Sending<'_>,
        files: Vec<(String, std::path::PathBuf, u64)>,
        progress: impl Fn(u64) + Send + Sync + 'static,
    ) -> Result<Message> {
        let progress = Arc::new(progress);
        let uploads = self
            .finish_uploads(files.into_iter().map(|(name, path, size)| {
                let progress = progress.clone();
                async move {
                    self.api
                        .upload_file(channel, &name, &path, Some(size), move |bytes| {
                            progress(bytes);
                        })
                        .await
                }
            }))
            .await?;
        self.send_uploaded(guild, channel, content, options, uploads)
            .await
    }

    async fn send_uploaded(
        &self,
        guild: &str,
        channel: &str,
        content: &str,
        options: crate::api::Sending<'_>,
        uploads: Vec<crate::api::Upload>,
    ) -> Result<Message> {
        let sent = self
            .api
            .send(server(guild), channel, content, options, &uploads)
            .await;
        if sent.is_err() {
            self.discard(&uploads).await;
        }
        let value = sent?;
        self.write_names().learn_message(server(guild), &value);
        message::parse(&value).ok_or_else(|| anyhow!("could not understand Discord's answer"))
    }

    /// Uploads and sends a voice message (Ogg Opus) in `channel`.
    pub async fn send_voice_message(
        &self,
        guild: &str,
        channel: &str,
        ogg: Vec<u8>,
        duration_secs: f32,
        waveform: &[u8],
        options: crate::api::Sending<'_>,
    ) -> Result<Message> {
        use base64::Engine as _;
        let uploads = self
            .upload(channel, vec![("voice-message.ogg".to_owned(), ogg)])
            .await?;
        let Some(upload) = uploads.first() else {
            anyhow::bail!("could not upload the voice message");
        };
        let waveform_b64 = base64::engine::general_purpose::STANDARD.encode(waveform);
        let sent = self
            .api
            .send_voice_message(
                server(guild),
                channel,
                upload,
                duration_secs,
                &waveform_b64,
                options,
            )
            .await;
        if sent.is_err() {
            self.discard(&uploads).await;
        }
        let value = sent?;
        self.write_names().learn_message(server(guild), &value);
        message::parse(&value).ok_or_else(|| anyhow!("could not understand Discord's answer"))
    }

    /// Uploads files for a message in `channel`, given as their names and
    /// contents, all at once as Discord's client does; if one fails, the
    /// others are thrown away.
    async fn upload(
        &self,
        channel: &str,
        files: Vec<(String, Vec<u8>)>,
    ) -> Result<Vec<crate::api::Upload>> {
        self.finish_uploads(
            files
                .into_iter()
                .map(|(name, data)| async move { self.api.upload(channel, &name, data).await }),
        )
        .await
    }

    /// A forum post or interaction carries local paths without a progress total.
    async fn upload_paths(
        &self,
        channel: &str,
        files: Vec<(String, PathBuf)>,
    ) -> Result<Vec<crate::api::Upload>> {
        self.finish_uploads(files.into_iter().map(|(name, path)| async move {
            self.api
                .upload_file(channel, &name, &path, None, |_| {})
                .await
        }))
        .await
    }

    /// Keeps attachment order and cleans up partial success.
    async fn finish_uploads(
        &self,
        uploads: impl IntoIterator<Item = impl Future<Output = Result<crate::api::Upload>>>,
    ) -> Result<Vec<crate::api::Upload>> {
        let results = futures_util::future::join_all(uploads).await;
        let mut uploads = Vec::with_capacity(results.len());
        let mut failed = None;
        for result in results {
            match result {
                Ok(upload) => uploads.push(upload),
                Err(error) => failed = failed.or(Some(error)),
            }
        }
        match failed {
            Some(error) => {
                self.discard(&uploads).await;
                Err(error)
            }
            None => Ok(uploads),
        }
    }

    /// Throws away uploads no message took.
    async fn discard(&self, uploads: &[crate::api::Upload]) {
        futures_util::future::join_all(uploads.iter().map(|upload| self.api.discard(upload))).await;
    }

    /// Posts in a server's forum, as Discord's client does: a post named
    /// `title` with the forum's tags by id, archiving after the forum's
    /// default quiet, or three days, and a first message of `content` and
    /// files, given as their names and paths, uploaded to the forum.
    /// Returns the post's id; it lists once Discord's THREAD_CREATE comes.
    pub async fn post_in_forum(
        &self,
        guild: &str,
        forum: &str,
        title: &str,
        tags: &[String],
        content: &str,
        files: Vec<(String, PathBuf)>,
    ) -> Result<String> {
        let archive_after = {
            let snapshot = self.snapshots.borrow();
            let forum = snapshot
                .servers
                .iter()
                .find(|server| server.id == guild)
                .and_then(|server| server.channel(forum))
                .ok_or_else(|| anyhow!("Yapfast doesn't know that forum."))?;
            match forum.archive_after {
                0 => DEFAULT_ARCHIVE,
                minutes => minutes,
            }
        };
        let uploads = self.upload_paths(forum, files).await?;
        let posted = self
            .api
            .create_post(forum, title, archive_after, tags, content, &uploads)
            .await;
        if posted.is_err() {
            self.discard(&uploads).await;
        }
        posted?["id"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| anyhow!("could not understand Discord's answer"))
    }

    /// Posts a poll in `channel`, of `guild`. The gateway shows it.
    pub async fn send_poll(
        &self,
        guild: &str,
        channel: &str,
        poll: &crate::api::NewPoll,
    ) -> Result<()> {
        let nonce = crate::message::nonce();
        let sent = self.api.send_poll(channel, poll, &nonce).await?;
        self.write_names().learn_message(server(guild), &sent);
        Ok(())
    }

    /// Forwards message `id` of `channel`, in `guild`, to `target`, in
    /// `target_guild`, as Discord's client does; `silent` notifies nobody.
    /// The gateway shows it.
    pub async fn forward(
        &self,
        (guild, channel, id): (&str, &str, &str),
        (target_guild, target): (&str, &str),
        silent: bool,
    ) -> Result<()> {
        let nonce = crate::message::nonce();
        let sent = self
            .api
            .forward(server(guild), channel, id, target, &nonce, silent)
            .await?;
        self.write_names()
            .learn_message(server(target_guild), &sent);
        Ok(())
    }

    /// Sends the text added to a forward after it, as a message of its own:
    /// Discord takes no text with a forward.
    pub async fn send_forward_note(
        &self,
        (guild, channel): (&str, &str),
        note: &str,
        silent: bool,
    ) -> Result<()> {
        let nonce = crate::message::nonce();
        let sent = self
            .api
            .send_from("forwarding", channel, note, &nonce, silent)
            .await?;
        self.write_names().learn_message(server(guild), &sent);
        Ok(())
    }

    pub async fn edit(&self, channel: &str, id: &str, content: &str) -> Result<Message> {
        let value = self.api.edit(channel, id, content).await?;
        message::parse(&value).ok_or_else(|| anyhow!("could not understand Discord's answer"))
    }

    /// Suppresses every embed on a message for everyone in `channel`.
    pub async fn suppress_embeds(&self, channel: &str, id: &str, flags: u64) -> Result<Message> {
        let value = self.api.suppress_embeds(channel, id, flags).await?;
        message::parse(&value).ok_or_else(|| anyhow!("could not understand Discord's answer"))
    }

    pub async fn delete(&self, channel: &str, id: &str) -> Result<()> {
        self.api.delete(channel, id).await
    }

    /// Pins a message, or unpins it. The gateway's MESSAGE_UPDATE says so too.
    pub async fn pin(&self, channel: &str, id: &str, pinned: bool) -> Result<()> {
        self.api.pin(channel, id, pinned).await
    }

    /// A user's profile, in a server or with [`PRIVATE`] outside any. One
    /// fetched in the last few minutes is given again. Otherwise `kept` gets
    /// the one fetched last, if there's one, even before Yapfast started,
    /// to show while Discord answers.
    pub async fn profile(
        &self,
        guild: &str,
        user: &str,
        kept: impl FnOnce(Profile),
    ) -> Result<Profile> {
        let same = |kept: &&Kept| kept.user == user && kept.guild == guild;
        let member = self.member_face(guild, user);
        let earlier = {
            let profiles = self.lock_profiles();
            let earlier = profiles.iter().find(same);
            if let Some(fresh) =
                earlier.filter(|fresh| fresh.at.elapsed() < PROFILE_AGE && fresh.member == member)
            {
                return Ok(fresh.profile.clone());
            }
            earlier.map(|earlier| earlier.profile.clone())
        };
        let earlier = match earlier {
            Some(earlier) => Some(earlier),
            None => {
                let (guild, user) = (guild.to_owned(), user.to_owned());
                tokio::task::spawn_blocking(move || cache::profile(&guild, &user))
                    .await
                    .ok()
                    .flatten()
            }
        };
        if let Some(earlier) = earlier {
            kept(earlier);
        }
        let value = self.api.profile(user, server(guild)).await?;
        self.keep_profile(guild, user, &value)
    }

    /// Learns what a profile Discord sent says of names and roles, and keeps
    /// it, in memory and on disk, as [`Self::profile`] gives it again.
    fn keep_profile(&self, guild: &str, user: &str, value: &Value) -> Result<Profile> {
        let same = |kept: &&Kept| kept.user == user && kept.guild == guild;
        let learned = {
            let mut names = self.write_names();
            let before = names.version();
            names.learn_user(&value["user"]);
            // The profile carries the member's roles, which messages colour
            // names by: messages fetched over HTTP left them unknown.
            if let Some(guild) = server(guild)
                && let Value::Object(member) = &value["guild_member"]
            {
                let mut member = member.clone();
                member.insert("user_id".into(), user.into());
                names.learn_member(guild, &Value::Object(member));
            }
            names.version() != before
        };
        if learned {
            let _ = self.live.send(Live::Names);
        }
        let profile = profile::parse(value, server(guild))
            .ok_or_else(|| anyhow!("could not understand Discord's answer"))?;
        {
            let mut profiles = self.lock_profiles();
            profiles.retain(|old| !same(&old));
            profiles.push(Kept {
                user: user.to_owned(),
                guild: guild.to_owned(),
                at: Instant::now(),
                member: self.member_face(guild, user),
                levels_asked: false,
                profile: profile.clone(),
            });
            if profiles.len() > PROFILES {
                profiles.remove(0);
            }
        }
        let (guild, user, saving) = (guild.to_owned(), user.to_owned(), profile.clone());
        tokio::task::spawn_blocking(move || cache::save_profile(&guild, &user, &saving));
        Ok(profile)
    }

    /// Adds the levels of a profile's badges, the details its tooltips show,
    /// to `badges` and to the copy kept of the profile. They come from a request
    /// of their own, which Discord answers more slowly than the profile, so the
    /// card doesn't wait for it: this runs once it is on screen. It asks once
    /// for each kept profile, which then has the levels. Whether any badge has
    /// a level now.
    pub async fn badge_levels(&self, guild: &str, user: &str, badges: &mut [Badge]) -> bool {
        if !badges
            .iter()
            .any(|badge| badge.level_icon.is_some() || badge.link.is_some())
        {
            return false;
        }
        let same = |kept: &&mut Kept| kept.user == user && kept.guild == guild;
        if let Some(kept) = self.lock_profiles().iter_mut().find(same) {
            if kept.levels_asked {
                return false;
            }
            kept.levels_asked = true;
        }
        match self.api.badges(user).await {
            Ok(levels) => profile::with_levels(badges, &levels),
            Err(error) => {
                tracing::debug!(%error, user, "could not fetch badge levels");
                return false;
            }
        }
        if !badges.iter().any(|badge| badge.level.is_some()) {
            return false;
        }
        let saving = self.lock_profiles().iter_mut().find(same).map(|kept| {
            kept.profile.badges = badges.to_vec();
            kept.profile.clone()
        });
        if let Some(saving) = saving {
            let (guild, user) = (guild.to_owned(), user.to_owned());
            tokio::task::spawn_blocking(move || cache::save_profile(&guild, &user, &saving));
        }
        true
    }

    /// A member's nickname and avatar in a server, as Names knows them.
    fn member_face(&self, guild: &str, user: &str) -> (Option<String>, String) {
        let names = self.read_names();
        (
            names.nickname(guild, user).map(str::to_owned),
            names.avatar(server(guild), user),
        )
    }

    /// Does `work`, and when Discord holds it back for two-factor
    /// authentication, asks the person with [`Live::MfaRequired`] and does
    /// it again once they confirm, as Discord's client does. Cancelling
    /// fails it. `work` may send several requests; each carries the token.
    pub async fn stepping_up<T, F, Work>(&self, mut work: Work) -> Result<T>
    where
        Work: FnMut() -> F,
        F: std::future::Future<Output = Result<T>>,
    {
        let mut token = None;
        loop {
            let result = match token.take() {
                Some(token) => mfa::with_token(token, work()).await,
                None => work().await,
            };
            let error = match result {
                Ok(done) => return Ok(done),
                Err(error) => error,
            };
            let Some(required) = error.downcast_ref::<mfa::Required>() else {
                return Err(error);
            };
            let (id, answered) = self.mfa.ask(required.ticket.clone());
            let _ = self.live.send(Live::MfaRequired {
                id,
                methods: required.methods.clone(),
            });
            match answered.await {
                Ok(mfa::Answer::Token(confirmed)) => token = Some(confirmed),
                Ok(mfa::Answer::Cancelled) | Err(_) => {
                    bail!("Two-factor authentication was cancelled.")
                }
            }
        }
    }

    /// Confirms a prompt of [`Live::MfaRequired`] with a code, password or
    /// backup code; the request waiting on it goes again. A confirmation
    /// Discord refuses fails here and leaves the prompt open.
    pub async fn finish_mfa(&self, id: u64, method: mfa::Method, data: &str) -> Result<()> {
        let ticket = self
            .mfa
            .ticket(id)
            .context("That confirmation is no longer waiting.")?;
        let token = self.api.finish_mfa(&ticket, method, data).await?;
        self.mfa.answer(id, mfa::Answer::Token(token));
        Ok(())
    }

    /// Has Discord text a code for a prompt; the phone number it went to,
    /// partly hidden, comes back.
    pub async fn send_mfa_sms(&self, id: u64) -> Result<String> {
        let ticket = self
            .mfa
            .ticket(id)
            .context("That confirmation is no longer waiting.")?;
        self.api.send_mfa_sms(&ticket).await
    }

    /// Gives up on a prompt; the request waiting on it fails.
    pub fn cancel_mfa(&self, id: u64) {
        self.mfa.answer(id, mfa::Answer::Cancelled);
    }

    /// This account's own profile, for its editor, fetched afresh: in
    /// `guild`, or its main one.
    pub async fn own_profile(&self, guild: Option<&str>) -> Result<profile::OwnProfile> {
        Ok(self.own_profile_and_card(guild).await?.0)
    }

    /// [`Self::own_profile`], and for the main profile also the profile the
    /// account's card shows, from the same answer, kept as [`Self::profile`]
    /// keeps it: after a save, the card shows what was saved without asking
    /// Discord a second time.
    pub async fn own_profile_and_card(
        &self,
        guild: Option<&str>,
    ) -> Result<(profile::OwnProfile, Option<Profile>)> {
        let me = self.snapshots.borrow().user_id.clone();
        let me = me.ok_or_else(|| anyhow!("Discord hasn't said who this account is yet"))?;
        let value = self.api.profile(&me, guild).await?;
        let own = match guild {
            Some(guild) => profile::parse_server(&value, guild),
            None => profile::parse_main(&value),
        }
        .ok_or_else(|| anyhow!("could not understand Discord's answer"))?;
        let card = match guild {
            Some(_) => None,
            None => self.keep_profile(PRIVATE, &me, &value).ok(),
        };
        Ok((own, card))
    }

    /// Changes this account's profile in a server as Discord's client
    /// does: `member`'s fields, its nickname and avatar, go to its member
    /// object, then `profile`'s, its banner, bio and pronouns, to its
    /// server profile, each only when it has any. GUILD_MEMBER_UPDATE
    /// brings the member's change back; the rest has no gateway event.
    pub async fn save_server_profile(
        &self,
        guild: &str,
        member: &Value,
        profile: &Value,
    ) -> Result<()> {
        // As for the main profile, what went through is kept no longer.
        let saved = async {
            if some(member) {
                self.api.modify_member_me(guild, member).await?;
            }
            if some(profile) {
                self.api.modify_guild_profile(guild, profile).await?;
            }
            Ok(())
        }
        .await;
        self.forget_own_profile(Some(guild));
        saved
    }

    /// A server's profile, for its settings' Server Profile page.
    pub async fn guild_profile(&self, guild: &str) -> Result<server_settings::ServerProfile> {
        let profile = self.api.server_profile(guild).await?;
        Ok(server_settings::parse_profile(guild, &profile))
    }

    /// What a server tag's card shows of the server it's from, from the
    /// server's profile, which Discord shows to its members and to anyone for
    /// a server it lists publicly; none for a server it keeps private. An
    /// answer, or that refusal, from the last minute is given again rather
    /// than asked for, as Discord's client does; a failure is not kept.
    pub async fn tag_server(&self, guild: &str) -> Result<Option<guild::Profile>> {
        let kept = {
            let servers = self.lock_tag_servers();
            servers
                .iter()
                .find(|kept| kept.guild == guild && kept.at.elapsed() < TAG_SERVER_AGE)
                .map(|kept| kept.profile.clone())
        };
        if let Some(kept) = kept {
            return Ok(kept);
        }
        let profile = match self.api.server_profile(guild).await {
            Ok(answer) => Some(
                guild::Profile::of(guild, &answer)
                    .ok_or_else(|| anyhow!("could not understand Discord's answer"))?,
            ),
            // Missing Access: the server shows its profile only to its
            // members, as Discord's client says on the card.
            Err(error) if api::code(&error) == Some(MISSING_ACCESS) => None,
            Err(error) => return Err(error),
        };
        let mut servers = self.lock_tag_servers();
        servers.retain(|kept| kept.guild != guild);
        servers.push(KeptServer {
            guild: guild.to_owned(),
            at: Instant::now(),
            profile: profile.clone(),
        });
        if servers.len() > PROFILES {
            servers.remove(0);
        }
        Ok(profile)
    }

    /// Changes a server's profile with `body`'s fields, as Server Profile's
    /// Save Changes does, giving it as it now stands; GUILD_UPDATE follows.
    pub async fn save_guild_profile(
        &self,
        guild: &str,
        body: &Value,
    ) -> Result<server_settings::ServerProfile> {
        let profile = self.api.modify_server_profile(guild, body).await?;
        Ok(server_settings::parse_profile(guild, &profile))
    }

    /// A server's settings, for its Engagement and Boost Perks pages.
    pub async fn guild_settings(&self, guild: &str) -> Result<server_settings::GuildSettings> {
        let settings = self.api.guild(guild).await?;
        Ok(server_settings::parse_guild(&settings))
    }

    /// Changes a server's settings with `body`'s fields, giving them as
    /// they now stand; GUILD_UPDATE follows.
    pub async fn save_guild_settings(
        &self,
        guild: &str,
        body: &Value,
    ) -> Result<server_settings::GuildSettings> {
        let settings = self.api.modify_guild(guild, body).await?;
        Ok(server_settings::parse_guild(&settings))
    }

    /// Up to [`api::BANS_PAGE`] of a server's bans, after a user's id.
    pub async fn bans(
        &self,
        guild: &str,
        after: Option<&str>,
    ) -> Result<Vec<server_settings::Ban>> {
        let bans = self.api.bans(guild, after).await?;
        Ok(parse_bans(&bans))
    }

    /// Bans' search: the first name in `query` and every user id in it,
    /// split at commas, as Discord's client splits it.
    pub async fn search_bans(&self, guild: &str, query: &str) -> Result<Vec<server_settings::Ban>> {
        let (ids, names): (Vec<&str>, Vec<&str>) = query
            .split(',')
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .partition(|part| {
                (17..=19).contains(&part.len()) && part.bytes().all(|byte| byte.is_ascii_digit())
            });
        let ids: Vec<String> = ids.into_iter().map(str::to_owned).collect();
        let bans = self
            .api
            .search_bans(guild, names.first().copied(), &ids)
            .await?;
        Ok(parse_bans(&bans))
    }

    /// A page of a server's audit log, as Discord sends it; see
    /// [`Api::audit_log`].
    pub async fn audit_log(
        &self,
        guild: &str,
        before: Option<&str>,
        user: Option<&str>,
        action: Option<u16>,
    ) -> Result<Value> {
        self.api.audit_log(guild, before, user, action).await
    }

    /// A chunk of Members' search; see [`crate::api::Api::search_members`].
    pub async fn members_search(
        &self,
        guild: &str,
        body: &Value,
    ) -> Result<crate::api::MembersSearch> {
        self.api.search_members(guild, body).await
    }

    pub async fn guild_invites(&self, guild: &str) -> Result<Vec<server_settings::Invite>> {
        let invites = self.api.guild_invites(guild).await?;
        Ok(invites
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(server_settings::parse_invite)
            .collect())
    }

    pub async fn revoke_invite(&self, code: &str) -> Result<()> {
        self.api.revoke_invite(code).await
    }

    pub async fn guild_emojis(&self, guild: &str) -> Result<Vec<server_settings::GuildEmoji>> {
        let emojis = self.api.guild_emojis(guild).await?;
        Ok(emojis
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(server_settings::parse_emoji)
            .collect())
    }

    /// Adds a custom emoji, `image` a data URI; gives back the emoji.
    pub async fn create_emoji(
        &self,
        guild: &str,
        name: &str,
        image: &str,
    ) -> Result<server_settings::GuildEmoji> {
        let emoji = self.api.create_emoji(guild, name, image).await?;
        server_settings::parse_emoji(&emoji).context("could not understand Discord's answer")
    }

    pub async fn rename_emoji(&self, guild: &str, emoji: &str, name: &str) -> Result<()> {
        self.api.rename_emoji(guild, emoji, name).await.map(drop)
    }

    pub async fn delete_emoji(&self, guild: &str, emoji: &str) -> Result<()> {
        self.api.delete_emoji(guild, emoji).await
    }

    pub async fn guild_stickers(&self, guild: &str) -> Result<Vec<server_settings::GuildSticker>> {
        let stickers = self.api.guild_stickers(guild).await?;
        Ok(stickers
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(server_settings::parse_sticker)
            .collect())
    }

    /// Uploads a sticker: its name, related emoji and description, and the
    /// file by its name, type and bytes.
    pub async fn create_sticker(
        &self,
        guild: &str,
        fields: [(&str, &str); 3],
        file: (&str, &str, &[u8]),
    ) -> Result<()> {
        self.api.create_sticker(guild, fields, file).await.map(drop)
    }

    pub async fn edit_sticker(
        &self,
        guild: &str,
        sticker: &str,
        name: &str,
        tags: &str,
        description: &str,
    ) -> Result<()> {
        let body = serde_json::json!({"name": name, "tags": tags, "description": description});
        self.api.edit_sticker(guild, sticker, &body).await.map(drop)
    }

    pub async fn delete_sticker(&self, guild: &str, sticker: &str) -> Result<()> {
        self.api.delete_sticker(guild, sticker).await
    }

    pub async fn guild_soundboard_sounds(
        &self,
        guild: &str,
    ) -> Result<Vec<server_settings::GuildSoundboardSound>> {
        let sounds = self.api.guild_soundboard_sounds(guild).await?;
        let items = sounds["items"]
            .as_array()
            .or_else(|| sounds.as_array())
            .into_iter()
            .flatten();
        Ok(items
            .filter_map(server_settings::parse_soundboard_sound)
            .collect())
    }

    pub async fn create_soundboard_sound(
        &self,
        guild: &str,
        name: &str,
        sound_data_uri: &str,
        volume: f32,
        emoji_name: Option<&str>,
    ) -> Result<()> {
        let mut body = serde_json::json!({
            "name": name,
            "sound": sound_data_uri,
            "volume": volume,
        });
        if let Some(emoji) = emoji_name.filter(|s| !s.is_empty()) {
            body["emoji_name"] = serde_json::json!(emoji);
        }
        self.api
            .create_soundboard_sound(guild, &body)
            .await
            .map(drop)
    }

    pub async fn edit_soundboard_sound(
        &self,
        guild: &str,
        sound: &str,
        name: &str,
        volume: f32,
        emoji_id: Option<&str>,
        emoji_name: Option<&str>,
    ) -> Result<()> {
        let body = serde_json::json!({
            "name": name,
            "volume": volume,
            "emoji_id": emoji_id,
            "emoji_name": emoji_name,
        });
        self.api
            .edit_soundboard_sound(guild, sound, &body)
            .await
            .map(drop)
    }

    pub async fn delete_soundboard_sound(&self, guild: &str, sound: &str) -> Result<()> {
        self.api.delete_soundboard_sound(guild, sound).await
    }

    /// Pauses invites and DMs for `hours`, or resumes them; gives back when
    /// each pause ends, in Unix seconds.
    pub async fn pause_server(
        &self,
        guild: &str,
        invites: bool,
        dms: bool,
        hours: u8,
    ) -> Result<(Option<u64>, Option<u64>)> {
        let until = (invites || dms).then(|| {
            let end = std::time::SystemTime::now()
                + std::time::Duration::from_secs(u64::from(hours) * 3600);
            chrono::DateTime::<chrono::Utc>::from(end)
                .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
        });
        let body = serde_json::json!({
            "invites_disabled_until": until.as_ref().filter(|_| invites),
            "dms_disabled_until": until.as_ref().filter(|_| dms),
            "lockdown_duration_hours": (invites || dms).then_some(hours),
        });
        let incidents = self.api.incident_actions(guild, &body).await?;
        Ok(server_settings::parse_incidents(&incidents))
    }

    pub async fn unban(&self, guild: &str, user: &str) -> Result<()> {
        self.api.unban(guild, user).await
    }

    /// Sets whether a server's moderators need two-factor authentication,
    /// giving the server's settings as they then stand.
    pub async fn set_mfa_level(
        &self,
        guild: &str,
        level: u8,
    ) -> Result<server_settings::GuildSettings> {
        self.api.set_mfa_level(guild, level).await?;
        self.guild_settings(guild).await
    }

    /// Deletes a server, as its owner.
    pub async fn delete_guild(&self, guild: &str) -> Result<()> {
        self.api.delete_guild(guild).await
    }

    /// Gives a server to another member, as its owner: with the code
    /// Discord emailed, or none when two-factor authentication confirms
    /// it.
    pub async fn transfer_guild(&self, guild: &str, owner: &str, code: Option<&str>) -> Result<()> {
        self.api.transfer_guild(guild, owner, code).await
    }

    /// Has Discord email this account the code that gives a server away.
    pub async fn send_guild_pincode(&self, guild: &str) -> Result<()> {
        self.api.send_guild_pincode(guild).await
    }

    pub async fn guild_webhooks(&self, guild: &str) -> Result<Vec<server_settings::Webhook>> {
        let value = self.api.guild_webhooks(guild).await?;
        Ok(server_settings::parse_webhooks(&value))
    }

    pub async fn create_webhook(
        &self,
        channel: &str,
        name: &str,
    ) -> Result<server_settings::Webhook> {
        let value = self.api.create_webhook(channel, name).await?;
        server_settings::parse_webhook(&value)
            .ok_or_else(|| anyhow!("Discord returned a webhook without an id"))
    }

    pub async fn delete_webhook(&self, webhook: &str) -> Result<()> {
        self.api.delete_webhook(webhook).await
    }

    pub async fn guild_integrations(
        &self,
        guild: &str,
    ) -> Result<Vec<server_settings::Integration>> {
        let value = self.api.guild_integrations(guild).await?;
        Ok(server_settings::parse_integrations(&value))
    }

    pub async fn guild_templates(
        &self,
        guild: &str,
    ) -> Result<Vec<server_settings::GuildTemplate>> {
        let value = self.api.guild_templates(guild).await?;
        Ok(server_settings::parse_templates(&value))
    }

    pub async fn create_guild_template(
        &self,
        guild: &str,
        name: &str,
        description: &str,
    ) -> Result<server_settings::GuildTemplate> {
        let body = serde_json::json!({
            "name": name,
            "description": (!description.is_empty()).then_some(description),
        });
        let value = self.api.create_guild_template(guild, &body).await?;
        server_settings::parse_template(&value)
            .ok_or_else(|| anyhow!("Discord returned a template without a code"))
    }

    pub async fn sync_guild_template(
        &self,
        guild: &str,
        code: &str,
    ) -> Result<server_settings::GuildTemplate> {
        let value = self.api.sync_guild_template(guild, code).await?;
        server_settings::parse_template(&value)
            .ok_or_else(|| anyhow!("Discord returned a template without a code"))
    }

    pub async fn delete_guild_template(&self, guild: &str, code: &str) -> Result<()> {
        self.api.delete_guild_template(guild, code).await
    }

    /// What Roles shows: the server's roles in full and how many members
    /// hold each.
    pub async fn roles_page(&self, guild: &str) -> Result<server_settings::Roles> {
        let (settings, counts) =
            tokio::join!(self.api.guild(guild), self.api.role_member_counts(guild));
        Ok(server_settings::parse_roles_page(&settings?, &counts?))
    }

    /// Refreshes the roles after a role change, which leaves membership counts intact.
    pub async fn roles_without_member_counts(&self, guild: &str) -> Result<server_settings::Roles> {
        let settings = self.api.guild(guild).await?;
        Ok(server_settings::parse_roles_page(&settings, &Value::Null))
    }

    /// How many members hold each role, by role id.
    pub async fn role_member_counts(&self, guild: &str) -> Result<HashMap<String, u64>> {
        let counts = self.api.role_member_counts(guild).await?;
        Ok(server_settings::parse_roles_page(&Value::Null, &counts).counts)
    }

    /// Moves roles to new positions, as `(id, position)`, then changes one
    /// role with `body`'s fields, as Roles' Save Changes does, in that
    /// order. GUILD_ROLE_UPDATE follows each.
    pub async fn save_roles(
        &self,
        guild: &str,
        positions: &[(String, i64)],
        role: Option<(&str, &Value)>,
    ) -> Result<()> {
        if !positions.is_empty() {
            let positions: Vec<Value> = positions
                .iter()
                .map(|(id, position)| serde_json::json!({"id": id, "position": position}))
                .collect();
            self.api.move_roles(guild, &Value::Array(positions)).await?;
        }
        if let Some((role, body)) = role {
            self.api.modify_role(guild, role, body).await?;
        }
        Ok(())
    }

    /// Makes a role with `body`'s fields, giving its id; GUILD_ROLE_CREATE
    /// follows.
    pub async fn create_role(&self, guild: &str, body: &Value) -> Result<String> {
        let role = self.api.create_role(guild, body).await?;
        role["id"]
            .as_str()
            .map(str::to_owned)
            .context("Discord gave no id for the role")
    }

    /// Deletes a role; GUILD_ROLE_DELETE follows.
    pub async fn delete_role(&self, guild: &str, role: &str) -> Result<()> {
        self.api.delete_role(guild, role).await
    }

    /// Up to 100 members holding a role, by id, whose names, avatars and
    /// roles are known once this answers.
    pub async fn role_members(&self, guild: &str, role: &str) -> Result<Vec<String>> {
        let ids = self.api.role_member_ids(guild, role).await?;
        let ids: Vec<String> = ids
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|id| Some(id.as_str()?.to_owned()))
            .collect();
        self.ask_members(guild, ids.iter().map(String::as_str))
            .await;
        Ok(ids)
    }

    /// Gives a role to these members at once.
    pub async fn add_role_members(
        &self,
        guild: &str,
        role: &str,
        members: &[String],
    ) -> Result<()> {
        self.api.add_role_members(guild, role, members).await?;
        self.member_role_changed(guild, members.to_vec(), role, true);
        Ok(())
    }

    /// Takes a role from a member, as Manage Members does: by setting the
    /// member's other roles.
    /// Their roles must be known, or the rest would go too.
    pub async fn remove_role_member(&self, guild: &str, role: &str, user: &str) -> Result<()> {
        self.ask_members(guild, std::iter::once(user)).await;
        let held = self.roles(guild, user);
        if !held.iter().any(|known| known == role) {
            bail!("Yapfast doesn't know that member's roles yet. Try again.");
        }
        let kept: Vec<String> = held.iter().filter(|held| *held != role).cloned().collect();
        self.api.set_member_roles(guild, user, &kept).await?;
        self.member_role_changed(guild, vec![user.to_owned()], role, false);
        Ok(())
    }

    /// Changes this account's main profile as Discord's client does:
    /// `user`'s fields, its display name, avatar and name style, go to the
    /// user, then `profile`'s, its bio, pronouns, banner, colour and theme,
    /// to its profile, each only when it has any, then the server whose tag
    /// it wears, when that changed, to its own endpoint. USER_UPDATE follows.
    /// The kept profiles go even when a request fails, as those before it
    /// changed what Discord has.
    pub async fn save_main_profile(
        &self,
        user: &Value,
        profile: &Value,
        server_tag: Option<Option<&str>>,
    ) -> Result<()> {
        let saved = async {
            if some(user) {
                self.api.modify_me(user).await?;
            }
            if some(profile) {
                self.api.modify_profile_me(profile).await?;
            }
            if let Some(server) = server_tag {
                self.api.set_server_tag(server).await?;
            }
            Ok(())
        }
        .await;
        self.forget_own_profile(None);
        saved
    }

    /// Changes this account's Discord username via `PATCH /users/@me`.
    /// Discord requires the current password, may return a refreshed auth
    /// token, and broadcasts `USER_UPDATE`.
    pub async fn change_username(&self, username: &str, password: &str) -> Result<String> {
        let earlier = self.api.current_token();
        let body = serde_json::json!({
            "username": username,
            "password": password,
        });
        let answer = self.api.modify_me(&body).await?;
        if let Some(refreshed) = answer["token"]
            .as_str()
            .filter(|token| !token.is_empty() && *token != earlier.as_ref())
        {
            session::relogin(&self.api, &earlier, refreshed).await;
        }
        self.forget_own_profile(None);
        Ok(answer["username"]
            .as_str()
            .filter(|name| !name.is_empty())
            .unwrap_or(username)
            .to_owned())
    }

    /// Drops this account's kept profiles, so they're fetched afresh: in
    /// `guild`, or everywhere once the main profile changed.
    fn forget_own_profile(&self, guild: Option<&str>) {
        let me = self.snapshots.borrow().user_id.clone();
        self.lock_profiles().retain(|kept| {
            Some(&kept.user) != me.as_ref() || guild.is_some_and(|guild| kept.guild != guild)
        });
    }

    /// The layers of the profile frame sold as `sku`, if they were asked
    /// for already: `Some(None)` for a SKU that isn't a frame.
    pub fn kept_frame(&self, sku: &str) -> Option<Option<Arc<[profile::FrameLayer]>>> {
        self.frames
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(sku)
            .cloned()
    }

    /// The layers of the profile frame sold as `sku`, from the shop's
    /// `GET /collectibles-products/{sku}`, asked for once and kept. None for
    /// a SKU that isn't one.
    pub async fn profile_frame(&self, sku: &str) -> Result<Option<Arc<[profile::FrameLayer]>>> {
        if let Some(kept) = self.kept_frame(sku) {
            return Ok(kept);
        }
        let product = self.api.collectibles_product(sku).await?;
        let frame = profile::frame(&product).map(Arc::from);
        if frame.is_none() {
            tracing::info!(sku, "the shop has no profile frame with this SKU");
        }
        self.frames
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(sku.to_owned(), frame.clone());
        Ok(frame)
    }

    /// The profile effect sold as `sku`: its layers, from the shop, asked for
    /// once and kept for the next few cards. None for a SKU that isn't one.
    pub async fn profile_effect(&self, sku: &str) -> Result<Option<Arc<profile_effect::Effect>>> {
        let lock = || {
            self.effects
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
        };
        if let Some(kept) = lock().iter().find(|effect| effect.sku == sku) {
            return Ok(Some(kept.clone()));
        }
        let asked = Instant::now();
        let product = self.api.collectibles_product(sku).await?;
        let pick = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.subsec_nanos() as usize);
        let found = profile_effect::parse(sku, &product, pick);
        let Some(effect) = found else {
            tracing::info!(sku, "the shop has no profile effect with this SKU");
            return Ok(None);
        };
        tracing::info!(
            sku,
            layers = effect.layers.len(),
            ms = asked.elapsed().as_millis() as u64,
            "fetched a profile effect"
        );
        let effect = Arc::new(effect);
        let mut kept = lock();
        kept.retain(|old| old.sku != sku);
        kept.push(effect.clone());
        if kept.len() > EFFECTS {
            kept.remove(0);
        }
        Ok(Some(effect))
    }

    fn lock_feed_place(&self) -> std::sync::MutexGuard<'_, FeedPlace> {
        self.feed_place
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn lock_profiles(&self) -> std::sync::MutexGuard<'_, Vec<Kept>> {
        self.profiles
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn lock_tag_servers(&self) -> std::sync::MutexGuard<'_, Vec<KeptServer>> {
        self.tag_servers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Accepts a message request, or ignores it. The DM list changes when
    /// Discord confirms it.
    pub async fn answer_request(&self, channel: &str, accept: bool) -> Result<()> {
        if accept {
            self.api.accept_request(channel).await
        } else {
            self.api.ignore_request(channel).await
        }
    }

    /// Removes someone's reaction, as a moderator; `emoji` is in the API's
    /// form.
    pub async fn remove_reaction(
        &self,
        channel: &str,
        id: &str,
        emoji: &str,
        user: &str,
    ) -> Result<()> {
        self.api.remove_reaction(channel, id, emoji, user).await
    }

    /// Adds or removes this account's reaction; `emoji` is in the API's form.
    pub async fn react(&self, channel: &str, id: &str, emoji: &str, add: bool) -> Result<()> {
        self.api.react(channel, id, emoji, add).await
    }

    /// Shows others that this account is typing in `channel`, for about ten seconds.
    pub async fn typing(&self, channel: &str) -> Result<()> {
        self.api.typing(channel).await
    }

    /// Rings the others in a DM or group DM call this account started, as
    /// Discord's client does: in a DM, a friend at once, and anyone else only
    /// if Discord says they may be rung. Returns whether it rang.
    pub async fn ring(&self, channel: &str) -> Result<bool> {
        let stranger = {
            let snapshot = self.snapshots.borrow();
            snapshot
                .conversations
                .iter()
                .find(|conversation| conversation.id == channel)
                .and_then(|conversation| conversation.person.clone())
                .is_some_and(|person| !snapshot.friends.contains(&person))
        };
        if stranger && !self.api.ringable(channel).await? {
            return Ok(false);
        }
        self.api.ring(channel).await?;
        Ok(true)
    }

    /// Ends this login's session on Discord; the token stops working.
    pub async fn logout(&self) -> Result<()> {
        self.api.logout().await
    }

    /// Signs this device out, as unlinking does, for a login linked as
    /// `origin`: ends the session only if it's Yapfast's own, by QR code. A
    /// pasted token's session is the app or browser it came from, which
    /// Discord would sign out too, so it stays. Says whether it ended it.
    pub async fn sign_out(&self, origin: crate::token::Origin) -> Result<bool> {
        if !origin.ends_session() {
            return Ok(false);
        }
        self.logout().await?;
        Ok(true)
    }

    /// Sends a friend request to whoever has this username.
    pub async fn add_friend_by_username(&self, username: &str) -> Result<()> {
        self.api.add_friend_by_username(username).await
    }

    /// Sets or clears the custom status, everywhere this account is signed
    /// in, and shows it from this session. The change is made as this is
    /// called, so changes go in the order they were asked for.
    pub fn set_custom_status(
        &self,
        custom: Option<CustomStatus>,
    ) -> impl Future<Output = Result<()>> + Send + 'static {
        self.change_status_settings(
            move |current| settings::write_custom(current, custom.as_ref(), now_ms()),
            |now| Request::CustomStatus(now.custom.flatten()),
        )
    }

    /// Changes Discord's account-wide list. Serialize read/modify/write operations
    /// so rapid edits in this client cannot replace one another. Publish only
    /// after success; gateway updates also refresh this field on other clients.
    pub async fn favorite_channel(&self, channel: &str, favorite: bool) -> Result<()> {
        let _turn = self.favorite_writes.lock().await;
        let id = channel.parse::<u64>().context("Invalid channel")?;
        let kind = {
            let snapshot = self.snapshots.borrow();
            if let Some(dm) = snapshot.conversations.iter().find(|dm| dm.id == channel) {
                if dm.request || dm.spam {
                    bail!("Accept the message request first");
                }
                if dm.group { 3 } else { 1 }
            } else {
                snapshot
                    .servers
                    .iter()
                    .flat_map(|server| server.channels())
                    .find(|known| known.id == channel)
                    .and_then(|known| known.channel_type)
                    .filter(|kind| *kind != 4)
                    .context("That channel is unavailable")? as u32
            }
        };
        // Nitro (2) alone lifts the limit of three, in Discord's client.
        let nitro = self
            .snapshots
            .borrow()
            .account
            .as_ref()
            .is_some_and(|account| account.premium_type == 2);
        let current = self.api.user_settings().await?;
        if let Some(patch) = crate::favorites::change(&current, id, kind, favorite, nitro)? {
            self.api.set_user_settings(&patch).await?;
        }
        // Reconcile with the server instead of installing a possibly stale
        // local patch after a concurrent USER_SETTINGS_PROTO_UPDATE.
        let current = self.api.user_settings().await?;
        let _ = self.requests.send(Request::Favorites(current));
        Ok(())
    }

    /// Writes the whole server list, its folders with their names and
    /// colours, as Discord's settings keep it, everywhere the account is
    /// signed in; the list here follows Discord's update of the settings.
    pub async fn arrange_servers(&self, entries: &[settings::Folder]) -> Result<()> {
        let _turn = self.folder_writes.lock().await;
        self.api
            .set_user_settings(&settings::write_server_list(entries)?)
            .await
    }

    /// Moves a server beside or into the target, or moves a whole folder.
    pub async fn file_server(
        &self,
        server: &str,
        source_folder: bool,
        target: &str,
        folder: bool,
        before: Option<bool>,
    ) -> Result<()> {
        let _turn = self.folder_writes.lock().await;
        let (reply, changed) = oneshot::channel();
        let _ = self.requests.send(Request::FileServer {
            server: server.to_owned(),
            source_folder,
            target: target.to_owned(),
            folder,
            before,
            reply,
        });
        let Some(change) = changed.await.context("Discord isn't connected right now")? else {
            return Ok(());
        };
        let result = self.api.set_user_settings(&change.patch).await;
        if result.is_err() {
            let _ = self.requests.send(Request::RestoreServerList(change));
        }
        result
    }

    /// Renames or recolours the folder `folder`, by its Discord id: `name`,
    /// none for no name, and `color` as RGB, none for Discord's default. With
    /// `delete` set it takes the folder apart instead, leaving its servers in
    /// their places, each on its own. The rail follows at once, and Discord's
    /// settings take the change as its update arrives; a refused write puts
    /// the list back as it was.
    pub async fn edit_folder(
        &self,
        folder: &str,
        name: Option<&str>,
        color: Option<u32>,
        delete: bool,
    ) -> Result<()> {
        let _turn = self.folder_writes.lock().await;
        let (reply, changed) = oneshot::channel();
        let _ = self.requests.send(Request::EditFolder {
            folder: folder.to_owned(),
            name: name.map(str::to_owned),
            color,
            delete,
            reply,
        });
        let Some(change) = changed.await.context("Discord isn't connected right now")? else {
            return Ok(());
        };
        let result = self.api.set_user_settings(&change.patch).await;
        if result.is_err() {
            let _ = self.requests.send(Request::RestoreServerList(change));
        }
        result
    }

    /// Reserve the plugin's change in command order, before scheduling artwork lookup.
    pub fn set_plugin_activity(
        &self,
        plugin: &str,
        activity: Option<crate::plugin_activity::PluginActivity>,
    ) -> impl Future<Output = Result<()>> + Send + 'static + use<> {
        let owner: Arc<str> = plugin.into();
        let writes = self.activity_writes.clone();
        writes.lock().unwrap().pending = Some(owner.clone());
        let api = self.api.clone();
        let requests = self.requests.clone();
        async move {
            let resolved = match activity {
                Some(activity) => activity
                    .resolve(&api)
                    .await
                    .map(|value| Some(Arc::new(value))),
                None => Ok(None),
            };
            let mut writes = writes.lock().unwrap();
            // The same plugin can issue two changes, each with its own reservation.
            anyhow::ensure!(
                writes
                    .pending
                    .as_ref()
                    .is_some_and(|p| Arc::ptr_eq(p, &owner)),
                "activity was superseded"
            );
            writes.pending = None;
            let shown = resolved?;
            let next = shown.is_some().then_some(owner);
            requests
                .send(Request::PluginActivity(shown))
                .map_err(|_| anyhow::anyhow!("Discord's session has ended"))?;
            writes.shown = next;
            Ok(())
        }
    }

    /// Retire only the departing plugin's work, including any unresolved pictures.
    pub fn remove_plugin_activity(&self, plugin: &str) {
        let mut writes = self.activity_writes.lock().unwrap();
        if writes.pending.as_deref() == Some(plugin) {
            writes.pending = None;
        }
        if writes.shown.as_deref() == Some(plugin) {
            writes.shown = None;
            let _ = self.requests.send(Request::PluginActivity(None));
        }
    }

    /// Sets the status, `online`, `idle`, `dnd` or `invisible`, everywhere
    /// this account is signed in, and shows it from this session.
    pub fn set_status(&self, status: &str) -> impl Future<Output = Result<()>> + Send + 'static {
        let status = status.to_owned();
        self.change_status_settings(
            move |current| settings::write_status(current, &status, now_ms()),
            |now| Request::Status(now.status.unwrap_or_else(|| "online".into())),
        )
    }

    /// Allow this account to report shared activities to Recent Activity
    /// on this device, or stop reporting immediately.
    pub fn set_activity_history(&self, user: Option<String>) {
        let _ = self.requests.send(Request::ActivityHistory(user));
    }

    /// Shares the game this account plays, everywhere it's signed in, or
    /// stops sharing it. Stopping ends game detection and Rich Presence.
    pub fn set_show_game(&self, shown: bool) -> impl Future<Output = Result<()>> + Send + 'static {
        self.change_status_settings(
            move |current| settings::write_show_game(current, shown),
            move |now| Request::ShowGame(now.show_game.unwrap_or(shown)),
        )
    }

    /// Changes the settings' `status` with `change`, then has the session
    /// show `then` of them. As Discord's client does, the change starts from
    /// the settings Discord last sent, not from a request for them, and
    /// joins those still on their way: each PATCH carries the whole `status`
    /// as it now stands, since Discord resets what a write of it leaves out,
    /// so however the writes are ordered the last carries every change.
    fn change_status_settings(
        &self,
        change: impl FnOnce(&[u8]) -> Vec<u8>,
        then: impl FnOnce(settings::StatusSettings) -> Request + Send + 'static,
    ) -> impl Future<Output = Result<()>> + Send + 'static {
        let changed = {
            let sent = self.snapshots.borrow().status_settings.clone();
            let mut pending = self.status_writes.lock();
            // Discord's settings start it, unless this session's changes
            // are still on their way or newer than what Discord last sent.
            if pending.writing == 0 && (pending.status.is_none() || pending.seen != sent) {
                pending.status = sent.as_deref().map(<[u8]>::to_vec);
                pending.seen = sent;
            }
            match pending.status.as_deref().map(change) {
                Some(status) => {
                    pending.status = Some(status);
                    pending.writing += 1;
                    Ok(())
                }
                None => Err(anyhow!("Discord hasn't sent this account's settings yet")),
            }
        };
        let (api, writes, requests) = (
            self.api.clone(),
            self.status_writes.clone(),
            self.requests.clone(),
        );
        async move {
            changed?;
            let _turn = writes.sending.lock().await;
            let (status, unsent) = {
                let pending = writes.lock();
                let status = pending.status.clone().unwrap_or_default();
                let unsent = pending.sent.as_ref() != Some(&status);
                (status, unsent)
            };
            // One before it sent this change with its own.
            let result = if unsent {
                api.set_user_settings(&settings::encode_status(&status))
                    .await
            } else {
                Ok(())
            };
            {
                let mut pending = writes.lock();
                pending.writing -= 1;
                match &result {
                    Ok(()) => pending.sent = Some(status.clone()),
                    // What didn't go through starts from Discord's again.
                    Err(_) if pending.writing == 0 => {
                        pending.status = None;
                        pending.sent = None;
                    }
                    Err(_) => {}
                }
            }
            result?;
            let _ = requests.send(then(settings::read(&settings::encode_status(&status))));
            Ok(())
        }
    }

    /// Tells the session nobody has used Yapfast since `since`, in Unix
    /// milliseconds, or `None` once someone does. As in the web client, the
    /// session then goes AFK after the account's AFK timeout, so Discord
    /// sends notifications to the phone, and shows idle after 10 minutes
    /// if `show_idle`. Only this session's presence changes, not the status
    /// setting.
    pub fn set_inactive(&self, since: Option<u64>, show_idle: bool, idle_after_ms: Option<u64>) {
        let _ = self
            .requests
            .send(Request::Inactive(since, show_idle, idle_after_ms));
    }

    /// The GIF picker's home: trending terms with a GIF each.
    pub async fn gifs_trending(&self) -> Result<crate::gifs::Trending> {
        Ok(crate::gifs::Trending::parse(
            &self.api.gifs_trending().await?,
        ))
    }

    /// The GIFs trending now.
    pub async fn gifs_trending_gifs(&self) -> Result<Vec<crate::gifs::Gif>> {
        Ok(crate::gifs::parse_list(
            &self.api.gifs_trending_gifs().await?,
        ))
    }

    /// GIFs for `query`.
    pub async fn gifs_search(&self, query: &str) -> Result<Vec<crate::gifs::Gif>> {
        Ok(crate::gifs::parse_list(&self.api.gifs_search(query).await?))
    }

    /// Up to `limit` terms to try instead of `query`.
    pub async fn gifs_suggest(&self, query: &str, limit: u32) -> Result<Vec<String>> {
        let terms = self.api.gifs_suggest(query, limit).await?;
        Ok(terms
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|term| term.as_str().map(str::to_owned))
            .collect())
    }

    /// Tells the provider a search for `query` led to the GIF `id`.
    pub async fn gif_select(&self, id: &str, query: &str) -> Result<()> {
        self.api.gif_select(id, query).await
    }

    /// Discord's default sticker packs as Yapfast last saw them, to show
    /// until [`Self::sticker_packs`] answers.
    pub async fn kept_sticker_packs(&self) -> Option<cache::KeptStickerPacks> {
        tokio::task::spawn_blocking(cache::sticker_packs)
            .await
            .ok()
            .flatten()
    }

    /// Discord's default sticker packs, kept on disk too, for the picker's
    /// pictures to be fetched ahead of it opening.
    pub async fn sticker_packs(&self) -> Result<Vec<crate::stickers::Collection>> {
        let answer = self.api.sticker_packs().await?;
        let packs = crate::stickers::packs(&answer);
        let kept = packs.clone();
        let _ = tokio::task::spawn_blocking(move || cache::keep_sticker_packs(kept)).await;
        Ok(packs)
    }

    /// Posts sticker `id` in `channel`, as Discord's client does when one is
    /// clicked in the picker: a reply to message `reply` of the channel when
    /// one is given, notifying its author with `ping_reply`. The gateway
    /// shows the message.
    pub async fn send_sticker(
        &self,
        guild: &str,
        channel: &str,
        id: &str,
        reply: Option<&str>,
        ping_reply: bool,
    ) -> Result<()> {
        let nonce = crate::message::nonce();
        let options = crate::api::Sending {
            nonce: &nonce,
            reply,
            ping_reply,
            silent: false,
        };
        let sent = self
            .api
            .send_sticker(server(guild), channel, id, options)
            .await?;
        self.write_names().learn_message(server(guild), &sent);
        Ok(())
    }

    /// The account's favourite GIFs as Yapfast last saw them, to show until
    /// [`Self::favorite_gifs`] answers.
    pub async fn kept_favorite_gifs(&self) -> Option<Vec<crate::gifs::Favorite>> {
        tokio::task::spawn_blocking(cache::favorite_gifs)
            .await
            .ok()
            .flatten()
    }

    /// The account's favourite GIFs, kept on disk too.
    pub async fn favorite_gifs(&self) -> Result<Vec<crate::gifs::Favorite>> {
        Ok(self.favorite_gifs_and_emojis().await?.0)
    }

    /// The account's favourite GIFs and its favourite and used emoji, which
    /// the same settings hold: one request for both, at a start.
    pub async fn favorite_gifs_and_emojis(
        &self,
    ) -> Result<(Vec<crate::gifs::Favorite>, crate::frecency::Emojis)> {
        let settings = self.api.frecency_settings().await?;
        let favorites = crate::gifs::read_favorites(&settings).unwrap_or_default();
        keep_favorite_gifs(favorites.clone()).await;
        Ok((
            favorites,
            crate::frecency::read_emojis(&settings).unwrap_or_default(),
        ))
    }

    /// The servers and channels this account used, by id, as Discord's
    /// clients counted them; see [`crate::frecency`].
    pub async fn places_used(&self) -> Result<Vec<(String, crate::frecency::Uses)>> {
        let settings = self.api.frecency_settings().await?;
        Ok(crate::frecency::read_places(&settings).unwrap_or_default())
    }

    /// Keeps `favorites` as the account's favourite GIFs, in place of the old.
    pub async fn set_favorite_gifs(&self, favorites: &[crate::gifs::Favorite]) -> Result<()> {
        self.api
            .set_frecency_settings(&crate::gifs::write_favorites(favorites))
            .await?;
        keep_favorite_gifs(favorites.to_vec()).await;
        Ok(())
    }

    /// Puts the account's favourite emoji in Discord's settings, as its
    /// client's star in the picker does: each a custom emoji's id or a
    /// Unicode emoji's Discord name, in the order they were starred.
    pub async fn set_favorite_emojis(&self, favorites: &[String]) -> Result<()> {
        self.api
            .set_frecency_settings(&crate::frecency::write_favorite_emojis(favorites))
            .await
    }

    /// Puts the account's favourite stickers (by id) in Discord's settings, as
    /// its client's star in the sticker picker does.
    pub async fn set_favorite_stickers(&self, favorites: &[String]) -> Result<()> {
        self.api
            .set_frecency_settings(&crate::frecency::write_favorite_stickers(favorites))
            .await
    }

    /// Sends someone a friend request from their profile, or accepts theirs.
    /// The lists change when Discord confirms it.
    pub async fn befriend(&self, user: &str) -> Result<()> {
        let incoming = self
            .snapshots
            .borrow()
            .friend_requests
            .iter()
            .any(|request| request.user_id == user && request.incoming);
        // Discord's client accepts from its friends list and sends from a profile.
        if incoming {
            self.api.accept_friend(user, "Friends").await
        } else {
            self.api.add_friend(user, "User Profile").await
        }
    }

    /// Ignores a friend request to this account, or cancels one it sent.
    pub async fn remove_friend_request(&self, user: &str) -> Result<()> {
        self.api.remove_relationship(user, "Friends").await
    }

    /// Ends a friendship. The lists change when Discord confirms it.
    /// `location` is where in Discord's client it happens, such as
    /// "ContextMenu".
    pub async fn unfriend(&self, user: &str, location: &str) -> Result<()> {
        self.api.remove_relationship(user, location).await
    }

    /// Blocks someone, or unblocks them, from `location` in Discord's client.
    pub async fn block(&self, user: &str, block: bool, location: &str) -> Result<()> {
        if block {
            self.api.block(user, location).await
        } else {
            self.api.remove_relationship(user, location).await
        }
    }

    /// Ignores someone, or stops ignoring them.
    pub async fn ignore(&self, user: &str, ignore: bool) -> Result<()> {
        self.api.ignore(user, ignore).await
    }

    /// Sets the nickname this account gives a friend; empty clears it.
    pub async fn set_friend_nickname(&self, user: &str, nickname: &str) -> Result<()> {
        self.api.set_friend_nickname(user, nickname).await
    }

    /// What someone did lately, for their full profile's Activity tab.
    pub async fn recent_activity(&self, user: &str) -> Result<Vec<profile::RecentEntry>> {
        Ok(profile::recent_entries(&self.api.outbox(user).await?))
    }

    /// The addresses Discord gives for someone's Rich Presence buttons, by
    /// the activity's session and application, in the buttons' order: asked
    /// only on a click, as Discord's client asks.
    pub async fn activity_button_urls(
        &self,
        user: &str,
        session: &str,
        application: &str,
    ) -> Result<Box<[Option<Box<str>>]>> {
        let metadata = self
            .api
            .activity_metadata(user, session, application)
            .await?;
        Ok(metadata
            .as_ref()
            .map(activity::button_urls)
            .unwrap_or_default())
    }

    /// Names a board's games and applications. What Discord doesn't say
    /// stays as it is, and the board shows without it.
    pub async fn name_widgets(&self, widgets: &mut [crate::widgets::Widget]) {
        let mut games: Vec<&str> = widgets
            .iter()
            .flat_map(|widget| &widget.games)
            .map(|game| game.id.as_str())
            .collect();
        games.sort_unstable();
        games.dedup();
        let mut known = Vec::new();
        for ids in games.chunks(crate::widgets::GAMES_AT_ONCE) {
            match self.api.games(ids).await {
                Ok(answer) => known.extend(crate::widgets::parse_games(&answer)),
                Err(error) => tracing::debug!(%error, "could not get a board's games"),
            }
        }
        crate::widgets::name_games(widgets, &known);
        let applications: Vec<String> = widgets
            .iter()
            .filter_map(|widget| widget.application.clone())
            .collect();
        if applications.is_empty() {
            return;
        }
        let ids: Vec<&str> = applications.iter().map(String::as_str).collect();
        match self.api.public_applications(&ids).await {
            Ok(answer) => crate::widgets::name_applications(widgets, &answer),
            Err(error) => tracing::debug!(%error, "could not get a board's applications"),
        }
    }

    /// The items on a wishlist, by the id a profile gave, as Discord's client
    /// fetches them for either its own account or someone else.
    pub async fn wishlist(&self, id: &str) -> Result<Vec<crate::wishlist::Item>> {
        crate::wishlist::parse(&self.api.wishlist(id).await?)
            .ok_or_else(|| anyhow!("could not understand Discord's answer"))
    }

    /// This account's note on someone; empty when it has none. Discord is
    /// asked once for each user, as its client does.
    pub async fn note(&self, user: &str) -> Result<String> {
        let kept = self
            .notes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(user)
            .cloned();
        if let Some(kept) = kept {
            return Ok(kept);
        }
        let note = self.api.note(user).await?;
        keep_note(&self.notes, user, &note);
        Ok(note)
    }

    /// Sets this account's note on someone; empty removes it.
    pub async fn set_note(&self, user: &str, note: &str) -> Result<()> {
        self.api.set_note(user, note).await?;
        keep_note(&self.notes, user, note);
        Ok(())
    }

    /// Sets the nickname of `user` in a server, this account's own included;
    /// empty resets it. Names change when Discord confirms it.
    pub async fn set_member_nick(&self, guild: &str, user: &str, nick: &str) -> Result<()> {
        let me = self.snapshots.borrow().user_id.as_deref() == Some(user);
        self.api
            .set_member_nick(guild, (!me).then_some(user), nick)
            .await
    }

    /// Gives a member a role, or takes it away.
    pub async fn member_role(&self, guild: &str, user: &str, role: &str, add: bool) -> Result<()> {
        self.api.member_role(guild, user, role, add).await?;
        self.member_role_changed(guild, vec![user.to_owned()], role, add);
        Ok(())
    }

    fn member_role_changed(&self, guild: &str, users: Vec<String>, role: &str, add: bool) {
        let _ = self.requests.send(Request::MemberRole {
            guild: guild.to_owned(),
            users,
            role: role.to_owned(),
            add,
        });
    }

    /// Times a member out until `until_ms`, in Unix milliseconds, or with
    /// none ends their timeout; `reason` goes to the audit log.
    pub async fn time_out(
        &self,
        guild: &str,
        user: &str,
        until_ms: Option<u64>,
        reason: &str,
    ) -> Result<()> {
        let until = until_ms
            .and_then(|ms| chrono::DateTime::from_timestamp_millis(i64::try_from(ms).ok()?))
            .map(|until| until.to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
        self.api
            .time_out(guild, user, until.as_deref(), reason)
            .await
    }

    /// Mutes a member in the server's voice channels, or unmutes them.
    pub async fn server_mute(&self, guild: &str, user: &str, mute: bool) -> Result<()> {
        let body = serde_json::json!({ "mute": mute });
        self.api.modify_member_voice(guild, user, &body).await
    }

    /// Deafens a member in the server's voice channels, or undeafens them.
    pub async fn server_deafen(&self, guild: &str, user: &str, deaf: bool) -> Result<()> {
        let body = serde_json::json!({ "deaf": deaf });
        self.api.modify_member_voice(guild, user, &body).await
    }

    /// Moves a member to another voice channel of the server, or with none
    /// disconnects them from voice.
    pub async fn move_member(&self, guild: &str, user: &str, channel: Option<&str>) -> Result<()> {
        let body = serde_json::json!({ "channel_id": channel });
        self.api.modify_member_voice(guild, user, &body).await
    }

    /// Removes a member from a server.
    pub async fn kick(&self, guild: &str, user: &str, reason: &str) -> Result<()> {
        self.api.kick(guild, user, reason).await
    }

    /// Bans a member, deleting what they wrote in the last `delete_seconds`.
    pub async fn ban(
        &self,
        guild: &str,
        user: &str,
        delete_seconds: u32,
        reason: &str,
    ) -> Result<()> {
        self.api.ban(guild, user, delete_seconds, reason).await
    }

    /// Closes a DM; the DM list changes when Discord confirms it.
    pub async fn close_dm(&self, channel: &str) -> Result<()> {
        self.api.close_dm(channel).await
    }

    /// Mutes a DM or group DM for `seconds`, or for good with none, or
    /// unmutes it; the DM list changes when Discord confirms it.
    pub async fn mute_private(
        &self,
        channel: &str,
        muted: bool,
        seconds: Option<u64>,
    ) -> Result<()> {
        self.change_notifications(PRIVATE, Some(channel), Change::Mute { muted, seconds })
            .await
    }

    /// Changes this account's notification settings for a server, or with
    /// `channel` for a channel or category in it, or with [`PRIVATE`] for a
    /// DM. Snapshots show it when Discord confirms it.
    pub async fn change_notifications(
        &self,
        guild: &str,
        channel: Option<&str>,
        change: Change,
    ) -> Result<()> {
        let body = change
            .body(channel)
            .ok_or_else(|| anyhow!("Only a server has that setting."))?;
        self.api.guild_settings(guild, &body).await
    }

    /// Changes this account's own settings in a joined thread.
    pub async fn change_thread_notifications(&self, thread: &str, change: Change) -> Result<()> {
        use crate::notifications::Level;
        let body = match change {
            Change::Mute { .. } => change.body(None).expect("mute fields"),
            Change::Level(level) => json!({"flags": match level {
                None => 0,
                Some(Level::All) => 2,
                Some(Level::Mentions) => 4,
                Some(Level::Nothing) => 8,
            }}),
            _ => anyhow::bail!("Only a server has that setting."),
        };
        self.api.thread_settings(thread, &body).await
    }

    /// Makes the same change to this account's notification settings for
    /// each server of `guilds`, in one request, as a rail folder's menu
    /// does; see [`crate::notifications::servers_body`]. Snapshots show it
    /// when Discord confirms it.
    pub async fn change_servers_notifications(
        &self,
        guilds: &[&str],
        change: Change,
    ) -> Result<()> {
        if guilds.is_empty() {
            return Ok(());
        }
        let body = crate::notifications::servers_body(guilds, change);
        self.api.guilds_settings(&body).await
    }

    /// Sets the `flags` of a server's channel's override, which pin it to
    /// the top of the channel list or unpin it, see
    /// [`crate::notifications::Override::pin_flags`], and add it to the
    /// list or remove it, see [`crate::notifications::Override::follow_flags`].
    /// Snapshots show it when Discord confirms it.
    pub async fn channel_flags(&self, guild: &str, channel: &str, flags: u64) -> Result<()> {
        let body = crate::notifications::flags_body(guild, channel, flags);
        self.api.guilds_settings(&body).await
    }

    /// Turns a server's Show All Channels on or off by setting its own
    /// `flags`, following the channels `follow` names with theirs; see
    /// [`crate::notifications::show_all_body`]. Snapshots show it when
    /// Discord confirms it.
    pub async fn show_all_channels(
        &self,
        guild: &str,
        flags: u64,
        follow: &[(String, u64)],
    ) -> Result<()> {
        let body = crate::notifications::show_all_body(flags, follow);
        self.api.guild_settings(guild, &body).await
    }

    /// Makes an invite to a server's channel; its code. See
    /// [`Api::create_invite`].
    pub async fn create_invite(
        &self,
        channel: &str,
        max_age: u32,
        max_uses: u32,
    ) -> Result<String> {
        self.api.create_invite(channel, max_age, max_uses).await
    }

    /// Invites `user` to a server as Discord's Invite to Server does: makes
    /// an invite to its `channel` that works once and sends its link in a
    /// message to their DM, which opening finds or starts. The DM's and the
    /// message's gateway events show both.
    pub async fn send_invite(&self, user: &str, channel: &str) -> Result<()> {
        let code = self.api.create_invite_once(channel).await?;
        let dm = self.dm_with(user).await?;
        self.send_invite_message(&dm, &format!("https://discord.gg/{code}"))
            .await
    }

    /// Invites `user` to a server with the vanity `code` as Discord's Invite
    /// to Server does: sends `https://discord.gg/{code}` in a message to
    /// their DM, which opening finds or starts, without making an invite.
    /// The DM's and the message's gateway events show both.
    pub async fn send_invite_link(&self, user: &str, code: &str) -> Result<()> {
        let dm = self.dm_with(user).await?;
        self.send_invite_message(&dm, &format!("https://discord.gg/{code}"))
            .await
    }

    /// Sends an invite's link in a message to `dm`, as Invite to Server does.
    async fn send_invite_message(&self, dm: &str, link: &str) -> Result<()> {
        let nonce = crate::message::nonce();
        let sent = self
            .api
            .send_from("context_menu", dm, link, &nonce, false)
            .await?;
        self.write_names().learn_message(None, &sent);
        Ok(())
    }

    /// What an invite shows before joining by it, by its code; see
    /// [`Api::resolve_invite`]. An invite that isn't to a server, which
    /// Yapfast doesn't join, is refused.
    pub async fn invite(&self, code: &str, typed: Option<&str>) -> Result<invite::Preview> {
        let invite = self.api.resolve_invite(code, typed).await?;
        invite::Preview::of(&invite).context(invite::NOT_A_SERVER)
    }

    /// Joins a server by the invite `preview` shows, as Discord's client
    /// does from `from`, showing each captcha Discord asks for first:
    /// `captcha` hears its page's address. The server's GUILD_CREATE
    /// follows, and a snapshot lists it.
    pub async fn join_invite(
        &self,
        preview: &invite::Preview,
        from: invite::JoinFrom,
        captcha: impl FnMut(&str),
    ) -> Result<invite::Joined> {
        let (reply, answer) = oneshot::channel();
        self.requests
            .send(Request::Session(reply))
            .map_err(|_| anyhow!("Discord isn't connected. Restart Yapfast and try again."))?;
        let session = answer
            .await
            .ok()
            .flatten()
            .context("Discord isn't connected yet. Try again in a moment.")?;
        let (api, session, context) = (&self.api, &session, &preview.context(from));
        let answer = crate::captcha::solving(
            |solved| async move {
                let solved = solved
                    .as_ref()
                    .map(|(captcha, solution)| (captcha, solution.as_str()));
                api.accept_invite(&preview.code, session, context, solved)
                    .await
            },
            captcha,
        )
        .await?;
        Ok(invite::Joined::of(&answer, preview))
    }

    /// A server's preview, by its id; see [`Api::guild_preview`].
    pub async fn guild_preview(&self, guild: &str) -> Result<guild::Preview> {
        let preview = self.api.guild_preview(guild).await?;
        guild::Preview::of(&preview).context("Discord didn't answer with a server.")
    }

    /// What a server's scheduled event shows from its link, and
    /// whether this account is interested in it; see
    /// [`Api::scheduled_event`].
    pub async fn scheduled_event(
        &self,
        guild: &str,
        event: &str,
    ) -> Result<scheduled_event::Preview> {
        let found = self.api.scheduled_event(guild, event).await?;
        let own = self.api.own_scheduled_events(guild).await?;
        let interested = scheduled_event::interested_in(&own, event);
        scheduled_event::Preview::of(&found, interested)
            .context("This event is not in that server.")
    }

    /// Marks this account interested in a server's scheduled event, or
    /// no longer interested in it.
    pub async fn set_event_interest(
        &self,
        guild: &str,
        event: &str,
        interested: bool,
    ) -> Result<()> {
        self.api
            .set_scheduled_event_interest(guild, event, interested)
            .await
    }

    /// What a gift shows before it is redeemed, by its code; see
    /// [`Api::gift_code`]. An answer without a gift code is refused.
    pub async fn gift(&self, code: &str) -> Result<gift::Preview> {
        let gift = self.api.gift_code(code).await?;
        gift::Preview::of(&gift).context("Discord didn't answer with a gift.")
    }

    /// Redeems the gift with this code for this account; `channel` is
    /// where its link was opened, when it was a channel. Discord sends
    /// the entitlement it grants over the gateway.
    pub async fn redeem_gift(&self, code: &str, channel: Option<&str>) -> Result<()> {
        self.api.redeem_gift_code(code, channel).await.map(drop)
    }

    /// The quests on offer and those claimed, as Quest Home lists them. A
    /// list of claimed quests that doesn't come leaves it empty: the ones on
    /// offer are what the page is for.
    pub async fn quests(&self) -> Result<(Vec<crate::quests::Quest>, Vec<crate::quests::Quest>)> {
        let now = i64::try_from(now_ms() / 1000).unwrap_or_default();
        let offered = crate::quests::parse(&self.api.quests().await?, now);
        let claimed = match self.api.claimed_quests().await {
            Ok(value) => crate::quests::parse_claimed(&value),
            Err(error) => {
                tracing::debug!(%error, "could not list the claimed quests");
                Vec::new()
            }
        };
        Ok((offered, claimed))
    }

    /// Accepts the quest `id`; see [`Api::enroll_quest`].
    pub async fn enroll_quest(&self, id: &str) -> Result<()> {
        self.api.enroll_quest(id).await.map(drop)
    }

    /// Tells Discord how far into the video of the quest `id` the account
    /// has watched, and gives where that leaves the quest: its status, and
    /// the seconds counted so far, out of `target`.
    pub async fn quest_video_progress(
        &self,
        id: &str,
        seconds: u64,
        target: u64,
    ) -> Result<(crate::quests::Status, u64)> {
        // The video may run a moment past what the quest asks.
        let seconds = if target > 0 {
            seconds.min(target)
        } else {
            seconds
        };
        let answer = self.api.quest_video_progress(id, seconds).await?;
        Ok(crate::quests::standing(&answer, target))
    }

    /// Claims the reward of the quest `id`, showing each captcha Discord
    /// asks for first: `captcha` hears its page's address. Discord may
    /// answer with the errors that kept the reward from being given.
    pub async fn claim_quest(&self, id: &str, captcha: impl FnMut(&str)) -> Result<()> {
        let api = &self.api;
        let answer = crate::captcha::solving(
            |solved| async move {
                let solved = solved
                    .as_ref()
                    .map(|(captcha, solution)| (captcha, solution.as_str()));
                api.claim_quest(id, solved).await
            },
            captcha,
        )
        .await?;
        match crate::quests::claim_error(&answer) {
            Some(error) => Err(anyhow!(error)),
            None => Ok(()),
        }
    }

    /// The Shop's categories, and this account's Orbs when Discord says
    /// them: the Shop shows without the balance.
    pub async fn shop(&self) -> Result<(Vec<crate::shop::Category>, Option<u64>)> {
        // Both at once: the balance is small, the categories are most of
        // the wait.
        let (categories, orbs) =
            tokio::join!(self.api.collectibles_categories(), self.api.orbs_balance());
        let categories = crate::shop::parse(&categories?);
        let orbs = match orbs {
            Ok(value) => crate::shop::orbs(&value),
            Err(error) => {
                tracing::debug!(%error, "could not read the Orbs balance");
                None
            }
        };
        Ok((categories, orbs))
    }

    /// Buys the Shop product with this SKU with Orbs; see
    /// [`Api::buy_with_orbs`].
    pub async fn buy_with_orbs(&self, sku: &str) -> Result<()> {
        self.api.buy_with_orbs(sku).await.map(drop)
    }

    /// The accounts on other services linked to this one, and the
    /// applications it authorized, as Settings' Connected Apps lists them.
    pub async fn connected_apps(
        &self,
    ) -> Result<(
        Vec<crate::connected_apps::Connection>,
        Vec<crate::connected_apps::Authorization>,
    )> {
        let (connections, tokens) =
            tokio::try_join!(self.api.connections(), self.api.oauth_tokens())?;
        Ok((
            crate::connected_apps::connections(&connections),
            crate::connected_apps::authorizations(&tokens),
        ))
    }

    /// Shows the linked account on this account's profile or not, or what
    /// it does as its status or not; returns the account as Discord now has
    /// it.
    pub async fn set_connection(
        &self,
        kind: &str,
        id: &str,
        on_profile: Option<bool>,
        show_activity: Option<bool>,
    ) -> Result<crate::connected_apps::Connection> {
        let mut body = serde_json::Map::new();
        if let Some(on) = on_profile {
            // A boolean, as Discord's client sends it.
            body.insert("visibility".into(), Value::from(on));
        }
        if let Some(on) = show_activity {
            body.insert("show_activity".into(), Value::from(on));
        }
        let answer = self
            .api
            .modify_connection(kind, id, &Value::Object(body))
            .await?;
        crate::connected_apps::Connection::parse(&answer)
            .context("Discord's answer had no connection")
    }

    /// Unlinks the account `id` of `kind`.
    pub async fn remove_connection(&self, kind: &str, id: &str) -> Result<()> {
        self.api.remove_connection(kind, id).await
    }

    /// Where to sign in to link an account of `kind`.
    pub async fn authorize_connection(&self, kind: &str) -> Result<String> {
        self.api.authorize_connection(kind).await
    }

    /// Takes back the application authorization `id`.
    pub async fn deauthorize(&self, id: &str) -> Result<()> {
        self.api.revoke_oauth_token(id).await
    }

    /// A server's onboarding prompts and options.
    pub async fn guild_onboarding(&self, guild: &str) -> Result<crate::onboarding::Onboarding> {
        let answer = self.api.guild_onboarding(guild).await?;
        Ok(crate::onboarding::Onboarding::parse(&answer))
    }

    /// Submits this account's onboarding answers for `guild`.
    pub async fn submit_onboarding(
        &self,
        guild: &str,
        responses: &[String],
        prompts_seen: &std::collections::HashMap<String, u64>,
        responses_seen: &std::collections::HashMap<String, u64>,
        update: bool,
    ) -> Result<()> {
        let body = crate::onboarding::responses_body(responses, prompts_seen, responses_seen);
        self.api.submit_onboarding(guild, update, &body).await
    }

    /// A server's membership verification form (rules / questions).
    pub async fn member_verification(
        &self,
        guild: &str,
    ) -> Result<crate::onboarding::VerificationForm> {
        let answer = self.api.member_verification(guild).await?;
        Ok(crate::onboarding::VerificationForm::parse(&answer))
    }

    /// Submits this account's completed membership verification form for `guild`.
    pub async fn submit_member_verification(
        &self,
        guild: &str,
        version: Option<&str>,
        fields: &[crate::onboarding::VerificationField],
    ) -> Result<()> {
        let body = crate::onboarding::verification_body(version, fields);
        self.api.submit_member_verification(guild, &body).await
    }

    /// What authorizing the application `request` names would do; see
    /// [`Api::oauth_preview`].
    pub async fn oauth_preview(&self, request: &oauth::Request) -> Result<oauth::Preview> {
        let answer = self.api.oauth_preview(&request.preview_query()).await?;
        oauth::Preview::of(&answer, request).context("Discord doesn't know that application.")
    }

    /// Authorizes the application `request` names, in the server
    /// `guild` when it installs to one; the address Discord sends the
    /// person to next.
    pub async fn authorize_oauth(
        &self,
        request: &oauth::Request,
        guild: Option<&str>,
    ) -> Result<String> {
        let answer = self
            .api
            .authorize_oauth(
                &request.authorize_query(),
                request.user_install,
                guild,
                request.permissions,
            )
            .await?;
        // Discord's client reads `location`; docs.discord.food names it
        // `url`.
        answer["location"]
            .as_str()
            .or_else(|| answer["url"].as_str())
            .map(str::to_owned)
            .context("Discord authorized it without saying where to go next.")
    }

    /// A channel's name, topic, slowmode in seconds and whether it's
    /// age-restricted, as its dialog edits them.
    pub async fn channel_settings(&self, channel: &str) -> Result<ChannelSettings> {
        let channel = self.api.channel(channel).await?;
        Ok(ChannelSettings::of(&channel))
    }

    /// Makes a channel of `kind`, `0` for text, `2` for voice or `4` for a
    /// category, in a server, in the category `parent`, or copying the
    /// permissions, topic, slowmode, age restriction and voice settings of
    /// `copy_of`, as Discord's Duplicate Channel does; its id. Snapshots
    /// show it once its CHANNEL_CREATE comes.
    pub async fn create_channel(
        &self,
        guild: &str,
        kind: u8,
        parent: Option<&str>,
        copy_of: Option<&str>,
        settings: &ChannelSettings,
    ) -> Result<String> {
        let mut body = json!({"name": settings.name, "type": kind, "permission_overwrites": []});
        if let Some(source) = copy_of {
            let source = self.api.channel(source).await?;
            for key in [
                "type",
                "permission_overwrites",
                "parent_id",
                "topic",
                "nsfw",
                "rate_limit_per_user",
                "bitrate",
                "user_limit",
                "rtc_region",
            ] {
                if !source[key].is_null() {
                    body[key] = source[key].clone();
                }
            }
        } else if kind == 0 {
            body["topic"] = json!(Some(settings.topic.as_str()).filter(|topic| !topic.is_empty()));
            body["rate_limit_per_user"] = json!(settings.slowmode);
            body["nsfw"] = json!(settings.nsfw);
        }
        if let Some(parent) = parent.filter(|_| copy_of.is_none()) {
            body["parent_id"] = json!(parent);
        }
        let made = self.api.create_channel(guild, &body).await?;
        made["id"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| anyhow!("Discord made no channel."))
    }

    /// The voice regions on offer, by name: a server's for its channels'
    /// Region Override, which leaves out deprecated and hidden ones, or all
    /// for a call's Region, as Discord's client lists them.
    pub async fn voice_regions(&self, guild: Option<&str>) -> Result<Vec<VoiceRegion>> {
        let mut regions: Vec<VoiceRegion> =
            serde_json::from_value(self.api.voice_regions(guild).await?)?;
        if guild.is_some() {
            regions.retain(|region| !region.deprecated && !region.hidden);
        }
        regions.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(regions)
    }

    /// Edits a thread, which Discord syncs with THREAD_UPDATE.
    pub async fn edit_thread(&self, channel: &str, body: &serde_json::Value) -> Result<()> {
        self.api.edit_channel(channel, body).await
    }

    /// Renames a channel or category, and for a text channel sets its
    /// topic, slowmode and age restriction. Sends the region only when changed.
    pub async fn edit_channel(
        &self,
        channel: &str,
        text: bool,
        settings: &ChannelSettings,
        change_region: bool,
    ) -> Result<()> {
        let mut body = json!({"name": settings.name});
        if text {
            body["topic"] = json!(settings.topic);
            body["rate_limit_per_user"] = json!(settings.slowmode);
            body["nsfw"] = json!(settings.nsfw);
        }
        if change_region {
            body["rtc_region"] = json!(settings.rtc_region);
        }
        self.api.edit_channel(channel, &body).await
    }

    /// Moves a server's channels and categories, as dragging them in the
    /// channel list does, locking the permissions of the channel `lock`
    /// names to its new category's. The list shows them moved at once,
    /// and as they were again if Discord refuses.
    pub async fn move_channels(
        &self,
        guild: &str,
        placements: Vec<ready::Placement>,
        lock: Option<&str>,
    ) -> Result<()> {
        let body: Vec<Value> = placements
            .iter()
            .map(|placement| {
                let mut entry = json!({"id": placement.id, "position": placement.position});
                if let Some(parent) = &placement.parent {
                    entry["parent_id"] = json!(parent);
                }
                if lock == Some(placement.id.as_str()) {
                    entry["lock_permissions"] = json!(true);
                }
                entry
            })
            .collect();
        let (reply, was) = oneshot::channel();
        let _ = self.requests.send(Request::Place {
            guild: guild.into(),
            placements,
            reply: Some(reply),
        });
        let result = self.api.move_channels(guild, &Value::Array(body)).await;
        if result.is_err()
            && let Ok(placements) = was.await
        {
            let _ = self.requests.send(Request::Place {
                guild: guild.into(),
                placements,
                reply: None,
            });
        }
        result
    }

    /// Deletes a server's channel or category for good.
    pub async fn delete_channel(&self, channel: &str) -> Result<()> {
        self.api.delete_channel(channel).await
    }

    /// Sets these overwrites on a channel or category, one request each,
    /// one after another, as Channel Permissions saves them; the first
    /// Discord refuses stops the rest.
    pub async fn put_overwrites(
        &self,
        channel: &str,
        overwrites: &[ready::Overwrite],
    ) -> Result<()> {
        for overwrite in overwrites {
            self.api
                .put_overwrite(channel, &overwrite.id, &overwrite_body(overwrite))
                .await?;
        }
        Ok(())
    }

    /// Takes a role's or member's overwrite off a channel or category.
    pub async fn delete_overwrite(&self, channel: &str, id: &str) -> Result<()> {
        self.api.delete_overwrite(channel, id).await
    }

    /// Gives a channel exactly these overwrites, its category's, as Sync
    /// Now does.
    pub async fn sync_overwrites(
        &self,
        channel: &str,
        overwrites: &[ready::Overwrite],
    ) -> Result<()> {
        let overwrites: Vec<Value> = overwrites.iter().map(overwrite_body).collect();
        self.api
            .edit_channel(channel, &json!({"permission_overwrites": overwrites}))
            .await
    }

    /// Learns of a thread of a server, by id, to open in place of the
    /// channel on screen, or `beside` it: snapshots list it while it's on
    /// screen, as Discord tells a user account only of the threads it
    /// joined. One the server's snapshot or an open list of threads has
    /// opens from that; Yapfast asks Discord for the rest.
    /// `listed` is what [`Self::listed_thread`] gave for it.
    pub async fn open_thread(
        &self,
        guild: &str,
        thread: &str,
        listed: Option<Value>,
        beside: bool,
    ) -> Result<()> {
        let known = self
            .snapshots
            .borrow()
            .servers
            .iter()
            .find(|server| server.id == guild)
            .is_some_and(|server| server.threads.iter().any(|known| known.id == thread));
        let value = match (known, listed) {
            (true, _) => None,
            (false, Some(value)) => Some(value),
            (false, None) => Some(self.api.channel(thread).await?),
        };
        if let Some(value) = &value
            && (!ready::is_thread(value) || value["guild_id"] != guild)
        {
            bail!("That isn't a thread of this server.");
        }
        let _ = self.requests.send(Request::OpenThread {
            guild: guild.into(),
            id: thread.into(),
            thread: value,
            beside,
        });
        Ok(())
    }

    /// A page of a server channel's threads, as its list of threads shows
    /// them: the archived ones, [`api::THREAD_PAGE`] from the `offset`th,
    /// those with the newest messages first; or with a `name`, the active
    /// and archived ones Discord finds by it. In a forum, `tags` keeps the
    /// posts with some of them, or all with `match_all`. Their owners' names
    /// are learnt, waiting a while for them. Discord indexes a channel the
    /// first time it's searched, and asks to be asked again until it has.
    pub async fn threads(
        &self,
        guild: &str,
        channel: &str,
        name: Option<&str>,
        tags: &[String],
        match_all: bool,
        offset: u32,
    ) -> Result<ThreadPage> {
        let mut waited = Duration::ZERO;
        loop {
            let answer = self
                .api
                .search_threads(channel, name, tags, match_all, offset)
                .await?;
            if let Some(found) = answer["threads"].as_array() {
                return Ok(self.thread_page(guild, &answer, found).await);
            }
            if answer["code"].as_u64() != Some(INDEX_NOT_READY) {
                bail!("could not understand Discord's answer");
            }
            let Some(wait) = index_wait(&answer, &mut waited) else {
                break;
            };
            tokio::time::sleep(wait).await;
        }
        Err(anyhow!(
            "Discord is still getting these threads ready to search. Try again in a moment."
        ))
    }

    async fn thread_page(&self, guild: &str, answer: &Value, found: &[Value]) -> ThreadPage {
        let threads = self.listed_page(guild, answer, found);
        // A forum's posts come with their first messages.
        let forum = {
            let snapshot = self.snapshots.borrow();
            let parent = threads.first().and_then(|thread| thread.parent.as_deref());
            snapshot
                .servers
                .iter()
                .find(|server| server.id == guild)
                .and_then(|server| server.channel(parent?))
                .is_some_and(|parent| parent.forum.is_some())
        };
        let starters = match forum {
            true => {
                let first = answer["first_messages"].as_array();
                let posts = threads.iter().map(|thread| {
                    let message = first
                        .into_iter()
                        .flatten()
                        .find(|message| message["channel_id"].as_str() == Some(thread.id.as_str()));
                    (thread.id.as_str(), message)
                });
                self.starters(guild, posts)
            }
            false => vec![],
        };
        let people = threads
            .iter()
            .filter_map(|thread| thread.thread.as_ref()?.owner.as_deref())
            .chain(
                starters
                    .iter()
                    .filter_map(|(_, starter)| Some(starter.as_ref()?.author.as_str())),
            );
        self.ask_members(guild, people).await;
        ThreadPage {
            threads,
            more: answer["has_more"].as_bool().unwrap_or(false),
            starters,
        }
    }

    /// The first messages of a forum's posts, by id, at most
    /// [`api::POSTS_PER_ASK`] of them, as their cards show them; the names
    /// of those who wrote them come first, if they come soon.
    pub async fn posts(&self, guild: &str, forum: &str, posts: &[&str]) -> Result<Starters> {
        let posts = &posts[..posts.len().min(api::POSTS_PER_ASK)];
        let answer = self.api.post_data(forum, posts).await?;
        let Some(found) = answer["threads"].as_object() else {
            bail!("could not understand Discord's answer");
        };
        {
            let mut names = self.write_names();
            for data in found.values() {
                if data["owner"].is_object() {
                    names.learn_member(guild, &data["owner"]);
                }
            }
        }
        let starters = self.starters(
            guild,
            posts.iter().map(|post| {
                let message =
                    Some(&found[*post]["first_message"]).filter(|first| first.is_object());
                (*post, message)
            }),
        );
        let authors = starters
            .iter()
            .filter_map(|(_, starter)| Some(starter.as_ref()?.author.as_str()));
        self.ask_members(guild, authors).await;
        Ok(starters)
    }

    /// Posts' first messages as their cards show them, learning their
    /// authors' names.
    fn starters<'a>(
        &self,
        guild: &str,
        posts: impl Iterator<Item = (&'a str, Option<&'a Value>)>,
    ) -> Starters {
        let mut names = self.write_names();
        posts
            .map(|(post, message)| {
                let starter = message.and_then(|message| {
                    names.learn_message(Some(guild), message);
                    forum::Starter::of(message)
                });
                (post.to_owned(), starter)
            })
            .collect()
    }

    /// The Activity panel's feed, asked from where the last answer left off.
    pub async fn activity_feed(&self) -> Result<activity_feed::Feed> {
        let token = self.lock_feed_place().token.clone();
        let value = self.api.activity_feed(token.as_deref()).await?;
        let feed = activity_feed::parse(&value);
        *self.lock_feed_place() = FeedPlace {
            token: feed.refresh_token.clone(),
            stale_after_ms: feed.stale_after_ms,
        };
        Ok(feed)
    }

    /// How long to wait before asking again once Discord says the feed went
    /// stale: as it says then, else as the feed said.
    pub fn activity_feed_stale_wait(&self, refresh_after_ms: Option<u64>) -> Duration {
        Duration::from_millis(
            refresh_after_ms
                .or(self.lock_feed_place().stale_after_ms)
                .unwrap_or(0),
        )
    }

    /// Who of `users` a channel's Activity panel may show, with the name and
    /// picture it shows them by: those in its server who can see it, as
    /// Discord's client filters its feed. None for a server that doesn't
    /// show the panel.
    pub async fn activity_people(
        &self,
        guild: &str,
        channel: &str,
        users: &[Arc<str>],
    ) -> Vec<activity_feed::Person> {
        let shown = {
            let snapshot = self.snapshots.borrow();
            snapshot
                .servers
                .iter()
                .find(|server| server.id == guild)
                .is_some_and(|server| {
                    activity_feed::shown_in(server.activity_feed, server.member_count)
                })
        };
        if !shown {
            return Vec::new();
        }
        self.ask_members(guild, users.iter().map(|user| &**user))
            .await;
        let snapshot = self.snapshots.borrow().clone();
        let Some(server) = snapshot.servers.iter().find(|server| server.id == guild) else {
            return Vec::new();
        };
        let Some(open) = server
            .text_channels
            .iter()
            .chain(&server.voice_channels)
            .find(|found| found.id == channel)
        else {
            return Vec::new();
        };
        let names = self.read_names();
        users
            .iter()
            .filter(|user| names.knows_member(guild, user))
            .filter(|user| {
                server.channel_permissions(open, user, names.roles(guild, user))
                    & ready::permission::VIEW_CHANNEL
                    != 0
            })
            .filter_map(|user| {
                Some(activity_feed::Person {
                    id: user.clone(),
                    name: names.name(guild, user)?.into(),
                    avatar: names.avatar(Some(guild), user).into(),
                })
            })
            .collect()
    }

    /// Learns the names of these members of a server, asking the gateway
    /// for those Yapfast doesn't know yet.
    pub async fn learn_members(&self, guild: &str, users: &[String]) {
        self.ask_members(guild, users.iter().map(String::as_str))
            .await;
    }

    /// Asks Discord for the server profiles of those of `people` Yapfast
    /// doesn't know there, waiting a while for them.
    async fn ask_members<'a>(&self, guild: &str, people: impl Iterator<Item = &'a str>) {
        let unknown: HashSet<String> = {
            let names = self.read_names();
            people
                .filter(|person| !names.knows_member(guild, person))
                .map(str::to_owned)
                .collect()
        };
        if unknown.is_empty() {
            return;
        }
        let (reply, arrived) = oneshot::channel();
        let _ = self.requests.send(Request::Members {
            guild: guild.into(),
            users: unknown.into_iter().collect(),
            reply: Some(reply),
        });
        let _ = tokio::time::timeout(SEARCH_TIMEOUT, arrived).await;
    }

    /// The threads of a page Discord gave, this account's thread members
    /// in them and its access set, without those it may not see; kept to
    /// open from while the list is open.
    fn listed_page(&self, guild: &str, answer: &Value, found: &[Value]) -> Vec<ready::Channel> {
        let snapshot = self.snapshots.borrow().clone();
        let server = snapshot.servers.iter().find(|server| server.id == guild);
        let me = snapshot.user_id.as_deref().unwrap_or_default();
        let members = answer["members"].as_array();
        let mut threads = Vec::with_capacity(found.len());
        let mut listed = self.lock_listed();
        for value in found {
            let Some(mut thread) = ready::parse_thread(value) else {
                continue;
            };
            if let Some(member) = members
                .into_iter()
                .flatten()
                .find(|member| member["id"].as_str() == Some(thread.id.as_str()))
                && let Some(details) = thread.thread.as_deref_mut()
            {
                details.join(member);
            }
            if let Some(server) = server
                && server.access(&thread, me, &server.marks.roles) == ready::Access::Hidden
            {
                continue;
            }
            listed.insert(thread.id.clone(), value.clone());
            threads.push(thread);
        }
        threads
    }

    /// Starts a thread in a server's text or announcement channel, from
    /// one of its messages or from none, as Discord's client does: a
    /// private one, an announcement thread in an announcement channel, else
    /// a public one, archiving after the channel's default quiet, or three
    /// days. `location` is where in the client it started, such as
    /// "Message". Returns the thread's id; it lists once Discord's
    /// THREAD_CREATE and THREAD_MEMBERS_UPDATE come.
    pub async fn start_thread(
        &self,
        guild: &str,
        channel: &str,
        message: Option<&str>,
        name: &str,
        private: bool,
        location: &str,
    ) -> Result<String> {
        let (announcement, archive_after) = {
            let snapshot = self.snapshots.borrow();
            let parent = snapshot
                .servers
                .iter()
                .find(|server| server.id == guild)
                .and_then(|server| server.channel(channel))
                .ok_or_else(|| anyhow!("Yapfast doesn't know that channel."))?;
            (parent.announcement, parent.archive_after)
        };
        let kind = match (private, announcement) {
            (true, false) => ready::PRIVATE_THREAD,
            (true, true) => bail!("An announcement channel has no private threads."),
            (false, true) => ready::ANNOUNCEMENT_THREAD,
            (false, false) => ready::PUBLIC_THREAD,
        };
        let body = json!({
            "name": name,
            "type": kind,
            "auto_archive_duration": match archive_after {
                0 => DEFAULT_ARCHIVE,
                minutes => minutes,
            },
            "location": location,
        });
        let thread = self.api.create_thread(channel, message, &body).await?;
        thread["id"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| anyhow!("could not understand Discord's answer"))
    }

    /// A thread an open list of threads found, by id, as Discord gave it,
    /// to open with [`Self::open_thread`]; ask before the list closes.
    pub fn listed_thread(&self, thread: &str) -> Option<Value> {
        self.lock_listed().get(thread).cloned()
    }

    /// Forgets the threads a list of threads found, as it closes.
    pub fn forget_listed_threads(&self) {
        let mut listed = self.lock_listed();
        listed.clear();
        listed.shrink_to_fit();
    }

    fn lock_listed(&self) -> std::sync::MutexGuard<'_, HashMap<String, Value>> {
        self.listed_threads
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Shows a thread of a server beside the channel on screen, or with
    /// none, stops; snapshots list it meanwhile.
    pub fn beside(&self, guild: &str, thread: Option<&str>) {
        let _ = self.requests.send(Request::Beside {
            guild: guild.into(),
            thread: thread.map(str::to_owned),
        });
    }

    /// Joins a thread, or leaves it with `join` false; `location` is the
    /// menu it was chosen from, as Discord's client names it, such as
    /// "Context Menu". Snapshots show it once Discord's
    /// THREAD_MEMBERS_UPDATE comes; one left stays open, as in Discord's
    /// client.
    pub async fn join_thread(&self, thread: &str, join: bool, location: &str) -> Result<()> {
        self.api.thread_member(thread, join, location).await
    }

    /// Leaves a server this account doesn't own. Snapshots drop it once its
    /// GUILD_DELETE comes.
    pub async fn leave_server(&self, guild: &str) -> Result<()> {
        self.api.leave_guild(guild).await
    }

    /// Leaves a group DM, `silent`ly or not; see [`Api::leave_group`].
    /// Snapshots drop it once its CHANNEL_DELETE comes.
    pub async fn leave_group(&self, channel: &str, silent: bool) -> Result<()> {
        self.api.leave_group(channel, silent).await
    }

    /// Changes the voice server region of an active private call.
    pub async fn set_call_region(&self, channel: &str, region: &str) -> Result<()> {
        self.api.set_call_region(channel, region).await
    }

    /// Declines a call ringing this account; the call goes on without it.
    pub async fn decline(&self, channel: &str) -> Result<()> {
        let me = self.snapshots.borrow().user_id.clone().unwrap_or_default();
        self.api.stop_ringing(channel, &me).await
    }

    /// Uploads the preview Discord shows of this account's live stream: a
    /// JPEG as a data URI.
    pub async fn stream_preview(&self, stream_key: &str, thumbnail: &str) -> Result<()> {
        self.api.stream_preview(stream_key, thumbnail).await
    }

    /// Downloads a file from Discord's CDN, or a picture kept on disk.
    pub async fn download(&self, url: &str, limit: usize) -> Result<Vec<u8>> {
        self.fetch(url, limit, true).await
    }

    /// Downloads a file as [`Self::download`] does, without waiting behind
    /// the pictures downloading: one someone opened, saved or copied, or
    /// one whose caller keeps turns of its own, as avatars and icons do.
    pub async fn download_now(&self, url: &str, limit: usize) -> Result<Vec<u8>> {
        self.fetch(url, limit, false).await
    }

    async fn fetch(&self, url: &str, limit: usize, queued: bool) -> Result<Vec<u8>> {
        // An activity names a game's icon by the game until Discord says
        // which picture it is.
        let icon;
        let url = match activity::icon_application(url) {
            Some(application) => {
                icon = self
                    .application_icon(application)
                    .await?
                    .context("the application has no icon")?;
                icon.as_str()
            }
            None => url,
        };
        if let Some(kept) = cache::picture(url).await.filter(|kept| kept.len() <= limit) {
            return Ok(kept);
        }
        tracing::trace!(queued, limit_bytes = limit, "downloading picture");
        let data = if queued {
            self.api.download(url, limit).await?
        } else {
            self.api.download_now(url, limit).await?
        };
        cache::keep_picture(url, data)
            .await
            .context("the picture was lost while it was kept")
    }

    /// The address of an application's icon, asked of Discord once.
    async fn application_icon(&self, application: &str) -> Result<Option<String>> {
        let lock = || {
            self.application_icons
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
        };
        if let Some(known) = lock().get(application) {
            return Ok(known.clone());
        }
        let found = self.api.public_applications(&[application]).await?;
        let icon = found
            .as_array()
            .into_iter()
            .flatten()
            .find(|found| found["id"] == application)
            .and_then(activity::icon_url);
        lock().insert(application.to_owned(), icon.clone());
        Ok(icon)
    }

    /// Stream to a sibling file so a failed or cancelled save leaves the
    /// chosen destination untouched, including when replacing an older copy.
    pub async fn save_attachment(&self, url: &str, path: &Path, limit: u64) -> Result<()> {
        let folder = path.parent().unwrap_or(Path::new("."));
        let mut file = tempfile::NamedTempFile::new_in(folder)?;
        self.download_into(url, file.as_file_mut(), limit).await?;
        file.persist(path).map_err(|error| error.error)?;
        Ok(())
    }

    /// Downloads a file from Discord's CDN into `file` as it arrives,
    /// returning its size, as a GIF favourite's is kept.
    pub async fn download_into(
        &self,
        url: &str,
        file: &mut std::fs::File,
        limit: u64,
    ) -> Result<u64> {
        self.api.download_into(url, file, limit).await
    }

    /// Asks Discord's CDN for a file's bytes from `from`, up to `to`, as
    /// [`Api::download_part`] does; a video plays while it downloads.
    pub async fn download_part(
        &self,
        url: &str,
        from: u64,
        to: Option<u64>,
        limit: u64,
    ) -> Result<
        api::FilePart<
            impl futures_util::Stream<Item = Result<impl std::ops::Deref<Target = [u8]> + Send + use<>>>
            + Send
            + Unpin
            + use<>,
        >,
    > {
        self.api.download_part(url, from, to, limit).await
    }

    /// Changes whenever a name, avatar or role that messages show changes.
    pub fn names_version(&self) -> u64 {
        self.read_names().version()
    }

    /// A user's name in a server: their nickname, display name or username.
    pub fn name(&self, guild: &str, user: &str) -> Option<String> {
        self.read_names().name(guild, user).map(str::to_owned)
    }

    /// The name and avatar shown together on a post or its reply quote.
    /// A webhook supplies both with the message, even when its ID is known.
    pub fn author(
        &self,
        guild: Option<&str>,
        id: &str,
        name: &str,
        webhook: Option<&message::Webhook>,
    ) -> (String, String) {
        if let Some(webhook) = webhook {
            return (name.to_owned(), webhook.avatar(id));
        }
        let names = self.read_names();
        (
            names
                .name(guild.unwrap_or(PRIVATE), id)
                .unwrap_or(name)
                .to_owned(),
            names.avatar(guild.and_then(server), id),
        )
    }

    pub fn message_author(&self, guild: Option<&str>, message: &Message) -> (String, String) {
        self.author(
            guild,
            &message.author_id,
            &message.author,
            message.webhook.as_deref(),
        )
    }

    /// Where a user is signed in, as the last presence Discord sent about
    /// them said.
    pub fn platforms(&self, user: &str) -> Option<crate::message::Platforms> {
        self.read_names().platforms(user)
    }

    /// A user's username, such as `ann`.
    pub fn username(&self, user: &str) -> Option<String> {
        self.read_names().username(user).map(str::to_owned)
    }

    /// The address of a user's avatar, in a server or in DMs.
    pub fn avatar(&self, guild: Option<&str>, user: &str) -> String {
        self.read_names().avatar(guild.and_then(server), user)
    }

    /// When a user joined a server, in Unix milliseconds, if Discord has said.
    pub fn joined_at(&self, guild: &str, user: &str) -> Option<u64> {
        self.read_names().joined_at(guild, user)
    }

    /// When a member's timeout ends, in Unix milliseconds, if they're timed
    /// out as far as Yapfast knows; it may have ended already.
    pub fn timed_out_until(&self, guild: &str, user: &str) -> Option<u64> {
        self.read_names().timed_out_until(guild, user)
    }

    /// The server tag a user wears beside their name, if they do.
    pub fn server_tag(&self, user: &str) -> Option<crate::message::Tag> {
        self.read_names().server_tag(user).cloned()
    }

    /// The address of the decoration a user wears around their avatar, in a
    /// server or in DMs.
    pub fn decoration(&self, guild: Option<&str>, user: &str) -> Option<Arc<str>> {
        self.read_names().decoration(guild.and_then(server), user)
    }

    /// The nameplate a user equips, in a server or in DMs.
    pub fn nameplate(
        &self,
        guild: Option<&str>,
        user: &str,
    ) -> Option<crate::collectibles::Nameplate> {
        self.read_names().nameplate(guild.and_then(server), user)
    }

    /// The display name style a user draws their name with, in a server or
    /// in DMs.
    pub fn style(&self, guild: Option<&str>, user: &str) -> Option<crate::collectibles::Style> {
        self.read_names().style(guild.and_then(server), user)
    }

    /// A member's roles in a server by id, as far as they're known, shared
    /// with what learned them.
    pub fn roles(&self, guild: &str, user: &str) -> Arc<[String]> {
        self.read_names()
            .shared_roles(guild, user)
            .unwrap_or_default()
    }

    /// The ids of up to ten server members whose names start with `query`, whose
    /// names, avatars and roles are known once it answers.
    pub async fn search_members(&self, guild: &str, query: &str) -> Result<Vec<String>> {
        let (reply, found) = oneshot::channel();
        self.requests
            .send(Request::Search {
                guild: guild.into(),
                query: query.into(),
                reply,
            })
            .map_err(|_| anyhow!("Discord is offline."))?;
        tokio::time::timeout(SEARCH_TIMEOUT, found)
            .await
            .map_err(|_| anyhow!("Discord didn't answer the search."))?
            .map_err(|_| anyhow!("Discord disconnected during the search."))
    }

    /// Opens the DM with `user`, or finds the one already open; returns its channel
    /// id. The DM list has it once Discord's CHANNEL_CREATE arrives.
    pub async fn open_dm(&self, user: &str) -> Result<String> {
        self.dm_with(user).await
    }

    /// The DM with `user`: the one already listed, or one Discord opens,
    /// which may be new. Discord limits how many new DMs with people (not
    /// bots) an account starts, and flags one that starts many as a spammer.
    async fn dm_with(&self, user: &str) -> Result<String> {
        let listed = self
            .snapshots
            .borrow()
            .conversations
            .iter()
            .find(|conversation| {
                !conversation.group && conversation.person.as_deref() == Some(user)
            })
            .map(|conversation| conversation.id.clone());
        if let Some(dm) = listed {
            return Ok(dm);
        }
        let person = !self.read_names().is_bot(user);
        if person && let Some(wait) = self.lock_new_dms().full(Instant::now()) {
            bail!(
                "You started {NEW_DMS} new DMs in the last few minutes, and Discord treats more as spam. Try again in {} min.",
                wait.as_secs().div_ceil(60)
            );
        }
        let dm = self.api.open_dm(user).await?;
        if person {
            self.lock_new_dms().push(Instant::now());
        }
        Ok(dm)
    }

    fn lock_new_dms(&self) -> std::sync::MutexGuard<'_, limits::Window> {
        self.new_dms
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// People to start a DM with whose names start with `query`, friends first; with
    /// an empty query, the friends alone.
    pub fn find_people(&self, query: &str) -> Vec<Person> {
        let snapshot = self.snapshots.borrow().clone();
        find_people(&snapshot, &self.read_names(), query)
    }

    /// The RGB colour of a member's name in a server: their highest coloured
    /// role's, once their roles are known.
    /// Someone's presence in server `guild`, as Discord's client asks for
    /// it when it opens their profile there: the member list has it only for
    /// the rows it has loaded, so a card opened from a message had no
    /// status. Asked over the gateway with the member (Request Guild
    /// Members with `presences`), waiting a while; none in a DM, or when
    /// Discord doesn't say.
    pub async fn member_presence(&self, guild: &str, user: &str) -> Option<MemberPresence> {
        let guild = server(guild)?;
        let (reply, answer) = oneshot::channel();
        let _ = self.requests.send(Request::Presence {
            guild: guild.into(),
            user: user.into(),
            reply,
        });
        let presence = tokio::time::timeout(SEARCH_TIMEOUT, answer)
            .await
            .ok()?
            .ok()??;
        Some(MemberPresence {
            presence: Presence::parse(&presence),
            activity: crate::member_list::activity(&presence["activities"]),
            activities: crate::activity::activities(&presence["activities"]),
        })
    }

    pub fn color(&self, server: &Server, user: &str) -> Option<u32> {
        server.color(self.read_names().roles(&server.id, user))
    }

    /// Where a member's name's gradient ends in a server, when their
    /// highest coloured role's name is one; see [`Server::gradient`].
    pub fn gradient(&self, server: &Server, user: &str) -> Option<(u32, Option<u32>)> {
        server.gradient(self.read_names().roles(&server.id, user))
    }

    /// [`Discord::render`], with the users and roles the message mentions and
    /// where.
    pub fn render_mentions(
        &self,
        server: Option<&Server>,
        content: &str,
    ) -> (String, Vec<message::Mention>) {
        self.read_names().render_mentions(server, content)
    }

    /// The members known to hold `role` in a server, by user id.
    pub fn members_with_role(&self, guild: &str, role: &str) -> Vec<String> {
        self.read_names().members_with_role(guild, role)
    }

    /// Discord Markdown for Yapfast, with mentions, custom emoji and times as text.
    pub fn render(&self, server: Option<&Server>, content: &str) -> String {
        self.read_names().render(server, content)
    }

    fn read_names(&self) -> std::sync::RwLockReadGuard<'_, Names> {
        self.names
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn write_names(&self) -> std::sync::RwLockWriteGuard<'_, Names> {
        self.names
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Asks Discord to join a voice channel, muted like every Yapfast call at
    /// first, and waits for the voice server it assigns.
    pub async fn join(&self, guild: &str, channel: &str) -> Result<VoiceServer> {
        let (reply, answer) = oneshot::channel();
        self.requests
            .send(Request::Join {
                guild: guild.into(),
                channel: channel.into(),
                reply,
            })
            .map_err(|_| anyhow!("Discord isn't connected. Restart Yapfast and try again."))?;
        answer
            .await
            .map_err(|_| anyhow!("Discord disconnected while joining voice."))?
    }

    /// Who the voice server of this account's call in `channel` of `guild`
    /// says is connected, by Discord user id, as [`crate::voice::Call::connected`]
    /// gives them; none once the call ends. The gateway's voice states may
    /// miss some, who snapshots then list in that channel too.
    pub fn heard_in_call(&self, guild: &str, channel: &str, users: &[u64]) {
        let heard = (!users.is_empty()).then(|| tracker::Heard {
            guild: guild.to_owned(),
            channel: channel.to_owned(),
            users: users.iter().map(u64::to_string).collect(),
        });
        let _ = self.requests.send(Request::Heard(heard));
    }

    pub fn leave(&self, guild: &str) {
        let _ = self.requests.send(Request::Leave {
            guild: guild.into(),
        });
    }

    /// Shows a note from Clyde in `channel`, as Discord's client's
    /// `sendBotMessage` does: an ephemeral message made here, which Discord
    /// never hears of. It shows until dismissed or Yapfast closes.
    pub fn bot_message(&self, channel: &str, content: &str) {
        let data = json!({
            "id": message::nonce(),
            "type": 0,
            "flags": message::EPHEMERAL,
            "channel_id": channel,
            "content": content,
            "author": {"id": "1", "username": "Clyde", "discriminator": "0000", "bot": true},
        });
        self.write_names().learn_message(None, &data);
        if let Some(message) = message::parse(&data) {
            let _ = self.live.send(Live::Created(message));
        }
    }

    /// Shows others whether this account is muted or deafened, and whether
    /// its camera is on.
    pub fn set_self(&self, guild: &str, channel: &str, mute: bool, deaf: bool, video: bool) {
        let _ = self.requests.send(Request::SelfState {
            guild: guild.into(),
            channel: channel.into(),
            mute,
            deaf,
            video,
        });
    }

    /// Starts sharing to the voice channel this account is in, and waits for
    /// the server Discord assigns the stream.
    pub async fn go_live(&self, guild: &str, channel: &str) -> Result<StreamServer> {
        let (reply, answer) = oneshot::channel();
        self.requests
            .send(Request::GoLive {
                guild: guild.into(),
                channel: channel.into(),
                reply,
            })
            .map_err(|_| anyhow!("Discord isn't connected. Restart Yapfast and try again."))?;
        answer
            .await
            .map_err(|_| anyhow!("Discord disconnected while starting the stream."))?
    }

    /// Starts watching a stream in the voice channel this account is in.
    pub async fn watch(&self, stream_key: &str) -> Result<StreamServer> {
        let (reply, answer) = oneshot::channel();
        self.requests
            .send(Request::Watch {
                stream_key: stream_key.into(),
                reply,
            })
            .map_err(|_| anyhow!("Discord isn't connected. Restart Yapfast and try again."))?;
        answer
            .await
            .map_err(|_| anyhow!("Discord disconnected while opening the stream."))?
    }

    /// Ends this account's stream, or stops watching someone else's.
    pub fn end_stream(&self, stream_key: &str) {
        let _ = self.requests.send(Request::EndStream {
            stream_key: stream_key.into(),
        });
    }

    pub fn pause_stream(&self, stream_key: &str, paused: bool) {
        let _ = self.requests.send(Request::PauseStream {
            stream_key: stream_key.into(),
            paused,
        });
    }

    /// Asks for these servers' soundboard sounds, which come as
    /// [`Live::SoundboardSounds`], one for each.
    pub fn request_soundboard(&self, guilds: Vec<String>) {
        if !guilds.is_empty() {
            let _ = self.requests.send(Request::Soundboard { guilds });
        }
    }

    /// Discord's own soundboard sounds, asked for the first time only.
    pub async fn default_sounds(&self) -> Result<Arc<[soundboard::Sound]>> {
        let mut kept = self.default_sounds.lock().await;
        if let Some(sounds) = kept.as_ref() {
            return Ok(sounds.clone());
        }
        let sounds: Arc<[soundboard::Sound]> = self.api.default_soundboard_sounds().await?.into();
        *kept = Some(sounds.clone());
        Ok(sounds)
    }

    /// Plays `sound` for everyone in the call `channel`; see
    /// [`Api::send_soundboard_sound`].
    pub async fn send_sound(&self, channel: &str, sound: &soundboard::Sound) -> Result<()> {
        self.api.send_soundboard_sound(channel, sound).await
    }

    /// The account's favourite sounds, in the order the picker shows them.
    pub async fn favorite_sounds(&self) -> Result<Vec<String>> {
        let settings = self.api.frecency_settings().await?;
        Ok(soundboard::read_favorites(&settings).unwrap_or_default())
    }

    /// Keeps `favorites` as the account's favourite sounds, in place of
    /// the old.
    pub async fn set_favorite_sounds(&self, favorites: &[String]) -> Result<()> {
        self.api
            .set_frecency_settings(&soundboard::write_favorites(favorites))
            .await
    }

    /// Sets how loud the soundboard plays, from 0 to 100, for every client
    /// of the account. The settings come back in USER_SETTINGS_PROTO_UPDATE.
    pub async fn set_soundboard_volume(&self, volume: f32) -> Result<()> {
        let current = self.api.user_settings().await?;
        self.api
            .set_user_settings(&soundboard::write_volume(&current, volume))
            .await
    }

    /// Sets a server's privacy switches (DMs, message requests, activity
    /// status, activity joining) in `PreloadedUserSettings.privacy`.
    pub async fn set_server_privacy(
        &self,
        guild: &str,
        privacy: settings::ServerPrivacy,
    ) -> Result<()> {
        let current = self.api.user_settings().await?;
        let raw = settings::privacy_field(&current).unwrap_or_default();
        let next = settings::write_server_privacy(&raw, guild, privacy);
        self.api
            .set_user_settings(&settings::encode_privacy(&next))
            .await
    }

    /// Sets the sound that plays as this account joins a voice channel of
    /// `server`, or of any server without one of its own, or takes it away.
    /// `sound` is its id and its own server's, none for Discord's own.
    pub async fn set_join_sound(
        &self,
        server: Option<&str>,
        sound: Option<(&str, Option<&str>)>,
    ) -> Result<()> {
        let current = self.api.user_settings().await?;
        self.api
            .set_user_settings(&soundboard::write_join_sound(&current, server, sound))
            .await
    }

    /// Has Discord play this account's join sound for the others in the
    /// call `channel`; see [`Api::custom_call_sound`].
    pub async fn play_join_sound(&self, channel: &str) -> Result<()> {
        let animation = rand::random_range(10..=15);
        self.api.custom_call_sound(channel, animation).await
    }

    /// A sound's file, MP3 or Ogg, at once rather than behind the pictures
    /// queued: it plays as soon as it's here.
    pub async fn sound_file(&self, id: &str) -> Result<Vec<u8>> {
        self.api
            .download_now(&soundboard::file(id), SOUND_FILE_LIMIT)
            .await
    }
}

/// Discord takes sounds up to 512 KiB.
const SOUND_FILE_LIMIT: usize = 1 << 20;

/// The server a channel is in, or none for DMs.
fn server(guild: &str) -> Option<&str> {
    (guild != PRIVATE).then_some(guild)
}

/// Whether a request body has any fields to send.
fn some(body: &Value) -> bool {
    body.as_object().is_some_and(|fields| !fields.is_empty())
}

/// The status that silences notifications, as [`Snapshot::presence`] gives it.
pub const DO_NOT_DISTURB: &str = "dnd";
/// How long a member search waits for Discord.
const SEARCH_TIMEOUT: Duration = Duration::from_secs(5);

/// Unix milliseconds now.
pub(crate) fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

/// Keeps the favourite GIFs on disk, off the async threads.
pub async fn keep_favorite_gifs(favorites: Vec<crate::gifs::Favorite>) {
    let _ = tokio::task::spawn_blocking(move || cache::keep_favorite_gifs(&favorites)).await;
}

/// The bans in a list of them, skipping any without a user.
fn parse_bans(bans: &Value) -> Vec<server_settings::Ban> {
    bans.as_array()
        .into_iter()
        .flatten()
        .filter_map(server_settings::parse_ban)
        .collect()
}

/// An overwrite as Discord's client sends it: type 0 for a role and 1 for
/// a member, and the bits as decimal strings.
fn overwrite_body(overwrite: &ready::Overwrite) -> Value {
    json!({
        "id": overwrite.id,
        "type": u8::from(overwrite.member),
        "allow": overwrite.allow.to_string(),
        "deny": overwrite.deny.to_string(),
    })
}

fn find_people(snapshot: &Snapshot, names: &Names, query: &str) -> Vec<Person> {
    let me = snapshot.user_id.as_deref().unwrap_or_default();

    let person = |id: &String, friend: bool| Person {
        id: id.clone(),
        name: names.user_name(id).unwrap_or("Discord user").to_owned(),
        avatar: names.avatar(None, id),
        friend,
    };
    let lower = query.to_lowercase();
    let mut friends: Vec<_> = snapshot
        .friends
        .iter()
        .filter_map(|id| {
            let name = names.user_name(id).unwrap_or("Discord user").to_lowercase();
            (name.starts_with(&lower)
                || name.split_whitespace().any(|word| word.starts_with(&lower)))
            .then_some((name, id))
        })
        .collect();
    friends.sort_by(|a, b| a.0.cmp(&b.0));
    let mut people: Vec<_> = friends
        .into_iter()
        .map(|(_, id)| person(id, true))
        .collect();
    if !query.is_empty() {
        for id in names.find_users(query) {
            if id != me && !snapshot.friends.contains(&id) {
                people.push(person(&id, false));
            }
        }
    }
    people
}

#[test]
fn friend_search_matches_words_and_preserves_equal_names() {
    let mut names = Names::default();
    for (id, name) in [("1", "Zoë Яна"), ("2", "zoë яна"), ("3", "Ann")] {
        names.learn_user(&serde_json::json!({"id": id, "username": name}));
    }
    let snapshot = Snapshot {
        friends: ["2", "1", "3"].map(String::from).into(),
        ..Default::default()
    };
    let ids = |q: &str| {
        find_people(&snapshot, &names, q)
            .into_iter()
            .map(|p| p.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(ids("ЯН"), ["2", "1"]);
    assert_eq!(ids(""), ["3", "2", "1"]);
    assert!(ids("missing").is_empty());
}
