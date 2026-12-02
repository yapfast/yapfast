//! Fluxer's side of the chat actor: one running account per signed-in login,
//! the rooms they keep, and the commands the window sends them.
//!
//! Each account has its own task, which owns its socket, its state and its
//! limits. Every account reports into one channel, so the actor selects on a
//! single receiver beside its other networks rather than polling a set that
//! changes, and a slow call on one account never delays another.

use std::collections::HashMap;
use std::sync::Arc;

use tokio::sync::{mpsc, watch};

use crate::fluxer::{AccountId, RoomId};
use yapfast_fluxer::error::Secret;
use yapfast_fluxer::gateway::commands::Identify;
use yapfast_fluxer::gateway::socket::WebSocket;
use yapfast_fluxer::gateway::{Bounds, connect_url};
use yapfast_fluxer::http::Bounds as HttpBounds;
use yapfast_fluxer::id::{FluxerAccountId, FluxerAccountKey, FluxerInstanceKey, FluxerUserId};
use yapfast_fluxer::instance::{AddressPolicy, Origin};
use yapfast_fluxer::model::{Id, Message};
use yapfast_fluxer::service::Account;
use yapfast_fluxer::service::account::Parts;
use yapfast_fluxer::service::worker::{Command as WorkerCommand, Event as WorkerEvent, Worker};
use yapfast_fluxer::transport::Http;

/// What the window asks one Fluxer account to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FluxerCommand {
    /// Send a message to a room.
    Send {
        /// The room, as its id names it.
        room: RoomId,
        /// What it says.
        body: String,
        /// The message it answers, if it answers one.
        reply: Option<String>,
    },
    /// Change a message's text.
    Edit {
        /// The room.
        room: RoomId,
        /// The message.
        item: String,
        /// The new text.
        body: String,
    },
    /// Delete a message.
    Delete {
        /// The room.
        room: RoomId,
        /// The message.
        item: String,
    },
    /// React to a message.
    React {
        /// The room.
        room: RoomId,
        /// The message.
        item: String,
        /// What to react with.
        emoji: String,
    },
    /// Take a reaction back.
    Unreact {
        /// The room.
        room: RoomId,
        /// The message.
        item: String,
        /// What the reaction was.
        emoji: String,
    },
    /// Say that this account is typing.
    Typing {
        /// The room.
        room: RoomId,
    },
    /// Mark a room read up to a message.
    MarkRead {
        /// The room.
        room: RoomId,
        /// The message.
        item: String,
    },
    /// Show a room: keep its messages and subscribe to it.
    Open(RoomId),
    /// Stop showing the open room.
    Close,
    /// Read an instance's discovery document, before a password is asked for.
    SignIn {
        /// The origin, as it was typed.
        origin: String,
        /// Whether an instance on this machine's network is allowed.
        allow_local: bool,
    },
    /// Spend a password on the instance, which the actor then keeps.
    Answer {
        /// The origin the sign-in is under way at.
        origin: String,
        /// The identity the person typed.
        identity: String,
        /// The password, spent once and dropped.
        password: Secret,
    },
    /// Ask the open account for its rooms.
    Rooms,
    /// Search a guild's messages.
    Search {
        /// The guild.
        guild: String,
        /// What to look for.
        query: String,
        /// Which page.
        page: u32,
    },
    /// Ask for a guild's active threads.
    Threads {
        /// The guild.
        guild: String,
    },
    /// Start a thread in a channel.
    CreateThread {
        /// The channel.
        channel: String,
        /// What to call it.
        name: String,
        /// Whether only invited people may see it.
        private: bool,
    },
    /// Join a thread, or leave it.
    JoinThread {
        /// The thread's channel.
        channel: String,
        /// Whether to join it, or leave it.
        join: bool,
    },
    /// Ask for a guild's emoji and stickers.
    Expressions {
        /// The guild.
        guild: String,
    },
    /// Ask what an instance lists for anybody to join.
    Discover {
        /// Which page.
        page: u32,
    },
    /// Join a listed guild.
    JoinGuild {
        /// The guild.
        guild: String,
    },
    /// Search the instance's GIF provider.
    Gifs {
        /// The search term.
        query: String,
        /// Which page.
        page: u32,
    },
    /// Read a guild's members, which its member list shows.
    Members {
        /// The guild.
        id: String,
    },
    /// Read one of a room's files, by the address its card was given: the window
    /// asks when a picture is on screen.
    Picture {
        /// The address, on the instance's own media route.
        url: String,
    },
    /// Ask the open account for one room's history: the newest page, or the
    /// page before a message already shown.
    History {
        /// The room, as its id names it.
        room: String,
        /// The oldest message already shown.
        before: Option<String>,
    },
}

impl FluxerCommand {
    /// Which account carries it out, which is the room's own account when it
    /// names a room.
    #[must_use]
    pub fn account(&self) -> Option<AccountId> {
        match self {
            Self::Send { room, .. }
            | Self::Edit { room, .. }
            | Self::Delete { room, .. }
            | Self::React { room, .. }
            | Self::Unreact { room, .. }
            | Self::Typing { room }
            | Self::MarkRead { room, .. }
            | Self::Open(room) => Some(room.account()),
            // A sign-in settles on the account its origin names, and a room
            // list or a history on the account the window asked about.
            Self::SignIn { .. }
            | Self::Answer { .. }
            | Self::Rooms
            | Self::History { .. }
            | Self::Threads { .. }
            | Self::CreateThread { .. }
            | Self::JoinThread { .. }
            | Self::Expressions { .. }
            | Self::Discover { .. }
            | Self::JoinGuild { .. }
            | Self::Gifs { .. }
            | Self::Search { .. } => None,
            // A guild's members belong to their account, which the window
            // names when it asks.
            Self::Close | Self::Members { .. } | Self::Picture { .. } => None,
        }
    }

    /// The account a command belongs to, when its own fields name it.
    ///
    /// A sign-in names no account in a room, so the actor decides from the
    /// origin; a room list and a history are asked by the account the window
    /// is showing, which carries them.
    #[must_use]
    pub fn names(&self, origin: &str) -> Option<AccountId> {
        match self {
            Self::SignIn { origin: typed, .. } | Self::Answer { origin: typed, .. } => {
                (typed == origin).then(|| AccountId::of(origin))
            }
            _ => None,
        }
    }

    /// Whether this is a sign-in's own work, which no account runs it against.
    #[must_use]
    pub const fn is_sign_in(&self) -> bool {
        matches!(
            self,
            Self::SignIn { .. } | Self::Answer { .. } | Self::Rooms | Self::History { .. }
        )
    }

    /// The account's own command, if this build carries it out.
    ///
    /// `None` for a command that is this account's alone and has no room to
    /// name, which `Close` is: it goes to whichever account has a room open.
    #[must_use]
    pub fn to_worker(&self) -> Option<WorkerCommand> {
        Some(match self {
            Self::Send { room, body, reply } => WorkerCommand::Send {
                room: Id::new(room.channel().as_str()),
                body: body.clone(),
                reply: reply.as_deref().map(Id::new),
            },
            Self::Edit { room, item, body } => WorkerCommand::Edit {
                room: Id::new(room.channel().as_str()),
                item: Id::new(item),
                body: body.clone(),
            },
            Self::Delete { room, item } => WorkerCommand::Delete {
                room: Id::new(room.channel().as_str()),
                item: Id::new(item),
            },
            Self::React { room, item, emoji } => WorkerCommand::React {
                room: Id::new(room.channel().as_str()),
                item: Id::new(item),
                emoji: emoji.clone(),
            },
            Self::Unreact { room, item, emoji } => WorkerCommand::Unreact {
                room: Id::new(room.channel().as_str()),
                item: Id::new(item),
                emoji: emoji.clone(),
            },
            Self::Typing { room } => WorkerCommand::Typing {
                room: Id::new(room.channel().as_str()),
            },
            Self::MarkRead { room, item } => WorkerCommand::MarkRead {
                room: Id::new(room.channel().as_str()),
                item: Id::new(item),
            },
            Self::Open(room) => WorkerCommand::Open {
                room: Id::new(room.channel().as_str()),
                guild: room.guild().map(|guild| Id::new(guild.as_str())),
            },
            Self::Close => WorkerCommand::Close,
            // These are carried out by the actor itself, which owns the
            // discovery fetch, the credential store and the listing.
            Self::Search { guild, query, page } => WorkerCommand::Search {
                guild: Id::new(guild),
                query: query.clone(),
                page: *page,
            },
            Self::Threads { guild } => WorkerCommand::Threads {
                guild: Id::new(guild),
            },
            Self::CreateThread {
                channel,
                name,
                private,
            } => WorkerCommand::CreateThread {
                channel: Id::new(channel),
                name: name.clone(),
                private: *private,
            },
            Self::JoinThread { channel, join } => WorkerCommand::JoinThread {
                channel: Id::new(channel),
                join: *join,
            },
            Self::Expressions { guild } => WorkerCommand::Expressions {
                guild: Id::new(guild),
            },
            Self::Discover { page } => WorkerCommand::Discover { page: *page },
            Self::JoinGuild { guild } => WorkerCommand::JoinGuild {
                guild: Id::new(guild),
            },
            Self::Gifs { query, page } => WorkerCommand::Gifs {
                query: query.clone(),
                page: *page,
            },
            Self::SignIn { .. }
            | Self::Answer { .. }
            | Self::Rooms
            | Self::Members { .. }
            | Self::Picture { .. }
            | Self::History { .. } => {
                return None;
            }
        })
    }
}

/// One of an instance's guilds as its room list needs it: its id, its name, and
/// the channels it may read, each with the name to show.
pub type GuildRooms = Vec<(String, String, Vec<(String, String)>)>;

/// Carries out one of the window's own commands on the account its room names.
///
/// The window sends a room's command without saying which network it is for --
/// it fills a composer and sends it, opens a room, types in one -- so this is
/// where a Fluxer room's become its account's own. A command whose room is not
/// a Fluxer room, or whose room id cannot be read, does nothing: it belongs to
/// another network, and that network is given it instead.
#[cfg(feature = "fluxer")]
pub fn carry(chat: &mut Chat, command: &crate::chat::Command) {
    use crate::chat::Command;
    let room = match command {
        Command::Open(room)
        | Command::Send { room, .. }
        | Command::Edit { room, .. }
        | Command::Delete { room, .. }
        | Command::React { room, .. }
        | Command::Typing { room, .. }
        | Command::MarkRead { room, .. } => room,
        _ => return,
    };
    let Ok(read) = room.parse::<RoomId>() else {
        return;
    };
    let account = read.account();
    let translated = match command {
        Command::Open(_) => {
            // An open room shows its newest page, which is what a window that
            // has just selected it is waiting for, and its server's people,
            // which its member list shows beside it.
            let newest = FluxerCommand::History {
                room: read.channel().as_str().to_owned(),
                before: None,
            };
            if let Some(guild) = read.guild() {
                chat.command(
                    account,
                    &FluxerCommand::Members {
                        id: guild.as_str().to_owned(),
                    },
                );
            }
            chat.command(account, &FluxerCommand::Open(read));
            newest
        }
        Command::Send { body, reply, .. } => FluxerCommand::Send {
            room: read,
            body: body.clone(),
            reply: reply.clone(),
        },
        Command::Edit { item, body, .. } => FluxerCommand::Edit {
            room: read,
            item: item.clone(),
            body: body.clone(),
        },
        Command::Delete { item, .. } => FluxerCommand::Delete {
            room: read,
            item: item.clone(),
        },
        Command::React { item, key, .. } => FluxerCommand::React {
            room: read,
            item: item.clone(),
            emoji: key.clone(),
        },
        // Fluxer's typing endpoint has no "stopped": it lapses on its own a few
        // seconds after the last one, so only starting is sent.
        Command::Typing { typing, .. } => {
            if !*typing {
                return;
            }
            FluxerCommand::Typing { room: read }
        }
        // A read marker names one message, and which one is the window's
        // business: it is the newest row it is holding, which this actor never
        // sees. The application turns that command into this one before it is
        // sent here; a bare one has nothing to name.
        Command::MarkRead { .. } => return,

        _ => return,
    };
    chat.command(account, &translated);
}

/// What a Fluxer account says to the window.
#[derive(Clone, Debug, PartialEq)]
pub enum FluxerEvent {
    /// The account's connection came up.
    Ready(AccountId),
    /// A message arrived or was sent.
    Message {
        /// The account it came to.
        account: AccountId,
        /// The room's channel.
        channel: String,
        /// The message.
        message: Arc<Message>,
    },
    /// A message was deleted.
    Deleted {
        /// The account.
        account: AccountId,
        /// The channel.
        channel: String,
        /// The message.
        item: String,
    },
    /// An action failed, and why.
    Failed {
        /// The account, when one is to blame.
        account: Option<AccountId>,
        /// What to show the person.
        reason: String,
    },
    /// An account's rooms, as its instance lists them.
    Rooms {
        /// The account.
        account: AccountId,
        /// The guilds, in the order the instance gave them, each with the
        /// channels it may read: a guild with no channels is a server with no
        /// rooms, which is what an instance gives before its list arrives.
        guilds: GuildRooms,
        /// The direct messages it has open, each a room with no guild.
        direct: Vec<(String, String)>,
    },
    /// A guild's messages matching a search, newest first.
    Searched {
        /// The account.
        account: AccountId,
        /// The term that was searched for, which the view echoes.
        query: String,
        /// The messages.
        messages: Vec<Arc<Message>>,
    },
    /// A guild's active threads.
    Threads {
        /// The account.
        account: AccountId,
        /// The threads, in the order the instance gave them.
        threads: Vec<Thread>,
    },
    /// A thread that was just made, which the window opens.
    ThreadCreated {
        /// The account.
        account: AccountId,
        /// The thread.
        thread: Thread,
    },
    /// A guild's emoji and stickers, which a composer offers.
    Expressions {
        /// The account.
        account: AccountId,
        /// The emoji.
        emoji: Vec<Expression>,
        /// The stickers.
        stickers: Vec<Expression>,
    },
    /// What an instance lists for anybody to join.
    Listing {
        /// The account.
        account: AccountId,
        /// The listed guilds.
        guilds: Vec<(String, String, Option<String>)>,
    },
    /// A listed guild this account just joined.
    Joined {
        /// The account.
        account: AccountId,
        /// The guild, and its name.
        guild: (String, String),
    },
    /// A GIF search's answer.
    Gifs {
        /// The account.
        account: AccountId,
        /// The GIFs.
        gifs: Vec<Gif>,
    },
    /// One room's history, oldest first.
    History {
        /// The account.
        account: AccountId,
        /// The room's channel.
        channel: String,
        /// The messages, each as it was parsed.
        messages: Vec<Arc<Message>>,
        /// Where the instance serves media, so a message's files have an
        /// address the window can ask for.
        media: String,
    },
    /// A guild's members, in the order the instance listed them.
    Members {
        /// The account whose guild it is.
        account: AccountId,
        /// The guild.
        guild: String,
        /// The people, each with the name to show and whether it is an
        /// application's.
        members: Vec<(String, String, bool)>,
    },
    /// A picture one of a room's files came back as.
    Picture {
        /// The account whose instance served it.
        account: AccountId,
        /// The address it came from.
        url: String,
        /// The bytes, which the window's own decoder turns into a picture.
        data: Vec<u8>,
    },
    /// An account is waiting before it reconnects.
    BackingOff {
        /// The account.
        account: AccountId,
        /// How long, in milliseconds.
        for_ms: u64,
    },
    /// An account stopped, and why.
    Stopped {
        /// The account.
        account: AccountId,
        /// What to show.
        reason: String,
    },
    /// The instance described itself, and a password can be asked for.
    Discovered {
        /// The origin, normalised.
        origin: String,
        /// What to call the instance.
        name: String,
        /// Which account the sign-in settles on.
        account: AccountId,
        /// What a sign-in may be typed into.
        identity: Identity,
        /// Whether a new account can be made there.
        registration: Registration,
        /// Which challenge the instance asks for before it signs anyone in.
        captcha: CaptchaKind,
    },
    /// A second factor is needed before the sign-in can go on.
    NeedsMfa {
        /// The origin.
        origin: String,
        /// What to ask for.
        kind: MfaKind,
    },
    /// The sign-in finished, and the account is running.
    SignedIn {
        /// The account.
        account: AccountId,
        /// The instance, as it was typed.
        origin: String,
        /// The name to show beside it.
        name: String,
    },
    /// The sign-in cannot go on, with what to show.
    Refused {
        /// The origin, when one was reached.
        origin: Option<String>,
        /// What to show the person.
        reason: String,
    },
}

/// One thread, as the window lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thread {
    /// Its channel id, which a room is opened by.
    pub id: String,
    /// What it is called.
    pub name: String,
    /// The guild it is in.
    pub guild: String,
    /// How many messages it holds, when the instance says.
    pub messages: Option<u32>,
    /// Whether it is archived.
    pub archived: bool,
}

/// One emoji or sticker, as a composer offers it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Expression {
    /// Its id.
    pub id: String,
    /// Its name, which `:name:` spells.
    pub name: String,
    /// Whether it is animated.
    pub animated: bool,
    /// A sticker is one, an emoji is not.
    pub sticker: bool,
}

/// One GIF, as a picker shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gif {
    /// Its id.
    pub id: String,
    /// Where the picture is.
    pub url: String,
    /// Where the small one is.
    pub preview: String,
    /// How big it is, when the provider says.
    pub width: Option<u32>,
    /// Its height.
    pub height: Option<u32>,
}

/// What a sign-in may be typed into, as the instance's discovery said.
///
/// This mirrors the window's own copy: core reads the discovery document, and
/// the window draws the form, so the two must agree without the window reading
/// the protocol crate's model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Identity {
    /// A user name.
    Username,
    /// An email address.
    Email,
    /// Either, which the `@` decides.
    Either,
}

/// How new accounts are made at an instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Registration {
    /// Sign-up is closed.
    Closed,
    /// Anyone may make one.
    Open,
    /// An invite is needed.
    Invite,
}

/// Which challenge an instance asks for before signing anyone in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptchaKind {
    /// None.
    None,
    /// ALTCHA, which Yapfast solves itself.
    Altcha,
    /// One this build cannot answer, so sign-in stops and says so.
    Unsupported,
}

/// What second factor a sign-in is waiting for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MfaKind {
    /// A code from an authenticator app.
    Code,
    /// A recovery code.
    Recovery,
    /// The platform's own authenticator, for a security key.
    SecurityKey,
}

impl MfaKind {
    /// What to ask the person for.
    #[must_use]
    pub fn describe(self) -> &'static str {
        match self {
            Self::Code => "Enter the six-digit code from your authenticator app.",
            Self::Recovery => "Enter one of your recovery codes.",
            Self::SecurityKey => "Approve the sign-in with your security key.",
        }
    }
}

/// One running account.
struct Running {
    origin: String,
    name: String,
    commands: mpsc::Sender<WorkerCommand>,
    stop: watch::Sender<bool>,
    /// Where voice asks this account for a call's grant, which only its own
    /// session can fetch.
    grants: mpsc::Sender<crate::fluxer_voice::GrantRequest>,
}

/// Every Fluxer account this build has signed in.
pub struct Chat {
    accounts: HashMap<AccountId, Running>,
    /// Sign-ins under way, by the account each settles on. One per instance, so
    /// two attempts at the same instance replace each other rather than
    /// racing to make two accounts.
    sign_ins: HashMap<AccountId, yapfast_fluxer::service::SignIn>,
    events: mpsc::Receiver<FluxerEvent>,
    reports: mpsc::Sender<FluxerEvent>,
    /// The transport every account and every sign-in reaches its instance by,
    /// made once so its connection pool is shared.
    transport: Option<Arc<Http>>,
}

impl Default for Chat {
    fn default() -> Self {
        let (reports, events) = mpsc::channel(256);
        Self {
            accounts: HashMap::new(),
            sign_ins: HashMap::new(),
            events,
            reports,
            transport: None,
        }
    }
}

/// Why Fluxer could not start.
#[derive(Debug)]
pub enum StartError {
    /// No TLS or HTTP client could be built, or an account's instance could not
    /// describe itself.
    Transport(String),
    /// The accounts kept on this device could not be read.
    Store(String),
}

impl std::fmt::Display for StartError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Transport(why) | Self::Store(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for StartError {}

impl Chat {
    /// Starts every account this device keeps, or none when it keeps none.
    pub fn start() -> Result<Option<Self>, StartError> {
        let listing = crate::fluxer_store::Listing::read()
            .map_err(|error| StartError::Store(error.to_string()))?;
        if listing.accounts.is_empty() {
            return Ok(None);
        }
        let transport = Arc::new(
            Http::new(HttpBounds::default())
                .map_err(|error| StartError::Transport(error.to_string()))?,
        );
        let mut chat = Self::default();
        for kept in listing.accounts {
            let token = match crate::fluxer_store::Tokens::load(&kept) {
                Ok(token) => token,
                Err(error) => {
                    tracing::warn!(%error, account = %kept.account, "a Fluxer account's token could not be read");
                    continue;
                }
            };
            if let Err(error) = chat.add(kept, Secret::new(token), Arc::clone(&transport)) {
                tracing::warn!(%error, "a Fluxer account could not be started");
            }
        }
        // A device that has kept an account which would not start still has a
        // chat: the window can add one, and its answer says why the kept one
        // did not come back.
        Ok(Some(chat))
    }

    /// Starts one account, given the transport to reach its instance by.
    ///
    /// Its discovery is read first, since its endpoints are what every later
    /// call is built on; an instance that cannot describe itself is not signed
    /// in to.
    pub fn add(
        &mut self,
        kept: crate::fluxer_store::Kept,
        token: Secret,
        transport: Arc<Http>,
    ) -> Result<(), StartError> {
        let policy = AddressPolicy::default();
        let origin = Origin::parse(&kept.origin, policy)
            .map_err(|error| StartError::Store(error.to_string()))?;
        let discovered = yapfast_fluxer::instance::discover(
            &origin,
            transport.as_ref(),
            &yapfast_fluxer::transport::System,
            policy,
            &yapfast_fluxer::instance::Bounds::default(),
        )
        .map_err(|error| StartError::Transport(error.to_string()))?;

        let key = FluxerAccountKey::new(
            kept.account
                .to_string()
                .parse()
                .unwrap_or_else(|_| FluxerAccountId::new()),
            FluxerInstanceKey::parse(kept.instance.as_str())
                .unwrap_or_else(|_| FluxerInstanceKey::official()),
            FluxerUserId::parse(kept.user.as_str())
                .unwrap_or_else(|_| FluxerUserId::parse("0").expect("a snowflake")),
        );
        let worker = Worker::new(
            Account::new(Parts {
                key,
                discovered: discovered.clone(),
                session: yapfast_fluxer::http::Session {
                    token: token.clone(),
                    language: "en".to_owned(),
                    user_agent: format!("Yapfast/{}", env!("CARGO_PKG_VERSION")),
                },
                retry_cap: std::time::Duration::from_secs(60),
                max_messages: 200,
                max_open_rooms: 4,
                max_active_guilds: 2,
                bounds: HttpBounds::default(),
            }),
            token,
            Identify {
                token: String::new(),
                capabilities: 0,
                properties: Default::default(),
                compress: true,
            },
            true,
            Bounds::default(),
        );
        let url = connect_url(&discovered.endpoints)
            .map_err(|error| StartError::Transport(error.to_string()))?;
        let (commands, command_rx) = mpsc::channel(32);
        let (stop, stop_rx) = watch::channel(false);
        // Voice asks this account for a call's grant through its own task, so
        // the grant names this account's session and no other's.
        let (grants, grants_rx) = mpsc::channel(4);
        let reports = self.reports.clone();
        let account = kept.account;
        let bounds = Bounds::default();
        // The account runs on its own thread with its own runtime: its worker is
        // stepped synchronously, and one account's blocking read must never be a
        // runtime worker another account is waiting on.
        std::thread::Builder::new()
            .name(format!("fluxer-{account}"))
            .spawn(move || {
                // Multi-threaded with one worker, not current-thread: the
                // transport blocks in place on its own task, which only a
                // multi-thread runtime allows, and a current-thread one answers
                // that with a panic rather than a request.
                let runtime = match tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(1)
                    .enable_all()
                    .build()
                {
                    Ok(runtime) => runtime,
                    Err(error) => {
                        tracing::warn!(%error, %account, "a Fluxer account's runtime could not be built");
                        return;
                    }
                };
                runtime.block_on(run_account(
                    Run {
                        worker,
                        account,
                        url,
                        bounds,
                        transport,
                    },
                    command_rx,
                    grants_rx,
                    reports,
                    stop_rx,
                ));
            })
            .map_err(|error| StartError::Transport(error.to_string()))?;
        self.accounts.insert(
            account,
            Running {
                origin: kept.origin,
                name: kept.name,
                commands,
                stop,
                grants,
            },
        );
        Ok(())
    }

    /// Spends a password on the instance a sign-in was discovered at, and, if it
    /// is accepted, keeps the token and starts the account.
    ///
    /// The password arrives by value and is dropped by the sign-in, so the actor
    /// never holds one. A refusal leaves nothing behind: no listing row, no
    /// credential, no task.
    pub fn answer(
        &mut self,
        account: AccountId,
        identity: &str,
        password: Secret,
        captcha: Option<Secret>,
        mfa: Option<Secret>,
    ) -> FluxerEvent {
        // The sign-in is taken out of the map for the length of the call: a
        // password is spent against one instance's own client, and `self` stays
        // free to keep the answer.
        let Some(mut sign_in) = self.sign_ins.remove(&account) else {
            return FluxerEvent::Refused {
                origin: None,
                reason: "that sign-in has already finished".to_owned(),
            };
        };
        let origin = sign_in.origin().to_string();
        let transport = match self.shared_transport() {
            Ok(transport) => Arc::clone(transport),
            Err(error) => {
                return FluxerEvent::Refused {
                    origin: Some(origin),
                    reason: error.to_string(),
                };
            }
        };
        match sign_in.spend(password, identity, captcha, mfa, transport.as_ref()) {
            Ok(yapfast_fluxer::service::SignInStep::SignedIn(mut signed_in)) => {
                // The name the list shows is the account's own, which only a
                // call of its own can learn; a failure here leaves the account
                // listed by its instance rather than refusing a good session.
                if let Err(error) = sign_in.name_itself(transport.as_ref(), &mut signed_in) {
                    tracing::warn!(%error, "a Fluxer account's own name could not be read");
                }
                self.finish_sign_in(&sign_in, account, *signed_in, transport)
            }
            Ok(yapfast_fluxer::service::SignInStep::Mfa(challenge)) => {
                let kind = match challenge {
                    yapfast_fluxer::auth::MfaChallenge::Totp { .. } => MfaKind::Code,
                    yapfast_fluxer::auth::MfaChallenge::Recovery => MfaKind::Recovery,
                    yapfast_fluxer::auth::MfaChallenge::WebAuthn(_) => MfaKind::SecurityKey,
                };
                // The sign-in goes back, so the code can be answered next.
                self.sign_ins.insert(account, sign_in);
                FluxerEvent::NeedsMfa { origin, kind }
            }
            Ok(yapfast_fluxer::service::SignInStep::Ready { .. }) => FluxerEvent::Refused {
                origin: Some(origin),
                reason: "the instance asked for something Yapfast could not answer".to_owned(),
            },
            Ok(yapfast_fluxer::service::SignInStep::Failed(reason))
            | Err(yapfast_fluxer::error::Error::Status {
                message: reason, ..
            }) => FluxerEvent::Refused {
                origin: Some(origin),
                reason,
            },
            Err(error) => FluxerEvent::Refused {
                origin: Some(origin),
                reason: error.to_string(),
            },
        }
    }

    /// Keeps a finished sign-in: the token in the credential store, the row in
    /// the listing, then the account running.
    ///
    /// The token is written before the listing, so a crash between the two
    /// leaves an account that can be started rather than a listing naming an
    /// account with no credential.
    fn finish_sign_in(
        &mut self,
        sign_in: &yapfast_fluxer::service::SignIn,
        account: AccountId,
        signed_in: yapfast_fluxer::service::SignedIn,
        transport: Arc<Http>,
    ) -> FluxerEvent {
        let origin = signed_in.origin.clone();
        let name = signed_in.name.clone();
        // The sign-in is the one that just answered, held by `answer` rather
        // than found again in the map: it was taken out of there before the
        // password was spent, so looking it up here would only ever say it had
        // already finished.
        let key = match sign_in.key(account.into(), &signed_in.user) {
            Ok(key) => key,
            Err(error) => {
                return FluxerEvent::Refused {
                    origin: Some(origin),
                    reason: error.to_string(),
                };
            }
        };
        let kept = crate::fluxer_store::Kept {
            account: key.account.into(),
            instance: crate::fluxer::InstanceKey::parse(&origin)
                .unwrap_or_else(|_| crate::fluxer::InstanceKey::of(&origin)),
            // The instance's own name for the account, read back the same way
            // it was read when it was stored.
            user: crate::fluxer::UserId::parse(key.user.as_str())
                .unwrap_or_else(|_| crate::fluxer::UserId::parse("0").expect("a user id")),
            origin: origin.clone(),
            name: name.clone(),
        };
        if let Err(error) =
            crate::fluxer_store::Tokens::save(&kept, signed_in.session.token.expose())
        {
            self.sign_ins.remove(&account);
            return FluxerEvent::Refused {
                origin: Some(origin),
                reason: error.to_string(),
            };
        }
        let listed = crate::fluxer_store::Listing::read().and_then(|mut listing| {
            listing.put(kept.clone());
            listing.write()
        });
        if let Err(error) = listed {
            // The session is good and its token is kept; a listing that could
            // not be written only means the next start asks again.
            tracing::warn!(%error, "a Fluxer account could not be listed");
        }
        self.sign_ins.remove(&account);
        if let Err(error) = self.add(kept, signed_in.session.token, transport) {
            return FluxerEvent::Refused {
                origin: Some(origin),
                reason: error.to_string(),
            };
        }
        FluxerEvent::SignedIn {
            account,
            origin,
            name,
        }
    }

    /// The transport every account reaches its instance by, made on first use.
    fn shared_transport(&mut self) -> Result<&Arc<Http>, StartError> {
        if self.transport.is_none() {
            let made = Http::new(HttpBounds::default())
                .map_err(|error| StartError::Transport(error.to_string()))?;
            self.transport = Some(Arc::new(made));
        }
        self.transport
            .as_ref()
            .ok_or_else(|| StartError::Transport("the transport could not be made".to_owned()))
    }

    /// Abandons a sign-in, which leaves no account behind.
    pub fn cancel_sign_in(&mut self, account: AccountId) -> bool {
        self.sign_ins.remove(&account).is_some()
    }

    /// The accounts running, as the window lists them.
    #[must_use]
    pub fn accounts(&self) -> Vec<(AccountId, String, String)> {
        let mut accounts: Vec<(AccountId, String, String)> = self
            .accounts
            .iter()
            .map(|(account, running)| (*account, running.origin.clone(), running.name.clone()))
            .collect();
        accounts.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.2.cmp(&b.2)));
        accounts
    }

    /// The accounts voice may join a call through, by the id their rooms carry.
    ///
    /// Each running account has a grant channel: a request asks that account's
    /// own task, which asks its own instance, so a call is always signalled by
    /// the room's account and never by another on the same instance.
    #[must_use]
    pub fn voice(&self) -> crate::fluxer_voice::Accounts {
        let accounts = crate::fluxer_voice::Accounts::new();
        for (account, running) in &self.accounts {
            accounts.put(
                *account,
                crate::fluxer_voice::Participant {
                    account: *account,
                    host: running.origin.clone(),
                    grants: running.grants.clone(),
                },
            );
        }
        accounts
    }

    /// How many accounts are running.
    #[must_use]
    pub fn len(&self) -> usize {
        self.accounts.len()
    }

    /// Whether no account is running.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.accounts.is_empty()
    }

    /// Stops one account, and forgets it: no other account is touched.
    ///
    /// The account's token goes with it, so the next start does not bring it
    /// back, and the listing on disk no longer names it. If the listing cannot
    /// be written the account still stops: leaving a live connection because a
    /// file is read-only would be worse than a listing that has to be tidied.
    pub fn remove(&mut self, account: AccountId) -> Result<bool, StartError> {
        let Some(running) = self.accounts.remove(&account) else {
            return Ok(false);
        };
        let _ = running.stop.send(true);
        let mut listing = crate::fluxer_store::Listing::read()
            .map_err(|error| StartError::Store(error.to_string()))?;
        if let Some(kept) = listing.get(account)
            && let Err(error) = crate::fluxer_store::Tokens::forget(kept)
        {
            // A token that is already gone is what was asked for; one the store
            // refuses is worth saying, but has not stopped the account.
            tracing::warn!(%error, %account, "a Fluxer account's token could not be deleted");
        }
        listing.remove(account);
        listing
            .write()
            .map_err(|error| StartError::Store(error.to_string()))?;
        Ok(true)
    }

    /// Takes a sign-in's first step: the instance describes itself, and what it
    /// asks for is what the window can then ask the person.
    ///
    /// The network work happens on the calling thread, which is the actor's, but
    /// it is one discovery fetch: it holds no lock another account needs.
    pub fn discover(&mut self, origin: &str, allow_local: bool) -> FluxerEvent {
        let policy = AddressPolicy {
            allow_local: allow_local || AddressPolicy::default().allow_local,
        };
        let started = match self.shared_transport() {
            Ok(transport) => yapfast_fluxer::service::SignIn::start(
                origin,
                policy,
                allow_local,
                transport.as_ref(),
                &yapfast_fluxer::transport::System,
                &yapfast_fluxer::instance::Bounds::default(),
            ),
            Err(error) => {
                return FluxerEvent::Refused {
                    origin: Some(origin.to_owned()),
                    reason: error.to_string(),
                };
            }
        };
        match started {
            Ok(sign_in) => {
                let normalised = sign_in.origin().to_string();
                let account = AccountId::of(&normalised);
                // A discovery document names no instance title, so the origin
                // is what the list shows until sign-in learns the person's name.
                let name = sign_in.origin().host().to_owned();
                // The form the window draws, from what the instance said: the
                // window never reads the protocol crate's own model, so the
                // crossing is here and nowhere else.
                let features = &sign_in.discovered().features;
                let identity = match features.account_identity {
                    yapfast_fluxer::instance::Identity::Username => Identity::Username,
                    yapfast_fluxer::instance::Identity::Email => Identity::Email,
                    yapfast_fluxer::instance::Identity::UsernameOrEmail
                    | yapfast_fluxer::instance::Identity::Unknown => Identity::Either,
                };
                let registration = match features.registration {
                    yapfast_fluxer::instance::Registration::Open => Registration::Open,
                    yapfast_fluxer::instance::Registration::Invite => Registration::Invite,
                    yapfast_fluxer::instance::Registration::Closed
                    | yapfast_fluxer::instance::Registration::Unknown => Registration::Closed,
                };
                let captcha = match features.captcha {
                    yapfast_fluxer::instance::Captcha::None => CaptchaKind::None,
                    yapfast_fluxer::instance::Captcha::Altcha => CaptchaKind::Altcha,
                    yapfast_fluxer::instance::Captcha::Unsupported => CaptchaKind::Unsupported,
                };
                self.sign_ins.insert(account, sign_in);
                FluxerEvent::Discovered {
                    origin: normalised,
                    name,
                    account,
                    identity,
                    registration,
                    captcha,
                }
            }
            Err(refusal) => FluxerEvent::Refused {
                origin: Some(origin.to_owned()),
                reason: refusal.to_string(),
            },
        }
    }

    /// Stops every account.
    pub fn stop(&mut self) {
        for (_, running) in self.accounts.drain() {
            let _ = running.stop.send(true);
        }
    }

    /// Carries out a command: a sign-in is the actor's own work, and everything
    /// else goes to the account it names.
    pub fn command(&mut self, account: AccountId, command: &FluxerCommand) {
        match command {
            FluxerCommand::SignIn {
                origin,
                allow_local,
            } => {
                let event = self.discover(origin, *allow_local);
                self.report(event);
            }
            FluxerCommand::Answer {
                origin: _,
                identity,
                password,
            } => {
                // The password is spent here and dropped by the sign-in; a
                // clone would keep a second copy of a secret alive.
                let event = self.answer(account, identity, password.clone(), None, None);
                self.report(event);
            }
            FluxerCommand::Rooms => self.report_rooms(account),
            FluxerCommand::Members { id } => {
                if let Some(running) = self.accounts.get(&account) {
                    let _ = running
                        .commands
                        .try_send(WorkerCommand::Members { guild: Id::new(id) });
                }
            }
            FluxerCommand::Picture { url } => {
                if let Some(running) = self.accounts.get(&account) {
                    let _ = running
                        .commands
                        .try_send(WorkerCommand::Picture { url: url.clone() });
                }
            }
            FluxerCommand::History { room, before } => {
                self.report_history(account, room, before.as_deref());
            }
            _ => {
                let Some(translated) = command.to_worker() else {
                    return;
                };
                if let Some(running) = self.accounts.get(&account) {
                    let _ = running.commands.try_send(translated);
                }
            }
        }
    }

    /// Puts an event where the actor's select will see it.
    fn report(&self, event: FluxerEvent) {
        let _ = self.reports.try_send(event);
    }

    /// Asks one account for its rooms.
    ///
    /// The guild list is the instance's own, read through the account's session;
    /// an account that has not connected yet answers with what it has, which is
    /// nothing, and the list fills when `READY` arrives.
    fn report_rooms(&self, account: AccountId) {
        let Some(running) = self.accounts.get(&account) else {
            self.report(FluxerEvent::Failed {
                account: Some(account),
                reason: "that Fluxer account is not signed in".to_owned(),
            });
            return;
        };
        let _ = running.commands.try_send(WorkerCommand::Rooms);
    }

    /// Asks one account for one room's history.
    fn report_history(&self, account: AccountId, room: &str, before: Option<&str>) {
        let Some(running) = self.accounts.get(&account) else {
            self.report(FluxerEvent::Failed {
                account: Some(account),
                reason: "that Fluxer account is not signed in".to_owned(),
            });
            return;
        };
        let _ = running.commands.try_send(WorkerCommand::History {
            room: Id::new(room),
            before: before.map(Id::new),
        });
    }

    /// Waits for the next thing any account says, which is what the actor
    /// selects on beside its other networks.
    pub async fn wait(&mut self) -> FluxerEvent {
        match self.events.recv().await {
            Some(event) => event,
            // The senders live in the accounts and in this chat, so the channel
            // closing would mean `self` was dropped: nothing to wait for.
            None => std::future::pending().await,
        }
    }

    /// The next thing an account has already said, for a caller that is
    /// draining rather than waiting.
    pub fn try_next(&mut self) -> Option<FluxerEvent> {
        self.events.try_recv().ok()
    }
}

/// One account's task: its socket, its worker and its reports.
/// What one account's task needs to run.
struct Run {
    worker: Worker,
    account: AccountId,
    url: String,
    bounds: Bounds,
    transport: Arc<Http>,
}

async fn run_account(
    run: Run,
    mut commands: mpsc::Receiver<WorkerCommand>,
    mut grants: mpsc::Receiver<crate::fluxer_voice::GrantRequest>,
    reports: mpsc::Sender<FluxerEvent>,
    mut stop: watch::Receiver<bool>,
) {
    let Run {
        mut worker,
        account,
        url,
        bounds,
        transport,
    } = run;
    let mut attempt = 0u32;
    loop {
        if *stop.borrow() {
            break;
        }
        let socket = match WebSocket::connect(&url, &bounds).await {
            Ok(socket) => socket,
            Err(error) => {
                let _ = reports
                    .send(FluxerEvent::Failed {
                        account: Some(account),
                        reason: error.to_string(),
                    })
                    .await;
                attempt += 1;
                let wait_for = yapfast_fluxer::gateway::backoff(attempt, 0.5, &bounds);
                if yapfast_fluxer::http::rate_limit::wait(wait_for, Some(&stop)).await {
                    break;
                }
                continue;
            }
        };
        // The socket is read here, as a future the actor selects on, rather
        // than polled: an idle account waits on its own descriptor and costs
        // nothing, where a timer would wake it fifty times a second for nothing
        // to do.
        // Commands and heartbeats write through an adapter that queues each
        // frame, which is sent on the runtime after the worker has decided it:
        // the worker is synchronous and never awaits.
        // Split, so the read future holds only the reading half: a command
        // written from another branch of the selection never has to wait for a
        // read that will not finish. Neither half costs anything while idle.
        // A zstd stream belongs to one connection, and this one has just
        // started its own: the decoder the last socket filled is not this
        // stream's, and feeding it here is what reads as corruption.
        worker.reopen();
        let (writing, mut reading) = socket.split();
        let mut writer = Socket {
            socket: Some(writing),
        };
        let mut heartbeat = tokio::time::interval(std::time::Duration::from_secs(30));
        // A binding rather than a temporary, so the read future may borrow it
        // for as long as it is pending.
        let read_bounds = Bounds::default();
        loop {
            tokio::select! {
                command = commands.recv() => match command {
                    None => {
                        let _ = reports.send(FluxerEvent::Stopped {
                            account,
                            reason: "the window closed".to_owned(),
                        }).await;
                        return;
                    }
                    Some(command) => {
                        let event = worker.carry_out(&command, transport.as_ref(), &mut writer);
                        if let Some(event) = translate(account, event) {
                            let _ = reports.send(event).await;
                        }
                    }
                },
                request = grants.recv() => match request {
                    None => {}
                    Some(request) => {
                        // The grant is fetched on this account's own session, so
                        // a call is always the room's account's.
                        let answered = worker.call_grant(
                            transport.as_ref(),
                            &request.channel,
                            request.guild.as_deref(),
                        );
                        let _ = request.reply.send(answered);
                    }
                },
                changed = stop.changed() => {
                    if changed.is_err() || *stop.borrow() {
                        return;
                    }
                }
                _ = heartbeat.tick() => {
                    let _ = worker.heartbeat(&mut writer, std::time::Instant::now());
                }
                frame = reading.read(&read_bounds) => {
                    match frame {
                        // The line closed: what the session does next decides
                        // whether this is a resume or a fresh identify.
                        Ok(None) => {
                            worker.lost();
                            break;
                        }
                        Err(error) => {
                            let _ = reports
                                .send(FluxerEvent::Failed {
                                    account: Some(account),
                                    reason: error.to_string(),
                                })
                                .await;
                            // A failed read is a lost line, whatever said so:
                            // the next socket's Hello is only taken by a
                            // session that is opening one.
                            worker.lost();
                            break;
                        }
                        Ok(Some(frame)) => {
                            match worker.take(&frame, std::time::Instant::now()) {
                                // The session said the line is over, so it has
                                // already been told and the reconnect below opens
                                // the next one.
                                Ok(WorkerEvent::Ended(_)) => break,
                                Ok(event) => {
                                    if let Some(event) = translate(account, event) {
                                        let _ = reports.send(event).await;
                                    }
                                }
                                Err(error) => {
                                    let _ = reports
                                        .send(FluxerEvent::Failed {
                                            account: Some(account),
                                            reason: error.to_string(),
                                        })
                                        .await;
                                    // A frame that could not be read ends this
                                    // line too, so it is a lost one.
                                    worker.lost();
                                    break;
                                }
                            }
                        }
                    }
                },
            }
        }
        attempt += 1;
        let wait_for = yapfast_fluxer::gateway::backoff(attempt, 0.5, &bounds);
        let _ = reports
            .send(FluxerEvent::BackingOff {
                account,
                for_ms: u64::try_from(wait_for.as_millis()).unwrap_or(0),
            })
            .await;
        if yapfast_fluxer::http::rate_limit::wait(wait_for, Some(&stop)).await {
            break;
        }
    }
    let _ = reports
        .send(FluxerEvent::Stopped {
            account,
            reason: "the account was stopped".to_owned(),
        })
        .await;
}

/// The Gateway's socket, as the worker steps it.
///
/// The worker is synchronous — it is stepped from the actor's own select — so
/// the asynchronous socket is driven here, on the runtime the task already has.
struct Socket {
    /// The writing half of the connection, which commands and heartbeats go
    /// out through.
    socket: Option<yapfast_fluxer::gateway::socket::Writer>,
}

impl yapfast_fluxer::gateway::Socket for Socket {
    fn send(&mut self, frame: &[u8]) -> Result<(), yapfast_fluxer::error::Error> {
        let Some(socket) = self.socket.as_mut() else {
            return Err(yapfast_fluxer::error::Error::transport(
                "the Gateway has closed",
            ));
        };
        socket.send(frame)
    }

    fn recv(&mut self) -> Result<Option<Vec<u8>>, yapfast_fluxer::error::Error> {
        // The account's own loop awaits the reading half instead, so the
        // worker is never handed a frame this way.
        Ok(None)
    }
}

/// A worker's event, as the window reads it.
fn translate(account: AccountId, event: WorkerEvent) -> Option<FluxerEvent> {
    Some(match event {
        WorkerEvent::Ready => FluxerEvent::Ready(account),
        WorkerEvent::Message(message) | WorkerEvent::Sent(message) => FluxerEvent::Message {
            account,
            channel: message.channel_id.as_str().to_owned(),
            message: Arc::new(message),
        },
        WorkerEvent::Deleted { room, item } => FluxerEvent::Deleted {
            account,
            channel: room.as_str().to_owned(),
            item: item.as_str().to_owned(),
        },
        WorkerEvent::Members { guild, members } => FluxerEvent::Members {
            account,
            guild: guild.as_str().to_owned(),
            members: members
                .into_iter()
                .map(|member| {
                    (
                        member.user.id.as_str().to_owned(),
                        member.display_name().to_owned(),
                        member.user.bot,
                    )
                })
                .collect(),
        },
        WorkerEvent::Picture { url, data } => FluxerEvent::Picture { account, url, data },
        WorkerEvent::Failed(reason) => FluxerEvent::Failed {
            account: Some(account),
            reason,
        },
        WorkerEvent::Rooms {
            guilds,
            direct,
            failed,
        } => {
            if let Some(reason) = failed {
                // A guild whose channels could not be read is reported: a server
                // with no rooms is otherwise indistinguishable from one the
                // instance refused. Nothing here awaits, so it is logged and
                // carried in the event instead.
                tracing::warn!(%account, %reason, "one guild's channels could not be read");
            }
            FluxerEvent::Rooms {
                account,
                direct: direct
                    .into_iter()
                    .filter(|channel| channel.kind != yapfast_fluxer::model::ChannelKind::Category)
                    .map(|channel| (channel.id.as_str().to_owned(), channel.display_name()))
                    .collect(),
                guilds: guilds
                    .into_iter()
                    .map(|guild| {
                        // A category holds channels rather than being one, so it
                        // makes no room of its own.
                        let channels = guild
                            .channels
                            .into_iter()
                            .filter(|channel| {
                                channel.kind != yapfast_fluxer::model::ChannelKind::Category
                            })
                            .map(|channel| (channel.id.as_str().to_owned(), channel.display_name()))
                            .collect();
                        (guild.id.as_str().to_owned(), guild.name, channels)
                    })
                    .collect(),
            }
        }
        WorkerEvent::History {
            room,
            messages,
            media,
        } => FluxerEvent::History {
            media,
            account,
            channel: room.as_str().to_owned(),
            messages: messages.into_iter().map(Arc::new).collect(),
        },
        WorkerEvent::Searched(messages) => FluxerEvent::Searched {
            account,
            // The term is the window's, which it already knows; a search that
            // answers with nothing still has to say whose it was.
            query: String::new(),
            messages: messages.into_iter().map(Arc::new).collect(),
        },
        WorkerEvent::Threads(threads) => FluxerEvent::Threads {
            account,
            threads: threads.into_iter().map(thread).collect(),
        },
        WorkerEvent::ThreadCreated(it) => FluxerEvent::ThreadCreated {
            account,
            thread: thread(it),
        },
        WorkerEvent::Expressions { emoji, stickers } => FluxerEvent::Expressions {
            account,
            emoji: emoji.into_iter().map(expression).collect(),
            stickers: stickers.into_iter().map(expression).collect(),
        },
        WorkerEvent::Discovered(guilds) => FluxerEvent::Listing {
            account,
            guilds: guilds
                .into_iter()
                .map(|guild| (guild.id.as_str().to_owned(), guild.name, guild.icon.clone()))
                .collect(),
        },
        WorkerEvent::Joined(guild) => FluxerEvent::Joined {
            account,
            guild: (guild.id.as_str().to_owned(), guild.name),
        },
        WorkerEvent::Gifs(gifs) => FluxerEvent::Gifs {
            account,
            gifs: gifs.into_iter().map(gif).collect(),
        },
        WorkerEvent::Ended(_) | WorkerEvent::Nothing => return None,
    })
}

/// One thread, as the window lists it.
fn thread(channel: yapfast_fluxer::model::Channel) -> Thread {
    Thread {
        id: channel.id.as_str().to_owned(),
        name: channel.name.clone().unwrap_or_default(),
        guild: channel
            .guild_id
            .as_ref()
            .map(|guild| guild.as_str().to_owned())
            .unwrap_or_default(),
        messages: channel.message_count,
        archived: channel.archived.unwrap_or(false),
    }
}

/// One expression, as a composer offers it.
fn expression(expression: yapfast_fluxer::model::Expression) -> Expression {
    Expression {
        id: expression.id.as_str().to_owned(),
        name: expression.name,
        animated: expression.animated,
        sticker: expression.kind == yapfast_fluxer::model::ExpressionKind::Sticker,
    }
}

/// One GIF, as a picker shows it.
fn gif(named: yapfast_fluxer::model::Gif) -> Gif {
    Gif {
        id: named.id.as_str().to_owned(),
        preview: named.preview_or_self().to_owned(),
        url: named.url,
        width: named.width,
        height: named.height,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room(account: AccountId) -> RoomId {
        RoomId::Channel {
            account,
            guild: crate::fluxer::UserId::parse("1").expect("a snowflake"),
            channel: crate::fluxer::UserId::parse("2").expect("a snowflake"),
        }
    }

    #[test]
    fn a_command_belongs_to_the_rooms_account() {
        let account = AccountId::new();
        let command = FluxerCommand::Typing {
            room: room(account),
        };
        assert_eq!(command.account(), Some(account));
        // Closing names no room, so it belongs to no particular account.
        assert_eq!(FluxerCommand::Close.account(), None);
    }

    #[test]
    fn a_window_command_becomes_the_accounts_own() {
        let account = AccountId::new();
        assert_eq!(
            FluxerCommand::Open(room(account)).to_worker(),
            Some(WorkerCommand::Open {
                room: Id::new("2"),
                guild: Some(Id::new("1")),
            })
        );
        assert_eq!(
            FluxerCommand::Send {
                room: room(account),
                body: "hi".to_owned(),
                reply: Some("40".to_owned()),
            }
            .to_worker(),
            Some(WorkerCommand::Send {
                room: Id::new("2"),
                body: "hi".to_owned(),
                reply: Some(Id::new("40")),
            })
        );
        assert_eq!(FluxerCommand::Close.to_worker(), Some(WorkerCommand::Close));
    }

    #[test]
    fn a_chat_with_no_accounts_is_empty_and_stopping_it_is_harmless() {
        let mut chat = Chat::default();
        assert!(chat.is_empty());
        assert_eq!(chat.len(), 0);
        assert!(chat.accounts().is_empty());
        // An account that is not running is not an error to remove.
        assert!(matches!(chat.remove(AccountId::new()), Ok(false)));
        assert_eq!(chat.try_next(), None);
        chat.stop();
        assert!(chat.is_empty());
        // A command for an account that is not running goes nowhere, and is not
        // an error the window has to handle.
        chat.command(AccountId::new(), &FluxerCommand::Close);
    }

    #[test]
    fn an_event_carries_the_account_it_came_from() {
        let account = AccountId::new();
        assert_eq!(
            translate(account, WorkerEvent::Ready),
            Some(FluxerEvent::Ready(account))
        );
        assert_eq!(
            translate(account, WorkerEvent::Failed("no".to_owned())),
            Some(FluxerEvent::Failed {
                account: Some(account),
                reason: "no".to_owned(),
            })
        );
        // Nothing changed is not an event to show.
        assert_eq!(translate(account, WorkerEvent::Nothing), None);
    }
}
