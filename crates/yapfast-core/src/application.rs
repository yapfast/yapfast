//! Shared client behavior. UI adapters dispatch actions and render the resulting state.
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
};

use crate::{
    chat::{
        self, AccountPresence, ChatMember, ChatMessage, ChatRoom, ChatServer, Command, Contact,
        DiscordCommand, Event, ForwardFailure, MemberRows, MentionGroup, Picture, Profile,
        ProfileRole, Reaction, Reacts, Reply, Role,
    },
    discord,
    mention::{self, Candidate, Target},
    network::Network,
    voice::{self, JoinSound, Phase},
};

const CAPTCHA_NOTICE: &str = "Discord asked for a captcha. Complete it in your browser.";

mod activity_panel;
mod arrange;
mod aside;
mod browse;
mod calls;
mod channel_settings;
mod commands;
mod compose;
mod connected_apps;
mod cosmetics;
mod discord_account;
mod ephemeral;
mod forum;
mod gifs;
mod gift;
mod header;
mod interactions;
mod join;
mod link_prompts;
mod members;
mod messages;
mod mfa;
mod new_post;
mod oauth;
mod onboarding;
mod peek;
mod place_search;
mod places;
mod polls;
mod preview;
mod profile_editor;
mod profiles;
mod reactions;
mod rooms;
mod scheduled_event;
mod server;
mod server_settings;
mod session;
mod slash;
mod stickers;
mod threads;
mod unreads;

pub use arrange::{Landing, MoveSync};
pub use browse::{BrowseChannels, BrowsedChannel, BrowsedKind};
pub use channel_settings::{
    ChannelInput, ChannelSection, ChannelSettingsScreen, OverwriteConfirm, OverwriteRules,
    OverwriteState, Overwrites, channel_groups, channel_permission,
};
pub use commands::{AppCommands, CommandTarget, SlashCommand};
pub use connected_apps::{ConnectedAppsPage, account_key};
pub use cosmetics::Cosmetics;
pub use forum::{ForumInfo, ForumPost, ForumPosts, ForumView};
pub use gifs::{AskedPicture, GifPicker, GifPicture, GifView};
pub use gift::GiftDialog;
pub use interactions::{InteractionModal, Interactions, ModalField, SelectChoice, SelectMenu};
pub use join::{CreateServerDialog, InlineInvite, JoinDialog, SERVER_NAME_LIMIT};
pub use link_prompts::{EventPrompt, GiftPrompt, OAuthPrompt, permission_names};
pub use members::{BAN_HISTORY, RoleChoice, TIMEOUT_TIMES};
#[cfg(all(feature = "discord", any(test, feature = "test-fixtures")))]
pub use members::{member_server, with_clubs};
pub use mfa::MfaPrompt;
pub use new_post::{NewPost, POST_TAGS, POST_TITLE_LIMIT};
pub use oauth::OAuthDialog;
pub use onboarding::OnboardingScreen;
pub use place_search::Place;
pub use places::{
    ChannelAsk, ChannelDialog, INVITE_AGES, INVITE_USES, InviteDialog, LeaveDialog, ListedCategory,
    SLOWMODES, ServerPrivacyDialog,
};
pub use polls::{
    ANSWER_LIMIT, DraftAnswer, POLL_ANSWERS, POLL_HOURS, PollDraft, PollEdit, QUESTION_LIMIT,
};
pub use profile_editor::{
    BIO_LIMIT, NAME_LIMIT, NotAColour, PRONOUNS_LIMIT, PictureEdit, ProfileEditor, ProfileText,
    parse_colour,
};
pub use reactions::{ReactionTip, ReactionsWindow, TIP_PEOPLE};
pub use rooms::{MUTE_TIMES, MenuChoice, network_id, network_link};
pub use scheduled_event::EventDialog;
pub use server_settings::{
    ADD_MEMBERS_LIMIT, AFK_TIMEOUTS, AUDIT_ACTIONS, AUDIT_PAGE, AddMembers, AuditInput, AuditKind,
    AuditLine, AuditLogPage, AuditRow, AuditSpan, AuditWords, BANS_BATCH, BANS_PER_PAGE, BOOSTED,
    BanInput, BansPage, BoostPage, DEFAULT_ROLE_COLOR, DESCRIPTION_LIMIT, DeleteAsk,
    EMOJI_NAME_LIMIT, EmojiInput, EmojiPage, EmojiUpload, EngagementPage, ExpressionRules,
    FILTER_ALL, HIGHEST_VERIFICATION, IntegrationsPage, InviteInput, InvitesPage, LEVEL_BOOSTS,
    MEMBER_PAGE_SIZES, MEMBER_SORTS, MEMBERS_CHUNK, MemberInput, MembersPage, MfaRule, Ownership,
    OwnershipInput, PAUSE_HOURS, Page as SettingsPage, PermissionGroup, PermissionInfo,
    PermissionLock, ProfilePage, ROLE_COLORS, ROLE_NAME_LIMIT, ROLE_PERMISSIONS, RoleConfirm,
    RoleDraft, RoleInput, RoleLock, RoleRules, RoleTab, RolesPage, SETUP_TIPS, SOUND_NAME_LIMIT,
    SOUNDBOARD_SLOTS, STICKER_DESCRIPTION_LIMIT, STICKER_NAME_LIMIT, SafetyChoice, SafetyPage,
    SecurityDraft, ServerExtraInput, ServerSettings, SettingsChoice, SettingsText, SettingsToggle,
    SoundDraft, SoundInput, SoundboardPage, StickerCard, StickerDraft, StickerInput, StickersPage,
    TemplatePage, TransferAsk, WELCOME, WELCOME_STICKER, emoji_name,
};
pub use slash::{CommandDraft, CommandRow, OptionDraft};
pub use stickers::{
    FREQUENT_STICKERS, SEARCH_RESULTS, ServerStickers, StickerPicker, StickerPicture, StickerUse,
};
pub use threads::{
    NewThread, THREAD_NAME_LIMIT, ThreadFrom, ThreadList, ThreadSearch, ThreadSections,
    default_thread_name,
};

use calls::call_sounds;
use compose::has_markdown;
use preview::{preview_members, sample_actions};
use profiles::{dm_profile, keep_board, names_games, same_board};

/// How many people the composer suggests for an `@` word, and how many roles
/// and groups after them.
const MENTION_SUGGESTIONS: usize = 8;
const MENTION_GROUPS: usize = 4;

/// The end of the typing line after two or more names.
const ARE_TYPING: &str = " are typing...";

/// Discord's client starts a slowmode's wait this much past its length.
const SLOWMODE_MARGIN_MS: u64 = 100;

const STOPPED: &str = "The connection has stopped. Restart Yapfast to restore your session.";

/// Reactions offered before someone has used any, in order, outside
/// Discord.
pub const DEFAULT_REACTIONS: [&str; 4] = ["👍", "❤️", "😂", "🎉"];
/// What Discord's client counts an account's reactions from before it has
/// any, by Discord's names, most first (it adds 100, thumbsup and
/// thumbsdown twice, the rest once).
const DISCORD_SEEDED_REACTIONS: [&str; 10] = [
    "100",
    "thumbsup",
    "thumbsdown",
    "heart",
    "point_up",
    "eyes",
    "weary",
    "laughing",
    "white_check_mark",
    "x",
];
/// What Discord's message bar fills its quick reactions with when the
/// account's own leave room: 💯 😆 💖.
const DISCORD_FALLBACK_REACTIONS: [&str; 3] = ["💯", "😆", "💖"];

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Navigation {
    #[default]
    DirectMessages,
    Favorites,
    Server(String),
}

/// A saved Discord channel reference or Favorites category.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChannelFavorite {
    pub id: String,
    pub name: String,
    pub reference: bool,
    pub category: bool,
    pub parent: String,
    pub position: u32,
    pub collapsed: bool,
}

/// The dialog for starting a DM, while it's open.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NewDm {
    pub query: String,
    /// Who each network found for the query.
    pub discord: Vec<Contact>,
    pub matrix: Vec<Contact>,
    /// A DM is starting.
    pub starting: bool,
    pub error: Option<String>,
}

/// Linking a Discord account by QR code or token, while it's under way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiscordLink {
    /// Yapfast is asking Discord for a code.
    Starting,
    /// Discord is checking a pasted token.
    Checking,
    /// The code to scan, as the address it carries.
    Code(String),
    /// Someone scanned it, by their username, and confirms on their phone.
    Scanned(String),
    /// They confirmed, and Discord wants a captcha solved first, on the page
    /// at this address, open in the browser.
    Captcha(String),
    /// No keyring is running on this Linux desktop to keep the login in:
    /// keeping it in a file is offered ([`Action::KeepDiscordLoginInFile`]),
    /// and [`KEYRING_GUIDE`] beside it.
    NoKeyring,
    Failed(String),
}

/// Where setting up a keyring on Linux is explained, for
/// [`Action::OpenKeyringGuide`].
pub const KEYRING_GUIDE: &str = "https://yapfast.com/docs/keyring/";

/// Why Yapfast stopped reconnecting to Discord.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscordStopped {
    /// What happened and what to do, in words for the person.
    pub reason: String,
    /// Discord refused the saved login: linking the account again is the
    /// way back.
    pub relink: bool,
}

/// Manage Accounts, the dialog that lists the Discord accounts linked on
/// this device, while it's open.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ManageAccounts {
    /// The account whose "more" menu is open, by id.
    pub menu: Option<String>,
}

/// The dialog that sends a friend request by Discord username.
#[derive(Clone, Debug, Default)]
pub struct AddFriend {
    pub sending: bool,
    /// The last request's outcome: who it went to, or why it didn't.
    pub outcome: Option<Result<String, String>>,
}

/// A dialog from a Discord DM's or member's menu about its person: writing
/// a note or a friend nickname, confirming an unfriending or a block, or in
/// a server, their nickname, a timeout, a kick or a ban.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersonDialog {
    pub user: String,
    /// Their name, as the DM or the server shows it.
    pub name: String,
    pub ask: PersonAsk,
    /// Where in Discord's client it was asked from, which unfriending and
    /// blocking tell Discord, such as "ContextMenu".
    pub location: &'static str,
    /// The note, nickname or reason as it stands; `None` while the note is
    /// on its way.
    pub text: Option<String>,
    pub saving: bool,
    pub error: Option<String>,
    /// The Discord server, by its server id, for a member's dialog; the
    /// group DM, by its room id, for making someone its owner.
    pub server: Option<String>,
    /// Which of a timeout's [`TIMEOUT_TIMES`], or of a ban's
    /// [`BAN_HISTORY`], is chosen.
    pub choice: usize,
}

/// What a [`PersonDialog`] asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PersonAsk {
    /// Whether to start a call with them, unless told not to ask again.
    Call,
    Note,
    /// The nickname this account gives a friend.
    Nickname,
    Unfriend,
    Block,
    /// Make another member of the open Discord group DM its owner.
    TransferGroupOwnership,
    // A server member's, with [`Action::AskMember`].
    /// Their nickname in the server, this account's own included.
    ServerNickname,
    Timeout,
    Kick,
    Ban,
}

/// The dialog that sets the Discord custom status.
#[derive(Clone, Debug, Default)]
pub struct StatusEditor {
    pub saving: bool,
    pub error: Option<String>,
}

/// When a custom status clears itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClearAfter {
    Never,
    Minutes(u32),
    /// At the next local midnight.
    Today,
}

impl ClearAfter {
    /// Unix milliseconds when it clears, from `now`.
    fn at(self, now: chrono::DateTime<chrono::Local>) -> Option<u64> {
        let at = match self {
            ClearAfter::Never => return None,
            ClearAfter::Minutes(minutes) => now + chrono::Duration::minutes(minutes.into()),
            ClearAfter::Today => now
                .date_naive()
                .succ_opt()?
                .and_hms_opt(0, 0, 0)?
                .and_local_timezone(chrono::Local)
                .earliest()?,
        };
        u64::try_from(at.timestamp_millis()).ok()
    }
}

impl NewDm {
    /// Everyone found, Discord's first.
    pub fn people(&self) -> impl Iterator<Item = &Contact> {
        self.discord.iter().chain(&self.matrix)
    }
}

/// A DM's pinned messages, while their list is open.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pins {
    pub room: String,
    /// The latest pinned first; `None` while they're on their way.
    pub messages: Option<Result<Vec<ChatMessage>, String>>,
}

/// A room's newest messages, peeked at without opening or reading it, while
/// the peek shows. They go when it closes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Peek {
    pub room: String,
    /// Oldest first; `None` while they're on their way.
    pub messages: Option<Result<Vec<ChatMessage>, String>>,
}
/// The most of this account's recent mentions Yapfast keeps, which is all
/// Discord's page sends.
pub const RECENT_MENTIONS: usize = 100;

/// A search, while its results show: of a DM, or of a whole Discord server,
/// which stays open while its channels do.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Search {
    /// Where it looks: a DM's room id, or a Discord server's id.
    pub place: String,
    pub query: String,
    pub sort: chat::SearchSort,
    /// The words Discord was asked for, which the results highlight.
    pub words: String,
    /// How many messages it found in all, and the page of them shown, in
    /// `sort`'s order, from 0.
    pub total: u32,
    pub page: u32,
    pub results: Vec<chat::SearchHit>,
    /// A page of results is on its way.
    pub loading: bool,
    /// Discord is indexing what's searched, before it finds anything.
    pub indexing: bool,
    /// Discord found some but is still indexing older messages.
    pub indexing_older: bool,
    pub error: Option<String>,
    /// The results from people this account blocked or ignores show, as
    /// they don't until asked for.
    pub show_hidden: bool,
}

/// How many results a page of a search holds, as Discord sends them, and
/// the most pages Discord's client goes to.
pub const SEARCH_PAGE: u32 = 25;
pub const SEARCH_PAGES: u32 = 400;

impl Search {
    /// How many pages its results take, at most [`SEARCH_PAGES`].
    pub fn pages(&self) -> u32 {
        self.total
            .min(SEARCH_PAGE * SEARCH_PAGES)
            .div_ceil(SEARCH_PAGE)
    }
}

/// Active Discord voice message recording in the composer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VoiceRecording {
    pub room: String,
    pub duration_ms: u64,
    /// Recent live amplitude bars (`0..=255`).
    pub levels: Vec<u8>,
    pub sending: bool,
    pub error: Option<String>,
}

/// Adding friends to a DM, while the picker is open: to a one-to-one DM
/// it makes a new group, with the other person too.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AddPeople {
    pub room: String,
    pub query: String,
    /// The friends chosen, by user id, in the order chosen.
    pub chosen: Vec<String>,
    pub adding: bool,
    pub error: Option<String>,
}

/// Discord's Edit Group dialog for a group DM's name and icon.
#[derive(Clone, Debug, Default)]
pub struct GroupEdit {
    pub room: String,
    /// The name field: the group's own name to start with, or empty for a
    /// group without one.
    pub name: String,
    pub initial_name: String,
    /// What the empty field suggests: the members' names such a group goes
    /// by.
    pub placeholder: String,
    /// Pending icon change: `None` keeps current, `Some(None)` removes it,
    /// `Some(Some(picture))` previews and uploads the chosen image.
    pub icon: Option<Option<chat::PickedPicture>>,
    pub reading_icon: bool,
    pub has_icon: bool,
    pub saving: bool,
    pub error: Option<String>,
    /// Closing with changes unsaved asks first, as Discord's "Discard
    /// unsaved changes?" does.
    pub discarding: bool,
}

impl GroupEdit {
    /// Whether Save would change anything: the name, trimmed, or the icon.
    pub fn changed(&self) -> bool {
        self.name.trim() != self.initial_name.trim() || self.icon.is_some()
    }
}

/// Maximum length of a Discord group DM name, in characters.
pub const GROUP_NAME_LIMIT: usize = 100;

/// The most people in a Discord group DM, this account included.
pub const GROUP_LIMIT: usize = 10;

/// The most conversations a message is forwarded to at once, as Discord's
/// client allows.
pub const FORWARD_LIMIT: usize = 5;

/// A message being forwarded, while its dialog is open.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Forwarding {
    /// The room the message is in, and its item there.
    pub room: String,
    pub item: String,
    /// What the dialog shows of it: its text, or its first file's name.
    pub quote: String,
    /// The conversations chosen, in the order chosen, up to
    /// [`FORWARD_LIMIT`].
    pub chosen: Vec<String>,
    /// The message added to it when it was last sent, which the dialog
    /// shows again after a failure.
    pub note: String,
    /// Why it couldn't be forwarded to those chosen, after a try that
    /// failed there.
    pub error: Option<String>,
    /// What the dialog's search looks for.
    pub query: String,
    /// Those chosen when the search last changed, which list first while
    /// it's empty; see [`AppState::forward_places`].
    pub pinned: Vec<String>,
}

/// The conversations this account used, which rank where a message is
/// forwarded and where the quick switcher goes; see
/// [`AppState::forward_places`] and [`AppState::switcher_places`].
#[derive(Default)]
pub struct PlacesUsed {
    /// By Discord server or channel id, as Discord's clients counted them,
    /// with this session's uses added.
    uses: HashMap<String, chat::PlaceUses>,
    /// This session's uses, by channel id, added again to each count that
    /// comes.
    pending: Vec<(String, u64)>,
    /// The conversations opened this session, of every network, the latest
    /// first, up to sixteen.
    visited: Vec<String>,
    /// Discord's counts came, or were asked for.
    fresh: bool,
    asked: bool,
    /// Counts changes to the counts and to those opened lately.
    changes: u64,
}

/// A forward sent, until each conversation it went to answers.
struct ForwardSent {
    request: u64,
    forwarding: Forwarding,
    waiting: Vec<String>,
    /// Where it wasn't forwarded, and why.
    failed: Vec<(String, String)>,
    /// Where the message added to it wasn't sent, and why.
    notes_unsent: Vec<(String, String)>,
}

/// An image attachment shown large, and the message's other images to step to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Viewer {
    pub item: String,
    request: u64,
    attachments: Vec<ViewedAttachment>,
    /// The attachment shown, by its place in the message.
    pub index: usize,
    /// Images at viewing size by attachment: `None` while one downloads,
    /// else the image or why it can't show.
    pub pictures: HashMap<usize, Option<Result<Arc<Picture>, &'static str>>>,
}

#[derive(Clone, Debug, PartialEq)]
struct ViewedAttachment {
    name: String,
    size: Option<u64>,
    image: bool,
    url: Option<String>,
}

impl Viewer {
    /// Indexes and cached pictures are valid only for the same attachment list.
    pub fn showing(&self, message: &ChatMessage) -> bool {
        message.attachments.len() == self.attachments.len()
            && message
                .attachments
                .iter()
                .zip(&self.attachments)
                .all(|(file, kept)| {
                    file.name == kept.name
                        && file.size == kept.size
                        && file.image == kept.image
                        && attachment_address(file) == kept.url.as_deref()
                })
    }
}

fn attachment_address(file: &chat::Attachment) -> Option<&str> {
    let url = file.url.as_deref()?;
    // The signature on a Discord attachment can change without changing the file.
    if url.starts_with("https://cdn.discordapp.com/attachments/")
        || url.starts_with("https://media.discordapp.net/attachments/")
    {
        Some(url.split_once('?').map_or(url, |(path, _)| path))
    } else {
        Some(url)
    }
}

/// A person's profile card: beside the member list, or large over the window.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProfileView {
    pub profile: Profile,
    pub large: bool,
    /// The rest of a Discord profile is on its way.
    pub loading: bool,
    /// It shows the profile Yapfast kept from before while Discord's comes.
    pub kept: bool,
    /// Why Discord didn't give the rest.
    pub note: Option<String>,
    /// The full profile's Board, Activity or Wishlist tab has been opened,
    /// so a profile that comes later is asked after in turn.
    pub board_open: bool,
    pub activity_open: bool,
    pub wishlist_open: bool,
}

/// A tab on the full profile that asks Discord for more when it first opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileTab {
    Board,
    Activity,
    Wishlist,
}

/// A screen the top of the DM list opens in place of a conversation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DmScreen {
    /// The Discord friends list.
    Friends,
    /// Friend requests, message requests and spam.
    Requests,
    /// Discord Server Discovery.
    Discover,
}

/// State of the Server Discovery screen while it is open.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiscoverState {
    /// 0 = All, 1 = Gaming, 2 = Music, 3 = Entertainment, 5 = Science & Tech, 6 = Education.
    pub category: u32,
    /// What the search field holds, as typed.
    pub query: String,
    /// The query the results are for, set when a search is submitted;
    /// categories and Load more keep to it, as Discord's client keeps to
    /// its fetched query.
    pub searched: String,
    pub loading: bool,
    pub guilds: Vec<chat::DiscoverableServer>,
    pub total: u64,
    pub error: Option<String>,
    /// The Fluxer account whose instance's servers are shown, rather than
    /// Discord's.
    pub fluxer: Option<crate::fluxer::AccountId>,
}

/// Somewhere the main area shows, which the title bar's back and forward
/// arrows return to. Settings are not one: they open over the window, as in
/// Discord's client.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HistoryPlace {
    /// A conversation, by its room id.
    Room(String),
    /// A screen of the DM list.
    Dm(DmScreen),
    /// Browse Channels, for the server with this id.
    Browse(String),
}

/// A role someone clicked in a message: its name and the members known to have it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RoleView {
    pub id: String,
    pub name: String,
    pub color: Option<u32>,
    /// `None` while they're on their way.
    pub members: Option<Vec<ChatMember>>,
}

/// What the composer's next send does in a room, besides sending a new message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Compose {
    Reply {
        item: String,
        author: String,
        body: String,
        emoji: Vec<chat::CustomEmoji>,
        /// Whether the reply notifies the person it replies to.
        ping: bool,
    },
}

/// A message of this account's being edited in place, as Discord's inline
/// editor does: its own field, apart from the room's draft and from a reply
/// the composer has open. One message is edited at a time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Editing {
    /// The room the message is in, which may be the thread beside.
    pub room: String,
    pub item: String,
    /// The text as it stands in the field.
    pub text: String,
    /// The text the field started with, to tell an edit that changed nothing.
    pub original: String,
}

#[derive(Default)]
pub struct AppState {
    /// Bots' controls and forms used, waiting for Discord's word.
    pub interactions: Interactions,
    /// The open room's apps' commands, once the person typed `/`.
    pub app_commands: AppCommands,
    /// A bot's form, open.
    pub interaction_modal: Option<InteractionModal>,
    /// The `/` picker and the app command being written in the composer.
    slash: slash::Slash,
    /// The message whose control last failed, and what its components say.
    pub interaction_failed: Option<(String, String)>,
    /// The choices of a bot's select menu, in a message or a form, open.
    pub select_menu: Option<SelectMenu>,
    pub voice: voice::State,
    /// Discord is linked on this device and connected.
    pub discord_online: bool,
    /// Discord's connection ended and Yapfast stopped reconnecting, while
    /// it stays so.
    pub discord_stopped: Option<DiscordStopped>,
    pub call_regions: Option<Result<Vec<chat::VoiceRegion>, String>>,
    /// The linked Discord account's user id.
    pub discord_user: Option<String>,
    /// Its status as its settings keep it: `online`, `idle`, `dnd` or
    /// `invisible`.
    pub discord_presence: Option<AccountPresence>,
    /// Its friends, by user id, and friend requests waiting for an answer.
    pub discord_friends: Arc<[String]>,
    /// Those it blocked, by name, and those it ignores, by user id and by name.
    pub discord_blocked: Vec<chat::Blocked>,
    pub discord_ignored: Arc<[String]>,
    pub discord_ignored_list: Vec<chat::Blocked>,
    /// Who is who, as the Discord service knows them.
    #[cfg(feature = "discord")]
    pub discord_names: Option<yapfast_discord::service::SharedNames>,
    /// DMs pinned to the top of the DM list on this device, by room id, the
    /// first pinned first.
    pub pinned: Vec<String>,
    pub person_dialog: Option<PersonDialog>,
    /// The invite dialog of a Discord server or channel, while it's open.
    pub invite: Option<InviteDialog>,
    /// Join a Server, while it's open.
    pub join: Option<JoinDialog>,
    pub create_server: Option<CreateServerDialog>,
    /// The application a clicked authorization link opened, while its
    /// dialog is open.
    pub oauth: Option<OAuthDialog>,
    /// The scheduled event a clicked event link opened, while its
    /// dialog is open.
    pub scheduled_event: Option<EventDialog>,
    /// The gift a clicked gift link opened, while its dialog is open.
    pub gift: Option<GiftDialog>,
    /// The codes of the gifts being redeemed, until Discord answers, so a
    /// dialog closed and opened again meanwhile shows the answer.
    pub redeeming_gifts: Vec<String>,
    /// The dialog that makes, changes or deletes a Discord channel or
    /// category, while it's open.
    pub channel_dialog: Option<ChannelDialog>,
    /// Asks before leaving a Discord server or group DM, while it's open.
    pub leave: Option<LeaveDialog>,
    /// A Discord server's privacy settings dialog, while it's open.
    pub server_privacy: Option<ServerPrivacyDialog>,
    /// Asks whether a channel dragged into a category takes its
    /// permissions, while it's open.
    pub move_sync: Option<MoveSync>,
    /// The editor of this account's Discord profile, its main one or one
    /// server's, while it's open; its pictures go when it closes.
    pub profile_editor: Option<ProfileEditor>,
    /// Counts changes to [`Self::profile_editor`], its opening and closing
    /// too, so a client can tell when what it made of it is out of date.
    pub profile_editor_changes: u64,
    /// A Discord server's settings, while they're open: the open page's,
    /// and only while it is.
    pub server_settings: Option<ServerSettings>,
    /// A Discord channel's or category's settings, while they're open.
    pub channel_settings: Option<ChannelSettingsScreen>,
    /// Requests Discord holds back for two-factor authentication, the
    /// first one's prompt showing.
    pub mfa: Vec<MfaPrompt>,
    /// The same friends by name, as the friends list shows them.
    pub friends: Vec<chat::Friend>,
    pub friend_requests: Vec<chat::FriendRequest>,
    /// The Discord account's custom status, while it lasts.
    pub custom_status: Option<chat::CustomStatus>,
    /// Whether the Discord account shares the game it plays, and the game
    /// it shows.
    pub discord_show_game: bool,
    pub discord_playing: Option<chat::Playing>,
    /// What the Discord account shows it's doing, on this device and its
    /// others, as its own profile shows it.
    pub discord_activities: chat::Activities,
    /// How loud the Discord account's soundboard plays, as Discord keeps
    /// it: from 0 to 100, on its slider's curve.
    pub soundboard_volume: f32,
    /// The Discord account's join sounds: each one's server, none for
    /// every server without its own, then its sound's id and its sound's
    /// own server.
    pub join_sounds: Vec<JoinSound>,
    /// Every sound a join sound may be, once Settings asked for them.
    pub sound_catalog: Option<Arc<[voice::SoundGroup]>>,
    /// A Discord account is linked on this device, whether or not it's
    /// connected, and linking one, while that's under way.
    pub discord_linked: bool,
    pub discord_link: Option<DiscordLink>,
    /// The Fluxer accounts signed in on this device: the account, its origin,
    /// and its name there.
    pub fluxer_accounts: Vec<(crate::fluxer::AccountId, String, String)>,
    /// The Fluxer account whose guilds the rail lists.
    pub fluxer_shown: Option<crate::fluxer::AccountId>,
    /// A Fluxer sign-in under way.
    #[cfg(feature = "fluxer")]
    pub fluxer_sign_in: Option<crate::fluxer_sign_in::SignIn>,
    /// The Discord accounts linked on this device, in the order they were
    /// linked, and the active one's id, which is empty while none is.
    pub discord_accounts: Vec<chat::DiscordAccount>,
    pub discord_active: String,
    pub manage_accounts: Option<ManageAccounts>,
    /// The account last unlinked was linked with a pasted token, whose
    /// session in the app or browser it came from stays signed in, as the
    /// sign-in screen says until linking starts again.
    pub discord_session_kept: bool,
    pub add_friend: Option<AddFriend>,
    /// A screen of the DM list open in place of a conversation.
    pub dm_screen: Option<DmScreen>,
    /// Loaded servers for Discord Server Discovery while open.
    pub discover: Option<DiscoverState>,
    /// Browse Channels, open in place of a server's conversation.
    pub browse: Option<BrowseChannels>,
    /// Server onboarding / membership verification flow, open in place of a
    /// server's conversation.
    pub onboarding: Option<OnboardingScreen>,
    /// Settings' Connected Apps: the accounts linked to the Discord account
    /// and the apps it authorized.
    pub connected_apps: ConnectedAppsPage,
    /// Whether a one-to-one DM shows its other person's profile beside it.
    pub profile_panel: bool,
    /// That profile, for the open DM. Shared, so a client can tell a
    /// profile that changed from the one it showed without comparing them.
    pub panel_profile: Option<Arc<ProfileView>>,
    pub status_editor: Option<StatusEditor>,
    /// Whether Discord channels hidden from this account are listed, locked.
    pub show_hidden_channels: bool,
    /// Reading a Discord channel in Yapfast marks it read on Discord too.
    pub sync_discord_reads: bool,
    /// Whether a new reply notifies the person it replies to, until it's
    /// switched for that reply.
    pub reply_ping: bool,
    /// Tracking parameters come out of the links in sent messages.
    pub strip_tracking: bool,
    /// Nameplates aren't fetched or shown, in member lists or on the
    /// account's card.
    pub hide_nameplates: bool,
    /// Messages from people this account blocked don't show at all, rather
    /// than collapsed.
    pub hide_blocked: bool,
    /// A call from someone's menu starts without asking first.
    pub skip_call_prompt: bool,
    /// The member list's Activity panel's feed, in Discord's order: what
    /// everyone this account knows is doing, not just one server.
    pub activity_feed: Arc<[crate::chat::FeedEntry]>,
    /// Who of that feed a room's panel may show, as last answered for it.
    pub activity_people: Option<(String, Arc<[crate::chat::FeedPerson]>)>,
    /// The panel shows its header alone.
    pub activity_cards_hidden: bool,
    /// Which of the cosmetics people wear show, and are fetched.
    pub cosmetics: Cosmetics,
    pub switch_voice: Option<String>,
    /// A stream to watch once its call connects and they show sharing in
    /// it, as clicking them in the channel list asks: the voice channel and
    /// their user id. Discord drops a watch made before.
    pub pending_watch: Option<(String, String)>,
    /// A video call's room: the camera goes on once its call connects.
    pub pending_camera: Option<String>,
    /// The places visited before this one, newest last, and those stepped
    /// back from, for the title bar's back and forward arrows.
    pub nav_back: Vec<HistoryPlace>,
    pub nav_forward: Vec<HistoryPlace>,
    /// A step through that history is under way: it records no visit.
    pub nav_walking: bool,
    pub account: Option<String>,
    /// The account's name, avatar address and connection status, where the
    /// network gives them; a Discord-only build shows Discord's.
    pub account_name: Option<String>,
    /// The account's Discord username, shown in place of its status while
    /// the pointer is on the account card.
    pub account_username: Option<String>,
    /// Whether a Discord username change request is in flight.
    pub username_saving: bool,
    /// Error from the last Discord username change attempt, if any.
    pub username_error: Option<String>,
    pub account_avatar: Option<String>,
    /// The decoration around the account's avatar and its nameplate, which
    /// the account card at the bottom of the sidebar shows; Discord's.
    pub account_decoration: Option<Arc<str>>,
    /// The profile effects fetched lately, oldest first, which the profiles
    /// shown name.
    pub profile_effects: Vec<Arc<crate::chat::ProfileEffect>>,
    pub account_nameplate: Option<crate::chat::Nameplate>,
    /// The account's own Discord profile, for its card's banner, theme, name
    /// and badges, once its card asked for it.
    pub account_profile: Option<Arc<Profile>>,
    pub account_status: Option<String>,
    pub preview: bool,
    pub busy: bool,
    pub trusted: bool,
    pub online: bool,
    pub storage: Option<&'static str>,
    pub notice: Option<String>,
    /// Shared with the networks' lists they're shown from.
    pub rooms: Vec<Arc<ChatRoom>>,
    pub servers: Vec<Arc<ChatServer>>,
    /// What the card of a server's emoji shows of it beyond its name and icon,
    /// by server id, once Discord answered for it: how many of its members are
    /// online, and whether Discover lists it.
    pub server_previews: HashMap<String, chat::ServerPreview>,
    /// What Discord last answered for a server tag's card, by the id of the
    /// server it asked about; the card shows it while it's for its server.
    pub tag_server: Option<(String, chat::TagServerAnswer)>,
    /// Who else is typing, by room.
    pub typing: HashMap<String, Vec<String>>,
    /// The DMs and group DMs someone else is typing in, whose rows in the
    /// DM list show typing dots in place of the status dot, as Discord's.
    /// Kept as each typing change comes, so a row looks itself up once. A
    /// Discord DM's stays as other rooms open, since Discord says who types
    /// in every channel; a Matrix one's goes, as Matrix says it only for
    /// the open room.
    pub typing_dms: std::collections::BTreeSet<String>,
    /// When this account may send again in a room whose slowmode it waits
    /// out, in Unix milliseconds: its slowmode after a message of its own
    /// went, as Discord's client guesses it.
    pub slowmode_until: HashMap<String, u64>,
    /// How many sends a slowmode's wait has held back, for the window to
    /// flash the strip's countdown, as Discord's does.
    pub slowmode_held: u64,
    /// The `@` or `#` word being typed in the composer, if any: its sigil and
    /// what follows it.
    pub mention_query: Option<(char, String)>,
    /// What the selected room's messages may mention besides people: Discord's
    /// roles, @everyone and @here, and its server's channels.
    pub mention_groups: Vec<MentionGroup>,
    /// Members of the selected room a search found for mentioning, beyond those
    /// listed.
    pub found_members: Vec<ChatMember>,
    /// Server icons and avatars that arrived, by address; those off screen
    /// go once many have.
    pub pictures: HashMap<String, Arc<Picture>>,
    /// Counts pictures arriving and going, so a client can tell when its own
    /// copies of them are out of date.
    pub picture_changes: u64,
    /// Counts changes to Discord servers' categories, and to the roles that
    /// decide who sees them, so a client can tell when
    /// [`Application::categories`] may list others.
    pub category_changes: u64,
    /// Counts changes to [`Self::rooms`] and [`Self::servers`], so a client
    /// can tell when its own copies of them are out of date. Whatever
    /// changes either counts it.
    pub list_changes: u64,
    /// Counts changes to the people lists: [`Self::friends`],
    /// [`Self::friend_requests`], [`Self::discord_friends`],
    /// [`Self::discord_blocked`] and [`Self::pinned`], so a client can
    /// tell when what it made from them is out of date without comparing
    /// them.
    pub people_changes: u64,
    pub navigation: Navigation,
    pub channel_favorites: Vec<ChannelFavorite>,
    pub favorites_visible: bool,
    /// Favorites muted as a whole: their tile shows mentions but no unread mark.
    pub favorites_muted: bool,
    pub selected: Option<String>,
    /// The selected voice channel shows its chat in place of its call.
    pub voice_chat: bool,
    /// A Discord thread shown beside the selected channel.
    pub aside: Option<aside::Aside>,
    pub room_ready: bool,
    pub messages: Arc<Vec<Arc<ChatMessage>>>,
    /// The selected room's joined members, by role and then name; `None` while loading.
    /// Shared, so a channel's kept view holds the same list, and a list that
    /// came anew is one the UI can tell from the one it showed.
    pub members: Option<Result<Arc<Vec<ChatMember>>, &'static str>>,
    /// Where `members` fall in a Discord server channel's list, sized to
    /// its full count, as Discord's client shows it; `None` for a list
    /// shown as it is.
    pub member_rows: Option<Arc<MemberRows>>,
    /// A page of earlier history is on its way.
    pub loading_history: bool,
    /// The selected room's first message is loaded, so there's no earlier
    /// history to load.
    pub history_start: bool,
    /// Loading earlier history failed. It loads again only when asked
    /// with [`Action::Earlier`], rather than as the timeline scrolls.
    pub history_failed: bool,
    /// The timeline is a window of older messages, such as those around one
    /// jumped to, that doesn't reach the newest: live messages don't go in
    /// it, and the room counts them as unread. Newer pages load as it
    /// scrolls to its end, and [`Action::JumpToPresent`] leaves it.
    pub detached: bool,
    /// A page of newer messages, after the window, is on its way.
    pub loading_later: bool,
    /// Loading newer messages failed. They load again only when asked with
    /// [`Action::Later`], rather than as the timeline scrolls.
    pub later_failed: bool,
    /// The message the timeline should bring into view and highlight, and a
    /// count that changes with each jump, even to the same message.
    pub jump: Option<(String, u64)>,
    /// The selected room's first unread message as it was on opening the
    /// room, which the timeline draws the "New" divider above. It stays put
    /// while the room is open, as newer messages are read as they come.
    pub first_unread: Option<String>,
    /// The selected room's message that its new ones follow, as
    /// [`chat::first_new`] takes it: the last read on opening the room, or
    /// once its timeline came without that one, the newest it had. A reply
    /// to this account's message is highlighted only while it's new.
    pub seen: Option<String>,
    /// Changes each time the timeline should bring [`Self::first_unread`]
    /// to its top: once when it's found, and on [`Action::JumpToUnread`].
    pub unread_jump: u64,
    /// The newest message of the selected room is in view, with the window
    /// in front, as [`Action::Reading`] says; a Discord channel is read only
    /// then, as Discord's client reads it.
    pub reading: bool,
    /// The newest message was read since the "New" divider was placed, so
    /// the bar that jumps back to it is gone.
    pub caught_up: bool,
    pub sending: Option<String>,
    /// The selected room's message the user is asked to confirm deleting.
    pub confirm_delete: Option<String>,
    /// The message whose poll the user is asked to confirm closing now.
    pub confirm_end_poll: Option<String>,
    /// The poll being made, while its dialog is open.
    pub poll_draft: Option<PollDraft>,
    /// A message being forwarded, while its dialog is open.
    pub forwarding: Option<Forwarding>,
    pub places_used: PlacesUsed,
    /// The Discord account's favourite emoji and the emoji it uses, which the
    /// emoji picker shows first.
    pub discord_emojis: DiscordEmojiLists,
    /// What the quick switcher searches for, while it's open.
    pub switcher: Option<String>,
    pub new_dm: Option<NewDm>,
    /// The selected DM's pinned messages, a search of it, and adding friends
    /// to it, each while it's open.
    pub pins: Option<Pins>,
    /// The room peeked at, and its newest messages once they came, while
    /// the peek shows.
    pub peek: Option<Peek>,
    /// The inbox's Unreads tab's messages while it shows, by room: `None`
    /// while asked for, then the page or why it didn't come.
    pub unreads: HashMap<String, Option<Result<chat::UnreadPage, String>>>,
    pub search: Option<Search>,
    /// This account's recent Discord mentions, each with its room, the
    /// newest first, as its Mentions inbox lists them; see
    /// [`DiscordCommand::RecentMentions`]. Each answer makes a new list, so
    /// a view can tell it changed by its pointer.
    pub recent_mentions: Arc<Vec<(String, Arc<ChatMessage>)>>,
    /// What they were last asked for, whose answer the list holds or will.
    pub recent_mentions_query: Option<crate::chat::MentionsQuery>,
    /// The open Discord channel's list of its threads.
    pub threads: Option<ThreadList>,
    /// The Discord forum on screen.
    pub forum: Option<ForumView>,
    /// The "New Thread" form beside the open Discord channel.
    pub new_thread: Option<NewThread>,
    /// The form for a post in a Discord forum, kept while other rooms show.
    pub new_post: Option<NewPost>,
    /// The reaction the pointer stayed over, by item and key, who the
    /// latest reactions hovered were, and the Reactions window.
    pub hovered_reaction: Option<(String, String)>,
    pub reaction_tips: Vec<ReactionTip>,
    pub reactions: Option<ReactionsWindow>,
    /// The GIF picker, and the account's favourite GIFs once fetched,
    /// counting each change for the stars on messages' GIFs.
    pub gifs: GifPicker,
    pub favorite_gifs: Option<Vec<chat::FavoriteGif>>,
    pub favorite_gifs_changed: u32,
    /// The sticker picker, and Discord's default packs once they came.
    pub stickers: StickerPicker,
    pub add_people: Option<AddPeople>,
    pub group_edit: Option<GroupEdit>,
    /// Resolved inline invite cards for invite links seen in messages (bounded).
    pub inline_invites: HashMap<String, InlineInvite>,
    /// The selected Discord channel's topic, once the backend has said it.
    pub topic: Option<Arc<chat::Topic>>,
    /// The image viewer, open over the selected room.
    pub viewer: Option<Viewer>,
    /// The video playing in the selected room.
    pub video: Option<chat::Video>,
    /// The voice message playing, or paused, in the selected room.
    pub voice_message: Option<chat::VoicePlayback>,
    /// Active voice message being recorded in the composer.
    pub voice_recording: Option<VoiceRecording>,
    /// How fast and loud voice messages play, until Yapfast closes.
    pub voice_tuning: chat::VoiceTuning,
    /// The profile card that's open, shared as [`Self::panel_profile`] is.
    pub profile: Option<Arc<ProfileView>>,
    pub role: Option<RoleView>,
    /// Changes when selecting a room, including selecting the same room to retry opening it.
    pub selection_version: u64,
    /// Changes after logout so adapters can clear their inputs and focus sign-in.
    pub reset_version: u64,
    drafts: HashMap<String, String>,
    compose: HashMap<String, Compose>,
    edit: Option<Editing>,
    /// Files waiting in each room's composer for the next message.
    staged: HashMap<String, Vec<chat::Staged>>,
}

impl AppState {
    /// The profile editor, to change: counted in
    /// [`Self::profile_editor_changes`].
    pub fn edited_profile(&mut self) -> Option<&mut ProfileEditor> {
        let editor = self.profile_editor.as_mut()?;
        self.profile_editor_changes = self.profile_editor_changes.wrapping_add(1);
        Some(editor)
    }

    pub fn profile_editor_changed(&mut self) {
        self.profile_editor_changes = self.profile_editor_changes.wrapping_add(1);
    }

    /// One of the people lists changed (see [`Self::people_changes`]).
    pub fn people_changed(&mut self) {
        self.people_changes = self.people_changes.wrapping_add(1);
    }

    /// The Discord account's status is Do Not Disturb, `dnd`, which silences
    /// its notifications and ringing.
    pub fn do_not_disturb(&self) -> bool {
        self.discord_presence == Some(AccountPresence::DoNotDisturb)
    }

    pub fn selected_room(&self) -> Option<&ChatRoom> {
        self.rooms
            .iter()
            .map(Arc::as_ref)
            .find(|room| Some(&room.id) == self.selected.as_ref())
    }

    /// Whether Yapfast can show the place one of Discord's links names, as
    /// the action it maps to would; the browser opens the rest, such as a
    /// server the account isn't in, or any link while Discord is offline.
    #[cfg(feature = "discord")]
    pub fn opens_discord_route(&self, route: &discord::DiscordRoute) -> bool {
        use discord::DiscordRoute;
        let server = |guild: &str| {
            let id = discord::server_id(guild);
            self.servers.iter().any(|server| server.id == id)
        };
        match route {
            DiscordRoute::Invite { .. } => self.discord_online || self.preview,
            DiscordRoute::Authorize { .. } => self.discord_online || self.preview,
            // The event is looked up before it shows.
            DiscordRoute::Event { guild, .. } => {
                (self.discord_online || self.preview) && server(guild)
            }
            DiscordRoute::Gift { .. } => self.discord_online || self.preview,
            DiscordRoute::DirectMessages => self.discord_linked,
            DiscordRoute::Server { guild } => server(guild),
            DiscordRoute::Channel { guild, channel }
            | DiscordRoute::Message { guild, channel, .. } => {
                let room = discord::room_id(guild, channel);
                self.rooms.iter().any(|known| known.id == room)
                    // One not listed may be a thread, which opening asks for.
                    || (self.discord_online
                        && !self.preview
                        && guild != discord::DM_GUILD
                        && server(guild))
            }
            DiscordRoute::User { user } => {
                self.discord_online
                    || self.friends.iter().any(|friend| &friend.id == user)
                    || (self.selected_room().is_some() && self.person(user).is_some())
            }
        }
    }

    pub fn draft(&self) -> &str {
        self.selected
            .as_ref()
            .and_then(|id| self.drafts.get(id))
            .map_or("", String::as_str)
    }

    /// The draft of the room with this id, such as the thread beside's.
    pub fn draft_in(&self, room: &str) -> &str {
        self.drafts.get(room).map_or("", String::as_str)
    }

    /// The files waiting in the selected room's composer.
    pub fn staged(&self) -> &[chat::Staged] {
        self.selected
            .as_ref()
            .and_then(|id| self.staged.get(id))
            .map_or(&[], Vec::as_slice)
    }

    /// The message being edited, in the selected room or the thread beside.
    pub fn edit(&self) -> Option<&Editing> {
        self.edit.as_ref()
    }

    pub fn compose(&self) -> Option<&Compose> {
        self.selected.as_ref().and_then(|id| self.compose.get(id))
    }

    /// A message the selected room or the thread beside it shows.
    pub fn message(&self, item: &str) -> Option<&ChatMessage> {
        self.messages
            .iter()
            .chain(self.aside.iter().flat_map(|aside| aside.messages.iter()))
            .find(|message| message.item == item)
            .map(Arc::as_ref)
    }

    /// A sent Discord message's link, as Copy Message Link copies it, and
    /// its id, as Copy Message ID does; none for any other message.
    pub fn message_link(&self, item: &str) -> Option<(String, String)> {
        let room = self.room_of(item)?;
        let id = discord::item_order(item)?;
        if Network::of(room) != Network::Discord
            || self.message(item)?.delivery != chat::Delivery::Sent
        {
            return None;
        }
        Some((format!("{}/{id}", network_link(room)), id.to_string()))
    }

    /// A Discord message's link and id, as [`Self::message_link`] gives
    /// them, from its room and item: for one found by a search, which
    /// needn't be in the timeline. None for any other network's.
    pub fn found_link(room: &str, item: &str) -> Option<(String, String)> {
        let id = discord::item_order(item)?;
        (Network::of(room) == Network::Discord)
            .then(|| (format!("{}/{id}", network_link(room)), id.to_string()))
    }

    /// Whether this account's devices can write to the selected room.
    pub fn can_write(&self) -> bool {
        !self.busy
            && self.room_ready
            && self.shows_text()
            && self.selected_room().is_some_and(|room| self.writable(room))
    }

    /// Whether this device can write to a conversation: an encrypted Matrix
    /// room from a verified device, a Discord channel that allows it while
    /// Discord is connected, or a Fluxer room that allows it.
    pub fn writable(&self, room: &ChatRoom) -> bool {
        if !room.has_text() {
            false
        } else if room.network == Network::Discord {
            self.discord_online && !room.locked && !room.read_only
        } else if room.network == Network::Fluxer {
            !room.locked && !room.read_only
        } else {
            self.preview || (self.trusted && room.encrypted)
        }
    }

    /// What reacting this device may do in a conversation: what a Discord
    /// channel allows while Discord is connected, which a read-only channel
    /// may; and in a Matrix room, all of it where it may write.
    pub fn reactable(&self, room: &ChatRoom) -> Reacts {
        if !room.has_text() {
            Reacts::None
        } else if room.network == Network::Discord {
            if self.discord_online && !room.locked {
                room.reacts
            } else {
                Reacts::None
            }
        } else if self.writable(room) {
            Reacts::Any
        } else {
            Reacts::None
        }
    }

    /// Text channels and group DMs list their members; voice channels and
    /// one-to-one DMs don't.
    pub fn lists_members(&self) -> bool {
        self.selected_room()
            .is_some_and(|room| !room.voice && !room.forum && !(room.direct && room.members <= 2))
    }

    /// The open one-to-one DM, whose other person has a profile.
    pub fn one_to_one(&self) -> Option<&ChatRoom> {
        self.selected_room()
            .filter(|room| room.direct && room.members <= 2 && room.person.is_some())
    }

    /// A dialog that takes the keyboard is open, over which the quick
    /// switcher doesn't open and a link handed from outside waits.
    pub fn dialog_open(&self) -> bool {
        self.interaction_modal.is_some()
            || self.select_menu.is_some()
            || !self.mfa.is_empty()
            || self.forwarding.is_some()
            || self.new_dm.is_some()
            || self.add_friend.is_some()
            || self.manage_accounts.is_some()
            || self.status_editor.is_some()
            || self.person_dialog.is_some()
            || self.invite.is_some()
            || self.join.is_some()
            || self.create_server.is_some()
            || self.oauth.is_some()
            || self.scheduled_event.is_some()
            || self.gift.is_some()
            || self.channel_dialog.is_some()
            || self.leave.is_some()
            || self.move_sync.is_some()
            || self.profile_editor.is_some()
            || self.server_settings.is_some()
            || self.channel_settings.is_some()
            || self.poll_draft.is_some()
            || self.confirm_delete.is_some()
            || self.confirm_end_poll.is_some()
            || self.reactions.is_some()
            || self.add_people.is_some()
            || self.group_edit.is_some()
            || self.switch_voice.is_some()
            || self.viewer.is_some()
    }

    /// The most places the back arrow remembers.
    const HISTORY: usize = 50;

    /// What the main area shows: a screen of the DM list or Browse Channels
    /// in place of a conversation, or the conversation selected.
    pub fn place(&self) -> Option<HistoryPlace> {
        if let Some(screen) = self.dm_screen {
            Some(HistoryPlace::Dm(screen))
        } else if let Some(browse) = &self.browse {
            Some(HistoryPlace::Browse(browse.server.clone()))
        } else {
            self.selected.clone().map(HistoryPlace::Room)
        }
    }

    /// Whether a place can be shown again: its conversation is still there,
    /// and its server still offers Browse Channels.
    pub fn place_exists(&self, place: &HistoryPlace) -> bool {
        match place {
            HistoryPlace::Room(id) => self.rooms.iter().any(|room| &room.id == id),
            HistoryPlace::Dm(_) => true,
            HistoryPlace::Browse(server) => self.offers_browse(server),
        }
    }

    /// Notes that the place on screen, `previous`, gives way to `next`,
    /// which forgets what going back would have gone forward to.
    pub(crate) fn record_visit(&mut self, previous: Option<HistoryPlace>, next: &HistoryPlace) {
        let Some(previous) = previous.filter(|previous| previous != next) else {
            return;
        };
        if self.nav_back.last() != Some(&previous) {
            self.nav_back.push(previous);
            if self.nav_back.len() > Self::HISTORY {
                self.nav_back.remove(0);
            }
        }
        self.nav_forward.clear();
    }

    /// Whether the title bar's back arrow has somewhere to go.
    pub fn can_go_back(&self) -> bool {
        self.can_go(&self.nav_back)
    }

    /// Whether the title bar's forward arrow has somewhere to go.
    pub fn can_go_forward(&self) -> bool {
        self.can_go(&self.nav_forward)
    }

    fn can_go(&self, places: &[HistoryPlace]) -> bool {
        let current = self.place();
        places
            .iter()
            .any(|place| Some(place) != current.as_ref() && self.place_exists(place))
    }

    pub fn is_channel_favorite(&self, room: &str) -> bool {
        discord::parse_room(room).is_some_and(|(_, id)| {
            self.channel_favorites
                .iter()
                .any(|entry| entry.reference && entry.id == id)
        })
    }

    pub fn in_scope(&self, room: &ChatRoom) -> bool {
        match &self.navigation {
            Navigation::DirectMessages => room.direct,
            Navigation::Favorites => {
                !room.locked && !room.request && self.is_channel_favorite(&room.id)
            }
            Navigation::Server(id) => {
                !room.direct
                    && self
                        .servers
                        .iter()
                        .any(|server| &server.id == id && server.channels.contains(&room.id))
            }
        }
    }

    /// Whether a muted channel stays out of the list, in a server set to
    /// hide them: the open one stays, and so does one that mentions this
    /// account, whose count the server shows on the rail.
    fn hidden_muted(&self, room: &ChatRoom) -> bool {
        room.muted && room.mentions == 0 && self.selected.as_ref() != Some(&room.id)
    }

    /// The rooms [`Self::in_scope`], in order, but for the muted channels a
    /// server hides, and the channels it leaves off a list of those this
    /// account follows, with their threads. It finds the server once, so it
    /// suits going through every room, as [`Self::in_scope`] for each
    /// doesn't with many servers.
    pub fn scoped_rooms(&self) -> impl Iterator<Item = &ChatRoom> {
        self.rooms_in(&self.navigation)
    }

    /// [`Self::scoped_rooms`] for `navigation` rather than the open one: a
    /// server tree lists the channels of servers it isn't in.
    pub fn rooms_in<'a>(
        &'a self,
        navigation: &Navigation,
    ) -> impl Iterator<Item = &'a ChatRoom> + use<'a> {
        let favorites = (*navigation == Navigation::Favorites).then(|| {
            self.channel_favorites
                .iter()
                .filter(|entry| entry.reference)
                .map(|entry| entry.id.as_str())
                .collect::<HashSet<_>>()
        });
        let server = match navigation {
            Navigation::DirectMessages | Navigation::Favorites => None,
            Navigation::Server(id) => self.servers.iter().find(|server| &server.id == id),
        };
        let channels: Option<HashSet<&str>> = match navigation {
            Navigation::DirectMessages | Navigation::Favorites => None,
            Navigation::Server(_) => Some(
                server
                    .map(|server| server.channels.iter().map(String::as_str).collect())
                    .unwrap_or_default(),
            ),
        };
        let hide_muted = server.is_some_and(|server| server.hide_muted);
        // A channel left off the list still shows while it, or a thread of
        // it, is open or mentions this account, as in Discord's client.
        let shown: HashSet<&str> = self
            .rooms
            .iter()
            .filter(|room| {
                room.unlisted && (room.mentions > 0 || self.selected.as_ref() == Some(&room.id))
            })
            .map(|room| room.parent.as_deref().unwrap_or(&room.id))
            .collect();
        self.rooms.iter().map(Arc::as_ref).filter(move |room| {
            if let Some(favorites) = &favorites {
                !room.locked
                    && !room.request
                    && discord::parse_room(&room.id).is_some_and(|(_, id)| favorites.contains(id))
            } else {
                match &channels {
                    None => room.direct,
                    Some(channels) => {
                        !room.direct
                            && channels.contains(room.id.as_str())
                            && !(hide_muted && self.hidden_muted(room))
                            && !(room.unlisted
                                && !shown.contains(room.parent.as_deref().unwrap_or(&room.id)))
                    }
                }
            }
        })
    }

    /// The voice channels of the server `navigation` opens that its list
    /// leaves out, with Show All Channels off, for this account doesn't
    /// follow them, in the list's order: Discord's client lists those it
    /// may see in a section of their own after the categories.
    pub fn unfollowed_voice<'a>(
        &'a self,
        navigation: &Navigation,
    ) -> impl Iterator<Item = &'a ChatRoom> + use<'a> {
        let channels: HashSet<&str> = match navigation {
            Navigation::Server(id) => self
                .servers
                .iter()
                .find(|server| &server.id == id)
                .map(|server| server.channels.iter().map(String::as_str).collect())
                .unwrap_or_default(),
            Navigation::DirectMessages | Navigation::Favorites => HashSet::new(),
        };
        self.rooms.iter().map(Arc::as_ref).filter(move |room| {
            room.voice
                && room.unlisted
                && !room.locked
                && room.parent.is_none()
                && channels.contains(room.id.as_str())
        })
    }

    /// Who else is typing in the open conversation, as the strip over the
    /// composer says it, Discord's way: "Sam is typing...", "Sam and Riley
    /// are typing...", "A, B and C are typing...", then "Several people are
    /// typing...". Its pieces in order, each with whether it's a name (drawn
    /// strong); empty when nobody is.
    pub fn typing_line(&self) -> Vec<(&str, bool)> {
        match self.typing_names() {
            [] => Vec::new(),
            [one] => vec![(one.as_str(), true), (" is typing...", false)],
            [one, two] => vec![
                (one.as_str(), true),
                (" and ", false),
                (two.as_str(), true),
                (ARE_TYPING, false),
            ],
            [one, two, three] => vec![
                (one.as_str(), true),
                (", ", false),
                (two.as_str(), true),
                (" and ", false),
                (three.as_str(), true),
                (ARE_TYPING, false),
            ],
            _ => vec![("Several people", true), (ARE_TYPING, false)],
        }
    }

    /// What the strip says in place of [`Self::typing_line`] when its one to
    /// three names don't fit, as Discord's does: "Multiple people are
    /// typing...". None when there's no such line to shorten.
    pub fn typing_line_short(&self) -> Option<[(&'static str, bool); 2]> {
        (1..=3)
            .contains(&self.typing_names().len())
            .then_some([("Multiple people", true), (ARE_TYPING, false)])
    }

    fn typing_names(&self) -> &[String] {
        self.selected
            .as_ref()
            .and_then(|room| self.typing.get(room))
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    /// How long until this account may send in `room` again, its
    /// slowmode's wait after its last message, at `now` (Unix
    /// milliseconds); 0 when it may.
    pub fn slowmode_wait(&self, room: &str, now: u64) -> u64 {
        let slowed = self
            .rooms
            .iter()
            .any(|listed| listed.id == room && listed.slowed && listed.slowmode > 0);
        match self.slowmode_until.get(room) {
            Some(until) if slowed => until.saturating_sub(now),
            _ => 0,
        }
    }

    /// Someone in the selected room, as far as Yapfast knows them: listed, found by a
    /// search, holding a role on show, writing lately, or only mentioned.
    pub fn person(&self, user: &str) -> Option<ChatMember> {
        let known = self
            .members
            .iter()
            .flatten()
            .flat_map(|members| members.iter())
            .chain(&self.found_members)
            .chain(
                self.role
                    .iter()
                    .flat_map(|role| role.members.iter().flatten()),
            )
            .find(|member| member.id == user);
        if let Some(member) = known {
            return Some(member.clone());
        }
        let sender = |message: &&Arc<ChatMessage>| {
            message.sender == user || discord::sender_user(&message.sender) == Some(user)
        };
        if let Some(message) = self.messages.iter().rev().find(sender) {
            return Some(ChatMember {
                bot: false,
                id: user.to_owned(),
                name: message.author.clone(),
                username: None,
                role: Role::Member,
                avatar: message.avatar.clone(),
                decoration: None,
                nameplate: None,
                style: None,
                group: None,
                presence: None,
                color: message.color,
                activity: None,
                activities: Default::default(),
                roles: Default::default(),
                timed_out_until: None,
                tag: None,
                group_icon: None,
                role_icon: None,
                boosting_since: None,
                color_end: None,
            });
        }
        // Someone in a Discord voice channel, as it lists them, the open
        // one's first; their profile fills in the rest.
        if let Some(person) = self
            .selected_room()
            .into_iter()
            .chain(self.rooms.iter().map(Arc::as_ref))
            .flat_map(|room| &room.people)
            .find(|person| person.id == user)
        {
            return Some(ChatMember {
                bot: false,
                id: user.to_owned(),
                name: person.name.clone(),
                username: None,
                role: Role::Member,
                avatar: person.avatar.clone(),
                decoration: None,
                nameplate: None,
                style: None,
                group: None,
                presence: None,
                color: None,
                activity: None,
                activities: Default::default(),
                roles: Default::default(),
                timed_out_until: None,
                tag: None,
                group_icon: None,
                role_icon: None,
                boosting_since: None,
                color_end: None,
            });
        }
        let target = Target::User(user.to_owned());
        let mentioned = self
            .messages
            .iter()
            .flat_map(|message| &message.mentions)
            .find(|mention| mention.target == target)
            .map(|mention| mention.text.trim_start_matches('@').to_owned());
        // Matrix links name no one; their id does.
        let name = mentioned.or_else(|| user.starts_with('@').then(|| user.to_owned()))?;
        Some(ChatMember {
            bot: false,
            id: user.to_owned(),
            name,
            username: None,
            role: Role::Member,
            avatar: None,
            decoration: None,
            nameplate: None,
            style: None,
            group: None,
            presence: None,
            color: None,
            activity: None,
            activities: Default::default(),
            roles: Default::default(),
            timed_out_until: None,
            tag: None,
            group_icon: None,
            role_icon: None,
            boosting_since: None,
            color_end: None,
        })
    }

    /// Who and what a message in the selected room may mention: its members, those
    /// found by name and those who wrote lately, this account among them as
    /// in Discord's client, then its roles and groups.
    pub fn mention_candidates(&self) -> Vec<Candidate> {
        let Some(room) = self.selected.as_deref() else {
            return vec![];
        };
        let on_discord = Network::of(room) == Network::Discord;
        let mut seen: HashSet<String> = HashSet::new();
        let mut candidates = Vec::new();
        let listed = self
            .members
            .iter()
            .flatten()
            .flat_map(|members| members.iter());
        let people = listed.chain(&self.found_members).map(|member| {
            (
                member.id.as_str(),
                &member.name,
                member.username.as_ref(),
                &member.avatar,
                member.color,
            )
        });
        let authors = self.messages.iter().map(|message| {
            (
                message.sender.as_str(),
                &message.author,
                None,
                &message.avatar,
                message.color,
            )
        });
        for (id, name, username, avatar, color) in people.chain(authors) {
            let id = discord::sender_user(id).unwrap_or(id);
            if id.is_empty() || name.is_empty() || !seen.insert(id.to_owned()) {
                continue;
            }
            candidates.push(Candidate {
                name: name.clone(),
                // Matrix names people by their user id.
                username: if on_discord {
                    username.cloned()
                } else {
                    Some(id.to_owned())
                },
                mention: if on_discord {
                    format!("<@{id}>")
                } else {
                    let name = name.replace(['[', ']'], "");
                    format!("[{name}](https://matrix.to/#/{id})")
                },
                avatar: avatar.clone(),
                color,
                group: false,
                channel: false,
                voice: false,
            });
        }
        candidates.extend(self.mention_groups.iter().map(|group| Candidate {
            name: group.name.clone(),
            username: None,
            mention: group.mention.clone(),
            avatar: None,
            color: group.color,
            group: true,
            channel: group.channel,
            voice: group.voice,
        }));
        candidates
    }

    /// What the word being typed may mean: for `@`, people, best first, then
    /// roles and groups; for `#`, channels.
    pub fn mention_suggestions(&self) -> Vec<Candidate> {
        let Some((sigil, query)) = &self.mention_query else {
            return vec![];
        };
        let (groups, people): (Vec<Candidate>, Vec<Candidate>) = self
            .mention_candidates()
            .into_iter()
            .filter(|candidate| candidate.sigil() == *sigil)
            .partition(|candidate| candidate.group);
        if *sigil == '#' {
            return mention::matching(&groups, query, MENTION_SUGGESTIONS)
                .into_iter()
                .cloned()
                .collect();
        }
        let people = mention::matching(&people, query, MENTION_SUGGESTIONS);
        let groups = mention::matching(&groups, query, MENTION_GROUPS);
        people.into_iter().chain(groups).cloned().collect()
    }

    /// Text, or files to go with it.
    pub fn can_send(&self) -> bool {
        self.can_write()
            && self.sending.is_none()
            && (!self.draft().trim().is_empty() || !self.staged().is_empty())
    }

    pub fn can_attach(&self) -> bool {
        self.can_write()
            && self.selected_room().is_some_and(|room| room.can_attach)
            && !self.preview
            && self.staged().len() < chat::MAX_FILES
    }

    /// Why files dropped on the window can't go with the next message, if
    /// they can't.
    pub fn drop_refusal(&self, paths: &[PathBuf]) -> Option<chat::Refusal> {
        let limit = self.selected_room().map_or(0, |room| room.upload_limit);
        chat::Refusal::of(paths, self.staged().len(), limit)
    }

    /// Where files dropped on the window go, as Discord's client names it:
    /// `#general`, `@Sam` for a DM, `"Plans"` for a thread, and a group DM
    /// or voice channel by its name alone.
    pub fn upload_destination(&self) -> String {
        self.selected_room()
            .map(|room| self.destination(room))
            .unwrap_or_default()
    }

    /// A conversation's name as Discord's client names it where a message
    /// goes: `#general`, `@Sam` for a DM, `"Plans"` for a thread, and a
    /// group DM or voice channel by its name alone.
    pub fn destination(&self, room: &ChatRoom) -> String {
        if room.parent.is_some() {
            format!("\"{}\"", room.name)
        } else if room.direct && room.members <= 2 && room.person.is_some() {
            format!("@{}", room.name)
        } else if room.direct || room.voice {
            room.name.clone()
        } else {
            format!("#{}", room.name)
        }
    }

    /// Whether the next message's files can be marked as spoilers.
    pub fn can_mark_spoilers(&self) -> bool {
        self.selected_room()
            .is_some_and(|room| room.capabilities.spoilers)
    }

    /// Whether a message of room `from` can be forwarded into this
    /// conversation from this device: one of the same network that it may
    /// write in, other than a forum, whose posts start with their own title.
    pub fn can_forward_to(&self, from: &str, room: &ChatRoom) -> bool {
        !self.busy
            && room.network == Network::of(from)
            && room.capabilities.forward
            && !room.forum
            && self.writable(room)
    }

    /// How this Discord account stands with a Discord user.
    pub fn relation(&self, user: &str) -> Relation {
        if self.discord_user.as_deref() == Some(user) {
            Relation::Me
        } else if self.discord_friends.iter().any(|friend| friend == user) {
            Relation::Friend
        } else {
            match self
                .friend_requests
                .iter()
                .find(|request| request.id == user)
            {
                Some(request) if request.incoming => Relation::Incoming,
                Some(_) => Relation::Outgoing,
                None if self.is_discord_bot(user) => Relation::Bot,
                None => Relation::Stranger,
            }
        }
    }

    /// Whether a Discord user is a bot or an app, as far as it's known.
    fn is_discord_bot(&self, user: &str) -> bool {
        #[cfg(feature = "discord")]
        return self
            .discord_names
            .as_ref()
            .is_some_and(|names| names.read().is_bot(user));
        #[cfg(not(feature = "discord"))]
        {
            let _ = user;
            false
        }
    }

    /// Whether this Discord account blocked a Discord user.
    pub fn is_blocked(&self, user: &str) -> bool {
        self.discord_blocked
            .iter()
            .any(|blocked| blocked.id == user)
    }

    /// The selected conversation, when it's a DM or group DM whose network
    /// lets it do what `can` asks, and not a message request.
    pub fn dm_that(
        &self,
        can: impl Fn(&crate::network::Capabilities) -> bool,
    ) -> Option<&ChatRoom> {
        self.selected_room()
            .filter(|room| room.direct && !room.request && can(&room.capabilities))
    }

    /// Where a search from the selected conversation looks: a DM itself,
    /// and a Discord server channel's whole server, as Discord's does.
    pub fn search_place(&self) -> Option<String> {
        let room = self.conversation_that(|can| can.search)?;
        Some(match discord::parse_room(&room.id) {
            Some((guild, _)) if !room.direct => discord::server_id(guild),
            _ => room.id.clone(),
        })
    }

    /// The search showing beside the selected conversation.
    /// It runs on every frame, so it compares the places without writing
    /// [`Self::search_place`] out.
    pub fn search_shown(&self) -> Option<&Search> {
        let room = self.conversation_that(|can| can.search)?;
        let search = self.search.as_ref()?;
        let here = match discord::parse_room(&room.id) {
            Some((guild, _)) if !room.direct => discord::parse_server(&search.place) == Some(guild),
            _ => search.place == room.id,
        };
        here.then_some(search)
    }

    /// The selected conversation, when it shows messages this account may
    /// read, its network lets it do what `can` asks, and it isn't a message
    /// request.
    pub fn conversation_that(
        &self,
        can: impl Fn(&crate::network::Capabilities) -> bool,
    ) -> Option<&ChatRoom> {
        self.selected_room().filter(|room| {
            self.shows_text() && !room.locked && !room.request && can(&room.capabilities)
        })
    }

    /// The selected room shows messages: it isn't a voice room, or it's a
    /// voice channel showing its chat.
    pub fn shows_text(&self) -> bool {
        self.selected_room()
            .is_some_and(|room| !room.voice || self.voice_chat)
    }

    /// Who is in the selected DM besides this account, as far as Yapfast knows:
    /// the other person, or a group's members once they're listed.
    fn dm_people(&self) -> HashSet<&str> {
        let room = self.selected_room();
        room.and_then(|room| room.person.as_deref())
            .into_iter()
            .chain(
                self.members
                    .iter()
                    .flatten()
                    .flat_map(|members| members.iter())
                    .map(|member| member.id.as_str()),
            )
            .collect()
    }

    /// How many more people the friends picker may choose: a group holds
    /// [`GROUP_LIMIT`].
    pub fn group_room(&self) -> usize {
        let members = self.selected_room().map_or(0, |room| room.members.max(2));
        GROUP_LIMIT.saturating_sub(members as usize)
    }

    /// The friends the picker offers: those not in the DM already, whose
    /// names start with its query, or a word of them.
    pub fn addable_friends(&self) -> Vec<&chat::Friend> {
        let Some(picker) = &self.add_people else {
            return vec![];
        };
        let query = picker.query.trim().to_lowercase();
        let present = self.dm_people();
        self.friends
            .iter()
            .filter(|friend| !present.contains(friend.id.as_str()))
            .filter(|friend| {
                let name = friend.name.to_lowercase();
                name.starts_with(&query)
                    || name.split_whitespace().any(|word| word.starts_with(&query))
            })
            .collect()
    }

    pub fn can_join_voice(&self, id: &str) -> bool {
        !matches!(self.voice.phase, Phase::Joining | Phase::Leaving)
            && self.rooms.iter().any(|room| {
                room.id == id
                    // A Discord DM or group DM has a call; a request waits for an answer.
                    && (room.voice
                        || (room.direct && room.capabilities.dm_calls && !room.request))
                    && !room.locked
                    && !room.join_locked
                    && if room.network == Network::Discord {
                        self.discord_online && !self.busy
                    } else {
                        self.preview
                            || (self.trusted && self.online && room.encrypted && !self.busy)
                    }
            })
    }
}

/// How the linked Discord account stands with someone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Relation {
    Me,
    Friend,
    /// They sent this account a friend request.
    Incoming,
    /// This account sent them one.
    Outgoing,
    /// A bot or an app, which Discord refuses friend requests to.
    Bot,
    Stranger,
}

/// What Fluxer's section asks the core for.
///
/// The sign-in's steps are an account's own actor's, so the window says which
/// account and what was typed: a password never crosses this boundary.
#[cfg(feature = "fluxer")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FluxerAction {
    /// Read the instance's discovery document.
    Discover {
        /// The origin, as it was typed.
        origin: String,
        /// Whether a local instance was allowed.
        allow_local: bool,
    },
    /// Sign in to the instance as this account.
    SignIn {
        /// The origin.
        origin: String,
        /// Which account the sign-in settles on.
        account: crate::fluxer::AccountId,
        /// The identity the person typed.
        identity: String,
        /// The password, which is spent once and dropped: it is a [`Secret`] so
        /// that nothing here can print or keep it.
        ///
        /// [`Secret`]: yapfast_fluxer::error::Secret
        password: yapfast_fluxer::error::Secret,
    },
    /// Ask the platform's authenticator for a security key's answer.
    WebAuthn {
        /// The origin.
        origin: String,
        /// Which account the sign-in is for.
        account: crate::fluxer::AccountId,
    },
    /// Ask an account for its rooms.
    Rooms(crate::fluxer::AccountId),
    /// Sign an account out on this device and forget its token.
    SignOut(crate::fluxer::AccountId),
    /// Send a second factor's code for the sign-in waiting for one.
    Code {
        /// Which account the sign-in settles on.
        account: crate::fluxer::AccountId,
        /// An authenticator's code, or a backup code.
        code: yapfast_fluxer::error::Secret,
    },
    /// Ask an account for a room's history: the newest page, or the one before a
    /// message already shown.
    History {
        /// The account.
        account: crate::fluxer::AccountId,
        /// The room's channel.
        room: String,
        /// The oldest message already shown.
        before: Option<String>,
    },
    /// Say something in a room.
    Send {
        /// The room, which names its account.
        room: crate::fluxer::RoomId,
        /// What it says.
        body: String,
        /// The message it answers.
        reply: Option<String>,
    },
    /// Change one of this account's own messages.
    Edit {
        /// The room.
        room: crate::fluxer::RoomId,
        /// The message.
        item: String,
        /// The new text.
        body: String,
    },
    /// Delete one of this account's own messages.
    Delete {
        /// The room.
        room: crate::fluxer::RoomId,
        /// The message.
        item: String,
    },
    /// React to a message.
    React {
        /// The room.
        room: crate::fluxer::RoomId,
        /// The message.
        item: String,
        /// What to react with.
        emoji: String,
    },
    /// Take a reaction back.
    Unreact {
        /// The room.
        room: crate::fluxer::RoomId,
        /// The message.
        item: String,
        /// What the reaction was.
        emoji: String,
    },
    /// Say that this account is typing in a room.
    Typing {
        /// The room.
        room: crate::fluxer::RoomId,
    },
    /// Mark a room read up to a message.
    MarkRead {
        /// The room.
        room: crate::fluxer::RoomId,
        /// The message.
        item: String,
    },
}

pub enum Action {
    /// The rows of a Discord server channel's member list in view, `first`
    /// to `last` of [`AppState::member_rows`], which Discord sends.
    MemberRowsInView {
        first: usize,
        last: usize,
    },
    UseButton {
        item: String,
        custom_id: String,
    },
    OpenSelect {
        item: String,
        custom_id: String,
    },
    OpenModalSelect(usize),
    ToggleSelect(usize),
    SearchSelect(String),
    SubmitSelect,
    /// Closes the open menu: a menu of several options sends what changed,
    /// as Discord's does when its dropdown closes.
    CloseSelect,
    /// The form's field at `index` takes `value`: a text input's text, the
    /// option a radio group picks, the option a checkbox group checks or
    /// unchecks; a checkbox is checked or unchecked whatever it is.
    SetModalField {
        index: usize,
        value: String,
    },
    /// Files for the form's file upload at `index`, after those it has.
    AddModalFiles {
        index: usize,
        files: Vec<PathBuf>,
    },
    /// The form's file upload at `index` leaves out its `file`th file.
    RemoveModalFile {
        index: usize,
        file: usize,
    },
    SubmitModal,
    CloseModal,
    /// The draft is `/` and what follows it, to find an app command by.
    /// See application/slash.rs.
    SlashQuery(String),
    /// One of the commands the picker offers, by its place.
    PickCommand(usize),
    /// What the person entered for an option of the command being written.
    SetCommandOption {
        index: usize,
        value: String,
    },
    /// Runs the command `command` (its id in the index), on `target`, the
    /// message item or user a context-menu command acts on, or as written
    /// in the composer with none.
    RunAppCommand {
        command: String,
        target: Option<String>,
    },
    /// A message's or a person's menu opened: asks for the open room's
    /// command index, unless it's kept, for the menu's "Apps".
    AskAppCommands,
    /// The composer writes this option of the command, as Tab or a click on
    /// its pill moves to it.
    FocusCommandOption(usize),
    /// Escape closes the list over the composer, then the command being
    /// written; with `true`, Backspace in an empty first option puts the
    /// command's name back to pick another.
    CloseCommand(bool),
    /// Hides an ephemeral message, the item, as Discord's "Dismiss message"
    /// does: only here, with no request. Phase 1d; application/ephemeral.rs.
    DismissEphemeral(String),
    Navigate(Navigation),
    FavoriteChannel {
        room: String,
        favorite: bool,
    },
    SelectRoom(String),
    /// Mark a listed conversation read, or every conversation of a listed
    /// server, as their menus do.
    MarkRead(String),
    /// Go to wherever a conversation is listed and open it.
    /// What Fluxer's section asked for: reading an instance, signing in, or
    /// asking an account for its rooms.
    #[cfg(feature = "fluxer")]
    Fluxer(Box<FluxerAction>),
    Open(String),
    /// [`Action::Open`], showing the conversation's messages: a voice
    /// channel's chat rather than its call, as a notification from it does.
    OpenChat(String),
    /// Show the selected voice channel's chat, or with `false` its call.
    ShowVoiceChat(bool),
    /// Go to the call this account is in, from the voice panel's link to it:
    /// its server and channel, or its DM; nothing while it already shows.
    GoToCall,
    /// Show a Discord thread beside the open channel, as its link in a
    /// message does; anything else opens as [`Action::Open`] does.
    OpenAside(String),
    CloseAside,
    /// Show the thread beside the open channel in place of it.
    ExpandAside,
    /// Load the thread beside's earlier messages.
    AsideEarlier,
    SetAsideDraft(String),
    SendAside,
    /// Leave reply or edit mode in the thread beside.
    CancelAsideCompose,
    /// Add files to the thread beside's next message.
    StageAside(Vec<PathBuf>),
    /// Take the file at this index out of the thread beside's next message.
    UnstageAside(usize),
    /// Mark the file at this index of the thread beside's next message as a
    /// spoiler, or not.
    ToggleAsideSpoiler(usize),
    SetDraft(String),
    /// The `@` or `#` word being typed in the composer changed, or there's
    /// none now: its sigil and what follows it.
    MentionQuery(Option<(char, String)>),
    /// Open the dialog for starting a DM, look for people in it, start one, or close it.
    OpenNewDm,
    /// Edit this account's newest message that can be edited, as Up in an empty
    /// composer does.
    EditLast,
    NewDmQuery(String),
    StartDm(Contact),
    CloseNewDm,
    Send,
    Reply(String),
    /// Open this message of this account's for editing in place.
    Edit(String),
    /// The text of the open edit's field changed.
    SetEditText(String),
    /// Save the open edit; an empty one asks whether to delete the message.
    SaveEdit,
    /// Close the open edit, dropping what was typed in it.
    CancelEdit,
    CancelCompose,
    React {
        item: String,
        key: String,
    },
    RequestDelete(String),
    /// Delete a message without asking first, as Shift and a click on its
    /// Delete do in Discord's client.
    DeleteNow(String),
    /// Vote for these answers of a Discord message's poll, by item, in
    /// place of this account's vote; none takes it back.
    Vote {
        item: String,
        answers: Vec<u64>,
    },
    /// Open the "Create a Poll" dialog for the open Discord conversation.
    OpenPollDraft,
    EditPoll(PollEdit),
    PostPoll,
    ClosePollDraft,
    /// Ask to make sure before closing this account's poll, by item.
    AskEndPoll(String),
    CancelEndPoll,
    /// Close the poll asked about now.
    EndPoll,
    /// Open the Reactions window on who voted in a message's poll, by
    /// item: for one answer, or the first.
    ShowVoters {
        item: String,
        answer: Option<u64>,
    },
    /// Pin a message of the selected room to its pinned messages, or
    /// unpin it if it's there.
    PinMessage(String),
    /// Suppress all embeds on a Discord message for everyone in its channel.
    SuppressEmbeds(String),
    /// Mark a Discord message's channel unread from that message on, as
    /// Mark Unread in its menu, or Alt+Enter on it, does.
    MarkUnread(String),
    /// Open the forward dialog for a message of the selected room.
    StartForward(String),
    /// Choose a conversation to forward that message to, or leave it out.
    ChooseForward(String),
    /// Search the conversations it may go to.
    SearchForward(String),
    /// Forward it to those chosen, with this message added.
    Forward(String),
    CloseForward,
    /// Open the quick switcher, or close it if it's open.
    ToggleSwitcher,
    /// Search the places it goes to.
    SearchSwitcher(String),
    /// Go to a conversation or server it found, and close it.
    SwitchTo(String),
    CloseSwitcher,
    ConfirmDelete,
    CancelDelete,
    Retry(String),
    CancelSend(String),
    /// Add files to the selected room's next message.
    Stage(Vec<PathBuf>),
    /// Take the file at this index out of the next message.
    Unstage(usize),
    /// Mark the file at this index of the next message as a spoiler, or not.
    ToggleSpoiler(usize),
    /// Save the attachment at `index` of an item.
    SaveAttachment {
        item: String,
        index: usize,
        path: PathBuf,
    },
    /// Copy the picture of the attachment at `index` of an item.
    CopyAttachment {
        item: String,
        index: usize,
    },
    /// Show an item's image attachment large.
    ViewImage {
        item: String,
        index: usize,
    },
    /// Play an item's video attachment where it shows, at most `width` by
    /// `height` pixels.
    PlayVideo {
        item: String,
        index: usize,
        width: u32,
        height: u32,
    },
    /// Control the video playing.
    Video(chat::VideoCommand),
    /// Play an item's voice message, or pause it while it plays.
    ToggleVoiceMessage(String),
    /// Start, cancel, or send a recorded Discord voice message in the open room.
    StartVoiceRecording,
    CancelVoiceRecording,
    SendVoiceRecording,
    /// Play voice messages at the next speed: 1, 1.5, then 2 times as fast.
    CycleVoiceMessageSpeed,
    /// Play voice messages this loud, from 0 to 1 as the slider stands,
    /// unmuting them; 0 mutes them.
    VoiceMessageVolume(f32),
    /// Mute voice messages, or unmute them at the volume they had.
    MuteVoiceMessages(bool),
    /// Move an item's voice message this far through it, from 0 to 1.
    MoveVoiceMessage(String, f32),
    /// Show the message's next image, or with -1 its previous one, wrapping around.
    StepImage(isize),
    CloseImage,
    DismissNotice,
    /// Load the page of history before the selected room's oldest loaded
    /// message, as the timeline does when scrolled near its top, unless one
    /// is on its way or the first message is loaded.
    Earlier,
    /// Items in or near the selected timeline's viewport, in timeline order,
    /// and whether it follows the newest message.
    VisibleMessages {
        room: String,
        items: Vec<String>,
        at_end: bool,
    },
    /// Show the selected room's message with this item; see
    /// [`AppState::jump`]. When the timeline doesn't have it, the messages
    /// around it load in its place; see [`AppState::detached`].
    Jump(String),
    /// Open a room, unless it's open, and show its message with this item,
    /// as [`Action::Jump`] does.
    JumpInRoom {
        room: String,
        item: String,
    },
    /// Show the selected room's first unread message; see
    /// [`AppState::first_unread`].
    JumpToUnread,
    /// Whether the newest message of the selected room is in view, with the
    /// window in front and no jump settling; see [`AppState::reading`].
    Reading(bool),
    /// Load the page after the newest message of a window of older ones,
    /// as the timeline does when scrolled near its end, unless one is on
    /// its way.
    Later,
    /// Show the selected room's newest messages again in place of a window
    /// of older ones.
    JumpToPresent,
    /// Download pictures that show outside the state, such as the emoji
    /// picker's; see [`DiscordCommand::Pictures`].
    LoadPictures(Vec<String>),
    /// Download pictures the emoji picker shows or is about to, nearest
    /// first, ahead of those it asked for before: one already on its way moves
    /// up rather than going twice. Nothing on screen changes until they come.
    LoadPicturesFirst(Vec<String>),
    /// The enlarged avatar in the image viewer is gone.
    ReleaseAvatarPicture(String),
    /// The emoji picker closed: lets go of the custom emoji pictures in memory
    /// but those the messages on screen show, since the disk cache holds them
    /// and the next look reads them again.
    UnloadEmojiPictures,
    /// The emoji picker scrolled on: lets go of the custom emoji pictures
    /// but these, which are near what it shows, and those shown elsewhere.
    KeepEmojiPictures(Vec<String>),
    /// The emoji picker opened: every custom emoji's picture not yet in the
    /// disk cache is fetched to it, once a session, after whatever shows.
    CacheEmojiPictures,
    Login {
        homeserver: String,
        username: String,
        password: String,
    },
    Restore,
    Recover(String),
    RefreshTrust,
    RetrySync,
    Logout,
    Preview,
    RequestJoinVoice(String),
    /// Join a room's call with the camera on, as Discord's video call button does.
    StartVideoCall(String),
    /// Go back to the conversation visited before this one, as Discord's
    /// title bar arrow and Alt+Left do.
    NavigateBack,
    /// Go forward again after going back.
    NavigateForward,
    LoadCallRegions,
    SetCallRegion {
        room: String,
        region: String,
    },
    /// Answer a Discord DM call ringing this account: join it, leaving any
    /// other call, without opening the conversation; or decline it.
    AcceptCall(String),
    DeclineCall(String),
    /// Send a Discord user a friend request, or accept theirs.
    Befriend(String),
    /// Show a screen of the DM list in place of the conversation.
    OpenDmScreen(DmScreen),
    /// Open Discord Server Discovery, filter by category or search query, load
    /// more results, or open/join a discovered server.
    OpenDiscover,
    DiscoverCategory(u32),
    DiscoverQuery(String),
    DiscoverSearch,
    DiscoverMore,
    OpenDiscoveredServer(String),
    /// Show Browse Channels for the Discord server navigated to in place
    /// of its conversation.
    BrowseChannels,
    /// Tick a channel's box in Browse Channels, by its room id, or a
    /// category's switch, or clear it with `follow` false.
    BrowseFollow {
        room: String,
        follow: bool,
    },
    /// List the accounts linked to the Discord account and the apps it
    /// authorized, as Settings' Connected Apps opens.
    LoadConnectedApps,
    /// Show a linked account on the profile, or what it does as the status,
    /// or not.
    SetLinkedAccount {
        kind: String,
        id: String,
        on_profile: Option<bool>,
        show_activity: Option<bool>,
    },
    /// Unlink an account.
    RemoveLinkedAccount {
        kind: String,
        id: String,
    },
    /// Link an account of the service `kind`, signing in to it in the
    /// browser.
    LinkAccount(String),
    /// Take back an app's authorization, by its id.
    Deauthorize(String),
    /// Open a server's onboarding prompts and/or membership verification form.
    OpenOnboarding {
        server: String,
        edit_prompts: bool,
    },
    /// Toggle an answer option in the open onboarding prompt.
    ToggleOnboardingOption {
        prompt: String,
        option: String,
    },
    /// Move to the next onboarding step, or submit on the final step.
    OnboardingNext,
    /// Move back to the previous onboarding question.
    OnboardingBack,
    /// Submit the onboarding answers and/or membership verification form.
    SubmitOnboarding,
    /// Close the onboarding screen for now, leaving the banner available.
    DismissOnboarding,
    /// Update a TERMS checkbox on the verification step.
    SetVerificationTerms {
        index: usize,
        agreed: bool,
    },
    /// Update a TEXT_INPUT or PARAGRAPH field on the verification step.
    SetVerificationText {
        index: usize,
        text: String,
    },
    /// Update a MULTIPLE_CHOICE field on the verification step.
    SetVerificationChoice {
        index: usize,
        choice: usize,
    },
    /// Open the DM with someone, by Discord user id or Matrix ID, starting
    /// one with a Discord friend or a Matrix user if there's none.
    MessagePerson(String),
    /// Send someone a message from their profile card, in their DM, which
    /// opens, or starts as [`Action::MessagePerson`] starts one.
    MessageFromProfile {
        user: String,
        text: String,
    },
    /// Show or hide the other person's profile beside a one-to-one DM.
    ShowProfilePanel(bool),
    /// Ignore a Discord user's friend request, or cancel this account's.
    RemoveFriendRequest(String),
    /// Pin a DM to the top of the DM list, or unpin it.
    Pin {
        room: String,
        pinned: bool,
    },
    /// The DMs pinned on this device, as it remembers them.
    SetPinned(Vec<String>),
    /// Close a Discord DM; it comes back when either side writes.
    CloseDm(String),
    /// Show the selected DM's pinned messages, or stop.
    ShowPins(bool),
    /// Peek at a room's newest messages without opening or reading it, as
    /// holding Alt over it in the channel list asks, or stop.
    Peek(Option<String>),
    /// Asks for these rooms' unread messages for the inbox's Unreads tab,
    /// those not asked for already, without opening or reading them.
    LoadUnreads(Vec<String>),
    /// The Unreads tab closed: its messages go.
    ForgetUnreads,
    /// Undoes the inbox's Mark As Read of a Discord room: unread again
    /// after `last_read`, with `mentions` of those calling on this account,
    /// as Ctrl+Z in Discord's Unreads tab does.
    UndoMarkRead {
        room: String,
        last_read: String,
        mentions: u64,
    },
    /// Asks for this account's recent Discord mentions, as its Mentions
    /// inbox lists them under its filter.
    LoadRecentMentions(crate::chat::MentionsQuery),
    /// The pointer went over a message's reaction, by item and key, or left
    /// it.
    HoverReaction(Option<(String, String)>),
    /// Open the GIF picker, or close it.
    OpenGifs,
    CloseGifs,
    /// The GIF picker's search field, after a pause in typing.
    SearchGifs(String),
    /// Show one of the GIF picker's views.
    ShowGifs(GifView),
    /// Search for a trending term from the GIF picker's home.
    SearchGifCategory(String),
    /// The pictures of the GIFs on screen or about to be, with the size to
    /// decode each at, and whether the list is scrolled near its end.
    GifsShown {
        shown: Vec<(String, u32, u32)>,
        near_end: bool,
    },
    /// Send a GIF, by its page, or with `insert` put it in the composer.
    PickGif {
        url: String,
        insert: bool,
    },
    /// Add a GIF to the favourites, by its page, or take it out.
    FavoriteGif(String),
    /// The same for a message's GIF, by item and attachment.
    FavoriteMessageGif {
        item: String,
        index: usize,
    },
    /// Load the favourite GIFs, if they haven't, as a star is about to be
    /// used.
    LoadFavoriteGifs,
    /// Open the sticker picker, or close it.
    OpenStickers,
    CloseStickers,
    /// The pictures of the picker's tiles in sight, by their addresses.
    StickersShown(Vec<String>),
    /// The sticker picker's search field: the stickers whose names hold it.
    SearchStickers(String),
    /// Send a sticker, by its id, as a message of its own.
    PickSticker(String),
    /// Star an emoji among the Discord account's favourites, or let it go, by
    /// the name Discord's settings keep it by: a custom emoji's id, or a
    /// Unicode emoji's Discord name.
    FavoriteEmoji(String),
    /// Pictures the picker draws that are not on screen, by address, which it
    /// shows once they come.
    WantedPictures(Vec<String>),
    /// Keep a sticker among the favorites, or let it go, by its id.
    FavoriteSticker(String),
    /// Open a message's Reactions window, by item, on the reaction `key`,
    /// or the one most reacted with.
    ShowReactions {
        item: String,
        key: Option<String>,
    },
    CloseReactions,
    /// Show who reacted with another of the window's reactions.
    ShowReactors(String),
    /// Load the window's next page of people.
    MoreReactors,
    /// Remove someone's reaction in the window, by user id: this
    /// account's, or as a moderator anyone's.
    RemoveReactor(String),
    /// Show the open Discord channel's list of its threads, or close it.
    ShowThreads(bool),
    /// Search the list's threads by name; an empty query shows the list.
    SearchThreads(String),
    /// Load the list's next page of archived threads.
    MoreThreads,
    /// Search the forum's posts by title; an empty query shows them all.
    SearchPosts(String),
    /// Toggle a tag filter on the forum on screen.
    ToggleForumTag(String),
    /// Clear all active tag filters on the forum on screen.
    ClearForumTags,
    /// Sort the forum on screen by when its posts were made (`true`) or by
    /// their latest message (`false`).
    SetForumSort(bool),
    /// Switch the forum on screen between gallery grid (`true`) and list (`false`).
    SetForumGallery(bool),
    /// The forum's list of posts scrolled near its end: load more of them.
    MorePosts,
    /// Open the form for a post in the forum on screen.
    NewPost,
    /// Write the form's title or message.
    WriteNewPost {
        title: Option<String>,
        body: Option<String>,
    },
    /// Give the post a tag, by id, or take it away.
    TogglePostTag(String),
    /// Make the post the form describes.
    CreatePost,
    /// Close the form, asking first if something was written; close it
    /// anyway; or go back to it.
    CloseNewPost,
    LeaveNewPost,
    StayInNewPost,
    /// Open the "New Thread" form beside the open channel: from a message,
    /// by item, or from none.
    NewThread {
        message: Option<String>,
        from: ThreadFrom,
    },
    /// Write the form's name or first message, or choose a private thread.
    WriteNewThread {
        name: Option<String>,
        body: Option<String>,
    },
    SetThreadPrivate(bool),
    /// Add files to the form's first message, take the one at this index
    /// out, or mark it as a spoiler or not.
    StageFirst(Vec<PathBuf>),
    UnstageFirst(usize),
    ToggleFirstSpoiler(usize),
    /// Start the thread the form describes.
    CreateThread,
    /// Close the form, asking first if something was written; close it
    /// anyway; or go back to it.
    CloseNewThread,
    LeaveNewThread,
    StayInNewThread,
    /// Search the selected DM's messages, or a server channel's server;
    /// an empty query ends the search.
    Search(String),
    /// Show this page of the search's results, from 0.
    SearchPage(u32),
    /// Search again in this order, from the first page.
    SearchSort(chat::SearchSort),
    /// Show the results from people this account blocked or ignores, or
    /// hide them again.
    ShowHiddenResults(bool),
    /// Open the picker that adds friends to the selected DM, look among
    /// them, choose a friend or unchoose them, add those chosen, or close it.
    OpenAddPeople,
    AddPeopleQuery(String),
    ChoosePerson(String),
    AddPeople,
    CloseAddPeople,
    /// Open Edit Group for a Discord group DM, by room id, change its
    /// fields, or save. Closing it with changes unsaved asks first, then
    /// discards them or goes back to editing.
    OpenGroupEdit(String),
    GroupEditName(String),
    GroupEditIcon(Option<std::path::PathBuf>),
    SaveGroupEdit,
    CloseGroupEdit,
    DiscardGroupEdit,
    KeepEditingGroup,
    /// Mute a Discord DM, or unmute it.
    MuteDm {
        room: String,
        muting: chat::Muting,
    },
    /// Change this account's notification settings for a Discord server, by
    /// its server id, or for a channel or category in it, by its room id.
    ChangeNotifications {
        place: String,
        change: chat::NotificationChange,
    },
    /// Pin a Discord server's channel, by its room id, to the top of its
    /// channel list, or unpin it with `pinned` false.
    PinChannel {
        room: String,
        pinned: bool,
    },
    /// Move a Discord server's channel or category, by its room id, where
    /// dropping it in the channel list lands it; see
    /// [`Application::landing`].
    MoveChannel {
        room: String,
        landing: Landing,
    },
    /// Answer whether a channel dragged into a category takes its
    /// permissions: with `Some(sync)` it moves, and with none it stays.
    AnswerMoveSync(Option<bool>),
    /// Add a Discord server's channel or category, by its room id, to the
    /// channel list that shows only those this account follows, or remove
    /// it with `follow` false.
    FollowChannel {
        room: String,
        follow: bool,
    },
    /// Show every channel of a Discord server, by its server id, or with
    /// `show` false only those this account follows.
    ShowAllChannels {
        server: String,
        show: bool,
    },
    /// Join a Discord thread, by its room id, or leave it with `join` false,
    /// from the menu Discord's client names `location`.
    JoinThread {
        room: String,
        join: bool,
        location: &'static str,
    },
    /// Open the invite dialog of a Discord server, by its server id, or of
    /// a channel, by its room id, which makes a link at once; make another
    /// that lasts `max_age` seconds, 0 for good, and works `max_uses`
    /// times, 0 for any number; or close it.
    OpenInvite(String),
    MakeInvite {
        max_age: u32,
        max_uses: u32,
    },
    CloseInvite,
    /// Send a Discord user an invite to a server, by its server id, from
    /// their menu's Invite to server submenu.
    InviteToServer {
        user: String,
        server: String,
    },
    /// Open Join a Server; look up the invite in what was typed or pasted
    /// into it; open it for a clicked invite link, by its code; join by
    /// the invite it shows, or open the server for a member; open the
    /// captcha Discord asked for again; or close it.
    OpenJoinServer,
    /// Open Create a Server, edit its name/icon, create it, or close it.
    OpenCreateServer,
    CreateServerName(String),
    CreateServerIcon(Option<PathBuf>),
    CreateServer,
    CloseCreateServer,
    FindInvite(String),
    EditInvite(String),
    OpenInviteLink(String),
    /// Resolve a Discord invite code seen in a message for its inline card.
    ResolveInlineInvite(String),
    /// Click Join / Joined on an inline invite card in a message.
    AcceptInlineInvite(String),
    JoinServer,
    OpenJoinCaptcha,
    CloseJoin,
    /// Open a clicked authorization link, by its query; pick the
    /// server it installs to, by its Discord id; authorize it; or
    /// close its dialog.
    OpenOAuthLink(String),
    ChooseOAuthGuild(String),
    AuthorizeOAuth,
    CloseOAuth,
    /// Open a clicked scheduled-event link, by its server and event
    /// ids; mark this account interested in the event it shows, or no
    /// longer interested; or close its dialog.
    OpenEventLink {
        guild: String,
        event: String,
    },
    ToggleEventInterest,
    CloseEvent,
    /// Open a clicked gift link, by its code; redeem the gift it
    /// shows, when asked; open it in the browser, for a gift only Discord
    /// can redeem; or close its dialog.
    OpenGiftLink(String),
    RedeemGift,
    OpenGiftInBrowser,
    CloseGift,
    /// Open the dialog that makes a channel of this kind, from a Discord
    /// server's menu, by its server id, or one like a channel in its
    /// category, from the channel's menu, by its room id.
    NewChannel {
        place: String,
        kind: chat::ChannelKind,
    },
    /// Open a Discord channel's or category's dialog from its menu, which
    /// copies or deletes it; carry it out with what was written, making one
    /// of `kind` where the dialog chooses; or close it.
    AskChannel(ChannelAsk),
    /// Open a Discord channel's or category's settings, by its room id;
    /// what they were given.
    OpenChannelSettings(String),
    ChannelSettings(ChannelInput),
    SaveChannel {
        kind: chat::ChannelKind,
        settings: chat::ChannelSettings,
    },
    CloseChannelDialog,
    /// Ask before leaving a Discord server, by its server id, or a group
    /// DM, by its room id; tick or untick leaving the group without telling
    /// its other members; leave the one asked about; or stay.
    AskLeaveServer(String),
    AskLeaveGroup(String),
    ToggleSilentLeave,
    Leave,
    CloseLeave,
    /// Open a Discord server's privacy settings dialog, save updated switches,
    /// or close it.
    OpenServerPrivacy(String),
    SetServerPrivacy(chat::ServerPrivacy),
    CloseServerPrivacy,
    /// Open the editor of this account's main Discord profile, or of its
    /// profile in a Discord server, by its server id or one of its
    /// channels' room ids; change a text in it; read a picture chosen for
    /// its avatar or banner; go back to the fallback's; save what changed;
    /// open Discord's Nitro page, which some fields take; or close it.
    EditProfile,
    /// The same in Settings' Profiles, on its Main Profile tab: the page
    /// keeps what's written when a save has nothing to save.
    EditProfileInSettings,
    EditServerProfile(String),
    WriteProfile {
        field: ProfileText,
        text: String,
    },
    PickProfilePicture {
        kind: chat::ProfilePicture,
        path: PathBuf,
    },
    ResetProfilePicture(chat::ProfilePicture),
    /// Undo every change in the profile editor, as its bar's Reset does.
    UndoProfileEdits,
    SaveProfile,
    /// Change this account's Discord username, confirmed with its current password.
    ChangeUsername {
        username: String,
        password: String,
    },
    /// Clear any error shown from a previous username change attempt.
    ClearUsernameError,
    UnlockNitro,
    CloseProfileEditor,
    /// Open a Discord server's settings, by its server id or one of its
    /// channels' room ids; go to another page; change a text of the page,
    /// read a picture chosen for the server or remove one; undo or save
    /// what changed, as the bar's Reset and Save Changes do; or close
    /// them. Leaving a page with unsaved changes shakes the bar instead.
    OpenServerSettings(String),
    ServerSettingsSection(chat::SettingsSection),
    WriteServerSetting {
        field: SettingsText,
        text: String,
    },
    ToggleServerSetting(SettingsToggle),
    ChooseServerSetting(SettingsChoice),
    PickServerPicture {
        kind: chat::ServerPicture,
        path: PathBuf,
    },
    RemoveServerPicture(chat::ServerPicture),
    UndoServerSettings,
    SaveServerSettings,
    CloseServerSettings,
    /// Something done on Roles in a server's settings.
    Roles(RoleInput),
    /// Something done on Emoji in a server's settings.
    Emoji(EmojiInput),
    /// Something done on Stickers in a server's settings.
    Stickers(StickerInput),
    /// Something done on Soundboard in a server's settings.
    Soundboard(SoundInput),
    /// Something done on Integrations or Server Template in a server's settings.
    ServerExtra(ServerExtraInput),
    /// Something done on Members in a server's settings.
    Members(MemberInput),
    /// Something done in Delete Server's or Transfer Ownership's dialog.
    Ownership(OwnershipInput),
    /// Something done on Invites in a server's settings.
    Invites(InviteInput),
    /// Something done on Bans in a server's settings.
    Bans(BanInput),
    /// Something done on Audit Log in a server's settings.
    AuditLog(AuditInput),
    /// Answer the two-factor prompt: use another method, or with none
    /// list them; write the code; have Discord text it again; confirm; or
    /// cancel, which fails the request waiting on it.
    ChooseMfa(Option<chat::MfaMethod>),
    WriteMfa(String),
    ResendMfa,
    ConfirmMfa,
    CancelMfa,
    /// Change how the Discord account stands with someone, from `location`
    /// in Discord's client, such as "ContextMenu". Unfriending and blocking
    /// ask first, through [`Action::AskPerson`].
    ChangeRelationship {
        user: String,
        change: chat::RelationshipChange,
        location: &'static str,
    },
    /// Open a dialog about a Discord user, from their DM's menu or
    /// `location` in Discord's client; carry out what it asks for, with the
    /// note or nickname written; or close it.
    AskPerson {
        user: String,
        ask: PersonAsk,
        location: &'static str,
    },
    AnswerPerson(String),
    /// Take someone out of the open Discord group DM this account owns, at
    /// once, as Discord's Remove From Group does.
    RemoveFromGroup(String),
    /// Save this account's note on a Discord user, as the full profile's
    /// note field does; empty removes it.
    SaveNote {
        user: String,
        note: String,
    },
    ClosePersonDialog,
    // A server member's menu; see `members.rs`.
    /// Put a mention of someone in the open channel's composer.
    MentionPerson(String),
    /// Open the DM with someone and start its call, starting the DM first
    /// with a friend Yapfast has none with.
    CallPerson(String),
    /// Open a dialog about a member of a Discord server, by its server id
    /// or one of its channels' room ids, when this account may. With
    /// [`PersonAsk::ServerNickname`] and this account's own id it changes
    /// its own nickname there.
    AskMember {
        place: String,
        user: String,
        ask: PersonAsk,
    },
    /// Choose a timeout's length or how much a ban deletes, by its index in
    /// [`TIMEOUT_TIMES`] or [`BAN_HISTORY`].
    ChoosePersonOption(usize),
    /// Give a member a role or take it away, or end their timeout, when this
    /// account may; the rest of [`chat::MemberChange`] goes through
    /// [`Action::AskMember`].
    ChangeMember {
        place: String,
        user: String,
        change: chat::MemberChange,
    },
    /// Open the dialog that adds a friend by Discord username, send the
    /// request, or close it.
    OpenAddFriend,
    AddFriend(String),
    CloseAddFriend,
    /// Link a Discord account by QR code, or start again with a new code;
    /// link one with a pasted token; open the captcha Discord asked for
    /// again; with no keyring running on Linux, keep the logins in a file
    /// from now on and link again (with the token, if one was pasted), or
    /// open the guide to setting a keyring up; stop linking; or forget the
    /// linked account on this device.
    LinkDiscord,
    LinkDiscordToken(String),
    OpenDiscordCaptcha,
    KeepDiscordLoginInFile(Option<String>),
    OpenKeyringGuide,
    CancelDiscordLink,
    UnlinkDiscord,
    /// Open Manage Accounts, or close it. Closing it stops linking too.
    OpenManageAccounts,
    CloseManageAccounts,
    /// Open one account's "more" menu in Manage Accounts, or close the one
    /// open with an empty id.
    OpenAccountMenu(String),
    /// Make this Discord account, by id, the active one.
    SwitchDiscordAccount(String),
    /// Log this Discord account, by id, out on this device.
    LogOutDiscordAccount(String),
    /// Open the custom status dialog, set the status, clear it, or close it.
    /// The emoji is a Unicode one or a custom one's `:name:`, which needs Nitro.
    OpenStatusEditor,
    SetCustomStatus {
        emoji: Option<String>,
        text: String,
        clear_after: ClearAfter,
    },
    ClearCustomStatus,
    CloseStatusEditor,
    /// Set the Discord status: `online`, `idle`, `dnd` or `invisible`.
    SetStatus(AccountPresence),
    /// Drops a Discord server or folder in the rail.
    FileServer {
        server: String,
        target: String,
        before: Option<bool>,
    },
    /// Share the game the Discord account plays, or stop.
    ShowGame(bool),
    /// Set how loud the Discord account's soundboard plays, on its slider
    /// from 0 to 100.
    SoundboardVolume(f32),
    /// List the sounds the Discord account may join calls with.
    LoadSoundCatalog,
    /// Set the Discord account's join sound for `server`, or for every
    /// server, to the sound with this id, or take it away.
    SetJoinSound {
        server: Option<String>,
        sound: Option<String>,
    },
    /// Nobody has used Yapfast since then, in Unix milliseconds, or someone is
    /// using it again; and whether that may show Discord idle.
    Inactive {
        since: Option<u64>,
        show_idle: bool,
    },
    ConfirmVoiceSwitch,
    CancelVoiceSwitch,
    /// Someone in a voice channel was clicked in the channel list, by
    /// user id: watch their stream, joining the call first, which asks if
    /// it isn't joined yet; or, with only a camera on, show the call.
    ShowVoicePerson {
        room: String,
        user: String,
    },
    DismissVoiceError,
    Voice(voice::Command),
    /// Watch someone's stream beside those watched already, by their id,
    /// as Shift and a click on their tile, or its Start watching multiple
    /// streams, do in Discord's client. `Voice(Command::Watch)` watches it
    /// in place of the one watched, as a plain click does.
    WatchAlongside(String),
    /// Turn the microphone on as a call connects, as a preference asks; quietly,
    /// since joining already made a sound.
    UnmuteOnJoin,
    /// Deafen as a call connects, as a preference asks; quietly too.
    /// `unmuted` is the preference to join unmuted, which undeafening
    /// then follows.
    DeafenOnJoin {
        unmuted: bool,
    },
    /// List Discord channels this account can't see, locked.
    ShowHiddenChannels(bool),
    /// Whether new replies notify the person they reply to.
    ReplyPing(bool),
    /// Switch whether the reply being written notifies its author: in the
    /// thread beside's composer, or the selected room's.
    ToggleReplyPing {
        aside: bool,
    },
    /// Take tracking parameters out of links in sent messages.
    StripTracking(bool),
    /// Turns nameplates off, or on again.
    HideNameplates(bool),
    /// Leave out messages from people this account blocked, rather than
    /// collapsing them.
    HideBlocked(bool),
    /// Whether a call from someone's menu starts without asking first.
    SkipCallPrompt(bool),
    /// The window gained or lost focus.
    WindowFocused(bool),
    /// Hides or shows the cards in the member list's Activity panel.
    ActivityCardsHidden(bool),
    /// A tab of the full profile opened.
    OpenProfileTab(ProfileTab),
    /// One of someone's Rich Presence buttons clicked: its address opens
    /// after the question a link to outside asks. As Discord's client finds
    /// it: in the presence's own metadata, else in what Discord gave for the
    /// person's activity, else asked of Discord.
    OpenActivityButton(ActivityButtonPress),
    /// The account's card opened: ask for its own profile, which it draws from.
    LoadOwnProfile,
    /// Pick the server whose tag to wear in the profile editor; empty for none.
    ChooseServerTag(String),
    /// Set the name style from its window; colours are hex, joined by commas.
    ChooseNameStyle {
        font: u8,
        effect: u8,
        colours: String,
    },
    /// The profile editor's wishlist tab opened.
    OpenWishlist,
    /// Which cosmetics show, from Settings → Appearance → Profiles. What's
    /// shown loses what's turned off at once; what's turned on shows as its
    /// pictures arrive, and a profile's effect once the profile is fetched
    /// again.
    SetCosmetics(Cosmetics),
    /// Mark Discord channels read on Discord when reading them in Yapfast.
    SyncDiscordReads(bool),
    /// Accept the selected Discord message request, or ignore it.
    AnswerRequest(bool),
    /// Show the profile of a member of the selected room, as a card beside
    /// the member list or large.
    ShowProfile {
        user: String,
        large: bool,
    },
    /// Ask Discord what a server's card shows, for the card an emoji of it
    /// opens: how many of its members are online, and whether Discover lists
    /// it. Nothing is asked twice for the same server.
    PreviewServer(String),
    /// A server tag's card opened, by the id of the server the tag is from:
    /// ask Discord for the server's profile, which it gives again from what
    /// it fetched in the last few minutes.
    OpenServerTag(String),
    /// Show the profile of the other person in a one-to-one DM, large.
    ShowDmProfile(String),
    /// Show the profile of a friend a profile lists as mutual, by Discord
    /// user id: as a card, or large.
    ShowFriendProfile {
        user: String,
        large: bool,
    },
    /// Show the open profile card large.
    EnlargeProfile,
    CloseProfile,
    /// Show the members of a role mentioned in a message, or stop.
    ShowRole(String),
    CloseRole,
}

/// A Rich Presence button clicked on someone's activity card: whose it is,
/// the activity's session and application, by which Discord gives its
/// buttons' addresses, which button, whether the presence carried metadata
/// (which Discord's client then reads the address from rather than asking),
/// and the address it gave.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ActivityButtonPress {
    pub user: String,
    pub session: Option<String>,
    pub application: Option<String>,
    pub index: usize,
    pub metadata: bool,
    pub url: Option<String>,
}

/// An adapter executes these effects with the shared backend, then applies its events.
pub enum Effect {
    Start(chat::Start),
    Backend(Command),
    /// Notify the person of a new message, if they aren't looking at Yapfast.
    Notify(chat::Alert),
    /// Play one of Yapfast's sounds, as the person set them.
    Sound(crate::sounds::Sound),
    /// List the system's audio devices for the preview, then report them
    /// through [`Application::preview_devices`].
    ListDevices,
    /// Link a Discord account by QR code, with `crate::discord_link::run`,
    /// reporting through `Application::linking`; this replaces any linking
    /// under way. The same with a pasted token. Stop linking.
    LinkDiscord,
    LinkDiscordToken(String),
    StopDiscordLink,
    /// Keep the Discord logins in a file only the person's user reads from
    /// now on, with `crate::discord_link::keep_login_in_file`, before the
    /// link that follows.
    KeepDiscordLoginInFile,
    /// Open this web page in the browser.
    OpenPage(String),
    /// Ask before opening this address outside Yapfast, as a masked link
    /// does: a Rich Presence button's, which Discord's client opens as
    /// untrusted.
    AskToOpen(String),
    /// Put this picture, a file as it was downloaded, on the clipboard.
    CopyPicture(Vec<u8>),
    /// Film for a preview call with the camera with this id, or the first,
    /// into this feed; or stop filming.
    PreviewCamera(Option<(Option<String>, crate::picture::Feed)>),
}

/// A timeline as the app state holds it, sharing its messages.
type TimelineArc = Arc<Vec<Arc<ChatMessage>>>;

/// The Discord account's emoji, as the picker lists them: custom emoji's ids
/// and Unicode emoji's Discord names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiscordEmojiLists {
    /// In the order the account favourited them.
    pub favorites: Vec<String>,
    /// Those it uses in messages and those it reacts with, as its clients rank
    /// them when they came, the most used lately first.
    pub frequent: Vec<String>,
    pub reactions: Vec<String>,
}

#[derive(Default)]
struct DiscordComposers {
    drafts: HashMap<String, String>,
    replies: HashMap<String, Compose>,
    files: HashMap<String, Vec<chat::Staged>>,
}

#[derive(Default)]
pub struct Application {
    /// Drafts and attachments of Discord accounts other than the active one.
    discord_composers: HashMap<String, DiscordComposers>,
    pub state: AppState,
    feed_asks: activity_panel::FeedAsks,
    /// The lists from Matrix; `state` shows them with Discord's.
    matrix_rooms: Vec<Arc<ChatRoom>>,
    matrix_servers: Vec<Arc<ChatServer>>,
    /// The lists from Fluxer, one set per account that answered: each room and
    /// server names its own account, so two on one instance stay apart.
    #[cfg(feature = "fluxer")]
    fluxer_rooms: Vec<Arc<ChatRoom>>,
    #[cfg(feature = "fluxer")]
    fluxer_servers: Vec<Arc<ChatServer>>,
    /// Where each account's instance serves media, which its history carries:
    /// a message that arrives later asks for its files by the same route.
    #[cfg(feature = "fluxer")]
    fluxer_media: std::collections::HashMap<crate::fluxer::AccountId, String>,
    /// Each Fluxer account's own user id, which tells its messages apart.
    #[cfg(feature = "fluxer")]
    fluxer_users: std::collections::HashMap<crate::fluxer::AccountId, String>,
    /// A Fluxer server just joined from Discover, which opens once its
    /// account's rooms list it.
    #[cfg(feature = "fluxer")]
    fluxer_joining: Option<String>,
    #[cfg(feature = "discord")]
    discord: Option<Arc<yapfast_discord::service::Snapshot>>,
    /// Discord's lists, made from `discord`.
    #[cfg(feature = "discord")]
    discord_index: discord::Index,
    last_selected: HashMap<Navigation, String>,
    samples: HashMap<String, Vec<Arc<ChatMessage>>>,
    /// How often this device added each reaction.
    reaction_uses: HashMap<String, u32>,
    /// Pictures asked for once; they aren't asked for again.
    requested_pictures: HashSet<String>,
    /// Custom emoji pictures the picker asked for and let go of before they
    /// came: their downloads were called off, and one that comes all the same
    /// isn't kept.
    let_go_emoji: HashSet<String>,
    /// The profile cards' own large pictures in `AppState::pictures`: their
    /// effects', frames' and moving banners'.
    effect_pictures: Vec<String>,
    viewer_request: u64,
    /// Forwards sent, until each conversation they went to answers.
    forwards: Vec<ForwardSent>,
    forward_request: u64,
    /// The selected room's timeline with the blocked messages
    /// [`AppState::hide_blocked`] left out, to show them again.
    /// Kept with the timeline shown from it, so it's used only while that
    /// still shows.
    with_blocked: Option<(TimelineArc, TimelineArc)>,
    /// The timeline whose pictures were asked for, so an unchanged one isn't
    /// gone through again.
    pictured_timeline: Arc<Vec<Arc<ChatMessage>>>,
    visible_messages: Vec<String>,
    /// How many pictures other than custom emoji were kept the last time
    /// those off screen went.
    pictures_kept: usize,
    /// How many of the pictures kept are custom emoji, which stay.
    emoji_pictures: usize,
    /// Custom emoji pictures queued for the disk cache this session. Shared by
    /// startup and the picker, so neither repeats the other's work, and emoji
    /// added by a later snapshot are fetched too.
    #[cfg(feature = "discord")]
    emoji_prefetched: HashSet<String>,
    /// The current emoji list was checked: searches and reflows need not
    /// rebuild every server's emoji just to discover there is nothing new.
    #[cfg(feature = "discord")]
    emoji_cache_current: bool,
    /// The server icons fetched ahead, so each is fetched once.
    #[cfg(feature = "discord")]
    server_icons_prefetched: HashSet<String>,
    /// Names searched for in the selected room, lowercased.
    searched: HashSet<String>,
    /// A conversation to open once it's listed, such as a DM just started.
    pending_open: Option<String>,
    /// A server just joined whose onboarding/verification form should open
    /// once Discord lists it.
    pending_onboarding: Option<String>,
    /// A server just created, to open once Discord lists it.
    pending_server: Option<String>,
    /// Servers whose onboarding screen the user dismissed this session so it
    /// does not re-open automatically on every click (the banner stays).
    dismissed_onboarding: HashSet<String>,
    /// A message to jump to once its conversation (`pending_open`) is listed.
    pending_jump: Option<(String, String)>,
    /// A thread to show beside the selected channel once it's listed.
    pending_aside: Option<String>,
    /// A thread just started, whose first message, its draft, goes once
    /// it shows beside its channel.
    first_message: Option<String>,
    /// The items in or near the thread beside's view, as last reported.
    aside_visible: Vec<String>,
    /// The newest side-thread message confirmed visible by the viewport.
    aside_latest_visible: Option<String>,
    /// The thread beside's timeline as its pictures were last asked for.
    pictured_aside: Arc<Vec<Arc<ChatMessage>>>,
    /// [`AppState::list_changes`], the navigation and the selected room
    /// when the pictures of the rooms in scope were last asked for: those
    /// rooms are the same until one of them changes.
    pictured_rooms: Option<(u64, Navigation, Option<String>)>,
    /// A DM with a friend is starting, to open once it has.
    starting_dm: bool,
    /// Its call starts once it opens, as [`Action::CallPerson`] asks.
    pending_call: bool,
    /// What [`Action::MessageFromProfile`] sends once its DM opens.
    pending_message: Option<PendingMessage>,
    /// The composer text of the message being sent, which `Event::SendResult` clears
    /// once sent; the backend has it with its mentions in the network's form.
    sent_draft: Option<String>,
    /// The files sent with it, which leave the composer once sent.
    sent_files: Vec<PathBuf>,
    /// The message [`Action::Jump`] or [`Action::JumpToUnread`] brings into
    /// view once the timeline has it.
    seeking: Option<Seeking>,
    /// The messages around one were asked for. Until they come, the
    /// selected room's timelines are of what showed before, and are left.
    focusing: bool,
    /// The last message read in the selected room when it was opened, while
    /// the first message after it is still to be found, and whether the
    /// messages around it were asked for.
    read_marker: Option<(String, bool)>,
    /// What shows is what was kept, with the newest page on its way, so the
    /// "New" divider isn't placed yet: see [`chat::Direction::Kept`].
    divider_waits: bool,
    /// The Discord channel or thread on screen that Mark Unread marked
    /// unread: it isn't read again until it's left, as in Discord's client.
    held_unread: Option<String>,
    /// [`AppState::seen`] is still to be checked against the selected room's
    /// timeline, once it comes.
    placing_seen: bool,
    /// Discord channels shown lately, newest last: their timeline and
    /// member list as they were left, shown again at once on going back
    /// while the backend sends them afresh.
    shown: Vec<Shown>,
    /// The addresses Discord gave for people's activities' Rich Presence
    /// buttons, for this account.
    activity_links: profiles::ActivityLinks,
}

/// A message to someone, held until their DM is open and ready to send.
struct PendingMessage {
    user: String,
    text: String,
    /// Their DM showed; the message is dropped if something else shows
    /// before it sends.
    shown: bool,
}

struct Seeking {
    item: String,
    /// Bring it in view as the first unread message, without highlighting it.
    unread: bool,
}

struct Shown {
    room: String,
    messages: Arc<Vec<Arc<ChatMessage>>>,
    members: Option<Result<Arc<Vec<ChatMember>>, &'static str>>,
    member_rows: Option<Arc<MemberRows>>,
}

/// Discord channels whose last view is kept, as many as the Discord side
/// keeps loaded.
const SHOWN: usize = discord::KEPT_CHANNELS;
/// DM pictures downloaded for the list. An account can have hundreds of
/// DMs, and the ones further down keep their initials.
const LISTED_PICTURES: usize = 150;
/// Server icons and avatars kept beyond those on screen. One is 64 KB
/// decoded, and the window keeps a copy of each it shows. The rail, the DMs
/// listed, a member list and a timeline show a few hundred at most.
const KEPT_PICTURES: usize = 400;
/// Timeline rows either side of those on screen whose avatars stay when
/// pictures go.
const PICTURED_AROUND: usize = 30;

/// Where the messages on screen are in `timeline`: from the first to the
/// last of `visible`, the items the timeline said show; none before it said,
/// or once they've gone.
fn visible_range(
    timeline: &[Arc<ChatMessage>],
    visible: &[String],
) -> Option<std::ops::RangeInclusive<usize>> {
    let (first, last) = visible.first().zip(visible.last())?;
    let first = timeline.iter().position(|message| &message.item == first)?;
    let last = timeline.iter().position(|message| &message.item == last)?;
    (first <= last).then_some(first..=last)
}

/// The server icons and avatars on screen: the rail, the first DMs listed,
/// the people in the listed voice channels, the call, `timeline` and the
/// member list, profiles and people to start a DM with, with the server tags
/// and role icons by their names. Without `list_avatars`, it leaves out
/// those the UI's virtualized rows ask for; without `rooms`, the people in
/// the rooms in scope, which take going through every room.
fn pictures_on_screen<'a>(
    state: &'a AppState,
    timeline: &'a [Arc<ChatMessage>],
    list_avatars: bool,
    rooms: bool,
) -> impl Iterator<Item = &'a str> {
    let cosmetics = state.cosmetics;
    state
        .servers
        .iter()
        .filter(move |_| list_avatars)
        .filter_map(|server| server.icon.as_deref())
        .chain(state.account_avatar.as_deref())
        // The accounts the switcher lists.
        .chain(
            state
                .discord_accounts
                .iter()
                .filter_map(|account| account.avatar.as_deref()),
        )
        .chain(cosmetics.decoration(state.account_decoration.as_deref()))
        .chain(
            state
                .account_profile
                .iter()
                .filter_map(move |profile| cosmetics.background(profile.banner.as_deref())),
        )
        .chain(
            state
                .account_nameplate
                .as_ref()
                .filter(|_| !state.hide_nameplates)
                .map(|plate| &*plate.picture),
        )
        .chain(
            list_avatars
                .then(|| state.scoped_rooms())
                .into_iter()
                .flatten()
                .flat_map(move |room| {
                    let group = room.group_avatars.as_ref();
                    [
                        room.avatar.as_deref(),
                        group.map(|pair| pair[0].avatar.as_str()),
                        group.map(|pair| pair[1].avatar.as_str()),
                        cosmetics.decoration(room.decoration.as_deref()),
                        tag_badge(cosmetics, &room.tag),
                    ]
                })
                .flatten()
                .take(LISTED_PICTURES),
        )
        .chain(state.selected_room().into_iter().flat_map(|room| {
            room.avatar.as_deref().into_iter().chain(
                room.group_avatars
                    .iter()
                    .flatten()
                    .map(|member| member.avatar.as_str()),
            )
        }))
        // A DM's row shows its nameplate only selected or under the pointer.
        .chain(
            state
                .selected_room()
                .filter(|_| !state.hide_nameplates)
                .and_then(|room| room.nameplate.as_ref())
                .map(|plate| &*plate.picture),
        )
        .chain(
            state
                .friend_requests
                .iter()
                .filter(move |_| list_avatars)
                .filter(|_| state.navigation == Navigation::DirectMessages)
                .filter_map(|request| request.avatar.as_deref()),
        )
        .chain(
            state
                .friends
                .iter()
                .filter(move |_| list_avatars)
                .filter(|_| state.dm_screen == Some(DmScreen::Friends))
                .flat_map(move |friend| {
                    [
                        friend.avatar.as_deref(),
                        cosmetics.decoration(friend.decoration.as_deref()),
                    ]
                })
                .flatten(),
        )
        .chain(state.server_settings.iter().flat_map(|settings| {
            let (first, second) = match &settings.page {
                Some(server_settings::Page::Profile(page)) => (page.original.icon.as_deref(), None),
                Some(server_settings::Page::BoostPerks(page)) => (
                    page.original.banner.as_deref(),
                    page.original.splash.as_deref(),
                ),
                Some(
                    server_settings::Page::Engagement(_)
                    | server_settings::Page::Emoji(_)
                    | server_settings::Page::Stickers(_)
                    | server_settings::Page::Soundboard(_)
                    | server_settings::Page::Members(_)
                    | server_settings::Page::Roles(_)
                    | server_settings::Page::Invites(_)
                    | server_settings::Page::Safety(_)
                    | server_settings::Page::AuditLog(_)
                    | server_settings::Page::Bans(_)
                    | server_settings::Page::Integrations(_)
                    | server_settings::Page::Template(_),
                )
                | None => (None, None),
            };
            // The page of Bans shown.
            let banned = match &settings.page {
                Some(server_settings::Page::Bans(page)) => page.on_page(),
                _ => vec![],
            }
            .into_iter()
            .map(|ban| ban.user.avatar.as_str());
            // The page of Members shown, and Invites' inviters.
            let listed = match &settings.page {
                Some(server_settings::Page::Members(page)) => page.on_page(),
                _ => &[],
            }
            .iter()
            .map(|member| member.person.avatar.as_str());
            let inviters = match &settings.page {
                Some(server_settings::Page::Invites(page)) => page.invites.as_slice(),
                _ => &[],
            }
            .iter()
            .filter_map(|invite| invite.inviter.as_ref())
            .map(|inviter| inviter.avatar.as_str());
            // Audit Log's moderators, beside its rows and in its user
            // filter.
            let logged = match &settings.page {
                Some(server_settings::Page::AuditLog(page)) => Some(page),
                _ => None,
            };
            let moderators = logged
                .into_iter()
                .flat_map(|page| page.actors.iter().map(|(_, user)| user.avatar.as_str()))
                .filter(|avatar| !avatar.is_empty());
            // Emoji and their uploaders; stickers and theirs.
            let emojis = match &settings.page {
                Some(server_settings::Page::Emoji(page)) => page.emojis.as_slice(),
                _ => &[],
            }
            .iter()
            .flat_map(|emoji| {
                let uploader = emoji.user.as_ref().map(|user| user.avatar.as_str());
                [Some(emoji.picture.as_str()), uploader]
            })
            .flatten()
            .filter(|url| !url.is_empty());
            let stickers = match &settings.page {
                Some(server_settings::Page::Stickers(page)) => page.stickers.as_slice(),
                _ => &[],
            }
            .iter()
            .flat_map(|sticker| {
                let uploader = sticker.user.as_ref().map(|user| user.avatar.as_str());
                [sticker.picture.as_deref(), uploader]
            })
            .flatten()
            .filter(|url| !url.is_empty());
            // Roles' icons, the open role's members and Add Members' finds.
            let roles = match &settings.page {
                Some(server_settings::Page::Roles(page)) => Some(page),
                _ => None,
            };
            let icons = roles
                .into_iter()
                .flat_map(|page| page.original.roles.iter())
                .filter_map(|role| role.icon.as_deref());
            let members = roles
                .into_iter()
                .flat_map(|page| page.shown_members())
                .map(|member| member.avatar.as_str());
            let found = roles
                .into_iter()
                .flat_map(|page| page.adding.iter())
                .flat_map(|adding| adding.found.iter().chain(&adding.chosen))
                .map(|member| member.avatar.as_str());
            first
                .into_iter()
                .chain(second)
                .chain(icons)
                .chain(emojis)
                .chain(stickers)
                .chain(members)
                .chain(found)
                .chain(banned)
                .chain(listed)
                .chain(inviters)
                .chain(moderators)
        }))
        .chain(state.profile_editor.iter().flat_map(move |editor| {
            // The profile's pictures and its fallback's, which show where
            // the profile's are reset.
            editor.profile.iter().flat_map(move |profile| {
                [&profile.avatar, &profile.fallback.avatar]
                    .into_iter()
                    .chain(cosmetics.background(Some(&profile.banner)))
                    .chain(cosmetics.background(Some(&profile.fallback.banner)))
                    .filter_map(Option::as_deref)
            })
        }))
        .chain(
            state
                .profile
                .iter()
                .chain(&state.panel_profile)
                .flat_map(move |view| {
                    let profile = &view.profile;
                    let effect = cosmetics.effect(profile.effect.as_deref()).and_then(|sku| {
                        state
                            .profile_effects
                            .iter()
                            .find(|effect| effect.sku == sku)
                    });
                    [&profile.avatar]
                        .into_iter()
                        .chain(cosmetics.background(Some(&profile.banner)))
                        .chain(
                            profile
                                .servers
                                .iter()
                                .flat_map(|server| [&server.icon, &server.banner]),
                        )
                        .chain(profile.friends.iter().map(|friend| &friend.avatar))
                        .filter_map(Option::as_deref)
                        .chain(cosmetics.decoration(profile.decoration.as_deref()))
                        .chain(tag_badge(cosmetics, &profile.tag))
                        .chain(
                            cosmetics
                                .frame(Some(&profile.frame))
                                .into_iter()
                                .flat_map(|frame| frame.iter().map(|layer| layer.src.as_str())),
                        )
                        .chain(profile.bio_emoji.iter().map(|emoji| emoji.picture.as_str()))
                        // Its layers are asked for when it first plays.
                        .chain(effect.into_iter().flat_map(move |effect| {
                            effect.still.as_deref().into_iter().chain(
                                effect
                                    .layers
                                    .iter()
                                    .filter(move |_| list_avatars)
                                    .map(|layer| layer.src.as_str()),
                            )
                        }))
                        .chain(
                            cosmetics
                                .badges(&profile.badges)
                                .into_iter()
                                .flatten()
                                .flat_map(|badge| {
                                    std::iter::once(badge.icon.as_str()).chain(
                                        badge.level.iter().map(|level| level.picture.as_str()),
                                    )
                                }),
                        )
                }),
        )
        .chain(
            rooms
                .then(|| state.scoped_rooms())
                .into_iter()
                .flatten()
                .flat_map(|room| &room.people)
                .filter_map(|person| person.avatar.as_deref()),
        )
        .chain(
            state
                .voice
                .participants
                .iter()
                .filter_map(|person| person.avatar.as_deref()),
        )
        .chain(
            timeline
                .iter()
                .filter(move |_| list_avatars)
                .flat_map(move |message| {
                    let reply = message
                        .reply
                        .as_ref()
                        .and_then(|reply| reply.avatar.as_deref());
                    let used = message
                        .used
                        .as_ref()
                        .and_then(|used| used.avatar.as_deref());
                    message
                        .avatar
                        .as_deref()
                        .into_iter()
                        .chain(cosmetics.decoration(message.decoration.as_deref()))
                        .chain(reply)
                        .chain(used)
                        .chain(tag_badge(cosmetics, &message.tag))
                })
                .chain(
                    timeline.iter().flat_map(|message| {
                        message.all_emoji().map(|emoji| emoji.picture.as_str())
                    }),
                ),
        )
        .chain(
            state
                .members
                .iter()
                .filter(move |_| list_avatars)
                .flatten()
                .flat_map(|members| members.iter())
                .chain(&state.found_members)
                .chain(
                    state
                        .role
                        .iter()
                        .filter(move |_| list_avatars)
                        .flat_map(|role| role.members.iter().flatten()),
                )
                .flat_map(move |member| {
                    [
                        member.avatar.as_deref(),
                        cosmetics.decoration(member.decoration.as_deref()),
                        member
                            .nameplate
                            .as_ref()
                            .filter(|_| !state.hide_nameplates)
                            .map(|plate| &*plate.picture),
                        member.group_icon.as_deref(),
                        member.role_icon.as_deref(),
                        tag_badge(cosmetics, &member.tag),
                    ]
                    .into_iter()
                    .flatten()
                }),
        )
        .chain(
            state
                .new_dm
                .iter()
                .flat_map(NewDm::people)
                .filter_map(|person| person.avatar.as_deref()),
        )
}

/// The address of the picture of a server tag's badge.
fn tag_badge(cosmetics: Cosmetics, tag: &Option<chat::ServerTag>) -> Option<&str> {
    cosmetics.tag(tag.as_ref())?.badge.as_deref()
}

/// Discord's CDN keeps custom emoji under /emojis/.
fn is_custom_emoji(url: &str) -> bool {
    url.contains("/emojis/")
}

/// A closed channel's recent message metadata, ready to show on reopening.
/// Preview ownership stays in the backend's shared byte-bounded cache.
/// Rows without previews stay shared with the timeline.
fn shelved(messages: &[Arc<ChatMessage>]) -> Vec<Arc<ChatMessage>> {
    let mut kept = messages[messages.len().saturating_sub(discord::KEPT_MESSAGES)..].to_vec();
    for message in &mut kept {
        if message
            .attachments
            .iter()
            .any(|file| file.preview.is_some())
        {
            for attachment in &mut Arc::make_mut(message).attachments {
                attachment.preview = None;
            }
        }
    }
    kept
}

impl Application {
    /// Whether the picture at `url` was asked for and hasn't been let go
    /// of: a UI asks only for what this says no to, and what came and went
    /// since is asked for again as it shows.
    pub fn picture_requested(&self, url: &str) -> bool {
        self.requested_pictures.contains(url)
    }

    pub fn dispatch(&mut self, action: Action) -> Vec<Effect> {
        // Scrolling the member list shows nothing new by itself.
        if matches!(action, Action::MemberRowsInView { .. }) {
            return self.dispatch_action(action);
        }
        // A keystroke in the composer shows no picture that wasn't on screen.
        let composing = matches!(
            action,
            Action::SetDraft(_) | Action::SetEditText(_) | Action::MentionQuery(_)
        );
        let mut effects = self.dispatch_action(action);
        effects.extend(self.send_pending_message());
        // A read marker on a Fluxer room names one message, which only the
        // window knows: it is the newest row it is holding, so it is filled in
        // here, where both the room and its rows are.
        #[cfg(feature = "fluxer")]
        self.fluxer_mark_read(&mut effects);
        effects.extend(self.show_panel_profile());
        if !composing {
            effects.extend(self.request_pictures());
        }
        effects
    }

    pub fn apply(&mut self, event: Event) -> Vec<Effect> {
        let mut effects = self.apply_event(event);
        // A DM just started, or a thread asked for, opens once the lists
        // have it.
        if let Some(room) = self
            .pending_open
            .take_if(|room| self.state.rooms.iter().any(|listed| &listed.id == room))
        {
            if let Some((_, item)) = self.pending_jump.take_if(|(target, _)| *target == room) {
                effects.extend(self.jump_in_room(room.clone(), item));
            } else {
                effects.extend(self.dispatch(Action::Open(room.clone())));
            }
            if std::mem::take(&mut self.pending_call) {
                effects.extend(self.dispatch(Action::RequestJoinVoice(room)));
            }
        }
        if let Some(room) = self
            .pending_aside
            .take_if(|room| self.state.rooms.iter().any(|listed| &listed.id == room))
        {
            effects.extend(self.dispatch(Action::OpenAside(room)));
        }
        if let Some(server) = self
            .pending_onboarding
            .take_if(|server| self.state.servers.iter().any(|listed| &listed.id == server))
        {
            effects.extend(self.open_onboarding(server, true));
        } else if let Navigation::Server(server) = self.state.navigation.clone() {
            effects.extend(self.maybe_open_onboarding(&server));
        }
        if let Some(server) = self
            .pending_server
            .take_if(|server| self.state.servers.iter().any(|listed| &listed.id == server))
        {
            effects.extend(self.navigate(Navigation::Server(server)));
        }
        effects.extend(self.send_pending_message());
        effects.extend(self.show_panel_profile());
        effects.extend(self.request_pictures());
        effects
    }

    /// Lets a profile effect's, frame's or moving banner's pictures go with
    /// its card, rather than with the next trim: each is about the size of
    /// the card, as much as a few hundred avatars.
    fn let_go_of_effect_pictures(&mut self) {
        if self.effect_pictures.is_empty() {
            return;
        }
        let state = &self.state;
        let views = || state.profile.iter().chain(&state.panel_profile);
        let mut shown: Vec<&str> = views()
            .filter_map(|view| view.profile.effect.as_deref())
            .filter_map(|sku| {
                state
                    .profile_effects
                    .iter()
                    .find(|effect| effect.sku == sku)
            })
            .flat_map(|effect| effect.pictures())
            .collect();
        shown.extend(
            views().flat_map(|view| view.profile.frame.iter().map(|layer| layer.src.as_str())),
        );
        let banners: Vec<String> = views()
            .filter_map(|view| view.profile.banner.as_deref())
            .filter_map(chat::moving_banner)
            .collect();
        let (kept, gone): (Vec<String>, Vec<String>) = std::mem::take(&mut self.effect_pictures)
            .into_iter()
            .partition(|url| shown.contains(&url.as_str()) || banners.contains(url));
        self.effect_pictures = kept;
        for url in &gone {
            self.state.pictures.remove(url);
            self.requested_pictures.remove(url);
        }
        if !gone.is_empty() {
            self.state.picture_changes += 1;
        }
    }

    /// Asks for the server icons and avatars on screen that weren't asked
    /// for before; see [`pictures_on_screen`]. The timeline, which can hold
    /// thousands of messages, and the rooms in scope, which can be thousands
    /// of channels, are gone through only when they changed: this runs on
    /// every event.
    fn request_pictures(&mut self) -> Option<Effect> {
        self.let_go_of_effect_pictures();
        let state = &self.state;
        let rooms_changed =
            !self
                .pictured_rooms
                .as_ref()
                .is_some_and(|(changes, navigation, selected)| {
                    *changes == state.list_changes
                        && *navigation == state.navigation
                        && *selected == state.selected
                });
        let timeline = if Arc::ptr_eq(&self.pictured_timeline, &state.messages) {
            &[][..]
        } else {
            visible_range(&state.messages, &self.visible_messages)
                .map_or(&[][..], |range| &state.messages[range])
        };
        let mut wanted = Vec::new();
        // Virtualized UI rows request their own avatars; this covers profiles,
        // calls and the custom emoji in nearby messages.
        for url in pictures_on_screen(state, timeline, false, rooms_changed) {
            if !self.requested_pictures.contains(url) {
                self.requested_pictures.insert(url.to_owned());
                self.let_go_emoji.remove(url);
                wanted.push(url.to_owned());
            }
        }
        self.pictured_timeline = self.state.messages.clone();
        if rooms_changed {
            self.pictured_rooms = Some((
                self.state.list_changes,
                self.state.navigation.clone(),
                self.state.selected.clone(),
            ));
        }
        // The thread beside is short, and shows its custom emoji whole.
        if let Some(aside) = &self.state.aside
            && !Arc::ptr_eq(&self.pictured_aside, &aside.messages)
        {
            for url in pictures_on_screen(state, &aside.messages, false, false) {
                if !self.requested_pictures.contains(url) {
                    self.requested_pictures.insert(url.to_owned());
                    self.let_go_emoji.remove(url);
                    wanted.push(url.to_owned());
                }
            }
            self.pictured_aside = aside.messages.clone();
        }
        (!wanted.is_empty()).then_some(Effect::Backend(Command::Discord(DiscordCommand::Pictures(
            wanted,
        ))))
    }

    /// Lets go of the custom emoji pictures in memory, but those the messages
    /// on screen and a short scroll away show, the thread beside and the
    /// topic: the picker that asked for the rest closed, the disk cache keeps
    /// them all, and its next look reads them from there. So an account's
    /// emoji cost memory only while they are looked at. The pictures asked for
    /// are forgotten with them, so a look asks again rather than showing
    /// nothing. One is 16 KB decoded.
    fn unload_emoji_pictures(&mut self) -> Vec<Effect> {
        let (went, called_off) = self.unload_emoji_pictures_but(&HashSet::new());
        if went {
            self.state.picture_changes += 1;
        }
        Self::call_off_pictures(called_off)
    }

    /// The custom emoji pictures the open picker holds that aren't among
    /// `keep`, the ones near what it shows, nor shown elsewhere, let go of
    /// as it scrolls: an account's emoji cost memory only as far as the picker
    /// asks for ahead, however far it scrolled. Nothing on screen changes, so
    /// nothing is laid out again.
    fn keep_emoji_pictures(&mut self, keep: Vec<String>) -> Vec<Effect> {
        let keep: HashSet<String> = keep.into_iter().collect();
        let (_, called_off) = self.unload_emoji_pictures_but(&keep);
        Self::call_off_pictures(called_off)
    }

    /// Fetches custom emoji pictures to disk once per URL this session, at
    /// startup and when the picker opens. Existing cache entries are read by
    /// the fetcher without a network request; a partially populated cache must
    /// not prevent the rest of the account's emoji from being fetched.
    #[cfg_attr(
        not(feature = "discord"),
        allow(
            clippy::needless_pass_by_ref_mut,
            reason = "builds with Discord change it"
        )
    )]
    fn cache_emoji_pictures(&mut self) -> Vec<Effect> {
        #[cfg(feature = "discord")]
        {
            if self.emoji_cache_current {
                return Vec::new();
            }
            self.emoji_cache_current = true;
            let urls: Vec<String> = self
                .emoji_sets()
                .into_iter()
                .flat_map(|set| set.emoji)
                .map(|emoji| emoji.picture)
                .filter(|url| !url.is_empty() && self.emoji_prefetched.insert(url.clone()))
                .collect();
            if !urls.is_empty() {
                tracing::info!(pictures = urls.len(), "prefetching custom emoji pictures");
                return vec![Effect::Backend(Command::Discord(
                    DiscordCommand::PrefetchPictures(urls),
                ))];
            }
        }
        Vec::new()
    }

    /// Lets go of the custom emoji pictures but `keep` and those shown
    /// elsewhere; see [`Application::unload_emoji_pictures`]. Says whether
    /// any went, and gives the ones asked for that hadn't come.
    fn unload_emoji_pictures_but(&mut self, keep: &HashSet<String>) -> (bool, Vec<String>) {
        let messages = &self.state.messages;
        let timeline =
            visible_range(messages, &self.visible_messages).map_or(&messages[..], |range| {
                let start = range.start().saturating_sub(PICTURED_AROUND);
                &messages[start..(range.end() + 1 + PICTURED_AROUND).min(messages.len())]
            });
        let aside = self
            .state
            .aside
            .as_ref()
            .map_or(&[][..], |aside| aside.messages.as_slice());
        // The reactions a message's hover bar and menu offer, which draw
        // their pictures too.
        let frequent = self.frequent_reactions(4);
        let frequent: Vec<String> = self
            .emoji_by_id(
                &frequent
                    .iter()
                    .filter_map(|key| key.rsplit_once(':').map(|(_, id)| id))
                    .collect(),
            )
            .into_iter()
            .map(|emoji| emoji.picture)
            .collect();
        let shown: HashSet<&str> = timeline
            .iter()
            .chain(aside)
            .flat_map(|message| message.all_emoji())
            .chain(self.state.topic.iter().flat_map(|topic| &topic.emoji))
            .map(|emoji| emoji.picture.as_str())
            .chain(frequent.iter().map(String::as_str))
            .collect();
        let kept = |url: &String| {
            !is_custom_emoji(url) || shown.contains(url.as_str()) || keep.contains(url)
        };
        let before = self.state.pictures.len();
        self.state.pictures.retain(|url, _| kept(url));
        // Those asked for and not come are called off, and not kept if they
        // come all the same: nothing will show them.
        let pictures = &self.state.pictures;
        let called_off: Vec<String> = self
            .requested_pictures
            .iter()
            .filter(|url| !kept(url) && !pictures.contains_key(*url))
            .cloned()
            .collect();
        self.requested_pictures.retain(|url| kept(url));
        self.let_go_emoji.extend(called_off.iter().cloned());
        self.emoji_pictures = self
            .state
            .pictures
            .keys()
            .filter(|url| is_custom_emoji(url))
            .count();
        (self.state.pictures.len() != before, called_off)
    }

    /// Calls off the downloads of `urls`, which nothing will show.
    fn call_off_pictures(urls: Vec<String>) -> Vec<Effect> {
        if urls.is_empty() {
            return Vec::new();
        }
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::CancelPictures(urls),
        ))]
    }

    /// Keeps a picture that arrived, and once more than [`KEPT_PICTURES`]
    /// have, forgets those off screen, which are asked for again when they
    /// show. So that pictures on screen don't make it go through them each
    /// time one arrives, it waits for twice as many as it kept last. Custom
    /// emoji stay: the emoji picker asks for hundreds at once, and they're
    /// small. They don't count towards when the others go, or the emoji of a
    /// few servers would let thousands of avatars pile up.
    fn keep_picture(&mut self, url: String, picture: Arc<Picture>) {
        // A late result for a closed picker or avatar viewer shows nowhere.
        if self.let_go_emoji.remove(&url)
            || (url.ends_with(chat::VIEW_AVATAR) && !self.requested_pictures.contains(&url))
        {
            return;
        }
        let emoji = is_custom_emoji(&url);
        // A card's own large pictures go with it.
        if url.ends_with(chat::EFFECT_PICTURE)
            || chat::is_frame_layer(&url)
            || (url.contains("/banners/") && url.contains(".gif?"))
        {
            self.effect_pictures.push(url.clone());
        }
        if self.state.pictures.insert(url, picture).is_none() && emoji {
            self.emoji_pictures += 1;
        }
        self.state.picture_changes += 1;
        let others = self.state.pictures.len() - self.emoji_pictures;
        if others <= KEPT_PICTURES.max(2 * self.pictures_kept) {
            return;
        }
        let aside = self
            .state
            .aside
            .as_ref()
            .map(|aside| aside.messages.as_slice());
        // Of a timeline, the rows on screen and those a short scroll away:
        // one that follows a busy channel can hold thousands, each with
        // someone else's avatar.
        let messages = &self.state.messages;
        let timeline =
            visible_range(messages, &self.visible_messages).map_or(&messages[..], |range| {
                let start = range.start().saturating_sub(PICTURED_AROUND);
                &messages[start..(range.end() + 1 + PICTURED_AROUND).min(messages.len())]
            });
        let shown: HashSet<String> = pictures_on_screen(&self.state, timeline, true, true)
            .chain(
                aside
                    .into_iter()
                    .flat_map(|aside| pictures_on_screen(&self.state, aside, true, false)),
            )
            .map(str::to_owned)
            .collect();
        // The viewer releases its enlarged avatar as soon as it closes.
        let kept = |url: &String| {
            shown.contains(url) || is_custom_emoji(url) || url.ends_with(chat::VIEW_AVATAR)
        };
        self.state.pictures.retain(|url, _| kept(url));
        let pictures = &self.state.pictures;
        self.requested_pictures
            .retain(|url| kept(url) || pictures.contains_key(url));
        self.pictures_kept = self.state.pictures.len() - self.emoji_pictures;
    }

    fn dispatch_action(&mut self, action: Action) -> Vec<Effect> {
        match action {
            Action::UseButton { item, custom_id } => self.use_button(item, custom_id),
            Action::OpenSelect { item, custom_id } => self.open_select(item, custom_id),
            Action::OpenModalSelect(index) => self.open_modal_select(index),
            Action::ToggleSelect(index) => self.toggle_select(index),
            Action::SearchSelect(query) => self.search_select(query),
            Action::SubmitSelect => self.submit_select(),
            Action::CloseSelect => self.close_select(),
            Action::SetModalField { index, value } => self.set_modal_field(index, value),
            Action::AddModalFiles { index, files } => self.add_modal_files(index, files),
            Action::RemoveModalFile { index, file } => self.remove_modal_file(index, file),
            Action::SubmitModal => self.submit_modal(),
            Action::SlashQuery(_)
            | Action::PickCommand(_)
            | Action::SetCommandOption { .. }
            | Action::RunAppCommand { .. }
            | Action::AskAppCommands
            | Action::FocusCommandOption(_)
            | Action::CloseCommand(_) => self.command_action(action),
            Action::DismissEphemeral(item) => self.dismiss_ephemeral(item),
            Action::CloseModal => {
                // A form being sent stays until Discord answers.
                if self
                    .state
                    .interaction_modal
                    .as_ref()
                    .is_none_or(|modal| modal.nonce.is_none())
                {
                    self.state.interaction_modal = None;
                }
                vec![]
            }
            // The preview has no backend to tell, and its messages are all
            // there.
            Action::VisibleMessages { .. } if self.state.preview => vec![],
            Action::VisibleMessages {
                room,
                items,
                at_end,
            } if self
                .state
                .aside
                .as_ref()
                .is_some_and(|aside| aside.room == room) =>
            {
                self.aside_latest_visible = if at_end { items.last().cloned() } else { None };
                let mut effects = self.mark_aside_read();
                if self.aside_visible != items {
                    self.aside_visible.clone_from(&items);
                    effects.push(Effect::Backend(Command::VisibleMessages {
                        room,
                        items,
                        at_end,
                    }));
                }
                effects
            }
            Action::VisibleMessages {
                room,
                items,
                at_end,
            } => {
                if self.state.selected.as_ref() != Some(&room) || self.visible_messages == items {
                    return vec![];
                }
                self.visible_messages.clone_from(&items);
                self.pictured_timeline = Arc::new(Vec::new());
                vec![Effect::Backend(Command::VisibleMessages {
                    room,
                    items,
                    at_end,
                })]
            }
            Action::Navigate(navigation) => self.navigate(navigation),
            Action::OpenDmScreen(screen) => self.open_dm_screen(screen),
            Action::OpenDiscover => self.open_discover(),
            Action::DiscoverCategory(category) => self.discover_category(category),
            Action::DiscoverQuery(query) => {
                if let Some(discover) = &mut self.state.discover {
                    discover.query = query;
                }
                vec![]
            }
            Action::DiscoverSearch => {
                if let Some(discover) = &mut self.state.discover {
                    discover.searched = discover.query.trim().to_owned();
                }
                self.discover_search(false)
            }
            Action::DiscoverMore => self.discover_search(true),
            Action::OpenDiscoveredServer(guild_id) => self.open_discovered_server(guild_id),
            Action::BrowseChannels => self.open_browse(),
            Action::BrowseFollow { room, follow } => self.browse_follow(room, follow),
            Action::LoadConnectedApps => self.load_connected_apps(),
            Action::SetLinkedAccount {
                kind,
                id,
                on_profile,
                show_activity,
            } => self.set_linked_account(kind, id, on_profile, show_activity),
            Action::RemoveLinkedAccount { kind, id } => self.remove_linked_account(kind, id),
            Action::LinkAccount(kind) => self.link_account(kind),
            Action::Deauthorize(id) => self.deauthorize(id),
            Action::OpenOnboarding {
                server,
                edit_prompts,
            } => self.open_onboarding(server, edit_prompts),
            Action::ToggleOnboardingOption { prompt, option } => {
                self.toggle_onboarding_option(prompt, option);
                vec![]
            }
            Action::OnboardingNext => self.onboarding_next(),
            Action::OnboardingBack => {
                self.onboarding_back();
                vec![]
            }
            Action::SubmitOnboarding => self.submit_onboarding(),
            Action::DismissOnboarding => {
                self.dismiss_onboarding();
                vec![]
            }
            Action::SetVerificationTerms { index, agreed } => {
                self.set_verification_terms(index, agreed);
                vec![]
            }
            Action::SetVerificationText { index, text } => {
                self.set_verification_text(index, text);
                vec![]
            }
            Action::SetVerificationChoice { index, choice } => {
                self.set_verification_choice(index, choice);
                vec![]
            }
            Action::MessagePerson(user) => self.message_person(user),
            Action::MessageFromProfile { user, text } => self.message_from_profile(user, text),
            Action::ShowProfilePanel(shown) => {
                self.state.profile_panel = shown;
                self.show_panel_profile()
            }
            #[cfg(feature = "fluxer")]
            Action::Fluxer(action) => self.fluxer_action(*action),
            Action::Open(id) => self.open(id, false),
            Action::OpenChat(id) => self.open(id, true),
            Action::ShowVoiceChat(chat) => self.show_voice_chat(chat),
            Action::GoToCall => self.go_to_call(),
            Action::OpenAside(id) => self.open_aside(id),
            Action::CloseAside => self.close_aside(),
            Action::ExpandAside => self.expand_aside(),
            Action::AsideEarlier => self.aside_earlier(),
            Action::SetAsideDraft(body) => match self.state.aside.as_ref() {
                Some(aside) => self.set_draft_in(aside.room.clone(), body),
                None => vec![],
            },
            Action::SendAside => self.send_aside(),
            Action::CancelAsideCompose => {
                if let Some(aside) = self.state.aside.as_ref().map(|aside| aside.room.clone()) {
                    self.finish_compose(&aside);
                }
                vec![]
            }
            Action::StageAside(paths) => {
                self.stage_aside(paths);
                vec![]
            }
            Action::UnstageAside(index) => match self.state.aside.as_ref() {
                Some(aside) => self.unstage_in(aside.room.clone(), index),
                None => vec![],
            },
            Action::ToggleAsideSpoiler(index) => match self.state.aside.as_ref() {
                Some(aside) => self.toggle_spoiler_in(aside.room.clone(), index),
                None => vec![],
            },
            Action::SelectRoom(id) => self.select_room(id),
            Action::MarkRead(id) => self.mark_read(id),
            Action::EditLast => self.edit_last(),
            Action::OpenNewDm => self.open_new_dm(),
            Action::NewDmQuery(query) => {
                let Some(new_dm) = &mut self.state.new_dm else {
                    return vec![];
                };
                new_dm.query.clone_from(&query);
                new_dm.error = None;
                vec![Effect::Backend(Command::FindPeople { query })]
            }
            Action::StartDm(contact) => self.start_dm(contact),
            Action::CloseNewDm => {
                self.state.new_dm = None;
                vec![]
            }
            Action::MentionQuery(query) => self.mention_query(query),
            Action::SetDraft(body) => self.set_draft(body),
            Action::Send => self.send(),
            Action::Reply(item) => self.reply(item),
            Action::Edit(item) => self.begin_edit(item),
            Action::SetEditText(text) => self.set_edit_text(text),
            Action::SaveEdit => self.save_edit(),
            Action::CancelEdit => self.cancel_edit(),
            Action::CancelCompose => {
                if let Some(id) = self.state.selected.clone() {
                    self.finish_compose(&id);
                }
                vec![]
            }
            Action::React { item, key } => self.react(item, key),
            Action::RequestDelete(item) => self.request_delete(item),
            Action::DeleteNow(item) => self.delete_now(item),
            Action::Vote { item, answers } => self.vote(item, answers),
            Action::OpenPollDraft => self.open_poll_draft(),
            Action::EditPoll(edit) => self.edit_poll(edit),
            Action::PostPoll => self.post_poll(),
            Action::ClosePollDraft => {
                self.state.poll_draft = None;
                vec![]
            }
            Action::AskEndPoll(item) => self.ask_end_poll(item),
            Action::CancelEndPoll => {
                self.state.confirm_end_poll = None;
                vec![]
            }
            Action::EndPoll => self.end_poll(),
            Action::ShowVoters { item, answer } => self.show_voters(item, answer),
            Action::PinMessage(item) => self.pin_message(item),
            Action::SuppressEmbeds(item) => self.suppress_embeds(item),
            Action::MarkUnread(item) => self.mark_unread(item),
            Action::StartForward(item) => self.start_forward(item),
            Action::ChooseForward(target) => self.choose_forward(target),
            Action::SearchForward(query) => self.search_forward(query),
            Action::Forward(note) => self.forward(note),
            Action::CloseForward => {
                self.state.forwarding = None;
                vec![]
            }
            Action::ToggleSwitcher => self.toggle_switcher(),
            Action::SearchSwitcher(query) => {
                if let Some(switcher) = &mut self.state.switcher {
                    *switcher = query;
                }
                vec![]
            }
            Action::SwitchTo(id) => self.switch_to(id),
            Action::CloseSwitcher => {
                self.state.switcher = None;
                vec![]
            }
            Action::CancelDelete => {
                self.state.confirm_delete = None;
                vec![]
            }
            Action::ConfirmDelete => self.confirm_delete(),
            Action::Retry(item) if item.starts_with("c:") => self.retry_command(&item),
            Action::Retry(item) => {
                self.queue_action(item, |room, item| Command::Retry { room, item })
            }
            Action::CancelSend(item) if item.starts_with("c:") => {
                self.cancel_command(&item);
                vec![]
            }
            Action::CancelSend(item) => {
                self.queue_action(item, |room, item| Command::Cancel { room, item })
            }
            Action::Stage(paths) => {
                self.stage(paths);
                vec![]
            }
            Action::Unstage(index) => self.unstage(index),
            Action::ToggleSpoiler(index) => self.toggle_spoiler(index),
            Action::SaveAttachment { item, index, path } => self.save_attachment(item, index, path),
            Action::CopyAttachment { item, index } => self.copy_attachment(item, index),
            Action::ViewImage { item, index } => self.view_image(item, index),
            Action::PlayVideo {
                item,
                index,
                width,
                height,
            } => self.play_video(item, index, (width, height)),
            Action::Video(command) => {
                if command == chat::VideoCommand::Stop {
                    self.state.video = None;
                }
                vec![Effect::Backend(Command::Video(command))]
            }
            Action::ToggleVoiceMessage(item) => self.toggle_voice_message(item),
            Action::StartVoiceRecording => self.start_voice_recording(),
            Action::CancelVoiceRecording => self.cancel_voice_recording(),
            Action::SendVoiceRecording => self.send_voice_recording(),
            Action::MoveVoiceMessage(item, fraction) => self.move_voice_message(item, fraction),
            Action::CycleVoiceMessageSpeed => {
                let speed = &mut self.state.voice_tuning.speed;
                *speed = if *speed < 1.25 {
                    1.5
                } else if *speed < 1.75 {
                    2.0
                } else {
                    1.0
                };
                self.tune_voice_message()
            }
            Action::VoiceMessageVolume(volume) => {
                let tuning = &mut self.state.voice_tuning;
                let volume = volume.clamp(0.0, 1.0);
                tuning.muted = volume == 0.0;
                if volume > 0.0 {
                    tuning.volume = volume;
                }
                self.tune_voice_message()
            }
            Action::MuteVoiceMessages(muted) => {
                self.state.voice_tuning.muted = muted;
                self.tune_voice_message()
            }
            Action::StepImage(step) => self.step_image(step),
            Action::CloseImage => {
                self.state.viewer = None;
                vec![]
            }
            Action::DismissNotice => {
                self.state.notice = None;
                vec![]
            }
            Action::Jump(item) => self.jump(item, false),
            Action::JumpInRoom { room, item } => self.jump_in_room(room, item),
            Action::JumpToUnread => match self.state.first_unread.clone() {
                Some(item) => self.jump(item, true),
                None => vec![],
            },
            Action::Reading(reading) => {
                self.state.reading = reading;
                self.read_latest()
            }
            Action::Later => self.later(),
            Action::JumpToPresent => self.jump_to_present(),
            Action::LoadPictures(urls) => self.load_pictures(urls),
            Action::LoadPicturesFirst(urls) => self.load_pictures_first(urls),
            Action::ReleaseAvatarPicture(url) if url.ends_with(chat::VIEW_AVATAR) => {
                let requested = self.requested_pictures.remove(&url);
                if self.state.pictures.remove(&url).is_some() {
                    self.state.picture_changes += 1;
                    vec![]
                } else if requested {
                    Self::call_off_pictures(vec![url])
                } else {
                    vec![]
                }
            }
            Action::ReleaseAvatarPicture(_) => vec![],
            Action::UnloadEmojiPictures => self.unload_emoji_pictures(),
            Action::KeepEmojiPictures(keep) => self.keep_emoji_pictures(keep),
            Action::CacheEmojiPictures => self.cache_emoji_pictures(),
            Action::Earlier => self.earlier(),
            Action::Login {
                homeserver,
                username,
                password,
            } => self.login(homeserver, username, password),
            Action::Restore => {
                if self.state.busy || self.state.account.is_some() || self.state.preview {
                    vec![]
                } else {
                    self.start(chat::Start::Restore)
                }
            }
            Action::Recover(key) => self.recover(key),
            Action::RefreshTrust => {
                if self.state.busy || self.state.preview || self.state.account.is_none() {
                    return vec![];
                }
                self.state.busy = true;
                vec![Effect::Backend(Command::RefreshTrust)]
            }
            Action::RetrySync => {
                if self.state.busy || self.state.preview {
                    return vec![];
                }
                // Each account that is offline tries again.
                let mut effects = vec![];
                if self.state.discord_linked && !self.state.discord_online {
                    effects.push(Effect::Backend(Command::Discord(DiscordCommand::Reconnect)));
                }
                if self.state.account.is_some() {
                    effects.push(Effect::Backend(Command::RetrySync));
                }
                effects
            }
            Action::Logout => self.logout(),
            Action::Preview => self.start_preview(),
            Action::RequestJoinVoice(id) => self.request_join_voice(id),
            Action::StartVideoCall(id) => self.request_video_call(id),
            Action::NavigateBack => self.walk_history(true),
            Action::NavigateForward => self.walk_history(false),
            Action::LoadCallRegions => {
                if !self.state.discord_online
                    || self.state.call_regions.as_ref().is_some_and(Result::is_ok)
                {
                    return vec![];
                }
                self.state.call_regions = None;
                vec![Effect::Backend(Command::Discord(
                    DiscordCommand::CallRegions,
                ))]
            }
            Action::SetCallRegion { room, region } => {
                let eligible = self.state.discord_online
                    && self.state.voice.phase == voice::Phase::Connected
                    && self.state.voice.room.as_ref() == Some(&room)
                    && self.state.rooms.iter().any(|known| {
                        known.id == room
                            && known.direct
                            && known.call_region.as_deref() != Some(&region)
                    })
                    && self
                        .state
                        .call_regions
                        .as_ref()
                        .and_then(|known| known.as_ref().ok())
                        .is_some_and(|known| known.iter().any(|known| known.id == region));
                if !eligible {
                    return vec![];
                }
                vec![Effect::Backend(Command::Discord(
                    DiscordCommand::SetCallRegion { room, region },
                ))]
            }
            Action::AcceptCall(id) => self.accept_call(id),
            Action::DeclineCall(room) => vec![Effect::Backend(Command::Discord(
                DiscordCommand::DeclineCall { room },
            ))],
            // Discord takes no request to someone blocked.
            Action::Befriend(user) => match self.state.relation(&user) {
                Relation::Stranger | Relation::Incoming if !self.state.is_blocked(&user) => {
                    vec![Effect::Backend(Command::Discord(DiscordCommand::Friend {
                        user,
                        add: true,
                    }))]
                }
                _ => vec![],
            },
            Action::RemoveFriendRequest(user) => match self.state.relation(&user) {
                Relation::Incoming | Relation::Outgoing => {
                    vec![Effect::Backend(Command::Discord(DiscordCommand::Friend {
                        user,
                        add: false,
                    }))]
                }
                _ => vec![],
            },
            Action::Pin { room, pinned } => self.pin(room, pinned),
            Action::SetPinned(pinned) => {
                self.state.pinned = pinned;
                self.state.people_changed();
                vec![]
            }
            Action::CloseDm(room) => self.close_dm(room),
            Action::ShowPins(shown) => self.show_pins(shown),
            Action::Peek(room) => self.peek(room),
            Action::LoadUnreads(rooms) => self.load_unreads(rooms),
            Action::UndoMarkRead {
                room,
                last_read,
                mentions,
            } => self.undo_mark_read(room, &last_read, mentions),
            Action::ForgetUnreads => {
                self.state.unreads.clear();
                vec![]
            }
            Action::LoadRecentMentions(query) => self.load_recent_mentions(query),
            Action::HoverReaction(hovered) => self.hover_reaction(hovered),
            Action::OpenGifs => self.open_gifs(),
            Action::OpenStickers => self.open_stickers(),
            Action::CloseStickers => self.close_stickers(),
            Action::StickersShown(shown) => self.stickers_shown(shown),
            Action::SearchStickers(query) => self.search_stickers(query),
            Action::PickSticker(id) => self.pick_sticker(id),
            Action::FavoriteSticker(id) => self.favorite_sticker(id),
            Action::FavoriteEmoji(key) => self.favorite_emoji(key),
            Action::WantedPictures(urls) => self.wanted_pictures(urls),
            Action::CloseGifs => self.close_gifs(),
            Action::SearchGifs(query) => self.search_gifs(query),
            Action::ShowGifs(view) => self.show_gifs(view),
            Action::SearchGifCategory(name) => self.search_gif_category(name),
            Action::GifsShown { shown, near_end } => self.gifs_shown(shown, near_end),
            Action::PickGif { url, insert } => self.pick_gif(url, insert),
            Action::FavoriteGif(url) => self.favorite_gif(url),
            Action::FavoriteMessageGif { item, index } => self.favorite_message_gif(item, index),
            Action::LoadFavoriteGifs => self.load_favorite_gifs(),
            Action::ShowReactions { item, key } => self.show_reactions(item, key),
            Action::CloseReactions => self.close_reactions(),
            Action::ShowReactors(key) => self.show_reactors(key),
            Action::MoreReactors => self.more_reactors(),
            Action::RemoveReactor(user) => self.remove_reactor(user),
            Action::ShowThreads(shown) => self.show_threads(shown),
            Action::SearchThreads(query) => self.search_threads(query),
            Action::MoreThreads => self.more_threads(),
            Action::SearchPosts(query) => self.search_posts(query),
            Action::ToggleForumTag(tag) => self.toggle_forum_tag(tag),
            Action::ClearForumTags => self.clear_forum_tags(),
            Action::SetForumSort(by_creation) => self.set_forum_sort(by_creation),
            Action::SetForumGallery(gallery) => {
                self.set_forum_gallery(gallery);
                vec![]
            }
            Action::MorePosts => self.more_posts(),
            Action::NewPost => {
                self.open_new_post();
                vec![]
            }
            Action::WriteNewPost { title, body } => {
                self.write_new_post(title, body);
                vec![]
            }
            Action::TogglePostTag(tag) => {
                self.toggle_post_tag(tag);
                vec![]
            }
            Action::CreatePost => self.create_post(),
            Action::CloseNewPost => {
                self.close_new_post(false);
                vec![]
            }
            Action::LeaveNewPost => {
                self.close_new_post(true);
                vec![]
            }
            Action::StayInNewPost => {
                if let Some(post) = &mut self.state.new_post {
                    post.leaving = false;
                }
                vec![]
            }
            Action::NewThread { message, from } => self.open_new_thread(message, from),
            Action::WriteNewThread { name, body } => {
                self.write_new_thread(name, body);
                vec![]
            }
            Action::SetThreadPrivate(private) => {
                self.set_thread_private(private);
                vec![]
            }
            Action::StageFirst(paths) => {
                self.stage_first(paths);
                vec![]
            }
            Action::UnstageFirst(index) => {
                self.unstage_first(index);
                vec![]
            }
            Action::ToggleFirstSpoiler(index) => {
                self.toggle_first_spoiler(index);
                vec![]
            }
            Action::CreateThread => self.create_thread(),
            Action::CloseNewThread => {
                self.close_new_thread(false);
                vec![]
            }
            Action::LeaveNewThread => {
                self.close_new_thread(true);
                vec![]
            }
            Action::StayInNewThread => {
                if let Some(form) = &mut self.state.new_thread {
                    form.leaving = false;
                }
                vec![]
            }
            Action::Search(query) => self.search(query),
            Action::SearchPage(page) => self.search_page(page),
            Action::SearchSort(sort) => self.search_sort(sort),
            Action::ShowHiddenResults(shown) => {
                if let Some(search) = &mut self.state.search {
                    search.show_hidden = shown;
                }
                vec![]
            }
            Action::OpenAddPeople => self.open_add_people(),
            Action::AddPeopleQuery(query) => {
                if let Some(picker) = &mut self.state.add_people {
                    picker.query = query;
                }
                vec![]
            }
            Action::ChoosePerson(user) => self.choose_person(user),
            Action::AddPeople => self.add_people(),
            Action::CloseAddPeople => {
                self.state.add_people = None;
                vec![]
            }
            Action::OpenGroupEdit(room) => self.open_group_edit(room),
            Action::GroupEditName(name) => {
                if let Some(edit) = &mut self.state.group_edit
                    && !edit.saving
                {
                    edit.name = name.chars().take(GROUP_NAME_LIMIT).collect();
                    edit.error = None;
                }
                vec![]
            }
            Action::GroupEditIcon(icon) => self.group_edit_icon(icon),
            Action::SaveGroupEdit => self.save_group_edit(),
            Action::CloseGroupEdit => {
                // A save under way isn't lost, so it closes; changes not
                // saved ask first.
                match &mut self.state.group_edit {
                    Some(edit) if !edit.saving && edit.changed() => edit.discarding = true,
                    _ => self.state.group_edit = None,
                }
                vec![]
            }
            Action::DiscardGroupEdit => {
                self.state.group_edit = None;
                vec![]
            }
            Action::KeepEditingGroup => {
                if let Some(edit) = &mut self.state.group_edit {
                    edit.discarding = false;
                }
                vec![]
            }
            Action::MuteDm { room, muting } => self.mute_dm(room, muting),
            Action::ChangeNotifications { place, change } => {
                self.change_notifications(place, change)
            }
            Action::PinChannel { room, pinned } => self.pin_channel(room, pinned),
            Action::FavoriteChannel { room, favorite } => self.favorite_channel(room, favorite),
            Action::MoveChannel { room, landing } => self.move_channel(room, landing),
            Action::AnswerMoveSync(sync) => self.answer_move_sync(sync),
            Action::FollowChannel { room, follow } => self.follow_channel(room, follow),
            Action::ShowAllChannels { server, show } => self.show_all_channels(server, show),
            Action::JoinThread {
                room,
                join,
                location,
            } => self.join_thread(room, join, location),
            Action::OpenInvite(place) => self.open_invite(place),
            Action::MakeInvite { max_age, max_uses } => self.make_invite(max_age, max_uses),
            Action::CloseInvite => {
                self.state.invite = None;
                vec![]
            }
            Action::InviteToServer { user, server } => self.invite_to_server(user, server),
            Action::OpenJoinServer => self.open_join(),
            Action::OpenCreateServer => self.open_create_server(),
            Action::CreateServerName(name) => self.create_server_name(name),
            Action::CreateServerIcon(path) => self.create_server_icon(path),
            Action::CreateServer => self.create_server(),
            Action::CloseCreateServer => {
                self.state.create_server = None;
                vec![]
            }
            Action::FindInvite(typed) => self.find_invite(typed),
            Action::EditInvite(typed) => self.edit_invite(&typed),
            Action::OpenInviteLink(code) => self.open_invite_link(code),
            Action::ResolveInlineInvite(code) => self.resolve_inline_invite(code),
            Action::AcceptInlineInvite(code) => self.accept_inline_invite(code),
            Action::JoinServer => self.join_server(),
            Action::OpenJoinCaptcha => self.open_join_captcha(),
            Action::CloseJoin => {
                self.state.join = None;
                vec![]
            }
            Action::OpenEventLink { guild, event } => self.open_event_link(guild, event),
            Action::ToggleEventInterest => self.toggle_event_interest(),
            Action::CloseEvent => {
                self.state.scheduled_event = None;
                vec![]
            }
            Action::OpenGiftLink(code) => self.open_gift_link(code),
            Action::RedeemGift => self.redeem_gift(),
            Action::OpenGiftInBrowser => self.open_gift_in_browser(),
            Action::CloseGift => {
                self.state.gift = None;
                vec![]
            }
            Action::OpenOAuthLink(query) => self.open_oauth_link(query),
            Action::ChooseOAuthGuild(guild) => self.choose_oauth_guild(guild),
            Action::AuthorizeOAuth => self.authorize_oauth(),
            Action::CloseOAuth => {
                self.state.oauth = None;
                vec![]
            }
            Action::NewChannel { place, kind } => self.new_channel(place, kind),
            Action::AskChannel(ask) => self.ask_channel(ask),
            Action::OpenChannelSettings(room) => self.open_channel_settings(room),
            Action::ChannelSettings(input) => self.channel_input(input),
            Action::SaveChannel { kind, settings } => self.save_channel(kind, settings),
            Action::CloseChannelDialog => {
                self.state.channel_dialog = None;
                vec![]
            }
            Action::AskLeaveServer(server) => self.ask_leave(server),
            Action::AskLeaveGroup(room) => self.ask_leave_group(room),
            Action::ToggleSilentLeave => {
                if let Some(dialog) = self
                    .state
                    .leave
                    .as_mut()
                    .filter(|dialog| dialog.group && !dialog.leaving)
                {
                    dialog.silent = !dialog.silent;
                }
                vec![]
            }
            Action::Leave => self.leave(),
            Action::CloseLeave => {
                self.state.leave = None;
                vec![]
            }
            Action::OpenServerPrivacy(server) => self.open_server_privacy(server),
            Action::SetServerPrivacy(privacy) => self.set_server_privacy(privacy),
            Action::CloseServerPrivacy => {
                self.state.server_privacy = None;
                vec![]
            }
            Action::EditProfile => self.edit_profile(false),
            Action::EditProfileInSettings => self.edit_profile(true),
            Action::EditServerProfile(place) => self.edit_server_profile(place),
            Action::WriteProfile { field, text } => {
                self.write_profile(field, text);
                vec![]
            }
            Action::PickProfilePicture { kind, path } => self.pick_profile_picture(kind, path),
            Action::ResetProfilePicture(kind) => {
                self.reset_profile_picture(kind);
                vec![]
            }
            Action::UndoProfileEdits => {
                self.undo_profile_edits();
                vec![]
            }
            Action::SaveProfile => self.save_profile(),
            Action::ChangeUsername { username, password } => {
                self.change_username(username, password)
            }
            Action::ClearUsernameError => {
                self.state.username_error = None;
                vec![]
            }
            Action::UnlockNitro => self.unlock_nitro(),
            Action::CloseProfileEditor => {
                self.state.profile_editor_changed();
                self.state.profile_editor = None;
                vec![]
            }
            Action::OpenServerSettings(place) => self.open_server_settings(place),
            Action::ServerSettingsSection(section) => self.server_settings_section(section),
            Action::WriteServerSetting { field, text } => {
                self.write_server_setting(field, text);
                vec![]
            }
            Action::ToggleServerSetting(toggle) => {
                self.toggle_server_setting(toggle);
                vec![]
            }
            Action::ChooseServerSetting(choice) => self.choose_server_setting(choice),
            Action::PickServerPicture { kind, path } => self.pick_server_picture(kind, path),
            Action::RemoveServerPicture(kind) => {
                self.remove_server_picture(kind);
                vec![]
            }
            Action::UndoServerSettings => {
                self.undo_server_settings();
                vec![]
            }
            Action::SaveServerSettings => self.save_server_settings(),
            Action::Roles(input) => self.role_input(input),
            Action::Emoji(input) => self.emoji_input(input),
            Action::Stickers(input) => self.sticker_input(input),
            Action::Soundboard(input) => self.soundboard_input(input),
            Action::ServerExtra(input) => self.server_extra_input(input),
            Action::Members(input) => self.member_input(input),
            Action::Ownership(input) => self.ownership_input(input),
            Action::Invites(input) => self.invite_input(input),
            Action::Bans(input) => self.ban_input(input),
            Action::AuditLog(input) => self.audit_log_input(input),
            Action::CloseServerSettings => {
                self.close_server_settings();
                vec![]
            }
            Action::ChooseMfa(method) => self.choose_mfa(method),
            Action::WriteMfa(code) => {
                self.write_mfa(code);
                vec![]
            }
            Action::ResendMfa => self.resend_mfa(),
            Action::ConfirmMfa => self.confirm_mfa(),
            Action::CancelMfa => self.cancel_mfa(),
            Action::ChangeRelationship {
                user,
                change,
                location,
            } => self.change_relationship(user, change, location),
            Action::AskPerson {
                user,
                ask,
                location,
            } => self.ask_person(user, ask, location),
            Action::AnswerPerson(text) => self.answer_person(text),
            Action::RemoveFromGroup(user) => self.remove_from_group(user),
            Action::ClosePersonDialog => {
                self.state.person_dialog = None;
                vec![]
            }
            Action::MentionPerson(user) => self.mention_person(user),
            Action::CallPerson(user) => self.call_person(user),
            Action::SaveNote { user, note } => self.save_note(user, note),
            Action::AskMember { place, user, ask } => self.ask_member(place, user, ask),
            Action::ChoosePersonOption(choice) => {
                if let Some(dialog) = &mut self.state.person_dialog {
                    dialog.choice = choice;
                }
                vec![]
            }
            Action::ChangeMember {
                place,
                user,
                change,
            } => self.change_member(place, user, change),
            Action::LinkDiscord => {
                if !self.can_link_discord() {
                    return vec![];
                }
                self.state.discord_link = Some(DiscordLink::Starting);
                self.state.discord_session_kept = false;
                vec![Effect::LinkDiscord]
            }
            Action::LinkDiscordToken(token) => {
                if !self.can_link_discord() {
                    return vec![];
                }
                if token.trim().is_empty() {
                    return vec![];
                }
                self.state.discord_link = Some(DiscordLink::Checking);
                self.state.discord_session_kept = false;
                vec![Effect::LinkDiscordToken(token)]
            }
            Action::OpenDiscordCaptcha => match &self.state.discord_link {
                Some(DiscordLink::Captcha(page)) => vec![Effect::OpenPage(page.clone())],
                _ => vec![],
            },
            Action::KeepDiscordLoginInFile(token) => {
                if self.state.discord_link != Some(DiscordLink::NoKeyring) {
                    return vec![];
                }
                let link = match token.filter(|token| !token.trim().is_empty()) {
                    Some(token) => {
                        self.state.discord_link = Some(DiscordLink::Checking);
                        Effect::LinkDiscordToken(token)
                    }
                    None => {
                        self.state.discord_link = Some(DiscordLink::Starting);
                        Effect::LinkDiscord
                    }
                };
                vec![Effect::KeepDiscordLoginInFile, link]
            }
            Action::OpenKeyringGuide => {
                vec![Effect::OpenPage(KEYRING_GUIDE.into())]
            }
            Action::CancelDiscordLink => match self.state.discord_link.take() {
                Some(_) => vec![Effect::StopDiscordLink],
                None => vec![],
            },
            Action::UnlinkDiscord => {
                if self.state.discord_linked && self.state.account.is_some() {
                    // Only the active account, as logging out in Discord does.
                    vec![Effect::Backend(Command::Discord(
                        if self.state.discord_active.is_empty() {
                            DiscordCommand::Unlink
                        } else {
                            DiscordCommand::RemoveAccount(self.state.discord_active.clone())
                        },
                    ))]
                } else {
                    vec![]
                }
            }
            Action::OpenManageAccounts => {
                if !self.state.discord_accounts.is_empty() || !self.state.fluxer_accounts.is_empty()
                {
                    self.state.manage_accounts = Some(ManageAccounts::default());
                }
                vec![]
            }
            Action::CloseManageAccounts => {
                self.state.manage_accounts = None;
                match self.state.discord_link.take() {
                    Some(_) => vec![Effect::StopDiscordLink],
                    None => vec![],
                }
            }
            Action::OpenAccountMenu(id) => {
                if let Some(dialog) = &mut self.state.manage_accounts {
                    let open = dialog.menu.as_deref() == Some(id.as_str());
                    dialog.menu = (!id.is_empty() && !open).then_some(id);
                }
                vec![]
            }
            Action::SwitchDiscordAccount(id) => {
                if let Some(dialog) = &mut self.state.manage_accounts {
                    dialog.menu = None;
                }
                if id == self.state.discord_active || !self.linked_account(&id) {
                    return vec![];
                }
                vec![Effect::Backend(Command::Discord(
                    DiscordCommand::SwitchAccount(id),
                ))]
            }
            Action::LogOutDiscordAccount(id) => {
                if let Some(dialog) = &mut self.state.manage_accounts {
                    dialog.menu = None;
                }
                if !self.linked_account(&id) {
                    return vec![];
                }
                vec![Effect::Backend(Command::Discord(
                    DiscordCommand::RemoveAccount(id),
                ))]
            }
            Action::OpenAddFriend => {
                if self.state.discord_user.is_some() {
                    self.state.add_friend = Some(AddFriend::default());
                }
                vec![]
            }
            Action::AddFriend(username) => self.add_friend(username),
            Action::CloseAddFriend => {
                self.state.add_friend = None;
                vec![]
            }
            Action::OpenStatusEditor => {
                if self.state.discord_user.is_some() {
                    self.state.status_editor = Some(StatusEditor::default());
                }
                vec![]
            }
            Action::SetCustomStatus {
                emoji,
                text,
                clear_after,
            } => self.set_custom_status(emoji, text, clear_after),
            Action::ClearCustomStatus => self.save_status(None),
            Action::CloseStatusEditor => {
                self.state.status_editor = None;
                vec![]
            }
            Action::FileServer {
                server,
                target,
                before,
            } => {
                if self.state.preview || self.state.discord_user.is_none() || server == target {
                    return vec![];
                }
                let source_folder = crate::discord::parse_folder(&server);
                let Some(server) = source_folder.or_else(|| crate::discord::parse_server(&server))
                else {
                    return vec![];
                };
                let folder = crate::discord::parse_folder(&target);
                let Some(id) = folder.or_else(|| crate::discord::parse_server(&target)) else {
                    return vec![];
                };
                vec![Effect::Backend(Command::Discord(
                    DiscordCommand::FileServer {
                        server: server.to_owned(),
                        source_folder: source_folder.is_some(),
                        target: id.to_owned(),
                        folder: folder.is_some(),
                        before,
                    },
                ))]
            }
            Action::SetStatus(status) => {
                if self.state.preview
                    || self.state.discord_user.is_none()
                    || self.state.discord_presence == Some(status)
                {
                    return vec![];
                }
                vec![Effect::Backend(Command::Discord(
                    DiscordCommand::SetStatus(status),
                ))]
            }
            Action::ShowGame(shown) => {
                if self.state.preview
                    || self.state.discord_user.is_none()
                    || self.state.discord_show_game == shown
                {
                    return vec![];
                }
                // The switch moves at once; a refusal moves it back.
                self.state.discord_show_game = shown;
                vec![Effect::Backend(Command::Discord(DiscordCommand::ShowGame(
                    shown,
                )))]
            }
            Action::SoundboardVolume(slider) => {
                // Discord keeps the volume on its slider's curve.
                let volume = crate::volume::from_slider(slider.clamp(0.0, 100.0)) * 100.0;
                if self.state.preview
                    || self.state.discord_user.is_none()
                    || (self.state.soundboard_volume - volume).abs() < 0.01
                {
                    return vec![];
                }
                self.state.soundboard_volume = volume;
                vec![Effect::Backend(Command::Discord(
                    DiscordCommand::SoundboardVolume(volume),
                ))]
            }
            Action::LoadSoundCatalog => {
                if self.state.preview || self.state.discord_user.is_none() {
                    return vec![];
                }
                vec![Effect::Backend(Command::Discord(
                    DiscordCommand::SoundCatalog,
                ))]
            }
            Action::SetJoinSound { server, sound } => {
                if self.state.preview || self.state.discord_user.is_none() {
                    return vec![];
                }
                // The sound's own server, from the sounds Settings offered.
                let sound = match sound {
                    None => None,
                    Some(id) => {
                        let found = self
                            .state
                            .sound_catalog
                            .iter()
                            .flat_map(|groups| groups.iter())
                            .flat_map(|group| &group.sounds)
                            .find(|sound| sound.id == id);
                        let Some(found) = found else { return vec![] };
                        Some((id, found.guild.clone()))
                    }
                };
                // Shown at once; the settings Discord sends back confirm it.
                self.state.join_sounds.retain(|join| join.server != server);
                if let Some((id, guild)) = &sound {
                    self.state.join_sounds.push(JoinSound {
                        server: server.clone(),
                        sound: id.clone(),
                        guild: guild.clone(),
                    });
                }
                vec![Effect::Backend(Command::Discord(
                    DiscordCommand::SetJoinSound { server, sound },
                ))]
            }
            Action::Inactive { since, show_idle } => {
                // Discord keeps it through reconnecting, so it goes even
                // before Discord connects. On the sign-in screen nothing
                // runs to hear it.
                let signed_out = self.state.account.is_none() && !self.state.busy;
                if self.state.preview || signed_out {
                    return vec![];
                }
                let mut effects = self.feed_quiet_since(since);
                effects.push(Effect::Backend(Command::Discord(
                    DiscordCommand::Inactive { since, show_idle },
                )));
                effects
            }
            Action::ConfirmVoiceSwitch => self.confirm_voice_switch(),
            Action::CancelVoiceSwitch => {
                self.state.switch_voice = None;
                self.state.pending_watch = None;
                self.state.pending_camera = None;
                vec![]
            }
            Action::ShowVoicePerson { room, user } => self.show_voice_person(room, user),
            Action::DismissVoiceError => {
                self.state.voice.error = None;
                vec![]
            }
            Action::ReplyPing(ping) => {
                self.state.reply_ping = ping;
                vec![]
            }
            Action::ToggleReplyPing { aside } => {
                let room = if aside {
                    self.state.aside.as_ref().map(|aside| &aside.room)
                } else {
                    self.state.selected.as_ref()
                };
                if let Some(room) = room.cloned()
                    && let Some(Compose::Reply { ping, .. }) = self.state.compose.get_mut(&room)
                {
                    *ping = !*ping;
                }
                vec![]
            }
            Action::StripTracking(strip) => {
                self.state.strip_tracking = strip;
                vec![]
            }
            Action::HideNameplates(hide) => {
                self.state.hide_nameplates = hide;
                vec![]
            }
            Action::OpenProfileTab(tab) => self.open_profile_tab(tab),
            Action::OpenActivityButton(press) => self.open_activity_button(press),
            Action::LoadOwnProfile => self.load_own_profile(),
            Action::OpenWishlist => self.open_wishlist(),
            Action::ChooseServerTag(server) => {
                self.choose_server_tag(server);
                vec![]
            }
            Action::ChooseNameStyle {
                font,
                effect,
                colours,
            } => {
                self.choose_name_style(font, effect, &colours);
                vec![]
            }
            Action::SetCosmetics(cosmetics) => {
                self.state.cosmetics = cosmetics;
                vec![]
            }
            Action::WindowFocused(focused) => self.window_focused(focused),
            Action::MemberRowsInView { first, last } => self
                .state
                .selected
                .clone()
                .filter(|_| self.state.member_rows.is_some())
                .map(|room| {
                    Effect::Backend(Command::Discord(DiscordCommand::MemberRows {
                        room,
                        first,
                        last,
                    }))
                })
                .into_iter()
                .collect(),
            Action::ActivityCardsHidden(hidden) => self.set_activity_cards_hidden(hidden),
            Action::SkipCallPrompt(skip) => {
                self.state.skip_call_prompt = skip;
                vec![]
            }
            Action::HideBlocked(hide) => {
                if self.state.hide_blocked == hide {
                    return vec![];
                }
                self.state.hide_blocked = hide;
                let all = match self.with_blocked.take() {
                    Some((all, shown)) if Arc::ptr_eq(&shown, &self.state.messages) => all,
                    _ => self.state.messages.clone(),
                };
                self.state.messages = self.without_blocked(all);
                vec![]
            }
            Action::ShowHiddenChannels(shown) => {
                if self.state.show_hidden_channels == shown {
                    return vec![];
                }
                self.state.show_hidden_channels = shown;
                self.list_discord()
            }
            Action::SyncDiscordReads(sync) => {
                self.state.sync_discord_reads = sync;
                vec![]
            }
            Action::ShowProfile { user, large } => self.show_profile(user, large),
            Action::ShowDmProfile(id) => self.show_dm_profile(id),
            Action::PreviewServer(server) => self.preview_server(server),
            Action::OpenServerTag(server) => self.open_server_tag(server),
            Action::ShowFriendProfile { user, large } => self.show_friend_profile(user, large),
            Action::EnlargeProfile => {
                if let Some(view) = self.state.profile.as_mut().filter(|view| !view.large) {
                    Arc::make_mut(view).large = true;
                }
                vec![]
            }
            Action::CloseProfile => {
                self.state.profile = None;
                vec![]
            }
            Action::ShowRole(role) => self.show_role(role),
            Action::CloseRole => {
                self.state.role = None;
                vec![]
            }
            Action::AnswerRequest(accept) => self.answer_request(accept),
            Action::Voice(voice::Command::Join(id)) => self.dispatch(Action::RequestJoinVoice(id)),
            Action::Voice(voice::Command::Watch(user)) => self.watch(user, false),
            Action::Voice(command) => self.voice_command(command),
            Action::WatchAlongside(user) => self.watch(user, true),
            Action::UnmuteOnJoin => self.voice_command_quietly(voice::Command::Mute(false)),
            Action::DeafenOnJoin { unmuted } => self.voice_command_quietly(if unmuted {
                voice::Command::DeafenUnmuted
            } else {
                voice::Command::Deafen(true)
            }),
        }
    }

    /// `messages` as the timeline shows them: without those from people
    /// this account blocked when they're hidden. The whole timeline is kept
    /// aside then, sharing its messages, to show them again.
    fn without_blocked(&mut self, messages: TimelineArc) -> TimelineArc {
        if !self.state.hide_blocked || !messages.iter().any(|message| message.blocked) {
            self.with_blocked = None;
            return messages;
        }
        let shown: TimelineArc = Arc::new(
            messages
                .iter()
                .filter(|message| !message.blocked)
                .cloned()
                .collect(),
        );
        self.with_blocked = Some((messages, shown.clone()));
        shown
    }

    /// A notification titled with who wrote where: the person alone in a DM, else with
    /// the group, the Matrix room, or the Discord channel and its server.
    fn alert(&self, notification: chat::Notification) -> chat::Alert {
        let chat::Notification {
            room,
            author,
            body,
            avatar,
            mention,
        } = notification;
        let place = self.state.rooms.iter().find(|known| known.id == room);
        let server = self
            .state
            .servers
            .iter()
            .find(|server| server.channels.contains(&room));
        let title = match (place, server) {
            (Some(place), _) if place.direct && place.person.is_some() => author,
            (Some(place), Some(server)) if server.discord => {
                format!("{author} in #{} ({})", place.name, server.name)
            }
            (Some(place), _) => format!("{author} in {}", place.name),
            (None, _) => author,
        };
        let picture = avatar.and_then(|avatar| self.state.pictures.get(&avatar).cloned());
        chat::Alert {
            room,
            title,
            body,
            picture,
            call: false,
            mention,
        }
    }

    /// What a Fluxer account said, as the window shows it.
    ///
    /// A message belongs to the room its channel names, and is only kept when
    /// that room is the one being looked at: the same bound the tracker keeps,
    /// so two accounts on one instance never see each other's rooms.
    #[cfg(feature = "fluxer")]
    /// What Fluxer's section asked for.
    ///
    /// Reading an instance is the window's own thread's; the rest is an
    /// account's actor's, which the chat actor owns. The effects here are the
    /// requests, so a test proves what a click asks for without a network.
    #[cfg(feature = "fluxer")]
    fn fluxer_action(&mut self, action: FluxerAction) -> Vec<Effect> {
        match action {
            // The instance's discovery document, read before a password is
            // asked for, so a bad address or a browser-only CAPTCHA is refused
            // before anything secret is typed.
            FluxerAction::Discover {
                origin,
                allow_local,
            } => {
                let account = crate::fluxer::AccountId::of(&origin);
                self.state.fluxer_sign_in = Some(crate::fluxer_sign_in::SignIn::discovering(
                    &origin,
                    account,
                    allow_local,
                ));
                vec![Effect::Backend(chat::Command::Fluxer(
                    account,
                    Box::new(crate::fluxer_chat::FluxerCommand::SignIn {
                        origin,
                        allow_local,
                    }),
                ))]
            }
            // A password, which the actor spends and stores. It travels as the
            // backend's own command, which is a [`Secret`] from the window's
            // side of the boundary onwards, so it reaches no log and no
            // snapshot.
            FluxerAction::SignIn {
                origin,
                account,
                identity,
                password,
            } => vec![Effect::Backend(chat::Command::Fluxer(
                account,
                Box::new(crate::fluxer_chat::FluxerCommand::Answer {
                    origin,
                    identity,
                    password,
                }),
            ))],
            // The platform's own authenticator answers a security key, which
            // is the window's to ask for.
            FluxerAction::WebAuthn { .. } => Vec::new(),
            FluxerAction::Rooms(account) => vec![Self::fluxer_effect(
                account,
                crate::fluxer_chat::FluxerCommand::Rooms,
            )],
            FluxerAction::SignOut(account) => self.fluxer_sign_out(account),
            FluxerAction::Code { account, code } => vec![Self::fluxer_effect(
                account,
                crate::fluxer_chat::FluxerCommand::Code { code },
            )],
            FluxerAction::History {
                account,
                room,
                before,
            } => vec![Effect::Backend(chat::Command::Fluxer(
                account,
                Box::new(crate::fluxer_chat::FluxerCommand::History { room, before }),
            ))],
            // Every one of these names its room, so the room's own account
            // carries it out and no other.
            FluxerAction::Send { .. }
            | FluxerAction::Edit { .. }
            | FluxerAction::Delete { .. }
            | FluxerAction::React { .. }
            | FluxerAction::Unreact { .. }
            | FluxerAction::Typing { .. }
            | FluxerAction::MarkRead { .. } => {
                let account = match &action {
                    FluxerAction::Send { room, .. }
                    | FluxerAction::Edit { room, .. }
                    | FluxerAction::Delete { room, .. }
                    | FluxerAction::React { room, .. }
                    | FluxerAction::Unreact { room, .. }
                    | FluxerAction::Typing { room }
                    | FluxerAction::MarkRead { room, .. } => room.account(),
                    _ => unreachable!("the match above bounds this"),
                };
                let command = match action {
                    FluxerAction::Send { room, body, reply } => {
                        crate::fluxer_chat::FluxerCommand::Send { room, body, reply }
                    }
                    FluxerAction::Edit { room, item, body } => {
                        crate::fluxer_chat::FluxerCommand::Edit { room, item, body }
                    }
                    FluxerAction::Delete { room, item } => {
                        crate::fluxer_chat::FluxerCommand::Delete { room, item }
                    }
                    FluxerAction::React { room, item, emoji } => {
                        crate::fluxer_chat::FluxerCommand::React { room, item, emoji }
                    }
                    FluxerAction::Unreact { room, item, emoji } => {
                        crate::fluxer_chat::FluxerCommand::Unreact { room, item, emoji }
                    }
                    FluxerAction::Typing { room } => {
                        crate::fluxer_chat::FluxerCommand::Typing { room }
                    }
                    FluxerAction::MarkRead { room, item } => {
                        crate::fluxer_chat::FluxerCommand::MarkRead { room, item }
                    }
                    _ => unreachable!("the match above bounds this"),
                };
                vec![Effect::Backend(chat::Command::Fluxer(
                    account,
                    Box::new(command),
                ))]
            }
        }
    }

    /// One Fluxer command, as the backend effect that carries it out.
    #[cfg(feature = "fluxer")]
    fn fluxer_effect(
        account: crate::fluxer::AccountId,
        command: crate::fluxer_chat::FluxerCommand,
    ) -> Effect {
        Effect::Backend(chat::Command::Fluxer(account, Box::new(command)))
    }

    /// The instance described itself: a password can be asked for, and the
    /// section says so.
    #[cfg(feature = "fluxer")]
    fn fluxer_discovered(
        &mut self,
        origin: &str,
        _name: &str,
        account: crate::fluxer::AccountId,
        _captcha: crate::fluxer_chat::CaptchaKind,
    ) -> Vec<Effect> {
        match &mut self.state.fluxer_sign_in {
            Some(sign_in) => sign_in.discovered(origin, account),
            None => {
                self.state.fluxer_sign_in = Some(crate::fluxer_sign_in::SignIn {
                    origin: origin.to_owned(),
                    account,
                    step: crate::fluxer_sign_in::Step::Credentials,
                    text: String::new(),
                    allow_local: false,
                    error: None,
                });
            }
        }
        Vec::new()
    }

    /// An account's connection came up: the list says so beside it.
    #[cfg(feature = "fluxer")]
    fn fluxer_connected(&self, account: crate::fluxer::AccountId) -> Vec<Effect> {
        let _ = account;
        Vec::new()
    }

    /// A sign-in finished: the account joins the list.
    #[cfg(feature = "fluxer")]
    fn fluxer_signed_in(
        &mut self,
        account: crate::fluxer::AccountId,
        origin: String,
        name: String,
    ) -> Vec<Effect> {
        self.state.fluxer_sign_in = None;
        let accounts = &mut self.state.fluxer_accounts;
        match accounts.iter_mut().find(|(id, ..)| *id == account) {
            Some(kept) => *kept = (account, origin, name),
            None => accounts.push((account, origin, name)),
        }
        Vec::new()
    }

    /// Signs a Fluxer account out: it leaves the list at once, its rooms leave
    /// the rail if they were shown, and its actor stops and forgets its token.
    #[cfg(feature = "fluxer")]
    fn fluxer_sign_out(&mut self, account: crate::fluxer::AccountId) -> Vec<Effect> {
        self.state.fluxer_accounts.retain(|(id, ..)| *id != account);
        let mut effects = vec![Self::fluxer_effect(
            account,
            crate::fluxer_chat::FluxerCommand::SignOut,
        )];
        if self.state.fluxer_shown == Some(account) {
            self.state.fluxer_shown = None;
            self.fluxer_media.remove(&account);
            chat::share_list(&mut self.fluxer_rooms, Vec::new());
            chat::share_list(&mut self.fluxer_servers, Vec::new());
            effects.extend(self.show_lists());
            // The next account takes the rail, as the first one did.
            if let Some((next, ..)) = self.state.fluxer_accounts.first() {
                effects.push(Self::fluxer_effect(
                    *next,
                    crate::fluxer_chat::FluxerCommand::Rooms,
                ));
            }
        }
        effects
    }

    /// A sign-in cannot go on, with what to show.
    #[cfg(feature = "fluxer")]
    fn fluxer_refused(&mut self, reason: String) -> Vec<Effect> {
        match &mut self.state.fluxer_sign_in {
            Some(sign_in) => sign_in.refused(reason),
            None => tracing::warn!(%reason, "a Fluxer sign-in was refused"),
        }
        Vec::new()
    }

    /// An account is waiting before it tries again, which the list says.
    #[cfg(feature = "fluxer")]
    fn fluxer_backing_off(&self, account: crate::fluxer::AccountId, for_ms: u64) -> Vec<Effect> {
        let _ = (account, for_ms);
        Vec::new()
    }

    /// Adds or takes back this account's reaction. Fluxer doesn't tell the
    /// session that reacted, so the row changes here.
    #[cfg(feature = "fluxer")]
    pub(super) fn fluxer_react(
        &mut self,
        room: &str,
        item: &str,
        key: String,
        adding: bool,
    ) -> Vec<Effect> {
        let Ok(read) = room.parse::<crate::fluxer::RoomId>() else {
            return Vec::new();
        };
        self.fluxer_reacted(item, &key, adding, true);
        let account = read.account();
        let command = if adding {
            crate::fluxer_chat::FluxerCommand::React {
                room: read,
                item: item.to_owned(),
                emoji: key,
            }
        } else {
            crate::fluxer_chat::FluxerCommand::Unreact {
                room: read,
                item: item.to_owned(),
                emoji: key,
            }
        };
        vec![Effect::Backend(crate::chat::Command::Fluxer(
            account,
            Box::new(command),
        ))]
    }

    /// One reaction on a row of the open room was added or taken back.
    #[cfg(feature = "fluxer")]
    fn fluxer_reacted(&mut self, item: &str, key: &str, added: bool, mine: bool) {
        let messages = Arc::make_mut(&mut self.state.messages);
        let Some(row) = messages.iter_mut().find(|row| row.id == item) else {
            return;
        };
        let row = Arc::make_mut(row);
        match row
            .reactions
            .iter()
            .position(|reaction| reaction.key == key)
        {
            Some(index) => {
                let reaction = &mut row.reactions[index];
                if mine {
                    if reaction.mine == added {
                        return;
                    }
                    reaction.mine = added;
                }
                reaction.count = if added {
                    reaction.count + 1
                } else {
                    reaction.count.saturating_sub(1)
                };
                if reaction.count == 0 {
                    row.reactions.remove(index);
                }
            }
            None if added => row.reactions.push(chat::Reaction {
                key: key.to_owned(),
                count: 1,
                mine,
            }),
            None => {}
        }
    }

    /// The instance's answer to a message this account sent or edited: the
    /// composer is done with it, as it is when Discord or Matrix answer.
    #[cfg(feature = "fluxer")]
    fn fluxer_sent(
        &mut self,
        account: crate::fluxer::AccountId,
        channel: String,
        message: Arc<yapfast_fluxer::model::Message>,
        edit: bool,
    ) -> Vec<Effect> {
        let room = self.state.sending.clone().filter(|room| {
            room.parse::<crate::fluxer::RoomId>()
                .is_ok_and(|read| read.account() == account && read.channel().as_str() == channel)
        });
        let item = message.id.as_str().to_owned();
        let mut effects = self.fluxer_message(crate::fluxer_chat::FluxerEvent::Message {
            account,
            channel,
            message,
        });
        if let Some(room) = room {
            let answer = if edit {
                Event::EditResult {
                    room,
                    item,
                    result: Ok(()),
                }
            } else {
                Event::SendResult {
                    room,
                    body: String::new(),
                    result: Ok(()),
                }
            };
            effects.extend(self.apply_event(answer));
        }
        effects
    }

    /// One account failed, and why.
    #[cfg(feature = "fluxer")]
    fn fluxer_failed(
        &mut self,
        account: Option<crate::fluxer::AccountId>,
        reason: &str,
    ) -> Vec<Effect> {
        tracing::warn!(?account, %reason, "a Fluxer account failed");
        // A message on its way from this account is what failed, most likely:
        // the composer is let go, and says why.
        let sending = self
            .state
            .sending
            .as_deref()
            .and_then(|room| room.parse::<crate::fluxer::RoomId>().ok())
            .is_some_and(|room| Some(room.account()) == account);
        if sending {
            self.state.sending = None;
            self.state.notice = Some(format!("Couldn't send: {reason}"));
        }
        // So did a page of earlier messages being waited for.
        let reading = self
            .state
            .selected
            .as_deref()
            .and_then(|room| room.parse::<crate::fluxer::RoomId>().ok())
            .is_some_and(|room| Some(room.account()) == account);
        if reading && self.state.loading_history {
            self.state.loading_history = false;
            self.state.history_failed = true;
        }
        Vec::new()
    }

    /// A page of a Fluxer search, which the search beside its room shows
    /// when it's the page that search asked for.
    #[cfg(feature = "fluxer")]
    fn fluxer_searched(
        &mut self,
        account: crate::fluxer::AccountId,
        asked: yapfast_fluxer::service::account::SearchAsked,
        result: Result<yapfast_fluxer::service::account::SearchPage, String>,
    ) -> Vec<Effect> {
        use yapfast_fluxer::service::account::SearchOrder;
        let Some(place) = self
            .state
            .search
            .as_ref()
            .map(|search| search.place.clone())
        else {
            return Vec::new();
        };
        let Ok(read) = place.parse::<crate::fluxer::RoomId>() else {
            return Vec::new();
        };
        if read.account() != account || read.channel().as_str() != asked.channel.as_str() {
            return Vec::new();
        }
        let sort = match asked.order {
            SearchOrder::Newest => chat::SearchSort::Newest,
            SearchOrder::Oldest => chat::SearchSort::Oldest,
            SearchOrder::Relevant => chat::SearchSort::Relevant,
        };
        let media = self.fluxer_media.get(&account).cloned().unwrap_or_default();
        let result = result.map(|page| {
            if page.indexing {
                return chat::Searched::Indexing { again: false };
            }
            let hits = page
                .messages
                .iter()
                .map(|message| chat::SearchHit {
                    room: match &asked.guild {
                        Some(guild) => crate::fluxer::room_id(
                            account,
                            guild.as_str(),
                            message.channel_id.as_str(),
                        ),
                        None => crate::fluxer::direct_id(account, message.channel_id.as_str()),
                    },
                    message: (*self.fluxer_row(account, message, &media)).clone(),
                    thread: None,
                })
                .collect();
            chat::Searched::Page {
                total: page.total,
                hits,
                words: asked.query.clone(),
                indexing_older: false,
            }
        });
        self.found(place, asked.query, sort, asked.page * SEARCH_PAGE, result);
        Vec::new()
    }

    /// A guild's active threads.
    #[cfg(feature = "fluxer")]
    fn fluxer_threads(
        &self,
        account: crate::fluxer::AccountId,
        threads: Vec<crate::fluxer_chat::Thread>,
    ) -> Vec<Effect> {
        let _ = (account, threads);
        Vec::new()
    }

    /// A thread that was just made.
    #[cfg(feature = "fluxer")]
    fn fluxer_thread_created(
        &self,
        account: crate::fluxer::AccountId,
        thread: crate::fluxer_chat::Thread,
    ) -> Vec<Effect> {
        let _ = (account, thread);
        Vec::new()
    }

    /// A guild's emoji and stickers.
    #[cfg(feature = "fluxer")]
    fn fluxer_expressions(
        &self,
        account: crate::fluxer::AccountId,
        emoji: Vec<crate::fluxer_chat::Expression>,
        stickers: Vec<crate::fluxer_chat::Expression>,
    ) -> Vec<Effect> {
        let _ = (account, emoji, stickers);
        Vec::new()
    }

    /// A page of a Fluxer instance's discovery, shown when Discover is
    /// showing that account's.
    #[cfg(feature = "fluxer")]
    fn fluxer_listing(
        &mut self,
        account: crate::fluxer::AccountId,
        query: String,
        category: Option<u32>,
        offset: u32,
        result: Result<yapfast_fluxer::service::account::ListedPage, String>,
    ) -> Vec<Effect> {
        if self
            .state
            .discover
            .as_ref()
            .and_then(|discover| discover.fluxer)
            != Some(account)
        {
            return Vec::new();
        }
        let result = result.map(|page| chat::DiscoveryPage {
            total: page.total,
            guilds: page
                .guilds
                .into_iter()
                .map(|guild| chat::DiscoverableServer {
                    id: guild.id.as_str().to_owned(),
                    name: guild.name,
                    description: guild.description.unwrap_or_default(),
                    icon: None,
                    splash: None,
                    members: guild.member_count,
                    online: guild.online_count,
                    vanity_url: None,
                    verified: false,
                    partnered: false,
                })
                .collect(),
        });
        self.discover_loaded(category, query, offset, result);
        Vec::new()
    }

    /// A listed guild this account joined: its rooms are read again, so it
    /// shows in the rail; or why it couldn't.
    #[cfg(feature = "fluxer")]
    fn fluxer_joined(
        &mut self,
        account: crate::fluxer::AccountId,
        guild: String,
        failed: Option<String>,
    ) -> Vec<Effect> {
        if let Some(reason) = failed {
            if let Some(discover) = &mut self.state.discover {
                discover.error = Some(reason);
            }
            return Vec::new();
        }
        self.fluxer_joining = Some(crate::fluxer::server_id(account, &guild));
        vec![Self::fluxer_effect(
            account,
            crate::fluxer_chat::FluxerCommand::Rooms,
        )]
    }

    /// A GIF search's answer.
    #[cfg(feature = "fluxer")]
    fn fluxer_gifs(
        &self,
        account: crate::fluxer::AccountId,
        query: String,
        result: Result<Vec<crate::fluxer_chat::Gif>, String>,
    ) -> Vec<Effect> {
        let _ = (account, query, result);
        Vec::new()
    }

    /// An account's rooms, which is its side of the room list.
    ///
    /// Every guild becomes a server in the rail and every channel a room in it,
    /// both named by the account that may read them, so two accounts on one
    /// instance keep their own lists. Nothing is asked of the instance until a
    /// room is opened.
    #[cfg(feature = "fluxer")]
    fn fluxer_rooms(
        &mut self,
        account: crate::fluxer::AccountId,
        guilds: crate::fluxer_chat::GuildRooms,
        direct: Vec<(String, String)>,
    ) -> Vec<Effect> {
        let capabilities = crate::network::Network::Fluxer.capabilities();
        let mut servers = Vec::with_capacity(guilds.len());
        let mut rooms = Vec::new();
        for (guild, name, channels) in guilds {
            let server = crate::fluxer::server_id(account, &guild);
            let mut listed = Vec::with_capacity(channels.len());
            for (channel, channel_name) in channels {
                let id = crate::fluxer::room_id(account, &guild, &channel);
                listed.push(id.clone());
                rooms.push(chat::ChatRoom {
                    id,
                    network: crate::network::Network::Fluxer,
                    capabilities,
                    name: channel_name,
                    ..Default::default()
                });
            }
            // Nothing is kept from the list before: what an account's instance
            // no longer names is gone, with the room that was in it.
            servers.push(chat::ChatServer {
                id: server,
                name,
                channels: listed,
                ..Default::default()
            });
        }
        // A direct message is a room with no server, which is what `direct` says:
        // the rail lists it under the account rather than under a guild.
        for (channel, name) in direct {
            rooms.push(chat::ChatRoom {
                id: crate::fluxer::direct_id(account, &channel),
                network: crate::network::Network::Fluxer,
                capabilities,
                name,
                direct: true,
                ..Default::default()
            });
        }
        chat::share_list(&mut self.fluxer_rooms, rooms);
        chat::share_list(&mut self.fluxer_servers, servers);
        self.state.fluxer_shown = Some(account);
        let mut effects = self.show_lists();
        // A server joined from Discover opens once it's listed.
        if let Some(joined) = self
            .fluxer_joining
            .take_if(|joined| self.state.servers.iter().any(|server| &server.id == joined))
        {
            effects.extend(self.navigate(Navigation::Server(joined)));
        }
        effects
    }

    /// One room's history, kept only while that room is the one being looked at.
    ///
    /// A room's messages arrive when it opens, and again when it is asked for an
    /// older page; a room nobody is looking at is dropped rather than kept, which
    /// is what bounds a window at one room's messages.
    #[cfg(feature = "fluxer")]
    fn fluxer_history(
        &mut self,
        account: crate::fluxer::AccountId,
        channel: &str,
        before: Option<String>,
        messages: Vec<Arc<yapfast_fluxer::model::Message>>,
        media: &str,
    ) -> Vec<Effect> {
        let Some(room) = self.state.selected.clone() else {
            return Vec::new();
        };
        let Ok(read) = room.parse::<crate::fluxer::RoomId>() else {
            return Vec::new();
        };
        if read.account() != account || read.channel().as_str() != channel {
            return Vec::new();
        }
        self.fluxer_media.insert(account, media.to_owned());
        // The instance answers newest first; the timeline reads oldest first.
        // Ids are snowflakes, which count up as messages are sent.
        let mut messages = messages;
        messages.sort_by(|a, b| {
            let (a, b) = (a.id.as_str(), b.id.as_str());
            a.len().cmp(&b.len()).then_with(|| a.cmp(b))
        });
        let rows: Vec<Arc<chat::ChatMessage>> = messages
            .iter()
            .map(|message| self.fluxer_row(account, message, media))
            .collect();
        // A picture is asked for once, when its message first shows: the
        // instance serves it on its own media route, and the ceiling on what a
        // download may cost is the transport's.
        let mut effects: Vec<Effect> = messages
            .iter()
            .flat_map(|message| fluxer_pictures(account, message, media))
            .collect();
        // A page shorter than asked for reaches the room's first message.
        let start = messages.len() < yapfast_fluxer::service::worker::HISTORY_PAGE as usize;
        let Some(before) = before else {
            self.state.messages = Arc::new(rows);
            self.state.room_ready = true;
            self.state.loading_history = false;
            self.state.history_start = start;
            return effects;
        };
        // An earlier page goes before what's shown, if it is still the page
        // after it.
        if self.state.messages.first().map(|first| first.id.as_str()) != Some(before.as_str()) {
            return Vec::new();
        }
        let shown = Arc::make_mut(&mut self.state.messages);
        let rows: Vec<_> = rows
            .into_iter()
            .filter(|row| shown.iter().all(|kept| kept.id != row.id))
            .collect();
        shown.splice(0..0, rows);
        effects.extend(self.history_loaded(
            chat::Direction::Earlier,
            chat::History::Loaded {
                start,
                present: !self.state.detached,
            },
        ));
        effects
    }

    /// One Fluxer message as the timeline shows it.
    ///
    /// The account's own user id tells its messages from everyone else's, which
    /// is what `own` is: Fluxer names the author of each one, so nothing is
    /// guessed. A message's files come as their cards; their pictures are the
    /// timeline's own step, which asks for them by address.
    #[cfg(feature = "fluxer")]
    fn fluxer_row(
        &self,
        account: crate::fluxer::AccountId,
        message: &yapfast_fluxer::model::Message,
        media: &str,
    ) -> Arc<chat::ChatMessage> {
        let at = message
            .timestamp
            .as_deref()
            .map_or(0, crate::fluxer::seconds);
        let mine = self
            .fluxer_users
            .get(&account)
            .is_some_and(|user| user == message.author.id.as_str());
        Arc::new(chat::ChatMessage {
            id: message.id.as_str().to_owned(),
            item: message.id.as_str().to_owned(),
            author: message.author.display_name().to_owned(),
            sender: message.author.id.as_str().to_owned(),
            body: message.content.clone(),
            time: crate::clock::time(at),
            timestamp: at,
            own: mine,
            edited: message.is_edited(),
            can_reply: true,
            can_edit: mine,
            can_delete: mine,
            can_react: true,
            attachments: message
                .attachments
                .iter()
                .map(|attachment| chat::Attachment {
                    name: attachment.filename.clone(),
                    size: Some(attachment.size),
                    image: attachment
                        .content_type
                        .as_deref()
                        .is_some_and(|kind| kind.starts_with("image/")),
                    dimensions: attachment.width.zip(attachment.height),
                    preview: None,
                    preview_failed: false,
                    placement: chat::Placement::Message,
                    spoiler: false,
                    video: attachment
                        .content_type
                        .as_deref()
                        .is_some_and(|kind| kind.starts_with("video/")),
                    audio: attachment
                        .content_type
                        .as_deref()
                        .is_some_and(|kind| kind.starts_with("audio/")),
                    gif: None,
                    // Where the instance serves it, which the card opens as a
                    // file: the instance's own media route, so nothing else has
                    // to be trusted for a file's address.
                    url: Some(
                        crate::fluxer::media_url(
                            media,
                            message.channel_id.as_str(),
                            attachment.id.as_str(),
                            &attachment.filename,
                        )
                        .into(),
                    ),
                    description: attachment.description.clone(),
                    from_embed: false,
                })
                .collect(),
            reactions: message
                .reactions
                .iter()
                .map(|reaction| chat::Reaction {
                    key: reaction.emoji.key(),
                    count: reaction.count as usize,
                    mine: reaction.me,
                })
                .collect(),
            ..Default::default()
        })
    }

    /// Keeps a picture one of a room's files came back as.
    ///
    /// The bytes are decoded here rather than in the protocol crate, which has
    /// no decoder: the same one Discord's pictures use, with the same bound on
    /// what it keeps in memory.
    #[cfg(feature = "fluxer")]
    fn fluxer_picture(
        &mut self,
        account: crate::fluxer::AccountId,
        url: String,
        data: Vec<u8>,
    ) -> Vec<Effect> {
        // As large as a card draws one, which is the size Discord's own
        // pictures are kept at.
        const SIDE: u32 = 512;
        let side = SIDE;
        let Some(picture) = chat::decode_picture(&data, side, side).map(Arc::new) else {
            tracing::debug!(%url, bytes = data.len(), "a Fluxer picture did not decode");
            return Vec::new();
        };
        // A row shows the picture a card asked for, which the same address
        // names, so the attachment's preview is filled in by address.
        let rows = (*self.state.messages).clone();
        let shown: Vec<Arc<chat::ChatMessage>> = rows
            .iter()
            .map(|row| {
                let filled: Vec<chat::Attachment> = row
                    .attachments
                    .iter()
                    .map(|attachment| match &attachment.url {
                        Some(at) if **at == *url => chat::Attachment {
                            preview: Some(Arc::clone(&picture)),
                            preview_failed: false,
                            ..attachment.clone()
                        },
                        _ => attachment.clone(),
                    })
                    .collect();
                if filled == row.attachments {
                    row.clone()
                } else {
                    Arc::new(chat::ChatMessage {
                        attachments: filled,
                        ..(**row).clone()
                    })
                }
            })
            .collect();
        if shown != rows {
            self.state.messages = Arc::new(shown);
        }
        let _ = account;
        self.keep_picture(url, Arc::clone(&picture));
        Vec::new()
    }

    /// Names the message a Fluxer room's read marker means.
    ///
    /// The window asks "this room is read" without saying which message, which
    /// is all a Discord room needs. A Fluxer room's marker names one, so the
    /// newest row on screen is filled in -- what has been read is what has been
    /// seen -- and a room with no rows has nothing to mark.
    #[cfg(feature = "fluxer")]
    fn fluxer_mark_read(&self, effects: &mut [Effect]) {
        let Some(newest) = self.state.messages.last().map(|row| row.id.clone()) else {
            return;
        };
        for effect in effects {
            let Effect::Backend(crate::chat::Command::MarkRead { room, .. }) = effect else {
                continue;
            };
            let Some(read) = room
                .parse::<crate::fluxer::RoomId>()
                .ok()
                .filter(|_| crate::fluxer::is_fluxer_id(room))
            else {
                continue;
            };
            let account = read.account();
            *effect = Effect::Backend(crate::chat::Command::Fluxer(
                account,
                Box::new(crate::fluxer_chat::FluxerCommand::MarkRead {
                    room: read,
                    item: newest.clone(),
                }),
            ));
        }
    }

    /// A guild's members, which its room's member list shows.
    ///
    /// A member list belongs to a server, not a room, so this fills it only
    /// when the open room is in that guild: two guilds of one account never
    /// show each other's people.
    #[cfg(feature = "fluxer")]
    fn fluxer_members(
        &mut self,
        account: crate::fluxer::AccountId,
        guild: &str,
        members: &[(String, String, bool)],
    ) -> Vec<Effect> {
        let Some(room) = self.state.selected.clone() else {
            return Vec::new();
        };
        let Ok(read) = room.parse::<crate::fluxer::RoomId>() else {
            return Vec::new();
        };
        if read.account() != account || read.guild().is_none_or(|shown| shown.as_str() != guild) {
            return Vec::new();
        }
        let listed: Vec<chat::ChatMember> = members
            .iter()
            .map(|(id, name, bot)| chat::ChatMember {
                id: id.clone(),
                bot: *bot,
                name: name.clone(),
                username: None,
                role: chat::Role::Member,
                avatar: None,
                decoration: None,
                nameplate: None,
                style: None,
                group: None,
                group_icon: None,
                role_icon: None,
                presence: None,
                color: None,
                color_end: None,
                activity: None,
                activities: Default::default(),
                roles: Default::default(),
                timed_out_until: None,
                tag: None,
                boosting_since: None,
            })
            .collect();
        self.state.members = Some(Ok(Arc::new(listed)));
        Vec::new()
    }

    /// One account stopped, and why.
    #[cfg(feature = "fluxer")]
    fn fluxer_stopped(&self, account: crate::fluxer::AccountId, reason: &str) -> Vec<Effect> {
        tracing::warn!(%account, %reason, "a Fluxer account stopped");
        Vec::new()
    }

    /// The instance ended an account's session: the person is told to sign
    /// in to it again.
    #[cfg(feature = "fluxer")]
    fn fluxer_ended(&mut self, account: crate::fluxer::AccountId, reason: &str) -> Vec<Effect> {
        tracing::warn!(%account, %reason, "a Fluxer instance ended a session");
        let name = self
            .state
            .fluxer_accounts
            .iter()
            .find(|(id, ..)| *id == account)
            .map_or("A Fluxer account", |(_, _, name)| name.as_str());
        self.state.notice = Some(format!("{name} on Fluxer was signed out. Sign in again."));
        Vec::new()
    }

    /// A message or a deletion, kept only for the room being looked at.
    ///
    /// A room nobody has open keeps nothing: the next time it opens its newest
    /// page is read again, which is cheaper than following every room a person
    /// is not looking at.
    #[cfg(feature = "fluxer")]
    fn fluxer_message(&mut self, event: crate::fluxer_chat::FluxerEvent) -> Vec<Effect> {
        use crate::fluxer_chat::FluxerEvent;
        let (account, channel, deleted, message) = match event {
            FluxerEvent::Message {
                account,
                channel,
                message,
            } => (account, channel, None, Some(message)),
            FluxerEvent::Deleted {
                account,
                channel,
                item,
            } => (account, channel, Some(item), None),
            _ => return Vec::new(),
        };
        let Some(room) = self.state.selected.clone() else {
            return Vec::new();
        };
        let Ok(read) = room.parse::<crate::fluxer::RoomId>() else {
            return Vec::new();
        };
        if read.account() != account || read.channel().as_str() != channel {
            return Vec::new();
        }
        if let Some(item) = deleted {
            Arc::make_mut(&mut self.state.messages).retain(|kept| kept.id != item);
            return Vec::new();
        }
        let Some(message) = message else {
            return Vec::new();
        };
        let media = self.fluxer_media.get(&account).cloned().unwrap_or_default();
        let row = self.fluxer_row(account, &message, &media);
        let messages = Arc::make_mut(&mut self.state.messages);
        let fresh = match messages.iter_mut().find(|kept| kept.id == row.id) {
            Some(kept) => {
                *kept = row;
                false
            }
            None => {
                messages.push(row);
                true
            }
        };
        self.state.room_ready = true;
        if fresh {
            fluxer_pictures(account, &message, &media).collect()
        } else {
            Vec::new()
        }
    }

    #[cfg(feature = "fluxer")]
    fn fluxer_event(&mut self, event: crate::fluxer_chat::FluxerEvent) -> Vec<Effect> {
        use crate::fluxer_chat::FluxerEvent;
        match event {
            // The account's connection came up: the list says so beside it.
            FluxerEvent::Ready(account) => self.fluxer_connected(account),
            // A sign-in's steps are the window's, which asked for them: each
            // says what to show next, and the last one lists the account.
            FluxerEvent::Discovered {
                origin,
                name,
                account,
                captcha,
                ..
            } => self.fluxer_discovered(&origin, &name, account, captcha),
            FluxerEvent::NeedsMfa { origin, kind } => {
                // The section asks for the code the instance wants, and the
                // sign-in stays open so the answer can be sent.
                if let Some(sign_in) = &mut self.state.fluxer_sign_in {
                    sign_in.needs_mfa();
                    sign_in.origin.clone_from(&origin);
                }
                let _ = kind;
                Vec::new()
            }
            FluxerEvent::SignedIn {
                account,
                origin,
                name,
                user,
            } => {
                self.fluxer_users.insert(account, user);
                self.fluxer_signed_in(account, origin, name)
            }
            FluxerEvent::Refused { reason, .. } => self.fluxer_refused(reason),
            // A file one of a room's messages carried, which the window asked
            // for because its card was on screen.
            FluxerEvent::Picture { account, url, data } => self.fluxer_picture(account, url, data),
            FluxerEvent::Members {
                account,
                guild,
                members,
            } => self.fluxer_members(account, &guild, &members),
            // The window's own room list: each guild a server in the rail, each
            // channel a room in it, and the section switches between accounts.
            FluxerEvent::Rooms {
                account,
                guilds,
                direct,
            } => self.fluxer_rooms(account, guilds, direct),
            // The four newer areas, each shown beside the account it belongs to.
            FluxerEvent::Searched {
                account,
                asked,
                result,
            } => self.fluxer_searched(account, asked, result),
            FluxerEvent::Threads { account, threads } => self.fluxer_threads(account, threads),
            FluxerEvent::ThreadCreated { account, thread } => {
                self.fluxer_thread_created(account, thread)
            }
            FluxerEvent::Expressions {
                account,
                emoji,
                stickers,
            } => self.fluxer_expressions(account, emoji, stickers),
            FluxerEvent::Listing {
                account,
                query,
                category,
                offset,
                result,
            } => self.fluxer_listing(account, query, category, offset, result),
            FluxerEvent::Joined {
                account,
                guild,
                failed,
            } => self.fluxer_joined(account, guild, failed),
            FluxerEvent::Gifs {
                account,
                query,
                result,
            } => self.fluxer_gifs(account, query, result),
            FluxerEvent::History {
                account,
                before,
                channel,
                messages,
                media,
            } => self.fluxer_history(account, &channel, before, messages, &media),
            // A message belongs to the room its channel names, and is kept only
            // while that room is the one being looked at, so two accounts on one
            // instance never see each other's rooms.
            FluxerEvent::Message { .. } | FluxerEvent::Deleted { .. } => self.fluxer_message(event),
            FluxerEvent::Sent {
                account,
                channel,
                message,
                edit,
            } => self.fluxer_sent(account, channel, message, edit),
            // An account is waiting before it tries again, and the list says so
            // beside it.
            FluxerEvent::BackingOff { account, for_ms } => self.fluxer_backing_off(account, for_ms),
            // What went wrong is shown beside the account it happened to, which
            // is what the account list says on its own.
            FluxerEvent::Failed { account, reason } => self.fluxer_failed(account, &reason),
            FluxerEvent::Stopped { account, reason } => self.fluxer_stopped(account, &reason),
            FluxerEvent::Ended { account, reason } => self.fluxer_ended(account, &reason),
            FluxerEvent::Pins {
                account,
                channel,
                result,
            } => {
                let room = self.state.pins.as_ref().map(|pins| pins.room.clone());
                if let Some(room) = room
                    && let Ok(read) = room.parse::<crate::fluxer::RoomId>()
                    && read.account() == account
                    && read.channel().as_str() == channel
                {
                    let media = self.fluxer_media.get(&account).cloned().unwrap_or_default();
                    let result = result.map(|messages| {
                        messages
                            .iter()
                            .map(|message| (*self.fluxer_row(account, message, &media)).clone())
                            .collect()
                    });
                    self.pins_came(room, result);
                }
                Vec::new()
            }
            FluxerEvent::Reacted {
                account,
                channel,
                item,
                emoji,
                user,
                added,
            } => {
                let open = self
                    .state
                    .selected
                    .as_deref()
                    .and_then(|room| room.parse::<crate::fluxer::RoomId>().ok())
                    .is_some_and(|read| {
                        read.account() == account && read.channel().as_str() == channel
                    });
                if open {
                    let mine = self.fluxer_users.get(&account) == Some(&user);
                    self.fluxer_reacted(&item, &emoji, added, mine);
                }
                Vec::new()
            }
            // The row changed when the reaction was asked for, and changes
            // back.
            FluxerEvent::ReactFailed {
                account,
                channel,
                item,
                emoji,
                added,
                reason,
            } => {
                let open = self
                    .state
                    .selected
                    .as_deref()
                    .and_then(|room| room.parse::<crate::fluxer::RoomId>().ok())
                    .is_some_and(|read| {
                        read.account() == account && read.channel().as_str() == channel
                    });
                if open {
                    self.fluxer_reacted(&item, &emoji, !added, true);
                }
                self.state.notice = Some(format!("Couldn't react: {reason}"));
                Vec::new()
            }
        }
    }
    fn apply_event(&mut self, event: Event) -> Vec<Effect> {
        match event {
            Event::InteractionModal(modal) => self.open_interaction_modal(modal),
            Event::InteractionFailed { nonce, reason } => {
                self.interaction_answered(&nonce, Some(reason), false);
            }
            Event::InteractionSucceeded(nonce) => self.interaction_answered(&nonce, None, false),
            Event::InteractionSettled(nonce) => self.interaction_answered(&nonce, None, true),
            // Phase 1 of the bot commands: application/commands.rs.
            Event::InteractionCreated { .. }
            | Event::CommandIndex { .. }
            | Event::CommandIndexChanged { .. }
            | Event::AutocompleteChoices { .. } => return self.command_event(event),
            Event::Voice(state) => {
                let sounds = call_sounds(&self.state.voice, &state);
                // Someone moved the call to another channel, as a bot does
                // from one that makes rooms: its view goes along.
                if let (Some(from), Some(to)) = (&self.state.voice.room, &state.room)
                    && from != to
                    && self.state.voice.active()
                    && self.state.selected.as_ref() == Some(from)
                {
                    self.pending_open = Some(to.clone());
                }
                // The call a stream waited for failed to join, or was left.
                if let Some((room, _)) = &self.state.pending_watch
                    && self.state.voice.room.as_ref() == Some(room)
                    && state.room.as_ref() != Some(room)
                {
                    self.state.pending_watch = None;
                }
                // The same for a video call's camera.
                if let Some(room) = &self.state.pending_camera
                    && self.state.voice.room.as_ref() == Some(room)
                    && state.room.as_ref() != Some(room)
                {
                    self.state.pending_camera = None;
                }
                self.state.voice = state;
                let mut effects = sounds;
                effects.extend(self.watch_when_connected());
                effects.extend(self.film_when_connected());
                return effects;
            }
            Event::Connected {
                user,
                trusted,
                storage,
            } => {
                self.state.account = Some(user);
                self.state.trusted = trusted;
                self.state.storage = Some(storage);
                self.state.busy = false;
                self.state.notice = None;
            }
            Event::Rooms(index) => {
                // Those that didn't change stay shared with the state's.
                chat::share_list(&mut self.matrix_rooms, index.rooms);
                chat::share_list(&mut self.matrix_servers, index.servers);
                return self.show_lists();
            }
            Event::Image {
                request,
                room,
                item,
                index,
                picture,
            } => {
                // The room it came from: the selected one, or the thread
                // beside it.
                if self.state.room_of(&item) == Some(&room)
                    && let Some(viewer) = &mut self.state.viewer
                    && viewer.item == item
                    && viewer.request == request
                {
                    viewer.pictures.insert(index, Some(picture));
                }
            }
            Event::Picture { url, picture } => self.keep_picture(url, picture),
            Event::Video(video) => {
                self.state.video = video.filter(|video| self.state.shows_room(&video.room));
            }
            Event::VoiceMessage(playback) => {
                self.state.voice_message =
                    playback.filter(|playback| self.state.shows_room(&playback.room));
            }
            // Do Not Disturb holds back message notifications, as in Discord.
            Event::Notify(_) if self.state.do_not_disturb() => {}
            Event::Notify(notification) => return vec![Effect::Notify(self.alert(notification))],
            Event::Typing { room, names } => {
                // A Discord DM's id names it; a Matrix room says it's one,
                // and counts only while it's open: Matrix says who types
                // only there, so a late word for a room closed since would
                // never be taken back.
                let direct = match discord::parse_room(&room) {
                    Some((guild, _)) => guild == discord::DM_GUILD,
                    None => {
                        self.state.selected.as_deref() == Some(room.as_str())
                            && self
                                .state
                                .rooms
                                .iter()
                                .any(|known| known.id == room && known.direct)
                    }
                };
                if !direct || names.is_empty() {
                    self.state.typing_dms.remove(&room);
                } else if !self.state.typing_dms.contains(&room) {
                    self.state.typing_dms.insert(room.clone());
                }
                if names.is_empty() {
                    self.state.typing.remove(&room);
                } else {
                    self.state.typing.insert(room, names);
                }
            }
            #[cfg(feature = "discord")]
            Event::Discord(snapshot) => return self.show_snapshot(snapshot),
            Event::Timeline { room, messages }
                if self
                    .state
                    .aside
                    .as_ref()
                    .is_some_and(|aside| aside.room == room) =>
            {
                return self.aside_timeline(messages);
            }
            Event::Timeline { room, messages } => {
                // A window on its way replaces what showed before.
                if self.state.selected.as_ref() == Some(&room) && !self.focusing {
                    // A backend can drop its oldest messages, as Discord does
                    // after missing many; what came before them loads again.
                    if let Some(first) = self.state.messages.first()
                        && !messages.iter().any(|message| message.item == first.item)
                    {
                        self.state.history_start = false;
                    }
                    self.state.room_ready = true;
                    self.state.messages = self.without_blocked(Arc::new(messages));
                    self.show_sent_commands();
                    let mut effects = self.place_unread();
                    effects.extend(self.seek());
                    effects.extend(self.read_latest());
                    return effects;
                }
            }
            Event::RoomError { room, message } => {
                if self.state.selected.as_ref() == Some(&room)
                    || self
                        .state
                        .aside
                        .as_ref()
                        .is_some_and(|aside| aside.room == room)
                {
                    self.state.notice = Some(message);
                }
            }
            Event::Profile { user, result } => return self.show_fetched_profile(user, result),
            Event::ActivityFeed(entries) => return self.show_activity_feed(entries),
            Event::ActivityFeedDue => return self.activity_feed_due(),
            Event::ActivityPeople { room, people } => self.show_activity_people(room, people),
            Event::KeptProfile { user, profile } => return self.show_kept_profile(user, profile),
            Event::Wishlist { id, wishlist } => self.wishlist_loaded(&id, wishlist),
            Event::ProfileBoard { user, widgets } => self.profile_board_named(&user, widgets),
            Event::ProfileRecent { user, recent } => self.profile_recent_came(&user, recent),
            Event::ActivityLinks {
                user,
                session,
                application,
                result,
            } => return self.activity_links_came(&user, &session, &application, result),
            Event::BadgeLevels { user, badges } => self.show_badge_levels(&user, badges),
            Event::ProfileFrame { user, frame } => self.show_profile_frame(&user, &frame),
            Event::ProfilePresence {
                user,
                presence,
                activity,
                activities,
            } => self.show_profile_presence(&user, presence, activity, activities),
            Event::ProfileEffect(effect) => {
                // The few of the cards seen lately.
                let profile_effects = &mut self.state.profile_effects;
                profile_effects.retain(|kept| kept.sku != effect.sku);
                profile_effects.push(effect);
                if profile_effects.len() > 8 {
                    profile_effects.remove(0);
                }
            }
            Event::Members { room, members } => self.show_members(&room, members, None),
            Event::MemberRows {
                room,
                members,
                rows,
            } => self.show_members(&room, Ok(members), Some(rows)),
            Event::People {
                query,
                discord,
                people,
            } => {
                if let Some(new_dm) = &mut self.state.new_dm
                    && new_dm.query.trim() == query.trim()
                {
                    if discord {
                        new_dm.discord = people;
                    } else {
                        new_dm.matrix = people;
                    }
                }
            }
            Event::DmStarted(Ok(room)) => {
                if self.state.new_dm.is_some() || std::mem::take(&mut self.starting_dm) {
                    self.state.new_dm = None;
                    self.pending_open = Some(room);
                }
            }
            Event::ThreadOpened { room, result } => self.thread_opened(room, result),
            Event::Pins { room, result } => self.pins_came(room, result),
            Event::Peeked { room, result } => self.peeked(room, result),
            Event::Unreads { room, result } => self.unreads_came(room, result),
            Event::RecentMentions { query, result } => self.recent_mentions_came(query, result),
            Event::GifCategories(result) => self.gif_categories_came(result),
            Event::Gifs { query, result } => self.gifs_came(query, result),
            Event::GifSuggestions { query, terms } => self.gif_suggestions_came(query, terms),
            Event::FavoriteGifs(result) => return self.favorite_gifs_came(result),
            Event::KeptFavoriteGifs(favorites) => self.kept_favorite_gifs_came(favorites),
            Event::PlacesUsed(result) => self.state.places_used.came(result),
            Event::DiscordEmojis(emojis) => {
                let (known, now) = (&mut self.state.discord_emojis, crate::clock::now_ms());
                if let Some(favorites) = emojis.favorites {
                    known.favorites = favorites;
                }
                if let Some(used) = emojis.used {
                    known.frequent = place_search::rank_emojis(used, now);
                }
                if let Some(reactions) = emojis.reactions {
                    known.reactions = place_search::rank_emojis(reactions, now);
                }
                let stickers = &mut self.state.stickers;
                if let Some(favorites) = emojis.sticker_favorites {
                    stickers.discord_favorites = favorites;
                }
                if let Some(used) = emojis.stickers_used {
                    stickers.discord_used = used;
                }
            }
            Event::GifPicture { url, picture } => self.gif_picture_came(url, picture),
            Event::StickerPacks(result) => return self.sticker_packs_came(result),
            Event::KeptStickerPacks(packs) => return self.kept_sticker_packs_came(packs),
            Event::StickerPicture { url, picture } => self.sticker_picture_came(url, picture),
            Event::StickerSent { room, result } => self.sticker_sent(room, result),
            Event::Reactors {
                item,
                key,
                after,
                limit,
                result,
                ..
            } => self.reactors_came(item, key, after, limit, result),
            Event::Threads {
                room,
                query,
                tags,
                offset,
                result,
                starters,
            } => return self.threads_came(room, query, tags, offset, result, starters),
            Event::Posts { room, result } => return self.posts_came(room, result),
            Event::ThreadStarted { room, result } => return self.thread_started(room, result),
            Event::ForumPosted { room, result } => return self.forum_posted(room, result),
            Event::Found {
                place,
                query,
                sort,
                offset,
                result,
            } => self.found(place, query, sort, offset, result),
            Event::Topic { room, topic } => {
                if self.state.selected.as_ref() == Some(&room) {
                    self.state.topic = topic;
                }
            }
            Event::GroupChanged(result) => self.group_changed(result),
            Event::GroupIconRead(result) => self.group_icon_read(result),
            Event::GroupEdited(result) => self.group_edited(result),
            Event::DiscoverLoaded {
                category,
                query,
                offset,
                result,
            } => self.discover_loaded(category, query, offset, result),
            Event::ServerCreateIconRead(result) => self.server_create_icon_read(result),
            Event::ServerCreated(result) => return self.server_created(result),
            Event::VoiceRecordingProgress {
                room,
                duration_ms,
                levels,
            } => {
                if let Some(recording) = &mut self.state.voice_recording
                    && recording.room == room
                    && !recording.sending
                {
                    recording.duration_ms = duration_ms;
                    recording.levels = levels;
                }
            }
            Event::VoiceRecordingEnded(result) => match result {
                Ok(()) => self.state.voice_recording = None,
                Err(error) => {
                    self.state.voice_recording = None;
                    self.state.notice = Some(error);
                }
            },
            Event::InviteMade { room, result } => {
                let made = result.is_ok();
                self.invite_made(room.clone(), result);
                if made {
                    return self.invites_after(&room);
                }
            }
            Event::InviteSent { result, .. } => self.invite_sent(result),
            Event::InviteResolved { code, result } => return self.invite_resolved(code, result),
            Event::JoinCaptcha { code, page } => return self.join_captcha(code, page),
            Event::Captcha(Some(page)) => {
                self.state.notice = Some(CAPTCHA_NOTICE.into());
                return vec![Effect::OpenPage(page)];
            }
            Event::Captcha(None) => {
                if self.state.notice.as_deref() == Some(CAPTCHA_NOTICE) {
                    self.state.notice = None;
                }
            }
            Event::ServerJoined { code, result } => return self.server_joined(code, result),
            Event::ConnectedAppsLoaded(result) => self.connected_apps_loaded(result),
            Event::LinkedAccountChanged { kind, id, result } => {
                return self.linked_account_changed(kind, id, result);
            }
            Event::LinkAccountAt { kind, result } => return self.link_account_at(kind, result),
            Event::Deauthorized { id, result } => self.deauthorized(id, result),
            Event::OnboardingLoaded { server, result } => self.onboarding_loaded(server, result),
            Event::OnboardingSubmitted { server, result } => {
                self.onboarding_submitted(server, result);
            }
            Event::OAuthResolved { query, result } => return self.oauth_resolved(query, result),
            Event::OAuthAuthorized { query, result } => {
                return self.oauth_authorized(query, result);
            }
            Event::EventResolved { event, result } => return self.event_resolved(event, result),
            Event::EventInterestSet {
                event,
                interested,
                result,
            } => return self.event_interest_set(event, interested, result),
            Event::GiftResolved { code, result } => return self.gift_resolved(code, result),
            Event::GiftRedeemed { code, result } => return self.gift_redeemed(code, result),
            Event::CallRegions(regions) => self.state.call_regions = Some(regions),
            Event::ChannelLoaded { room, result } => self.channel_settings_loaded(&room, result),
            Event::ChannelSaved(result) => {
                if !self.channel_settings_saved(&result) {
                    self.channel_saved(result);
                }
            }
            Event::OverwritesChanged { room, result } => self.overwrites_changed(room, result),
            Event::OverwriteNames { room, members } => self.overwrite_names(room, members),
            Event::Left { place, result } => self.left(place, result),
            Event::ServerPrivacySaved { server, result } => {
                self.server_privacy_saved(server, result);
            }
            Event::ServerDeleted { server, result } => self.server_deleted(server, result),
            Event::ServerTransferred { server, result } => self.server_transferred(server, result),
            Event::ServerPincodeSent { server, result } => self.server_pincode_sent(server, result),
            Event::OwnProfile { server, result } => return self.own_profile_loaded(server, result),
            Event::ProfilePicture { kind, path, result } => {
                self.profile_picture_read(kind, path, result);
            }
            Event::ProfileSaved { server, result } => return self.profile_saved(server, result),
            Event::UsernameChanged(result) => self.username_changed(result),
            Event::MfaRequired { id, methods } => return self.mfa_required(id, methods),
            Event::MfaFinished { id, result } => return self.mfa_finished(id, result),
            Event::MfaTexted { id, result } => self.mfa_texted(id, result),
            Event::ServerSettingsLoaded {
                server,
                section,
                result,
            } => self.server_settings_loaded(server, section, result),
            Event::ServerPicture { kind, path, result } => {
                self.server_picture_read(kind, path, result);
            }
            Event::ServerSettingsChanged { server, settings } => {
                self.server_settings_changed(server, *settings);
            }
            Event::ServerSettingsSaved { server, result } => {
                self.server_settings_saved(server, result);
            }
            Event::ServerSettingsExtraDone { server, result } => {
                self.server_settings_extra_done(server, result);
            }
            Event::ServerRoleChanged { server, role } => {
                self.server_role_changed(server, Some(*role), None);
            }
            Event::ServerRoleDeleted { server, role } => {
                self.server_role_changed(server, None, Some(role));
            }
            Event::BansLoaded {
                server,
                searched,
                result,
            } => self.bans_loaded(server, searched, result),
            Event::Unbanned {
                server,
                user,
                result,
            } => self.unbanned(server, user, result),
            Event::AuditLogLoaded {
                server,
                query,
                result,
            } => self.audit_log_loaded(server, query, result),
            Event::MembersFound {
                server,
                query,
                result,
            } => return self.members_found(server, query, result),
            Event::MembersIndexing { server, query } => self.members_indexing(server, query),
            Event::InvitesLoaded { server, result } => self.invites_loaded(server, result),
            Event::InviteRevoked {
                server,
                code,
                result,
            } => self.invite_revoked(server, code, result),
            Event::ServerPaused { server, result } => self.server_paused(server, result),
            Event::ServerPreview { server, result } => self.show_server_preview(server, result),
            Event::TagServer { server, result } => self.show_tag_server(server, result),
            Event::EmojisChanged {
                server,
                upload,
                result,
                emojis,
            } => self.emojis_changed(server, upload, result, emojis),
            Event::StickersChanged {
                server,
                form,
                result,
                stickers,
            } => self.stickers_changed(server, form, result, stickers),
            Event::ServerStickers { server, stickers } => self.server_stickers(server, stickers),
            Event::SoundboardChanged {
                server,
                form,
                result,
                sounds,
            } => self.soundboard_changed(server, form, result, sounds),
            Event::ServerSoundFile { path, result } => self.server_sound_file(path, result),
            Event::ServerBan {
                server,
                ban,
                banned,
            } => self.server_ban(server, *ban, banned),
            Event::RoleHolders {
                server,
                role,
                result,
            } => self.role_holders(server, role, result),
            Event::RoleCount {
                server,
                role,
                count,
            } => self.role_count(&server, &role, count),
            Event::RoleCandidates {
                server,
                query,
                members,
            } => {
                if !self.overwrite_candidates(&server, &query, &members) {
                    self.role_candidates(server, query, members);
                }
            }
            Event::FriendAdded(outcome) => {
                if let Some(dialog) = &mut self.state.add_friend {
                    dialog.sending = false;
                    dialog.outcome = Some(outcome);
                }
            }
            Event::DiscordUnlinked => return self.forget_discord(),
            Event::DiscordSwitched => return self.switched_discord(),
            Event::DiscordAccounts { accounts, active } => {
                // An account no longer linked takes its drafts with it; the
                // active one's come back.
                self.discord_composers
                    .retain(|id, _| accounts.iter().any(|account| account.id == *id));
                if let Some(kept) = self.discord_composers.remove(&active) {
                    self.state.drafts.extend(kept.drafts);
                    self.state.compose.extend(kept.replies);
                    self.state.staged.extend(kept.files);
                }
                self.state.discord_accounts = accounts;
                self.state.discord_active = active;
                // The list is what was stored, which may not have the connected
                // account's name yet.
                #[cfg(feature = "discord")]
                {
                    let own = self.discord.as_deref().and_then(|snapshot| {
                        let account = snapshot.account.as_ref()?;
                        Some((
                            account.username.clone(),
                            account.name.clone(),
                            account.avatar.clone(),
                        ))
                    });
                    if let Some((username, name, avatar)) = own {
                        self.describe_active_account(&username, &name, &avatar);
                    }
                }
                if self.state.discord_accounts.is_empty() {
                    self.state.manage_accounts = None;
                }
            }
            Event::DiscordSessionKept => self.state.discord_session_kept = true,
            // Fluxer's accounts are theirs alone: the list is what this device
            // signed in to, and an account's own word is what the window shows
            // beside it. Nothing here touches the Discord account beside them.
            #[cfg(feature = "fluxer")]
            Event::FluxerAccounts { accounts, users } => {
                self.state.fluxer_accounts = accounts;
                self.fluxer_users = users.into_iter().collect();
                // With no Discord or Matrix account, these are what the
                // backend started for, and nothing else will say it's ready.
                if self.state.account.is_none() {
                    self.state.busy = false;
                    self.state.notice = None;
                }
                // The first kept account's servers take the rail, as they
                // did when it was signed in to.
                if self.state.fluxer_shown.is_none()
                    && let Some((account, ..)) = self.state.fluxer_accounts.first()
                {
                    return vec![Self::fluxer_effect(
                        *account,
                        crate::fluxer_chat::FluxerCommand::Rooms,
                    )];
                }
            }
            #[cfg(feature = "fluxer")]
            Event::Fluxer(event) => return self.fluxer_event(*event),

            Event::Note { user, result } => {
                if let Ok(note) = &result {
                    for view in [&mut self.state.profile, &mut self.state.panel_profile]
                        .into_iter()
                        .flatten()
                        .filter(|view| view.profile.id == user && view.profile.note != *note)
                        .map(Arc::make_mut)
                    {
                        view.profile.note.clone_from(note);
                    }
                }
                if let Some(dialog) = self
                    .state
                    .person_dialog
                    .as_mut()
                    .filter(|dialog| dialog.user == user && dialog.ask == PersonAsk::Note)
                {
                    match result {
                        Ok(note) => dialog.text = Some(note),
                        Err(error) => {
                            dialog.text = Some(String::new());
                            dialog.error = Some(format!("Couldn't load your note: {error}"));
                        }
                    }
                }
            }
            Event::PersonSaved(result) => {
                if let Some(dialog) = &mut self.state.person_dialog {
                    match result {
                        // Members shows the change.
                        Ok(()) => {
                            self.state.person_dialog = None;
                            return self.members_again();
                        }
                        Err(error) => {
                            dialog.saving = false;
                            dialog.error = Some(error);
                        }
                    }
                } else if let Err(error) = result {
                    // Remove From Group asks nothing first, so has no dialog
                    // to show its failure in.
                    self.state.notice = Some(error);
                }
            }
            Event::CustomStatusSet(Ok(())) => {
                self.state.status_editor = None;
            }
            Event::ChannelFavorited(result) => {
                if let Err(error) = result {
                    self.state.notice = Some(format!("Couldn't save your Favorites: {error}"));
                }
            }
            Event::ServerFiled(result) => {
                if let Err(error) = result {
                    self.state.notice = Some(format!("Couldn't save your server folders: {error}"));
                }
            }
            Event::StatusSet(result) => {
                if let Err(error) = result {
                    self.state.notice = Some(format!("Couldn't change your status: {error}"));
                }
            }
            Event::SoundboardVolumeSet(Err(error)) => {
                self.state.notice = Some(format!("Couldn't change the soundboard volume: {error}"));
            }
            Event::JoinSoundSet(Err(error)) => {
                self.state.notice = Some(format!("Couldn't change your entrance sound: {error}"));
            }
            Event::SoundboardVolumeSet(Ok(())) | Event::JoinSoundSet(Ok(())) => {}
            Event::SoundCatalog(result) => match result {
                Ok(groups) => {
                    // The sounds' custom emoji, for the chooser.
                    let pictures = groups
                        .iter()
                        .flat_map(|group| &group.sounds)
                        .filter_map(|sound| sound.picture.clone())
                        .collect();
                    self.state.sound_catalog = Some(groups);
                    return self.load_pictures(pictures);
                }
                Err(error) => {
                    self.state.notice =
                        Some(format!("Couldn't list the soundboard's sounds: {error}"));
                }
            },
            Event::ShowGameSet(result) => {
                if let Err(error) = result {
                    self.state.discord_show_game = !self.state.discord_show_game;
                    self.state.notice = Some(format!(
                        "Couldn't change sharing the game you play: {error}"
                    ));
                }
            }
            Event::CustomStatusSet(Err(error)) => {
                if let Some(editor) = &mut self.state.status_editor {
                    editor.saving = false;
                    editor.error = Some(error);
                }
            }
            Event::DmStarted(Err(error)) => {
                if let Some(new_dm) = &mut self.state.new_dm {
                    new_dm.starting = false;
                    new_dm.error = Some(error);
                } else if std::mem::take(&mut self.starting_dm) {
                    self.pending_call = false;
                    self.pending_message = None;
                    self.state.notice = Some(error);
                }
            }
            Event::RoleMembers {
                room,
                role,
                name,
                color,
                members,
            } => {
                if self.state.selected.as_ref() == Some(&room)
                    && let Some(view) = self.state.role.as_mut().filter(|view| view.id == role)
                {
                    view.name = name;
                    view.color = color;
                    view.members = Some(members);
                }
            }
            Event::MentionGroups { room, groups } => {
                if self.state.selected.as_ref() == Some(&room) {
                    self.state.mention_groups = groups;
                }
            }
            Event::MemberMatches {
                room,
                query,
                members,
            } => {
                self.select_member_matches(&room, &query, &members);
                if self.state.selected.as_ref() == Some(&room) {
                    for member in members {
                        if !self
                            .state
                            .found_members
                            .iter()
                            .any(|known| known.id == member.id)
                        {
                            self.state.found_members.push(member);
                        }
                    }
                }
            }
            Event::HistoryLoaded {
                room,
                direction,
                history,
            } => {
                if self
                    .state
                    .aside
                    .as_ref()
                    .is_some_and(|aside| aside.room == room)
                {
                    self.aside_history(direction, history);
                } else if self.state.selected.as_ref() == Some(&room) {
                    return self.history_loaded(direction, history);
                }
            }
            Event::SendResult { room, body, result } => {
                if self.state.sending.as_ref() == Some(&room) {
                    self.state.sending = None;
                }
                let sent = self.sent_draft.take().unwrap_or(body);
                let files = std::mem::take(&mut self.sent_files);
                match result {
                    Ok(()) => {
                        self.slowmode_starts(&room);
                        if self.state.drafts.get(&room) == Some(&sent) {
                            self.state.drafts.remove(&room);
                        }
                        if let Some(staged) = self.state.staged.get_mut(&room) {
                            staged.retain(|file| !files.contains(&file.path));
                        }
                        if matches!(self.state.compose.get(&room), Some(Compose::Reply { .. })) {
                            self.state.compose.remove(&room);
                        }
                        self.state.notice = None;
                    }
                    Err(error) => self.state.notice = Some(error.into()),
                }
            }
            Event::EditResult { room, item, result } => {
                if self.state.sending.as_ref() == Some(&room) {
                    self.state.sending = None;
                }
                match result {
                    Ok(()) => {
                        if self
                            .state
                            .edit
                            .as_ref()
                            .is_some_and(|edit| edit.room == room && edit.item == item)
                        {
                            self.state.edit = None;
                        }
                        self.state.notice = None;
                    }
                    Err(error) => self.state.notice = Some(error),
                }
            }
            Event::Forwarded {
                request,
                room,
                result,
            } => self.forwarded(request, room, result),
            Event::PollPosted { room, result } => self.poll_posted(room, result),
            Event::Draft { room, body } => {
                // Text typed since opening the room wins over the saved draft.
                if self.state.drafts.get(&room).is_none_or(String::is_empty)
                    && !self.state.compose.contains_key(&room)
                {
                    self.state.drafts.insert(room, body);
                }
            }
            Event::Saved { room, name, result } => {
                if self.state.selected.as_ref() == Some(&room) {
                    self.state.notice = Some(match result {
                        Ok(()) => format!("Saved {name}."),
                        Err(error) => error.into(),
                    });
                }
            }
            // Asked for just now, from the conversation or the thread beside it.
            Event::Copied(picture) => match picture {
                Ok(picture) => return vec![Effect::CopyPicture(picture)],
                Err(error) => self.state.notice = Some(error.into()),
            },
            Event::Trust { trusted, error } => {
                self.state.busy = false;
                self.state.trusted = trusted;
                self.state.notice = error.map(str::to_owned).or_else(|| {
                    (!trusted).then(|| "This device is still unverified. Verify it in another client or enter your recovery key.".into())
                });
            }
            Event::Sync(online) => self.state.online = online,
            Event::Error(error) => {
                self.state.busy = false;
                self.state.notice = Some(error);
            }
            Event::LoggedOut => self.reset(),
        }
        vec![]
    }

    fn start(&mut self, start: chat::Start) -> Vec<Effect> {
        self.state.busy = true;
        self.state.notice = Some(if cfg!(feature = "matrix") {
            "Connecting to Matrix...".into()
        } else if cfg!(feature = "fluxer") {
            "Connecting...".into()
        } else {
            "Connecting to Discord...".into()
        });
        vec![Effect::Start(start)]
    }

    /// Whether the Discord account has Nitro, which join sounds need.
    pub fn discord_nitro(&self) -> bool {
        #[cfg(feature = "discord")]
        if let Some(snapshot) = &self.discord {
            return snapshot
                .account
                .as_ref()
                .is_some_and(|account| account.premium_type > 0);
        }
        false
    }

    /// The server whose emoji this is, by its server id, when it is one's this
    /// account is in; an emoji's card names it.
    pub fn emoji_server(&self, id: &str) -> Option<String> {
        #[cfg(feature = "discord")]
        if let Some(snapshot) = &self.discord {
            return snapshot
                .servers
                .iter()
                .find(|server| server.emojis.iter().any(|emoji| emoji.id == id))
                .map(|server| discord::server_id(&server.id));
        }
        #[cfg(not(feature = "discord"))]
        let _ = id;
        None
    }

    /// The server whose sticker this is, by its server id, when it is one
    /// this account is in, as the snapshot lists every server's stickers; a
    /// sticker's card names it. Discord's packs are nobody's.
    pub fn sticker_server(&self, id: &str) -> Option<String> {
        #[cfg(feature = "discord")]
        if let Some(snapshot) = &self.discord {
            return snapshot
                .servers
                .iter()
                .find(|server| server.stickers.iter().any(|sticker| sticker.id == id))
                .map(|server| discord::server_id(&server.id));
        }
        #[cfg(not(feature = "discord"))]
        let _ = id;
        None
    }

    /// Every custom emoji of every server the account is in, by server, the
    /// room's own server first, each saying whether this account may use it in
    /// the room it is looking at. The picker shows all of them, the ones it may
    /// not use greyed as Discord's does; everything else uses
    /// [`Application::usable_emoji`].
    pub fn emoji_sets(&self) -> Vec<chat::EmojiSet> {
        self.emoji_sets_for(self.state.selected.as_deref())
    }

    /// Each server's custom emoji, each saying whether this account may use
    /// it in `room`.
    pub fn emoji_sets_for(&self, room: Option<&str>) -> Vec<chat::EmojiSet> {
        #[cfg(feature = "discord")]
        if let Some(snapshot) = &self.discord {
            let here = room.and_then(discord::parse_room).map(|(guild, _)| guild);
            let nitro = snapshot
                .account
                .as_ref()
                .is_some_and(|account| account.premium_type > 0);
            // Another server's emoji need Nitro, and in a server's channel
            // Use External Emojis too, as Discord's client has them.
            let external =
                nitro && self.may_use_external_in(room, chat::Permission::UseExternalEmojis);
            let mut servers: Vec<_> = snapshot.servers.iter().collect();
            servers.sort_by_key(|server| Some(server.id.as_str()) != here);
            return servers
                .into_iter()
                .map(|server| {
                    let ours = Some(server.id.as_str()) == here;
                    chat::EmojiSet {
                        id: server.id.clone(),
                        server: server.name.clone(),
                        icon: server.icon.clone(),
                        emoji: server
                            .emojis
                            .iter()
                            .filter(|emoji| emoji.available)
                            .map(|emoji| chat::CustomEmoji {
                                text: format!(":{}:", emoji.name),
                                id: emoji.id.clone(),
                                animated: emoji.animated,
                                usable: if ours {
                                    nitro || !emoji.animated
                                } else {
                                    external
                                },
                                picture: yapfast_discord::ready::custom_emoji(
                                    &emoji.id,
                                    emoji.animated,
                                    chat::EMOJI_PICTURE_SIZE,
                                ),
                            })
                            .collect(),
                    }
                })
                .filter(|set| !set.emoji.is_empty())
                .collect();
        }
        #[cfg(not(feature = "discord"))]
        let _ = room;
        vec![]
    }

    /// Emoji in the timeline and thread rows reported by the UI's viewports.
    /// Those reports already include their short scroll margins. Animation
    /// pins must not cover the entire loaded history: picker downloads could
    /// otherwise make off-screen message animations unevictable.
    pub fn visible_message_emoji(&self) -> impl Iterator<Item = &chat::CustomEmoji> {
        fn shown<'a>(messages: &'a [Arc<ChatMessage>], ids: &[String]) -> &'a [Arc<ChatMessage>] {
            visible_range(messages, ids).map_or(&[], |range| &messages[range])
        }
        let timeline = shown(&self.state.messages, &self.visible_messages);
        let aside = self
            .state
            .aside
            .as_ref()
            .map_or(&[][..], |aside| shown(&aside.messages, &self.aside_visible));
        timeline
            .iter()
            .chain(aside)
            .flat_map(|message| message.all_emoji())
    }

    /// The custom emoji among `ids`, as [`Application::emoji_sets`] has them,
    /// each saying whether this account may use it in the selected room, made
    /// for those alone: the picker asks for the ones near what it shows each
    /// time a row scrolls in, and making every server's emoji for that cost
    /// more than the scroll did.
    pub fn emoji_by_id(&self, ids: &HashSet<&str>) -> Vec<chat::CustomEmoji> {
        self.emoji_by_id_in(self.state.selected.as_deref(), ids)
    }

    /// The custom emoji among `ids`, each saying whether this account may use
    /// it in `room`.
    pub fn emoji_by_id_in(
        &self,
        room: Option<&str>,
        ids: &HashSet<&str>,
    ) -> Vec<chat::CustomEmoji> {
        #[cfg(feature = "discord")]
        if let Some(snapshot) = &self.discord {
            if ids.is_empty() {
                return Vec::new();
            }
            let here = room.and_then(discord::parse_room).map(|(guild, _)| guild);
            let nitro = snapshot
                .account
                .as_ref()
                .is_some_and(|account| account.premium_type > 0);
            let external =
                nitro && self.may_use_external_in(room, chat::Permission::UseExternalEmojis);
            return snapshot
                .servers
                .iter()
                .flat_map(|server| {
                    let ours = Some(server.id.as_str()) == here;
                    server
                        .emojis
                        .iter()
                        .filter(|emoji| emoji.available && ids.contains(emoji.id.as_str()))
                        .map(move |emoji| {
                            let usable = if ours {
                                nitro || !emoji.animated
                            } else {
                                external
                            };
                            (emoji, usable)
                        })
                })
                .map(|(emoji, usable)| chat::CustomEmoji {
                    text: format!(":{}:", emoji.name),
                    id: emoji.id.clone(),
                    animated: emoji.animated,
                    usable,
                    picture: yapfast_discord::ready::custom_emoji(
                        &emoji.id,
                        emoji.animated,
                        chat::EMOJI_PICTURE_SIZE,
                    ),
                })
                .collect();
        }
        #[cfg(not(feature = "discord"))]
        let _ = (room, ids);
        Vec::new()
    }

    /// The custom emoji this account may use in the selected room, by server, the
    /// room's own server first: with Nitro every server's, and without it only
    /// that server's, none animated.
    pub fn usable_emoji(&self) -> Vec<chat::EmojiSet> {
        self.emoji_sets()
            .into_iter()
            .map(|set| chat::EmojiSet {
                emoji: set.emoji.into_iter().filter(|emoji| emoji.usable).collect(),
                ..set
            })
            .filter(|set| !set.emoji.is_empty())
            .collect()
    }

    /// The `count` reactions to offer first, by picker key. In a Discord
    /// room, as Discord's client offers them: the account's reaction
    /// frecency, which all its clients share (Discord seeds an account with
    /// none), then those this device adds most, which Yapfast doesn't tell
    /// Discord of, then Discord's 💯 😆 💖. Elsewhere this device's, then
    /// the defaults. Only emoji that may be used here and that Yapfast draws
    /// are offered, as Discord's client filters its own; a custom emoji
    /// from a server this account left would be an empty square.
    pub fn frequent_reactions(&self, count: usize) -> Vec<String> {
        self.frequent_reactions_in(self.state.selected.as_deref(), count)
    }

    /// As [`Self::frequent_reactions`], filtered for what may be used in `room`.
    pub fn frequent_reactions_in(&self, room: Option<&str>, count: usize) -> Vec<String> {
        let mut used: Vec<_> = self.reaction_uses.iter().collect();
        used.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
        let local = used.into_iter().map(|(key, _)| key.clone());
        let on_discord = room.and_then(discord::parse_room).is_some();
        let (synced, fallback): (Vec<String>, &[&str]) = if on_discord {
            let names = &self.state.discord_emojis.reactions;
            let names: Vec<String> = if names.is_empty() {
                DISCORD_SEEDED_REACTIONS.map(str::to_owned).to_vec()
            } else {
                names.clone()
            };
            (names, &DISCORD_FALLBACK_REACTIONS)
        } else {
            (Vec::new(), &DEFAULT_REACTIONS)
        };
        // Custom emoji by id, as they may be used in `room`.
        let custom_ids: HashSet<&str> = synced
            .iter()
            .filter(|name| name.bytes().all(|byte| byte.is_ascii_digit()))
            .map(String::as_str)
            .chain(
                self.reaction_uses
                    .keys()
                    .filter_map(|key| key.rsplit_once(':').map(|(_, id)| id)),
            )
            .collect();
        let custom = self.emoji_by_id_in(room, &custom_ids);
        let by_id: HashMap<&str, &chat::CustomEmoji> = custom
            .iter()
            .map(|emoji| (emoji.id.as_str(), emoji))
            .collect();
        let synced = synced.iter().filter_map(|name| {
            crate::emoji::discord_key(name, &by_id)
                .filter(|(_, usable)| *usable)
                .map(|(key, _)| key)
        });
        let usable = |key: &String| match key.rsplit_once(':') {
            Some((_, id)) => by_id.get(id).is_some_and(|emoji| emoji.usable),
            None => {
                crate::emoji::regional_indicator(key).is_some()
                    || emojis::get(key).is_some_and(|emoji| crate::emoji::offered(emoji, |_| true))
            }
        };
        let mut frequent: Vec<String> = Vec::with_capacity(count);
        for key in synced
            .chain(local.filter(usable))
            .chain(fallback.iter().map(|key| (*key).to_owned()))
        {
            if frequent.len() == count {
                break;
            }
            if !frequent.contains(&key) {
                frequent.push(key);
            }
        }
        frequent
    }

    /// Asks for the pictures a picker draws that are not on screen.
    fn wanted_pictures(&self, urls: Vec<String>) -> Vec<Effect> {
        // What the window has needs no asking; one that failed is asked for
        // again the next time a picker lays its rail out, rather than staying
        // missing for the session.
        let urls: Vec<String> = urls
            .into_iter()
            .filter(|url| !url.is_empty() && !self.state.pictures.contains_key(url))
            .collect();
        if urls.is_empty() {
            return vec![];
        }
        vec![Effect::Backend(Command::Discord(DiscordCommand::Pictures(
            urls,
        )))]
    }

    /// An emoji's star: puts it among the Discord account's favourites, last,
    /// or takes it out, as Discord's client does, which keeps at most
    /// [`yapfast_discord::frecency::MOST_FAVORITE_EMOJIS`]; every client of the
    /// account shares them.
    #[cfg(feature = "discord")]
    pub(super) fn favorite_emoji(&mut self, name: String) -> Vec<Effect> {
        if name.is_empty() || self.state.preview {
            return vec![];
        }
        let favorites = &mut self.state.discord_emojis.favorites;
        match favorites.iter().position(|known| *known == name) {
            Some(index) => {
                favorites.remove(index);
            }
            None if favorites.len() >= yapfast_discord::frecency::MOST_FAVORITE_EMOJIS => {
                self.state.notice = Some(format!(
                    "You can have up to {} favourite emoji.",
                    yapfast_discord::frecency::MOST_FAVORITE_EMOJIS
                ));
                return vec![];
            }
            None => favorites.push(name),
        }
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::SetFavoriteEmojis(favorites.clone()),
        ))]
    }

    #[cfg(not(feature = "discord"))]
    #[cfg_attr(
        not(feature = "discord"),
        allow(
            clippy::needless_pass_by_ref_mut,
            reason = "builds with Discord change it"
        )
    )]
    pub(super) fn favorite_emoji(&mut self, _name: String) -> Vec<Effect> {
        vec![]
    }

    /// How often this device added each reaction, for an adapter to keep across runs.
    pub fn reaction_uses(&self) -> &HashMap<String, u32> {
        &self.reaction_uses
    }

    /// Restore counts kept from [`Self::reaction_uses`], keeping any higher count.
    pub fn remember_reaction_uses(&mut self, uses: HashMap<String, u32>) {
        for (key, count) in uses {
            let known = self.reaction_uses.entry(key).or_default();
            *known = (*known).max(count);
        }
    }

    /// Shows the open room's members as they came, and for a Discord
    /// server channel, where they fall in its list.
    fn show_members(
        &mut self,
        room: &str,
        members: Result<Vec<ChatMember>, &'static str>,
        rows: Option<MemberRows>,
    ) {
        // A list that came stays when a later check finds none came.
        let listed = members.is_err() && matches!(self.state.members, Some(Ok(_)));
        if self.state.selected.as_deref() == Some(room) && !listed {
            self.state.members = Some(members.map(Arc::new));
            self.state.member_rows = rows.map(Arc::new);
        }
    }

    /// Keeps the Discord channel on screen as it is, to show again at once.
    fn remember_view(&mut self) {
        let Some(room) = self.state.selected.clone() else {
            return;
        };
        if !self.state.shows_text()
            || !self.state.room_ready
            || self.state.preview
            || Network::of(&room) != Network::Discord
        {
            return;
        }
        self.shown.retain(|shown| shown.room != room);
        // A window of older messages goes; the room shows its newest again.
        if self.state.detached || self.focusing {
            return;
        }
        self.shown.push(Shown {
            room,
            messages: Arc::new(shelved(&self.state.messages)),
            members: self.state.members.clone(),
            member_rows: self.state.member_rows.clone(),
        });
        if self.shown.len() > SHOWN {
            self.shown.remove(0);
        }
    }

    /// Each server's last selected channel, by server ID, for an adapter to keep
    /// across runs.
    pub fn last_channels(&self) -> HashMap<String, String> {
        self.last_selected
            .iter()
            .filter_map(|(navigation, room)| match navigation {
                Navigation::Server(server) => Some((server.clone(), room.clone())),
                Navigation::DirectMessages | Navigation::Favorites => None,
            })
            .collect()
    }

    /// Restore channels kept from [`Self::last_channels`]. A channel selected
    /// during this run wins, and a channel no longer joined is skipped on navigation.
    pub fn remember_channels(&mut self, channels: HashMap<String, String>) {
        for (server, room) in channels {
            self.last_selected
                .entry(Navigation::Server(server))
                .or_insert(room);
        }
    }
}

#[cfg(test)]
mod tests;

/// The pictures a Fluxer message carries, each asked for once, when its
/// message first shows: the instance serves them on its own media route.
#[cfg(feature = "fluxer")]
fn fluxer_pictures<'a>(
    account: crate::fluxer::AccountId,
    message: &'a yapfast_fluxer::model::Message,
    media: &'a str,
) -> impl Iterator<Item = Effect> + 'a {
    message
        .attachments
        .iter()
        .filter(|attachment| {
            attachment
                .content_type
                .as_deref()
                .is_some_and(|kind| kind.starts_with("image/"))
        })
        .map(move |attachment| {
            Effect::Backend(crate::chat::Command::Fluxer(
                account,
                Box::new(crate::fluxer_chat::FluxerCommand::Picture {
                    url: crate::fluxer::media_url(
                        media,
                        message.channel_id.as_str(),
                        attachment.id.as_str(),
                        &attachment.filename,
                    ),
                }),
            ))
        })
}
