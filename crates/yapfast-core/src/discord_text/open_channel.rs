//! The open channel: its loaded messages, sends waiting for Discord, and
//! the messages as the timeline last showed them.

use yapfast_discord::{
    api::{Refused, Span, Stalled},
    marked::MarkedServer,
    ready::Deletes,
};

use std::{
    collections::VecDeque,
    sync::Mutex,
    time::{Duration, Instant},
};

use crate::chat::SendOptions;

use super::{
    channels::SharedPreviews,
    render::{
        chat_card, chat_embed, chat_notice, chat_poll, chat_voice, custom_emoji, rendered,
        reply_snippet, sent_id, system_body, used_command,
    },
    *,
};

/// How long after joining a server Discord marks a member as new.
const NEW_MEMBER_MS: u64 = 7 * 24 * 60 * 60 * 1000;

pub(super) struct Pending {
    pub(super) nonce: String,
    pub(super) body: String,
    pub(super) reply: Option<String>,
    pub(super) options: SendOptions,
    /// Files sent with it.
    pub(super) files: Vec<PendingFile>,
    pub(super) failed: bool,
    pub(super) upload_percent: u8,
}

pub(super) struct PendingFile {
    path: PathBuf,
    name: String,
    size: u64,
    spoiler: bool,
}

/// Messages loaded with no gap between them, and what's known of what's
/// before them.
#[derive(Default)]
pub(super) struct Run {
    /// By snowflake, oldest first.
    pub(super) messages: BTreeMap<u64, Message>,
    /// The channel's first message is loaded.
    pub(super) complete: bool,
    /// The oldest message Discord sent that Yapfast doesn't show, such as a
    /// boost, when it's older than every loaded message, so earlier history
    /// loads from before it.
    hidden: Option<u64>,
}

impl Run {
    /// The oldest message Discord sent, shown or not; earlier history is
    /// before it.
    fn earliest(&self) -> Option<u64> {
        let oldest = self.messages.keys().next().copied();
        self.hidden.into_iter().chain(oldest).min()
    }

    /// Notes where a page that went in started, when that's before every
    /// message, and that it reached the channel's first message when it's
    /// short. Counting only the messages shown would stop at the first page
    /// with a boost.
    fn started(&mut self, page: &Page) {
        if !page.full {
            self.complete = true;
        }
        if let Some(oldest) = page.oldest
            && self
                .messages
                .keys()
                .next()
                .is_none_or(|&first| oldest < first)
        {
            self.hidden = Some(oldest);
        }
    }

    /// Fits the latest page to what's kept: messages kept within its span
    /// that it lacks were deleted while the channel wasn't followed, and
    /// kept ones older than a full page that starts after them leave a gap,
    /// so they go.
    fn fit(&mut self, page: &Page) {
        let since = page.oldest.filter(|_| page.full).unwrap_or(0);
        if page.full
            && self
                .messages
                .keys()
                .next_back()
                .is_some_and(|&newest| newest < since)
        {
            *self = Self::default();
            return;
        }
        let Some(last) = page.messages.last() else {
            // A full page of messages Yapfast doesn't show says nothing of
            // what's kept; a short one is the whole channel.
            if !page.full {
                self.messages.clear();
                self.hidden = None;
            }
            return;
        };
        let until = last.order();
        let listed: HashSet<u64> = page.messages.iter().map(Message::order).collect();
        // Discord's history never has an answer only this account sees, so
        // one stays until it's dismissed or the app closes.
        self.messages.retain(|order, message| {
            *order < since || *order > until || listed.contains(order) || message.ephemeral
        });
    }

    /// Keeps only the newest `count`; the older ones load again.
    fn keep_newest(&mut self, count: usize) {
        while self.messages.len() > count {
            self.messages.pop_first();
            self.hidden = None;
            self.complete = false;
        }
    }
}

/// Messages an open channel keeps above the oldest in view, beside the
/// newest [`KEPT_MESSAGES`].
const KEPT_ABOVE_VIEW: usize = 50;
/// How many more messages than it keeps an open channel takes in before it
/// lets go of its oldest, so it doesn't each time one comes.
const LET_GO_AFTER: usize = 100;

/// Which page of a channel's history a load asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Load {
    /// The newest messages, which fit in with those kept.
    Latest,
    /// Those before the oldest shown.
    Earlier,
    /// Those after the newest of a window of older messages.
    Later,
    /// Those around a snowflake, which show as a window in place of the rest.
    Around(u64),
}

pub struct OpenChannel {
    pub room: String,
    pub(super) guild: String,
    pub(super) channel: String,
    /// The channel whose member list shows here: a text thread's parent,
    /// else this channel or forum post.
    pub(super) members_of: String,
    /// The loaded messages the timeline shows: the channel's newest, which
    /// live messages join, or while [`Self::latest`] keeps those, a window
    /// of older ones around a message jumped to.
    pub(super) shown: Run,
    /// The channel's newest messages while a window shows in their place.
    /// They follow live events, keeping as many as a closed channel does,
    /// and show again when the window reaches them or on returning to the
    /// present, without asking Discord again.
    pub(super) latest: Option<Run>,
    /// The window is the oldest of the messages that showed, cut from those
    /// after it as it was scrolled up: it runs straight into
    /// [`Self::latest`], and goes back with them ([`Self::rejoin`]).
    cut: bool,
    pub(super) pending: Vec<Pending>,
    /// Keyed by the part in flight. A gateway echo can remove its pending row
    /// before the HTTP response authorizes sending the next part.
    continuations: HashMap<String, (SendOptions, VecDeque<String>)>,
    /// Nonces of messages sent from here, which keep their row as they arrive.
    pub(super) sent: HashSet<String>,
    /// Messages deleted while the channel is open. A page asked for before
    /// Discord deleted one can still carry it, and mustn't bring it back.
    deleted: HashSet<u64>,
    /// This account's reactions on their way to Discord, by message and
    /// emoji: another click on one waits for it, as Discord's client does,
    /// so a burst of clicks can't race.
    reacting: Arc<Mutex<HashSet<(String, String)>>>,
    /// A page of earlier history is on its way.
    pub(super) loading_earlier: bool,
    /// A page after the window is on its way.
    pub(super) loading_later: bool,
    /// The messages around one jumped to are on their way; until they come,
    /// the timeline doesn't change.
    pub(super) focusing: bool,
    /// Counts the times what shows was replaced, rather than added to, so a
    /// page asked for before is dropped when it comes.
    pub(super) generation: u64,
    /// A page of messages arrived, or was kept on disk, so there's something
    /// to show.
    pub(super) loaded: bool,
    /// Its newest messages are as Discord has them: the latest page came,
    /// and every live event since went in. Reopened while it is, it shows
    /// what it kept without asking again.
    pub(super) synced: bool,
    /// Its messages changed since they last went to disk.
    dirty: bool,
    pub(super) pictures: HashMap<String, Option<Arc<Picture>>>,
    pub(super) requested: HashSet<String>,
    visible: HashSet<u64>,
    /// The originals of replies on screen being looked up, each asked for
    /// once; true for one Discord didn't answer for, which waits for the
    /// channel to open again. One that's answered leaves, as its replies then
    /// quote it, and a reply to it that comes later looks it up again.
    originals: HashMap<String, bool>,
    pub(super) previews: SharedPreviews,
    /// Shown messages as the timeline last showed them, by snowflake, so a
    /// change renders only the messages it changed. A message leaves when it
    /// changes, and all leave when what they were rendered with changes.
    pub(super) rendered: HashMap<u64, Arc<ChatMessage>>,
    rendered_with: Rendering,
    /// The topic last sent with [`Event::Topic`], and the version of the
    /// names it was rendered with when it mentions someone.
    pub(super) topic_sent: Option<(Option<Arc<str>>, u64)>,
    // Loading goes on after the channel closes, and dropping the set when
    // it leaves the recent channels cancels it. What the person did, such
    // as sending, finishes on its own.
    tasks: JoinSet<()>,
}

impl OpenChannel {
    /// Opens a channel, or a thread `beside` the open channel, and starts
    /// loading its latest messages. What was kept on disk shows meanwhile,
    /// and the latest page fits in as it does for a channel kept in memory.
    pub(super) fn open(
        discord: &Discord,
        room: &str,
        beside: bool,
        done: &UnboundedSender<Done>,
        previews: SharedPreviews,
    ) -> Option<Self> {
        let mut open = Self::new(room)?;
        open.previews = previews;
        if let Some(parent) = discord
            .snapshots()
            .borrow()
            .servers
            .iter()
            .find(|server| server.id == open.guild)
            .and_then(|server| server.member_list_parent(&open.channel))
            .map(|parent| parent.id.clone())
        {
            open.members_of = parent;
        }
        for message in yapfast_discord::cache::messages(&open.channel) {
            open.shown.messages.insert(message.order(), message);
            open.loaded = true;
        }
        if beside {
            discord.beside(&open.guild, Some(&open.channel));
        } else {
            discord.view(&open.guild, Some(&open.channel));
        }
        open.load(discord, done, Load::Latest);
        Some(open)
    }

    pub(super) fn new(room: &str) -> Option<Self> {
        let (guild, channel) = discord::parse_room(room)?;
        Some(Self {
            room: room.to_owned(),
            guild: guild.to_owned(),
            channel: channel.to_owned(),
            members_of: channel.to_owned(),
            shown: Run::default(),
            latest: None,
            cut: false,
            pending: Vec::new(),
            continuations: HashMap::new(),
            sent: HashSet::new(),
            deleted: HashSet::new(),
            reacting: Arc::default(),
            loading_earlier: false,
            loading_later: false,
            focusing: false,
            generation: 0,
            loaded: false,
            synced: false,
            dirty: false,
            pictures: HashMap::new(),
            requested: HashSet::new(),
            visible: HashSet::new(),
            originals: HashMap::new(),
            previews: SharedPreviews::default(),
            rendered: HashMap::new(),
            rendered_with: Rendering::default(),
            topic_sent: None,
            tasks: JoinSet::new(),
        })
    }

    /// Its newest `count` messages, oldest first, while they're as Discord
    /// has them: a channel that may have missed live events has none.
    pub(super) fn newest(&self, count: usize) -> Option<Vec<Message>> {
        if !self.synced {
            return None;
        }
        let run = self.latest.as_ref().unwrap_or(&self.shown);
        let skip = run.messages.len().saturating_sub(count);
        Some(run.messages.values().skip(skip).cloned().collect())
    }

    /// A window of older messages shows in place of the newest.
    pub fn detached(&self) -> bool {
        self.latest.is_some()
    }

    /// How the shown messages reach the channel's ends, for
    /// [`Event::HistoryLoaded`].
    pub(super) fn history(&self) -> History {
        History::Loaded {
            start: self.shown.complete,
            present: !self.detached(),
        }
    }

    /// Loads the latest page again, after missing live events.
    pub fn refresh(&mut self, discord: &Discord, done: &UnboundedSender<Done>) {
        self.load(discord, done, Load::Latest);
    }

    /// Its latest page is still to come, so messages newer than those it
    /// kept may be missing. Offline, what's kept is all there is for now.
    pub(super) fn latest_due(&self, discord: &Discord) -> bool {
        !self.synced
            && !matches!(
                discord.snapshots().borrow().status,
                Status::Offline(_) | Status::Stopped { .. }
            )
    }

    /// Live events may have gone by without it: offline, or behind on
    /// them. It loads its latest page again when it next opens.
    pub(super) fn missed(&mut self) {
        self.synced = false;
    }

    /// Loads the page before the oldest shown message, unless one is on
    /// its way already; `false` when the first message is loaded, so there
    /// is none.
    pub fn earlier(&mut self, discord: &Discord, done: &UnboundedSender<Done>) -> bool {
        if self.shown.complete {
            return false;
        }
        if !std::mem::replace(&mut self.loading_earlier, true) {
            self.load(discord, done, Load::Earlier);
        }
        true
    }

    /// Loads the page after the window's newest message, unless one is on
    /// its way already; `false` when no window shows, or it reached the
    /// newest messages kept, which then show with it.
    pub fn later(&mut self, discord: &Discord, done: &UnboundedSender<Done>) -> bool {
        self.join();
        if !self.detached() {
            return false;
        }
        if !std::mem::replace(&mut self.loading_later, true) {
            self.load(discord, done, Load::Later);
        }
        true
    }

    /// Asks for the messages around the snowflake `order`, which show in
    /// place of the rest once they come. Pages on their way are dropped.
    /// Returns `false` without asking when the newest messages showing
    /// reach back to it, as those kept on disk may when a channel opens
    /// with few unread: they're what shows around it.
    pub fn around(&mut self, discord: &Discord, done: &UnboundedSender<Done>, order: u64) -> bool {
        if self.reaches(order) {
            return false;
        }
        self.replaced();
        self.focusing = true;
        self.load(discord, done, Load::Around(order));
        true
    }

    /// Whether the newest messages show, from before `order` on.
    pub(super) fn reaches(&self, order: u64) -> bool {
        self.loaded
            && !self.detached()
            && !self.focusing
            && (self.shown.complete || self.earliest().is_some_and(|earliest| earliest <= order))
    }

    /// Shows the channel's newest messages again in place of a window, as
    /// they were kept. A window on its way is dropped.
    pub fn present(&mut self) {
        let window = std::mem::take(&mut self.shown);
        if let Some(latest) = self.rejoin(window) {
            self.shown = latest;
            self.replaced();
        } else if self.focusing {
            self.replaced();
        }
    }

    /// Takes the newest messages kept behind `window`: a window cut from
    /// them goes back in front of them, the newest a closed channel keeps
    /// of both. Without a window, `window` is what shows, and stays.
    fn rejoin(&mut self, window: Run) -> Option<Run> {
        let Some(mut latest) = self.latest.take() else {
            self.shown = window;
            return None;
        };
        if std::mem::take(&mut self.cut) {
            latest.complete = window.complete;
            latest.hidden = window.hidden;
            latest.messages.extend(window.messages);
            latest.keep_newest(KEPT_MESSAGES);
        }
        Some(latest)
    }

    /// What shows is replaced: pages on their way are for what showed before.
    fn replaced(&mut self) {
        self.generation += 1;
        self.loading_earlier = false;
        self.loading_later = false;
        self.focusing = false;
    }

    /// The oldest message Discord sent that shows, or not; earlier history
    /// is before it.
    pub(super) fn earliest(&self) -> Option<u64> {
        self.shown.earliest()
    }

    fn load(&mut self, discord: &Discord, done: &UnboundedSender<Done>, load: Load) {
        // Offline, as while starting from the saved account, the latest page
        // loads once Discord is back, rather than failing now.
        if load == Load::Latest && discord.snapshots().borrow().status != Status::Online {
            return;
        }
        let anchor = match load {
            Load::Latest => None,
            Load::Earlier => self.earliest(),
            Load::Later => self.shown.messages.keys().next_back().copied(),
            Load::Around(order) => Some(order),
        }
        .map(|order| order.to_string());
        let (discord, done) = (discord.clone(), done.clone());
        let (room, guild, channel) = (self.room.clone(), self.guild.clone(), self.channel.clone());
        let generation = self.generation;
        self.tasks.spawn(async move {
            let span = match (load, anchor.as_deref()) {
                (Load::Earlier, Some(id)) => Span::Before(id),
                (Load::Later, Some(id)) => Span::After(id),
                (Load::Around(_), Some(id)) => Span::Around(id),
                _ => Span::Latest,
            };
            let result = discord
                .history(&guild, &channel, span)
                .await
                .map_err(|error| error.to_string());
            let _ = done.send(Done::History {
                room,
                load,
                generation,
                result,
            });
        });
    }

    /// Takes in a page that came. A window that reaches the newest messages
    /// kept joins them; one that grows past [`KEPT_MESSAGES`] with earlier
    /// pages lets go of its newest, below the rows on screen, which load
    /// again.
    pub fn loaded(&mut self, load: Load, page: Page) {
        self.loaded = true;
        self.dirty = true;
        match load {
            Load::Latest => {
                self.synced = true;
                let run = self.latest.as_mut().unwrap_or(&mut self.shown);
                run.fit(&page);
                // Only a page that's the whole channel says where it starts:
                // older messages kept stay before a full one.
                if !page.full {
                    run.complete = true;
                }
                let detached = self.latest.is_some();
                for message in page.messages {
                    if detached {
                        self.insert_latest(message);
                    } else {
                        self.insert(message);
                    }
                }
                let run = self.latest.as_mut().unwrap_or(&mut self.shown);
                if let Some(oldest) = page.oldest
                    && run
                        .messages
                        .keys()
                        .next()
                        .is_none_or(|&first| oldest < first)
                {
                    run.hidden = Some(oldest);
                }
            }
            Load::Earlier => {
                self.loading_earlier = false;
                self.shown.started(&page);
                for message in page.messages {
                    self.insert(message);
                }
                // Scrolled up past what it keeps, the timeline becomes a
                // window of its oldest messages, as Discord's client's does
                // past 120: those after them are kept behind it, following
                // live events, and show again as it's scrolled down or Jump
                // to present is clicked, which shows now.
                if !self.detached()
                    && let Some(&cut) = self.shown.messages.keys().nth(KEPT_MESSAGES)
                {
                    let mut newest = Run {
                        messages: self.shown.messages.split_off(&cut),
                        ..Run::default()
                    };
                    newest.keep_newest(KEPT_MESSAGES);
                    self.latest = Some(newest);
                    self.cut = true;
                }
                if self.detached() {
                    while self.shown.messages.len() > KEPT_MESSAGES {
                        self.shown.messages.pop_last();
                    }
                }
            }
            Load::Later => {
                self.loading_later = false;
                for message in page.messages {
                    self.insert(message);
                }
                // A short page reaches the newest message. The window keeps
                // its oldest: they're above the rows on screen, which would
                // move if they went.
                if !page.full {
                    self.attach();
                }
            }
            Load::Around(_) => {
                self.focusing = false;
                let shown = std::mem::take(&mut self.shown);
                self.latest = Some(
                    self.rejoin(shown)
                        .unwrap_or_else(|| std::mem::take(&mut self.shown)),
                );
                self.shown.started(&Page {
                    messages: vec![],
                    ..page
                });
                for message in page.messages {
                    self.insert(message);
                }
                // It reaches the newest message, so it isn't a window: the
                // newest kept, and the latest page when it comes, join it.
                if page.newest {
                    self.attach();
                }
            }
        }
        self.join();
    }

    /// Once the window reaches the newest messages kept, they show with it.
    fn join(&mut self) {
        let reached = self.latest.as_ref().is_some_and(|latest| {
            match (
                self.shown.messages.keys().next_back(),
                latest.messages.keys().next(),
            ) {
                (Some(newest), Some(oldest)) => newest >= oldest,
                _ => false,
            }
        });
        if reached {
            self.attach();
        }
    }

    /// The window reaches the present: the newest messages kept join it,
    /// newer as they are for following live events.
    fn attach(&mut self) {
        self.cut = false;
        if let Some(latest) = self.latest.take() {
            for (order, message) in latest.messages {
                self.rendered.remove(&order);
                self.shown.messages.insert(order, message);
            }
        }
    }

    /// Keeps recent message metadata when closing, of the channel's newest
    /// messages: a window goes. Decoded previews are owned by the shared
    /// byte-bounded cache.
    pub(super) fn shelve(&mut self) {
        self.present();
        self.trim();
        self.pictures.clear();
        self.requested.clear();
        self.visible.clear();
        self.originals.clear();
        // Rendered messages hold their previews; they render again on opening.
        self.rendered = HashMap::new();
    }

    /// Keeps only the newest [`KEPT_MESSAGES`]; the older ones load again.
    pub(super) fn trim(&mut self) {
        self.latest
            .as_mut()
            .unwrap_or(&mut self.shown)
            .keep_newest(KEPT_MESSAGES);
    }

    /// Its newest messages to keep on disk, once they've changed. An answer
    /// only this account sees is never kept: it lives as long as the app.
    pub(super) fn take_changes(&mut self) -> Option<(String, Vec<Message>)> {
        if !std::mem::take(&mut self.dirty) {
            return None;
        }
        let newest = &self.latest.as_ref().unwrap_or(&self.shown).messages;
        let kept = || newest.values().filter(|message| !message.ephemeral);
        let skip = kept()
            .count()
            .saturating_sub(yapfast_discord::cache::CHANNEL_MESSAGES);
        Some((self.channel.clone(), kept().skip(skip).cloned().collect()))
    }

    /// Hides the ephemeral message `item` for good, as Discord's "Dismiss
    /// message" does, asking Discord nothing: there's no endpoint for it.
    /// Returns whether it was here to hide.
    pub fn dismiss(&mut self, item: &str) -> bool {
        let Some(order) = item
            .strip_prefix("d:")
            .and_then(|id| id.parse::<u64>().ok())
        else {
            return false;
        };
        if !self.message(order).is_some_and(|message| message.ephemeral) {
            return false;
        }
        self.shown.messages.remove(&order);
        if let Some(latest) = &mut self.latest {
            latest.messages.remove(&order);
        }
        self.rendered.remove(&order);
        // An update the app sends after, as to a deferred answer, finds
        // nothing to change; this keeps a page from bringing it back.
        self.deleted.insert(order);
        true
    }

    fn insert(&mut self, message: Message) {
        if self.deleted.contains(&message.order()) {
            return;
        }
        self.dirty = true;
        if let Some(nonce) = &message.nonce {
            self.pending.retain(|pending| &pending.nonce != nonce);
        }
        self.rendered.remove(&message.order());
        self.shown.messages.insert(message.order(), message);
    }

    /// Adds a message to the newest kept while a window shows.
    fn insert_latest(&mut self, message: Message) {
        if self.deleted.contains(&message.order()) {
            return;
        }
        if let Some(nonce) = &message.nonce {
            self.pending.retain(|pending| &pending.nonce != nonce);
        }
        if let Some(latest) = &mut self.latest {
            self.dirty = true;
            latest.messages.insert(message.order(), message);
        }
    }

    /// A loaded message, shown or kept.
    pub(super) fn message(&self, order: u64) -> Option<&Message> {
        self.shown
            .messages
            .get(&order)
            .or_else(|| self.latest.as_ref()?.messages.get(&order))
    }

    /// Applies a gateway event; returns whether the shown messages changed.
    pub fn live(&mut self, event: &Live) -> bool {
        if let Live::Deleted { channel, id } = event
            && *channel == self.channel
        {
            self.deleted.insert(id.parse().unwrap_or_default());
        }
        // The newest kept behind a window follow it as a closed channel's do.
        if self.latest.is_some() {
            if let Live::Created(message) = event
                && message.channel_id == self.channel
            {
                self.insert_latest(message.clone());
            } else if let Some(latest) = &mut self.latest {
                self.dirty |= change(&mut latest.messages, &self.channel, event).is_some();
            }
            if let Some(latest) = &mut self.latest {
                latest.keep_newest(KEPT_MESSAGES);
            }
        }
        let changed = self.apply_live(event);
        self.dirty |= changed;
        changed
    }

    /// Whether a name, avatar or role its messages show changed since they
    /// were rendered, as a member list teaches them; it's dirty if so.
    pub(super) fn names_changed(&mut self, discord: &Discord) -> bool {
        let changed = discord.names_version() != self.rendered_with.names;
        self.dirty |= changed;
        changed
    }

    fn apply_live(&mut self, event: &Live) -> bool {
        match event {
            // A window of older messages takes no new ones.
            Live::Created(message) if message.channel_id == self.channel => {
                if self.detached() {
                    return false;
                }
                self.insert(message.clone());
                true
            }
            // Rendered with what Names has, which publishing checks.
            Live::Names => true,
            _ => match change(&mut self.shown.messages, &self.channel, event) {
                Some(order) => {
                    self.rendered.remove(&order);
                    true
                }
                None => false,
            },
        }
    }

    /// Lets go of the oldest messages well above those in view, once a
    /// busy channel holds [`LET_GO_AFTER`] more than it keeps, so following
    /// it doesn't hold every message that came; returns whether any went.
    /// Only for a timeline that follows its newest message: rows above go
    /// without moving it then. They load again as the timeline nears them.
    pub(super) fn let_go_above_view(&mut self) -> bool {
        let messages = &self.shown.messages;
        if self.detached() || messages.len() <= KEPT_MESSAGES + LET_GO_AFTER {
            return false;
        }
        // Without a view, nothing is known to be off screen.
        let Some(oldest) = self.visible.iter().min() else {
            return false;
        };
        let in_view = messages.range(oldest..).count();
        let keep = (in_view + KEPT_ABOVE_VIEW).max(KEPT_MESSAGES);
        if messages.len() <= keep + LET_GO_AFTER {
            return false;
        }
        self.shown.keep_newest(keep);
        true
    }

    /// Shows the message at once and sends it in the background.
    pub fn send(
        &mut self,
        discord: &Discord,
        done: &UnboundedSender<Done>,
        body: &str,
        reply: Option<String>,
        options: SendOptions,
        files: Vec<OutgoingFile>,
    ) -> Result<(), &'static str> {
        let limit = super::max_chars(discord);
        let over_limit = body.chars().take(limit + 1).count() > limit;
        if (body.trim().is_empty() && files.is_empty())
            || (over_limit && options.split_delay.is_none())
        {
            return Err(super::too_long(limit));
        }
        if files.len() > yapfast_discord::api::MAX_FILES {
            return Err("A Discord message carries up to 10 files.");
        }
        let files = files
            .into_iter()
            .map(
                |OutgoingFile {
                     path,
                     name,
                     spoiler,
                 }| {
                    let metadata =
                        std::fs::metadata(&path).map_err(|_| "Yapfast could not read a file.")?;
                    if !metadata.is_file() || name.is_empty() {
                        return Err("Choose a file to send.");
                    }
                    Ok(PendingFile {
                        path,
                        name,
                        size: metadata.len(),
                        spoiler,
                    })
                },
            )
            .collect::<Result<Vec<_>, &'static str>>()?;
        let reply = match reply {
            Some(item) => Some(
                sent_id(&item)
                    .ok_or("You can reply once that message has been sent.")?
                    .to_owned(),
            ),
            None => None,
        };
        let (body, remaining) = if over_limit {
            let mut parts = super::split_message::parts(body, limit);
            let first = parts.next().ok_or(super::too_long(limit))?;
            (first, parts.collect::<VecDeque<_>>())
        } else {
            (body.to_owned(), VecDeque::new())
        };
        let nonce = self.enqueue(body, reply, options, files);
        if !remaining.is_empty() {
            self.continuations
                .insert(nonce.clone(), (options, remaining));
        }
        self.start_send(discord, done, &nonce, Duration::ZERO);
        Ok(())
    }

    /// Two parts can start in the same millisecond. Use the first free
    /// snowflake for this channel, leaving interaction nonces alone.
    pub(super) fn reserve_nonce(&mut self, now_ms: u64) -> String {
        let mut id = yapfast_discord::message::snowflake_at(now_ms);
        loop {
            let nonce = id.to_string();
            if self.sent.insert(nonce.clone()) {
                return nonce;
            }
            id += 1;
        }
    }

    fn enqueue(
        &mut self,
        body: String,
        reply: Option<String>,
        options: SendOptions,
        files: Vec<PendingFile>,
    ) -> String {
        let nonce = self.reserve_nonce(crate::clock::now_ms());
        self.pending.push(Pending {
            nonce: nonce.clone(),
            body,
            reply,
            options,
            files,
            failed: false,
            upload_percent: 0,
        });
        nonce
    }

    fn start_send(
        &mut self,
        discord: &Discord,
        done: &UnboundedSender<Done>,
        nonce: &str,
        delay: Duration,
    ) {
        let Some(pending) = self
            .pending
            .iter_mut()
            .find(|pending| pending.nonce == nonce)
        else {
            return;
        };
        pending.failed = false;
        let (discord, done) = (discord.clone(), done.clone());
        let (room, guild, channel) = (self.room.clone(), self.guild.clone(), self.channel.clone());
        let (nonce, body, reply, options) = (
            nonce.to_owned(),
            pending.body.clone(),
            pending.reply.clone(),
            pending.options,
        );
        let files: Vec<_> = pending
            .files
            .iter()
            .map(|file| {
                (
                    upload_name(&file.name, file.spoiler),
                    file.path.clone(),
                    file.size,
                )
            })
            .collect();
        let total = files.iter().map(|file| file.2).sum::<u64>();
        pending.upload_percent = if total == 0 { 100 } else { 0 };
        tokio::spawn(async move {
            if !delay.is_zero() {
                tokio::select! {
                    biased;
                    () = done.closed() => return,
                    () = tokio::time::sleep(delay) => {}
                }
            }
            let sending = yapfast_discord::api::Sending {
                nonce: &nonce,
                reply: reply.as_deref(),
                ping_reply: !options.quiet_reply,
                silent: options.silent,
            };
            let result = if files.is_empty() {
                discord.send(&guild, &channel, &body, sending, vec![]).await
            } else {
                let progress = Mutex::new((0_u64, 0_u8, Instant::now()));
                let (updates, upload_room, upload_nonce) =
                    (done.clone(), room.clone(), nonce.clone());
                discord
                    .send_files(&guild, &channel, &body, sending, files, move |bytes| {
                        let (sent, shown, last) = &mut *progress.lock().unwrap();
                        *sent += bytes;
                        let percent = (*sent * 100 / total) as u8;
                        if percent > *shown
                            && (percent == 100 || last.elapsed() >= Duration::from_millis(100))
                        {
                            *shown = percent;
                            *last = Instant::now();
                            let _ = updates.send(Done::UploadProgress {
                                room: upload_room.clone(),
                                nonce: upload_nonce.clone(),
                                percent,
                            });
                        }
                    })
                    .await
            }
            .map_err(|error| error.to_string());
            let _ = done.send(Done::Sent {
                room,
                nonce,
                result,
            });
        });
    }

    pub fn sent(&mut self, nonce: &str, result: Result<Message, String>) -> Option<String> {
        match result {
            Ok(message) => {
                self.pending.retain(|pending| pending.nonce != nonce);
                self.insert(message);
                None
            }
            Err(error) => {
                if self.continuations.contains_key(nonce)
                    && !self.pending.iter().any(|pending| pending.nonce == nonce)
                {
                    // The gateway already confirmed this part.
                    return None;
                }
                for pending in &mut self.pending {
                    if pending.nonce == nonce {
                        pending.failed = true;
                    }
                }
                Some(error)
            }
        }
    }

    pub fn retry(&mut self, discord: &Discord, done: &UnboundedSender<Done>, item: &str) {
        if let Some(nonce) = item.strip_prefix("n:")
            && self.send_failed(nonce)
        {
            self.start_send(discord, done, nonce, Duration::ZERO);
        }
    }

    pub(super) fn send_failed(&self, nonce: &str) -> bool {
        self.pending
            .iter()
            .any(|pending| pending.nonce == nonce && pending.failed)
    }

    /// Keep an unfinished split send available while changing channels.
    pub(super) fn has_split_send(&self) -> bool {
        !self.continuations.is_empty()
    }

    pub(super) fn advance_send(
        &mut self,
        discord: &Discord,
        done: &UnboundedSender<Done>,
        nonce: &str,
    ) {
        if let Some((options, mut remaining)) = self.continuations.remove(nonce)
            && let Some(body) = remaining.pop_front()
        {
            let next = self.enqueue(body, None, options, vec![]);
            self.continuations
                .insert(next.clone(), (options, remaining));
            self.start_send(
                discord,
                done,
                &next,
                options.split_delay.unwrap_or_default(),
            );
        }
    }

    /// Drops a message that failed to send; one still sending may arrive anyway.
    pub fn cancel(&mut self, item: &str) -> bool {
        let count = self.pending.len();
        self.pending.retain(|pending| {
            !(Some(pending.nonce.as_str()) == item.strip_prefix("n:") && pending.failed)
        });
        let canceled = self.pending.len() != count;
        if canceled && let Some(nonce) = item.strip_prefix("n:") {
            self.continuations.remove(nonce);
        }
        canceled
    }

    pub fn edit(
        &mut self,
        discord: &Discord,
        done: &UnboundedSender<Done>,
        item: String,
        body: String,
    ) -> Result<(), &'static str> {
        let limit = super::max_chars(discord);
        if body.trim().is_empty() || body.chars().count() > limit {
            return Err(super::too_long(limit));
        }
        let id = sent_id(&item)
            .ok_or("Only sent messages can be edited.")?
            .to_owned();
        let (discord, done) = (discord.clone(), done.clone());
        let (room, channel) = (self.room.clone(), self.channel.clone());
        tokio::spawn(async move {
            let result = discord
                .edit(&channel, &id, &body)
                .await
                .map_err(|error| error.to_string());
            let _ = done.send(Done::Edited { room, item, result });
        });
        Ok(())
    }

    pub fn edited(&mut self, message: Message) {
        self.live(&Live::Updated(message));
    }

    pub fn delete(&mut self, discord: &Discord, done: &UnboundedSender<Done>, item: &str) {
        let Some(id) = sent_id(item).map(str::to_owned) else {
            return;
        };
        let (discord, done) = (discord.clone(), done.clone());
        let (room, channel) = (self.room.clone(), self.channel.clone());
        tokio::spawn(async move {
            let result = discord
                .delete(&channel, &id)
                .await
                .map_err(|error| format!("Could not delete the message: {error}"));
            let _ = done.send(Done::Deleted { room, id, result });
        });
    }

    /// Pins a message, or unpins it. It shows so once Discord says it did.
    pub fn pin(
        &mut self,
        discord: &Discord,
        done: &UnboundedSender<Done>,
        item: &str,
        pinned: bool,
    ) {
        let Some(id) = sent_id(item).map(str::to_owned) else {
            return;
        };
        let (discord, done) = (discord.clone(), done.clone());
        let (room, channel) = (self.room.clone(), self.channel.clone());
        tokio::spawn(async move {
            let result = discord.pin(&channel, &id, pinned).await.map_err(|error| {
                format!(
                    "Could not {} the message: {error}",
                    if pinned { "pin" } else { "unpin" }
                )
            });
            let _ = done.send(Done::Pinned {
                room,
                id,
                pinned,
                result,
            });
        });
    }

    /// Suppresses every embed on a message for everyone in the channel.
    pub fn suppress_embeds(&mut self, discord: &Discord, done: &UnboundedSender<Done>, item: &str) {
        let Some(id) = sent_id(item).map(str::to_owned) else {
            return;
        };
        let flags = id
            .parse::<u64>()
            .ok()
            .and_then(|order| self.shown.messages.get(&order))
            .map_or(0, |message| message.flags);
        let (discord, done) = (discord.clone(), done.clone());
        let (room, channel) = (self.room.clone(), self.channel.clone());
        tokio::spawn(async move {
            let result = discord
                .suppress_embeds(&channel, &id, flags)
                .await
                .map_err(|error| format!("Could not remove the embeds: {error}"));
            let _ = done.send(Done::EmbedsSuppressed { room, result });
        });
    }

    /// Marks a message pinned or not, as Discord said it now is, ahead of
    /// the gateway's update.
    pub fn pinned(&mut self, id: &str, pinned: bool) {
        let order = id.parse().unwrap_or_default();
        for run in std::iter::once(&mut self.shown).chain(self.latest.as_mut()) {
            if let Some(message) = run.messages.get_mut(&order)
                && message.pinned != pinned
            {
                message.pinned = pinned;
                self.dirty = true;
            }
        }
        self.rendered.remove(&order);
    }

    pub fn deleted(&mut self, id: &str) {
        let order = id.parse().unwrap_or_default();
        self.deleted.insert(order);
        let latest = self
            .latest
            .as_mut()
            .is_some_and(|latest| latest.messages.remove(&order).is_some());
        self.dirty |= self.shown.messages.remove(&order).is_some() || latest;
    }

    /// Adds this account's reaction, or removes it if it is there. The
    /// change shows when the gateway reports it.
    pub fn react(
        &mut self,
        discord: &Discord,
        done: &UnboundedSender<Done>,
        item: &str,
        key: &str,
    ) {
        let Some(message) =
            sent_id(item).and_then(|id| self.message(id.parse().unwrap_or_default()))
        else {
            return;
        };
        // A custom emoji picked comes as `name:id`, which a reaction shown has
        // as its API form.
        let known = message
            .reactions
            .iter()
            .find(|reaction| reaction.key == key || reaction.emoji == key);
        let emoji = known
            .map_or(key, |reaction| reaction.emoji.as_str())
            .to_owned();
        let add = !known.is_some_and(|reaction| reaction.me);
        let pending = (message.id.clone(), emoji.clone());
        if !self.reacting.lock().unwrap().insert(pending.clone()) {
            return;
        }
        let (discord, done, reacting) = (discord.clone(), done.clone(), self.reacting.clone());
        let (room, channel, id) = (self.room.clone(), self.channel.clone(), message.id.clone());
        tokio::spawn(async move {
            let result = discord.react(&channel, &id, &emoji, add).await;
            reacting.lock().unwrap().remove(&pending);
            if let Err(error) = result {
                let _ = done.send(Done::Failed {
                    room,
                    message: error.to_string(),
                });
            }
        });
    }

    /// Removes `user`'s reaction to `item` with `key`, as a moderator.
    pub fn remove_reactor(
        &self,
        discord: &Discord,
        done: &UnboundedSender<Done>,
        item: &str,
        key: &str,
        user: String,
    ) {
        let Some(message) =
            sent_id(item).and_then(|id| self.message(id.parse().unwrap_or_default()))
        else {
            return;
        };
        let Some(emoji) = message
            .reactions
            .iter()
            .find(|reaction| reaction.key == key)
            .map(|reaction| reaction.emoji.clone())
        else {
            return;
        };
        let (discord, done) = (discord.clone(), done.clone());
        let (room, channel, id) = (self.room.clone(), self.channel.clone(), message.id.clone());
        tokio::spawn(async move {
            if let Err(error) = discord.remove_reaction(&channel, &id, &emoji, &user).await {
                let _ = done.send(Done::Failed {
                    room,
                    message: format!("Couldn't remove the reaction: {error}"),
                });
            }
        });
    }

    /// Who reacted to `item` with `key`: a page of them, as
    /// [`Event::Reactors`].
    pub fn reactors(
        &self,
        discord: &Discord,
        events: &UnboundedSender<Event>,
        item: String,
        key: String,
        after: Option<String>,
        limit: u32,
    ) {
        let emoji = sent_id(&item)
            .and_then(|id| self.message(id.parse().unwrap_or_default()))
            .and_then(|message| {
                let reaction = message
                    .reactions
                    .iter()
                    .find(|reaction| reaction.key == key)?;
                Some((message.id.clone(), reaction.emoji.clone()))
            });
        let room = self.room.clone();
        let Some((id, emoji)) = emoji else {
            let _ = events.send(Event::Reactors {
                room,
                item,
                key,
                after,
                limit,
                result: Err("That reaction is gone.".into()),
            });
            return;
        };
        let (discord, events) = (discord.clone(), events.clone());
        let (guild, channel) = (self.guild.clone(), self.channel.clone());
        tokio::spawn(async move {
            let result = discord
                .reactors(&guild, &channel, &id, &emoji, after.as_deref(), limit)
                .await
                .map(|people| {
                    people
                        .into_iter()
                        .map(|person| crate::chat::Reactor {
                            id: person.id,
                            name: person.name,
                            username: person.username,
                            avatar: person.avatar,
                            me: person.me,
                        })
                        .collect()
                })
                .map_err(|error| {
                    tracing::warn!(failure = ?yapfast_discord::api::request_failure(&error), "could not list reactions");
                    format!("Couldn't load who reacted: {error}")
                });
            let _ = events.send(Event::Reactors {
                room,
                item,
                key,
                after,
                limit,
                result,
            });
        });
    }

    /// Votes for `answers` of `item`'s poll in place of this account's vote,
    /// or takes it back with none. The change shows when the gateway
    /// reports it.
    pub fn vote(
        &self,
        discord: &Discord,
        done: &UnboundedSender<Done>,
        item: &str,
        answers: Vec<u64>,
    ) {
        let Some(message) = self.poll_message(item) else {
            return;
        };
        let (discord, done) = (discord.clone(), done.clone());
        let (room, channel, id) = (self.room.clone(), self.channel.clone(), message.id.clone());
        tokio::spawn(async move {
            if let Err(error) = discord.vote(&channel, &id, &answers).await {
                let _ = done.send(Done::Failed {
                    room,
                    message: format!("Couldn't vote: {error}"),
                });
            }
        });
    }

    /// Closes this account's poll in `item` now.
    pub fn end_poll(&self, discord: &Discord, done: &UnboundedSender<Done>, item: &str) {
        let Some(message) = self.poll_message(item) else {
            return;
        };
        let (discord, done) = (discord.clone(), done.clone());
        let (room, channel, id) = (self.room.clone(), self.channel.clone(), message.id.clone());
        tokio::spawn(async move {
            if let Err(error) = discord.end_poll(&channel, &id).await {
                let _ = done.send(Done::Failed {
                    room,
                    message: format!("Couldn't end the poll: {error}"),
                });
            }
        });
    }

    /// Who voted for `answer` of `item`'s poll: a page of them, as
    /// [`Event::Reactors`] with the answer's id as its key.
    pub fn voters(
        &self,
        discord: &Discord,
        events: &UnboundedSender<Event>,
        item: String,
        answer: u64,
        after: Option<String>,
        limit: u32,
    ) {
        let room = self.room.clone();
        let key = answer.to_string();
        let Some(id) = self.poll_message(&item).map(|message| message.id.clone()) else {
            let _ = events.send(Event::Reactors {
                room,
                item,
                key,
                after,
                limit,
                result: Err("That poll is gone.".into()),
            });
            return;
        };
        let (discord, events) = (discord.clone(), events.clone());
        let (guild, channel) = (self.guild.clone(), self.channel.clone());
        tokio::spawn(async move {
            let result = discord
                .voters(&guild, &channel, &id, answer, after.as_deref(), limit)
                .await
                .map(|people| {
                    people
                        .into_iter()
                        .map(|person| crate::chat::Reactor {
                            id: person.id,
                            name: person.name,
                            username: person.username,
                            avatar: person.avatar,
                            me: person.me,
                        })
                        .collect()
                })
                .map_err(|error| {
                    tracing::warn!(failure = ?yapfast_discord::api::request_failure(&error), "could not list voters");
                    format!("Couldn't load who voted: {error}")
                });
            let _ = events.send(Event::Reactors {
                room,
                item,
                key,
                after,
                limit,
                result,
            });
        });
    }

    /// The loaded message `item` names, when it has a poll.
    fn poll_message(&self, item: &str) -> Option<&Message> {
        sent_id(item)
            .and_then(|id| self.message(id.parse().unwrap_or_default()))
            .filter(|message| message.poll.is_some())
    }

    pub fn picture(&mut self, url: String, picture: Option<Arc<Picture>>) {
        // One that finished after the channel closed and gave it up.
        if !self.requested.contains(&url) {
            return;
        }
        if let Some(picture) = &picture {
            self.previews
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .insert(url.clone(), picture.clone());
        }
        for (order, message) in &self.shown.messages {
            if message.attachments.iter().any(|attachment| {
                attachment.preview_url.as_ref() == Some(&url)
                    || attachment.still_url.as_ref() == Some(&url)
            }) {
                self.rendered.remove(order);
            }
        }
        self.pictures.insert(url, picture);
    }

    /// Drops the previous view's decoded handles and asks only for media in
    /// the new view. Cached previews can return without reading their files.
    pub(super) fn visible(&mut self, items: Vec<String>) -> bool {
        let visible: HashSet<_> = items
            .iter()
            .filter_map(|item| discord::item_order(item))
            .collect();
        if self.visible == visible {
            return false;
        }
        self.visible = visible;
        let urls: HashSet<_> = self
            .shown
            .messages
            .iter()
            .filter(|(order, _)| self.visible.contains(order))
            .flat_map(|(_, message)| &message.attachments)
            .flat_map(|attachment| attachment.preview_url.iter().chain(&attachment.still_url))
            .collect();
        self.pictures.retain(|url, _| urls.contains(url));
        self.requested.retain(|url| urls.contains(url));
        // Rows with a preview render again, to take theirs or let it go;
        // the rest show the same wherever the view is. Following a busy
        // channel moves the view at each message.
        let shown = &self.shown.messages;
        self.rendered.retain(|order, _| {
            !shown.get(order).is_some_and(|message| {
                message.attachments.iter().any(|attachment| {
                    attachment.preview_url.is_some() || attachment.still_url.is_some()
                })
            })
        });
        true
    }

    /// The originals to ask Discord for, of the replies on screen Discord
    /// said nothing about. One already loaded, or deleted while the channel
    /// was open, needs no asking.
    pub(super) fn originals_wanted(&mut self) -> Vec<String> {
        let wanted: HashSet<String> = self
            .visible
            .iter()
            .filter_map(|order| match &self.shown.messages.get(order)?.reply {
                Some(DiscordReply::Unknown { id })
                    if !id.is_empty() && !self.originals.contains_key(id) =>
                {
                    Some(id.clone())
                }
                _ => None,
            })
            .collect();
        wanted
            .into_iter()
            .filter(|id| {
                let order = id.parse().unwrap_or_default();
                let known = if self.deleted.contains(&order) {
                    Some(DiscordReply::Deleted)
                } else {
                    self.message(order).map(DiscordReply::quoting)
                };
                self.originals.insert(id.clone(), false);
                match known {
                    Some(known) => {
                        self.original(id, Ok(Some(known)));
                        false
                    }
                    None => true,
                }
            })
            .collect()
    }

    /// Asks Discord for the originals of the replies on screen, one after
    /// another.
    fn load_originals(&mut self, discord: &Discord, done: &UnboundedSender<Done>) {
        // Offline, they wait for the publish that comes with Discord back.
        if discord.snapshots().borrow().status != Status::Online {
            return;
        }
        let wanted = self.originals_wanted();
        if wanted.is_empty() {
            return;
        }
        let (discord, done) = (discord.clone(), done.clone());
        let (room, guild, channel) = (self.room.clone(), self.guild.clone(), self.channel.clone());
        self.tasks.spawn(async move {
            for id in wanted {
                let result = discord
                    .original(&guild, &channel, &id)
                    .await
                    .inspect_err(|error| {
                        tracing::trace!(failure = ?yapfast_discord::api::request_failure(error), "reply lookup failed");
                    })
                    .map_err(|error| error.to_string());
                let _ = done.send(Done::Original {
                    room: room.clone(),
                    id,
                    result,
                });
            }
        });
    }

    /// What came of looking up an original: the replies quoting it show it,
    /// or that it's gone. Without an answer, they say it couldn't be loaded.
    pub(super) fn original(&mut self, id: &str, result: Result<Option<DiscordReply>, String>) {
        let quote = match result {
            Ok(original) => {
                self.originals.remove(id);
                Some(original.unwrap_or(DiscordReply::Deleted))
            }
            Err(_) => {
                self.originals.insert(id.to_owned(), true);
                None
            }
        };
        let quotes = |message: &Message| matches!(&message.reply, Some(DiscordReply::Unknown { id: original }) if original == id);
        for run in std::iter::once(&mut self.shown).chain(self.latest.as_mut()) {
            for (order, message) in run
                .messages
                .iter_mut()
                .filter(|(_, message)| quotes(message))
            {
                self.rendered.remove(order);
                if let Some(quote) = &quote {
                    message.reply = Some(quote.clone());
                    self.dirty = true;
                }
            }
        }
    }

    /// A sent message's attachment at `index`.
    pub(super) fn attachment(
        &self,
        item: &str,
        index: usize,
    ) -> Option<&yapfast_discord::message::Attachment> {
        sent_id(item)
            .and_then(|id| self.message(id.parse().unwrap_or_default()))
            .and_then(|message| message.attachments.get(index))
    }

    pub fn save(
        &mut self,
        discord: &Discord,
        done: &UnboundedSender<Done>,
        item: &str,
        index: usize,
        path: PathBuf,
    ) {
        let attachment = self.attachment(item, index);
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let room = self.room.clone();
        let Some(url) = attachment.map(|attachment| attachment.url.clone()) else {
            let _ = done.send(Done::Saved {
                room,
                name,
                result: Err("That message has no file to save."),
            });
            return;
        };
        let (discord, done) = (discord.clone(), done.clone());
        tokio::spawn(async move {
            let result = discord
                .save_attachment(&url, &path, MAX_SAVE_BYTES)
                .await
                .map_err(|error| {
                    if error.is::<std::io::Error>() {
                        tracing::warn!(path = %path.display(), %error, "attachment write failed");
                        "Could not write the file. Choose another folder."
                    } else {
                        let host = url.split('/').nth(2).unwrap_or("?");
                        let detail: String =
                            format!("{error}").chars().take(200).collect();
                        tracing::warn!(host, path = %path.display(), detail = %detail, "attachment download failed");
                        "Could not download the file from Discord. Try again."
                    }
                });
            let _ = done.send(Done::Saved { room, name, result });
        });
    }

    /// Downloads an attachment's picture for the clipboard: a GIF that plays
    /// from a video gives its still.
    pub fn copy(
        &mut self,
        discord: &Discord,
        done: &UnboundedSender<Done>,
        item: &str,
        index: usize,
    ) {
        let room = self.room.clone();
        let Some(url) = self.attachment(item, index).map(|attachment| {
            attachment
                .still_url
                .as_deref()
                .unwrap_or(&attachment.url)
                .to_owned()
        }) else {
            let _ = done.send(Done::Copied {
                room,
                picture: Err("This picture is no longer available."),
            });
            return;
        };
        let (discord, done) = (discord.clone(), done.clone());
        self.tasks.spawn(async move {
            let picture = discord
                .download_now(&url, MAX_PREVIEW_DOWNLOAD_BYTES)
                .await
                .map_err(|_| "Yapfast couldn't copy this picture. Save it instead.");
            let _ = done.send(Done::Copied { room, picture });
        });
    }

    /// Downloads an image attachment at viewing size, through Discord's media
    /// proxy, and decodes it for the viewer.
    pub fn view_image(
        &mut self,
        discord: &Discord,
        done: &UnboundedSender<Done>,
        request: u64,
        item: String,
        index: usize,
    ) {
        let room = self.room.clone();
        let Some(url) = self
            .attachment(&item, index)
            .and_then(|attachment| attachment.view_url.clone())
        else {
            let _ = done.send(Done::Image {
                request,
                room,
                item,
                index,
                picture: Err("This image is no longer available."),
            });
            return;
        };
        let (discord, done) = (discord.clone(), done.clone());
        self.tasks.spawn(async move {
            let size = (crate::chat::VIEW_WIDTH, crate::chat::VIEW_HEIGHT);
            let picture = if let Some(kept) = super::render::cached_still(&url, size).await {
                Ok(kept)
            } else {
                match discord.download_now(&url, MAX_PREVIEW_DOWNLOAD_BYTES).await {
                    Ok(data) => tokio::task::spawn_blocking({
                        let url = url.clone();
                        move || super::render::decode(&url, &data, size)
                    })
                    .await
                    .ok()
                    .flatten()
                    .map(Arc::new)
                    .ok_or("Yapfast can't show this image. Save it to open it elsewhere."),
                    Err(error) => {
                        // The address stays out of the log: it names the attachment.
                        let status = error
                            .downcast_ref::<Refused>()
                            .map(|Refused(status)| status.as_u16());
                        let stalled = error.is::<Stalled>();
                        tracing::warn!(?status, stalled, "could not download an image to view");
                        Err(if stalled {
                            "Discord stopped sending this image. Try again."
                        } else {
                            "Yapfast couldn't download this image from Discord. Try again."
                        })
                    }
                }
            };
            let _ = done.send(Done::Image {
                request,
                room,
                item,
                index,
                picture,
            });
        });
    }

    /// The channel as Yapfast's timeline. Starts downloading image previews it
    /// lacks. Messages that didn't change since the last time come from
    /// [`OpenChannel::rendered`].
    pub fn publish(
        &mut self,
        discord: &Discord,
        done: &UnboundedSender<Done>,
    ) -> Vec<Arc<ChatMessage>> {
        while self.tasks.try_join_next().is_some() {}
        self.load_originals(discord, done);
        let snapshot = discord.snapshots().borrow().clone();
        let me = snapshot.user_id.clone().unwrap_or_default();
        let server = snapshot
            .servers
            .iter()
            .find(|server| server.id == self.guild)
            .cloned();
        let may_pin = server.as_ref().is_none_or(|server| {
            server.server.channel(&self.channel).is_some_and(|channel| {
                server.channel_permissions(channel, &me, &server.marks.roles)
                    & yapfast_discord::ready::permission::PIN_MESSAGES
                    != 0
            })
        });
        let may_forward = server.as_ref().is_none_or(|server| {
            server
                .server
                .channel(&self.channel)
                .is_some_and(|channel| server.forwards_from(channel, &me, &server.marks.roles))
        });
        let deletes = server.as_ref().map_or(Deletes::Own, |server| {
            server
                .server
                .channel(&self.channel)
                .map_or(Deletes::Own, |channel| {
                    server.deletes(channel, &me, &server.marks.roles)
                })
        });
        // In the server, not the channel, as Discord's client asks before it
        // marks a timed out author (canManageUser).
        let moderates = server.as_ref().is_some_and(|server| {
            server.server_permissions(&me, &server.marks.roles)
                & yapfast_discord::ready::permission::MODERATE_MEMBERS
                != 0
        });
        let rendering = Rendering {
            names: discord.names_version(),
            me: me.clone(),
            blocked: snapshot.blocked.clone(),
            ignored: snapshot.ignored.clone(),
            server: server.clone(),
            may_pin,
            may_forward,
            deletes,
            moderates,
        };
        if !rendering.alike(&self.rendered_with) {
            self.rendered.clear();
        }
        self.rendered_with = rendering;
        let server = server.as_ref();
        let mut wanted = Vec::new();
        // Messages waiting to send show after the newest, not after a window.
        let pending = if self.detached() {
            &[][..]
        } else {
            &self.pending[..]
        };
        let mut rows = Vec::with_capacity(self.shown.messages.len() + pending.len());
        let mut kept = std::mem::take(&mut self.rendered);
        for (order, message) in &self.shown.messages {
            // Its row's id, written out only for a row made anew.
            let (prefix, key) = match &message.nonce {
                Some(nonce) if self.sent.contains(nonce) => ("n:", nonce),
                _ => ("d:", &message.id),
            };
            let row = match kept.remove(order) {
                // A thread it leads to changes apart from the message.
                Some(row)
                    if row.id.strip_prefix(prefix) == Some(key.as_str())
                        && row.thread.as_deref()
                            == self
                                .thread_link(
                                    &snapshot.names,
                                    server.map(|server| &**server),
                                    message,
                                )
                                .as_ref() =>
                {
                    row
                }
                _ => {
                    let id = format!("{prefix}{key}");
                    Arc::new(self.render(discord, &snapshot, server, message, id, &mut wanted))
                }
            };
            self.rendered.insert(*order, Arc::clone(&row));
            rows.push(row);
        }
        let (me_name, me_avatar) = discord.author(Some(&self.guild), &me, "You", None);
        let me_color = server.and_then(|server| discord.color(server, &me));
        // Dressed as the sent message will be, so nothing pops in on send.
        let me_decoration = discord.decoration(Some(&self.guild), &me);
        let me_style = discord
            .style(Some(&self.guild), &me)
            .map(|style| Arc::new(style.into()));
        let me_gradient = server.and_then(|server| discord.gradient(server, &me));
        let me_tag = discord::server_tag(discord.server_tag(&me));
        for pending in pending {
            let (body, mentions) = rendered(discord, server.map(|server| &**server), &pending.body);
            rows.push(Arc::new(ChatMessage {
                id: format!("n:{}", pending.nonce),
                item: format!("n:{}", pending.nonce),
                author: me_name.clone(),
                sender: discord::sender_id(&me),
                spoilers: true,
                avatar: Some(me_avatar.clone()),
                decoration: me_decoration.clone(),
                style: me_style.clone(),
                color: me_color,
                color_end: me_gradient,
                tag: me_tag.clone(),
                // Sent with its mentions in Discord's form, shown with their names.
                body,
                mentions,
                formatted: true,
                own: true,
                delivery: if pending.failed {
                    Delivery::Failed
                } else if pending.files.is_empty() {
                    Delivery::Sending
                } else {
                    Delivery::Uploading(pending.upload_percent)
                },
                reply: pending.reply.as_ref().and_then(|id| {
                    let original = self.message(id.parse().unwrap_or_default())?;
                    let (body, emoji) =
                        reply_snippet(discord, server.map(|server| &**server), &original.content);
                    let (author, avatar) = discord.message_author(Some(&self.guild), original);
                    Some(Reply {
                        author,
                        avatar: Some(avatar),
                        body,
                        has_image: original.has_image(),
                        emoji,
                        item: Some(format!("d:{id}")),
                        color: server.and_then(|server| discord.color(server, &original.author_id)),
                        tag: discord::server_tag(discord.server_tag(&original.author_id)),
                    })
                }),
                attachments: pending
                    .files
                    .iter()
                    .map(|file| Attachment {
                        name: file.name.clone(),
                        size: Some(file.size),
                        image: false,
                        dimensions: None,
                        preview: None,
                        preview_failed: false,
                        placement: Placement::Message,
                        from_embed: false,
                        gif: None,
                        url: None,
                        spoiler: file.spoiler,
                        video: false,
                        audio: false,
                        description: None,
                    })
                    .collect(),
                ..Default::default()
            }));
        }
        for url in wanted {
            self.fetch_picture(discord, done, url);
        }
        rows
    }

    /// A loaded message as the timeline shows it, with `id` for its row.
    /// Previews it lacks go in `wanted`.
    fn render(
        &self,
        discord: &Discord,
        snapshot: &Snapshot,
        server: Option<&MarkedServer>,
        message: &Message,
        id: String,
        wanted: &mut Vec<String>,
    ) -> ChatMessage {
        let me = snapshot.user_id.as_deref().unwrap_or_default();
        let own = message.author_id == me;
        let (author, avatar) = discord.message_author(Some(&self.guild), message);
        let marks = server.map(|server| &*server.marks);
        let server = server.map(|server| &*server.server);
        let (body, mentions) = rendered(discord, server, &message.content);
        let guild = (self.guild != yapfast_discord::ready::PRIVATE).then_some(self.guild.as_str());
        let notice = chat_notice(discord, guild, server, message);
        let body = match notice
            .as_ref()
            .map(|notice| notice.text.as_str())
            .or(message.system.as_deref())
        {
            Some(system) => system_body(&author, system),
            None => body,
        };
        let attachments = message
            .attachments
            .iter()
            .map(|attachment| {
                let mut preview_of = |url: &String| match self.pictures.get(url) {
                    Some(picture) => Some(picture.clone()),
                    None => {
                        if !self.visible.contains(&message.order()) {
                            return None;
                        }
                        if let Some(picture) = self
                            .previews
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner())
                            .get(url)
                        {
                            return Some(Some(picture));
                        }
                        wanted.push(url.clone());
                        None
                    }
                };
                let mut preview = attachment.preview_url.as_ref().and_then(&mut preview_of);
                // A GIF's video that can't be shown gives way to its picture.
                if matches!(preview, Some(None))
                    && let Some(still) = &attachment.still_url
                {
                    preview = preview_of(still);
                }
                Attachment {
                    name: attachment.name.clone(),
                    size: attachment.size,
                    image: attachment.image && attachment.preview_url.is_some(),
                    dimensions: attachment.dimensions,
                    preview_failed: matches!(preview, Some(None)),
                    preview: preview.flatten(),
                    placement: match attachment.shown {
                        Shown::Message => Placement::Message,
                        Shown::Embed(index) | Shown::Poster(index) => Placement::Embed(index),
                        Shown::Thumbnail(index) => Placement::Thumbnail(index),
                        Shown::Sticker => Placement::Sticker,
                        Shown::Component(slot) => Placement::Component(slot),
                    },
                    from_embed: attachment.from_embed,
                    spoiler: attachment.spoiler,
                    video: attachment.video_url.is_some(),
                    audio: attachment.audio,
                    gif: super::gifs::favorite_gif(attachment),
                    url: Some(
                        attachment
                            .link_url
                            .clone()
                            .unwrap_or_else(|| attachment.url.clone()),
                    ),
                    description: attachment.description.clone(),
                }
            })
            .collect();
        let embeds = message
            .embeds
            .iter()
            .map(|embed| chat_embed(&snapshot.names.read(), server, embed))
            .collect();
        let cards = message
            .components
            .iter()
            .map(|card| chat_card(discord, server, card))
            .collect();
        let reply = message.reply.as_ref().map(|reply| match reply {
            DiscordReply::Message {
                id,
                author_id,
                author,
                webhook,
                content,
                has_image,
            } => {
                let (body, emoji) = reply_snippet(discord, server, content);
                let (author, avatar) =
                    discord.author(Some(&self.guild), author_id, author, webhook.as_deref());
                Reply {
                    author,
                    avatar: Some(avatar),
                    body,
                    has_image: *has_image,
                    emoji,
                    item: Some(format!("d:{id}")),
                    color: server.and_then(|server| discord.color(server, author_id)),
                    tag: discord::server_tag(discord.server_tag(author_id)),
                }
            }
            DiscordReply::Deleted => Reply {
                body: "The original message was deleted.".into(),
                ..Default::default()
            },
            DiscordReply::Unknown { id } => Reply {
                body: if id.is_empty() || self.originals.get(id) == Some(&true) {
                    "The original message couldn't be loaded."
                } else {
                    "Loading the original message..."
                }
                .into(),
                item: (!id.is_empty()).then(|| format!("d:{id}")),
                ..Default::default()
            },
        });
        let timestamp = message.timestamp();
        let ordinary = message.system.is_none();
        // An answer only this account sees can only be dismissed, as in
        // Discord's client: Discord has no copy to reply to, react to, pin
        // or delete.
        let shared = !message.ephemeral;
        let mention_kind = message.ping_kind(me, marks).map(Into::into);
        let has_embeds = !message.embeds.is_empty()
            || message.components.iter().any(|card| card.from_embed)
            || message
                .attachments
                .iter()
                .any(|attachment| attachment.from_embed);
        // Discord's client offers to remove embeds only from a message that
        // keeps something else: its text, stickers, components or a poll.
        let keeps_more = !message.content.is_empty()
            || message.components.iter().any(|card| !card.from_embed)
            || message.poll.is_some()
            || message
                .attachments
                .iter()
                .any(|attachment| attachment.shown == Shown::Sticker);
        let may_suppress = match self.rendered_with.deletes {
            yapfast_discord::ready::Deletes::Any => true,
            yapfast_discord::ready::Deletes::Own => own,
            yapfast_discord::ready::Deletes::None => false,
        };
        ChatMessage {
            id,
            item: format!("d:{}", message.id),
            application_id: message.application_id.clone(),
            interaction: message
                .interaction
                .as_ref()
                .map(|interaction| interaction.id.clone()),
            used: used_command(discord, Some(&self.guild), server, message).map(Box::new),
            flags: message.flags,
            author,
            sender: discord::sender_id(&message.author_id),
            spoilers: true,
            avatar: Some(avatar),
            decoration: discord.decoration(Some(&self.guild), &message.author_id),
            style: discord
                .style(Some(&self.guild), &message.author_id)
                .map(|style| Arc::new(style.into())),
            color: server.and_then(|server| discord.color(server, &message.author_id)),
            color_end: server.and_then(|server| discord.gradient(server, &message.author_id)),
            bot: message.bot,
            webhook: message.webhook.is_some(),
            tag: discord::server_tag(discord.server_tag(&message.author_id)),
            // Discord's client marks a person, not a bot, who joined in the
            // last week, unless the server itself is that new.
            new_member: server.is_some() && !message.bot && {
                let now = crate::clock::now_ms();
                now.saturating_sub(yapfast_discord::message::snowflake_ms(&self.guild))
                    >= NEW_MEMBER_MS
                    && discord
                        .joined_at(&self.guild, &message.author_id)
                        .is_some_and(|joined| now.saturating_sub(joined) < NEW_MEMBER_MS)
            },
            author_timed_out_until: self.moderated_timeout(
                discord,
                server.zip(marks),
                me,
                &message.author_id,
            ),
            forwarded: message.forwarded,
            forward_origin: message.forward_origin.as_ref().map(|origin| {
                let guild = origin.guild_id.as_deref().unwrap_or(discord::DM_GUILD);
                crate::chat::ForwardOrigin {
                    room: discord::room_id(guild, &origin.channel_id),
                    item: format!("d:{}", origin.message_id),
                    timestamp: origin.timestamp,
                }
            }),
            body,
            formatted: ordinary,
            time: crate::clock::time(timestamp),
            timestamp,
            own,
            edited: message.edited,
            deleted: false,
            blocked: snapshot.blocked.contains(&message.author_id),
            ignored: snapshot.ignored.contains(&message.author_id),
            mentions_me: mention_kind.is_some() || (own && message.highlights_me(me, marks)),
            mention_kind,
            replies_to_me: message.replies_to(me),
            delivery: Delivery::Sent,
            reply,
            reactions: message
                .reactions
                .iter()
                .map(|reaction| Reaction {
                    key: reaction.key.clone(),
                    count: reaction.count,
                    mine: reaction.me,
                })
                .collect(),
            attachments,
            embeds,
            cards,
            mentions,
            emoji: custom_emoji(message),
            left_out: message.left_out.clone().unwrap_or_default(),
            linked: message.linked.clone(),
            can_reply: ordinary && shared,
            can_edit: own && message.editable,
            can_delete: shared && self.rendered_with.deletes.allow(message, me),
            can_react: ordinary && shared,
            can_forward: message.forwardable && self.rendered_with.may_forward,
            pinned: message.pinned,
            can_pin: ordinary && shared && self.rendered_with.may_pin,
            can_suppress_embeds: shared
                && !message.forwarded
                && has_embeds
                && keeps_more
                && message.flags & yapfast_discord::message::SUPPRESS_EMBEDS == 0
                && may_suppress,
            thread: self
                .thread_link(&snapshot.names, server, message)
                .map(Box::new),
            poll: message.poll.as_ref().map(|poll| chat_poll(poll, own)),
            voice: chat_voice(message),
            notice,
        }
    }

    /// When `author`'s timeout ends, for an account that may time them out;
    /// see [`shown_timeout`]. Their roles are looked up only while they're
    /// timed out.
    fn moderated_timeout(
        &self,
        discord: &Discord,
        server: Option<(
            &yapfast_discord::ready::Server,
            &yapfast_discord::marked::ServerMarks,
        )>,
        me: &str,
        author: &str,
    ) -> Option<u64> {
        let (server, marks) = server.filter(|_| self.rendered_with.moderates)?;
        let until = discord.timed_out_until(&self.guild, author)?;
        let roles = discord.roles(&self.guild, author);
        shown_timeout(
            server,
            (me, marks.roles.as_slice()),
            (author, &roles[..]),
            until,
        )
    }

    /// Whether the list of accounts whose messages are collapsed changed.
    pub(super) fn message_visibility_changed(&self, snapshot: &Snapshot) -> bool {
        let previous = &self.rendered_with;
        (!Arc::ptr_eq(&previous.ignored, &snapshot.ignored) && previous.ignored != snapshot.ignored)
            || (!Arc::ptr_eq(&previous.blocked, &snapshot.blocked)
                && previous.blocked != snapshot.blocked)
    }

    /// Whether a thread link's name, count, or archived state changed.
    pub(super) fn links_changed(&self, snapshot: &Snapshot) -> bool {
        let server = snapshot
            .servers
            .iter()
            .find(|server| server.id == self.guild)
            .map(|server| &*server.server);
        self.rendered.iter().any(|(order, row)| {
            row.thread.is_some()
                && self.shown.messages.get(order).is_some_and(|message| {
                    row.thread.as_deref()
                        != self.thread_link(&snapshot.names, server, message).as_ref()
                })
        })
    }

    fn thread_link(
        &self,
        names: &yapfast_discord::service::SharedNames,
        server: Option<&yapfast_discord::ready::Server>,
        message: &Message,
    ) -> Option<ThreadLink> {
        let link = message.thread.as_ref()?;
        let known =
            server.and_then(|server| server.threads.iter().find(|known| known.id == link.id));
        let details = known.and_then(|known| known.thread.as_deref());
        let recent = server
            .zip(details.and_then(|details| details.recent.as_deref()))
            .map(|(server, recent)| discord::recent_message(server, &names.read(), recent));
        // Its newest message's time, else its start's, which its id holds.
        let last = details
            .map(|details| details.last_message)
            .filter(|&last| last != 0)
            .or_else(|| link.id.parse().ok())
            .unwrap_or_default();
        Some(ThreadLink {
            room: discord::room_id(&self.guild, &link.id),
            name: known.map_or_else(|| link.name.clone(), |known| known.name.clone()),
            // A notice of a thread doesn't carry its count.
            messages: details
                .map(|details| details.messages)
                .or((message.system.is_none()).then_some(link.messages)),
            archived: details.map_or(link.archived, |details| details.archived),
            recent,
            active_ms: discord::snowflake_ms(last),
        })
    }

    fn fetch_picture(&mut self, discord: &Discord, done: &UnboundedSender<Done>, url: String) {
        if !self.requested.insert(url.clone()) {
            return;
        }
        let (discord, done) = (discord.clone(), done.clone());
        let room = self.room.clone();
        self.tasks.spawn(async move {
            let picture = super::render::preview(&discord, &url).await;
            let _ = done.send(Done::Picture { room, url, picture });
        });
    }
}

/// When `author`, holding their roles and timed out `until`, has their
/// timeout shown to `me`, holding its roles, which has Moderate Members in
/// the server ([`Rendering::moderates`]): only when it outranks them, as
/// Discord's client asks (canManageUser), so never on the owner, on itself
/// or on someone whose highest role is as high.
pub(super) fn shown_timeout(
    server: &yapfast_discord::ready::Server,
    (me, my_roles): (&str, &[String]),
    (author, roles): (&str, &[String]),
    until: u64,
) -> Option<u64> {
    server
        .outranks(me, my_roles, author, roles)
        .then_some(until)
}

/// What rendering a message depends on besides the message and its
/// previews: the names known, who this account is and blocks, the server's
/// roles and channels, which mentions show by name, and this account's roles
/// there and the mentions it suppresses, which decide which mention it.
#[derive(Default)]
pub(super) struct Rendering {
    pub(super) names: u64,
    pub(super) me: String,
    pub(super) blocked: Arc<[String]>,
    pub(super) ignored: Arc<[String]>,
    pub(super) server: Option<MarkedServer>,
    /// This account may pin messages here: anyone may in a DM.
    pub(super) may_pin: bool,
    /// This account may forward messages from here: anyone may from a DM.
    pub(super) may_forward: bool,
    /// Whose messages this account may delete here.
    pub(super) deletes: Deletes,
    /// This account has Moderate Members in the server, so its messages
    /// show whom it outranks timed out.
    pub(super) moderates: bool,
}

impl Rendering {
    /// Whether messages render the same with either. A server's marks change
    /// with its channels' unread state, which messages don't show.
    pub(super) fn alike(&self, other: &Self) -> bool {
        fn channels(
            server: &yapfast_discord::ready::Server,
        ) -> impl Iterator<Item = (&String, &String)> {
            server
                .text_channels
                .iter()
                .chain(&server.voice_channels)
                .map(|channel| (&channel.id, &channel.name))
        }
        let server = match (&self.server, &other.server) {
            (Some(one), Some(other)) => {
                let (marks, others) = (&one.marks, &other.marks);
                (Arc::ptr_eq(&one.server, &other.server)
                    || (one.role_names == other.role_names
                        && one.role_colors == other.role_colors
                        && channels(one).eq(channels(other))))
                    // Whom this account outranks, for the timeout clock.
                    && (Arc::ptr_eq(&one.server, &other.server)
                        || (one.role_positions == other.role_positions
                            && one.owner_id == other.owner_id))
                    && (Arc::ptr_eq(marks, others)
                        || (marks.roles == others.roles
                            && marks.suppress_everyone == others.suppress_everyone
                            && marks.suppress_roles == others.suppress_roles))
            }
            (one, other) => one.is_none() && other.is_none(),
        };
        self.names == other.names
            && self.me == other.me
            && self.blocked == other.blocked
            && self.ignored == other.ignored
            && self.may_pin == other.may_pin
            && self.may_forward == other.may_forward
            && self.deletes == other.deletes
            && self.moderates == other.moderates
            && server
    }
}

/// The name a file goes to Discord under. Discord marks a spoiler by its name
/// starting `SPOILER_`, as its own client sends one.
pub(super) fn upload_name(name: &str, spoiler: bool) -> String {
    if spoiler && !name.starts_with(SPOILER) {
        format!("{SPOILER}{name}")
    } else {
        name.to_owned()
    }
}

const SPOILER: &str = "SPOILER_";

/// Applies an edit, a deletion or a reaction in `channel` to the messages
/// it changes; the snowflake of the one it changed, if any.
fn change(messages: &mut BTreeMap<u64, Message>, channel: &str, event: &Live) -> Option<u64> {
    match event {
        Live::Updated(message) if message.channel_id == channel => {
            let known = messages.get_mut(&message.order())?;
            // Updates don't always carry reactions; keep the counted ones,
            // and a poll's votes unless it carries them, and the original a
            // reply answers unless it says what became of it.
            let reactions = std::mem::take(&mut known.reactions);
            let reply = match &message.reply {
                Some(DiscordReply::Unknown { .. }) => known.reply.take(),
                reply => reply.clone(),
            };
            let poll = match &message.poll {
                Some(poll) if !poll.counted => known.poll.take(),
                poll => poll.clone(),
            };
            *known = Message {
                reactions,
                poll,
                reply,
                ..message.clone()
            };
            Some(message.order())
        }
        Live::Vote {
            channel: id,
            message,
            answer,
            me,
            added,
        } if id == channel => {
            let order = message.parse().unwrap_or_default();
            messages.get_mut(&order)?.vote(*answer, *me, *added);
            Some(order)
        }
        Live::Deleted {
            channel: id,
            id: message,
        } if id == channel => {
            let order = message.parse().unwrap_or_default();
            messages.remove(&order).map(|_| order)
        }
        Live::Reaction {
            channel: id,
            message,
            key,
            emoji,
            animated,
            me,
            added,
            ..
        } if id == channel => {
            let order = message.parse().unwrap_or_default();
            messages
                .get_mut(&order)?
                .react(key, emoji, *animated, *me, *added);
            Some(order)
        }
        Live::ReactionsCleared {
            channel: id,
            message,
            key,
        } if id == channel => {
            let order = message.parse().unwrap_or_default();
            messages
                .get_mut(&order)?
                .reactions
                .retain(|reaction| key.as_ref().is_some_and(|key| &reaction.key != key));
            Some(order)
        }
        _ => None,
    }
}
