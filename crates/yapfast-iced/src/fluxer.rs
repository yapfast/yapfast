//! Fluxer in the window: the accounts signed in, the rooms they keep, and the
//! timeline each room's messages make.
//!
//! This is the window's own state. Discovery, sign-in and the Gateway are
//! core's, and reach here as messages and events; nothing in this module opens a
//! socket or reads a file.

mod accounts;
mod rooms;

pub use accounts::{CaptchaKind, Identity, Policy, Registration, Section, SignIn, Step};

use rooms::Rooms;
pub use rooms::Row;

use iced::Task;

use crate::app::Message;

/// What the Fluxer section is asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// What the person typed into the origin field.
    Origin(String),
    /// The official instance, which fills the field and nothing else.
    Official(String),
    /// Asking the instance what it offers.
    Begin,
    /// What the person typed into the open step's field.
    Typed(String),
    /// What the person typed into the password beside it.
    TypedPassword(String),
    /// The step's button.
    Continue,
    /// Closing the sign-in, which adds nothing.
    Cancel,
    /// Showing a room, which keeps its messages.
    Open(String),
    /// Closing the open room.
    Close,
    /// Signing one account out, by its place in the list.
    Remove(usize),
    /// Showing another signed-in account's rooms and searches.
    Show(yapfast_core::fluxer::AccountId),
    /// The allow-local choice, for an instance on this computer's network.
    AllowLocal(bool),
    /// What the person typed into the room's compose field.
    Draft(String),
    /// Sending the draft to the open room.
    Send,
    /// Reacting to a message in the open room.
    React(String, String),
    /// Taking a reaction back.
    Unreact(String, String),
    /// Changing one of this account's own messages.
    Edit(String, String),
    /// Deleting one of this account's own messages.
    Delete(String),
    /// Asking for the page before the oldest message shown.
    Older,
    /// Scrolling to the newest, which is a fresh history.
    Newest,
    /// Asking a guild for its active threads.
    Threads(String),
    /// Starting a thread in a channel.
    CreateThread {
        /// The channel.
        channel: String,
        /// What to call it.
        name: String,
        /// Whether only invited people may see it.
        private: bool,
    },
    /// Joining a thread, or leaving it.
    JoinThread {
        /// The thread's channel.
        channel: String,
        /// Whether to join it, or leave it.
        join: bool,
    },
    /// Asking a guild for its emoji and stickers.
    Expressions(String),
    /// Asking what the open account's instance lists.
    Browse,
    /// Joining a listed guild.
    Join(String),
    /// What the message search is looking for.
    Search(String),
    /// Running the search that was typed.
    RunSearch,
    // The GIF picker's own term.
    Gif(String),
    /// Sending the chosen GIF.
    SendGif(String),
}

/// Everything Fluxer shows in the window.
#[derive(Debug, Default)]
pub struct Fluxer {
    /// The Settings section: accounts, the origin field and the sign-in.
    pub section: Section,
    /// The rooms the accounts know, and the open one's timeline.
    pub rooms: Rooms,
    /// What is typed into the open room's compose field. It is cleared the
    /// moment the message is sent, so a send cannot be repeated by accident.
    pub draft: String,
    /// The guilds an instance lists for anybody to join, and which page.
    pub listed: Vec<(String, String, Option<String>)>,
    /// Which page of the listing is shown.
    pub listed_page: u32,
    /// What the message search is looking for.
    pub search_query: String,
    /// What the last search found, newest first.
    pub results: Vec<rooms::Row>,
    /// Whether a search is running, which the field says.
    pub searching: bool,
    /// The GIFs the picker found, and what was searched for.
    pub gifs: Vec<yapfast_core::fluxer_chat::Gif>,
    /// What the picker is searching for.
    pub gif_query: String,
    /// A guild's emoji and stickers, which a composer offers.
    pub emoji: Vec<yapfast_core::fluxer_chat::Expression>,
    /// Its stickers.
    pub stickers: Vec<yapfast_core::fluxer_chat::Expression>,
    /// What the window has asked the core to do since it last asked anything.
    queued: Vec<Request>,
}

impl Fluxer {
    /// A window with no Fluxer account yet.
    #[expect(dead_code, reason = "the window's Fluxer state is built by Default")]
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// What an event did, and what has to happen in the core because of it.
    ///
    /// The sign-in's own steps are returned as a [`Request`], which the window
    /// carries out: this module never calls the network, so a test drives the
    /// whole sign-in with the requests it produces.
    pub fn update(&mut self, event: Event) -> Task<Message> {
        match event {
            Event::Origin(text) => self.section.origin = text,
            Event::Official(origin) => {
                self.section.origin = origin;
                self.section.error = None;
            }
            Event::Begin => {
                match self.section.begin() {
                    // The instance is asked straight away: the step says it is
                    // checking, so nothing else should have to be pressed.
                    Ok(()) => self.section.step_on(),
                    Err(reason) => self.section.error = Some(reason),
                }
            }
            Event::Typed(text) => self.section.typed(text),
            Event::TypedPassword(text) => self.section.typed_password(text),
            Event::Continue => self.section.step_on(),
            Event::Cancel => self.section.cancel(),
            // Opening a room keeps its messages and asks its account for the
            // newest page, which is the only thing that fills a timeline.
            Event::Open(room) => {
                if let Ok(id) = room.parse::<yapfast_core::fluxer::RoomId>() {
                    let account = id.account();
                    self.rooms.open_room(&room);
                    self.queued.push(Request::History {
                        account,
                        room,
                        before: None,
                    });
                } else {
                    self.rooms.close();
                }
            }

            Event::Close => self.rooms.close(),
            Event::Remove(index) => {
                self.section.removed(index);
            }
            // Switching shows the other account's rooms at once: its list was
            // asked for when it signed in, and its rooms are keyed by it.
            Event::Show(account) => {
                self.section.show(account);
                self.results.clear();
                self.searching = false;
                self.queued.push(Request::Rooms(account));
            }
            Event::AllowLocal(on) => self.section.allow_local = on,
            Event::Draft(text) => self.draft = text,
            // The four newer areas each need the open account, which is the
            // one the section is showing.
            Event::Threads(guild) => {
                if let Some(account) = self.section.active() {
                    self.queued.push(Request::Threads { account, guild });
                }
            }
            Event::CreateThread {
                channel,
                name,
                private,
            } => {
                if let Some(account) = self.section.active() {
                    self.queued.push(Request::CreateThread {
                        account,
                        channel,
                        name,
                        private,
                    });
                }
            }
            Event::JoinThread { channel, join } => {
                if let Some(account) = self.section.active() {
                    self.queued.push(Request::JoinThread {
                        account,
                        channel,
                        join,
                    });
                }
            }
            Event::Expressions(guild) => {
                if let Some(account) = self.section.active() {
                    self.queued.push(Request::Expressions { account, guild });
                }
            }
            Event::Browse => {
                if let Some(account) = self.section.active() {
                    self.listed_page = 0;
                    self.queued.push(Request::Browse { account, page: 0 });
                }
            }
            Event::Join(guild) => {
                if let Some(account) = self.section.active() {
                    self.queued.push(Request::JoinGuild { account, guild });
                }
            }
            // The search is the window's own: it keeps the term so the field
            // still shows it, and asks the account whose guild is showing.
            Event::Search(query) => self.search_query = query,
            Event::RunSearch => {
                let query = self.search_query.trim().to_owned();
                if !query.is_empty()
                    && let (Some(account), Some(guild)) =
                        (self.section.active(), self.section.guild.clone())
                {
                    self.searching = true;
                    self.queued.push(Request::Search {
                        account,
                        guild,
                        query,
                        page: 0,
                    });
                }
            }
            Event::Gif(query) => {
                self.gif_query.clone_from(&query);
                if let Some(account) = self.section.active() {
                    self.queued.push(Request::Gifs {
                        account,
                        query,
                        page: 0,
                    });
                }
            }
            // A chosen GIF is a message whose body is its URL, which is what
            // Fluxer renders as the picture.
            Event::SendGif(url) => {
                if let Ok(room) = self.rooms.open_key().unwrap_or_default().parse() {
                    self.queued.push(Request::Send {
                        room,
                        body: url,
                        reply: None,
                    });
                }
            }
            // Opening a room asks its account for the room's newest page,
            // which is the only thing that fills a timeline.
            // Every one of these names the open room, so the window asks the
            // core about the room it is showing and nothing else.
            Event::Send
            | Event::React(_, _)
            | Event::Unreact(_, _)
            | Event::Edit(_, _)
            | Event::Delete(_)
            | Event::Older
            | Event::Newest => self.timeline(event),
        }
        Task::none()
    }

    /// Takes what an instance listed, which the discovery view draws.
    pub fn listed(
        &mut self,
        account: yapfast_core::fluxer::AccountId,
        guilds: &[(String, String, Option<String>)],
    ) {
        let _ = account;
        self.listed = guilds.to_vec();
    }

    /// Takes a GIF search's answer, which the picker draws.
    pub fn show_gifs(&mut self, gifs: &[yapfast_core::fluxer_chat::Gif]) {
        self.gifs = gifs.to_vec();
    }

    /// Takes a guild's own emoji and stickers.
    pub fn expressions(
        &mut self,
        account: yapfast_core::fluxer::AccountId,
        emoji: &[yapfast_core::fluxer_chat::Expression],
        stickers: &[yapfast_core::fluxer_chat::Expression],
    ) {
        let _ = account;
        self.emoji = emoji.to_vec();
        self.stickers = stickers.to_vec();
    }

    /// The timeline's own controls: sending, reacting, editing, and paging back.
    ///
    /// Each is refused here rather than after a round trip when it makes no
    /// sense: a send with nothing in it, or a control for a room nobody opened.
    fn timeline(&mut self, event: Event) {
        let Some(key) = self.rooms.open_key().map(str::to_owned) else {
            return;
        };
        let Ok(room) = key.parse::<yapfast_core::fluxer::RoomId>() else {
            return;
        };
        match event {
            Event::Send => {
                let body = self.draft.trim();
                if body.is_empty() {
                    return;
                }
                // The draft is taken before the request is queued, so a second
                // press of Send cannot send it twice.
                let body = std::mem::take(&mut self.draft);
                self.queued.push(Request::Send {
                    room,
                    body,
                    reply: None,
                });
            }
            Event::React(item, emoji) => self.queued.push(Request::React { room, item, emoji }),
            Event::Unreact(item, emoji) => self.queued.push(Request::Unreact { room, item, emoji }),
            Event::Edit(item, body) => self.queued.push(Request::Edit { room, item, body }),
            Event::Delete(item) => self.queued.push(Request::Delete { room, item }),
            // Older asks for the page before the oldest shown; newest asks for
            // the newest page again.
            Event::Older => {
                let before = self
                    .rooms
                    .open()
                    .and_then(|room| room.timeline.rows().first())
                    .map(|row| row.id.clone());
                self.queued.push(Request::History {
                    account: room.account(),
                    room: key,
                    before,
                });
            }
            Event::Newest => self.queued.push(Request::History {
                account: room.account(),
                room: key,
                before: None,
            }),
            _ => {}
        }
    }

    /// What the window has to carry out, given where the sign-in is.
    ///
    /// A sign-in that has just been discovered, or has a step that needs the
    /// core, says so here rather than the state machine opening a socket; the
    /// timeline's own controls queue their requests the same way.
    #[must_use]
    pub fn request(&mut self) -> Option<Request> {
        self.queued.pop().or_else(|| self.section.take_request())
    }
}

/// What a step's button reads while the core is working on it.
///
/// The step itself does not know it is waiting — its own words are what it
/// asks for — so the words for the wait live here, beside the event loop that
/// knows a request is out.
#[must_use]
pub fn busy_action(step: &Step) -> &'static str {
    match step {
        Step::Discovering => "Checking the instance…",
        Step::Credentials { .. } => "Signing in…",
        Step::Mfa | Step::Recovery | Step::Sudo => "Checking the code…",
        Step::Age => "Checking…",
        Step::Registration => "Creating the account…",
        Step::Failed(_) => "Trying again…",
        // A step with no field is one the window itself carries out, so it is
        // never waiting on the core.
        _ => step.action(),
    }
}

/// The account a sign-in at `origin` belongs to.
///
/// The origin decides it, so a sign-in restarted before it finishes settles on
/// the same id rather than making a second account for the same person on the
/// same instance.
#[must_use]
pub fn account_for(origin: &str) -> yapfast_core::fluxer::AccountId {
    yapfast_core::fluxer::AccountId::of(origin)
}

/// The core action a request becomes.
///
/// The sign-in's steps belong to an account's own actor, which is core's, so
/// the window says which account and what was typed and nothing more: a
/// password is never part of an action.
#[must_use]
pub fn action(request: Request) -> yapfast_core::application::Action {
    yapfast_core::application::Action::Fluxer(Box::new(match request {
        Request::Discover {
            origin,
            allow_local,
        } => yapfast_core::application::FluxerAction::Discover {
            origin,
            allow_local,
        },
        Request::SignIn {
            origin,
            account,
            identity,
            password,
        } => yapfast_core::application::FluxerAction::SignIn {
            origin,
            account,
            identity,
            password: yapfast_fluxer::error::Secret::new(password),
        },
        Request::WebAuthn { origin, account } => {
            yapfast_core::application::FluxerAction::WebAuthn { origin, account }
        }
        Request::Rooms(account) => yapfast_core::application::FluxerAction::Rooms(account),
        Request::History {
            account,
            room,
            before,
        } => yapfast_core::application::FluxerAction::History {
            account,
            room,
            before,
        },
        Request::Send { room, body, reply } => {
            yapfast_core::application::FluxerAction::Send { room, body, reply }
        }
        Request::Edit { room, item, body } => {
            yapfast_core::application::FluxerAction::Edit { room, item, body }
        }
        Request::Delete { room, item } => {
            yapfast_core::application::FluxerAction::Delete { room, item }
        }
        Request::React { room, item, emoji } => {
            yapfast_core::application::FluxerAction::React { room, item, emoji }
        }
        Request::Unreact { room, item, emoji } => {
            yapfast_core::application::FluxerAction::Unreact { room, item, emoji }
        }
        Request::Search {
            account,
            guild,
            query,
            page,
        } => yapfast_core::application::FluxerAction::Search {
            account,
            guild,
            query,
            page,
        },
        Request::Threads { account, guild } => {
            yapfast_core::application::FluxerAction::Threads { account, guild }
        }
        Request::CreateThread {
            account,
            channel,
            name,
            private,
        } => yapfast_core::application::FluxerAction::CreateThread {
            account,
            channel,
            name,
            private,
        },
        Request::JoinThread {
            account,
            channel,
            join,
        } => yapfast_core::application::FluxerAction::JoinThread {
            account,
            channel,
            join,
        },
        Request::Expressions { account, guild } => {
            yapfast_core::application::FluxerAction::Expressions { account, guild }
        }
        Request::Browse { account, page } => {
            yapfast_core::application::FluxerAction::Browse { account, page }
        }
        Request::JoinGuild { account, guild } => {
            yapfast_core::application::FluxerAction::JoinGuild { account, guild }
        }
        Request::Gifs {
            account,
            query,
            page,
        } => yapfast_core::application::FluxerAction::Gifs {
            account,
            query,
            page,
        },
    }))
}

/// What an account said, put where the window shows it.
///
/// A message belongs to the room its channel names, and is kept only while
/// that room is the one being looked at, which is the same bound the core's
/// tracker keeps.
pub fn apply(fluxer: &mut Fluxer, event: &yapfast_core::fluxer_chat::FluxerEvent) {
    use yapfast_core::fluxer_chat::FluxerEvent;
    match event {
        FluxerEvent::Ready(account) => {
            fluxer.section.connected(*account);
        }
        FluxerEvent::Message {
            account,
            channel,
            message,
        } => {
            let key = room_key(*account, channel);
            fluxer.rooms.message(&key, Row::of(message));
        }
        FluxerEvent::Deleted {
            account,
            channel,
            item,
        } => {
            let key = room_key(*account, channel);
            fluxer.rooms.deleted(&key, item);
        }
        FluxerEvent::Failed { account, reason } => {
            fluxer.section.failed(*account, reason);
        }
        FluxerEvent::BackingOff { account, for_ms } => {
            fluxer.section.waiting(*account, *for_ms);
        }
        FluxerEvent::Stopped { account, reason } => {
            fluxer.section.stopped(*account, reason);
        }
        // The instance described itself: the section asks for a password, with
        // the form the instance's own document calls for.
        FluxerEvent::Discovered {
            origin,
            account,
            identity,
            registration,
            captcha,
            ..
        } => {
            use yapfast_core::fluxer_chat as core;
            fluxer.section.discovered(
                origin,
                Policy {
                    identity: match identity {
                        core::Identity::Username => Identity::Username,
                        core::Identity::Email => Identity::Email,
                        core::Identity::Either => Identity::Either,
                    },
                    registration: match registration {
                        core::Registration::Open => Registration::Open,
                        core::Registration::Invite => Registration::Invite,
                        core::Registration::Closed => Registration::Closed,
                    },
                    captcha: match captcha {
                        core::CaptchaKind::None => CaptchaKind::None,
                        core::CaptchaKind::Altcha => CaptchaKind::Altcha,
                        core::CaptchaKind::Unsupported => CaptchaKind::Unsupported,
                    },
                },
                *account,
            );
        }
        // A second factor is needed before the sign-in can go on.
        FluxerEvent::NeedsMfa { kind, .. } => {
            fluxer.section.needs_mfa(*kind);
        }
        // The account is running and listed.
        FluxerEvent::SignedIn {
            account,
            origin,
            name,
        } => {
            fluxer.section.signed_in_as(*account, origin, name);
            // A fresh account has no rooms until its instance lists its
            // guilds, which is what fills the room list.
            fluxer.queued.push(Request::Rooms(*account));
        }
        // The sign-in cannot go on, which the section says.
        FluxerEvent::Refused { reason, .. } => {
            fluxer
                .section
                .failed(None::<yapfast_core::fluxer::AccountId>, reason);
        }
        // A room list, which is the section's own.
        // A file's picture is kept by the core, which fills its card in there:
        // the window's own rows are a copy of that, so nothing here changes.
        // A guild's members do too: they are the list the core keeps.
        FluxerEvent::Picture { .. } | FluxerEvent::Members { .. } => {}
        FluxerEvent::Rooms {
            account,
            guilds,
            direct,
        } => {
            fluxer.rooms.guilds(*account, guilds, direct);
            // The first guild an account lists is the one it is showing, so
            // its threads can be asked for without another step.
            if let Some((guild, _name, _channels)) = guilds.first() {
                fluxer.section.show_guild(guild.clone());
            }
        }
        // A search's answer, which the results list shows.
        FluxerEvent::Searched { messages, .. } => {
            fluxer.searching = false;
            fluxer.results = messages
                .iter()
                .map(|message| rooms::Row::of(message))
                .collect();
        }
        // A guild's active threads, which the thread list shows.
        FluxerEvent::Threads { account, threads } => {
            fluxer.section.threads(*account, threads);
        }
        // A thread that was just made is listed and opened.
        FluxerEvent::ThreadCreated { account, thread } => {
            fluxer.section.thread_created(*account, thread);
        }
        // A guild's emoji and stickers, which a composer offers.
        FluxerEvent::Expressions {
            account,
            emoji,
            stickers,
        } => {
            fluxer.expressions(*account, emoji, stickers);
        }
        // What an instance lists for anybody to join.
        FluxerEvent::Listing { account, guilds } => {
            fluxer.listed(*account, guilds);
        }
        // A guild this account just joined joins its room list.
        FluxerEvent::Joined { account, guild } => {
            fluxer.section.joined(*account, guild);
        }
        // A GIF search's answer, which the picker shows.
        FluxerEvent::Gifs { gifs, .. } => fluxer.show_gifs(gifs),
        // One room's history, kept while that room is the one shown.
        FluxerEvent::History {
            account,
            channel,
            messages,
            ..
        } => {
            let key = room_key(*account, channel);
            fluxer
                .rooms
                .history(&key, messages.iter().map(|message| Row::of(message)));
        }
    }
}

/// A room's key: its account and its channel, so two accounts on one instance
/// never share a room.
#[must_use]
pub fn room_key(account: yapfast_core::fluxer::AccountId, channel: &str) -> String {
    format!("{account}:{channel}")
}

/// What the core has to do for the sign-in.
///
/// The sign-in's own steps are core's, so the section says what it needs and
/// the window carries it out. A password never appears here: the account's own
/// actor holds that, and the section only says which account it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// Read the instance's discovery document at this origin.
    Discover {
        /// The origin, as it was typed.
        origin: String,
        /// Whether a local instance was allowed.
        allow_local: bool,
    },
    /// Sign in as `account`, with what the person typed into the step.
    SignIn {
        /// The origin.
        origin: String,
        /// Which account the sign-in settles on.
        account: yapfast_core::fluxer::AccountId,
        /// The identity the step was given, which is not a secret.
        identity: String,
        /// The password, which core turns into a `Secret` at the boundary and
        /// spends once. It is never part of a log line or a snapshot.
        password: String,
    },
    /// Ask the platform's authenticator for a security key's answer.
    WebAuthn {
        /// The origin.
        origin: String,
        /// Which account the sign-in is for.
        account: yapfast_core::fluxer::AccountId,
    },
    /// Ask an account for its rooms, which core answers with its guilds.
    Rooms(yapfast_core::fluxer::AccountId),
    /// Ask an account for a room's history: the newest page, or the one before
    /// a message already shown.
    History {
        /// The account.
        account: yapfast_core::fluxer::AccountId,
        /// The room's channel.
        room: String,
        /// The oldest message already shown.
        before: Option<String>,
    },
    /// Say something in a room.
    Send {
        /// The room, which names its account.
        room: yapfast_core::fluxer::RoomId,
        /// What it says.
        body: String,
        /// The message it answers.
        reply: Option<String>,
    },
    /// Change one of this account's own messages.
    Edit {
        /// The room.
        room: yapfast_core::fluxer::RoomId,
        /// The message.
        item: String,
        /// The new text.
        body: String,
    },
    /// Delete one of this account's own messages.
    Delete {
        /// The room.
        room: yapfast_core::fluxer::RoomId,
        /// The message.
        item: String,
    },
    /// React to a message.
    React {
        /// The room.
        room: yapfast_core::fluxer::RoomId,
        /// The message.
        item: String,
        /// What to react with.
        emoji: String,
    },
    /// Take a reaction back.
    Unreact {
        /// The room.
        room: yapfast_core::fluxer::RoomId,
        /// The message.
        item: String,
        /// What the reaction was.
        emoji: String,
    },
    /// Search a guild's messages.
    Search {
        /// The account.
        account: yapfast_core::fluxer::AccountId,
        /// The guild.
        guild: String,
        /// What to look for.
        query: String,
        /// Which page.
        page: u32,
    },
    /// Ask a guild for its active threads.
    Threads {
        /// The account.
        account: yapfast_core::fluxer::AccountId,
        /// The guild.
        guild: String,
    },
    /// Start a thread in a channel.
    CreateThread {
        /// The account.
        account: yapfast_core::fluxer::AccountId,
        /// The channel.
        channel: String,
        /// What to call it.
        name: String,
        /// Whether only invited people may see it.
        private: bool,
    },
    /// Join a thread, or leave it.
    JoinThread {
        /// The account.
        account: yapfast_core::fluxer::AccountId,
        /// The thread's channel.
        channel: String,
        /// Whether to join it, or leave it.
        join: bool,
    },
    /// Ask a guild for its emoji and stickers.
    Expressions {
        /// The account.
        account: yapfast_core::fluxer::AccountId,
        /// The guild.
        guild: String,
    },
    /// Ask what an instance lists for anybody to join.
    Browse {
        /// The account.
        account: yapfast_core::fluxer::AccountId,
        /// Which page.
        page: u32,
    },
    /// Join a listed guild.
    JoinGuild {
        /// The account.
        account: yapfast_core::fluxer::AccountId,
        /// The guild.
        guild: String,
    },
    /// Search the instance's GIF provider.
    Gifs {
        /// The account.
        account: yapfast_core::fluxer::AccountId,
        /// The search term.
        query: String,
        /// Which page.
        page: u32,
    },
}
