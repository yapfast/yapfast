//! One account, stepped: the connection its socket carries, the state its
//! tracker applies, and the operations the window asks it for.
//!
//! This is driven a step at a time rather than spawning anything, so the
//! account's own actor — which has the clock, the cancellation token and the
//! window's channel — decides when it runs. That is also what lets a whole
//! account be tested with a canned socket and a recording transport: no task,
//! no timer, no server.

use std::time::Instant;

use super::Account;
use crate::api::catalog::Operation;
use crate::client::Cursor;
use crate::client::Page;
use crate::error::{Error, Secret};
use crate::gateway::codec::{Decoder, Encoder, Passthrough, Plain, Zstd, ZstdEncoder};
use crate::gateway::commands::Identify;
use crate::gateway::connection::{Connection, Step};
use crate::gateway::session::Transition;
use crate::gateway::{Bounds, Socket};
use crate::http::Transport;
use crate::model::{Applied, Id, Message};

/// What the window asks an account to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Send a message to a room.
    Send {
        /// The room.
        room: Id,
        /// What it says.
        body: String,
        /// The message it answers, if it answers one.
        reply: Option<Id>,
    },
    /// Change a message's text.
    Edit {
        /// The room.
        room: Id,
        /// The message.
        item: Id,
        /// The new text.
        body: String,
    },
    /// Delete a message.
    Delete {
        /// The room.
        room: Id,
        /// The message.
        item: Id,
    },
    /// React to a message.
    React {
        /// The room.
        room: Id,
        /// The message.
        item: Id,
        /// What to react with: a unicode emoji, or `name:id` for a stored one.
        emoji: String,
    },
    /// Take a reaction back.
    Unreact {
        /// The room.
        room: Id,
        /// The message.
        item: Id,
        /// What the reaction was.
        emoji: String,
    },
    /// Say that this account is typing in a room.
    Typing {
        /// The room.
        room: Id,
    },
    /// Mark a room read up to a message.
    MarkRead {
        /// The room.
        room: Id,
        /// The message.
        item: Id,
    },
    /// Open a room: keep its messages, and subscribe to the guild's members.
    Open {
        /// The room.
        room: Id,
        /// The guild it is in, which a direct message has none of.
        guild: Option<Id>,
    },
    /// Close the open room.
    Close,
    /// Ask for a room's pinned messages. [`Event::Pins`] answers.
    Pins {
        /// The room.
        room: Id,
    },
    /// End the session on the instance, which revokes its token.
    Logout,
    /// Ask for the guilds this account is in, which is what its room list is
    /// built from. [`Event::Rooms`] answers.
    Rooms,
    /// Read a guild's members, which its member list shows.
    Members {
        /// The guild.
        guild: Id,
    },
    /// Read one piece of media, by the address a message gave for it.
    /// [`Event::Picture`] answers.
    Picture {
        /// The address, on the instance's own media route.
        url: String,
    },
    /// Search a guild's or a direct message's messages. [`Event::Searched`]
    /// answers.
    Search(crate::service::account::SearchAsked),
    /// Ask for a guild's active threads. [`Event::Threads`] answers.
    Threads {
        /// The guild.
        guild: Id,
    },
    /// Starting a thread in a channel. [`Event::ThreadCreated`] answers.
    CreateThread {
        /// The channel.
        channel: Id,
        /// What to call it.
        name: String,
        /// Whether only invited people may see it.
        private: bool,
    },
    /// Joining or leaving a thread.
    JoinThread {
        /// The thread's channel.
        channel: Id,
        /// Whether to join it, or leave it.
        join: bool,
    },
    /// Ask for a guild's emoji and stickers. [`Event::Expressions`] answers.
    Expressions {
        /// The guild.
        guild: Id,
    },
    /// Ask what an instance lists for anybody to join. [`Event::Discovered`]
    /// answers.
    Discover {
        /// What to look for; empty lists everything.
        query: String,
        /// Only the guilds in this category.
        category: Option<u32>,
        /// How many guilds to skip.
        offset: u32,
    },
    /// Joining a listed guild. [`Event::Joined`] answers.
    JoinGuild {
        /// The guild.
        guild: Id,
    },
    /// Search the instance's GIF provider. [`Event::Gifs`] answers.
    Gifs {
        /// The search term; empty asks for what is trending.
        query: String,
    },
    /// Ask for one room's newest messages, or the page before one that is
    /// already shown. [`Event::History`] answers.
    History {
        /// The room, as its id names it.
        room: Id,
        /// The oldest message already shown, which a page goes before; `None`
        /// asks for the newest.
        before: Option<Id>,
    },
}

/// The most messages one page of a room's history holds: a page with fewer
/// is the room's first.
pub const HISTORY_PAGE: u32 = 50;

/// What carrying one out did.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The account's connection came up, or came back.
    Ready,
    /// A message arrived, or was edited.
    Message(Message),
    /// A room's pinned messages, or why they couldn't be read.
    Pins {
        /// The room.
        room: Id,
        /// The messages, newest pinned first.
        result: Result<Vec<Message>, String>,
    },
    /// A message was deleted.
    Deleted {
        /// The room.
        room: Id,
        /// The message.
        item: Id,
    },
    /// A message was sent or edited, as the instance stored it.
    Sent(Message),
    /// A message of this account's own was edited, as the instance now has it.
    Edited(Message),
    /// Someone added a reaction to a message, or took one back.
    Reacted {
        /// The room.
        room: Id,
        /// The message.
        item: Id,
        /// The emoji, as [`crate::model::message::EmojiRef::key`] names it.
        emoji: String,
        /// Who reacted.
        user: Id,
        /// Whether it was added rather than taken back.
        added: bool,
    },
    /// This account's own reaction could not be added or taken back.
    ReactFailed {
        /// The room.
        room: Id,
        /// The message.
        item: Id,
        /// The emoji, as a reaction's key.
        emoji: String,
        /// Whether it was being added.
        added: bool,
        /// Why.
        reason: String,
    },
    /// An action failed, and why.
    Failed(String),
    /// The account's guilds, as the instance lists them, and the direct
    /// messages it has open: a private channel names no guild, so it is a room
    /// of its own beside them.
    Rooms {
        /// The guilds, each with the channels it may read.
        guilds: Vec<crate::model::Guild>,
        /// The direct messages it has open.
        direct: Vec<crate::model::Channel>,
        /// Why one guild's channels could not be read, when one could not.
        failed: Option<String>,
    },
    /// A guild's members, as the instance listed them.
    Members {
        /// The guild.
        guild: Id,
        /// The members.
        members: Vec<crate::model::Member>,
    },
    /// A guild's messages matching a search, newest first.
    Searched {
        /// What was asked for.
        asked: crate::service::account::SearchAsked,
        /// The page, or why there is none.
        result: Result<crate::service::account::SearchPage, String>,
    },
    /// A guild's active threads.
    Threads(Vec<crate::model::Channel>),
    /// A thread that was just made.
    ThreadCreated(crate::model::Channel),
    /// A guild's emoji and stickers, which a composer offers.
    Expressions {
        /// The emoji.
        emoji: Vec<crate::model::Expression>,
        /// The stickers.
        stickers: Vec<crate::model::Expression>,
    },
    /// A page of what an instance lists for anybody to join.
    Discovered {
        /// What was looked for.
        query: String,
        /// In which category.
        category: Option<u32>,
        /// From where.
        offset: u32,
        /// The page, or why there is none.
        result: Result<crate::service::account::ListedPage, String>,
    },
    /// A listed guild this account just joined, or why it couldn't.
    Joined {
        /// The guild.
        guild: Id,
        /// Why it couldn't, if it couldn't.
        failed: Option<String>,
    },
    /// A GIF search's answer.
    Gifs {
        /// What was looked for.
        query: String,
        /// The GIFs, or why there are none.
        result: Result<Vec<crate::model::Gif>, String>,
    },
    /// A page of a room's messages, and which room they belong to.
    History {
        /// The room.
        room: Id,
        /// The message the page goes before; `None` for the newest page.
        before: Option<Id>,
        /// Its messages.
        messages: Vec<Message>,
        /// Where this account's instance serves media, so a message's files
        /// have an address to ask for.
        media: String,
    },
    /// A picture a message carried, as the bytes the instance sent.
    Picture {
        /// The address it came from, which is what the row asks about.
        url: String,
        /// Its bytes, which the window decodes: this crate has no decoder, and
        /// the ceiling the download kept is already in force.
        data: Vec<u8>,
    },
    /// The line ended, and what the session does next.
    Ended(Transition),
    /// Nothing changed.
    Nothing,
}

/// A connection's codecs, as its compression asks for.
///
/// A compressed connection gets one zstd decoder and encoder for its life; a
/// plain one reads frames as they come. Without a decoder the connection is read
/// uncompressed rather than not read at all.
fn codecs(compressed: bool, bounds: &Bounds) -> (Box<dyn Decoder>, Box<dyn Encoder>) {
    if compressed {
        match (Zstd::new(bounds.max_frame_bytes), ZstdEncoder::new()) {
            (Ok(decoder), Ok(encoder)) => return (Box::new(decoder), Box::new(encoder)),
            _ => return (Box::new(Plain::new()), Box::new(Passthrough)),
        }
    }
    (Box::new(Plain::new()), Box::new(Passthrough))
}

/// One account, with its connection and its state.
pub struct Worker {
    account: Account,
    /// Whether its connection is compressed, which decides what a socket that
    /// has just opened decodes with.
    compressed: bool,
    connection: Connection,
}

impl std::fmt::Debug for Worker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Worker")
            .field("key", &self.account.key())
            .field("sequence", &self.connection.sequence())
            .finish()
    }
}

impl Worker {
    /// A worker for `account`, whose token the Gateway's identify names.
    ///
    /// A compressed connection — Fluxer's own — gets a zstd decoder and encoder
    /// for its whole life; a plain one gets the passthrough pair, which is what
    /// an instance that answered `encoding=json` uses.
    #[must_use]
    pub fn new(
        account: Account,
        token_: Secret,
        identify: Identify,
        compressed: bool,
        bounds: Bounds,
    ) -> Self {
        let (decoder, encoder) = codecs(compressed, &bounds);
        let connection = Connection::new(token_, identify, decoder, encoder, bounds);
        Self {
            account,
            connection,
            compressed,
        }
    }

    /// Tells the session its socket went away, so the next one is a reconnect
    /// and its Hello is the one it is opening.
    pub fn lost(&mut self) -> crate::gateway::session::Transition {
        self.connection.lost()
    }

    /// Makes the codecs again, for a socket that has just opened.
    ///
    /// A `zstd-stream` belongs to one connection: the next starts its own, magic
    /// and dictionary, and reading it through the old decoder is corruption
    /// rather than data. The session is untouched, so a resume still names what
    /// it did.
    pub fn reopen(&mut self) {
        let (decoder, encoder) = codecs(self.compressed, self.connection.bounds());
        self.connection.reopen(decoder, encoder);
    }

    /// The account itself.
    #[must_use]
    pub const fn account(&self) -> &Account {
        &self.account
    }

    /// The account, to change.
    pub const fn account_mut(&mut self) -> &mut Account {
        &mut self.account
    }

    /// The sequence the tracker has applied, which a resume names.
    #[must_use]
    pub const fn sequence(&self) -> Option<u64> {
        self.connection.sequence()
    }

    /// What to send on a fresh connection.
    #[must_use]
    pub fn opening(&self) -> crate::gateway::Command {
        self.connection.opening()
    }

    /// Takes one frame from the socket and applies what it means.
    ///
    /// The event is applied here, and the sequence is acknowledged only once
    /// the tracker has taken it, so a resume replays exactly what was missed.
    pub fn receive(&mut self, socket: &mut dyn Socket, now: Instant) -> Result<Event, Error> {
        match self.connection.receive(socket, now)? {
            Step::Waiting | Step::Send(_) => Ok(Event::Nothing),
            Step::Ready => Ok(Event::Ready),
            Step::Event { sequence, event } => {
                let applied = self.account.apply(sequence, &event);
                if matches!(applied, Applied::Now | Applied::Ignored)
                    && let Some(sequence) = sequence
                {
                    self.connection.applied(sequence);
                }
                Ok(what(&event))
            }
            Step::Ended(transition) => Ok(Event::Ended(transition)),
        }
    }

    /// Takes one already-read frame and applies what it means.
    ///
    /// This is [`Self::receive`] for an actor that awaits its socket directly
    /// instead of being handed one: the frame came from the same decoder and
    /// goes through the same acknowledgement, so a resume replays exactly what
    /// the tracker did not take, whichever way the frame arrived.
    /// What the frame calls for, an Identify after Hello or a heartbeat the
    /// instance asked for, is written to `socket`.
    pub fn take(
        &mut self,
        bytes: &[u8],
        socket: &mut dyn Socket,
        now: Instant,
    ) -> Result<Event, Error> {
        let Some(frame) = self.connection.decode(bytes)? else {
            return Ok(Event::Nothing);
        };
        let envelope = crate::gateway::Envelope::parse(&frame)?;
        match self.connection.frame(socket, envelope, now)? {
            // Hello only opens the session: it is ready when READY comes.
            Step::Waiting | Step::Send(_) => Ok(Event::Nothing),
            Step::Ready => Ok(Event::Ready),
            Step::Event { sequence, event } => {
                let applied = self.account.apply(sequence, &event);
                if matches!(applied, Applied::Now | Applied::Ignored)
                    && let Some(sequence) = sequence
                {
                    self.connection.applied(sequence);
                }
                Ok(what(&event))
            }
            Step::Ended(transition) => Ok(Event::Ended(transition)),
        }
    }

    /// Sends a heartbeat when one is due.
    pub fn heartbeat(&mut self, socket: &mut dyn Socket, now: Instant) -> Result<bool, Error> {
        Ok(self.connection.heartbeat(socket, now)?.is_some())
    }

    /// Whether the last heartbeat went unanswered until the next was due.
    #[must_use]
    pub fn heartbeat_missed(&self, now: Instant) -> bool {
        self.connection.heartbeat_missed(now)
    }

    /// When the next heartbeat is due, once Hello has set the clock.
    #[must_use]
    pub const fn next_heartbeat(&self) -> Option<Instant> {
        self.connection.next_heartbeat()
    }

    /// The instance closed the socket with `code`: what comes next.
    pub fn closed(&mut self, code: Option<u16>) -> crate::gateway::session::Transition {
        self.connection.closed(code)
    }

    /// Carries out a command from the window.
    ///
    /// Every operation goes through the account's own session, its own limits
    /// and the caller's transport, so two accounts on one instance never share
    /// a header, a bucket or a wait.
    pub fn carry_out(
        &mut self,
        command: &Command,
        transport: &dyn Transport,
        socket: &mut dyn Socket,
    ) -> Event {
        match command {
            Command::Send { room, body, reply } => self
                .account
                .send(transport, room, body, reply.as_ref())
                .map(Event::Sent)
                .unwrap_or_else(failed),
            Command::Edit { room, item, body } => self
                .account
                .edit(transport, room, item, body)
                .map(Event::Edited)
                .unwrap_or_else(failed),
            Command::Delete { room, item } => self
                .account
                .delete(transport, room, item)
                .map(|()| Event::Deleted {
                    room: room.clone(),
                    item: item.clone(),
                })
                .unwrap_or_else(failed),
            Command::React { room, item, emoji } | Command::Unreact { room, item, emoji } => {
                let added = matches!(command, Command::React { .. });
                let done = if added {
                    self.account.react(transport, room, item, emoji)
                } else {
                    self.account.unreact(transport, room, item, emoji)
                };
                done.map_or_else(
                    |error| Event::ReactFailed {
                        room: room.clone(),
                        item: item.clone(),
                        emoji: emoji.clone(),
                        added,
                        reason: error.to_string(),
                    },
                    |()| Event::Nothing,
                )
            }
            Command::Typing { room } => self
                .account
                .typing(transport, room)
                .map(|()| Event::Nothing)
                .unwrap_or_else(failed),
            Command::MarkRead { room, item } => self
                .account
                .mark_read(transport, room, item)
                .map(|()| Event::Nothing)
                .unwrap_or_else(failed),
            Command::Open { room, guild } => {
                self.account.open_room(room.clone());
                if let Some(guild) = guild {
                    // Opening a room subscribes to the members you can see in
                    // it, which is how a member list comes without the guild's.
                    let request = crate::gateway::commands::LazyRequest::open(
                        guild.as_str().to_owned(),
                        room.as_str().to_owned(),
                        0,
                        99,
                    );
                    let _ = self
                        .connection
                        .send(socket, crate::gateway::Command::LazyRequest(request));
                }
                Event::Nothing
            }
            Command::Logout => self
                .account
                .logout(transport)
                .map(|()| Event::Nothing)
                .unwrap_or_else(failed),
            Command::Pins { room } => Event::Pins {
                room: room.clone(),
                result: self
                    .account
                    .pins(transport, room)
                    .map_err(|error| error.to_string()),
            },
            Command::Close => {
                self.account.close_room_everywhere();
                Event::Nothing
            }
            Command::Search(asked) => Event::Searched {
                asked: asked.clone(),
                result: self
                    .account
                    .search(transport, asked)
                    .map_err(|error| error.to_string()),
            },
            Command::Threads { guild } => self
                .account
                .threads(transport, guild)
                .map(Event::Threads)
                .unwrap_or_else(failed),
            Command::CreateThread {
                channel,
                name,
                private,
            } => self
                .account
                .create_thread(transport, channel, name, *private)
                .map(Event::ThreadCreated)
                .unwrap_or_else(failed),
            Command::JoinThread { channel, join } => {
                let joined = if *join {
                    self.account.join_thread(transport, channel)
                } else {
                    self.account.leave_thread(transport, channel)
                };
                joined.map(|()| Event::Nothing).unwrap_or_else(failed)
            }
            Command::Expressions { guild } => self
                .account
                .expressions(transport, guild)
                .map(|(emoji, stickers)| Event::Expressions { emoji, stickers })
                .unwrap_or_else(failed),
            Command::Discover {
                query,
                category,
                offset,
            } => Event::Discovered {
                query: query.clone(),
                category: *category,
                offset: *offset,
                result: self
                    .account
                    .discover(transport, query, *category, *offset)
                    .map_err(|error| error.to_string()),
            },
            Command::JoinGuild { guild } => Event::Joined {
                guild: guild.clone(),
                failed: self
                    .account
                    .join_discovered(transport, guild)
                    .err()
                    .map(|error| error.to_string()),
            },
            Command::Gifs { query } => Event::Gifs {
                query: query.clone(),
                result: self
                    .account
                    .gifs(transport, query)
                    .map_err(|error| error.to_string()),
            },
            // A guild list on its own names servers with nothing in them, so
            // each guild's channels are read too: that is what makes its rooms.
            // A list read a page at a time shares one bucket, so the second
            // guild's channels can meet a limit the first guild did not: waiting
            // it out is what makes a whole account's rooms arrive rather than
            // its first guild's.
            // The guilds first, then their channels: the guilds are one call,
            // and each guild's channels is another, so a limit met here is met
            // on the first list rather than halfway through the second.
            Command::Rooms => match self.account.guilds(transport) {
                Ok(guilds) => {
                    let mut first_failure: Option<String> = None;
                    let read: Vec<crate::model::Guild> = guilds
                        .into_iter()
                        .map(|guild| match self.account.channels(transport, &guild.id) {
                            Ok(channels) => crate::model::Guild { channels, ..guild },
                            // One unreadable guild leaves the rest of the list
                            // intact rather than emptying it, and the first
                            // reason is reported: a guild with no rooms would
                            // otherwise look like an empty server.
                            // A guild list is read one guild at a time through
                            // one bucket, so the second guild can meet a limit the
                            // first did not: it is waited out and asked once more,
                            // because a server that lists nothing looks like an
                            // empty one rather than a busy instance.
                            Err(Error::RateLimited { retry_after_ms, .. }) => {
                                std::thread::sleep(std::time::Duration::from_millis(
                                    retry_after_ms.min(5_000),
                                ));
                                match self.account.channels(transport, &guild.id) {
                                    Ok(channels) => crate::model::Guild { channels, ..guild },
                                    Err(error) => {
                                        if first_failure.is_none() {
                                            first_failure = Some(format!("{error}"));
                                        }
                                        guild
                                    }
                                }
                            }
                            Err(error) => {
                                if first_failure.is_none() {
                                    first_failure = Some(format!("{error}"));
                                }
                                guild
                            }
                        })
                        .collect();
                    // A direct message is a room of its own, so it is read
                    // beside the guilds rather than under one of them: an
                    // instance that cannot list them leaves the guilds alone.
                    let direct = self.account.direct_messages(transport).unwrap_or_default();
                    Event::Rooms {
                        guilds: read,
                        direct,
                        failed: first_failure,
                    }
                }
                Err(error) => failed(error),
            },
            Command::Members { guild } => self
                .account
                .members(
                    transport,
                    guild,
                    &Page {
                        // The instance's own page size, followed for ten
                        // pages: a sidebar lists a thousand people, and a
                        // limit larger than the route allows is refused rather
                        // than clamped.
                        limit: 100,
                        // After a user id, from the first: a member list is
                        // read forwards, as Fluxer pages it, where a message
                        // list starts at its newest and pages back.
                        cursor: Some(Cursor::After("0".to_owned())),
                    },
                    10,
                )
                .map(|listed| Event::Members {
                    guild: guild.clone(),
                    members: listed
                        .iter()
                        .filter_map(|member| {
                            crate::model::read::<crate::model::Member>("member", member).ok()
                        })
                        .collect(),
                })
                .unwrap_or_else(failed),
            Command::Picture { url } => match self.account.picture(transport, url) {
                Ok(data) => Event::Picture {
                    url: url.clone(),
                    data,
                },
                Err(error) => failed(error),
            },
            Command::History { room, before } => {
                // One page at a time: scrolling back is a page older than the
                // oldest already shown, and a fresh room is the newest page.
                let page = match before {
                    Some(oldest) => Page {
                        limit: HISTORY_PAGE,
                        cursor: Some(Cursor::Before(oldest.as_str().to_owned())),
                    },
                    None => Page::first(HISTORY_PAGE),
                };
                let media = self
                    .account
                    .discovered()
                    .endpoints
                    .media
                    .as_str()
                    .trim_end_matches('/')
                    .to_owned();
                self.account
                    .history(transport, room, &page, 1)
                    .map(|messages| Event::History {
                        room: room.clone(),
                        before: before.clone(),
                        messages,
                        media,
                    })
                    .unwrap_or_else(failed)
            }
        }
    }

    /// A room's history, read through the account's own session.
    pub fn history(
        &mut self,
        transport: &dyn Transport,
        room: &Id,
        page: &Page,
        pages: usize,
    ) -> Result<Vec<Message>, Error> {
        self.account.history(transport, room, page, pages)
    }

    /// The guilds this account is in.
    pub fn guilds(&mut self, transport: &dyn Transport) -> Result<Vec<crate::model::Guild>, Error> {
        self.account.guilds(transport)
    }

    /// Asks for the grant that joins `room`'s call, on this account's session.
    pub fn call_grant(
        &mut self,
        transport: &dyn Transport,
        room: &str,
        guild: Option<&str>,
    ) -> Result<crate::voice::Answered, String> {
        self.account
            .call_grant(transport, &Id::new(room), guild.map(Id::new).as_ref())
            .map_err(|error| error.to_string())
    }

    /// The operation a key names, for a caller that has to show what it will do.
    pub fn operation(key: &str) -> Option<&'static Operation> {
        crate::api::catalog::find(key)
    }
}

/// What a dispatch means for the window.
fn what(event: &crate::gateway::Event) -> Event {
    use crate::gateway::Event as Dispatch;
    match event {
        Dispatch::Ready(_) | Dispatch::Resumed(_) => Event::Ready,
        Dispatch::MessageCreate(payload) | Dispatch::MessageUpdate(payload) => {
            match crate::model::read::<Message>("message", payload) {
                Ok(message) => Event::Message(message),
                Err(error) => Event::Failed(error.to_string()),
            }
        }
        Dispatch::MessageDelete(payload) => {
            let room = payload
                .get("channel_id")
                .and_then(|id| id.as_str())
                .map(Id::new);
            let item = payload.get("id").and_then(|id| id.as_str()).map(Id::new);
            match (room, item) {
                (Some(room), Some(item)) => Event::Deleted { room, item },
                _ => Event::Nothing,
            }
        }
        Dispatch::Reaction(payload) | Dispatch::ReactionRemove(payload) => {
            let added = matches!(event, Dispatch::Reaction(_));
            let id = |name: &str| payload.get(name).and_then(|id| id.as_str()).map(Id::new);
            let emoji = payload.get("emoji").and_then(|emoji| {
                serde_json::from_value::<crate::model::message::EmojiRef>(emoji.clone()).ok()
            });
            match (id("channel_id"), id("message_id"), id("user_id"), emoji) {
                (Some(room), Some(item), Some(user), Some(emoji)) => Event::Reacted {
                    room,
                    item,
                    emoji: emoji.key(),
                    user,
                    added,
                },
                // A bulk removal names no one emoji; the next page read shows it.
                _ => Event::Nothing,
            }
        }
        _ => Event::Nothing,
    }
}

fn failed(error: Error) -> Event {
    Event::Failed(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gateway::socket::Canned;
    use crate::http::{Bounds as HttpBounds, Request, Response};
    use crate::id::{FluxerAccountId, FluxerInstanceKey};
    use crate::instance::{AddressPolicy, Discovered, Features, Limits, Origin, RawEndpoints};
    use crate::model::Id;
    use std::sync::Mutex;

    fn discovered() -> Discovered {
        let origin =
            Origin::parse("https://fluxer.com", AddressPolicy::default()).expect("an origin");
        let endpoints = RawEndpoints {
            api_public: Some("https://fluxer.com".to_owned()),
            gateway: Some("wss://fluxer.com/gateway".to_owned()),
            media: Some("https://fluxer.com/media".to_owned()),
            static_cdn: Some("https://fluxer.com/static".to_owned()),
            marketing: Some("https://fluxer.com".to_owned()),
            ..RawEndpoints::default()
        }
        .validate(&origin)
        .expect("endpoints");
        Discovered {
            origin,
            version: 1,
            endpoints,
            features: Features::default(),
            limits: Limits::default(),
        }
    }

    fn worker() -> Worker {
        let account = Account::new(crate::service::Parts {
            key: crate::id::FluxerAccountKey::new(
                FluxerAccountId::new(),
                FluxerInstanceKey::official(),
                crate::id::FluxerUserId::parse("10").expect("a user"),
            ),
            discovered: discovered(),
            session: crate::http::Session {
                token: Secret::new("token"),
                language: "en".to_owned(),
                user_agent: "Yapfast/test".to_owned(),
            },
            retry_cap: std::time::Duration::from_secs(60),
            max_messages: 4,
            max_open_rooms: 2,
            max_active_guilds: 2,
            bounds: HttpBounds::default(),
        });
        Worker::new(
            account,
            Secret::new("token"),
            Identify {
                token: String::new(),
                capabilities: 0,
                properties: Default::default(),
                compress: false,
            },
            false,
            Bounds::default(),
        )
    }

    struct Answers(Mutex<Vec<Response>>);

    impl Transport for Answers {
        fn execute(&self, _request: &Request, _bounds: &HttpBounds) -> Result<Response, Error> {
            let mut answers = self.0.lock().expect("a lock");
            if answers.is_empty() {
                return Ok(Response {
                    status: 200,
                    headers: Vec::new(),
                    body: b"null".to_vec(),
                });
            }
            Ok(answers.remove(0))
        }
    }

    fn json(body: &str) -> Response {
        Response {
            status: 200,
            headers: vec![("Content-Type".to_owned(), "application/json".to_owned())],
            body: body.as_bytes().to_vec(),
        }
    }

    #[test]
    fn a_whole_connection_is_walked_from_hello_to_a_message() {
        let mut worker = worker();
        let mut socket = Canned::new([
            Some(serde_json::to_vec(&serde_json::json!({"op": 10, "d": {"heartbeat_interval": 1000}})).unwrap()),
            Some(serde_json::to_vec(&serde_json::json!({"op": 0, "s": 1, "t": "READY", "d": {"session_id": "s", "user": {"id": "10", "username": "ann"}}})).unwrap()),
            Some(serde_json::to_vec(&serde_json::json!({"op": 0, "s": 2, "t": "MESSAGE_CREATE", "d": {"id": "40", "channel_id": "2", "author": {"id": "10", "username": "ann"}, "content": "hi"}})).unwrap()),
        ]);
        let now = Instant::now();
        // Hello sends the identify, and nothing else: the session is ready
        // when READY comes.
        assert_eq!(
            worker.receive(&mut socket, now).expect("hello"),
            Event::Nothing
        );
        assert_eq!(socket.sent().len(), 1);
        let sent = String::from_utf8(socket.sent()[0].clone()).expect("text");
        assert!(sent.contains("\"op\":2"), "{sent}");
        assert_eq!(
            worker.receive(&mut socket, now).expect("ready"),
            Event::Ready
        );
        assert_eq!(worker.sequence(), Some(1));
        match worker.receive(&mut socket, now).expect("a message") {
            Event::Message(message) => {
                assert_eq!(message.content, "hi");
                assert_eq!(message.id, Id::new("40"));
            }
            other => panic!("{other:?}"),
        }
        // Applied and acknowledged, so a resume names two.
        assert_eq!(worker.sequence(), Some(2));
        assert_eq!(
            worker.account().snapshot().messages(&Id::new("2")).len(),
            0,
            "the room was never opened, so nothing is kept"
        );
    }

    #[test]
    fn a_frame_taken_from_the_actor_writes_the_identify_and_answers_a_heartbeat_asked_for() {
        let mut worker = worker();
        let mut socket = Canned::new([]);
        let now = Instant::now();
        let hello =
            serde_json::to_vec(&serde_json::json!({"op": 10, "d": {"heartbeat_interval": 1000}}))
                .unwrap();
        assert_eq!(
            worker.take(&hello, &mut socket, now).expect("hello"),
            Event::Nothing
        );
        let asked = serde_json::to_vec(&serde_json::json!({"op": 1, "d": null})).unwrap();
        assert_eq!(
            worker.take(&asked, &mut socket, now).expect("asked"),
            Event::Nothing
        );
        let sent: Vec<String> = socket
            .sent()
            .iter()
            .map(|frame| String::from_utf8(frame.clone()).expect("text"))
            .collect();
        assert_eq!(sent.len(), 2, "{sent:?}");
        assert!(sent[0].contains("\"op\":2"), "{sent:?}");
        assert!(sent[1].contains("\"op\":1"), "{sent:?}");
        let ready = serde_json::to_vec(&serde_json::json!({"op": 0, "s": 1, "t": "READY", "d": {"session_id": "s", "user": {"id": "10", "username": "ann"}}})).unwrap();
        assert_eq!(
            worker.take(&ready, &mut socket, now).expect("ready"),
            Event::Ready
        );
        // The instance timed the session out: the next socket identifies
        // afresh, with no sequence from the old one.
        assert_eq!(
            worker.closed(Some(4009)),
            crate::gateway::session::Transition::Identify
        );
        assert_eq!(worker.sequence(), None);
        assert!(matches!(
            worker.opening(),
            crate::gateway::Command::Identify(_)
        ));
        assert_eq!(
            worker.take(&hello, &mut socket, now).expect("hello again"),
            Event::Nothing
        );
        // A refused token stops the account.
        assert!(!worker.closed(Some(4004)).will_reconnect());
    }

    #[test]
    fn a_command_is_carried_out_through_the_accounts_own_session() {
        let mut worker = worker();
        let transport = Answers(Mutex::new(vec![json(
            r#"{"id":"41","channel_id":"2","author":{"id":"10","username":"ann"},"content":"hi"}"#,
        )]));
        let mut socket = Canned::new(Vec::new());
        match worker.carry_out(
            &Command::Send {
                room: Id::new("2"),
                body: "hi".to_owned(),
                reply: None,
            },
            &transport,
            &mut socket,
        ) {
            Event::Sent(message) => assert_eq!(message.id, Id::new("41")),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_failed_command_is_reported_rather_than_lost() {
        let mut worker = worker();
        let transport = Answers(Mutex::new(vec![Response {
            status: 403,
            headers: Vec::new(),
            body: br#"{"code":"MISSING_PERMISSIONS","message":"no"}"#.to_vec(),
        }]));
        let mut socket = Canned::new(Vec::new());
        match worker.carry_out(
            &Command::Delete {
                room: Id::new("2"),
                item: Id::new("41"),
            },
            &transport,
            &mut socket,
        ) {
            Event::Failed(reason) => assert!(reason.contains("MISSING_PERMISSIONS"), "{reason}"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn opening_a_room_keeps_its_messages_and_subscribes_to_it() {
        let mut worker = worker();
        let transport = Answers(Mutex::new(Vec::new()));
        let mut socket = Canned::new(Vec::new());
        assert_eq!(
            worker.carry_out(
                &Command::Open {
                    room: Id::new("2"),
                    guild: Some(Id::new("1")),
                },
                &transport,
                &mut socket,
            ),
            Event::Nothing
        );
        assert!(worker.account().snapshot().is_open(&Id::new("2")));
        // The lazy request went out, which is what a member list comes from.
        assert_eq!(socket.sent().len(), 1);
        let sent = String::from_utf8(socket.sent()[0].clone()).expect("text");
        assert!(sent.contains("\"op\":14"), "{sent}");
    }
}
