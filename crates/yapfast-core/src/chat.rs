//! The desktop owns presentation; this task owns the networks and voice.
//! Matrix and Discord are Cargo features, so a build carries either or both.
//! Each network runs in its own module beside this one: `matrix_chat` and
//! `discord_text`. This module routes the UI's commands to them.
use std::{collections::HashMap, fmt::Write as _, num::NonZeroU64, path::PathBuf, sync::Arc};

use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

use crate::{
    network::{Capabilities, Network},
    voice,
};

/// The text limit Yapfast enforces before queueing a message or an edit.
pub const MAX_MESSAGE_BYTES: usize = 16_000;
/// Larger downloads only get a file card, never an inline preview.
pub(crate) const MAX_PREVIEW_DOWNLOAD_BYTES: usize = 20 * 1024 * 1024;
pub const PREVIEW_WIDTH: u32 = 550;
pub const PREVIEW_HEIGHT: u32 = 400;
/// The pictures a pinned message's or a search result's card shows at
/// most; it names the rest.
pub const FOUND_PICTURES: usize = 4;
/// How many of a channel's newest messages peeking at it shows.
pub const PEEK_MESSAGES: usize = 6;
/// How many of a channel's unread messages the inbox's Unreads tab shows,
/// the oldest first, before its "View all unreads", as Discord's does.
pub const INBOX_UNREADS: usize = 25;
/// The image viewer shows pictures up to this size, so a full-size photo
/// costs at most about 9 MiB while it's open.
pub const VIEW_WIDTH: u32 = 1920;
pub const VIEW_HEIGHT: u32 = 1200;
pub const VIEW_AVATAR_SIDE: u32 = 512;
/// A larger avatar used only by the image viewer, like the marked profile effects.
pub const VIEW_AVATAR: &str = "#avatar-view";

/// What someone is doing on Discord: a game, music, a stream or a Hang
/// status, shared as the gateway parsed it.
#[cfg(feature = "discord")]
pub use yapfast_discord::activity::{
    Activities, Activity, ActivityButton, Kind as ActivityKind, RichButtons,
};

/// Only Discord says what people are doing.
#[cfg(not(feature = "discord"))]
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Activity {}
#[cfg(not(feature = "discord"))]
pub type Activities = Arc<[Activity]>;

/// Where a member list's members fall in a list sized to its full count,
/// as Discord's client lays out a server channel's: a heading over each
/// group, then a row for each of its members, sent or not. Rows Discord
/// hasn't sent show as placeholders.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MemberRows {
    /// The rows in all, headings included.
    pub total: usize,
    /// Each group's heading: its row, its text with its size, such as
    /// `Online — 12`, and the address of its role's picture.
    pub headings: Vec<(usize, String, Option<Arc<str>>)>,
    /// The row of each member in the list, in its order.
    pub members: Vec<usize>,
}

/// What the member list's Activity panel shows, from Discord's feed.
#[cfg(feature = "discord")]
pub use yapfast_discord::activity_feed::{Entry as FeedEntry, Person as FeedPerson};

/// Only Discord has a feed.
#[cfg(not(feature = "discord"))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FeedEntry {}
#[cfg(not(feature = "discord"))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FeedPerson {}

/// The apps' commands a place offers, as Discord's command indexes list
/// them; see `yapfast_discord::commands`.
#[cfg(feature = "discord")]
pub use yapfast_discord::commands::CommandIndex;

/// Only Discord has apps' commands.
#[cfg(not(feature = "discord"))]
#[derive(Clone, Debug, PartialEq)]
pub enum CommandIndex {}

/// One of the two members shown on a group DM's fallback icon when it has no
/// custom icon and more than two members.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct GroupAvatar {
    pub id: String,
    pub name: String,
    pub avatar: String,
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct ChatRoom {
    pub id: String,
    /// The network it's on, which its id names too.
    pub network: Network,
    /// What its network lets Yapfast do here.
    pub capabilities: Capabilities,
    pub name: String,
    pub direct: bool,
    pub voice: bool,
    /// Maximum participants in a capped Discord voice channel.
    pub voice_limit: Option<std::num::NonZeroU8>,
    pub encrypted: bool,
    pub members: u64,
    pub unread: u64,
    pub mentions: u64,
    /// How many of `mentions` are of each kind, which a badge's colour
    /// shows; see [`Self::mention_kinds`].
    pub mention_kinds: crate::mention::MentionKinds,
    /// Muted in the network's notification settings: a Discord DM.
    pub muted: bool,
    /// The timeline item of the last message this account read here, which
    /// may not be loaded: a Discord `d:` item, ordered by its snowflake, or
    /// a Matrix `e:` event from its read receipt.
    pub last_read: Option<String>,
    /// Listed, but this account may not read it, such as a Discord channel
    /// its roles keep it out of.
    pub locked: bool,
    /// A voice channel this account may not join, which Discord lists with
    /// a lock; its chat may still be readable.
    pub join_locked: bool,
    /// Readable, but this account may not send here, such as a Discord
    /// announcement channel.
    pub read_only: bool,
    /// Whether this account may attach files here, which a Discord channel
    /// decides by Attach Files.
    pub can_attach: bool,
    /// What reacting this account may do here, which a Discord channel
    /// decides apart from sending: a read-only channel may still take
    /// reactions.
    pub reacts: Reacts,
    /// A Discord channel's or thread's slowmode, the seconds each member
    /// waits between messages; 0 without one.
    pub slowmode: u32,
    /// Whether this account waits out that slowmode, as those who may
    /// bypass it don't.
    pub slowed: bool,
    /// When this account's timeout in the room's Discord server ends, in
    /// Unix milliseconds, while it lasts.
    pub timed_out_until: Option<u64>,
    /// The Discord category the channel is listed under, or for a message
    /// request "Message requests" or "Spam"; empty for none.
    pub category: String,
    /// The room id of that Discord category, which tells it from others of
    /// the same name; shared by its channels.
    pub category_id: Option<Arc<str>>,
    /// A Discord message request: readable, but answered by accepting or
    /// ignoring it before replying.
    pub request: bool,
    /// The other person in a one-to-one DM: their Discord user id or Matrix ID.
    pub person: Option<String>,
    /// Who is in a Discord voice channel or DM call, known without joining it.
    pub people: Vec<VoicePerson>,
    /// Whom a Discord DM call here is ringing, other than this account.
    pub ringing: Vec<VoicePerson>,
    /// Everyone else in a Discord group DM, by user id.
    pub recipients: Vec<String>,
    /// The region of the ongoing Discord DM call.
    pub call_region: Option<Arc<str>>,
    /// A Discord DM call here is ringing this account.
    pub incoming: bool,
    /// The address of a Discord DM's picture: the other person's avatar or
    /// the group's icon. See [`DiscordCommand::Pictures`].
    pub avatar: Option<String>,
    /// When a group DM has no custom icon and more than two members, the two
    /// members whose overlapping avatars form its fallback icon.
    pub group_avatars: Option<[GroupAvatar; 2]>,
    /// A Discord group DM given a name of its own, which `name` is;
    /// without one, `name` lists its members, as Edit Group's empty field
    /// suggests.
    pub named: bool,
    /// The address of the decoration the other person in a one-to-one DM
    /// wears around their avatar, their nameplate, and how they draw their
    /// name.
    pub decoration: Option<Arc<str>>,
    pub nameplate: Option<Arc<Nameplate>>,
    pub style: Option<Arc<NameStyle>>,
    /// The largest file a message here may carry, in bytes.
    pub upload_limit: u64,
    /// A one-to-one Discord DM's other person: whether they're around, when
    /// Discord says, and their custom status or what they're doing.
    pub presence: Option<Presence>,
    pub activity: Option<String>,
    /// What they're doing, in full, as their profile shows it.
    pub activities: Activities,
    /// A Discord thread's channel, by room id: the thread lists under it.
    pub parent: Option<String>,
    /// A Discord forum, whose posts show in place of messages.
    pub forum: bool,
    /// What a Discord channel's icon shows besides.
    pub mark: ChannelMark,
    /// A Discord server's channel its channel list leaves out unless it's
    /// open or mentions this account, as Discord's client does with Show
    /// All Channels off for one this account doesn't follow; or a thread of
    /// one. A voice channel left out lists in a section of its own after
    /// the categories instead, as `AppState::unfollowed_voice` gives them.
    pub unlisted: bool,
    /// The server tag the other person in a one-to-one DM wears by their
    /// name, as the DM list shows it.
    pub tag: Option<ServerTag>,
    /// The other person is Discord's official account, which the DM list marks.
    pub official: bool,
    /// A one-to-one DM with no messages yet, where the DM list offers to wave.
    pub empty: bool,
    /// A Discord message request's latest message, when it's known.
    pub preview: Option<Box<RequestPreview>>,
    /// When the session of a Discord voice channel with people in it
    /// started, in Unix seconds, as Discord says; its row counts from it.
    pub voice_started: Option<u64>,
}

impl ChatRoom {
    /// The kinds of its mentions: as the network counted them, or all direct
    /// where it gave a count without, as Discord's read states do and Matrix
    /// always.
    pub fn mention_kinds(&self) -> crate::mention::MentionKinds {
        self.mention_kinds.matching(self.mentions)
    }

    /// It has messages: every room but a Matrix voice room, as a Discord
    /// voice channel has a chat beside its call.
    pub fn has_text(&self) -> bool {
        !self.voice || self.network == Network::Discord
    }

    /// A voice channel with a chat beside its call that this account may
    /// read.
    pub fn voice_chat(&self) -> bool {
        self.voice && self.has_text() && !self.locked
    }

    /// A call here is end-to-end encrypted: Discord's always are, by DAVE,
    /// and a Matrix room's when the room is.
    pub fn call_encrypted(&self) -> bool {
        self.network == Network::Discord || self.encrypted
    }
}

/// What reacting an account may do in a room, as Discord's client works it
/// out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Reacts {
    /// None, as while timed out, or in an archived thread it may not open
    /// again.
    None,
    /// Only add to a reaction someone added already, or take its own back,
    /// as a Discord channel allows without Add Reactions.
    Existing,
    /// Add any reaction too.
    Any,
}

/// What a Discord channel's icon shows besides its being text, voice, a
/// forum or a thread, as Discord's client draws it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ChannelMark {
    pub kind: MarkKind,
    /// @everyone may not see it, or may not connect to a voice channel,
    /// which a lock on the icon shows.
    pub private: bool,
    /// Age-restricted, which a warning sign on the icon shows.
    pub age_restricted: bool,
}

/// The kinds of Discord channel with an icon of their own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MarkKind {
    #[default]
    Plain,
    Announcement,
    /// A media channel, a forum of pictures and videos.
    Media,
    Stage,
    /// The server's rules channel, whatever its kind.
    Rules,
}

/// A Discord message request's latest message, as the requests list shows it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RequestPreview {
    /// Plain text on one line, or what files it carries.
    pub text: String,
    /// When it came, in Unix milliseconds.
    pub at: u64,
}

/// The most files one message carries, as Discord allows.
pub const MAX_FILES: usize = 10;

/// A Discord custom status: its text and emoji, and when it clears itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CustomStatus {
    pub text: String,
    /// A Unicode emoji, or a custom emoji's name.
    pub emoji: Option<String>,
    /// A custom emoji's id.
    pub emoji_id: Option<String>,
    /// Unix milliseconds when it clears itself; none when it stays.
    pub expires_at_ms: Option<u64>,
}

/// The game the Discord account shows it plays.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Playing {
    pub name: String,
    /// When it started, in Unix milliseconds, when the game says.
    pub started_ms: Option<u64>,
}

/// A Discord friend request waiting for an answer.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FriendRequest {
    /// Their Discord user id.
    pub id: String,
    pub name: String,
    /// The address of their avatar; see [`DiscordCommand::Pictures`].
    pub avatar: Option<String>,
    /// Sent to this account, rather than by it.
    pub incoming: bool,
    /// Discord took it for spam.
    pub spam: bool,
}

/// Someone the Discord account blocked, as the blocked list shows them.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Blocked {
    /// Their Discord user id.
    pub id: String,
    pub name: String,
    /// Their username, such as `ann`, when their name is a display name.
    pub username: Option<String>,
    /// The address of their avatar; see [`DiscordCommand::Pictures`].
    pub avatar: Option<String>,
}

/// A Discord friend, as the friends list shows them.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Friend {
    /// Their Discord user id.
    pub id: String,
    /// The nickname this account gave them, else their name.
    pub name: String,
    pub nickname: Option<String>,
    /// The address of their avatar; see [`DiscordCommand::Pictures`].
    pub avatar: Option<String>,
    /// The address of the decoration they wear around it.
    pub decoration: Option<Arc<str>>,
    /// Whether they're around, when Discord says, and their custom status or
    /// what they're doing.
    pub presence: Option<Presence>,
    pub activity: Option<String>,
    pub activities: Activities,
    /// When they became friends, in Unix milliseconds; written out only for
    /// the profile on screen.
    pub since: Option<u64>,
    /// How they draw their name, on Discord.
    pub style: Option<Arc<NameStyle>>,
}

/// A file waiting in the composer to go with the next message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Staged {
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
    /// A picture the composer can preview.
    pub image: bool,
    /// Covered until clicked, where the room's network has spoilers.
    pub spoiler: bool,
}

impl Staged {
    /// The file at `path`, if it's one a message here may carry: at most
    /// `limit` bytes.
    pub fn read(path: PathBuf, limit: u64) -> Result<Self, String> {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let metadata = std::fs::metadata(&path)
            .ok()
            .filter(std::fs::Metadata::is_file)
            .ok_or_else(|| format!("Yapfast could not read {name}."))?;
        if metadata.len() > limit {
            return Err(format!(
                "{name} is {}; files here can be up to {}.",
                file_size(metadata.len()),
                file_size(limit)
            ));
        }
        let image = path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| {
                ["png", "jpg", "jpeg", "gif", "webp"].contains(&extension.to_lowercase().as_str())
            });
        Ok(Self {
            path,
            name,
            size: metadata.len(),
            image,
            spoiler: false,
        })
    }
}

/// Why files dropped on the window can't go with the next message, in the
/// words of Discord's client, which refuses such a drop whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Something other than files, such as a folder.
    Invalid,
    /// With the files already waiting, more than [`MAX_FILES`].
    TooMany,
    /// One is larger than the conversation's limit, in bytes.
    TooLarge(u64),
}

impl Refusal {
    /// Why files dropped with `staged` waiting and a limit of `limit` bytes
    /// each can't go, if they can't.
    pub fn of(paths: &[PathBuf], staged: usize, limit: u64) -> Option<Self> {
        if paths.is_empty() || !paths.iter().all(|path| path.is_file()) {
            return Some(Self::Invalid);
        }
        if staged + paths.len() > MAX_FILES {
            return Some(Self::TooMany);
        }
        paths
            .iter()
            .any(|path| std::fs::metadata(path).is_ok_and(|metadata| metadata.len() > limit))
            .then_some(Self::TooLarge(limit))
    }

    pub fn title(&self) -> &'static str {
        match self {
            Self::Invalid => "Invalid file type",
            Self::TooMany => "Too many uploads!",
            Self::TooLarge(_) => "Your files are too powerful",
        }
    }

    pub fn help(&self) -> String {
        match self {
            Self::Invalid => "That file type is not supported.".into(),
            Self::TooMany => format!("You can only upload {MAX_FILES} files at a time!"),
            // As Discord's client writes sizes here, to two places.
            Self::TooLarge(limit) => format!(
                "Max file size is {:.2} MB please.",
                *limit as f64 / 1_048_576.
            ),
        }
    }
}

/// A file going with a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutgoingFile {
    pub path: PathBuf,
    /// The public name, which can differ from the local scratch filename.
    pub name: String,
    /// Marked as a spoiler, which only Discord keeps.
    pub spoiler: bool,
}

impl From<&Staged> for OutgoingFile {
    fn from(file: &Staged) -> Self {
        Self {
            path: file.path.clone(),
            name: file.name.clone(),
            spoiler: file.spoiler,
        }
    }
}

impl From<PathBuf> for OutgoingFile {
    fn from(path: PathBuf) -> Self {
        Self {
            name: path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            path,
            spoiler: false,
        }
    }
}

/// A file size as people read it: bytes, KB, then MB.
pub fn file_size(bytes: u64) -> String {
    match bytes {
        0..1_024 => format!("{bytes} B"),
        1_024..1_048_576 => format!("{:.0} KB", bytes as f64 / 1_024.),
        _ => {
            let megabytes = bytes as f64 / 1_048_576.;
            if megabytes.fract() == 0.0 {
                format!("{megabytes:.0} MB")
            } else {
                format!("{megabytes:.1} MB")
            }
        }
    }
}

/// Makes `list` share `items`, keeping what it held at each place where the
/// item there is the same one, or equal to it. Returns whether it changed.
pub fn sync_list<'a, T: PartialEq + 'a>(
    list: &mut Vec<Arc<T>>,
    items: impl IntoIterator<Item = &'a Arc<T>>,
) -> bool {
    sync_with(
        list,
        items,
        |held, item| Arc::ptr_eq(held, item) || **held == ***item,
        Arc::clone,
    )
}

/// [`sync_list`] for items made afresh: the list keeps what it held where
/// that's equal to the new item, so whoever shares it goes on sharing it.
pub fn share_list<T: PartialEq>(
    list: &mut Vec<Arc<T>>,
    items: impl IntoIterator<Item = T>,
) -> bool {
    sync_with(list, items, |held, item| **held == *item, Arc::new)
}

fn sync_with<T, I>(
    list: &mut Vec<Arc<T>>,
    items: impl IntoIterator<Item = I>,
    same: impl Fn(&Arc<T>, &I) -> bool,
    share: impl Fn(I) -> Arc<T>,
) -> bool {
    let mut changed = false;
    let mut count = 0;
    for item in items {
        match list.get_mut(count) {
            Some(held) if same(held, &item) => {}
            Some(held) => {
                *held = share(item);
                changed = true;
            }
            None => {
                list.push(share(item));
                changed = true;
            }
        }
        count += 1;
    }
    changed |= list.len() > count;
    list.truncate(count);
    // Growing a room at a time can leave room for twice as many.
    if list.capacity() > count + count / 4 {
        list.shrink_to_fit();
    }
    changed
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct VoicePerson {
    pub id: String,
    pub name: String,
    /// The address of their avatar; see [`DiscordCommand::Pictures`].
    pub avatar: Option<String>,
    /// Muted or deafened, by themselves or by a Discord server.
    pub muted: bool,
    pub deafened: bool,
    /// Muted or deafened by the Discord server, which shows in red.
    pub server_muted: bool,
    /// Discord won't let them speak here (`suppress`): no Speak
    /// permission, the AFK channel, a stage's audience.
    pub speaking_blocked: bool,
    pub server_deafened: bool,
    /// Sharing their screen.
    pub streaming: bool,
    /// Their camera is on.
    pub video: bool,
    /// This account, in the call on another client, as Discord shows it:
    /// dimmed, without its icons.
    pub elsewhere: bool,
    /// When Yapfast saw them join the call, in Unix seconds; none for those
    /// already in it when it started.
    pub joined: Option<u64>,
    /// How they draw their name in the call's server, or everywhere, and
    /// the server tag they wear by it, on Discord.
    pub style: Option<Arc<NameStyle>>,
    pub tag: Option<ServerTag>,
}

#[derive(Clone, Default, PartialEq, Eq, Hash)]
pub struct ChatServer {
    pub id: String,
    pub name: String,
    pub channels: Vec<String>,
    /// A Discord server, reached through the linked Discord account.
    pub discord: bool,
    /// Its unread messages don't mark it in the rail; mentions still do.
    pub muted: bool,
    /// Out of reach in a Discord outage, shown as last known until it's back.
    pub unavailable: bool,
    /// The address of the server's icon; see [`DiscordCommand::Pictures`].
    pub icon: Option<String>,
    /// The tag its members can wear, if it offers one.
    pub tag: Option<ServerTag>,
    /// The folder it sits in on the rail. A folder's servers come one after
    /// another in [`RoomIndex::servers`].
    pub folder: Option<ServerFolder>,
    /// Its muted channels stay out of the channel list, as this account's
    /// Discord notification settings for it say.
    pub hide_muted: bool,
    /// A Discord Community server, whose channel list opens Browse
    /// Channels.
    pub community: bool,
    /// Server onboarding is enabled with prompts (`GUILD_ONBOARDING_HAS_PROMPTS`).
    pub onboarding: bool,
    /// This account has not yet completed the server's onboarding prompts.
    pub onboarding_needed: bool,
    /// This account is still pending membership verification (rules gate).
    pub pending_verification: bool,
    /// The room id of its inactive (AFK) voice channel, which the rail
    /// leaves out of who is in voice, as Discord's server list does.
    pub afk_channel: Option<String>,
    /// The room ids of the channels this account pinned to the top of its
    /// channel list, a Discord server's, in the order they show there.
    pub pinned: Vec<String>,
    /// The address of its banner, which tops its channel list.
    pub banner: Option<String>,
    /// Verified or partnered, which its name carries a tick for.
    pub verified: bool,
    /// When its paused invites resume, in Unix seconds ([`u64::MAX`] for
    /// no end), for an account that may Manage Server, which its rail
    /// tooltip tells while they're paused, as Discord's does. None for
    /// anyone else, or invites that aren't paused.
    pub invites_paused_until: Option<u64>,
    /// Its scheduled events that haven't ended, soonest first, which its
    /// channel list counts in an "N Events" row.
    pub events: Vec<ServerEvent>,
    /// How many boosts it has, when its owner shows the boost progress bar
    /// above its channels.
    pub boosts: Option<u32>,
    /// Its boost level, 1 to 3, which its header shows as a badge; none
    /// below level 1.
    pub premium_tier: Option<u8>,
    /// How many boosts it has, whether or not its progress bar shows,
    /// which the Server Boosts row's dialog counts.
    pub boost_count: u32,
}

/// A Discord server's scheduled event, as its events list shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ServerEvent {
    pub id: String,
    pub name: String,
    /// When it starts, in seconds since the epoch.
    pub start: i64,
    /// Where it is, if it says.
    pub location: Option<String>,
    /// Under way now.
    pub active: bool,
    pub interested: u64,
}

/// Where a Discord channel or category goes in its server's channel list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChannelPlacement {
    pub room: String,
    /// Its position among those it lists with.
    pub position: i64,
    /// For a channel moving to another category, that category's room id,
    /// none for none.
    pub parent: Option<Option<String>>,
}

/// A Discord server's role, as a roles menu lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerRole {
    pub id: String,
    pub name: String,
    /// Higher roles list first, and outrank lower ones.
    pub position: i64,
    /// Its RGB colour, if it has one.
    pub color: Option<u32>,
    /// An integration such as a bot or boosting gives it; nobody grants or
    /// takes it by hand.
    pub managed: bool,
}

/// What a Discord server's roles may let this account do, as Discord names
/// it: [`crate::application::Application::may`] asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permission {
    CreateInvite,
    Kick,
    Ban,
    /// Time members out.
    Moderate,
    ManageRoles,
    ManageChannels,
    ManageServer,
    /// Change its own nickname.
    ChangeNickname,
    ManageNicknames,
    ViewChannel,
    SendMessages,
    /// Read a channel's earlier messages, which its list of threads needs
    /// for the archived ones and its search, and starting a public thread.
    ReadHistory,
    CreatePublicThreads,
    CreatePrivateThreads,
    /// Remove others' reactions, among more.
    ManageMessages,
    /// Post polls, besides sending messages.
    SendPolls,
    /// Send voice messages, besides sending messages.
    SendVoiceMessages,
    /// Manage threads and forum posts, and give posts a forum's moderated
    /// tags.
    ManageThreads,
    /// Join a voice channel.
    Connect,
    /// Any permission that opens the server's settings: Manage Server,
    /// Manage Roles, Ban Members and more, as Discord's client has them.
    Settings,
    /// Mute, deafen, and move or disconnect members in voice channels.
    MuteMembers,
    DeafenMembers,
    MoveMembers,
    ViewAuditLog,
    /// Change and delete any of a server's emoji and stickers, and add
    /// them and change one's own.
    ManageExpressions,
    CreateExpressions,
    /// Using another server's emoji here, in a message or a reaction.
    UseExternalEmojis,
    /// Sending another server's stickers here.
    UseExternalStickers,
    /// Links sent here show their previews.
    EmbedLinks,
    /// Files may go with a message here.
    AttachFiles,
    /// Create scheduled events, as Discord's client asks before showing its
    /// Events row: managing them all isn't enough on its own.
    CreateEvents,
    /// Administrator, which Discord's client asks before showing its
    /// Server Boosts row.
    Administrator,
    /// Managing a server's webhooks, which opens Integrations in Server Settings.
    ManageWebhooks,
}

/// Which messages notify, in a Discord server or channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotifyLevel {
    All,
    Mentions,
    Nothing,
}

/// How a Discord server, channel or category notifies this account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Notifications {
    /// Muted itself, at least till `muted_until`. A channel in a muted
    /// category shows muted too ([`ChatRoom::muted`]), but isn't itself.
    pub muted: bool,
    /// When the mute ends, in Unix milliseconds; none while it lasts until
    /// unmuted.
    pub muted_until: Option<u64>,
    /// Its own level; none to follow its category, or for a server, the
    /// server's default.
    pub level: Option<NotifyLevel>,
    /// The level that applies when `level` is none, as a menu's subtitle
    /// shows it.
    pub inherited: NotifyLevel,
}

/// Effective privacy settings for one Discord server (true = allowed).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServerPrivacy {
    pub direct_messages: bool,
    pub message_requests: bool,
    pub activity_status: bool,
    pub activity_joining: bool,
}

impl Default for ServerPrivacy {
    fn default() -> Self {
        Self {
            direct_messages: true,
            message_requests: true,
            activity_status: true,
            activity_joining: true,
        }
    }
}

/// How a Discord server notifies this account, and its switches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServerNotifications {
    pub own: Notifications,
    /// @everyone and @here don't call on this account.
    pub suppress_everyone: bool,
    /// Role mentions don't call on this account.
    pub suppress_roles: bool,
    /// See [`ChatServer::hide_muted`].
    pub hide_muted: bool,
    /// Its channel list shows every channel, not only those this account
    /// follows; none where it can't choose, outside a Community server.
    pub show_all: Option<bool>,
}

/// A change to a Discord server's, channel's or category's notification
/// settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotificationChange {
    Mute(Muting),
    /// Which messages notify; none to follow the category's or the server's.
    Level(Option<NotifyLevel>),
    /// The rest are a server's alone.
    HideMuted(bool),
    SuppressEveryone(bool),
    SuppressRoles(bool),
}

/// A change to a Discord thread's shared metadata.
#[derive(Clone, Debug)]
pub enum ThreadEdit {
    Name(String),
    Tags(Vec<String>),
    Archived(bool),
}

/// What a Discord channel is: a text or voice channel, or a category.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChannelKind {
    #[default]
    Text,
    Voice,
    Category,
}

/// A voice datacenter Discord offers for manual selection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VoiceRegion {
    pub id: String,
    pub name: String,
}

/// What a Discord channel's dialog sets: its name, and for a text channel
/// its topic, how many seconds its slowmode makes each person wait between
/// messages, and whether it's age-restricted.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChannelSettings {
    pub name: String,
    pub topic: String,
    pub slowmode: u32,
    pub nsfw: bool,
    pub rtc_region: Option<String>,
    pub voice_regions: Arc<[VoiceRegion]>,
    pub voice_regions_unavailable: bool,
}

/// A folder of servers on the rail, as Discord's server list keeps them.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ServerFolder {
    /// Unique across networks, such as `discord-folder:7`.
    pub id: String,
    /// Its name; none when it has none, and the rail names it by its servers.
    pub name: Option<String>,
    /// Its colour as RGB; none for the default.
    pub color: Option<u32>,
}

/// A room's standing from its power levels: Matrix's admin is 100 and moderator 50.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    Admin,
    Moderator,
    Member,
}

/// The server tag a Discord user wears beside their name: a few letters
/// from a server they represent, with that server's badge.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ServerTag {
    pub text: Arc<str>,
    /// The address of the badge's picture; see [`DiscordCommand::Pictures`].
    pub badge: Option<Arc<str>>,
    /// The Discord server it's from, by its guild id, whose card it opens;
    /// none when that isn't known.
    pub guild: Option<NonZeroU64>,
}

/// A nameplate someone equips from Discord's shop: a strip of picture behind
/// their row in a member list or their account card, in a palette's colour.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Nameplate {
    /// The address of its picture; see [`DiscordCommand::Pictures`].
    pub picture: Arc<str>,
    /// The RGB colours its gradient takes from its palette, on a dark theme
    /// and on a light one; none leaves the picture bare.
    pub colors: Option<[u32; 2]>,
}

/// A Discord display name style: how someone's name is drawn, with up to
/// five colours. See `yapfast_discord::collectibles::Style` for the ids.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NameStyle {
    pub font: u8,
    pub effect: u8,
    len: u8,
    colors: [u32; 5],
}

impl NameStyle {
    /// A style with up to five of `colors`.
    pub fn new(font: u8, effect: u8, colors: &[u32]) -> Self {
        let len = colors.len().min(5);
        let mut kept = [0; 5];
        kept[..len].copy_from_slice(&colors[..len]);
        Self {
            font,
            effect,
            len: len as u8,
            colors: kept,
        }
    }

    /// The RGB colours it asks for.
    pub fn colors(&self) -> &[u32] {
        &self.colors[..usize::from(self.len)]
    }
}

#[cfg(feature = "discord")]
impl From<yapfast_discord::collectibles::Style> for NameStyle {
    fn from(style: yapfast_discord::collectibles::Style) -> Self {
        Self::new(style.font, style.effect, style.colors())
    }
}

#[cfg(feature = "discord")]
impl From<yapfast_discord::collectibles::Nameplate> for Nameplate {
    fn from(plate: yapfast_discord::collectibles::Nameplate) -> Self {
        Self {
            picture: plate.picture,
            colors: plate.colors,
        }
    }
}

/// One layer of a profile effect: an animated picture laid over a profile
/// card at a place, shown from a time for a duration, and again after a delay
/// when it loops. Times are milliseconds after the card opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EffectLayer {
    /// The address of its picture; see [`DiscordCommand::Pictures`].
    pub src: String,
    pub x: i32,
    pub y: i32,
    pub start: u32,
    pub duration: u32,
    pub looped: bool,
    pub loop_delay: u32,
}

/// A Discord profile effect, which plays over a profile card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileEffect {
    /// The SKU a profile names it by.
    pub sku: String,
    /// The picture that shows while it doesn't play.
    pub still: Option<String>,
    /// Its layers, the lowest first.
    pub layers: Vec<EffectLayer>,
}

impl ProfileEffect {
    /// The addresses of its pictures.
    pub fn pictures(&self) -> impl Iterator<Item = &str> {
        self.still
            .as_deref()
            .into_iter()
            .chain(self.layers.iter().map(|layer| layer.src.as_str()))
    }
}

/// Whether a picture is a layer of a profile frame,
/// `/collectibles-shop/{sku}/{id}/static`, where a decoration's or
/// nameplate's still is `/collectibles-shop/{sku}/static`.
pub fn is_frame_layer(url: &str) -> bool {
    url.split_once("/collectibles-shop/")
        .is_some_and(|(_, rest)| rest.ends_with("/static") && rest.matches('/').count() == 2)
}

/// The address of a banner's moving version: Discord's moving pictures have
/// hashes that start with `a_`, and come as GIFs.
pub fn moving_banner(url: &str) -> Option<String> {
    let (start, end) = url.split_once(".png?")?;
    let hash = start.rsplit('/').next()?;
    hash.starts_with("a_").then(|| format!("{start}.gif?{end}"))
}

/// Marks the address of a profile effect's picture, which decodes at the
/// card's size rather than an avatar's.
pub const EFFECT_PICTURE: &str = "#effect";

#[cfg(feature = "discord")]
impl From<&yapfast_discord::profile_effect::Effect> for ProfileEffect {
    fn from(effect: &yapfast_discord::profile_effect::Effect) -> Self {
        let marked = |src: &str| format!("{src}{EFFECT_PICTURE}");
        Self {
            sku: effect.sku.clone(),
            still: effect.still.as_deref().map(marked),
            layers: effect
                .layers
                .iter()
                .map(|layer| EffectLayer {
                    src: marked(&layer.src),
                    x: layer.x,
                    y: layer.y,
                    start: layer.start,
                    duration: layer.duration,
                    looped: layer.looped,
                    loop_delay: layer.loop_delay,
                })
                .collect(),
        }
    }
}

/// A person's profile, as their profile card shows it. Matrix gives what the
/// member list knows; Discord adds the rest.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Profile {
    /// Their Discord user id or Matrix ID, as in [`ChatMember::id`].
    pub id: String,
    pub name: String,
    /// Their Discord username or Matrix ID.
    pub handle: String,
    /// The address of their avatar; see [`DiscordCommand::Pictures`].
    pub avatar: Option<String>,
    /// The address of the decoration they wear around it.
    pub decoration: Option<Arc<str>>,
    /// How they draw their name.
    pub style: Option<Arc<NameStyle>>,
    /// The SKU of the profile effect they equip, which
    /// [`Event::ProfileEffect`] describes.
    pub effect: Option<String>,
    /// The layers of the frame around their card, the back ones first; none
    /// without one, or until [`Event::ProfileFrame`] says what it is.
    pub frame: Arc<[ProfileFrameLayer]>,
    /// The two colours of their profile's theme, when they set one.
    pub theme: Option<[u32; 2]>,
    /// Their Discord profile is private: it hides some of what it holds
    /// from those who aren't their friends.
    pub private: bool,
    /// The address of their banner, and its colour when there's no picture.
    pub banner: Option<String>,
    pub accent: Option<u32>,
    pub pronouns: String,
    /// Their "About me", as Markdown.
    pub bio: String,
    pub presence: Option<Presence>,
    pub activity: Option<String>,
    pub activities: Activities,
    /// Their roles, highest first: Discord roles in this server, or Matrix
    /// room roles above member.
    pub roles: Vec<ProfileRole>,
    /// When they made their Discord account, as a date.
    pub created: Option<String>,
    /// When they joined this server, as a date.
    pub joined: Option<String>,
    /// The server `joined` is of, whose icon shows beside it: its name and
    /// the address of its icon.
    pub server_name: String,
    pub server_icon: Option<String>,
    /// The servers and friends this account shares with them.
    pub servers: Vec<ProfileServer>,
    pub friends: Vec<ProfileFriend>,
    /// The server tag they wear by their name, on Discord.
    pub tag: Option<ServerTag>,
    /// The badges their Discord profile shows, in Discord's order.
    pub badges: Vec<ProfileBadge>,
    /// The custom emoji in their bio, which show as their pictures once
    /// those arrive; the bio names each as `:name:`.
    pub bio_emoji: Vec<CustomEmoji>,
    /// The note this account keeps on them, as the full profile edits it.
    pub note: String,
    /// The accounts on other services their profile shows.
    pub connections: Vec<ProfileConnection>,
    /// The widgets on their Discord board.
    pub widgets: Vec<ProfileWidget>,
    /// Where their Discord wishlist is, if they have one that's said.
    pub wishlist_place: Option<WishlistPlace>,
    /// Their Discord wishlist, as far as it's been asked for.
    pub wishlist: Wishlist,
    /// Their board's games and applications were asked after, and came.
    pub board_asked: bool,
    pub board_named: bool,
    /// What they did lately, once asked for.
    pub recent: Vec<RecentActivity>,
    pub recent_asked: bool,
    /// Discord's answer to it came, even an empty or failed one.
    pub recent_came: bool,
}

/// One picture of a profile frame; see `yapfast_discord::profile::FrameLayer`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProfileFrameLayer {
    pub src: String,
    pub kind: String,
    pub anchor: String,
    pub front: bool,
}

#[cfg(feature = "discord")]
impl From<&yapfast_discord::profile::FrameLayer> for ProfileFrameLayer {
    fn from(layer: &yapfast_discord::profile::FrameLayer) -> Self {
        Self {
            src: layer.src.clone(),
            kind: layer.kind.clone(),
            anchor: layer.anchor.clone(),
            front: layer.front,
        }
    }
}

/// A past thing on someone's Activity tab.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecentActivity {
    pub title: String,
    pub subtitle: String,
    pub picture: Option<String>,
    pub music: bool,
    /// When it ended, in Unix milliseconds.
    pub at: Option<u64>,
    /// A game played, and how many days in a row, "13x Streak".
    pub game: bool,
    pub streak: Option<u32>,
}

/// A widget on a Discord board.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProfileWidget {
    pub title: String,
    /// The application it shows, whose name is its title once it's asked.
    pub application: Option<String>,
    pub games: Vec<ProfileGame>,
    /// It lists games, rather than something shown only in Discord.
    pub lists_games: bool,
}

/// A game on a widget.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProfileGame {
    pub id: String,
    pub name: String,
    /// The address of its picture.
    pub icon: Option<String>,
    /// What they said about it.
    pub comment: Option<String>,
    /// How they play it, in Discord's words: `intermediate`, `obsessed`.
    pub tags: Vec<String>,
}

/// Where a Discord wishlist is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WishlistPlace {
    pub id: String,
    /// Only its owner may see it.
    pub private: bool,
}

/// An item on a Discord wishlist.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WishlistItem {
    pub name: String,
    /// The address of its picture, for those that have one.
    pub picture: Option<String>,
}

/// A Discord wishlist, as far as Yapfast has asked for it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Wishlist {
    /// Nobody opened it yet.
    #[default]
    Unasked,
    /// Discord is being asked.
    Loading,
    Loaded(Vec<WishlistItem>),
    /// Discord won't show it to this account.
    Hidden,
    /// Discord didn't answer or wasn't understood.
    Failed,
}

/// An account on another service on a profile, such as Steam.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProfileConnection {
    /// The service: `steam`, `twitch`, `github`.
    pub kind: String,
    pub name: String,
    pub verified: bool,
    /// Where the account is, when it can be opened.
    pub url: Option<String>,
    /// When the account was made, as a date, when the service says.
    pub since: Option<String>,
}

/// A badge on a profile, such as HypeSquad Bravery.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileBadge {
    /// What it says on hover.
    pub description: String,
    /// The address of its picture; see [`DiscordCommand::Pictures`].
    pub icon: String,
    /// Where a click on it goes, when it goes anywhere.
    pub link: Option<String>,
    /// What its tooltip shows when it levels up.
    pub level: Option<ProfileBadgeLevel>,
}

/// The level a badge has reached, as its tooltip shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileBadgeLevel {
    /// The kind of badge, above the level's name.
    pub kind: Option<String>,
    /// The level's name.
    pub title: String,
    /// How far along they are.
    pub progress: String,
    /// The address of the large picture of the level.
    pub picture: String,
}

/// A server a profile's person shares with this account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileServer {
    /// As in [`ChatServer::id`].
    pub id: String,
    pub name: String,
    /// The addresses of its icon and banner; see [`DiscordCommand::Pictures`].
    pub icon: Option<String>,
    pub banner: Option<String>,
    /// How many members it has, when known, and channels this account sees.
    pub members: Option<u64>,
    pub channels: usize,
    /// The person's nickname there, when they set one.
    pub nick: Option<String>,
}

/// A friend a profile's person shares with this account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileFriend {
    /// Their Discord user id.
    pub id: String,
    pub name: String,
    /// The address of their avatar; see [`DiscordCommand::Pictures`].
    pub avatar: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileRole {
    /// Its id, which a plugin's role menu row names; the name where roles
    /// have no ids.
    pub id: String,
    pub name: String,
    /// Its RGB colour, for a coloured Discord role.
    pub color: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatMember {
    pub id: String,
    /// A Discord application's account, which the list marks APP.
    pub bot: bool,
    /// The display name, or the user ID without one, as on the member's messages.
    pub name: String,
    /// Their Discord username, such as `ann`.
    pub username: Option<String>,
    pub role: Role,
    /// The address of their avatar; see [`DiscordCommand::Pictures`].
    pub avatar: Option<String>,
    /// The address of the decoration they wear around it, and their
    /// nameplate, which a member list draws behind their row.
    pub decoration: Option<Arc<str>>,
    pub nameplate: Option<Nameplate>,
    /// How they draw their name.
    pub style: Option<Arc<NameStyle>>,
    /// The heading Discord lists them under, with its size, such as
    /// `Online — 12`. Matrix members are grouped by `role` instead.
    pub group: Option<String>,
    /// The address of the picture of the role their group is, and of the
    /// highest of their roles that has one, which a member list draws by
    /// the group's heading and by their name.
    pub group_icon: Option<Arc<str>>,
    pub role_icon: Option<Arc<str>>,
    /// Whether they're around; Matrix members have no presence here.
    pub presence: Option<Presence>,
    /// The RGB colour of their name, from their highest coloured Discord role,
    /// and where its gradient ends when that role's name is one.
    pub color: Option<u32>,
    pub color_end: Option<(u32, Option<u32>)>,
    /// Their custom status, else what they're doing, from Discord, and
    /// what they're doing in full.
    pub activity: Option<String>,
    pub activities: Activities,
    /// Their Discord roles' ids, as far as they're known, shared with what
    /// learned them; empty for Matrix. See [`crate::application::Application::server_roles`].
    pub roles: Arc<[String]>,
    /// When their Discord timeout ends, in Unix milliseconds, while they're
    /// timed out as far as Yapfast knows.
    pub timed_out_until: Option<u64>,
    /// The server tag they wear by their name, on Discord.
    pub tag: Option<ServerTag>,
    /// Since when they've boosted the Discord server, in Unix milliseconds,
    /// while they do.
    pub boosting_since: Option<u64>,
}

/// Someone to start a DM with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contact {
    /// Their Discord or Matrix user id.
    pub id: String,
    pub name: String,
    /// The address of their avatar; see [`DiscordCommand::Pictures`].
    pub avatar: Option<String>,
    /// Who they are to this account, such as "Discord friend", or their Matrix id.
    pub detail: String,
    pub discord: bool,
}

/// A role or group a message can mention, such as a Discord role or @everyone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MentionGroup {
    pub name: String,
    /// How a message says it on its network, such as `<@&20>` or `@everyone`.
    pub mention: String,
    /// The RGB colour of the role.
    pub color: Option<u32>,
    /// A channel, which `#` mentions, rather than a role or group.
    pub channel: bool,
    /// A voice channel, which the suggestions mark with a speaker.
    pub voice: bool,
}

/// Whether a Discord member is around, as their status dot shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Presence {
    Online,
    /// Online, and only on a phone.
    Mobile,
    Idle,
    DoNotDisturb,
    Offline,
}

/// The presence a Discord account can select.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AccountPresence {
    #[default]
    Online,
    Idle,
    DoNotDisturb,
    Invisible,
}

impl AccountPresence {
    pub fn from_wire(status: &str) -> Option<Self> {
        match status {
            "online" => Some(Self::Online),
            "idle" => Some(Self::Idle),
            "dnd" => Some(Self::DoNotDisturb),
            "invisible" => Some(Self::Invisible),
            _ => None,
        }
    }

    pub fn as_wire(self) -> &'static str {
        match self {
            Self::Online => "online",
            Self::Idle => "idle",
            Self::DoNotDisturb => "dnd",
            Self::Invisible => "invisible",
        }
    }

    pub fn indicator(self) -> Presence {
        match self {
            Self::Online => Presence::Online,
            Self::Idle => Presence::Idle,
            Self::DoNotDisturb => Presence::DoNotDisturb,
            Self::Invisible => Presence::Offline,
        }
    }
}

pub struct RoomIndex {
    pub rooms: Vec<ChatRoom>,
    pub servers: Vec<ChatServer>,
}

/// Where a message is in the SDK's persistent send queue.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Delivery {
    #[default]
    Sent,
    Sending,
    /// Percentage of attachment bytes supplied to the upload requests.
    Uploading(u8),
    /// A connection problem paused the queue; Yapfast sends it when the connection returns.
    Waiting,
    /// The server refused it; it stays until the user retries or cancels it.
    Failed,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reply {
    pub author: String,
    /// The address of the author's avatar, where the network gives one; see
    /// [`DiscordCommand::Pictures`].
    pub avatar: Option<String>,
    pub body: String,
    /// The original includes an image attachment, with or without a caption.
    pub has_image: bool,
    /// The Discord custom emoji in `body`, which show as pictures once their
    /// pictures arrive.
    pub emoji: Vec<CustomEmoji>,
    /// The original message's item, to jump to it; none when it's gone.
    pub item: Option<String>,
    /// The author's role colour, where the network gives one.
    pub color: Option<u32>,
    /// The author's server tag, which Discord's quote shows after the name.
    pub tag: Option<ServerTag>,
}

/// Who used which Discord app command a message answers, as the line
/// above it says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsedCommand {
    /// Who used it, by name in the conversation, and Matrix-style user id,
    /// which opens their card.
    pub user: String,
    pub sender: String,
    /// The address of their avatar; see [`DiscordCommand::Pictures`].
    pub avatar: Option<String>,
    /// Their role colour, where the network gives one.
    pub color: Option<u32>,
    /// The command as the line names it: `/name sub` for a slash command,
    /// its name for one used from a person's or message's menu.
    pub name: String,
    /// A slash command, which clicking puts in the composer for its picker
    /// to find: its name without the `/` or its subcommands.
    pub slash: Option<String>,
    /// The person a command from their menu was used on, by name.
    pub target: Option<String>,
}

/// A Discord thread a message leads to: the one started from it, or that
/// its notice names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadLink {
    /// The thread's room id, which [`crate::application::Action::Open`] opens.
    pub room: String,
    pub name: String,
    /// Its messages after the first, when Yapfast knows.
    pub messages: Option<u64>,
    pub archived: bool,
    /// Its newest message, while Yapfast knows it.
    pub recent: Option<RecentMessage>,
    /// When it was last active, in Unix milliseconds: its newest message's
    /// time, else its own start.
    pub active_ms: u64,
}

/// A Discord thread as a channel's list of its threads shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ListedThread {
    /// Its room id, which [`crate::application::Action::Open`] opens.
    pub room: String,
    pub name: String,
    pub private: bool,
    /// This account is in it.
    pub joined: bool,
    pub archived: bool,
    /// The snowflake of its newest message, else its own: lists order by it.
    pub last: u64,
    /// When it was last active, in Unix milliseconds.
    pub active_ms: u64,
    /// Who started it, as an archived thread's row says.
    pub owner: Option<ThreadPerson>,
    /// Its newest message, as an active thread's row shows it.
    pub recent: Option<RecentMessage>,
    /// How many are in it, as Discord counts them: up to 50.
    pub members: u32,
    /// The avatars of a few of them.
    pub member_avatars: Vec<String>,
    /// A forum post's tags, by id, and whether it's pinned to the top.
    pub tags: Vec<String>,
    pub pinned: bool,
    /// Its messages after the first, as Discord counts them.
    pub replies: u64,
    /// This account opened it, and has messages there to read.
    pub opened: bool,
    pub unread: bool,
    /// When it started, in Unix milliseconds.
    pub created_ms: u64,
}

/// A forum post's first message, as its card shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct PostStarter {
    pub author: ThreadPerson,
    /// Its text on one line, mentions and custom emoji as text.
    pub text: String,
    /// The reaction most given, and how many gave it.
    pub reaction: Option<(ShownEmoji, u64)>,
    /// The address of its first picture, as a thumbnail, and whether it's a
    /// spoiler.
    pub picture: Option<String>,
    pub spoiler: bool,
}

/// Forum posts' first messages, by room id; none where it was deleted.
pub type PostStarters = Vec<(String, Option<PostStarter>)>;

/// An emoji as a forum shows it on a tag or a reaction: a Unicode one's
/// text, or the address of a custom one's picture, with its name.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ShownEmoji {
    pub text: String,
    pub picture: Option<String>,
}

/// A tag a Discord forum's posts may take.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ForumTag {
    pub id: String,
    pub name: String,
    pub emoji: Option<ShownEmoji>,
    /// Only those who manage threads may give it.
    pub moderated: bool,
}

/// Someone a thread's row names.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ThreadPerson {
    pub name: String,
    pub avatar: String,
    /// Their role colour, when they have one.
    pub color: Option<u32>,
}

/// A thread's newest message, as its row shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct RecentMessage {
    pub author: ThreadPerson,
    /// The server tag its author wears, which a message's thread card shows
    /// after the name.
    pub tag: Option<ServerTag>,
    /// Its text on one line, mentions and custom emoji as text.
    pub text: String,
}

/// A Discord custom emoji, which shows as `text` until its picture arrives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CustomEmoji {
    /// Its name between colons, such as `:pog:`, as message bodies and
    /// reaction keys show it.
    pub text: String,
    pub id: String,
    pub animated: bool,
    /// Whether this account may use it in the room it is looking at: Nitro
    /// reaches every server's, and animated ones; without it, only the room's
    /// own server's still ones. The emoji picker shows the others greyed, as
    /// Discord's does.
    pub usable: bool,
    /// The address of its picture; see [`DiscordCommand::Pictures`].
    pub picture: String,
}

/// A message a search found, and the room it's in.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SearchHit {
    pub room: String,
    pub message: ChatMessage,
    /// A thread it's in that isn't listed, as Discord sent it with the
    /// results: its name, and its channel's room id.
    pub thread: Option<(String, Option<String>)>,
}

/// A room's unread messages, as the inbox's Unreads tab shows them: the
/// oldest first, and whether more came after them than it shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UnreadPage {
    pub messages: Vec<ChatMessage>,
    pub more: bool,
}

/// What a request for this account's recent mentions asks Discord for, as
/// its Mentions inbox's filter menu sets it: whether @everyone and @here
/// mentions count (`everyone`), whether role mentions do (`roles`), and
/// with a server's id, only that server's (`guild_id`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MentionsQuery {
    pub everyone: bool,
    pub roles: bool,
    pub server: Option<String>,
}

impl Default for MentionsQuery {
    /// As Discord's client asks before its filter changes: every kind,
    /// from every server.
    fn default() -> Self {
        Self {
            everyone: true,
            roles: true,
            server: None,
        }
    }
}

impl MentionsQuery {
    /// Whether it may list a mention `before` didn't: a kind turned back on,
    /// or a server's limit lifted or moved.
    pub fn widens(&self, before: &MentionsQuery) -> bool {
        (self.everyone && !before.everyone)
            || (self.roles && !before.roles)
            || (before.server.is_some() && self.server != before.server)
    }
}

/// The order a search's results come in, as its Sort menu offers them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SearchSort {
    #[default]
    Newest,
    Oldest,
    Relevant,
}

/// What a search came to.
#[derive(Clone, Debug, PartialEq)]
pub enum Searched {
    /// A page of the messages found, and how many in all, which may grow
    /// while Discord is still `indexing_older` messages; `words` are what
    /// Discord was asked to find, without the filters.
    Page {
        total: u32,
        hits: Vec<SearchHit>,
        words: String,
        indexing_older: bool,
    },
    /// Discord is indexing what's searched: it'll be asked `again`, or it
    /// was asked as often as its client asks.
    Indexing { again: bool },
}

/// A Discord channel's topic, as its header shows it: Markdown with
/// mentions by name, as a message's body is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Topic {
    pub body: String,
    pub mentions: Vec<crate::mention::Mentioned>,
    pub emoji: Vec<CustomEmoji>,
}

/// The size custom emoji pictures are downloaded at: enough for text's emoji on
/// a doubled display, and for a message of nothing but emoji.
pub const EMOJI_PICTURE_SIZE: u32 = 64;

/// A server's custom emoji that this account may use where it's writing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmojiSet {
    /// The server, by its server id.
    pub id: String,
    pub server: String,
    /// The address of the server's icon; see [`ChatServer::icon`].
    pub icon: Option<String>,
    pub emoji: Vec<CustomEmoji>,
}

/// `text` with each `:name:` of a usable custom emoji, outside code, in Discord's
/// form, `<:name:id>`. The first emoji of a name wins.
pub fn wire_emoji(text: &str, usable: &[CustomEmoji]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut code = false;
    let mut rest = text;
    while let Some(next) = rest.chars().next() {
        if next == '`' {
            code = !code;
        }
        if !code
            && next == ':'
            && !out.ends_with('<')
            && !out.ends_with("<a")
            && let Some(end) = rest[1..].find(':')
            && let name = &rest[1..1 + end]
            && name.len() >= 2
            && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            && let Some(emoji) = usable
                .iter()
                .find(|emoji| emoji.text[1..emoji.text.len() - 1] == *name)
        {
            let animated = if emoji.animated { "a" } else { "" };
            let _ = write!(out, "<{animated}:{name}:{}>", emoji.id);
            rest = &rest[end + 2..];
            continue;
        }
        out.push(next);
        rest = &rest[next.len_utf8()..];
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reaction {
    pub key: String,
    pub count: usize,
    pub mine: bool,
}

/// Someone who reacted to a message, as a list of them shows them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reactor {
    /// Their user id.
    pub id: String,
    /// Their name where the message is.
    pub name: String,
    /// Their username, or Matrix id; empty when it's their name.
    pub username: String,
    /// Their avatar's address; empty for none.
    pub avatar: String,
    /// It's this account.
    pub me: bool,
}

/// A decoded, size-limited preview. Yapfast never hands undecoded media to the UI.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// The picture, or an animation's first frame.
    pub rgba: Pixels,
    /// What moves; none for a still.
    pub animation: Option<Animation>,
}

/// A picture's pixels. Once the UI has said how to make its own buffers
/// ([`set_pixel_buffers`]), they're made in one, in its format, which it shows
/// without a copy; until then, and without a UI, they're a plain vector of
/// straight RGBA. Anything leaving Yapfast takes [`Pixels::straight_rgba`].
pub struct Pixels(Storage);

enum Storage {
    Ready(Box<dyn PixelBuffer>),
    #[cfg(feature = "discord")]
    Icon(Box<Icon>),
}

/// A small icon usually needs just one fitted copy in the window. Give
/// its first fit the decoded pixels. A second size, a profile colour or
/// a full-size view promotes it to a permanent full-size buffer instead.
#[cfg(feature = "discord")]
struct Icon {
    source: std::sync::Mutex<IconSource>,
    full: std::sync::OnceLock<Pixels>,
}

#[cfg(feature = "discord")]
struct IconSource {
    first: Option<Pixels>,
    png: Box<[u8]>,
}

#[cfg(feature = "discord")]
impl Icon {
    fn full(&self) -> &Pixels {
        self.full.get_or_init(|| {
            let mut source = self.source.lock().unwrap();
            let png = std::mem::take(&mut source.png);
            source.first.take().unwrap_or_else(|| {
                // The very same immutable, size-checked 128 px PNG already
                // decoded on the worker. No disk or network access here.
                decode_picture(&png, ICON_SIDE, ICON_SIDE)
                    .expect("previously decoded icon")
                    .rgba
            })
        })
    }
}

/// Memory a picture's pixels live in.
pub trait PixelBuffer: std::any::Any + Send + Sync {
    fn bytes(&self) -> &[u8];

    /// The pixels as straight RGBA, whatever format the buffer keeps.
    fn straight_rgba(&self) -> Vec<u8> {
        self.bytes().to_vec()
    }
}

impl PixelBuffer for Vec<u8> {
    fn bytes(&self) -> &[u8] {
        self
    }
}

/// Makes a buffer for a `width` by `height` picture holding `rgba`.
pub type MakePixels = fn(u32, u32, Vec<u8>) -> Box<dyn PixelBuffer>;

static MAKE_PIXELS: std::sync::OnceLock<MakePixels> = std::sync::OnceLock::new();

/// Makes every picture's pixels with `make` from now on.
pub fn set_pixel_buffers(make: MakePixels) {
    let _ = MAKE_PIXELS.set(make);
}

impl Pixels {
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Self {
        Self(Storage::Ready(match MAKE_PIXELS.get() {
            Some(make) => make(width, height, rgba),
            None => Box::new(rgba),
        }))
    }

    fn inner(&self) -> &dyn PixelBuffer {
        match &self.0 {
            Storage::Ready(pixels) => pixels.as_ref(),
            #[cfg(feature = "discord")]
            Storage::Icon(icon) => icon.full().inner(),
        }
    }

    /// The decoded source of a scaled copy. Call only on a cache miss.
    pub fn take_for_fit(&self) -> Option<Self> {
        #[cfg(feature = "discord")]
        if let Storage::Icon(icon) = &self.0 {
            return icon.source.lock().unwrap().first.take();
        }
        None
    }

    /// The buffer the pixels are in, when it's a `T`.
    pub fn buffer<T: PixelBuffer>(&self) -> Option<&T> {
        (self.inner() as &dyn std::any::Any).downcast_ref()
    }

    /// A copy as straight RGBA, as files, the clipboard and notifications
    /// take pictures: the UI's own buffers may keep another byte order.
    pub fn straight_rgba(&self) -> Vec<u8> {
        self.inner().straight_rgba()
    }
}

impl Default for Pixels {
    fn default() -> Self {
        Self(Storage::Ready(Box::new(Vec::new())))
    }
}

impl std::ops::Deref for Pixels {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        self.inner().bytes()
    }
}

impl std::fmt::Debug for Pixels {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "Pixels({} bytes)", self.len())
    }
}

impl PartialEq for Pixels {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}

impl Eq for Pixels {}

/// An animation, kept as its file and decoded a frame at a time as it shows:
/// decoded whole, a few seconds of a GIF take tens of megabytes.
#[derive(Debug, PartialEq, Eq)]
pub struct Animation {
    /// How long each frame shows, in milliseconds.
    pub delays: Vec<u32>,
    /// How many times its file says it plays, before holding its last frame;
    /// 0 for ever.
    pub plays: u32,
    file: AnimationFile,
    format: AnimationFormat,
}

/// Where an animation's file is: in memory, or on disk, where Yapfast keeps
/// the pictures it downloaded, and where it takes no memory.
#[derive(Debug, PartialEq, Eq)]
enum AnimationFile {
    Memory(Arc<[u8]>),
    Disk(PathBuf),
    /// As Discord's cache keeps it, perhaps encrypted.
    #[cfg(feature = "discord")]
    Kept(yapfast_discord::cache::KeptPicture),
}

impl AnimationFile {
    /// `data`, or `kept` when that's its file.
    fn of(data: &[u8], kept: Option<&std::path::Path>) -> Self {
        kept.map_or_else(
            || Self::Memory(Arc::from(data)),
            |file| Self::Disk(file.to_owned()),
        )
    }

    fn open(&self) -> Option<AnimationReader> {
        match self {
            Self::Memory(data) => Some(AnimationReader::Memory(std::io::Cursor::new(data.clone()))),
            Self::Disk(path) => std::fs::File::open(path)
                .inspect_err(|error| tracing::debug!(%error, "could not read an animation"))
                .ok()
                .map(|file| AnimationReader::Disk(std::io::BufReader::new(file))),
            #[cfg(feature = "discord")]
            Self::Kept(kept) => kept
                .open()
                .inspect_err(|error| tracing::debug!(%error, "could not read an animation"))
                .ok()
                .map(|file| AnimationReader::Kept(std::io::BufReader::new(file))),
        }
    }
}

/// An animation's file, read from the start.
pub(crate) enum AnimationReader {
    Memory(std::io::Cursor<Arc<[u8]>>),
    Disk(std::io::BufReader<std::fs::File>),
    #[cfg(feature = "discord")]
    Kept(std::io::BufReader<yapfast_discord::cache::KeptReader>),
}

impl std::io::Read for AnimationReader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Self::Memory(reader) => reader.read(buffer),
            Self::Disk(reader) => reader.read(buffer),
            #[cfg(feature = "discord")]
            Self::Kept(reader) => reader.read(buffer),
        }
    }
}

impl std::io::BufRead for AnimationReader {
    fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
        match self {
            Self::Memory(reader) => reader.fill_buf(),
            Self::Disk(reader) => reader.fill_buf(),
            #[cfg(feature = "discord")]
            Self::Kept(reader) => reader.fill_buf(),
        }
    }

    fn consume(&mut self, amount: usize) {
        match self {
            Self::Memory(reader) => reader.consume(amount),
            Self::Disk(reader) => reader.consume(amount),
            #[cfg(feature = "discord")]
            Self::Kept(reader) => reader.consume(amount),
        }
    }
}

impl std::io::Seek for AnimationReader {
    fn seek(&mut self, to: std::io::SeekFrom) -> std::io::Result<u64> {
        match self {
            Self::Memory(reader) => reader.seek(to),
            Self::Disk(reader) => reader.seek(to),
            #[cfg(feature = "discord")]
            Self::Kept(reader) => reader.seek(to),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AnimationFormat {
    Gif,
    Png,
    WebP,
    #[cfg(feature = "discord")]
    Video,
    #[cfg(feature = "discord")]
    Lottie,
}

impl Picture {
    /// An animation's frames from the first, as RGBA at the picture's size,
    /// each decoded as it's taken; none for a still.
    pub fn frames(&self) -> Box<dyn Iterator<Item = Vec<u8>>> {
        let Some(animation) = &self.animation else {
            return Box::new(std::iter::empty());
        };
        let (width, height) = (self.width, self.height);
        let Some(file) = animation.file.open() else {
            return Box::new(std::iter::empty());
        };
        let frames: Box<dyn Iterator<Item = Vec<u8>>> = match animation.format {
            #[cfg(feature = "discord")]
            AnimationFormat::Lottie => {
                let frames = match file {
                    // The JSON held already, rather than a copy of it.
                    AnimationReader::Memory(data) => {
                        crate::lottie::Frames::new(data.get_ref(), width, height)
                    }
                    file => {
                        use std::io::Read;
                        let mut data = Vec::new();
                        file.take(crate::lottie::MAX_BYTES as u64 + 1)
                            .read_to_end(&mut data)
                            .ok()
                            .and_then(|_| crate::lottie::Frames::new(&data, width, height))
                    }
                };
                match frames {
                    Some(frames) => Box::new(frames),
                    None => Box::new(std::iter::empty()),
                }
            }
            #[cfg(feature = "discord")]
            AnimationFormat::Video => crate::video::frames(file, width, height),
            format => match image_frames(file, format) {
                Some((_, frames)) => Box::new(
                    frames
                        .map_while(Result::ok)
                        .map(move |frame| shrink(frame.into_buffer(), width, height)),
                ),
                None => Box::new(std::iter::empty()),
            },
        };
        Box::new(frames.take(animation.delays.len()))
    }

    /// Reads an animation's frames from `kept` from now on, rather than
    /// keeping its bytes in memory: `kept` is the picture it was decoded
    /// from, kept on disk. One of another size isn't, and is left alone.
    #[cfg(feature = "discord")]
    pub fn read_from(&mut self, kept: yapfast_discord::cache::KeptPicture) {
        let Some(animation) = &mut self.animation else {
            return;
        };
        let AnimationFile::Memory(data) = &animation.file else {
            return;
        };
        if kept.length() == Some(data.len() as u64) {
            animation.file = AnimationFile::Kept(kept);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attachment {
    pub name: String,
    pub size: Option<u64>,
    pub image: bool,
    /// The full image's width and height, when the sender said.
    pub dimensions: Option<(u32, u32)>,
    pub preview: Option<Arc<Picture>>,
    /// The preview could not be downloaded or decoded; the file can still be saved.
    pub preview_failed: bool,
    pub placement: Placement,
    /// Came from one of the message's embeds (such as a linked image or GIF),
    /// rather than an uploaded file, so suppressing embeds removes it.
    pub from_embed: bool,
    /// Marked as a spoiler: its picture is covered until clicked.
    pub spoiler: bool,
    /// A video that plays in place of its picture, which is its poster:
    /// [`Command::PlayVideo`].
    pub video: bool,
    /// A sound file, such as an MP3 or a WAV, that plays in its card as a
    /// video without pictures: [`Command::PlayVideo`].
    pub audio: bool,
    /// A GIF that can be a favourite: a linked one, or an attached `.gif`.
    pub gif: Option<Gif>,
    /// Its address on the web, which Copy Link and Open Link give, and from
    /// which [`Command::CopyAttachment`] copies its picture. Only Discord's
    /// attachments have one.
    pub url: Option<Arc<str>>,
    /// Its alt text, which a screen reader reads in place of the picture.
    pub description: Option<String>,
}

/// What [`Command::Video`] tells the video playing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum VideoCommand {
    /// Play, from the start once it ended.
    Play,
    Pause,
    /// Move to this many milliseconds in.
    Seek(u64),
    /// Draw it to fit this many pixels, as when the window grows.
    Size {
        width: u32,
        height: u32,
    },
    Mute(bool),
    /// Play it this loud, from 0 to 1 as the slider stands, unmuted; 0
    /// mutes it, keeping the level it had.
    Volume(f32),
    Stop,
}

/// The room of the video of a quest, which plays in the Quests screen and
/// belongs to no conversation; its item is the quest's id.
pub const QUEST_VIDEO_ROOM: &str = "quests";

/// The video playing in the conversation view.
#[derive(Clone, Debug)]
pub struct Video {
    pub room: String,
    pub item: String,
    /// Its attachment's index in the item's attachments.
    pub index: usize,
    /// A sound file, which has no pictures: its time comes as `played_ms`
    /// rather than with its frames.
    pub audio: bool,
    /// Its pictures, while it plays.
    pub frames: Option<Arc<crate::frames::Frames>>,
    /// How far a sound file has played, in milliseconds, as its worker
    /// says a few times a second.
    pub played_ms: Option<u64>,
    /// How long it plays, once the file says.
    pub duration_ms: Option<u64>,
    /// Its pictures' full width and height, once its file opens.
    pub size: Option<(u32, u32)>,
    /// Until its file opens.
    pub loading: bool,
    pub playing: bool,
    /// It played to its end.
    pub ended: bool,
    /// It has sound that plays.
    pub sound: bool,
    pub muted: bool,
    /// How loud it plays unmuted, from 0 to 1 as the slider stands.
    pub volume: f32,
    /// Why it stopped, for the person.
    pub error: Option<String>,
}

/// A voice message's recording as its sender's client described it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VoiceMessage {
    /// How long it plays, in milliseconds.
    pub duration_ms: u64,
    /// How loud it is along its length, from 0 to 255.
    pub waveform: Arc<[u8]>,
}

/// The voice message playing, or paused, in the conversation view.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VoicePlayback {
    pub room: String,
    pub item: String,
    /// Until its file downloads.
    pub loading: bool,
    pub playing: bool,
    /// How far it has played, in milliseconds.
    pub position_ms: u64,
    /// Why it stopped, for the person.
    pub error: Option<String>,
}

/// How fast and loud voice messages play, as the person last chose while
/// Yapfast runs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VoiceTuning {
    /// 1, 1.5 or 2 times as fast, at the same pitch.
    pub speed: f32,
    /// From 0 to 1 as the slider stands, kept while muted.
    pub volume: f32,
    pub muted: bool,
}

impl Default for VoiceTuning {
    fn default() -> Self {
        Self {
            speed: 1.0,
            volume: 1.0,
            muted: false,
        }
    }
}

/// Where an attachment's picture shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Placement {
    /// With the message's files and images.
    #[default]
    Message,
    /// Large, in the message's embed at this index.
    Embed(usize),
    /// Small, beside the text of the embed at this index.
    Thumbnail(usize),
    /// On its own, without a frame: a Discord sticker.
    Sticker,
    /// In the Discord component row with this slot: [`CardRow::Media`], or
    /// beside a section's text, [`Beside::Thumbnail`].
    Component(usize),
}

/// A Discord link preview or bot card. Empty texts are left out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Embed {
    /// The RGB colour of the bar down its side.
    pub color: Option<u32>,
    /// The site, such as "YouTube".
    pub provider: String,
    pub author: String,
    pub title: String,
    /// Where the title leads.
    pub url: String,
    /// Markdown.
    pub description: String,
    pub fields: Vec<EmbedField>,
    pub footer: String,
    /// Its large picture is a video's poster, which opens `url`.
    pub video: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmbedField {
    pub name: String,
    /// Markdown.
    pub value: String,
    /// Shares a row with the inline fields beside it.
    pub inline: bool,
}

/// A Discord message's container of components, or a run of components
/// outside one, which shows without a frame.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Card {
    pub framed: bool,
    /// The RGB colour of a container's accent bar.
    pub color: Option<u32>,
    pub rows: Vec<CardRow>,
    /// Came from a `type: "components"` link-preview embed rather than top-level
    /// message components.
    pub from_embed: bool,
    /// The link was inside a spoiler, which covers the entire card.
    pub spoiler: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CardRow {
    /// Markdown, and what a section shows beside it.
    Text {
        text: String,
        beside: Option<Beside>,
    },
    /// The attachments placed [`Placement::Component`] with this slot: a
    /// gallery's pictures, or a file.
    Media(usize),
    /// A gap, and with `divider` a line across it.
    Separator {
        divider: bool,
        large: bool,
    },
    Buttons(Vec<CardButton>),
    /// A menu, by what it shows before it's opened.
    Select {
        text: String,
        disabled: bool,
        kind: u64,
        custom_id: String,
        options: Vec<CardOption>,
        defaults: Vec<String>,
        channel_types: Vec<u64>,
        min_values: u64,
        max_values: u64,
    },
    /// Components of a kind Yapfast can't show.
    Unknown,
}

/// What a section shows beside its text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Beside {
    /// The picture placed [`Placement::Component`] with this slot.
    Thumbnail(usize),
    Button(CardButton),
}

/// An app's button. Only a link's does anything in Yapfast: the others
/// would ask the app, which Yapfast can't yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardButton {
    /// Its emoji, a custom one by `:name:`, then its label.
    pub label: String,
    pub style: ButtonStyle,
    /// Where a link button leads.
    pub url: Option<String>,
    /// What its app knows it by, when using it asks the app.
    pub custom_id: Option<String>,
    /// What a premium button offers in its app's store.
    pub sku_id: Option<String>,
    pub disabled: bool,
}

/// An option of a select menu in an app's message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardOption {
    pub label: String,
    pub value: String,
    pub description: Option<String>,
    pub default: bool,
    /// Shown before its label: the emoji itself, or a custom one by
    /// `:name:`.
    pub emoji: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonStyle {
    Primary,
    Secondary,
    Success,
    Danger,
    Link,
    Premium,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ForwardOrigin {
    /// The conversation the original message was sent in (its room id).
    pub room: String,
    /// The original message's timeline item (`d:{id}` on Discord).
    pub item: String,
    /// When the original message was sent, in seconds since the Unix epoch;
    /// zero when unknown.
    pub timestamp: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChatMessage {
    /// Stable row key across the local echo and its remote event.
    pub id: String,
    /// The timeline item that actions apply to: `e:` event ID or `t:` transaction ID.
    pub item: String,
    /// The Discord app that owns interactive components, when one is known.
    pub application_id: Option<String>,
    /// The Discord interaction it answers, by its id.
    pub interaction: Option<String>,
    /// The command whose answer it is, which shows above it as Discord's
    /// "{user} used /{name}", when it doesn't quote a message instead.
    pub used: Option<Box<UsedCommand>>,
    pub flags: u64,
    pub author: String,
    /// The author's Matrix user ID, which tells apart people sharing a display name.
    pub sender: String,
    /// Its text hides what's between `||` until clicked, as Discord's does.
    pub spoilers: bool,
    /// The address of the author's avatar; see [`DiscordCommand::Pictures`].
    pub avatar: Option<String>,
    /// The address of the decoration the author wears around it, and how
    /// they draw their name.
    pub decoration: Option<Arc<str>>,
    pub style: Option<Arc<NameStyle>>,
    /// The RGB colour of the author's name, from their highest coloured
    /// Discord role.
    pub color: Option<u32>,
    /// The author's role colour's second colour, and its third for a
    /// holographic one, when it is a gradient.
    pub color_end: Option<(u32, Option<u32>)>,
    /// The author is a Discord bot or webhook.
    pub bot: bool,
    /// A Discord webhook sent it: the author is the name it gave.
    pub webhook: bool,
    /// The server tag the author wears by their name, on Discord.
    pub tag: Option<ServerTag>,
    /// Forwarded on Discord: its body, files and embeds are the original's.
    pub forwarded: bool,
    /// Where a forwarded message came from, when known, so the timeline can
    /// show its source and jump to the original.
    pub forward_origin: Option<ForwardOrigin>,
    /// The author joined the server in the last week, which Discord marks
    /// by their name as a new member.
    pub new_member: bool,
    /// When the author's Discord timeout ends, in Unix milliseconds, for an
    /// account that may time them out: Moderate Members and a higher role,
    /// as Discord's client asks before it marks their name with a clock.
    /// None for anyone else; it may have ended since.
    pub author_timed_out_until: Option<u64>,
    pub body: String,
    /// The link Discord leaves out of the text when it's all the text there
    /// is (an image linked on its own, whose picture shows instead): `body`
    /// is empty then, and this is what Discord holds.
    pub left_out: String,
    /// Each picture linked on its own, by its place in `attachments`, with
    /// the link it came from: what a plugin names to hide one, or show it as
    /// a sticker.
    pub linked: Vec<(usize, String)>,
    /// The body is Markdown source whose sender also sent formatting.
    pub formatted: bool,
    pub time: String,
    /// Seconds since the Unix epoch; zero when unknown.
    pub timestamp: u64,
    pub own: bool,
    pub edited: bool,
    pub deleted: bool,
    /// From someone this account blocked: it shows collapsed until asked for.
    pub blocked: bool,
    /// From someone this account ignored: it shows collapsed until revealed.
    pub ignored: bool,
    /// Mentions this account or a group it's in, other than as a reply to
    /// its message, or is its own naming it. The timeline highlights it.
    pub mentions_me: bool,
    /// How it calls on this account, if it does: what a Discord message
    /// that `mentions_me` is, so Mark Unread counts the kinds of the
    /// mentions it leaves. Other messages that `mentions_me` count as direct.
    pub mention_kind: Option<crate::mention::MentionKind>,
    /// Replies to this account's message, which the timeline highlights
    /// while it's new; see [`Self::highlighted`].
    pub replies_to_me: bool,
    pub delivery: Delivery,
    pub reply: Option<Reply>,
    pub reactions: Vec<Reaction>,
    /// Files and images, in the order the sender attached them, then the
    /// pictures of `embeds`. Matrix messages carry at most one.
    pub attachments: Vec<Attachment>,
    pub embeds: Vec<Embed>,
    /// A Discord app's buttons and menus, or for a message made of
    /// components, all it shows.
    pub cards: Vec<Card>,
    /// Who and what the body mentions, which it links to.
    pub mentions: Vec<crate::mention::Mentioned>,
    /// The Discord custom emoji its body and reactions show.
    pub emoji: Vec<CustomEmoji>,
    pub can_reply: bool,
    pub can_edit: bool,
    pub can_delete: bool,
    pub can_react: bool,
    /// A sent message whose content can be sent again to another conversation.
    pub can_forward: bool,
    /// Among its conversation's pinned messages.
    pub pinned: bool,
    /// This account may pin it, or unpin it: [`Command::Pin`].
    pub can_pin: bool,
    /// This account may suppress every embed on this Discord message for
    /// everyone in the channel: [`Command::SuppressEmbeds`].
    pub can_suppress_embeds: bool,
    /// The Discord thread it started, or that it tells of.
    pub thread: Option<Box<ThreadLink>>,
    /// The Discord poll it asks.
    pub poll: Option<Poll>,
    /// A Discord voice message's recording, its first attachment, which
    /// plays in place of a file card: [`Command::PlayVoiceMessage`].
    pub voice: Option<VoiceMessage>,
    /// What it tells of, when it's a notice in place of a message, such as
    /// Discord's that someone pinned one; its body says it after its
    /// author's name.
    pub notice: Option<Notice>,
}

/// A notice in place of a message, as Discord's client marks it: with an
/// icon, its author's name, and what it tells of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub kind: NoticeKind,
    /// What follows the author's name, such as "joined the server."
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoticeKind {
    /// Its author pinned a message, by item, which it links to.
    Pinned(Option<String>),
    Joined,
    ThreadStarted,
    Call,
    PollResult,
    /// Its author added `target` (`(user id, name)`) to a group DM (`group`) or thread.
    RecipientAdd {
        target: Option<(String, String)>,
        group: bool,
    },
    /// Its author left or removed `target` from a group DM (`group`) or thread.
    RecipientRemove {
        target: Option<(String, String)>,
        group: bool,
    },
    /// Its author renamed a group DM (`group`, empty when cleared), a
    /// thread, or a forum post (`post`).
    ChannelNameChange {
        name: String,
        group: bool,
        post: bool,
    },
    /// Its author changed a group DM's icon.
    ChannelIconChange,
}

/// A Discord poll as a message shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Poll {
    pub question: String,
    pub answers: Vec<PollAnswer>,
    /// When it closes, in seconds since the Unix epoch.
    pub expiry: Option<u64>,
    /// It takes votes no more: Discord counted them for the last time.
    pub finalized: bool,
    /// One may pick several answers.
    pub multiselect: bool,
    /// This account may close it now: its author.
    pub can_end: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PollAnswer {
    pub id: u64,
    pub text: String,
    /// Its emoji, as a reaction's key: the emoji itself, or `:name:` for a
    /// custom one, among the message's [`ChatMessage::emoji`].
    pub emoji: Option<String>,
    pub votes: usize,
    pub mine: bool,
}

/// A Discord poll to post.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NewPoll {
    pub question: String,
    pub answers: Vec<NewPollAnswer>,
    /// How long it takes votes, in hours.
    pub hours: u32,
    pub multiselect: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NewPollAnswer {
    pub text: String,
    /// The emoji itself, or a custom one's `name:id`, as a reaction takes it.
    pub emoji: Option<String>,
}

impl Poll {
    /// Whether it takes votes no more at `now`, in seconds since the Unix epoch.
    pub fn closed(&self, now: u64) -> bool {
        self.finalized || self.expiry.is_some_and(|expiry| expiry <= now)
    }

    /// This account voted.
    pub fn voted(&self) -> bool {
        self.answers.iter().any(|answer| answer.mine)
    }
}

impl ChatMessage {
    /// Whether the timeline highlights it: a mention always, as Discord's
    /// client does, and a reply to this account's message while it's `new`.
    pub fn highlighted(&self, new: bool) -> bool {
        self.mentions_me || (self.replies_to_me && new)
    }

    /// Custom emoji shown by this message's body, reactions and reply quote.
    pub fn all_emoji(&self) -> impl Iterator<Item = &CustomEmoji> {
        self.emoji
            .iter()
            .chain(self.reply.iter().flat_map(|reply| &reply.emoji))
    }
}

/// Whether `message` continues the group of the one `before` it, as
/// Discord groups them: the same person within seven minutes (timestamps
/// are seconds), not replying or answering a command, and no notice.
/// A webhook can speak for several people under one sender ID.
pub fn continues_group(before: &ChatMessage, message: &ChatMessage) -> bool {
    if before.notice.is_some() || message.notice.is_some() {
        return false;
    }
    fn sender(message: &ChatMessage) -> &str {
        if message.sender.is_empty() {
            &message.author
        } else {
            &message.sender
        }
    }
    if before.webhook != message.webhook
        || (message.webhook && (before.author != message.author || before.avatar != message.avatar))
    {
        return false;
    }
    let close = before.timestamp == 0
        || message.timestamp == 0
        || message.timestamp.abs_diff(before.timestamp) <= 7 * 60;
    message.reply.is_none() && message.used.is_none() && sender(before) == sender(message) && close
}

/// Where a timeline's new messages start: the index of the first after
/// `seen`, the message last read when it opened or its newest then. A
/// Discord message is after it by its snowflake, which holds even when
/// `seen` isn't loaded, and a Matrix one by its place. It's past the end
/// while `seen` isn't known, or the timeline doesn't have it.
pub fn first_new(messages: &[Arc<ChatMessage>], seen: Option<&str>) -> usize {
    let Some(seen) = seen else {
        return messages.len();
    };
    match crate::discord::item_order(seen) {
        Some(seen) => messages.iter().position(|message| {
            crate::discord::item_order(&message.item).is_some_and(|order| order > seen)
        }),
        None => messages
            .iter()
            .position(|message| message.item == seen)
            .map(|at| at + 1),
    }
    .unwrap_or(messages.len())
}

/// How loading history ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum History {
    /// It's in the timeline. With `start` the room's first message is
    /// loaded, so there's nothing before it; with `present` its newest is,
    /// so the timeline follows live messages. Without `present` it's a
    /// window of older messages, which live ones don't go in.
    Loaded { start: bool, present: bool },
    /// It failed, and [`Event::RoomError`] said why.
    Failed,
}

/// Which history a page loaded; see [`Event::HistoryLoaded`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    /// [`Command::Earlier`].
    Earlier,
    /// [`Command::Later`].
    Later,
    /// [`Command::Around`].
    Around,
    /// What's kept of a Discord channel shows, with its newest page on its way,
    /// which may bring messages newer than those: a "New" divider waits for it.
    Kept,
    /// The newest page of a Discord channel, as it opens or loads again:
    /// what shows of it by then is all there is.
    Latest,
}

pub enum Start {
    Restore,
    #[cfg(feature = "discord")]
    Discord(crate::discord_link::Connection),
    Login {
        homeserver: String,
        username: String,
        password: String,
    },
}

/// How a message goes, besides what it says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SendOptions {
    /// A reply that doesn't notify the person it replies to.
    pub quiet_reply: bool,
    /// A message that notifies nobody, as Discord's `@silent` sends it.
    pub silent: bool,
    /// Split long text, waiting this long between parts for channel slowmode.
    pub split_delay: Option<std::time::Duration>,
}

/// What the UI asks of the networks and voice. [`Command::route`] decides
/// which of them carries out each one.
#[derive(Clone)]
pub enum Command {
    Voice(voice::Command),
    /// For the linked Discord account alone.
    Discord(DiscordCommand),
    /// Show a room. Every network hears it, so each closes its own open room
    /// when another network's room opens.
    Open(String),
    /// Show a Discord thread, by room id, beside the open room, as Discord
    /// opens a thread from its channel; or with none, stop. Its timeline
    /// comes as the open room's does.
    Aside(Option<String>),
    /// Close the open room, on every network.
    CloseRoom,
    /// Queue a Markdown message, optionally replying to an item, with the
    /// files at `files`. Matrix sends each file as its own message, then the
    /// text.
    Send {
        room: String,
        body: String,
        reply: Option<String>,
        options: SendOptions,
        files: Vec<OutgoingFile>,
    },
    Edit {
        room: String,
        item: String,
        body: String,
    },
    /// Forward an item of the open room to `target`, then send `note` there
    /// as a message of its own, if any. On Discord, `silent` notifies
    /// nobody of either, as `@silent` does.
    Forward {
        request: u64,
        room: String,
        item: String,
        target: String,
        note: Option<String>,
        silent: bool,
    },
    React {
        room: String,
        item: String,
        key: String,
    },
    /// Who reacted to an item with `key`: up to `limit` of them, after the
    /// one with id `after`. [`Event::Reactors`] follows.
    Reactors {
        room: String,
        item: String,
        key: String,
        after: Option<String>,
        limit: u32,
    },
    /// Vote for `answers` of a Discord poll in place of this account's vote;
    /// none takes it back.
    Vote {
        room: String,
        item: String,
        answers: Vec<u64>,
    },
    /// Post a poll in a Discord conversation. [`Event::PollPosted`] follows.
    SendPoll {
        room: String,
        poll: NewPoll,
    },
    /// Close this account's Discord poll now.
    EndPoll {
        room: String,
        item: String,
    },
    /// Who voted for `answer` of a Discord poll, as [`Command::Reactors`]
    /// asks who reacted. [`Event::Reactors`] follows, with the answer's id
    /// as its key.
    Voters {
        room: String,
        item: String,
        answer: u64,
        after: Option<String>,
        limit: u32,
    },
    /// Remove someone else's reaction to an item, as a Discord moderator.
    RemoveReactor {
        room: String,
        item: String,
        key: String,
        user: String,
    },
    Delete {
        room: String,
        item: String,
    },
    /// Pin a Discord message to its channel's pinned messages, or unpin it.
    Pin {
        room: String,
        item: String,
        pinned: bool,
    },
    /// Suppresses all embeds on a Discord message for everyone in `room`.
    SuppressEmbeds {
        room: String,
        item: String,
    },
    Retry {
        room: String,
        item: String,
    },
    Cancel {
        room: String,
        item: String,
    },
    /// Save the attachment at `index` in an item's attachments.
    SaveAttachment {
        room: String,
        item: String,
        index: usize,
        path: PathBuf,
    },
    /// Download the picture of the attachment at `index` in an item's
    /// attachments, for the clipboard; it arrives as [`Event::Copied`].
    CopyAttachment {
        room: String,
        item: String,
        index: usize,
    },
    /// Download an image attachment at viewing size; it arrives as
    /// [`Event::Image`].
    ViewImage {
        request: u64,
        room: String,
        item: String,
        index: usize,
    },
    /// Play an attachment's video where its poster shows, at most `width`
    /// by `height` pixels, on `speakers`, stopping any other; it goes as
    /// [`Event::Video`].
    PlayVideo {
        room: String,
        item: String,
        index: usize,
        width: u32,
        height: u32,
        speakers: Option<String>,
    },
    /// Control the video playing.
    Video(VideoCommand),
    /// Play a voice message's recording on `speakers`, from where it was
    /// paused, or from the start in place of any other; it goes as
    /// [`Event::VoiceMessage`].
    PlayVoiceMessage {
        room: String,
        item: String,
        speakers: Option<String>,
        tuning: VoiceTuning,
    },
    /// Move a voice message to `at_ms` into its recording, playing or
    /// paused as it was; in place of any other, it loads to wait there
    /// paused on `speakers`.
    MoveVoiceMessage {
        room: String,
        item: String,
        at_ms: u64,
        speakers: Option<String>,
        tuning: VoiceTuning,
    },
    /// Pause the voice message playing.
    PauseVoiceMessage,
    /// Play the voice message playing as fast and loud as this says.
    TuneVoiceMessage(VoiceTuning),
    /// Look for people to start a DM with; each network answers with
    /// [`Event::People`].
    FindPeople {
        query: String,
    },
    /// Open the DM with someone [`Event::People`] found, starting it if there's none;
    /// [`Event::DmStarted`] follows.
    StartDm {
        id: String,
        discord: bool,
    },
    /// This account is typing in a room, or stopped. Backends tell others no more
    /// often than their network expects.
    Typing {
        room: String,
        typing: bool,
    },
    /// Mark a room read up to its newest message. Matrix sends a read
    /// receipt; Discord marks it read in Yapfast, and on Discord with `sync`.
    MarkRead {
        room: String,
        sync: bool,
    },
    /// Store a room's composer text in the encrypted session store; empty text clears it.
    SaveDraft {
        room: String,
        body: String,
    },
    /// Load the page of history before the room's oldest loaded message;
    /// [`Event::HistoryLoaded`] follows. A backend loads one page at a time
    /// per room, and answers at once when the first message is loaded.
    Earlier(String),
    /// Load the page after the newest message of a window of older
    /// messages, which [`Command::Around`] opened; [`Event::HistoryLoaded`]
    /// follows, and says when the window reached the newest message.
    Later(String),
    /// Show the messages around an item of the open room in place of its
    /// timeline: a window of older messages, unless it reaches the newest.
    /// [`Event::HistoryLoaded`] answers first; the timeline follows, the
    /// window or, when loading it failed, what was shown. Any page of
    /// history on its way is dropped.
    Around {
        room: String,
        item: String,
    },
    /// Show the room's newest messages again in place of a window of older
    /// ones, reusing those the backend kept where it can.
    Present(String),
    /// The timeline items in or near the viewport. Only their image previews
    /// need decoding; metadata for other loaded items stays available. While
    /// the timeline follows its newest message, `at_end`, a busy one lets go
    /// of its oldest; rows above go without moving it only then.
    VisibleMessages {
        room: String,
        items: Vec<String>,
        at_end: bool,
    },
    Recover(String),
    RefreshTrust,
    RetrySync,
    Logout,
}

/// A GIF Discord's picker found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Gif {
    /// The provider's id, which a pick is reported by.
    pub id: Option<String>,
    /// Its page, which a message sends and favourites are kept by.
    pub url: String,
    /// Its picture.
    pub src: String,
    /// The same picture as a `.gif`.
    pub gif_src: String,
    pub width: u32,
    pub height: u32,
}

/// A trending search term in the GIF picker, with a GIF of it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GifCategory {
    pub name: String,
    pub src: String,
}

/// A sticker the sticker picker offers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sticker {
    pub id: String,
    pub name: String,
    /// Discord's `format_type`: 1 PNG, 2 APNG, 3 Lottie, 4 GIF.
    pub format: u64,
    /// Its picture's address, at the size the picker's tiles show it.
    pub picture: String,
    /// This account may use it where it is looking: another server's sticker
    /// or Discord's own needs Nitro, which the picker marks with a lock.
    pub usable: bool,
    /// What its search matches besides the name: a server sticker's related
    /// emoji's name. A pack sticker's keywords are kept too, which Discord's
    /// search doesn't match.
    pub tags: String,
}

/// Stickers the picker lists under one heading: a server's own, or one of
/// Discord's default packs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StickerCollection {
    /// The pack's id, or a server's for its own stickers.
    pub id: String,
    pub name: String,
    pub stickers: Vec<Sticker>,
    /// A pack's cover sticker's id, whose picture is the pack's on the rail.
    pub cover: String,
}

/// How often a Discord server or channel was used: in all, and when lately,
/// in Unix milliseconds, oldest first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlaceUses {
    pub total: u32,
    pub recent: Vec<u64>,
}

/// The Discord account's favourite emoji and the emoji it uses, as all its
/// clients share them: each a custom emoji's id or a Unicode emoji's Discord
/// name, such as `skull_crossbones`; `None` for one not known, or in an update,
/// not changed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiscordEmojis {
    /// In the order the account favourited them.
    pub favorites: Option<Vec<String>>,
    pub used: Option<Vec<(String, PlaceUses)>>,
    /// Those it reacts with, which its clients count apart.
    pub reactions: Option<Vec<(String, PlaceUses)>>,
    /// The favourite stickers' ids, in the order the account favourited them.
    pub sticker_favorites: Option<Vec<String>>,
    /// The stickers it uses, by id.
    pub stickers_used: Option<Vec<(String, PlaceUses)>>,
}

/// A favourite GIF, as Discord's settings keep it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FavoriteGif {
    /// Its page, by which it's kept.
    pub url: String,
    /// The picture shown for it.
    pub src: String,
    /// The picture is a video rather than an image.
    pub video: bool,
    pub width: u32,
    pub height: u32,
    /// When it was added: one more than the newest before it.
    pub order: u32,
}

impl FavoriteGif {
    /// `gif` as a favourite after those `kept`, as Discord's client adds
    /// one: a video keeps its `.gif` instead, which every client shows.
    pub fn of(gif: &Gif, kept: &[Self]) -> Self {
        let video_src = gif.src.ends_with(".mp4") || gif.src.ends_with(".webm");
        let src = if video_src && !gif.gif_src.is_empty() && gif.gif_src != gif.src {
            gif.gif_src.clone()
        } else {
            gif.src.clone()
        };
        let image = [".webp", ".avif", ".gif"]
            .iter()
            .any(|extension| src.ends_with(extension));
        Self {
            url: gif.url.clone(),
            video: !image && video_src,
            src,
            width: gif.width,
            height: gif.height,
            order: kept.iter().map(|kept| kept.order).max().unwrap_or(0) + 1,
        }
    }
}

/// A public server shown on Discord's Server Discovery screen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiscoverableServer {
    pub id: String,
    pub name: String,
    pub description: String,
    pub icon: Option<String>,
    pub splash: Option<String>,
    pub members: u64,
    pub online: u64,
    pub vanity_url: Option<String>,
    pub verified: bool,
    pub partnered: bool,
}

/// One page of Server Discovery results.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiscoveryPage {
    pub guilds: Vec<DiscoverableServer>,
    pub total: u64,
}

/// What an invite to a Discord server shows before joining by it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InvitePreview {
    pub code: String,
    /// The server, by its server id, its name and the address of its icon.
    pub server: String,
    pub name: String,
    pub icon: Option<String>,
    /// The channel joining lands in, by its room id, its name, Discord's
    /// type of it, which joining names, and whether it's a voice channel.
    pub room: String,
    pub channel: String,
    pub channel_type: u64,
    pub voice: bool,
    /// How many members the server has, and how many are online, when
    /// Discord counts them.
    pub members: Option<u64>,
    pub online: Option<u64>,
}

/// What the card of a Discord server's emoji shows of it beyond the name and
/// icon Yapfast already has, as `GET /guilds/{guild.id}/preview` answers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerPreview {
    /// How many of its members are online, when Discord counts them.
    pub online: Option<u64>,
    /// Discover lists it, as the features it lists say.
    pub discoverable: bool,
}

/// What a server tag's card shows of the server it's from, as `GET
/// /guilds/{guild.id}/profile` answers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TagServer {
    pub name: String,
    /// The address of its icon, when it has one.
    pub icon: Option<String>,
    /// What it says of itself; empty without it.
    pub description: String,
    /// How many members it has, and how many are online, when Discord
    /// counts them.
    pub members: Option<u64>,
    pub online: Option<u64>,
    /// When it was made, from its id, in Unix milliseconds.
    pub created_ms: u64,
    /// The picture across its card's top, when it has one, and its accent
    /// colour, which fills the top without one.
    pub banner: Option<String>,
    pub color: Option<u32>,
    /// The words it describes itself with, each with its emoji, if any.
    pub traits: Vec<(String, String)>,
}

/// What Discord answered for a server tag's card: the server's profile, none
/// for a server that shows it only to its members, or why it failed.
pub type TagServerAnswer = Result<Option<TagServer>, String>;

/// A Discord server joined by an invite.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JoinedServer {
    /// The server, by its server id, and the channel the invite lands in,
    /// by its room id.
    pub server: String,
    pub room: String,
    /// Whether the server asks new members to fill in its form, such as
    /// accepting its rules, before they may talk.
    pub form: bool,
}

/// The services Discord's client offers to link, and their names and
/// colours; see `yapfast_discord::connected_apps`.
#[cfg(feature = "discord")]
pub use yapfast_discord::connected_apps::{
    ADDABLE as ADDABLE_SERVICES, service_colour, service_name,
};

/// An account on another service linked to the Discord account, as
/// Settings' Connected Apps lists it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LinkedAccount {
    /// The account's id on its service.
    pub id: String,
    /// The service, as Discord names it: `spotify`, `steam`.
    pub kind: String,
    pub name: String,
    pub verified: bool,
    /// Discord stopped trusting the link; it needs linking again.
    pub revoked: bool,
    /// Shown on the account's profile.
    pub on_profile: bool,
    /// What it does shows as the account's status.
    pub show_activity: bool,
    /// Whether its service can show what it does as a status at all.
    pub has_activity: bool,
}

/// An application the Discord account authorized.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AuthorizedApp {
    /// The authorization's id, which deauthorizing names.
    pub id: String,
    pub name: String,
    pub description: String,
    pub icon: Option<String>,
    /// What it may do, in the words of Discord's authorization page.
    pub permissions: Vec<String>,
    /// When it was authorized, in Unix milliseconds.
    pub authorized_ms: u64,
    pub terms_url: Option<String>,
    pub privacy_url: Option<String>,
}

/// What [`DiscordCommand::LoadConnectedApps`] found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConnectedApps {
    pub accounts: Vec<LinkedAccount>,
    pub apps: Vec<AuthorizedApp>,
}

/// What Discord returned for a server's onboarding and/or membership
/// verification flow.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OnboardingData {
    pub prompts: Vec<OnboardingPrompt>,
    pub responses: Vec<String>,
    pub verification: Option<VerificationForm>,
}

/// One onboarding question presented by a server.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OnboardingPrompt {
    pub id: String,
    pub title: String,
    pub single_select: bool,
    pub required: bool,
    pub in_onboarding: bool,
    pub options: Vec<OnboardingOption>,
}

/// One selectable answer to an [`OnboardingPrompt`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OnboardingOption {
    pub id: String,
    pub title: String,
    pub description: String,
    pub emoji: Option<ShownEmoji>,
}

/// A server's membership verification / rules screening form.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VerificationForm {
    pub version: Option<String>,
    pub description: Option<String>,
    pub fields: Vec<VerificationField>,
}

/// One field of a server's membership verification form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerificationField {
    pub kind: VerificationKind,
    pub label: String,
    pub required: bool,
    pub values: Vec<String>,
    pub choices: Vec<String>,
    pub answer: Option<VerificationAnswer>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VerificationKind {
    Terms,
    TextInput,
    Paragraph,
    MultipleChoice,
    Other(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VerificationAnswer {
    Terms(bool),
    Text(String),
    Choice(usize),
}

/// Onboarding answers sent back to Discord when submitting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OnboardingSubmission {
    pub responses: Vec<String>,
    pub prompts_seen: Vec<(String, u64)>,
    pub responses_seen: Vec<(String, u64)>,
    /// True when updating existing answers (`PUT`) rather than initial onboarding (`POST`).
    pub update: bool,
}

/// What a Discord server's scheduled event shows from its link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventPreview {
    /// The event and its server, by their Discord ids.
    pub event: String,
    pub guild: String,
    pub name: String,
    /// What the event says about itself, when it says anything.
    pub description: Option<String>,
    /// When it starts and ends, in Unix seconds.
    pub starts_at: u64,
    pub ends_at: Option<u64>,
    /// The channel it happens in, by its room id, or where it happens
    /// when it happens somewhere else.
    pub room: Option<String>,
    pub location: Option<String>,
    /// Who made the event, when Discord says, and how many people are
    /// interested, when it counts them.
    pub creator: Option<String>,
    pub interested_count: Option<u64>,
    /// The event is going on now, or has ended or was canceled.
    pub active: bool,
    pub over: bool,
    /// This account is interested in the event.
    pub interested: bool,
}

/// What a Discord gift, such as Nitro, shows before it is redeemed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GiftPreview {
    /// What the gift grants, such as "Nitro", and the name of the
    /// subscription plan it grants, when it is one.
    pub name: String,
    pub plan: Option<String>,
    /// Who made the gift, by the name Discord shows for them, when it
    /// says.
    pub gifter: Option<String>,
    /// This account has redeemed the gift already.
    pub redeemed: bool,
    /// Every use of the gift has been redeemed, by anyone.
    pub spent: bool,
    /// Only Discord can redeem the gift: it needs a payment source, or
    /// it's from a promotion. Yapfast offers its link in the browser.
    pub in_discord: bool,
}

impl GiftPreview {
    /// Whether this account may still redeem the gift here.
    pub fn redeemable(&self) -> bool {
        !self.redeemed && !self.spent && !self.in_discord
    }
}

/// A server an application could be added to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OAuthGuild {
    /// The server, by its Discord id, its name and its icon's address.
    pub id: String,
    pub name: String,
    pub icon: Option<String>,
    /// This account may add applications to the server.
    pub can_add: bool,
}

/// What authorizing a Discord application from its link shows first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OAuthPreview {
    /// The link's query, which names the dialog the preview is for.
    /// Authorizing reads the link again, so it sends what this shows.
    pub query: String,
    /// The application, what it says about itself, and its icon.
    pub name: String,
    pub about: Option<String>,
    pub icon: Option<String>,
    /// The bot the link would add, when it adds one.
    pub bot: Option<String>,
    /// What each scope it asks for lets it do, in the words of Discord's
    /// authorization page, and a bot's permissions in the server.
    pub wants: Vec<&'static str>,
    pub permissions: Option<u64>,
    /// It asks to control the person's Discord client (the `rpc` scope).
    pub controls_client: bool,
    /// This account authorized it for these scopes before.
    pub authorized: bool,
    /// Where Discord sends the person afterwards, for a sign-in flow.
    pub redirect: Option<String>,
    /// It installs to a server, whose picking the link may lock to
    /// `wanted_guild`; the servers it could go to.
    pub guild_install: bool,
    pub guild_locked: bool,
    pub wanted_guild: Option<String>,
    pub guilds: Vec<OAuthGuild>,
}

/// A use of a bot's control or form, as [`DiscordCommand::Interact`] sends
/// it; `discord_text` turns it into Discord's body.
#[derive(Clone, Debug, PartialEq)]
pub enum Interaction {
    /// A button clicked, or options picked in a select menu, under a message.
    Component {
        nonce: String,
        /// None in a DM.
        guild: Option<String>,
        channel: String,
        message: String,
        message_flags: u64,
        /// The message's `application_id`, or else its author's id, which a
        /// bot's user shares with its app, as Discord's client sends it.
        application: String,
        /// 2 for a button, 3 and 5-8 for the select menus.
        component_type: u64,
        custom_id: String,
        /// The options picked, for a select menu.
        values: Option<Vec<String>>,
    },
    /// A form a bot opened, submitted with what was entered.
    Modal {
        nonce: String,
        guild: Option<String>,
        channel: String,
        application: String,
        id: String,
        custom_id: String,
        /// A file upload's `values` are its files' places in `files`, as
        /// `"0"` for the first.
        components: serde_json::Value,
        /// The files its file uploads carry, which go in the same request.
        files: Vec<PathBuf>,
    },
}

impl Interaction {
    pub fn nonce(&self) -> &str {
        match self {
            Self::Component { nonce, .. } | Self::Modal { nonce, .. } => nonce,
        }
    }
}

/// An app command to run or to complete, with the options entered so far;
/// `discord_text/interactions.rs` sends it.
#[derive(Clone, Debug, PartialEq)]
pub struct CommandRun {
    pub nonce: String,
    pub room: String,
    pub application: String,
    /// The command as Discord's index gives it.
    pub command: Arc<serde_json::Value>,
    /// The options as `/interactions` takes them: `{type, name, value}`
    /// each, a subcommand or group as `{type: 1 or 2, name, options}`. A
    /// file option's `value` is its index in `files` as a string, `"0"`
    /// for the first. For an autocomplete, the option being typed has
    /// `focused: true`.
    pub options: serde_json::Value,
    /// The message or user a context-menu command acts on.
    pub target: Option<String>,
    /// The files of its attachment options, in order, which go in the same
    /// request: an attachment option's `value` is its file's place here, as
    /// `"0"`. An autocomplete sends none.
    pub files: Vec<PathBuf>,
}

/// What a plugin asks of the linked Discord account that is answered later,
/// once Discord or Spotify has: [`Event::PluginAnswered`] carries the answer
/// back under the plugin's own call.
#[cfg(feature = "plugins")]
#[derive(Clone, Debug)]
pub enum PluginAsk {
    /// Round 14b's calls Discord answers (`discord_text/plugin_more.rs`).
    More(crate::plugins::bridge::more_calls::MoreCall),
    /// `activity.set` and `activity.clear`.
    Activity(Option<Box<yapfast_plugin_api::account::ActivitySet>>),
    /// `profile.set`'s bio and pronouns; the custom status goes the way a
    /// person's does.
    Profile {
        bio: Option<String>,
        pronouns: Option<String>,
    },
    /// `messages.search`.
    Search(yapfast_plugin_api::account::SearchRequest),
    /// `account.sessions`.
    Sessions,
    /// `relationships.affinities`.
    Affinities(yapfast_plugin_api::account::AffinitiesRequest),
    /// `messages.get` and `messages.history` of a conversation the window
    /// doesn't hold.
    Messages {
        room: String,
        message: Option<String>,
        before: Option<String>,
        /// A page from after this message, going forward in time.
        after: Option<String>,
        limit: Option<usize>,
    },
    /// `servers.details`.
    ServerDetails { server: String },
    /// `servers.list`.
    Servers,
    /// `people.profile`, with what the open member list says they do.
    PersonProfile {
        person: String,
        server: Option<String>,
        activities: Activities,
    },
    /// `people.friends`, or `people.blocked`.
    Relations { blocked: bool },
    /// `gifs.favourites`.
    FavouriteGifs,
    /// `media.get` for a file the picture store doesn't hold.
    Media { url: String },
    /// `people.badges`.
    Badges {
        person: String,
        server: Option<String>,
    },
    /// `messages.voice`: a recording sent as a voice message.
    Voice {
        room: String,
        path: std::path::PathBuf,
        duration_ms: u64,
        waveform: String,
    },
    /// The `spotify.*` calls.
    Spotify(yapfast_plugin_api::account::SpotifyAction),
    /// `discord.invite`, by the invite's code.
    Invite { code: String },
    /// `discord.moderate`, checked: the server's and the member's Discord ids.
    Moderate(yapfast_plugin_api::call::Moderate),
    /// `servers.arrange`, checked: each entry a folder (its Discord id, name
    /// and colour) or one server, by its Discord id.
    Arrange(Vec<ArrangedEntry>),
}

/// One place of the server list `servers.arrange` writes: a folder by its
/// Discord id (empty for a server on its own), its name and colour, and its
/// servers' Discord ids.
#[cfg(feature = "plugins")]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ArrangedEntry {
    pub folder: String,
    pub name: Option<String>,
    pub color: Option<u32>,
    pub servers: Vec<String>,
}

/// Commands only the linked Discord account carries out.
#[derive(Clone)]
pub enum DiscordCommand {
    /// Says which rows of the open channel's member list are in view,
    /// `first` to `last` of its [`MemberRows`], so Discord sends those and
    /// the rows near them.
    MemberRows {
        room: String,
        first: usize,
        last: usize,
    },
    /// A command a plugin's call made: carried out as any other, its HTTP
    /// requests made for the plugin, so how they meet Discord's rate limits
    /// comes back as [`Event::PluginRate`].
    #[cfg(feature = "plugins")]
    ForPlugin {
        plugin: String,
        command: Box<Command>,
    },
    /// The activities [`Event::PluginPresence`] asked about, as the plugins
    /// left them, or `None` for them as they were.
    #[cfg(feature = "plugins")]
    PluginPresence {
        id: u64,
        activities: Option<serde_json::Value>,
    },
    /// Something a plugin asked that Discord or Spotify answers; see
    /// [`PluginAsk`].
    #[cfg(feature = "plugins")]
    PluginAsk {
        plugin: String,
        call: u64,
        ask: Box<PluginAsk>,
    },
    /// Fetches the Activity panel's feed; [`Event::ActivityFeed`] follows,
    /// and [`Event::ActivityFeedDue`] when it's time to ask again.
    ActivityFeed,
    /// Who of these people a channel's Activity panel may show;
    /// [`Event::ActivityPeople`] follows.
    ActivityPeople {
        room: String,
        users: Vec<Arc<str>>,
    },
    /// Downloads these pictures for the disk cache alone, decoding none and
    /// holding none in memory: what a start prefetches so that the picker's
    /// first look finds its emoji kept. See [`Pictures::prefetch`].
    PrefetchPictures(Vec<String>),
    /// Uses a bot's button or select menu, or submits the form it opened,
    /// as the person just did. [`Event::InteractionSucceeded`],
    /// [`Event::InteractionFailed`], [`Event::InteractionModal`] or, with no
    /// word from Discord, [`Event::InteractionSettled`] follows, by its nonce.
    /// See `discord_text/interactions.rs`.
    Interact(Box<Interaction>),
    /// The commands of `room`: its server's command index, or its DM's,
    /// with the user-installed apps'. Sent only once the person types `/`,
    /// never ahead; the service keeps each index until Discord says it
    /// changed. [`Event::CommandIndex`] follows. See
    /// `discord_text/app_commands.rs`.
    CommandIndex {
        room: String,
    },
    /// Runs an app's command in `room`, as typed or chosen from a menu.
    /// [`Event::InteractionCreated`] follows once Discord passed it to the
    /// app, then [`Event::InteractionSucceeded`],
    /// [`Event::InteractionFailed`], [`Event::InteractionModal`] or
    /// [`Event::InteractionSettled`], by its nonce. See
    /// `discord_text/interactions.rs`.
    RunCommand(Box<CommandRun>),
    /// Asks an app for its choices for the option being typed, on a
    /// keystroke in it, once typing pauses for 300 ms.
    /// [`Event::AutocompleteChoices`] follows for the newest alone; an
    /// older one, or one the app didn't answer, gets nothing.
    Autocomplete(Box<CommandRun>),
    /// Hides the ephemeral message `item` in `room`, as Discord's "Dismiss
    /// message" does: only here, with no request, for good.
    DismissEphemeral {
        room: String,
        item: String,
    },
    /// The GIF picker's home: trending terms with a GIF each, and a GIF for
    /// "Trending GIFs"; [`Event::GifCategories`] follows.
    GifCategories,
    /// Fetches ahead the favourite GIFs at these addresses that are cheap to
    /// keep, videos and small files; a tile makes the others'
    /// thumbnails when it first shows. The list is the whole set: what's kept
    /// of a GIF no longer favourited goes.
    PrefetchFavorites(Vec<String>),
    /// GIFs for a search, or with `None` those trending; [`Event::Gifs`]
    /// follows.
    Gifs(Option<String>),
    /// Terms to search for instead of one; [`Event::GifSuggestions`] follows.
    GifSuggestions(String),
    /// Tell Discord's GIF provider a search for `query` led to the GIF `id`.
    GifPicked {
        id: String,
        query: String,
    },
    /// Fetch the account's favourite GIFs; [`Event::FavoriteGifs`] follows,
    /// after [`Event::DiscordEmojis`], from the same settings.
    FavoriteGifs,
    /// Fetch which servers and channels the account used, and when, as
    /// Discord's clients count them; [`Event::PlacesUsed`] follows.
    PlacesUsed,
    /// Keep these as the account's favourite GIFs, in place of the old.
    SetFavoriteGifs(Vec<FavoriteGif>),
    /// Keep these as the account's favourite emoji, in place of the old: each
    /// a custom emoji's id or a Unicode emoji's Discord name.
    SetFavoriteEmojis(Vec<String>),
    /// Keep these as the account's favourite stickers, in place of the old,
    /// by id.
    SetFavoriteStickers(Vec<String>),
    /// Download a GIF's picture and decode it to fit `width` by `height`;
    /// [`Event::GifPicture`] follows. A favourite's comes from a thumbnail
    /// kept on disk, made the first time.
    GifPicture {
        url: String,
        width: u32,
        height: u32,
        favorite: bool,
        cancelled: tokio::sync::watch::Receiver<bool>,
    },
    /// Discord's default sticker packs, as its own client offers them;
    /// [`Event::StickerPacks`] follows, and [`Event::KeptStickerPacks`] first
    /// when Yapfast kept them.
    StickerPacks,
    /// Download a sticker's picture and decode it for the picker's tile, a
    /// Lottie one drawn as it animates; [`Event::StickerPicture`] follows.
    StickerPicture {
        url: String,
        cancelled: tokio::sync::watch::Receiver<bool>,
    },
    /// Post sticker `id` in `room` as a message of its own, as Discord's
    /// client does, as a reply to timeline item `reply` when the composer
    /// replies to one (`quiet_reply`: without notifying its author); the
    /// gateway shows it.
    SendSticker {
        room: String,
        id: String,
        reply: Option<String>,
        quiet_reply: bool,
    },
    /// The members of a Discord role in the room's server, as far as they're known;
    /// [`Event::RoleMembers`] follows.
    RoleMembers {
        room: String,
        role: String,
    },
    /// Look for the room's members whose names start with `query`, beyond those
    /// listed; they arrive as [`Event::MemberMatches`]. Only Discord servers need it.
    SearchMembers {
        room: String,
        query: String,
    },
    /// Accept a Discord message request, or ignore it.
    AnswerRequest {
        room: String,
        accept: bool,
    },
    /// Load the regions offered for private calls.
    CallRegions,
    /// Change the region of an ongoing private call.
    SetCallRegion {
        room: String,
        region: String,
    },
    /// Decline a Discord DM call ringing this account.
    DeclineCall {
        room: String,
    },
    /// Send a Discord user a friend request or accept theirs, or with
    /// `add` false, ignore theirs or cancel this account's.
    Friend {
        user: String,
        add: bool,
    },
    /// Send a friend request to whoever has this Discord username;
    /// [`Event::FriendAdded`] follows.
    AddFriend {
        username: String,
    },
    /// Change how this account stands with a Discord user, from `location`
    /// in Discord's client, such as "ContextMenu"; ignoring sends none. The
    /// lists change when Discord confirms it; a failure comes back as
    /// [`Event::Error`].
    Relationship {
        user: String,
        change: RelationshipChange,
        location: &'static str,
    },
    /// Fetch this account's note on a Discord user; [`Event::Note`] follows.
    Note {
        user: String,
    },
    /// Set this account's note on a Discord user, or the nickname it gives a
    /// friend; empty clears it. [`Event::PersonSaved`] follows.
    SetNote {
        user: String,
        note: String,
    },
    SetNickname {
        user: String,
        nickname: String,
    },
    /// Learn of a Discord thread, by room id, so it lists while it's open,
    /// in place of the open room or `beside` it: Discord tells a user
    /// account only of the threads it's in. [`Event::ThreadOpened`] follows.
    OpenThread {
        room: String,
        beside: bool,
    },
    /// Close a Discord DM; the DM list changes when Discord confirms it.
    CloseDm {
        room: String,
    },
    /// A Discord DM's or server channel's pinned messages; [`Event::Pins`]
    /// follows.
    Pins {
        room: String,
    },
    /// A Discord DM's or channel's newest [`PEEK_MESSAGES`], to peek at
    /// without opening or reading it; [`Event::Peeked`] follows. A channel
    /// kept in memory and up to date answers from there; any other is asked
    /// for that many once, and nothing of them is kept.
    Peek {
        room: String,
    },
    /// A Discord DM's or channel's unread messages, for the inbox's
    /// Unreads tab: the oldest [`INBOX_UNREADS`] after `after`, the last
    /// item read there, or its newest that many without one;
    /// [`Event::Unreads`] follows. Nothing is opened, read or kept.
    Unreads {
        room: String,
        after: Option<String>,
    },
    /// This account's recent mentions, the newest first, of the kinds and
    /// from the server the query asks for: Discord's Mentions inbox;
    /// [`Event::RecentMentions`] follows.
    RecentMentions(MentionsQuery),
    /// A page of a Discord server channel's threads, by its room id, as its
    /// list of threads or forum shows them: the archived ones from the
    /// `offset`th, or with a `query`, those of any kind whose name it finds;
    /// in a forum, those with some of its `tags`, or all with `match_all`.
    /// [`Event::Threads`] follows.
    Threads {
        room: String,
        query: Option<String>,
        tags: Vec<String>,
        match_all: bool,
        offset: u32,
    },
    /// The list of threads closed: forget what it found.
    CloseThreads,
    /// A Discord forum, by its room id, shows: hear of its posts as they
    /// come.
    ViewForum {
        room: String,
    },
    /// The first messages of a Discord forum's posts, by room id, as their
    /// cards show them, at most ten; [`Event::Posts`] follows.
    Posts {
        room: String,
        posts: Vec<String>,
    },
    /// Start a thread in a Discord server channel, by its room id: from its
    /// `message`, by item, or from none, a `private` one or not, from
    /// `location` in Discord's client, such as "Message".
    /// [`Event::ThreadStarted`] follows.
    StartThread {
        room: String,
        message: Option<String>,
        name: String,
        private: bool,
        location: &'static str,
    },
    /// Post in a Discord forum, by its room id: a post named `title` with
    /// the forum's tags by id, and a first message of `body` and `files`.
    /// [`Event::ForumPosted`] follows.
    PostInForum {
        room: String,
        title: String,
        tags: Vec<String>,
        body: String,
        files: Vec<OutgoingFile>,
    },
    /// List the accounts linked to the Discord account and the apps it
    /// authorized; [`Event::ConnectedAppsLoaded`] follows.
    LoadConnectedApps,
    /// Show a linked account on the profile or not, or what it does as the
    /// status or not; [`Event::LinkedAccountChanged`] follows.
    SetLinkedAccount {
        kind: String,
        id: String,
        on_profile: Option<bool>,
        show_activity: Option<bool>,
    },
    /// Unlink an account; [`Event::LinkedAccountChanged`] follows.
    RemoveLinkedAccount {
        kind: String,
        id: String,
    },
    /// Ask where to sign in to link an account of `kind`;
    /// [`Event::LinkAccountAt`] follows.
    LinkAccount {
        kind: String,
    },
    /// Take back an app's authorization, by its id; [`Event::Deauthorized`]
    /// follows.
    Deauthorize {
        id: String,
    },
    /// Load a Discord server's onboarding prompts and/or membership
    /// verification form; [`Event::OnboardingLoaded`] follows.
    LoadOnboarding {
        server: String,
        prompts: bool,
        verification: bool,
    },
    /// Submit onboarding answers and/or membership verification form for a
    /// Discord server; [`Event::OnboardingSubmitted`] follows.
    SubmitOnboarding {
        server: String,
        onboarding: Option<Box<OnboardingSubmission>>,
        verification: Option<Box<VerificationForm>>,
    },
    /// Look for messages a search box's `query`, filters and all, finds: in
    /// a Discord DM, by its room id, or a server, by its server id; a page
    /// in `sort`'s order from the `offset`th found. [`Event::Found`]
    /// follows, more than once while Discord indexes what's searched.
    Search {
        place: String,
        query: String,
        sort: SearchSort,
        offset: u32,
    },
    /// Fetch public servers for Server Discovery; [`Event::DiscoverLoaded`] follows.
    DiscoverServers {
        category: Option<u32>,
        query: String,
        offset: u32,
    },
    /// Read and shape an icon file chosen for a new server;
    /// [`Event::ServerCreateIconRead`] follows.
    ReadServerCreateIcon(std::path::PathBuf),
    /// Create a new Discord server (`POST /guilds`); [`Event::ServerCreated`] follows.
    CreateServer {
        name: String,
        icon: Option<PickedPicture>,
    },
    /// Make a Discord group DM with these users, or with `room`, add them to
    /// that group; [`Event::GroupChanged`] follows.
    AddToGroup {
        room: Option<String>,
        users: Vec<String>,
    },
    /// Read and shape a chosen group DM icon file off the UI thread;
    /// [`Event::GroupIconRead`] follows.
    ReadGroupIcon(std::path::PathBuf),
    /// Rename a Discord group DM and/or change or remove its icon;
    /// [`Event::GroupEdited`] follows.
    EditGroupDm {
        room: String,
        name: Option<String>,
        icon: Option<Option<PickedPicture>>,
    },
    /// Start recording a Discord voice message from `device` (or default mic).
    StartVoiceRecording {
        room: String,
        device: Option<String>,
    },
    /// Cancel and discard the active voice message recording.
    CancelVoiceRecording,
    /// Stop the active recording for `room`, upload, and send as a voice message.
    SendVoiceRecording {
        room: String,
        reply_to: Option<String>,
        reply_ping: bool,
    },
    /// Remove a member from a Discord group DM owned by this account;
    /// [`Event::PersonSaved`] follows.
    RemoveFromGroup {
        room: String,
        user: String,
    },
    /// Transfer ownership of a Discord group DM to another member;
    /// [`Event::PersonSaved`] follows.
    TransferGroupOwnership {
        room: String,
        user: String,
    },
    /// Mute a Discord DM or group DM, or unmute it.
    Mute {
        room: String,
        muting: Muting,
    },
    /// Change this account's notification settings for a Discord server,
    /// by its server id, or a channel or category in it, by its room id.
    /// Snapshots show the change once Discord confirms it; a failure comes
    /// back as [`Event::Error`].
    Notifications {
        place: String,
        change: NotificationChange,
    },
    /// Make the same change to the notification settings of several Discord
    /// servers, by their server ids, in one request, as a rail folder's menu
    /// does for its servers. Snapshots show it once Discord confirms it; a
    /// failure comes back as [`Event::Error`].
    ThreadNotifications {
        room: String,
        change: NotificationChange,
    },
    FolderNotifications {
        servers: Vec<String>,
        change: NotificationChange,
    },
    /// Mark a Discord channel, by its room id, unread after the message
    /// `last`, a snowflake, with `mentions` of the messages after it calling
    /// on this account, in Yapfast and with `sync` on Discord, as Mark
    /// Unread in a message's menu does.
    MarkUnread {
        room: String,
        last: u64,
        mentions: crate::mention::MentionKinds,
        sync: bool,
    },
    /// Join a Discord thread, by its room id, or leave it with `join`
    /// false, from the menu Discord's client names `location`; snapshots
    /// show it once Discord confirms it, and a failure comes back as
    /// [`Event::Error`].
    JoinThread {
        room: String,
        join: bool,
        location: &'static str,
    },
    /// Move a Discord server's channels and categories, by the server's id,
    /// as dragging them in its channel list does, locking the permissions
    /// of the channel `lock` names, by room id, to its new category's.
    /// Snapshots show them moved at once, and as they were again if Discord
    /// refuses, which comes back as [`Event::Error`].
    MoveChannels {
        server: String,
        placements: Vec<ChannelPlacement>,
        lock: Option<String>,
    },
    /// Set the flags of this account's override for a Discord server's
    /// channel, by its room id, which pins it to the top of the channel
    /// list or unpins it; snapshots show it once Discord confirms it, and a
    /// failure comes back as [`Event::Error`].
    PinChannel {
        room: String,
        flags: u64,
    },
    /// Set the flags of this account's override for a Discord server's
    /// channel or category, by its room id, which add it to the channel
    /// list or remove it; snapshots show it once Discord confirms it, and a
    /// failure comes back as [`Event::Error`].
    FollowChannel {
        room: String,
        flags: u64,
    },
    /// Set a Discord server's own flags in this account's settings for it,
    /// by its server id, which turn Show All Channels on or off, with the
    /// flags of the channels it `follow`s by id; snapshots show it once
    /// Discord confirms it, and a failure comes back as [`Event::Error`].
    ShowAllChannels {
        server: String,
        flags: u64,
        follow: Vec<(String, u64)>,
    },
    /// Make an invite to a Discord server's channel, by its room id, that
    /// lasts `max_age` seconds, 0 for good, and works `max_uses` times, 0
    /// for any number; [`Event::InviteMade`] follows.
    CreateInvite {
        room: String,
        max_age: u32,
        max_uses: u32,
    },
    /// Invite a Discord user to a server: make an invite to its channel,
    /// by its room id, that works once and lasts a day, and send its link
    /// in a message to their DM, opening the DM if need be;
    /// [`Event::InviteSent`] follows.
    SendInvite {
        user: String,
        room: String,
    },
    /// Invite a Discord user to a server with a vanity URL: send its link,
    /// `https://discord.gg/{code}`, in a message to their DM, opening the
    /// DM if need be, without making an invite; [`Event::InviteSent`]
    /// follows, with `server` as its room.
    SendInviteLink {
        user: String,
        server: String,
        code: String,
    },
    /// Look up an invite to a Discord server by its code, before joining
    /// by it; `typed` is what someone typed into Join a Server, if they
    /// did. [`Event::InviteResolved`] follows.
    ResolveInvite {
        code: String,
        typed: Option<String>,
    },
    /// Join a Discord server by the invite `preview` shows, from Join a
    /// Server, or from a clicked invite link with `from_link`.
    /// [`Event::JoinCaptcha`] follows for each captcha Discord asks for
    /// first, and then [`Event::ServerJoined`].
    JoinServer {
        // Boxed: it's the largest command by far.
        preview: Box<InvitePreview>,
        from_link: bool,
    },
    /// Look up a Discord server's scheduled event by its server and
    /// event ids, with whether this account is interested in it.
    /// [`Event::EventResolved`] follows.
    ResolveEvent {
        guild: String,
        event: String,
    },
    /// Mark this account interested in the scheduled event `preview`
    /// shows, or no longer interested in it.
    /// [`Event::EventInterestSet`] follows.
    SetEventInterest {
        preview: Box<EventPreview>,
        interested: bool,
    },
    /// Look up a Discord gift by its code, before offering to redeem
    /// it. [`Event::GiftResolved`] follows.
    ResolveGift {
        code: String,
    },
    /// Read Discord's offered and claimed quests; [`Event::QuestsLoaded`] follows.
    LoadQuests {
        generation: u64,
    },

    /// Accept the quest with this id; [`Event::QuestAccepted`] follows.
    AcceptQuest {
        generation: u64,
        id: String,
    },
    /// Play the video of the accepted quest with this id, which is at
    /// `url`, at most `width` by `height` pixels, on `speakers`, stopping
    /// any other; it goes as [`Event::Video`] in the room
    /// [`QUEST_VIDEO_ROOM`], with the quest's id as its item.
    PlayQuestVideo {
        id: String,
        url: String,
        width: u32,
        height: u32,
        speakers: Option<String>,
    },
    /// Tell Discord the account watched `seconds` of the quest's video,
    /// of the `target` the quest asks. [`Event::QuestProgress`] follows.
    ReportQuestVideo {
        generation: u64,
        id: String,
        seconds: u64,
        target: u64,
    },
    /// Claim the reward of the finished quest with this id.
    /// [`Event::QuestCaptcha`] follows for each captcha Discord asks for
    /// first, and [`Event::QuestClaimed`] at the end.
    ClaimQuest {
        generation: u64,
        id: String,
    },
    /// Read Discord's Shop catalog and the account's Orbs balance;
    /// [`Event::ShopLoaded`] follows.
    LoadShop {
        generation: u64,
    },

    /// Buy a Shop product with Orbs, by its SKU; [`Event::ProductBought`]
    /// follows.
    BuyProduct {
        generation: u64,
        sku: String,
    },
    /// Redeem the Discord gift with this code for this account, in the
    /// room `room` names when its link was opened in one.
    /// [`Event::GiftRedeemed`] follows.
    RedeemGift {
        code: String,
        room: Option<String>,
    },
    /// Look up what authorizing a Discord application from the link
    /// whose query this is would do. [`Event::OAuthResolved`] follows.
    ResolveOAuth {
        query: String,
    },
    /// Authorize the application the link whose query this is names,
    /// in the server by its Discord id when it installs to one.
    /// [`Event::OAuthAuthorized`] follows.
    AuthorizeOAuth {
        query: String,
        guild: Option<String>,
    },
    /// Make a channel or category in a Discord server, by its server id,
    /// inside the category `parent` names by its room id, or a copy of
    /// `copy_of`'s channel, by its room id, with these settings;
    /// [`Event::ChannelSaved`] follows with the new one's room id.
    CreateChannel {
        server: String,
        kind: ChannelKind,
        parent: Option<String>,
        copy_of: Option<String>,
        settings: Box<ChannelSettings>,
    },
    /// A Discord channel's or category's settings, by its room id, for its
    /// dialog; [`Event::ChannelLoaded`] follows.
    ChannelSettings {
        room: String,
        voice: bool,
    },
    /// Change a Discord channel's or category's settings, or delete it;
    /// [`Event::ChannelSaved`] follows.
    EditThread {
        room: String,
        edit: ThreadEdit,
    },
    EditChannel {
        room: String,
        kind: ChannelKind,
        settings: Box<ChannelSettings>,
        change_region: bool,
    },
    DeleteChannel {
        room: String,
    },
    /// Change a Discord channel's or category's overwrites, by its room id;
    /// [`Event::OverwritesChanged`] follows.
    ChangeOverwrites {
        room: String,
        change: OverwriteChange,
    },
    /// The names of members a channel's overwrites are for, by their user
    /// ids; [`Event::OverwriteNames`] follows.
    OverwriteNames {
        room: String,
        members: Vec<String>,
    },
    /// Leave a Discord server, by its server id; [`Event::Left`] follows.
    LeaveServer {
        server: String,
    },
    /// Save a Discord server's privacy settings (DMs, message requests,
    /// activity status, activity joining); [`Event::ServerPrivacySaved`] follows.
    SetServerPrivacy {
        server: String,
        privacy: ServerPrivacy,
    },
    /// Leave a Discord group DM, by its room id, telling its other members
    /// or not; [`Event::Left`] follows, and its CHANNEL_DELETE takes it out
    /// of the DM list.
    LeaveGroup {
        room: String,
        silent: bool,
    },
    /// Delete a Discord server this account owns, confirming with
    /// two-factor authentication if Discord asks; [`Event::ServerDeleted`]
    /// follows.
    DeleteServer {
        server: String,
    },
    /// Give a Discord server this account owns to a member, by user id,
    /// with the code Discord emailed or none, confirming with two-factor
    /// authentication if Discord asks; [`Event::ServerTransferred`]
    /// follows.
    TransferServer {
        server: String,
        user: String,
        code: Option<String>,
    },
    /// Have Discord email the code that gives a server away;
    /// [`Event::ServerPincodeSent`] follows.
    SendServerPincode {
        server: String,
    },
    /// Set the Discord custom status, or clear it with `None`;
    /// [`Event::CustomStatusSet`] follows.
    SetCustomStatus(Option<CustomStatus>),
    /// Set the Discord status: `online`, `idle`, `dnd` or `invisible`;
    /// [`Event::StatusSet`] follows.
    SetStatus(AccountPresence),
    /// Adds a Discord channel, DM or group DM to the account's Favorites, or
    /// takes it off; [`Event::ChannelFavorited`] follows.
    FavoriteChannel {
        room: String,
        favorite: bool,
    },
    /// Places a server in a folder or moves a server or folder beside a tile.
    FileServer {
        server: String,
        source_folder: bool,
        target: String,
        folder: bool,
        before: Option<bool>,
    },
    /// Changes a Discord folder's name and colour, by its Discord id: its
    /// name, none for no name, and its colour as RGB, none for Discord's
    /// default. With `delete` set the folder is taken apart instead, its
    /// servers staying in their places, each on its own.
    /// [`Event::FolderSaved`] follows.
    EditFolder {
        folder: String,
        name: Option<String>,
        color: Option<u32>,
        delete: bool,
    },
    /// Share the game the Discord account plays, or stop;
    /// [`Event::ShowGameSet`] follows.
    ShowGame(bool),
    /// The user who opted in to Recent Activity on this device, or none.
    ActivityHistory(Option<String>),
    /// Set how loud the soundboard plays, as Discord keeps it, from 0 to
    /// 100; [`Event::SoundboardVolumeSet`] follows.
    SoundboardVolume(f32),
    /// List every sound the account may join calls with;
    /// [`Event::SoundCatalog`] follows.
    SoundCatalog,
    /// Set the sound that plays as the account joins a voice channel of
    /// `server`, or of every server without one of its own, or take it
    /// away; `sound` is its id and its own server's, none for Discord's
    /// own. [`Event::JoinSoundSet`] follows.
    SetJoinSound {
        server: Option<String>,
        sound: Option<(String, Option<String>)>,
    },
    /// Nobody has used Yapfast since then, in Unix milliseconds, or someone is
    /// using it again; Discord goes AFK, and idle if `show_idle`, as its web
    /// client does, after `idle_after_ms` when a plugin set one
    /// (`presence.idle_options`; 0 never shows idle).
    Inactive {
        since: Option<u64>,
        show_idle: bool,
        idle_after_ms: Option<u64>,
    },
    /// Connect the Discord account that is active on this device, in place
    /// of the one running: after linking another, which becomes the active
    /// one. [`Event::DiscordAccounts`] follows.
    #[cfg(feature = "discord")]
    Start(crate::discord_link::Connection),
    /// Retry a disconnected gateway without resetting its limits.
    Reconnect,
    /// Make the linked Discord account with this id the active one and
    /// connect it in place of the one running; [`Event::DiscordSwitched`]
    /// and [`Event::DiscordAccounts`] follow, or [`Event::Error`] when it
    /// can't.
    SwitchAccount(String),
    /// Forget the linked Discord account with this id on this device, ending
    /// its session on Discord if Yapfast's QR login made it.
    /// [`Event::DiscordAccounts`] follows; so does [`Event::DiscordSwitched`]
    /// when it was the active one and another takes its place, or
    /// [`Event::DiscordUnlinked`] when it was the last, then
    /// [`Event::DiscordSessionKept`] for a pasted token.
    RemoveAccount(String),
    /// Forget every linked Discord account on this device, ending the
    /// running one's session on Discord if Yapfast's QR login made it;
    /// [`Event::DiscordUnlinked`] follows, then [`Event::DiscordSessionKept`]
    /// for a pasted token.
    Unlink,
    /// Change a member of a Discord server, by its server id; a nickname,
    /// a timeout, a kick or a ban answers with [`Event::PersonSaved`], and
    /// a role with [`Event::Error`] when it fails.
    Member {
        server: String,
        user: String,
        change: MemberChange,
    },
    /// Fetch a Discord user's profile, as a member of a room's server or as
    /// the other person in a DM. It comes back as [`Event::Profile`], and
    /// the effect it names as [`Event::ProfileEffect`] when `effect` asks
    /// for it; without, the shop isn't asked what the effect is made of.
    /// Its frame comes with it, or as [`Event::ProfileFrame`] the first time,
    /// when `frame` asks for it. The levels of its badges come as
    /// [`Event::BadgeLevels`] when `badges` asks for them; without, they
    /// aren't asked for.
    Profile {
        room: String,
        user: String,
        effect: bool,
        frame: bool,
        badges: bool,
    },
    /// Download server icons and avatars by address. Each that arrives comes
    /// back as [`Event::Picture`]; one that fails doesn't.
    Pictures(Vec<String>),
    /// Calls off the downloads of these pictures, asked for with
    /// [`DiscordCommand::Pictures`], that haven't come yet: nothing will show
    /// them.
    CancelPictures(Vec<String>),
    /// Drop the cache's references to decoded previews. Rows still on
    /// screen keep their own pictures.
    ReleasePreviews,
    /// A Discord wishlist by its id; [`Event::Wishlist`] follows.
    Wishlist {
        id: String,
    },
    /// Name the games and applications on someone's board, read-only;
    /// [`Event::ProfileBoard`] follows.
    ProfileBoard {
        user: String,
        widgets: Vec<ProfileWidget>,
    },
    /// What someone did lately, read-only; [`Event::ProfileRecent`] follows.
    ProfileRecent {
        user: String,
    },
    /// The addresses of someone's Rich Presence buttons, by the activity's
    /// session and application, read-only, as a click on one that came
    /// without its address asks; [`Event::ActivityLinks`] follows.
    ActivityLinks {
        user: String,
        session: String,
        application: String,
    },
    /// This account's profile for its editor: in a Discord server, by its
    /// server id, or its main profile; [`Event::OwnProfile`] follows.
    OwnProfile {
        server: Option<String>,
    },
    /// Read the picture at `path` for a profile, as Discord takes it, with
    /// a preview; [`Event::ProfilePicture`] follows.
    ProfilePicture {
        kind: ProfilePicture,
        path: PathBuf,
    },
    /// Change this account's profile in a Discord server, by its server
    /// id, or its main profile; [`Event::ProfileSaved`] follows.
    SaveProfile {
        server: Option<String>,
        change: Box<ProfileChange>,
    },
    /// Change this account's Discord username with its current password;
    /// [`Event::UsernameChanged`] follows.
    ChangeUsername {
        username: String,
        password: String,
    },
    /// Confirm a request Discord held back for two-factor authentication,
    /// by its prompt's id, with a code, password or backup code;
    /// [`Event::MfaFinished`] follows, and the request goes again.
    FinishMfa {
        id: u64,
        method: MfaMethod,
        code: String,
    },
    /// Have Discord text a code for a prompt; [`Event::MfaTexted`] follows.
    TextMfa(u64),
    /// Give up on a prompt; the request waiting on it fails.
    CancelMfa(u64),
    /// A page of a Discord server's settings, by its server id, as it
    /// opens; [`Event::ServerSettingsLoaded`] follows.
    ServerSettings {
        server: String,
        section: SettingsSection,
    },
    /// Read the picture at `path` for a server, as Discord takes it, with a
    /// preview; [`Event::ServerPicture`] follows.
    ServerPicture {
        kind: ServerPicture,
        path: PathBuf,
    },
    /// Save what changed on a page of a Discord server's settings;
    /// [`Event::ServerSettingsSaved`] follows.
    SaveServerSettings {
        server: String,
        change: Box<ServerSettingsChange>,
    },
    /// Do something on Roles in a Discord server's settings that Discord's
    /// client does at once, without the bar.
    RoleAction {
        server: String,
        action: RoleAction,
    },
    /// Do something on Bans in a Discord server's settings.
    Bans {
        server: String,
        action: BansAction,
    },
    /// A page of a Discord server's audit log; [`Event::AuditLogLoaded`]
    /// follows.
    AuditLog {
        server: String,
        query: AuditQuery,
    },
    /// A chunk of a Discord server's members, as Members searches them;
    /// [`Event::MembersFound`] follows, after [`Event::MembersIndexing`]
    /// while Discord indexes the server.
    Members {
        server: String,
        query: MembersQuery,
    },
    /// What Invites asks of Discord; [`Event::InvitesLoaded`],
    /// [`Event::InviteRevoked`] or [`Event::ServerPaused`] follows.
    Invites {
        server: String,
        action: InvitesAction,
    },
    /// What Emoji asks of Discord; [`Event::EmojisChanged`] follows.
    Emoji {
        server: String,
        action: EmojiAction,
    },
    /// A server's preview, for the card that an emoji of it opens: how many of
    /// its members are online, and whether Discover lists it.
    /// [`Event::ServerPreview`] follows.
    ServerPreview {
        server: String,
    },
    /// The profile of the server a server tag is from, for the tag's card.
    /// [`Event::TagServer`] follows.
    TagServer {
        server: String,
    },
    /// What Stickers asks of Discord; [`Event::StickersChanged`] follows.
    Stickers {
        server: String,
        /// Boxed: a new sticker's form and file would make every command
        /// bigger.
        action: Box<StickerAction>,
    },
    /// What Soundboard in Server Settings asks of Discord;
    /// [`Event::SoundboardChanged`] follows.
    SoundboardAdmin {
        server: String,
        action: Box<SoundAction>,
    },
    /// Read an MP3 or OGG file chosen for a new server soundboard sound;
    /// [`Event::ServerSoundFile`] follows.
    ServerSoundFile {
        path: PathBuf,
    },
    /// Ask Discord for Integrations: the server's webhooks when `webhooks`,
    /// its bots and apps when `integrations`;
    /// [`Event::ServerSettingsLoaded`] follows.
    ServerIntegrations {
        server: String,
        webhooks: bool,
        integrations: bool,
    },
    /// What Integrations or Server Template in Server Settings asks of
    /// Discord; [`Event::ServerSettingsExtraDone`] follows.
    ServerSettingsExtra {
        server: String,
        action: Box<ServerSettingsExtraAction>,
    },
}

/// What Emoji asks of Discord. Each is followed by the server's emoji
/// again, as Discord's client fetches them after GUILD_EMOJIS_UPDATE.
#[derive(Clone, Debug)]
pub enum EmojiAction {
    Reload,
    /// A new emoji: its name and its picture, read for it.
    Upload {
        name: String,
        picture: PickedPicture,
    },
    Rename {
        id: String,
        name: String,
    },
    Delete(String),
}

/// What Stickers asks of Discord; each is followed by the stickers again.
#[derive(Clone, Debug)]
pub enum StickerAction {
    /// A new sticker: what the form says, and its file, read for it.
    Upload {
        form: StickerForm,
        file: PickedPicture,
    },
    Edit {
        id: String,
        form: StickerForm,
    },
    Delete(String),
}

/// A sticker's name, related emoji, as a Unicode emoji or a custom emoji's
/// id, and description, which may be empty.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StickerForm {
    pub name: String,
    pub tags: String,
    pub description: String,
}

/// What Soundboard in Server Settings asks of Discord.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SoundAction {
    Upload {
        form: SoundForm,
        file: PickedSound,
    },
    Edit {
        id: String,
        form: SoundForm,
        emoji_id: Option<String>,
    },
    Delete(String),
}

/// A soundboard sound's editable fields: name (2-32 chars), volume percentage
/// (0-100), and optional emoji name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SoundForm {
    pub name: String,
    pub volume_pct: u8,
    pub emoji_name: Option<String>,
}

impl Default for SoundForm {
    fn default() -> Self {
        Self {
            name: String::new(),
            volume_pct: 100,
            emoji_name: None,
        }
    }
}

/// An MP3 or OGG file validated and encoded as a data URI for upload.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PickedSound {
    pub data_uri: String,
    pub size: usize,
}

/// Which members Members asks Discord for: those named like `text`, in an
/// order, Discord's `sort`, 0 for its own, after a member's join time in
/// Unix milliseconds and user id, `limit` at most, 0 for Discord's chunk of
/// 250.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MembersQuery {
    pub text: String,
    pub sort: u8,
    pub after: Option<(u64, String)>,
    pub limit: usize,
}

impl MembersQuery {
    /// How many Discord is asked for.
    pub fn chunk(&self) -> usize {
        if self.limit == 0 {
            crate::application::MEMBERS_CHUNK
        } else {
            self.limit
        }
    }
}

/// What Invites asks of Discord.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InvitesAction {
    /// The list again, as after making one.
    Reload,
    Revoke(String),
    /// Pause invites, DMs or both for some hours, or resume both.
    Pause {
        invites: bool,
        dms: bool,
        hours: u8,
    },
}

/// What Bans asks of Discord.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BansAction {
    /// The next batch, after a user's id; [`Event::BansLoaded`] follows.
    More(String),
    /// Bans of users named, or by id, as Discord's search finds them;
    /// [`Event::BansLoaded`] follows.
    Search(String),
    /// Lift a user's ban; [`Event::Unbanned`] follows.
    Unban(String),
}

/// What Roles does at once: each but [`RoleAction::Members`] and
/// [`RoleAction::FindMembers`] is followed by [`Event::ServerSettingsSaved`]
/// with the roles as they then stand.
#[derive(Clone, Debug)]
pub enum RoleAction {
    /// Make a role, "new role", and open it.
    Create,
    /// Copy a role, as its draft stands, as `name`, just below it, and
    /// open the copy.
    Duplicate {
        role: Box<RoleChange>,
        name: String,
    },
    Delete(String),
    /// The members holding a role; [`Event::RoleHolders`] follows.
    Members(String),
    /// Members whose names start with a text, for Add Members;
    /// [`Event::RoleCandidates`] follows.
    FindMembers(String),
    AddMembers {
        role: String,
        members: Vec<String>,
    },
    RemoveMember {
        role: String,
        member: String,
    },
}

/// A way to confirm with two-factor authentication, as Discord offers them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MfaMethod {
    /// A passkey or security key, which takes Discord's app.
    Passkey,
    /// A code from an authenticator app.
    App,
    /// A code Discord texts.
    Sms,
    Password,
    /// One of the account's backup codes.
    Backup,
}

/// A page of a Discord server's settings, as its sidebar lists them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsSection {
    Profile,
    Engagement,
    BoostPerks,
    Emoji,
    Stickers,
    Soundboard,
    Members,
    Roles,
    Invites,
    Integrations,
    Safety,
    AuditLog,
    Bans,
    Template,
}

/// A picture of a Discord server's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServerPicture {
    Icon,
    Banner,
    /// The invite background.
    Splash,
    /// The icon of the role open on Roles.
    RoleIcon,
    /// A new emoji's or sticker's.
    Emoji,
    Sticker,
}

/// What a page of a Discord server's settings shows, as Discord sent it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServerSettingsPage {
    Profile(ServerProfile),
    /// Engagement's and Boost Perks', which the guild object holds.
    Guild(GuildSettings),
    Roles(ServerRoles),
    /// The first batch of the server's bans.
    Bans(Vec<Ban>),
    /// The audit log's newest page.
    AuditLog(AuditLog),
    /// The newest members, as Members first finds them, and how many there
    /// are in all.
    Members {
        members: Vec<ListedMember>,
        total: Option<u64>,
    },
    /// The server's invites, and its settings, which say whether invites
    /// are paused.
    Invites {
        invites: Vec<ServerInvite>,
        settings: GuildSettings,
    },
    /// The server's emoji or stickers, and its settings, which give its
    /// slots.
    Emoji {
        emojis: Vec<ServerEmoji>,
        settings: GuildSettings,
    },
    Stickers {
        stickers: Vec<ServerSticker>,
        settings: GuildSettings,
    },
    Soundboard {
        sounds: Vec<ServerSound>,
        settings: GuildSettings,
    },
    /// Each list is `None` when this account may not see it: webhooks take
    /// Manage Webhooks, bots and apps Manage Server, as Discord's client
    /// asks for them.
    Integrations {
        webhooks: Option<Vec<ServerWebhook>>,
        integrations: Option<Vec<ServerIntegration>>,
    },
    Template(Option<ServerTemplate>),
}

/// A webhook listed in Server Settings > Integrations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerWebhook {
    pub id: String,
    /// 1 incoming, 2 channel follower, 3 application.
    pub kind: u8,
    pub channel_id: Option<String>,
    pub name: String,
    pub token: Option<String>,
}

/// A connected bot or integration listed in Server Settings > Integrations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerIntegration {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub enabled: bool,
    pub account_name: Option<String>,
}

/// A server template listed in Server Settings > Server Template.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerTemplate {
    pub code: String,
    pub name: String,
    pub description: String,
    pub usage_count: u64,
    pub creator_name: String,
    pub is_dirty: bool,
}

/// What Integrations and Server Template change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServerSettingsExtraAction {
    CreateWebhook { channel_id: String, name: String },
    DeleteWebhook { id: String },
    CreateTemplate { name: String, description: String },
    SyncTemplate { code: String },
    DeleteTemplate { code: String },
}

/// Result of a [`ServerSettingsExtraAction`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServerSettingsExtraOutcome {
    WebhookCreated(ServerWebhook),
    WebhookDeleted(String),
    TemplateChanged(Option<ServerTemplate>),
}

/// A page of a Discord server's audit log, as Discord sends it: its
/// entries, newest first, and the names they refer to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AuditLog {
    pub entries: Vec<AuditEntry>,
    /// The users the entries name, by id.
    pub users: HashMap<String, AuditUser>,
    /// The names of the webhooks, integrations, threads, events, AutoMod
    /// rules and app commands the entries name, by id.
    pub names: HashMap<String, String>,
}

/// Something done in a Discord server, as its audit log records it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AuditEntry {
    /// A snowflake, which holds when.
    pub id: String,
    /// Discord's `action_type`, such as 20 for a kick.
    pub action: u16,
    pub target: Option<String>,
    /// Who did it, by user id.
    pub user: Option<String>,
    pub reason: Option<String>,
    pub changes: Vec<AuditChange>,
    /// What Discord adds for some actions, such as a count or a channel.
    pub options: serde_json::Value,
}

/// A field an entry changed, from and to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AuditChange {
    pub key: String,
    pub old: serde_json::Value,
    pub new: serde_json::Value,
}

/// A user an audit log names: their username, as Discord's log shows it,
/// and their avatar's address.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AuditUser {
    pub name: String,
    pub avatar: String,
}

/// Which audit log entries to fetch: before an entry's id, by a user, of
/// an action.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AuditQuery {
    pub before: Option<String>,
    pub user: Option<String>,
    pub action: Option<u16>,
}

/// Someone banned from a Discord server, as Bans lists them: their name,
/// and their username under it once they have a display name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ban {
    pub user: RoleMember,
    /// Why, as the moderator gave it; none from a ban made while Bans was
    /// open, as in Discord's client.
    pub reason: Option<String>,
}

/// What Roles shows: a server's roles and what they may have.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerRoles {
    /// Highest first, @everyone last.
    pub roles: Vec<RoleDetail>,
    /// The server's boost level or features give roles icons
    /// (`ROLE_ICONS`).
    pub role_icons: bool,
    /// A Community server, whose roles have Stage and Insights permissions.
    pub community: bool,
    /// A role to open, which the action that sent these just made.
    pub open: Option<String>,
}

/// A role of a Discord server in full, as Roles shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RoleDetail {
    pub id: String,
    pub name: String,
    pub permissions: u64,
    /// Higher roles list first; @everyone is 0.
    pub position: i64,
    /// Its colour, 0 for none, and a gradient's others, which Yapfast
    /// keeps as they are.
    pub color: u32,
    pub secondary_color: Option<u32>,
    pub tertiary_color: Option<u32>,
    /// Listed apart from online members.
    pub hoist: bool,
    pub mentionable: bool,
    /// What gives it, when not people.
    pub managed: Option<RoleManager>,
    /// Its icon's address, or a Unicode emoji in its place.
    pub icon: Option<String>,
    pub unicode_emoji: Option<String>,
    /// How many members hold it.
    pub members: u64,
}

/// What gives a role, when people don't.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoleManager {
    Bot,
    Booster,
    Integration,
}

/// A role as saving it sends it: every field, as Discord's client sends
/// them, and its icon only when it changes.
#[derive(Clone, Debug)]
pub struct RoleChange {
    pub id: String,
    pub name: String,
    pub permissions: u64,
    pub color: u32,
    pub secondary_color: Option<u32>,
    pub tertiary_color: Option<u32>,
    pub hoist: bool,
    pub mentionable: bool,
    /// A new icon, or `None` to remove it, which removes the emoji too.
    pub icon: Option<Option<PickedPicture>>,
    pub unicode_emoji: Option<String>,
}

/// A Discord channel's or category's change to what a role or member may
/// do there: the bits it allows and those it denies, over the server's.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChannelOverwrite {
    /// The role's id, the server's for @everyone, or the member's user id.
    pub id: String,
    pub member: bool,
    pub allow: u64,
    pub deny: u64,
}

/// What Channel Permissions has Discord do with a channel's overwrites.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OverwriteChange {
    /// Set these, one at a time: a save, or a role or member added.
    Put(Vec<ChannelOverwrite>),
    /// Take a role's or member's off.
    Delete(String),
    /// Replace them all with these, the category's, as Sync Now does.
    Sync(Vec<ChannelOverwrite>),
}

/// A member as Members lists them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListedMember {
    /// Their name here, username and avatar.
    pub person: RoleMember,
    pub roles: Vec<String>,
    /// When they joined the server, in Unix milliseconds.
    pub joined: u64,
    /// Until when they're timed out, in Unix milliseconds; 0 for not.
    pub timed_out_until: u64,
    /// Discord's safety signals: unusual DMs lately, an account it
    /// suspects of spam, a name AutoMod quarantined.
    pub unusual_dms: bool,
    pub spammer: bool,
    pub quarantined: bool,
    pub joined_by: JoinMethod,
    /// A bot, which can't be given the server.
    pub bot: bool,
}

/// How a member joined a server, as Members' Join Method shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum JoinMethod {
    #[default]
    Unknown,
    Bot,
    /// An integration, such as `twitch` or `youtube`.
    Integration(Option<String>),
    Discovery,
    Hub,
    /// An invite's code.
    Invite(String),
    Vanity(String),
    /// Manual verification, with the invite's code if any.
    Manual(Option<String>),
    LinkedChannel,
}

/// A server's custom emoji, as Emoji lists it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerEmoji {
    pub id: String,
    pub name: String,
    pub animated: bool,
    /// Usable: a server that lost boosts keeps emoji past its slots,
    /// unavailable.
    pub available: bool,
    /// Who uploaded it, when Discord says.
    pub user: Option<RoleMember>,
    /// Its picture's address, the one the emoji picker shows.
    pub picture: String,
}

/// A server's sticker, as Stickers lists it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerSticker {
    pub id: String,
    pub form: StickerForm,
    /// Discord's `format_type`: 1 PNG, 2 APNG, 3 Lottie, 4 GIF.
    pub format: u8,
    pub available: bool,
    /// Who uploaded it, by id, and as a user when Discord says.
    pub user_id: Option<String>,
    pub user: Option<RoleMember>,
    /// Its picture's address; none for Lottie, which isn't drawn.
    pub picture: Option<String>,
}

/// A server's soundboard sound, as Soundboard in Server Settings lists it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerSound {
    pub id: String,
    pub form: SoundForm,
    pub emoji_id: Option<String>,
    /// Its custom emoji's picture, when it has one.
    pub emoji_picture: Option<String>,
    pub available: bool,
    pub user_id: Option<String>,
    pub user: Option<RoleMember>,
}

/// An invite to a Discord server, as Invites lists it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerInvite {
    pub code: String,
    pub inviter: Option<RoleMember>,
    /// The channel it leads to, as `#name`.
    pub channel: String,
    pub uses: u64,
    /// Its limit, 0 for none.
    pub max_uses: u64,
    /// When it expires, in Unix seconds; none for never.
    pub expires: Option<u64>,
    /// The roles it gives, by id.
    pub roles: Vec<String>,
    /// New members skip join applications.
    pub bypass: bool,
}

/// A member holding a role, as Manage Members lists them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RoleMember {
    pub id: String,
    pub name: String,
    pub username: Option<String>,
    pub avatar: String,
}

/// A Discord server's settings, as its Engagement and Boost Perks pages
/// show them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GuildSettings {
    /// The channel system messages go to, by its Discord id.
    pub system_channel: Option<String>,
    /// Which system messages Discord leaves out, each bit suppressing one:
    /// Discord's `system_channel_flags`.
    pub system_flags: u64,
    /// Whether members who set nothing are notified of every message, 0,
    /// or only of mentions, 1.
    pub default_notifications: u8,
    /// The voice channel idle members move to, by its Discord id, and
    /// after how many seconds.
    pub afk_channel: Option<String>,
    pub afk_timeout: u32,
    /// The addresses of its banner and invite background, when set.
    pub banner: Option<String>,
    pub splash: Option<String>,
    pub progress_bar: bool,
    /// Its boost level, 0 to 3, and Discord's features, which the level
    /// unlocks, such as `BANNER`.
    pub premium_tier: u8,
    pub features: Vec<String>,
    /// Safety Setup's: what members must have done before they may talk,
    /// 0 nothing to 4 a verified phone; whose images Discord filters, 0 no
    /// one, 1 those without roles, 2 everyone's; and whether moderators
    /// need two-factor authentication, 1, or not, 0.
    pub verification_level: u8,
    pub explicit_content_filter: u8,
    pub mfa_level: u8,
    /// When paused invites and DMs resume, in Unix seconds.
    pub invites_paused_until: Option<u64>,
    pub dms_paused_until: Option<u64>,
    /// The emoji slots its boosts add to each kind's 50, when Discord says.
    pub extra_emoji_slots: Option<u16>,
}

impl GuildSettings {
    /// Whether Discord gives the server a feature.
    pub fn has(&self, feature: &str) -> bool {
        self.features.iter().any(|known| known == feature)
    }
}

/// A Discord server's profile, as Server Profile shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerProfile {
    pub name: String,
    pub description: String,
    /// The address of its icon, when it has one; see
    /// [`DiscordCommand::Pictures`].
    pub icon: Option<String>,
}

/// What saving a page of a Discord server's settings changes: each field
/// that does.
#[derive(Clone, Debug)]
pub enum ServerSettingsChange {
    Profile {
        name: Option<String>,
        description: Option<String>,
        /// A new icon, or `None` to remove it.
        icon: Option<Option<PickedPicture>>,
    },
    /// Engagement's and Boost Perks', saved with `PATCH /guilds/{id}`.
    Guild {
        /// A channel by its Discord id, or `None` for none.
        system_channel: Option<Option<String>>,
        system_flags: Option<u64>,
        default_notifications: Option<u8>,
        afk_channel: Option<Option<String>>,
        afk_timeout: Option<u32>,
        banner: Option<Option<PickedPicture>>,
        splash: Option<Option<PickedPicture>>,
        progress_bar: Option<bool>,
        verification_level: Option<u8>,
        explicit_content_filter: Option<u8>,
    },
    /// Whether moderators need two-factor authentication, 1, or not, 0,
    /// saved with `POST /guilds/{id}/mfa`.
    MfaLevel(u8),
    /// Roles': the roles that move, as `(id, position)`, then the open
    /// role, if it changed.
    Roles {
        positions: Vec<(String, i64)>,
        role: Option<Box<RoleChange>>,
    },
}

/// This account's profile as its editor shows it, in a Discord server or
/// its main one: what it set, each empty where it goes by `fallback`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OwnProfile {
    /// The server nickname, or the display name.
    pub name: String,
    pub pronouns: String,
    pub bio: String,
    /// The addresses of its avatar and banner, when set; see
    /// [`DiscordCommand::Pictures`].
    pub avatar: Option<String>,
    pub banner: Option<String>,
    /// The main profile's banner colour; a server has none of its own.
    pub accent: Option<u32>,
    /// What shows where a field is empty: in a server, the main profile;
    /// in the main profile, the username and Discord's default avatar.
    pub fallback: Profile,
}

/// A picture of a profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfilePicture {
    Avatar,
    Banner,
}

/// A picture chosen for a profile: the file Discord takes, by its type and
/// bytes, and a preview at the size the editor shows it.
#[derive(Clone, Debug)]
pub struct PickedPicture {
    pub mime: &'static str,
    pub data: Arc<[u8]>,
    pub preview: Arc<Picture>,
}

/// What changes in this account's profile: each field that does, a
/// picture to `None` to go by [`OwnProfile::fallback`] again, as an empty
/// text does.
#[derive(Clone, Debug, Default)]
pub struct ProfileChange {
    /// The server nickname, or the display name.
    pub name: Option<String>,
    pub pronouns: Option<String>,
    pub bio: Option<String>,
    pub avatar: Option<Option<PickedPicture>>,
    pub banner: Option<Option<PickedPicture>>,
    /// The main profile's banner colour, `None` for Discord's default.
    pub accent: Option<Option<u32>>,
    /// The main profile's two theme colours, `None` for none.
    pub theme: Option<Option<[u32; 2]>>,
    /// The main profile's name style, `None` for none.
    pub name_style: Option<Option<NameStyle>>,
    /// The server whose tag the main profile wears, `None` for no tag.
    pub primary_server: Option<Option<String>>,
}

/// A change to how the Discord account stands with someone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelationshipChange {
    Unfriend,
    Block,
    Unblock,
    /// Discord hides an ignored user's messages and quiets their DMs, and
    /// doesn't tell them.
    Ignore,
    Unignore,
}

/// A change to a member of a Discord server, which their server's
/// permissions and role hierarchy allow; see
/// [`crate::application::Application::member_choices`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MemberChange {
    /// Their nickname in the server; empty resets it.
    Nickname(String),
    /// Give them a role, or take it away.
    Role {
        role: String,
        add: bool,
    },
    /// Time them out until then, in Unix milliseconds, or with none end
    /// their timeout. The reason goes to the server's audit log.
    Timeout {
        until_ms: Option<u64>,
        reason: String,
    },
    Kick {
        reason: String,
    },
    /// Ban them, deleting what they wrote in the last `delete_seconds`.
    Ban {
        delete_seconds: u32,
        reason: String,
    },
    /// Mute or deafen them in the server's voice channels, or undo it.
    ServerMute(bool),
    ServerDeafen(bool),
    /// Move them to another voice channel of the server, by its room id,
    /// or with none disconnect them from voice.
    Move(Option<String>),
}

/// How long a Discord DM, server, channel or category stays muted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Muting {
    Off,
    Minutes(u32),
    /// Until it's unmuted.
    Always,
}

/// Who carries out a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Route {
    Voice,
    Matrix,
    Discord,
    /// Every network, each for its own rooms.
    Every,
}

impl Command {
    /// Which network a command is for: the one whose room or account it
    /// names, or every network when it changes which room is open.
    pub(crate) fn route(&self) -> Route {
        let network = |room: &str| match Network::of(room) {
            Network::Discord => Route::Discord,
            Network::Matrix => Route::Matrix,
        };
        match self {
            Command::Voice(_) => Route::Voice,
            // Only Discord's videos and voice messages play for now.
            Command::Discord(_)
            | Command::Video(_)
            | Command::PauseVoiceMessage
            | Command::TuneVoiceMessage(_)
            | Command::Aside(_) => Route::Discord,
            Command::Open(_) | Command::CloseRoom | Command::FindPeople { .. } => Route::Every,
            Command::Send { room, .. }
            | Command::Edit { room, .. }
            | Command::React { room, .. }
            | Command::Reactors { room, .. }
            | Command::Vote { room, .. }
            | Command::SendPoll { room, .. }
            | Command::EndPoll { room, .. }
            | Command::Voters { room, .. }
            | Command::RemoveReactor { room, .. }
            | Command::Delete { room, .. }
            | Command::Pin { room, .. }
            | Command::SuppressEmbeds { room, .. }
            | Command::Retry { room, .. }
            | Command::Cancel { room, .. }
            | Command::SaveAttachment { room, .. }
            | Command::CopyAttachment { room, .. }
            | Command::ViewImage { room, .. }
            | Command::PlayVideo { room, .. }
            | Command::PlayVoiceMessage { room, .. }
            | Command::MoveVoiceMessage { room, .. }
            | Command::Typing { room, .. }
            | Command::MarkRead { room, .. }
            | Command::SaveDraft { room, .. }
            | Command::VisibleMessages { room, .. }
            | Command::Earlier(room)
            | Command::Later(room)
            | Command::Around { room, .. }
            | Command::Present(room) => network(room),
            // Forwarding doesn't cross networks; Discord says so.
            Command::Forward { room, target, .. } => match network(room) {
                Route::Matrix => network(target),
                route => route,
            },
            Command::StartDm { discord: true, .. } => Route::Discord,
            Command::StartDm { discord: false, .. } => Route::Matrix,
            // Signing out of a build without Matrix unlinks Discord instead.
            Command::Recover(_) | Command::RefreshTrust | Command::RetrySync | Command::Logout => {
                Route::Matrix
            }
        }
    }
}

/// What fell short of a forward to one conversation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ForwardFailure {
    /// The message wasn't forwarded there, and why.
    Forward(String),
    /// It was, but the message added to it wasn't sent, and why.
    Note(String),
}

pub enum Event {
    /// A bot answered an interaction with a form, as Discord sent it, with
    /// the interaction's `nonce`.
    InteractionModal(serde_json::Value),
    /// Discord or the bot refused the interaction with this nonce, and why,
    /// in words to show.
    InteractionFailed {
        nonce: String,
        reason: String,
    },
    /// The bot answered the interaction with this nonce.
    InteractionSucceeded(String),
    /// Discord took the interaction with this nonce but said nothing more of
    /// it in time, as across a reconnect.
    InteractionSettled(String),
    /// Discord passed the interaction with this nonce to its app, which gave
    /// it `id`: the answer's message names it in `interaction_metadata`
    /// ([`ChatMessage::interaction`]), which ends a command's "Sending
    /// command…" row.
    InteractionCreated {
        nonce: String,
        id: String,
    },
    /// The commands of `room`'s indexes, its server's or DM's merged with
    /// the account's own, or why they couldn't be fetched. Which of them
    /// the person may use there is `Application::slash_commands`'s to say.
    CommandIndex {
        room: String,
        index: Result<Arc<CommandIndex>, String>,
    },
    /// A server's command index is out of date, and those of the DMs with
    /// its bots, or with none every index: the next use asks again.
    CommandIndexChanged {
        guild: Option<String>,
    },
    /// An app's choices for the option being typed, for the autocomplete
    /// with this nonce, the newest, as Discord sent them: `{name, value}`
    /// each.
    AutocompleteChoices {
        nonce: String,
        choices: serde_json::Value,
    },
    /// The GIF picker's home, or why it couldn't load.
    GifCategories(Result<(Vec<GifCategory>, Option<Gif>), String>),
    /// GIFs for a search, or with `None` those trending, or why not.
    Gifs {
        query: Option<String>,
        result: Result<Vec<Gif>, String>,
    },
    GifSuggestions {
        query: String,
        terms: Vec<String>,
    },
    /// The account's favourite GIFs, all of them, as fetched or as another
    /// client changed them; or why they couldn't be fetched.
    FavoriteGifs(Result<Vec<FavoriteGif>, String>),
    /// The favourite GIFs as Yapfast last saw them, to show until Discord's
    /// come.
    KeptFavoriteGifs(Vec<FavoriteGif>),
    /// The Discord servers and channels the account used, by id, as fetched
    /// or as another client counted them; or why they couldn't be fetched.
    PlacesUsed(Result<Vec<(String, PlaceUses)>, String>),
    /// The account's favourite emoji and the emoji it uses, as fetched or as
    /// another client changed them.
    DiscordEmojis(DiscordEmojis),
    /// A GIF's picture, or none when it failed.
    GifPicture {
        url: String,
        picture: Option<Arc<Picture>>,
    },
    /// Discord's default sticker packs, or why they couldn't be fetched.
    StickerPacks(Result<Vec<StickerCollection>, String>),
    /// The default sticker packs Yapfast kept, to show until Discord's come.
    KeptStickerPacks(Vec<StickerCollection>),
    /// A sticker's picture for the picker's tile, or none when it failed.
    StickerPicture {
        url: String,
        picture: Option<Arc<Picture>>,
    },
    /// A sticker was sent, or why it couldn't be.
    StickerSent {
        room: String,
        result: Result<(), String>,
    },
    Voice(voice::State),
    /// Someone started a Discord Activity in this Discord channel.
    DiscordActivityStarted(String),
    /// A profile [`DiscordCommand::Profile`] asked for, or why Discord didn't give it.
    Profile {
        user: String,
        result: Result<Profile, String>,
    },
    /// The badges of a profile [`Event::Profile`] brought, now with the levels
    /// their tooltips show, which Discord answers after the profile.
    BadgeLevels {
        user: String,
        badges: Vec<ProfileBadge>,
    },
    /// The layers of a profile effect a [`Profile::effect`] names.
    ProfileEffect(Arc<ProfileEffect>),
    /// Someone's presence in the server their open profile is from, which
    /// Discord answers apart from the profile.
    ProfilePresence {
        user: String,
        presence: Presence,
        activity: Option<String>,
        activities: Activities,
    },
    /// The layers of the frame of `user`'s profile, which the shop
    /// described after [`Event::Profile`] came.
    ProfileFrame {
        user: String,
        frame: Arc<[ProfileFrameLayer]>,
    },
    /// The Activity panel's feed, in Discord's order; empty if it can't be had.
    ActivityFeed(Arc<[FeedEntry]>),
    /// It's time to ask for the Activity panel's feed again.
    ActivityFeedDue,
    /// The answer to [`DiscordCommand::ActivityPeople`].
    ActivityPeople {
        room: String,
        people: Arc<[FeedPerson]>,
    },
    /// The wishlist [`DiscordCommand::Wishlist`] asked for, as it turned out.
    Wishlist {
        id: String,
        wishlist: Wishlist,
    },
    /// The board [`DiscordCommand::ProfileBoard`] named, with what Discord
    /// didn't say left as it was.
    ProfileBoard {
        user: String,
        widgets: Vec<ProfileWidget>,
    },
    /// What [`DiscordCommand::ProfileRecent`] found; nothing if Discord didn't say.
    ProfileRecent {
        user: String,
        recent: Vec<RecentActivity>,
    },
    /// The addresses [`DiscordCommand::ActivityLinks`] asked for of `user`'s
    /// activity in `session` of `application`, in the buttons' order (none
    /// for a button Discord gave none), or why they didn't come.
    ActivityLinks {
        user: String,
        session: String,
        application: String,
        result: Result<Vec<Option<String>>, String>,
    },
    /// The profile Yapfast kept of someone [`DiscordCommand::Profile`] asked
    /// for, to show until [`Event::Profile`] comes.
    KeptProfile {
        user: String,
        profile: Profile,
    },
    /// Discord's servers, voice channels and who is in them.
    #[cfg(feature = "discord")]
    Discord(Arc<yapfast_discord::service::Snapshot>),
    /// The plugin system: a hook's answer or a plugin's state change from the
    /// bridge, or something a tap saw that a plugin subscribed to. It arrives
    /// by the same path as every other event, which is how a held send
    /// completes without anything polling for it.
    #[cfg(feature = "plugins")]
    Plugin(crate::application::plugins::News),
    /// How one Discord request made for a plugin met Discord's rate limits.
    #[cfg(feature = "plugins")]
    PluginRate {
        plugin: String,
        note: crate::plugins::rates::Note,
    },
    /// The Discord session is about to publish these activities on the
    /// account: the plugins' `activity_pre_publish` chain may rewrite them,
    /// answered with [`DiscordCommand::PluginPresence`] under `id`.
    #[cfg(feature = "plugins")]
    PluginPresence {
        id: u64,
        activities: serde_json::Value,
    },
    /// The answer to a [`DiscordCommand::PluginAsk`], for the plugin's call.
    #[cfg(feature = "plugins")]
    PluginAnswered {
        plugin: String,
        call: u64,
        answer: yapfast_plugin_api::call::HostReturn,
    },
    /// What the linked Spotify plays, from the song the session shares, for a
    /// plugin's `spotify_state`.
    #[cfg(feature = "plugins")]
    SpotifyShared(serde_json::Value),
    /// The video [`Command::PlayVideo`] plays, as it changes; none once it stops.
    Video(Option<Video>),
    /// The voice message [`Command::PlayVoiceMessage`] plays, as it
    /// changes; none once it stops.
    VoiceMessage(Option<VoicePlayback>),
    /// An image [`Command::ViewImage`] asked for, or why it can't show.
    Image {
        request: u64,
        room: String,
        item: String,
        index: usize,
        picture: Result<Arc<Picture>, &'static str>,
    },
    /// A new message to notify the person of.
    Notify(Notification),
    /// A role's name, colour and the members known to have it.
    RoleMembers {
        room: String,
        role: String,
        name: String,
        color: Option<u32>,
        members: Vec<ChatMember>,
    },
    /// People to start a DM with, from Discord or from Matrix.
    People {
        query: String,
        discord: bool,
        people: Vec<Contact>,
    },
    /// The DM [`Command::StartDm`] asked for, by room id, or why it couldn't start.
    DmStarted(Result<String, String>),
    /// Whether [`DiscordCommand::OpenThread`] learned of the thread, which
    /// lists once the next snapshot comes, or why not.
    ThreadOpened {
        room: String,
        result: Result<(), String>,
    },
    /// Whether [`DiscordCommand::AddFriend`]'s request went: to whom, or why not.
    FriendAdded(Result<String, String>),
    /// [`DiscordCommand::Note`]'s note, empty for none, or why it didn't come.
    Note {
        user: String,
        result: Result<String, String>,
    },
    /// Whether [`DiscordCommand::SetNote`] or [`DiscordCommand::SetNickname`]
    /// saved it, or why not.
    PersonSaved(Result<(), String>),
    /// Whether [`DiscordCommand::SetCustomStatus`] changed it, or why not.
    CustomStatusSet(Result<(), String>),
    /// Whether [`DiscordCommand::SetStatus`] changed it, or why not.
    StatusSet(Result<(), String>),
    /// Whether the account's server folders were saved.
    ServerFiled(Result<(), String>),
    /// Whether [`DiscordCommand::EditFolder`] saved the folder's name and
    /// colour, or took it apart, or why not.
    FolderSaved(Result<(), String>),
    /// Whether [`DiscordCommand::FavoriteChannel`] was saved, or why not.
    ChannelFavorited(Result<(), String>),
    /// Whether [`DiscordCommand::ShowGame`] changed it, or why not.
    ShowGameSet(Result<(), String>),
    /// Whether [`DiscordCommand::SoundboardVolume`] changed it, or why not.
    SoundboardVolumeSet(Result<(), String>),
    /// [`DiscordCommand::SoundCatalog`]'s sounds, in groups as the
    /// soundboard shows them, or why they didn't come.
    SoundCatalog(Result<Arc<[crate::voice::SoundGroup]>, String>),
    /// Whether [`DiscordCommand::SetJoinSound`] changed it, or why not.
    JoinSoundSet(Result<(), String>),
    /// [`DiscordCommand::Unlink`] forgot the account, or
    /// [`DiscordCommand::RemoveAccount`] forgot the last one.
    DiscordUnlinked,
    /// The Discord accounts linked on this device, and which is active. Sent
    /// when Yapfast starts with any, and after each change to them.
    DiscordAccounts {
        accounts: Vec<DiscordAccount>,
        /// The active account's id; empty when none is linked.
        active: String,
    },
    /// The active Discord account is another now: what Yapfast showed of the
    /// one before belongs to it no longer.
    DiscordSwitched,
    /// The account just unlinked, or signed out of, with none left, was
    /// linked with a pasted token, or before Yapfast kept how, so its session
    /// was left alone to avoid signing the original app out.
    DiscordSessionKept,
    /// [`DiscordCommand::Peek`]'s messages, oldest first, or why they didn't
    /// come.
    Peeked {
        room: String,
        result: Result<Vec<ChatMessage>, String>,
    },
    /// [`DiscordCommand::Unreads`]'s messages, or why they didn't come.
    Unreads {
        room: String,
        result: Result<UnreadPage, String>,
    },
    /// [`DiscordCommand::Pins`]'s messages, the latest pinned first, or why
    /// they didn't come.
    Pins {
        room: String,
        result: Result<Vec<ChatMessage>, String>,
    },
    /// [`DiscordCommand::RecentMentions`]'s messages for `query`, each with
    /// its room, the newest first, or why they didn't come.
    RecentMentions {
        query: MentionsQuery,
        result: Result<Vec<(String, ChatMessage)>, String>,
    },
    /// [`DiscordCommand::StartThread`]'s thread, by room id, in the channel
    /// `room`, or why it didn't start.
    ThreadStarted {
        room: String,
        result: Result<String, String>,
    },
    /// [`DiscordCommand::PostInForum`]'s post, by room id, in the forum
    /// `room`, or why it wasn't made.
    ForumPosted {
        room: String,
        result: Result<String, String>,
    },
    /// [`DiscordCommand::Threads`]'s page, and whether Discord has more
    /// after it, or why it didn't come.
    Threads {
        room: String,
        query: Option<String>,
        tags: Vec<String>,
        /// The tag setting the page was asked with.
        match_all: bool,
        offset: u32,
        result: Result<(Vec<ListedThread>, bool), String>,
        /// In a forum, its posts' first messages.
        starters: PostStarters,
    },
    /// [`DiscordCommand::Posts`]'s first messages in the forum `room`, or
    /// why they didn't come.
    Posts {
        room: String,
        result: Result<PostStarters, String>,
    },
    /// What [`DiscordCommand::Search`] came to, or why it couldn't search.
    Found {
        place: String,
        query: String,
        sort: SearchSort,
        offset: u32,
        result: Result<Searched, String>,
    },
    /// The open Discord channel's topic, when it opens and when it changes;
    /// none when it has none.
    Topic {
        room: String,
        topic: Option<Arc<Topic>>,
    },
    /// One page of discoverable servers from [`DiscordCommand::DiscoverServers`].
    DiscoverLoaded {
        category: Option<u32>,
        query: String,
        offset: u32,
        result: Result<DiscoveryPage, String>,
    },
    /// The icon read by [`DiscordCommand::ReadServerCreateIcon`].
    ServerCreateIconRead(Result<PickedPicture, String>),
    /// The server id created by [`DiscordCommand::CreateServer`], or an error.
    ServerCreated(Result<String, String>),
    /// The group [`DiscordCommand::AddToGroup`] made or added to, by room id,
    /// or why it couldn't.
    GroupChanged(Result<String, String>),
    /// The chosen group DM icon read by [`DiscordCommand::ReadGroupIcon`].
    GroupIconRead(Result<PickedPicture, String>),
    /// Whether [`DiscordCommand::EditGroupDm`] saved the group DM's name/icon.
    GroupEdited(Result<(), String>),
    /// Live elapsed time and recent amplitude bars while recording a voice message.
    VoiceRecordingProgress {
        room: String,
        duration_ms: u64,
        levels: Vec<u8>,
    },
    /// Voice recording finished sending, or failed to start/record/send.
    VoiceRecordingEnded(Result<(), String>),
    CallRegions(Result<Vec<VoiceRegion>, String>),
    /// A Discord channel's settings [`DiscordCommand::ChannelSettings`]
    /// asked for, by its room id, or why they didn't come.
    ChannelLoaded {
        room: String,
        result: Result<ChannelSettings, String>,
    },
    /// Whether Discord made, changed or deleted the channel a dialog asked
    /// it to: the room id of one it made, or why it didn't.
    ChannelSaved(Result<Option<String>, String>),
    /// Whether Discord took a [`DiscordCommand::ChangeOverwrites`], or why
    /// not.
    OverwritesChanged {
        room: String,
        result: Result<(), String>,
    },
    /// The members [`DiscordCommand::OverwriteNames`] asked about, named.
    OverwriteNames {
        room: String,
        members: Vec<RoleMember>,
    },
    /// This account's profile in a Discord server, by its server id, or
    /// its main profile, as [`DiscordCommand::OwnProfile`] asked, or why
    /// Discord didn't give it.
    OwnProfile {
        server: Option<String>,
        result: Result<OwnProfile, String>,
    },
    /// The picture [`DiscordCommand::ProfilePicture`] read, from `path`, or
    /// why it can't be one.
    ProfilePicture {
        kind: ProfilePicture,
        path: PathBuf,
        result: Result<PickedPicture, String>,
    },
    /// Whether Discord took the change to this account's profile in a
    /// server, or its main one, or why not.
    ProfileSaved {
        server: Option<String>,
        result: Result<(), String>,
    },
    /// Whether Discord accepted the new username, or why not.
    UsernameChanged(Result<String, String>),
    /// Discord holds a request back until this account confirms with
    /// two-factor authentication, by one of `methods` in Discord's order;
    /// [`DiscordCommand::FinishMfa`] or [`DiscordCommand::CancelMfa`]
    /// answers it by `id`.
    MfaRequired {
        id: u64,
        methods: Vec<MfaMethod>,
    },
    /// Whether Discord took a confirmation, or why not; the prompt stays
    /// open for another try when it didn't.
    MfaFinished {
        id: u64,
        result: Result<(), String>,
    },
    /// Where Discord texted a code for a prompt, or why it didn't.
    MfaTexted {
        id: u64,
        result: Result<String, String>,
    },
    /// A page of a Discord server's settings, by its server id, as
    /// [`DiscordCommand::ServerSettings`] asked, or why Discord didn't give
    /// it.
    ServerSettingsLoaded {
        server: String,
        section: SettingsSection,
        result: Result<ServerSettingsPage, String>,
    },
    /// The picture [`DiscordCommand::ServerPicture`] read, from `path`, or
    /// why it can't be one.
    ServerPicture {
        kind: ServerPicture,
        path: PathBuf,
        result: Result<PickedPicture, String>,
    },
    /// A Discord server's settings changed, by its server id, as
    /// GUILD_UPDATE gives them, for its open settings to follow.
    ServerSettingsChanged {
        server: String,
        settings: Box<GuildSettings>,
    },
    /// The page Discord took the change to a server's settings on, as it
    /// now stands, or why Discord didn't take it.
    ServerSettingsSaved {
        server: String,
        result: Result<ServerSettingsPage, String>,
    },
    /// Outcome of [`DiscordCommand::ServerSettingsExtra`].
    ServerSettingsExtraDone {
        server: String,
        result: Result<ServerSettingsExtraOutcome, String>,
    },
    /// A role was made or changed elsewhere, or by this account, as
    /// GUILD_ROLE_CREATE and GUILD_ROLE_UPDATE give it, for an open Roles
    /// to follow; its member count isn't known.
    ServerRoleChanged {
        server: String,
        role: Box<RoleDetail>,
    },
    ServerRoleDeleted {
        server: String,
        role: String,
    },
    /// Bans Discord sent for [`BansAction::More`] or [`BansAction::Search`],
    /// or why not.
    BansLoaded {
        server: String,
        searched: bool,
        result: Result<Vec<Ban>, String>,
    },
    /// The audit log page [`DiscordCommand::AuditLog`] asked for, or why
    /// Discord didn't send it.
    AuditLogLoaded {
        server: String,
        query: AuditQuery,
        result: Result<AuditLog, String>,
    },
    /// The members [`DiscordCommand::Members`] asked for, and how many
    /// match in all, or why Discord didn't send them.
    MembersFound {
        server: String,
        query: MembersQuery,
        result: Result<(Vec<ListedMember>, Option<u64>), String>,
    },
    /// Discord is indexing the server before it can search its members.
    MembersIndexing {
        server: String,
        query: MembersQuery,
    },
    /// A server's invites again, or why not.
    InvitesLoaded {
        server: String,
        result: Result<Vec<ServerInvite>, String>,
    },
    /// Whether Discord revoked an invite.
    InviteRevoked {
        server: String,
        code: String,
        result: Result<(), String>,
    },
    /// When a server's paused invites and DMs now resume, or why Discord
    /// didn't pause or resume them.
    ServerPaused {
        server: String,
        result: Result<(Option<u64>, Option<u64>), String>,
    },
    /// How many of a server's members are online, and whether Discover lists
    /// it, as [`DiscordCommand::ServerPreview`] asked for the card of one of
    /// its emoji; or why Discord didn't answer.
    ServerPreview {
        server: String,
        result: Result<ServerPreview, String>,
    },
    /// What a server tag's card shows of the server it's from, as
    /// [`DiscordCommand::TagServer`] asked.
    TagServer {
        server: String,
        result: TagServerAnswer,
    },
    /// Whether what Emoji asked of Discord went, uploading or not, and the
    /// server's emoji after it, when Discord sent them.
    EmojisChanged {
        server: String,
        upload: bool,
        result: Result<(), String>,
        emojis: Option<Vec<ServerEmoji>>,
    },
    /// The same for Stickers: `form` for an upload or an edit.
    StickersChanged {
        server: String,
        form: bool,
        result: Result<(), String>,
        stickers: Option<Vec<ServerSticker>>,
    },
    /// A server's stickers changed, as GUILD_STICKERS_UPDATE gives them,
    /// for an open Stickers.
    ServerStickers {
        server: String,
        stickers: Vec<ServerSticker>,
    },
    /// What Soundboard in Server Settings asked of Discord, and the server's
    /// sounds after it.
    SoundboardChanged {
        server: String,
        form: bool,
        result: Result<(), String>,
        sounds: Option<Vec<ServerSound>>,
    },
    /// The audio file [`DiscordCommand::ServerSoundFile`] read, or why it was
    /// refused.
    ServerSoundFile {
        path: PathBuf,
        result: Result<PickedSound, String>,
    },
    /// Whether Discord lifted a user's ban, or why not.
    Unbanned {
        server: String,
        user: String,
        result: Result<(), String>,
    },
    /// Someone was banned elsewhere, or unbanned, as GUILD_BAN_ADD and
    /// GUILD_BAN_REMOVE say, for an open Bans to follow.
    ServerBan {
        server: String,
        ban: Box<Ban>,
        banned: bool,
    },
    /// The members [`RoleAction::Members`] found holding a role, or why
    /// not.
    RoleHolders {
        server: String,
        role: String,
        result: Result<Vec<RoleMember>, String>,
    },
    /// How many members hold a role after a membership change.
    RoleCount {
        server: String,
        role: String,
        count: u64,
    },
    /// The members [`RoleAction::FindMembers`] found for a text.
    RoleCandidates {
        server: String,
        query: String,
        members: Vec<RoleMember>,
    },
    /// Whether this account left a Discord server or group DM, by its
    /// server or room id, or why not.
    Left {
        place: String,
        result: Result<(), String>,
    },
    /// Whether a Discord server's privacy settings were saved, or why not.
    ServerPrivacySaved {
        server: String,
        result: Result<(), String>,
    },
    /// Whether Discord deleted a server, or why not.
    ServerDeleted {
        server: String,
        result: Result<(), String>,
    },
    /// Whether Discord gave a server away, or why not.
    ServerTransferred {
        server: String,
        result: Result<(), String>,
    },
    /// Whether Discord emailed the code to give a server away, or why not.
    ServerPincodeSent {
        server: String,
        result: Result<(), String>,
    },
    /// The code of the invite [`DiscordCommand::CreateInvite`] made to a
    /// channel, by its room id, or why Discord made none.
    InviteMade {
        room: String,
        result: Result<String, String>,
    },
    /// Whether [`DiscordCommand::SendInvite`] or
    /// [`DiscordCommand::SendInviteLink`] sent a Discord user an invite to
    /// the channel by its room id, or a server by its server id, or why not.
    InviteSent {
        user: String,
        room: String,
        result: Result<(), String>,
    },
    /// What the invite [`DiscordCommand::ResolveInvite`] looked up by its
    /// code shows, or why Discord showed nothing.
    InviteResolved {
        code: String,
        result: Result<InvitePreview, String>,
    },
    /// The address of the page with a captcha Discord asked for before
    /// joining by the invite with this code.
    JoinCaptcha {
        code: String,
        page: String,
    },
    /// Discord asked for a captcha on an API action: `Some(page)` opens the
    /// challenge in the browser, and `None` clears the waiting notice.
    Captcha(Option<String>),
    /// The server [`DiscordCommand::JoinServer`] joined by the invite with
    /// this code, or why it didn't.
    ServerJoined {
        code: String,
        result: Result<JoinedServer, String>,
    },
    /// What [`DiscordCommand::LoadConnectedApps`] found, or why not.
    ConnectedAppsLoaded(Result<ConnectedApps, String>),
    /// The linked account `kind`/`id` as Discord now has it, none once
    /// unlinked, or why it didn't change.
    LinkedAccountChanged {
        kind: String,
        id: String,
        result: Result<Option<LinkedAccount>, String>,
    },
    /// Where to sign in to link an account of `kind`, or why not.
    LinkAccountAt {
        kind: String,
        result: Result<String, String>,
    },
    /// Whether the app authorization `id` was taken back.
    Deauthorized {
        id: String,
        result: Result<(), String>,
    },
    /// What [`DiscordCommand::LoadOnboarding`] fetched for `server`.
    OnboardingLoaded {
        server: String,
        result: Result<OnboardingData, String>,
    },
    /// Whether [`DiscordCommand::SubmitOnboarding`] succeeded for `server`.
    OnboardingSubmitted {
        server: String,
        result: Result<(), String>,
    },
    /// What the scheduled event [`DiscordCommand::ResolveEvent`] looked
    /// up by its id shows, or why Discord showed nothing.
    EventResolved {
        event: String,
        result: Result<EventPreview, String>,
    },
    /// Whether [`DiscordCommand::SetEventInterest`] marked this account
    /// `interested` in the event with this id, or why it didn't.
    EventInterestSet {
        event: String,
        interested: bool,
        result: Result<(), String>,
    },
    /// What the gift [`DiscordCommand::ResolveGift`] looked up by its
    /// code shows, or why Discord showed nothing.
    GiftResolved {
        code: String,
        result: Result<GiftPreview, String>,
    },
    /// Discord's quests, offered and claimed, after
    /// [`DiscordCommand::LoadQuests`], or why they couldn't be read.
    QuestsLoaded {
        generation: u64,
        result: Result<(Vec<crate::storefront::Quest>, Vec<crate::storefront::Quest>), String>,
    },
    /// Whether [`DiscordCommand::AcceptQuest`] accepted the quest with
    /// this id, or why Discord refused.
    QuestAccepted {
        generation: u64,
        id: String,
        result: Result<(), String>,
    },
    /// How far Discord counts the quest's video watched after
    /// [`DiscordCommand::ReportQuestVideo`], as its status and seconds
    /// done, or why it didn't take it.
    QuestProgress {
        generation: u64,
        id: String,
        result: Result<(crate::storefront::QuestStatus, u64), String>,
    },
    /// The address of the page with a captcha Discord asked for before
    /// giving the reward of the quest with this id.
    QuestCaptcha {
        generation: u64,
        id: String,
        page: String,
    },
    /// Whether [`DiscordCommand::ClaimQuest`] claimed the reward of the
    /// quest with this id, or why Discord refused.
    QuestClaimed {
        generation: u64,
        id: String,
        result: Result<(), String>,
    },
    /// Discord's Shop categories and this account's Orbs, after
    /// [`DiscordCommand::LoadShop`], or why they couldn't be read.
    ShopLoaded {
        generation: u64,
        result: Result<(Vec<crate::storefront::Category>, Option<u64>), String>,
    },
    /// Whether [`DiscordCommand::BuyProduct`] bought the product with
    /// this SKU with Orbs, or why Discord refused.
    ProductBought {
        generation: u64,
        sku: String,
        result: Result<(), String>,
    },
    /// Whether [`DiscordCommand::RedeemGift`] redeemed the gift with
    /// this code, or why it didn't.
    GiftRedeemed {
        code: String,
        result: Result<(), String>,
    },
    /// What the authorization [`DiscordCommand::ResolveOAuth`] looked
    /// up by its link's query shows, or why Discord showed nothing.
    OAuthResolved {
        query: String,
        result: Result<OAuthPreview, String>,
    },
    /// The address [`DiscordCommand::AuthorizeOAuth`] sends the person
    /// to next, for the link with this query, or why it didn't.
    OAuthAuthorized {
        query: String,
        result: Result<String, String>,
    },
    /// The roles and groups a message in a room may mention.
    MentionGroups {
        room: String,
        groups: Vec<MentionGroup>,
    },
    /// Members whose names start with `query`, for mentioning.
    MemberMatches {
        room: String,
        query: String,
        members: Vec<ChatMember>,
    },
    /// Who else is typing in a room now, by name.
    Typing {
        room: String,
        names: Vec<String>,
    },
    /// A picture [`DiscordCommand::Pictures`] asked for, decoded.
    Picture {
        url: String,
        picture: Arc<Picture>,
    },
    Connected {
        user: String,
        trusted: bool,
        storage: &'static str,
    },
    Rooms(RoomIndex),
    Timeline {
        room: String,
        /// Shared, so a backend can send rows that didn't change again
        /// without copying them.
        messages: Vec<Arc<ChatMessage>>,
    },
    RoomError {
        room: String,
        message: String,
    },
    /// A page of history [`Command::Earlier`], [`Command::Later`] or
    /// [`Command::Around`] asked for, or a Discord channel's newest, is in
    /// the room's timeline, or why there's none.
    HistoryLoaded {
        room: String,
        direction: Direction,
        history: History,
    },
    /// The open room's joined members, by role and then name.
    Members {
        room: String,
        members: Result<Vec<ChatMember>, &'static str>,
    },
    /// A Discord server channel's member list: the members Discord sent,
    /// and where they fall in the list sized to its full count.
    MemberRows {
        room: String,
        members: Vec<ChatMember>,
        rows: MemberRows,
    },
    /// The send queue accepted or refused a message; delivery shows on its timeline item.
    SendResult {
        room: String,
        body: String,
        result: Result<(), &'static str>,
    },
    EditResult {
        room: String,
        item: String,
        result: Result<(), String>,
    },
    /// [`Command::Reactors`]'s page, or [`Command::Voters`]', or why it
    /// didn't come.
    Reactors {
        room: String,
        item: String,
        key: String,
        after: Option<String>,
        limit: u32,
        result: Result<Vec<Reactor>, String>,
    },
    /// [`Command::SendPoll`]'s poll went up in `room`, or why it didn't.
    PollPosted {
        room: String,
        result: Result<(), String>,
    },
    /// A message was forwarded to `room`, with the message added to it, or
    /// what fell short.
    Forwarded {
        request: u64,
        room: String,
        result: Result<(), ForwardFailure>,
    },
    /// A draft saved by an earlier run.
    Draft {
        room: String,
        body: String,
    },
    Saved {
        room: String,
        name: String,
        result: Result<(), &'static str>,
    },
    /// The picture [`Command::CopyAttachment`] downloaded: the file as it
    /// came, for the clipboard; or why it couldn't.
    Copied(Result<Vec<u8>, &'static str>),
    Trust {
        trusted: bool,
        error: Option<&'static str>,
    },
    Sync(bool),
    Error(String),
    LoggedOut,
    /// The plugin runtime changed what a plugin draws.
    #[cfg(feature = "plugins")]
    PluginSlot(crate::plugins::slots::Output),
}

pub fn sort_members(members: &mut [ChatMember]) {
    members.sort_by(|a, b| {
        a.role
            .cmp(&b.role)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.id.cmp(&b.id))
    });
}

/// Decode an image with dimension and allocation limits, then shrink it for the timeline.
#[cfg(any(feature = "matrix", test))]
pub(crate) fn decode_preview(data: &[u8]) -> Option<Picture> {
    decode_picture(data, PREVIEW_WIDTH, PREVIEW_HEIGHT)
}

/// Decode an image for the viewer, shrunk to fit a large window.
#[cfg(any(feature = "matrix", test))]
pub(crate) fn decode_view(data: &[u8]) -> Option<Picture> {
    decode_picture(data, VIEW_WIDTH, VIEW_HEIGHT)
}

/// Decode an image with dimension and allocation limits, shrunk to fit `width`
/// by `height`. A smaller image keeps its size: enlarging it would blur it
/// and cost memory, and the viewer sizes images from their own dimensions.
pub fn decode_picture(data: &[u8], width: u32, height: u32) -> Option<Picture> {
    decode_kept_picture(data.into(), width, height, None)
}

/// The picture in `file`, as [`decode_picture`] decodes one, read where it
/// is: none of it is copied to memory, and an animation's frames come from
/// the file as they show.
pub fn decode_picture_at(file: &std::path::Path, width: u32, height: u32) -> Option<Picture> {
    let opened = std::fs::File::open(file).ok()?;
    // SAFETY: Yapfast's own files, which nothing changes while they're read.
    let data = unsafe { memmap2::Mmap::map(&opened) }.ok()?;
    decode_kept_picture((&data[..]).into(), width, height, Some(file))
}

/// A Lottie sticker's JSON, decoded as [`decode_picture`] decodes a picture.
/// Only what [`yapfast_discord::ready::lottie_sticker`] names comes here:
/// ThorVG's parser never sees pictures from anyone else.
#[cfg(feature = "discord")]
pub(crate) fn decode_lottie(data: &[u8], width: u32, height: u32) -> Option<Picture> {
    decode_kept_lottie(data, width, height, None)
}

/// [`decode_lottie`] for the JSON in `file`.
#[cfg(all(test, feature = "discord"))]
pub(crate) fn decode_lottie_at(file: &std::path::Path, width: u32, height: u32) -> Option<Picture> {
    decode_kept_lottie(&std::fs::read(file).ok()?, width, height, Some(file))
}

#[cfg(feature = "discord")]
fn decode_kept_lottie(
    data: &[u8],
    width: u32,
    height: u32,
    kept: Option<&std::path::Path>,
) -> Option<Picture> {
    let mut frames = crate::lottie::Frames::new(data, width, height)?;
    Some(Picture {
        width: frames.width,
        height: frames.height,
        rgba: Pixels::new(frames.width, frames.height, frames.next()?),
        animation: Some(Animation {
            delays: std::mem::take(&mut frames.delays),
            plays: 0,
            file: AnimationFile::of(data, kept),
            format: AnimationFormat::Lottie,
        }),
    })
}

/// Discord serves ordinary icons and avatars at this size.
#[cfg(feature = "discord")]
pub(crate) const ICON_SIDE: u32 = 128;

/// An owned input lets the first fitted copy replace the source pixels.
#[cfg(feature = "discord")]
pub(crate) fn decode_icon(data: Vec<u8>) -> Option<Picture> {
    decode_kept_picture(data.into(), ICON_SIDE, ICON_SIDE, None)
}

/// [`decode_picture`], with an animation reading its frames from `kept`
/// when it's `data`'s file, rather than from a copy of `data`.
fn decode_kept_picture(
    input: std::borrow::Cow<'_, [u8]>,
    width: u32,
    height: u32,
    kept: Option<&std::path::Path>,
) -> Option<Picture> {
    let data = input.as_ref();
    #[cfg(feature = "discord")]
    if crate::video::is_video(data) {
        return crate::video::decode_kept_animation(data, width, height, kept);
    }
    let mut reader = image::ImageReader::new(std::io::Cursor::new(data))
        .with_guessed_format()
        .ok()?;
    let format = reader.format()?;
    if let Some(animation) = decode_animation(data, format, width, height, kept) {
        return Some(animation);
    }
    reader.limits(picture_limits());
    let decoded = reader.decode().ok()?;
    // Only keep an icon's source when it saves at least a quarter of the
    // pixels and restoring it never involves a large decode or resize.
    #[cfg(feature = "discord")]
    if format == image::ImageFormat::Png
        && decoded.width() == ICON_SIDE
        && decoded.height() == ICON_SIDE
        && input.len() < (ICON_SIDE * ICON_SIDE * 3) as usize
        && let std::borrow::Cow::Owned(png) = input
    {
        let mut picture = still_picture(decoded, width, height);
        let source = IconSource {
            first: Some(picture.rgba),
            png: png.into_boxed_slice(),
        };
        picture.rgba = Pixels(Storage::Icon(Box::new(Icon {
            source: std::sync::Mutex::new(source),
            full: std::sync::OnceLock::new(),
        })));
        return Some(picture);
    }
    Some(still_picture(decoded, width, height))
}

fn picture_limits() -> image::Limits {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(256 * 1024 * 1024);
    limits
}

/// Read a still directly from the encrypted cache's seekable reader.
/// Animations and videos need the frame index built by decode_picture.
#[cfg(feature = "discord")]
pub(crate) fn read_still(
    mut input: impl std::io::BufRead + std::io::Seek,
    width: u32,
    height: u32,
) -> Option<Picture> {
    use image::{
        ImageFormat,
        codecs::{png::PngDecoder, webp::WebPDecoder},
    };

    // As ImageReader::decode does, reserve the output before handing
    // the decoder the remaining budget.
    fn decode(mut decoder: impl image::ImageDecoder) -> Option<image::DynamicImage> {
        let mut limits = picture_limits();
        limits.reserve(decoder.total_bytes()).ok()?;
        decoder.set_limits(limits).ok()?;
        image::DynamicImage::from_decoder(decoder).ok()
    }

    let mut reader = image::ImageReader::new(&mut input)
        .with_guessed_format()
        .ok()?;
    let decoded = match reader.format()? {
        ImageFormat::Jpeg => {
            reader.limits(picture_limits());
            reader.decode().ok()?
        }
        ImageFormat::Png => {
            let png = PngDecoder::with_limits(reader.into_inner(), picture_limits()).ok()?;
            if png.is_apng().ok()? {
                return None;
            }
            decode(png)?
        }
        ImageFormat::WebP => {
            let webp = WebPDecoder::new(reader.into_inner()).ok()?;
            if webp.has_animation() {
                return None;
            }
            decode(webp)?
        }
        _ => return None,
    };
    // A decoder may stop at the last pixel. Read through the end so
    // the encrypted cache also authenticates the final chunk.
    std::io::copy(&mut input, &mut std::io::sink()).ok()?;
    Some(still_picture(decoded, width, height))
}

fn still_picture(decoded: image::DynamicImage, width: u32, height: u32) -> Picture {
    let picture = if decoded.width() > width || decoded.height() > height {
        decoded.thumbnail(width, height)
    } else {
        decoded
    }
    .into_rgba8();
    Picture {
        width: picture.width(),
        height: picture.height(),
        rgba: Pixels::new(picture.width(), picture.height(), picture.into_raw()),
        animation: None,
    }
}

/// An SVG drawn to fit `width` by `height`, keeping its shape. Only for Discord's
/// own assets: [`decode_picture`] leaves SVGs out, as anyone can upload a file.
pub fn decode_svg(data: &[u8], width: u32, height: u32) -> Option<Picture> {
    use resvg::{tiny_skia, usvg};
    let tree =
        usvg::Tree::from_data(data, &usvg::Options::default(), &usvg::Resolvers::default()).ok()?;
    let size = tree.size();
    let scale = (width as f32 / size.width()).min(height as f32 / size.height());
    let (w, h) = (
        ((size.width() * scale).round() as u32).max(1),
        ((size.height() * scale).round() as u32).max(1),
    );
    let mut pixmap = tiny_skia::Pixmap::new(w, h)?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    // tiny-skia keeps premultiplied colour; pictures hold straight alpha.
    let rgba: Vec<u8> = pixmap
        .pixels()
        .iter()
        .flat_map(|pixel| {
            let pixel = pixel.demultiply();
            [pixel.red(), pixel.green(), pixel.blue(), pixel.alpha()]
        })
        .collect();
    Some(Picture {
        width: w,
        height: h,
        rgba: Pixels::new(w, h, rgba),
        animation: None,
    })
}

/// An animated GIF, PNG or WebP, shrunk to fit `width` by `height`; none for
/// a still picture, or when its first frame fails. Only the first frame is
/// decoded: the others' timings come from their headers, so a long GIF opens
/// as fast as a short one, and a frame that fails later leaves the one
/// before it showing.
fn decode_animation(
    data: &[u8],
    format: image::ImageFormat,
    width: u32,
    height: u32,
    kept: Option<&std::path::Path>,
) -> Option<Picture> {
    use image::ImageFormat;
    let format = match format {
        ImageFormat::Gif => AnimationFormat::Gif,
        ImageFormat::Png => AnimationFormat::Png,
        ImageFormat::WebP => AnimationFormat::WebP,
        _ => return None,
    };
    let delays = frame_delays(data, format)?;
    (delays.len() > 1).then_some(())?;
    let ((full_width, full_height), mut frames) = image_frames(std::io::Cursor::new(data), format)?;
    let (width, height) = fit(full_width, full_height, width, height);
    let first = shrink(frames.next()?.ok()?.into_buffer(), width, height);
    Some(Picture {
        width,
        height,
        rgba: Pixels::new(width, height, first),
        animation: Some(Animation {
            delays,
            plays: if format == AnimationFormat::Png {
                apng_plays(data)
            } else {
                0
            },
            file: AnimationFile::of(data, kept),
            format,
        }),
    })
}

/// How long each frame of a GIF, an animated PNG or a WebP shows, in
/// milliseconds, read from the frames' headers without decoding a picture,
/// as the image crate gives them.
fn frame_delays(data: &[u8], format: AnimationFormat) -> Option<Vec<u32>> {
    let delays = match format {
        AnimationFormat::Gif => gif_delays(data),
        AnimationFormat::Png => apng_delays(data)?,
        AnimationFormat::WebP => webp_delays(data)?,
        #[cfg(feature = "discord")]
        AnimationFormat::Video | AnimationFormat::Lottie => return None,
    };
    // Browsers show frames meant for under 20 ms for 100 ms.
    Some(
        delays
            .into_iter()
            .map(|delay| if delay < 20 { 100 } else { delay })
            .collect(),
    )
}

/// A GIF's frames' delays, which it gives in hundredths of a second, up to
/// the first that fails.
fn gif_delays(data: &[u8]) -> Vec<u32> {
    let mut options = gif::DecodeOptions::new();
    options.set_color_output(gif::ColorOutput::Indexed);
    options.skip_frame_decoding(true);
    let Ok(mut decoder) = options.read_info(data) else {
        return vec![];
    };
    let mut delays = Vec::new();
    while let Ok(Some(frame)) = decoder.read_next_frame() {
        delays.push(u32::from(frame.delay) * 10);
    }
    delays
}

/// An animated PNG's frames' delays, from their `fcTL` chunks, as fractions
/// of a second; as many as its `acTL` says it has.
fn apng_delays(data: &[u8]) -> Option<Vec<u32>> {
    (data.get(..8)? == b"\x89PNG\r\n\x1a\n").then_some(())?;
    let number = |bytes: &[u8]| u16::from_be_bytes([bytes[0], bytes[1]]);
    let mut count = None;
    let mut delays = Vec::new();
    let mut at = 8usize;
    while let Some(header) = data.get(at..at + 8) {
        let size = u32::from_be_bytes(header[..4].try_into().ok()?) as usize;
        let body = data.get(at + 8..(at + 8).checked_add(size)?)?;
        match &header[4..] {
            b"acTL" => count = Some(u32::from_be_bytes(body.get(..4)?.try_into().ok()?)),
            b"fcTL" => {
                let numerator = u32::from(number(body.get(20..22)?));
                let denominator = match number(body.get(22..24)?) {
                    // As the standard says.
                    0 => 100,
                    denominator => u32::from(denominator),
                };
                delays.push(numerator * 1000 / denominator);
            }
            b"IEND" => break,
            _ => {}
        }
        // Then the chunk's checksum.
        at += 12 + size;
    }
    delays.truncate(usize::try_from(count?).ok()?);
    Some(delays)
}

/// How many times an animated PNG says it plays, from its `acTL` chunk; 0
/// for ever, as the standard says.
fn apng_plays(data: &[u8]) -> u32 {
    let mut at = 8usize;
    while let Some(header) = data.get(at..at + 8) {
        let Ok(size) = <[u8; 4]>::try_from(&header[..4]).map(u32::from_be_bytes) else {
            return 0;
        };
        if &header[4..] == b"acTL" {
            return data
                .get(at + 12..at + 16)
                .and_then(|plays| <[u8; 4]>::try_from(plays).ok())
                .map_or(0, u32::from_be_bytes);
        }
        if &header[4..] == b"IDAT" {
            return 0;
        }
        at += 12 + size as usize;
    }
    0
}

#[cfg(test)]
mod apng_plays_tests {
    use super::apng_plays;

    #[test]
    fn an_animated_png_says_how_many_times_it_plays() {
        let chunk = |name: &[u8; 4], body: &[u8]| {
            let mut bytes = (body.len() as u32).to_be_bytes().to_vec();
            bytes.extend_from_slice(name);
            bytes.extend_from_slice(body);
            bytes.extend_from_slice(&[0; 4]);
            bytes
        };
        let png = |plays: u32| {
            let mut data = b"\x89PNG\r\n\x1a\n".to_vec();
            data.extend(chunk(b"IHDR", &[0; 13]));
            let mut control = 2u32.to_be_bytes().to_vec();
            control.extend_from_slice(&plays.to_be_bytes());
            data.extend(chunk(b"acTL", &control));
            data.extend(chunk(b"IDAT", &[0]));
            data
        };
        assert_eq!(apng_plays(&png(1)), 1);
        assert_eq!(apng_plays(&png(0)), 0, "for ever");
        assert_eq!(apng_plays(b"not a picture"), 0);
    }
}

/// An animated WebP's frames' durations, in milliseconds, from their `ANMF`
/// chunks.
fn webp_delays(data: &[u8]) -> Option<Vec<u32>> {
    (data.get(..4)? == b"RIFF" && data.get(8..12)? == b"WEBP").then_some(())?;
    let mut delays = Vec::new();
    let mut at = 12usize;
    while let Some(header) = data.get(at..at + 8) {
        let size = u32::from_le_bytes(header[4..].try_into().ok()?) as usize;
        if &header[..4] == b"ANMF" {
            // After the frame's offset and size, three bytes each.
            let duration = data.get(at + 20..at + 23)?;
            delays.push(u32::from_le_bytes([
                duration[0],
                duration[1],
                duration[2],
                0,
            ]));
        }
        // Chunks are padded to an even size.
        at = at.checked_add(8 + size + size % 2)?;
    }
    Some(delays)
}

/// An animated GIF, PNG or WebP's size and frames, which decode as they're
/// taken; none for a still picture.
fn image_frames<'a>(
    cursor: impl std::io::BufRead + std::io::Seek + 'a,
    format: AnimationFormat,
) -> Option<((u32, u32), image::Frames<'a>)> {
    use image::{AnimationDecoder, ImageDecoder, codecs};
    // Every frame is drawn on a canvas of the full size, and a tiny file
    // can claim a huge one: these keep a sent animation from taking
    // gigabytes.
    const MAX_SIDE: u32 = 8192;
    const MAX_PIXELS: u64 = 4096 * 4096;
    let fits = |(w, h): (u32, u32)| {
        (w <= MAX_SIDE && h <= MAX_SIDE && u64::from(w) * u64::from(h) <= MAX_PIXELS)
            .then_some((w, h))
    };
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(256 * 1024 * 1024);
    match format {
        AnimationFormat::Gif => {
            let mut decoder = codecs::gif::GifDecoder::new(cursor).ok()?;
            let size = fits(decoder.dimensions())?;
            decoder.set_limits(limits).ok()?;
            Some((size, decoder.into_frames()))
        }
        AnimationFormat::Png => {
            let decoder = codecs::png::PngDecoder::with_limits(cursor, limits).ok()?;
            decoder.is_apng().ok()?.then_some(())?;
            let size = fits(decoder.dimensions())?;
            Some((size, decoder.apng().ok()?.into_frames()))
        }
        AnimationFormat::WebP => {
            let mut decoder = codecs::webp::WebPDecoder::new(cursor).ok()?;
            decoder.has_animation().then_some(())?;
            let size = fits(decoder.dimensions())?;
            decoder.set_limits(limits).ok()?;
            Some((size, decoder.into_frames()))
        }
        #[cfg(feature = "discord")]
        AnimationFormat::Video | AnimationFormat::Lottie => None,
    }
}

/// A frame as RGBA at `width` by `height`, which it's no smaller than.
fn shrink(frame: image::RgbaImage, width: u32, height: u32) -> Vec<u8> {
    if frame.dimensions() == (width, height) {
        frame.into_raw()
    } else {
        image::imageops::thumbnail(&frame, width, height).into_raw()
    }
}

/// `width` by `height` shrunk to fit `max_width` by `max_height`, never
/// enlarged, keeping its shape.
pub fn fit(width: u32, height: u32, max_width: u32, max_height: u32) -> (u32, u32) {
    let scale = f64::min(
        1.0,
        f64::min(
            f64::from(max_width) / f64::from(width),
            f64::from(max_height) / f64::from(height),
        ),
    );
    let side = |side: u32| ((f64::from(side) * scale).round() as u32).max(1);
    (side(width), side(height))
}

#[cfg(feature = "discord")]
impl Animation {
    /// A video's, whose frames show for `delays`: `data`, read from `kept`
    /// when that's its file.
    pub(crate) fn video(data: &[u8], kept: Option<&std::path::Path>, delays: Vec<u32>) -> Self {
        Self {
            delays,
            plays: 0,
            file: AnimationFile::of(data, kept),
            format: AnimationFormat::Video,
        }
    }
}

/// The first line of a Markdown body as plain text, for reply quotes.
pub fn plain_snippet(markdown: &str) -> String {
    let mut text = String::new();
    first_line(markdown, |part, _| text.push_str(part));
    text
}

/// A reply quote's first line as plain text, as [`plain_snippet`] has it,
/// and those of `emoji` its text shows: each whose `:name:` is in the line
/// out of code, which shows a name as text.
pub fn reply_snippet(markdown: &str, mut emoji: Vec<CustomEmoji>) -> (String, Vec<CustomEmoji>) {
    let mut text = String::new();
    // The line's text with each piece of code as a mark no name holds.
    let mut prose = String::new();
    first_line(markdown, |part, code| {
        text.push_str(part);
        prose.push_str(if code { "\0" } else { part });
    });
    emoji.retain(|each| prose.contains(&each.text));
    (text, emoji)
}

/// Hands `each` the text of a Markdown body's first line, piece by piece,
/// and whether the piece is code.
fn first_line(markdown: &str, mut each: impl FnMut(&str, bool)) {
    use pulldown_cmark::{Event, Parser, TagEnd};
    let mut any = false;
    for event in Parser::new(markdown) {
        match event {
            Event::Text(part) => {
                any |= !part.is_empty();
                each(&part, false);
            }
            Event::Code(part) => {
                any |= !part.is_empty();
                each(&part, true);
            }
            Event::SoftBreak | Event::HardBreak | Event::End(TagEnd::Paragraph) if any => break,
            _ => {}
        }
    }
}

/// A Markdown body as plain text for a notification: its paragraphs and list items on
/// lines of their own, cut at about 300 characters.
pub fn notification_text(markdown: &str) -> String {
    use pulldown_cmark::{Event, Parser, TagEnd};
    const LIMIT: usize = 300;
    let mut text = String::new();
    for event in Parser::new(markdown) {
        match event {
            Event::Text(part) | Event::Code(part) => text.push_str(&part),
            Event::SoftBreak
            | Event::HardBreak
            | Event::End(TagEnd::Paragraph | TagEnd::Item | TagEnd::Heading(_))
                if !text.is_empty() && !text.ends_with('\n') =>
            {
                text.push('\n');
            }
            _ => {}
        }
    }
    let text = text.trim_end();
    match text.char_indices().nth(LIMIT) {
        Some((cut, _)) => format!("{}…", text[..cut].trim_end()),
        None => text.to_owned(),
    }
}

/// Whether Yapfast can start without the sign-in screen: with a saved Matrix
/// session, or always in a build without Matrix, where Discord uses the
/// account linked on this device.
pub fn can_restore(root: &std::path::Path) -> bool {
    #[cfg(feature = "matrix")]
    return root.join("active.json").exists();
    #[cfg(all(not(feature = "matrix"), feature = "discord"))]
    return {
        let _ = root;
        yapfast_discord::token::load().is_ok()
    };
    #[cfg(not(any(feature = "matrix", feature = "discord")))]
    {
        let _ = root;
        true
    }
}

/// A Discord account linked on this device, as the account switcher lists it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiscordAccount {
    /// Discord rejected the saved credential. Only a new login can activate it.
    pub needs_login: bool,
    /// Discord's id for the account, or an id of Yapfast's own for a login
    /// that hasn't said whose it is yet.
    pub id: String,
    /// The account's username, which is empty until it has connected once.
    pub username: String,
    /// The name it shows, which is the username when it has none.
    pub name: String,
    /// The address of its picture, if it has one; see [`DiscordCommand::Pictures`].
    pub avatar: Option<String>,
}

impl DiscordAccount {
    /// What the switcher calls the account: its username, as Discord lists
    /// accounts, else its name. An account that hasn't said either yet is
    /// shown by its user id, and as "Account" when it hasn't even one, so a
    /// row is never blank.
    pub fn label(&self) -> &str {
        [self.username.as_str(), self.name.as_str()]
            .into_iter()
            .find(|label| !label.is_empty())
            .or_else(|| {
                Some(self.id.as_str())
                    .filter(|id| !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit()))
            })
            .unwrap_or("Account")
    }
}

/// A new message that should notify the person, by their notification settings on its
/// network.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Notification {
    /// The conversation it came in.
    pub room: String,
    pub author: String,
    /// Its author's id and the message's, as the timeline names it, for the
    /// plugins that gate notifications; empty where the network gives none.
    pub author_id: String,
    pub message: String,
    /// The message as plain text.
    pub body: String,
    /// The address of the author's picture; see [`DiscordCommand::Pictures`].
    pub avatar: Option<String>,
    /// It mentions this account, rather than notifying as any message there does.
    pub mention: bool,
    /// Sent @silent, which Discord's client tells of without a sound.
    pub silent: bool,
    /// The author of the message it replies to, by id and by name, for the
    /// plugins that gate notifications; empty for no reply.
    pub reply_author_id: String,
    pub reply_author: String,
}

/// A notification ready to show: its conversation, a title naming who wrote where, the
/// message, and the author's picture when Yapfast has it.
#[derive(Clone, Debug)]
pub struct Alert {
    pub room: String,
    pub title: String,
    pub body: String,
    pub picture: Option<Arc<Picture>>,
    /// A call ringing this account, rather than a message.
    pub call: bool,
    /// A message mentioning this account.
    pub mention: bool,
    /// It shows without its sound, as a plugin gating it asked.
    pub quiet: bool,
    /// Its sound at this share of its loudness, in percent, as a plugin
    /// gating it asked; none plays it as loud as the settings say.
    pub volume: Option<u8>,
    /// The plugin that sent it with `notify.send`, which a click on it may
    /// be for.
    pub plugin: Option<PluginAlert>,
}

/// A plugin's own notification: which plugin, and what a click on it does
/// when the plugin asked for one with a room or an id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginAlert {
    pub plugin: String,
    /// The click hands the plugin a `clicked` input with `id`, and opens
    /// `room` when it names one.
    pub click: bool,
    pub id: String,
    pub room: Option<String>,
    /// Its buttons, by id and words, as the system draws them; a press hands
    /// the plugin `clicked` with the button's id.
    pub buttons: Vec<(String, String)>,
    /// It is Yapfast's own notification about a message, carrying a gating
    /// plugin's buttons (`notification_pre_show`): a click on it opens its
    /// room as Yapfast's own does, and only a button's press is the plugin's.
    pub own: bool,
}

/// What woke the actor. Each network's own events are handled by its module.
#[allow(
    clippy::large_enum_variant,
    reason = "one lives at a time, on the actor's stack, so boxing would only add allocations"
)]
enum Wake {
    Command(Option<Command>),
    Voice(bool),
    #[cfg(feature = "matrix")]
    Matrix(crate::matrix_chat::Wake),
    #[cfg(feature = "discord")]
    Discord(crate::discord_text::Wake),
}

pub async fn run(
    root: PathBuf,
    start: Start,
    mut commands: UnboundedReceiver<Command>,
    events: UnboundedSender<Event>,
) {
    let remembered = root.join(voice::DEVICES);
    #[cfg(feature = "discord")]
    let (start, connection) = match start {
        Start::Discord(connection) => (Start::Restore, Some(connection)),
        start => (start, None),
    };
    #[cfg(feature = "matrix")]
    let session = match crate::matrix_chat::open(root, start).await {
        Ok(session) => session,
        Err(error) => {
            let _ = events.send(Event::Error(error.to_string()));
            return;
        }
    };
    // Discord connects when this device has a linked account; see docs/discord/README.md.
    // Why a linked account isn't running answers the commands that need it.
    #[cfg(feature = "discord")]
    let (mut discord, mut discord_error) = match crate::discord_text::Chat::start(connection) {
        Ok(discord) => (discord, None),
        Err(error) => (None, Some(discord_failed(&error))),
    };
    // Voice reaches Discord through this, so linking and unlinking reach it too.
    #[cfg(feature = "discord")]
    let linked =
        tokio::sync::watch::Sender::new(discord.as_ref().map(crate::discord_text::Chat::service));
    #[cfg(not(feature = "matrix"))]
    {
        let refused = match start {
            Start::Login { .. } => Some("This build of Yapfast has no Matrix sign-in."),
            #[cfg(feature = "discord")]
            Start::Restore | Start::Discord(_) if discord.is_none() => Some(
                discord_error
                    .as_deref()
                    .unwrap_or("Link your Discord account to sign in."),
            ),
            #[cfg(not(feature = "discord"))]
            Start::Restore => Some("This build of Yapfast has no networks."),
            #[allow(
                unreachable_patterns,
                reason = "reached in builds without one of the networks"
            )]
            _ => None,
        };
        if let Some(refused) = refused {
            let _ = events.send(Event::Error(refused.into()));
            return;
        }
    }
    let calls = voice::Calls {
        #[cfg(feature = "matrix")]
        session: session.lease(),
        #[cfg(feature = "discord")]
        discord: linked.subscribe(),
    };
    let Ok(mut voice) = voice::Controller::start_remembering(calls, Some(remembered)) else {
        let _ = events.send(Event::Error(
            "Could not start the voice worker. Restart Yapfast and retry.".into(),
        ));
        return;
    };
    #[cfg(feature = "matrix")]
    let mut matrix = crate::matrix_chat::Matrix::connect(session, &events).await;
    #[cfg(feature = "discord")]
    if let Some(error) = &discord_error {
        let _ = events.send(Event::Error(error.clone()));
    }
    #[cfg(feature = "discord")]
    send_discord_accounts(&events);
    #[cfg(not(feature = "matrix"))]
    let _ = events.send(Event::Connected {
        user: "Discord".into(),
        trusted: true,
        storage: crate::discord_link::login_storage(),
    });

    // The actor waits on network events rather than polling the account or the UI.
    loop {
        #[cfg(feature = "matrix")]
        matrix.restart_sync(&events).await;
        let wake = {
            // Each network's wait is cancel safe, and handling happens outside it.
            #[cfg(feature = "matrix")]
            let matrix_wake = async { Wake::Matrix(matrix.wait().await) };
            #[cfg(not(feature = "matrix"))]
            let matrix_wake = std::future::pending::<Wake>();
            #[cfg(feature = "discord")]
            let discord_wake = async {
                match discord.as_mut() {
                    Some(discord) => Wake::Discord(discord.wait().await),
                    None => std::future::pending().await,
                }
            };
            #[cfg(not(feature = "discord"))]
            let discord_wake = std::future::pending::<Wake>();
            tokio::select! {
                command = commands.recv() => Wake::Command(command),
                changed = voice.states.changed(), if voice.states.has_changed().is_ok() => Wake::Voice(changed.is_ok()),
                wake = matrix_wake => wake,
                wake = discord_wake => wake,
            }
        };
        match wake {
            Wake::Command(None) => break,
            Wake::Command(Some(command)) => match command.route() {
                Route::Voice => {
                    if let Command::Voice(command) = command {
                        voice.command(command);
                    }
                }
                Route::Every => {
                    #[cfg(feature = "discord")]
                    if let Some(discord) = discord.as_mut() {
                        discord.command(command.clone(), &events);
                    }
                    #[cfg(feature = "matrix")]
                    if !matrix.command(command, &mut voice, &events).await {
                        break;
                    }
                }
                #[cfg(feature = "discord")]
                Route::Discord => match command {
                    Command::Discord(DiscordCommand::Start(connection)) => {
                        // Linking saved the login and made it the active one.
                        let replacing = discord.is_some();
                        connect_discord(
                            Some(connection),
                            &mut discord,
                            &mut discord_error,
                            &linked,
                            &voice,
                            &events,
                        );
                        if replacing {
                            let _ = events.send(Event::DiscordSwitched);
                        }
                        send_discord_accounts(&events);
                    }
                    Command::Discord(DiscordCommand::SwitchAccount(id)) => {
                        match yapfast_discord::token::switch(&id) {
                            Ok(()) => {
                                connect_discord(
                                    None,
                                    &mut discord,
                                    &mut discord_error,
                                    &linked,
                                    &voice,
                                    &events,
                                );
                                let _ = events.send(Event::DiscordSwitched);
                            }
                            Err(error) => {
                                tracing::warn!(%error, "could not switch the Discord account");
                                let _ = events.send(Event::Error(
                                    "Could not switch to that Discord account.".into(),
                                ));
                            }
                        }
                        send_discord_accounts(&events);
                    }
                    Command::Discord(DiscordCommand::RemoveAccount(id)) => {
                        let active = yapfast_discord::token::listing()
                            .ok()
                            .and_then(|listing| listing.active);
                        if active.as_deref() == Some(id.as_str()) {
                            // Its session ends, if Yapfast's QR login made it, and
                            // the next account, if any, takes its place.
                            let kept = stop_discord(&mut discord, &linked, &voice, true);
                            let remaining = yapfast_discord::token::forget_account(&id);
                            match remaining {
                                Ok(Some(_)) => {
                                    connect_discord(
                                        None,
                                        &mut discord,
                                        &mut discord_error,
                                        &linked,
                                        &voice,
                                        &events,
                                    );
                                    let _ = events.send(Event::DiscordSwitched);
                                }
                                Ok(None) => {
                                    discord_error = None;
                                    let _ = events.send(Event::DiscordUnlinked);
                                    if kept {
                                        let _ = events.send(Event::DiscordSessionKept);
                                    }
                                }
                                Err(error) => {
                                    tracing::warn!(%error, "could not forget the Discord login");
                                    let _ = events.send(Event::Error(
                                        "Could not log out of that Discord account.".into(),
                                    ));
                                }
                            }
                        } else {
                            end_other_session(&id);
                            if let Err(error) = yapfast_discord::token::forget_account(&id) {
                                tracing::warn!(%error, "could not forget the Discord login");
                                let _ = events.send(Event::Error(
                                    "Could not log out of that Discord account.".into(),
                                ));
                            }
                        }
                        send_discord_accounts(&events);
                    }
                    Command::Discord(DiscordCommand::Unlink) => {
                        let kept = unlink_discord(&mut discord, &linked, &voice);
                        discord_error = None;
                        let _ = events.send(Event::DiscordUnlinked);
                        if kept {
                            let _ = events.send(Event::DiscordSessionKept);
                        }
                        send_discord_accounts(&events);
                    }
                    command => match discord.as_mut() {
                        Some(discord) => discord.command(command, &events),
                        None => crate::discord_text::without(
                            command,
                            discord_error
                                .as_deref()
                                .unwrap_or(crate::discord_text::NOT_LINKED),
                            &events,
                        ),
                    },
                },
                #[cfg(feature = "matrix")]
                Route::Matrix => {
                    if !matrix.command(command, &mut voice, &events).await {
                        break;
                    }
                }
                #[cfg(not(feature = "matrix"))]
                Route::Matrix => {
                    if let Command::Logout = command {
                        // Only the active account logs out; another one, if
                        // linked, takes its place.
                        #[cfg(feature = "discord")]
                        let mut kept = false;
                        #[cfg(feature = "discord")]
                        {
                            let active = yapfast_discord::token::listing()
                                .ok()
                                .and_then(|listing| listing.active);
                            if let Some(active) = active {
                                kept = stop_discord(&mut discord, &linked, &voice, true);
                                if matches!(
                                    yapfast_discord::token::forget_account(&active),
                                    Ok(Some(_))
                                ) {
                                    connect_discord(
                                        None,
                                        &mut discord,
                                        &mut discord_error,
                                        &linked,
                                        &voice,
                                        &events,
                                    );
                                    let _ = events.send(Event::DiscordSwitched);
                                    send_discord_accounts(&events);
                                    continue;
                                }
                            }
                        }
                        let _ = events.send(Event::LoggedOut);
                        // After the reset, for the sign-in screen to say.
                        #[cfg(feature = "discord")]
                        if kept {
                            let _ = events.send(Event::DiscordSessionKept);
                        }
                        break;
                    }
                }
                // This build has no Discord to carry it out.
                #[cfg(not(feature = "discord"))]
                Route::Discord => {}
            },
            Wake::Voice(changed) => {
                if changed {
                    let _ = events.send(Event::Voice(voice.states.borrow_and_update().clone()));
                }
            }
            #[cfg(feature = "matrix")]
            Wake::Matrix(wake) => matrix.handle(wake, &voice, &events).await,
            #[cfg(feature = "discord")]
            Wake::Discord(wake) => {
                if let Some(discord) = discord.as_mut() {
                    discord.handle(wake, &events);
                }
            }
        }
    }
    voice.stop().await;
    #[cfg(feature = "matrix")]
    matrix.stop().await;
}

/// Logs why Discord couldn't start, and says so as the person sees it.
#[cfg(feature = "discord")]
fn discord_failed(error: &anyhow::Error) -> String {
    tracing::warn!(error = format!("{error:#}"), "could not start Discord");
    format!("Discord couldn't start: {error}")
}

/// Connects the active Discord account in place of the one running, which
/// is stopped first so that what it kept goes to disk before the next one
/// takes its files. Why it couldn't connect answers the commands that need it.
#[cfg(feature = "discord")]
fn connect_discord(
    connection: Option<crate::discord_link::Connection>,
    discord: &mut Option<crate::discord_text::Chat>,
    discord_error: &mut Option<String>,
    linked: &tokio::sync::watch::Sender<Option<yapfast_discord::service::Discord>>,
    voice: &voice::Controller,
    events: &UnboundedSender<Event>,
) {
    stop_discord(discord, linked, voice, false);
    let started = crate::discord_text::Chat::start(connection)
        .and_then(|started| started.ok_or_else(|| anyhow::anyhow!("its login wasn't saved")));
    match started {
        Ok(started) => {
            *discord = Some(started);
            *discord_error = None;
        }
        Err(error) => {
            let error = discord_failed(&error);
            let _ = events.send(Event::Error(error.clone()));
            *discord_error = Some(error);
        }
    }
    linked.send_replace(discord.as_ref().map(crate::discord_text::Chat::service));
}

/// Says which Discord accounts are linked, and which is active.
#[cfg(feature = "discord")]
fn send_discord_accounts(events: &UnboundedSender<Event>) {
    let listing = match yapfast_discord::token::listing() {
        Ok(listing) => listing,
        Err(error) => {
            tracing::warn!(%error, "could not list the Discord accounts");
            return;
        }
    };
    let accounts = listing
        .accounts
        .into_iter()
        .map(|account| DiscordAccount {
            needs_login: account.needs_login,
            avatar: Some(account.avatar).filter(|avatar| !avatar.is_empty()),
            id: account.id,
            name: if account.name.is_empty() {
                account.username.clone()
            } else {
                account.name
            },
            username: account.username,
        })
        .collect();
    let _ = events.send(Event::DiscordAccounts {
        accounts,
        active: listing.active.unwrap_or_default(),
    });
}

/// Stops the running Discord account, the active one: leaves its call and,
/// with `log_out`, ends its session on Discord if Yapfast's QR login made
/// it. Returns whether Yapfast skipped logout to protect the original app's
/// session. Called before the account is
/// forgotten, which takes how it was linked.
#[cfg(feature = "discord")]
fn stop_discord(
    discord: &mut Option<crate::discord_text::Chat>,
    linked: &tokio::sync::watch::Sender<Option<yapfast_discord::service::Discord>>,
    voice: &voice::Controller,
    log_out: bool,
) -> bool {
    if voice
        .states
        .borrow()
        .room
        .as_deref()
        .is_some_and(|room| Network::of(room) == Network::Discord)
    {
        voice.command(voice::Command::Leave);
    }
    linked.send_replace(None);
    let Some(chat) = discord.take() else {
        return false;
    };
    if !log_out {
        return false;
    }
    let origin = yapfast_discord::token::origin();
    let service = chat.service();
    tokio::spawn(async move {
        if let Err(error) = service.sign_out(origin).await {
            tracing::warn!(
                error = format!("{error:#}"),
                "could not end the Discord session"
            );
        }
    });
    !origin.ends_session()
}

/// Ends the session on Discord of a linked account that isn't running, if
/// Yapfast's QR login made it; a pasted token's stays, as the running one's
/// does.
#[cfg(feature = "discord")]
fn end_other_session(id: &str) {
    if !yapfast_discord::token::origin_of(id).ends_session() {
        return;
    }
    let Ok(token) = yapfast_discord::token::token_of(id) else {
        return;
    };
    tokio::spawn(async move {
        let ended = match yapfast_discord::api::Api::new(token) {
            Ok(api) => api.logout().await,
            Err(error) => Err(error),
        };
        if let Err(error) = ended {
            tracing::warn!(
                error = format!("{error:#}"),
                "could not end the Discord session"
            );
        }
    });
}

/// Forgets every linked Discord account on this device: leaves the call,
/// ends the running session on Discord if Yapfast's QR login made it, and
/// stops it; says whether that session stays, as [`stop_discord`] does.
#[cfg(feature = "discord")]
fn unlink_discord(
    discord: &mut Option<crate::discord_text::Chat>,
    linked: &tokio::sync::watch::Sender<Option<yapfast_discord::service::Discord>>,
    voice: &voice::Controller,
) -> bool {
    let kept = stop_discord(discord, linked, voice, true);
    if let Err(error) = yapfast_discord::token::forget() {
        tracing::warn!(%error, "could not forget the Discord login");
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An animated GIF of `count` frames of one colour each, 50 ms apiece.
    fn gif(side: u32, count: u8) -> Vec<u8> {
        gif_sized(side, side, count)
    }

    fn gif_sized(width: u32, height: u32, count: u8) -> Vec<u8> {
        let mut data = Vec::new();
        {
            let mut encoder = image::codecs::gif::GifEncoder::new(&mut data);
            for index in 0..count {
                let shade = image::Rgba([index.wrapping_mul(20), 0, 0, 255]);
                let frame = image::Frame::from_parts(
                    image::RgbaImage::from_pixel(width, height, shade),
                    0,
                    0,
                    image::Delay::from_numer_denom_ms(50, 1),
                );
                encoder.encode_frame(frame).unwrap();
            }
        }
        data
    }

    #[test]
    fn room_changes_reach_every_network_and_the_rest_their_own() {
        let (matrix, discord) = ("!room:test".to_owned(), "discord:10:21".to_owned());
        let send = |room: &String| Command::Send {
            room: room.clone(),
            body: "hi".into(),
            reply: None,
            options: Default::default(),
            files: vec![],
        };
        let forward = |room: &String, target: &String| Command::Forward {
            request: 1,
            room: room.clone(),
            item: "1".into(),
            target: target.clone(),
            note: None,
            silent: false,
        };
        for (command, route) in [
            (Command::Open(matrix.clone()), Route::Every),
            (Command::Open(discord.clone()), Route::Every),
            (Command::CloseRoom, Route::Every),
            (send(&matrix), Route::Matrix),
            (send(&discord), Route::Discord),
            (Command::Earlier(discord.clone()), Route::Discord),
            (Command::Later(matrix.clone()), Route::Matrix),
            (
                Command::Around {
                    room: discord.clone(),
                    item: "d:1".into(),
                },
                Route::Discord,
            ),
            (Command::Present(matrix.clone()), Route::Matrix),
            (
                Command::VisibleMessages {
                    room: matrix.clone(),
                    items: vec![],
                    at_end: false,
                },
                Route::Matrix,
            ),
            (
                Command::VisibleMessages {
                    room: discord.clone(),
                    items: vec![],
                    at_end: false,
                },
                Route::Discord,
            ),
            (forward(&matrix, &matrix), Route::Matrix),
            (forward(&matrix, &discord), Route::Discord),
            (forward(&discord, &matrix), Route::Discord),
            (
                Command::MarkRead {
                    room: discord.clone(),
                    sync: true,
                },
                Route::Discord,
            ),
            (
                Command::MarkRead {
                    room: matrix.clone(),
                    sync: true,
                },
                Route::Matrix,
            ),
            (Command::Voice(voice::Command::Leave), Route::Voice),
            (Command::Logout, Route::Matrix),
        ] {
            assert_eq!(command.route(), route);
        }
    }

    #[test]
    fn decodes_animations_a_frame_at_a_time() {
        let picture = decode_picture(&gif(8, 3), 360, 270).unwrap();
        assert_eq!(picture.animation.as_ref().unwrap().delays, [50; 3]);
        let frames: Vec<_> = picture.frames().collect();
        assert_eq!(frames.len(), 3);
        assert_eq!(*picture.rgba, frames[0]);
        assert_eq!(frames[2][0], 40);
        // Shrunk to fit, keeping their shape; again from the start.
        let wide = decode_picture(&gif_sized(600, 300, 30), 360, 270).unwrap();
        assert_eq!((wide.width, wide.height), (360, 180));
        assert_eq!(wide.animation.as_ref().unwrap().delays.len(), 30);
        assert!(wide.frames().all(|frame| frame.len() == 360 * 180 * 4));
        assert_eq!(wide.frames().count(), 30);
        // A still picture has no frames.
        let still = decode_picture(&gif(8, 1), 360, 270).unwrap();
        assert!(still.animation.is_none() && still.frames().next().is_none());
    }

    #[test]
    fn reads_frame_timings_as_the_decoders_give_them() {
        let decoded = |data: &[u8], format: AnimationFormat| -> Vec<u32> {
            let (_, frames) = image_frames(std::io::Cursor::new(data), format).unwrap();
            frames
                .map(|frame| {
                    let (numerator, denominator) = frame.unwrap().delay().numer_denom_ms();
                    let delay = numerator / denominator;
                    if delay < 20 { 100 } else { delay }
                })
                .collect()
        };
        // A GIF's, some too short to be meant.
        let mut gif = Vec::new();
        {
            let mut encoder = image::codecs::gif::GifEncoder::new(&mut gif);
            for (index, delay) in [0u32, 30, 70, 10, 1000].into_iter().enumerate() {
                let shade = image::Rgba([index as u8 * 40, 0, 0, 255]);
                encoder
                    .encode_frame(image::Frame::from_parts(
                        image::RgbaImage::from_pixel(8, 6, shade),
                        0,
                        0,
                        image::Delay::from_numer_denom_ms(delay, 1),
                    ))
                    .unwrap();
            }
        }
        let delays = frame_delays(&gif, AnimationFormat::Gif).unwrap();
        assert_eq!(delays, [100, 30, 70, 100, 1000]);
        assert_eq!(delays, decoded(&gif, AnimationFormat::Gif));
        // An animated PNG's, as fractions of a second.
        let mut apng = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut apng, 4, 4);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_animated(3, 0).unwrap();
            let mut writer = encoder.write_header().unwrap();
            for (numerator, denominator) in [(1, 3), (7, 0), (1, 100)] {
                writer.set_frame_delay(numerator, denominator).unwrap();
                writer.write_image_data(&[90; 4 * 4 * 4]).unwrap();
            }
            writer.finish().unwrap();
        }
        let delays = frame_delays(&apng, AnimationFormat::Png).unwrap();
        assert_eq!(delays, [333, 70, 100]);
        assert_eq!(delays, decoded(&apng, AnimationFormat::Png));
        // A WebP's, from the fake's GIFs.
        let webp = include_bytes!("../../../testing/fixtures/gifs/wave.webp");
        let delays = frame_delays(webp, AnimationFormat::WebP).unwrap();
        assert_eq!(delays.len(), 8);
        assert_eq!(delays, decoded(webp, AnimationFormat::WebP));
        // Something else has none.
        assert!(frame_delays(b"RIFF", AnimationFormat::WebP).is_none());
        assert!(frame_delays(&gif, AnimationFormat::Png).is_none());
        assert!(
            frame_delays(b"GIF89a", AnimationFormat::Gif)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    #[cfg(feature = "discord")]
    fn animations_read_their_frames_from_the_kept_file() {
        use yapfast_discord::cache::KeptPicture;
        let data = gif(8, 3);
        let mut picture = decode_picture(&data, 360, 270).unwrap();
        let frames: Vec<_> = picture.frames().collect();
        let directory = tempfile::tempdir().unwrap();
        // Another file isn't the one it came from.
        let other = directory.path().join("other.gif");
        std::fs::write(&other, gif(8, 4)).unwrap();
        picture.read_from(KeptPicture::Plain(other));
        let memory = |picture: &Picture| {
            matches!(
                picture.animation.as_ref().unwrap().file,
                AnimationFile::Memory(_)
            )
        };
        assert!(memory(&picture));
        let kept = directory.path().join("kept.gif");
        std::fs::write(&kept, &data).unwrap();
        picture.read_from(KeptPicture::Plain(kept.clone()));
        assert!(!memory(&picture));
        assert_eq!(picture.frames().collect::<Vec<_>>(), frames);
        // Gone, it has no frames, and its first stays.
        std::fs::remove_file(&kept).unwrap();
        assert!(picture.frames().next().is_none());
    }

    #[test]
    fn sends_custom_emoji_in_discords_form() {
        let emoji = |name: &str, id: &str, animated| CustomEmoji {
            usable: true,
            text: format!(":{name}:"),
            id: id.into(),
            animated,
            picture: String::new(),
        };
        let usable = [
            emoji("pog", "5", false),
            emoji("party", "6", true),
            emoji("pog", "7", false),
        ];
        assert_eq!(
            wire_emoji(
                "gg :pog: :party::pog: `:pog:` <:pog:5> :nope: 10:30:45",
                &usable
            ),
            "gg <:pog:5> <a:party:6><:pog:5> `:pog:` <:pog:5> :nope: 10:30:45"
        );
    }

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut data = Vec::new();
        image::RgbaImage::new(width, height)
            .write_to(
                &mut std::io::Cursor::new(&mut data),
                image::ImageFormat::Png,
            )
            .unwrap();
        data
    }

    #[cfg(feature = "discord")]
    #[test]
    fn a_fitted_icon_can_restore_the_exact_original_once() {
        let mut data = Vec::new();
        image::RgbaImage::from_fn(128, 128, |x, y| image::Rgba([x as u8, y as u8, 201, 188]))
            .write_to(
                &mut std::io::Cursor::new(&mut data),
                image::ImageFormat::Png,
            )
            .unwrap();
        let icon = decode_icon(data.clone()).unwrap();
        let first = icon.rgba.take_for_fit().unwrap();
        assert!(icon.rgba.take_for_fit().is_none());
        assert_eq!(first, icon.rgba);
        assert_eq!(first.straight_rgba(), icon.rgba.straight_rgba());
        let original = decode_icon(data).unwrap();
        assert_eq!(original.rgba, first);
        assert!(original.rgba.take_for_fit().is_none());
        for size in [64, 256] {
            let other = decode_icon(png(size, size)).unwrap();
            assert!(other.rgba.take_for_fit().is_none());
        }
    }

    #[test]
    fn notification_text_keeps_lines_and_cuts_long_messages() {
        assert_eq!(
            notification_text("**Bold** start\n\n- one\n- `two`"),
            "Bold start\none\ntwo"
        );
        let long = "word ".repeat(100);
        let text = notification_text(&long);
        assert!(text.ends_with('…') && text.chars().count() <= 301);
    }

    #[cfg(feature = "discord")]
    #[test]
    fn a_streamed_still_matches_a_download_and_leaves_animations_to_the_player() {
        use image::ImageFormat::{Jpeg, Png, WebP};
        use std::io::Cursor;
        let pixels = image::RgbImage::from_fn(256, 183, |x, y| {
            image::Rgb([x as u8, y as u8, (x ^ y) as u8])
        });
        for format in [Png, Jpeg, WebP] {
            let mut data = Cursor::new(Vec::new());
            pixels.write_to(&mut data, format).unwrap();
            let data = data.into_inner();
            let read = read_still(Cursor::new(&data), 150, 100).unwrap();
            assert_eq!(read, decode_picture(&data, 150, 100).unwrap());
        }
        assert!(read_still(Cursor::new(gif(4, 3)), 10, 10).is_none());
        assert!(read_still(Cursor::new(png(8193, 1)), 10, 10).is_none());
        assert!(read_still(Cursor::new(b"not an image"), 10, 10).is_none());
    }

    #[test]
    fn pictures_shrink_to_fit_but_never_grow() {
        let small = decode_view(&png(800, 500)).unwrap();
        assert_eq!((small.width, small.height), (800, 500));
        let large = decode_view(&png(3840, 1200)).unwrap();
        assert_eq!((large.width, large.height), (1920, 600));
        let preview = decode_preview(&png(800, 500)).unwrap();
        // Discord's previews go up to 550 by 400.
        assert_eq!((preview.width, preview.height), (550, 344));
    }

    #[test]
    fn an_svg_is_drawn_to_fit_keeping_its_shape() {
        let svg = br##"<svg viewBox="0 0 156 100" xmlns="http://www.w3.org/2000/svg" width="156" height="100">
            <rect width="156" height="100" fill="#ff0000"/></svg>"##;
        let picture = decode_svg(svg, 128, 128).unwrap();
        assert_eq!((picture.width, picture.height), (128, 82));
        assert_eq!(&picture.rgba[..4], &[255, 0, 0, 255]);
        assert!(decode_svg(b"<svg", 128, 128).is_none());
        assert!(
            decode_picture(svg, 128, 128).is_none(),
            "only when asked for"
        );
    }

    #[test]
    fn reply_snippets_are_the_first_line_without_markdown() {
        assert_eq!(
            plain_snippet(
                "Welcome to **Yapfast**, with `code` and a [link](https://matrix.org)\nsecond line"
            ),
            "Welcome to Yapfast, with code and a link"
        );
        assert_eq!(plain_snippet("plain"), "plain");
        assert_eq!(plain_snippet(""), "");
    }
}
