//! The conversation and its timeline: messages as virtualized rows grouped
//! as Discord groups them, a new day's date and the "New" divider above the
//! first unread message, the history's edge (earlier messages loading, or
//! the conversation's start and Discord's welcome), a mention's marigold
//! tint, and the bars that jump to the first unread message and back to
//! the present. One message's content is `message/`'s. Here: where a row is
//! and what it holds; `rows.rs` the rows' looks and estimated heights,
//! `view.rs` the timeline drawn, `scroll.rs` where it's scrolled to,
//! `clocks.rs` the times it shows.
//!
//! Rows are placed at heights worked out ahead ([`row_height`]) until
//! they're built: then `widgets::Rows` measures them and the app keeps the
//! real heights. The scrollable is anchored to the bottom: it keeps the
//! distance from the end, so it follows new messages at the end and rows
//! stay put as history loads or rows grow above; rows that grow or come
//! below while someone reads earlier ones are made up for here.

use std::{sync::Arc, time::Duration};

use iced::{Color, Point, Task, widget::scrollable::Viewport};
use yapfast_core::{application::Action, chat::ChatMessage};

use crate::{
    app::{App, Message},
    theme::rgb,
};

use rows::top_space;

pub mod clocks;
pub mod keys;
mod rows;
pub mod scroll;
pub mod selection;
pub mod view;

pub use clocks::{Clock, Clocks};
#[cfg(test)]
pub use rows::undecorated;
pub use rows::{
    Edge, EmbedText, Intro, Laid, Marks, RowLook, body_of, continues, row_height, row_looks,
    same_parts, same_text,
};
pub(crate) use rows::{embed_text, message_body};

/// The timeline's scrollable, for the app's scroll tasks.
pub const TIMELINE: &str = "timeline";
/// How long the pictures rows want wait to be asked for together.
pub const ASK_EVERY: Duration = Duration::from_millis(50);
/// How long a message jumped to stays tinted.
const JUMP_LIT: Duration = Duration::from_secs(2);
/// How soon after one release on a message a second makes a double click: a
/// little over iced's 300 ms between two presses, as a release comes after
/// its press.
#[cfg(feature = "plugins")]
const DOUBLE_CLICK: Duration = Duration::from_millis(400);

/// Whether a release on `item` at `now` is the second of a double click,
/// after `last`, the release before it. Told by the releases, not by iced's
/// double click on the row, which a press on the message's text never
/// reaches: the text takes the press to start a selection.
#[cfg(feature = "plugins")]
fn is_double_click(
    last: Option<(Arc<str>, iced::time::Instant)>,
    item: &str,
    now: iced::time::Instant,
) -> bool {
    last.is_some_and(|(before, at)| {
        &*before == item && now.saturating_duration_since(at) <= DOUBLE_CLICK
    })
}

/// The timeline's Discord look: 15 px text on lines 1.3 times that, the
/// author's line 20 px and 2 more under it, 40 px avatars in a 72 px
/// gutter (16 px either side), 48 px kept right of the text for the row's
/// actions.
pub const AVATAR: f32 = 40.0;
pub const LINE_HEIGHT: f32 = 19.5;
pub const AUTHOR_LINE: f32 = 20.0;
pub const AUTHOR_GAP: f32 = 2.0;
pub const GUTTER: f32 = 72.0;
pub const END_PAD: f32 = 48.0;
/// The space above a group's first message, a date or "New" divider's
/// row, and other messages.
pub const GROUP_GAP: f32 = 18.0;

/// The gap between message groups: a plugin's, while one sets it, else
/// [`GROUP_GAP`].
#[allow(
    dead_code,
    reason = "plugin sizing is asserted through this helper in the UI tests"
)]
pub fn group_gap() -> f32 {
    #[cfg(feature = "plugins")]
    if let Some(gap) = crate::plugins_ui::group_gap() {
        return gap;
    }
    GROUP_GAP
}
const DIVIDED_GAP: f32 = 12.0;
const ROW_GAP: f32 = 1.0;

/// The space above and under each message inside a group: half the gap a
/// plugin sets between two messages, while one does, else [`ROW_GAP`].
#[cfg(test)]
pub fn row_gap() -> f32 {
    #[cfg(feature = "plugins")]
    if let Some(gap) = crate::plugins_ui::message_gap() {
        return gap / 2.0;
    }
    ROW_GAP
}
pub fn avatar(theme: &crate::theme::Theme) -> f32 {
    theme.spacing().avatar_size.unwrap_or(AVATAR)
}

pub fn gutter(theme: &crate::theme::Theme) -> f32 {
    let spacing = theme.spacing();
    avatar(theme) + 2.0 * spacing.chat_padding.unwrap_or((GUTTER - AVATAR) / 2.0)
}

/// The rows' spacing: the theme's, with the space above a group that
/// Space Between Message Groups chose, or Compact's own (Discord's 0 px)
/// while unset. A theme's cards keep their own gaps. Discord's 16 px is
/// the timeline's [`GROUP_GAP`], so each mark is that much apart from it.
pub fn row_spacing(
    theme: &crate::theme::Theme,
    prefs: &crate::layout::Prefs,
    compact: bool,
) -> crate::theme::Spacing {
    let mut spacing = theme.spacing();
    if spacing.cards_gap.is_some() {
        return spacing;
    }
    let chosen = prefs.group_spacing().or(compact.then_some(0));
    if let Some(px) = chosen {
        spacing.message_group_gap = Some(f32::from(px) + GROUP_GAP - 16.0);
    }
    spacing
}
/// The divider's line and what's on it, and the space under the last row,
/// over the typing strip, as Discord's.
const DIVIDER: f32 = 26.0;
pub(crate) const TAIL: f32 = 8.0;
/// A message's content is padded 2 px above and below.
pub const CONTENT_PAD: f32 = 2.0;
/// The history's edge: its button's line, Discord's welcome blocks.
pub const EDGE: f32 = 42.0;
const INTRO_SERVER: f32 = 167.0;
const INTRO_CHANNEL: f32 = 203.0;
/// A one-to-one DM's: the other person's avatar, name and handle, and what
/// to do about a stranger.
const INTRO_DIRECT: f32 = 276.0;
/// The banner over the messages while some are unread (it jumps to the
/// first, and marks them read), and the pill over a window's end that goes
/// back to the present.
const UNREAD_BAR: f32 = 34.0;
const PRESENT_BAR: f32 = 50.0;
/// A message that calls on this account or replies to it, measured on
/// Discord's dark theme: its gold (#ea9800) at 8.6% over the chat, 11%
/// under the pointer, with a 2 px edge of the full gold. Fixed colours:
/// Discord's gold doesn't follow the palette.
pub(crate) const MENTIONED: Color = Color::from_rgba8(0xea, 0x98, 0x00, 0x16 as f32 / 255.0);
pub(crate) const MENTIONED_HOVER: Color = Color::from_rgba8(0xea, 0x98, 0x00, 0x1c as f32 / 255.0);
const MENTION_GOLD: Color = Color::from_rgb8(0xea, 0x98, 0x00);
const MENTION_EDGE: f32 = 2.0;
/// The message a reply being written answers: blurple at 17% (21% under the
/// pointer) with a blurple edge, in place of the gold tint.
const REPLY_TARGET: Color = Color::from_rgba8(0x58, 0x65, 0xf2, 0x2b as f32 / 255.0);
const REPLY_TARGET_HOVER: Color = Color::from_rgba8(0x58, 0x65, 0xf2, 0x35 as f32 / 255.0);
const REPLY_EDGE: Color = Color::from_rgb8(0x58, 0x65, 0xf2);
/// The marigold edge down the message the keys are stepping on.
const KEYED_EDGE: f32 = 3.0;
/// A file's card's height, and an embed's text, for estimates.
const FILE_CARD: f32 = 58.0;
const EMBED: f32 = 90.0;
/// An embed's pictures' room, for estimates.
const EMBED_ROOM: f32 = 400.0;
/// A message's thread's card and the 8 above it, for estimates.
const THREAD_CARD: f32 = 64.0;
/// The body font's average advance at 15 px, for wrapping estimates.
const CHAR: f32 = 7.1;

/// The rows of the thread beside the channel are numbered from here, so a
/// row's number says which timeline holds it: the channel's below, the
/// thread's from here up.
pub const ASIDE: usize = 1 << 24;

/// Where a timeline is in the window: its left edge, its width, and where
/// its rows' first would start in the window's height.
#[derive(Clone, Copy, Debug)]
pub struct LanePlace {
    pub left: f32,
    pub width: f32,
    pub top: f32,
}

/// The channel's timeline: its rows and what each shows, where it's
/// scrolled, and the selection across its messages and the thread's.
pub struct Timeline {
    pub messages: crate::app::Messages,
    pub arrival: Option<(usize, std::time::Instant)>,
    pub(crate) departing: Option<Box<Departure>>,
    pub reaction_press: Option<(u64, u64, std::time::Instant)>,
    /// Each row's height and, one longer, where each row starts; what each
    /// row shows beyond its message; the history's edge above the first.
    pub heights: Vec<f32>,
    pub tops: Vec<f32>,
    pub looks: Vec<RowLook>,
    pub edge: Edge,
    /// Heights the timeline's last layout found, not yet taken in.
    pub found: crate::widgets::Found,
    /// Spoilers clicked, as `item/index`, while Yapfast runs.
    pub revealed: std::collections::HashSet<String>,
    /// The core's last jump and jump to the first unread message that the
    /// timeline went to, and the message tinted for it.
    pub jumped: Option<(String, u64)>,
    pub unread_jumped: u64,
    pub jump_lit: Option<String>,
    /// The link a right press was on, and where the press was: the menu
    /// that press opens offers it.
    pub pressed_link: Option<(String, Point)>,
    /// The message the button last came up on and when, which a second
    /// release on it soon after makes a double click.
    #[cfg_attr(
        not(feature = "plugins"),
        allow(dead_code, reason = "only plugins hear of a double click")
    )]
    pub last_release: Option<(Arc<str>, iced::time::Instant)>,
    /// The "New" divider's message and the last read, as the looks were
    /// worked out for.
    pub marks_for: (Option<String>, Option<String>),
    /// The history's edge changed since the rows' heights were worked out.
    pub edge_changed: bool,
    /// The newer messages' edge's height, as the last row's height has it.
    pub foot: f32,
    /// The viewport: its distance from the end, which the scrollable
    /// (anchored to the bottom) keeps as rows come, its height and width,
    /// and whether it's at the end.
    pub from_end: f32,
    /// The moves asked of the list that it hasn't run ([`scroll::Moves`]).
    pub moves: scroll::Moves,
    pub height: f32,
    pub width: f32,
    pub at_end: bool,
    /// Where the list is in the window, as it last said and as a press
    /// on it notes: under the header, and under what else is over it (a
    /// banner, a forum post's bar, a DM's call). Empty until either.
    pub place: std::cell::Cell<iced::Rectangle>,
    /// The height a plugin's welcome (`timeline.intro` replaced) took at its
    /// last layout; none while Yapfast's own is drawn.
    pub intro_drawn: std::cell::Cell<f32>,
    /// The window's last press as the keys came onto the messages: a later
    /// one off the list takes them away.
    pub keyed_press: iced::Point,
    /// Sent from a window of older messages, or Jump to present: the view
    /// goes to the newest once they've replaced the window.
    pub latest_due: bool,
    /// Where the timeline was read as the window closed to the tray: the
    /// row at the view's top and how far into it. The next window's list
    /// goes back there as it first says where it is.
    pub left_at: Option<(String, f32)>,
    /// The selection, where it started and where it goes to, and whether
    /// the button is still down.
    pub selection: Option<(
        crate::timeline::selection::Sel,
        crate::timeline::selection::Sel,
    )>,
    pub selecting: bool,
    /// The times the rows show, and their timers.
    pub clocks: Clocks,
}

/// A read-only, single-row view; the live list already reflects the deletion.
pub(crate) struct Departure {
    pub started: std::time::Instant,
    pub index: usize,
    pub replaced: bool,
    pub row: Timeline,
}

impl Timeline {
    pub(crate) fn removed_row(&self, old: &crate::app::Messages) -> Option<Box<Departure>> {
        // The new messages are installed before measure updates the old geometry.
        if old.is_empty()
            || self.messages.len() > old.len()
            || self.heights.len() != old.len()
            || self.tops.len() != old.len() + 1
        {
            return None;
        }
        let (first, last) = self.in_view(0.0);
        let replaced = old.len() == self.messages.len();
        let index = if replaced {
            (first..last).find(|&i| {
                self.messages[i].deleted && !old[i].deleted && old[i].id == self.messages[i].id
            })?
        } else {
            if old.len() != self.messages.len() + 1 {
                return None;
            }
            let i =
                (first..last).find(|&i| self.messages.get(i).is_none_or(|m| m.id != old[i].id))?;
            if (i > 0 && old[i - 1].id != self.messages[i - 1].id)
                || !old[i + 1..]
                    .iter()
                    .zip(self.messages[i..].iter())
                    .all(|(a, b)| a.id == b.id)
            {
                return None;
            }
            i
        };
        let height = *self.heights.get(index)?;
        let mut row = Self::new(self.height, self.width);
        row.messages = Arc::new(vec![old[index].clone()]);
        row.looks.push(self.looks.get(index)?.clone());
        row.heights.push(height);
        row.tops = vec![0.0, height];
        Some(Box::new(Departure {
            replaced,
            started: std::time::Instant::now(),
            index,
            row,
        }))
    }

    /// The history's edge's height over the first row: a plugin's welcome
    /// at the height it took, else [`Edge::height`].
    pub fn edge_height(&self) -> f32 {
        let drawn = self.intro_drawn.get();
        if drawn > 0.0
            && self.edge.ready
            && self.edge.start
            && matches!(self.edge.intro, Intro::Server(_) | Intro::Channel)
        {
            drawn
        } else {
            self.edge.height()
        }
    }

    /// The rows in view, and `margin` beyond.
    pub fn in_view(&self, margin: f32) -> (usize, usize) {
        let top = self.view_top();
        let bottom = top + self.height;
        let count = self.heights.len();
        // The first row ending below the top, the last starting above the bottom.
        let first = self.tops[1..].partition_point(|end| *end <= top - margin);
        let last = self.tops[..count].partition_point(|start| *start < bottom + margin);
        (first.min(count), last.max(first).min(count))
    }

    /// Where the "New" divider is, when its message is loaded.
    pub fn unread_index(&self, state: &yapfast_core::application::AppState) -> Option<usize> {
        let item = state.first_unread.as_deref()?;
        self.messages
            .iter()
            .position(|message| message.item == item)
    }

    /// The timeline's whole height.
    pub fn total_height(&self) -> f32 {
        self.tops.last().copied().unwrap_or(0.0)
    }

    /// Where the view's top is among the rows.
    pub fn view_top(&self) -> f32 {
        (self.total_height() - self.height - self.from_end).max(0.0)
    }

    /// An empty timeline in a viewport `height` tall and `width` wide.
    pub fn new(height: f32, width: f32) -> Self {
        Self {
            messages: Default::default(),
            arrival: None,
            departing: None,
            reaction_press: None,
            heights: Vec::new(),
            tops: vec![0.0],
            looks: Vec::new(),
            edge: Edge::default(),
            found: Default::default(),
            revealed: Default::default(),
            jumped: None,
            unread_jumped: 0,
            jump_lit: None,
            pressed_link: None,
            last_release: None,
            marks_for: (None, None),
            edge_changed: false,
            foot: 0.0,
            from_end: 0.0,
            moves: Default::default(),
            height,
            width,
            at_end: true,
            place: Default::default(),
            intro_drawn: Default::default(),
            keyed_press: iced::Point::ORIGIN,
            latest_due: false,
            left_at: None,
            selection: None,
            selecting: false,
            clocks: Clocks::default(),
        }
    }
}

/// The channel's timeline and the thread's beside it, as views and the
/// selection read them: row `row` is the channel's below [`ASIDE`] and the
/// thread's from it up.
#[derive(Clone, Copy)]
pub struct Lanes<'a> {
    pub timeline: &'a Timeline,
    pub aside: Option<&'a crate::thread::Aside>,
    /// The message the keys are stepping on, by its item (`keys.rs`).
    pub keyed: Option<&'a str>,
}

impl<'a> Lanes<'a> {
    /// Row `row`'s message, in the channel's timeline or the thread's
    /// beside it ([`ASIDE`]).
    pub fn row_message(self, row: usize) -> Option<&'a Arc<ChatMessage>> {
        match row.checked_sub(ASIDE) {
            Some(index) => self.aside?.messages.get(index),
            None => self.timeline.messages.get(row),
        }
    }

    /// The row holding the message `item` now: in the channel's timeline,
    /// or the thread's beside it, numbered from [`ASIDE`]. What a click on
    /// a row sends names its message, and is placed here when it's handled,
    /// as a batch handled first may have moved every row.
    pub fn row_of(self, item: &str) -> Option<usize> {
        self.timeline
            .messages
            .iter()
            .rposition(|message| message.item == item)
            .or_else(|| {
                let index = self
                    .aside?
                    .messages
                    .iter()
                    .rposition(|message| message.item == item)?;
                Some(ASIDE + index)
            })
    }

    /// Row `row`'s message's item, shared, for what its parts send.
    pub fn row_item(self, row: usize) -> Arc<str> {
        self.row_look(row)
            .map_or_else(|| Arc::from(""), |look| look.item.clone())
    }

    /// Row `row`'s look, as [`Lanes::row_message`] finds its message.
    pub fn row_look(self, row: usize) -> Option<&'a RowLook> {
        match row.checked_sub(ASIDE) {
            Some(index) => self.aside?.looks.get(index),
            None => self.timeline.looks.get(row),
        }
    }

    /// Whether `pointed` is a message of the group row `head` starts: its
    /// author's avatar and decoration play then, as Discord's client plays
    /// them while the pointer is on any message of the group
    /// (`ANIMATE_CHAT_AVATAR`, keyed by the group and its author).
    pub fn group_pointed(self, head: usize, pointed: Option<&str>) -> bool {
        let Some(pointed) = pointed else {
            return false;
        };
        (head..)
            .map_while(|row| self.row_look(row))
            .enumerate()
            .take_while(|(at, look)| *at == 0 || !look.first)
            .any(|(_, look)| &*look.item == pointed)
    }
}

/// The channel's timeline and the thread's, for what reads rows.
pub fn lanes(app: &App) -> Lanes<'_> {
    Lanes {
        timeline: &app.timeline,
        aside: app.aside.as_deref(),
        keyed: app.keyed.as_deref(),
    }
}

pub fn row_message(app: &App, row: usize) -> Option<&Arc<ChatMessage>> {
    lanes(app).row_message(row)
}

pub fn row_of(app: &App, item: &str) -> Option<usize> {
    lanes(app).row_of(item)
}

pub fn row_item(app: &App, row: usize) -> Arc<str> {
    lanes(app).row_item(row)
}

/// What the timeline's scrollable, rows and timers send.
#[derive(Clone, Debug)]
pub enum Event {
    /// The timeline's viewport, as its scrollable reports it.
    Scrolled(Viewport),
    /// The timeline's size, as it's laid out: a list too short to scroll
    /// reports no viewport when the window grows, nor one that isn't
    /// scrolled when the window is made narrower.
    Viewport(iced::Size),
    /// The timeline's rows built took other heights than they were given.
    Measured(Vec<(u64, f32)>),
    /// The list ran a move asked of it, and is this far from its end.
    Moved(f32),
    /// The history's Earlier messages button; the jump bars; a jump's
    /// tint fading.
    Earlier,
    /// Newer messages after a window of older ones.
    Later,
    JumpUnread,
    /// The banner's Mark as read.
    MarkRead,
    JumpPresent,
    JumpFaded(String),
    /// A spoiler's cover over a message's attachment was clicked: the
    /// message by its item, the attachment's index.
    Reveal(Arc<str>, usize),
    /// A spoiler over a component preview, by message and card index.
    RevealCard(Arc<str>, usize),
    /// A long message's Show more or Show less, by its item.
    Unfold(Arc<str>),
    /// A blocked person's message, shown when asked for, by its item.
    ShowBlocked(Arc<str>),
    /// The pointer came onto or left a message, by its item.
    PointRow(Arc<str>, bool),
    /// A message was clicked, by its item: the button came up on its row.
    /// For the plugins that listen (`message_click`), which are told a
    /// double click as the second release finds it ([`is_double_click`]).
    RowClick(Arc<str>),
    /// The pointer came onto or left the card of a message's thread, by
    /// the message's item.
    PointThread(Arc<str>, bool),
    /// A message's avatar or author was clicked, by the message's item.
    OpenAuthor(Arc<str>),
    /// A right click on a message, by its item, where the pointer is.
    RowMenu(Arc<str>, Point),
    /// The right press that asks for a row's menu next was on this link.
    RowLink(String),
    /// The pointer came onto a reaction chip or left it, and its tooltip
    /// fell due.
    PointReaction(String, String, bool),
    ReactionDue(String, String),
    /// A reaction's hover tooltip was clicked: open View Reactions on it.
    OpenReactions(String, String),
    /// An app's button that asks the app, on a message by item, by the
    /// button's id.
    UseButton(String, String),
    /// Someone a row names other than its author (who used an app's
    /// command), by their id: their card opens beside the press.
    OpenPerson(String),
    /// An app's slash command a row names, by its name: written in the
    /// composer for its list to find.
    UseCommand(String),
    /// Jump to a message in `room`, such as a forwarded message's original.
    JumpInRoom {
        room: String,
        item: String,
    },
    /// Suppress all embeds on a Discord message for everyone in the channel.
    SuppressEmbeds(Arc<str>),
    /// Click Join / Joined on an inline Discord invite card in a message.
    AcceptInvite(String),
}

/// What each of the timeline's events does.
pub fn update(app: &mut App, event: Event) -> Task<Message> {
    match event {
        Event::Scrolled(viewport) => app.timeline_scrolled(viewport),
        Event::Viewport(size) => {
            if (app.timeline.height - size.height).abs() > 0.5 {
                app.timeline.height = size.height;
            }
            // The window was made narrower or wider: the rows are measured
            // again at the list's width, and what's sized from it (pictures,
            // embeds) follows, as a scroll's report would do; else they kept
            // the old width and ran past the list's edge.
            if size.width > 0.0 && (size.width - app.timeline.width).abs() > 1.0 {
                app.timeline.width = size.width;
                app.timeline.heights.clear();
                let same = app.timeline.messages.clone();
                app.measure(&same, true);
            }
            Task::none()
        }
        Event::Measured(heights) => scroll::measured(app, heights),
        Event::Moved(from_end) => {
            scroll::moved(app, from_end);
            app.report()
        }
        Event::Earlier => {
            app.client.dispatch(Action::Earlier);
            app.sync()
        }
        Event::Later => {
            app.client.dispatch(Action::Later);
            app.sync()
        }
        Event::JumpUnread => {
            app.client.dispatch(Action::JumpToUnread);
            app.sync()
        }
        Event::MarkRead => {
            if let Some(room) = app.client.state().selected.clone() {
                app.client.dispatch(Action::MarkRead(room));
            }
            app.sync()
        }
        Event::JumpPresent => {
            app.timeline.latest_due = true;
            app.client.dispatch(Action::JumpToPresent);
            app.sync()
        }
        Event::JumpFaded(item) => {
            if app.timeline.jump_lit.as_ref() == Some(&item) {
                app.timeline.jump_lit = None;
            }
            Task::none()
        }
        Event::Reveal(item, attachment) => reveal(app, &item, attachment),
        Event::RevealCard(item, place) => {
            app.timeline
                .revealed
                .insert(crate::message::card_key(&item, place));
            Task::none()
        }
        Event::Unfold(item) => unfold(app, &item),
        Event::ShowBlocked(item) => {
            app.timeline
                .revealed
                .insert(crate::message::blocked_key(&item));
            app.ask()
        }
        Event::PointRow(item, entered) => {
            crate::app::point(&mut app.pointed.message, item, entered);
            app.ask()
        }
        Event::RowClick(item) => {
            #[cfg(feature = "plugins")]
            {
                let held = app.modifiers;
                let keys = [held.control(), held.shift(), held.alt(), held.logo()];
                let now = iced::time::Instant::now();
                let double = is_double_click(app.timeline.last_release.take(), &item, now);
                if !double {
                    app.timeline.last_release = Some((item.clone(), now));
                }
                // A double click reaches a plugin as 1, 2, 1: the first
                // release, then this one as a double and as a click.
                if double {
                    app.client.app.plugins_message_click(&item, 2, keys);
                }
                app.client.app.plugins_message_click(&item, 1, keys);
            }
            #[cfg(not(feature = "plugins"))]
            let _ = item;
            Task::none()
        }
        Event::PointThread(item, entered) => {
            crate::app::point(&mut app.pointed.thread, item, entered);
            app.ask()
        }
        Event::OpenAuthor(item) => match row_of(app, &item) {
            Some(row) => crate::message::open_author(app, row),
            None => Task::none(),
        },
        Event::RowLink(link) => {
            app.timeline.pressed_link = Some((link, app.pressed.get()));
            Task::none()
        }
        Event::RowMenu(item, at) => {
            // The link this very press was on, if any.
            let pressed = app.pressed.get();
            let link = app
                .timeline
                .pressed_link
                .take()
                .filter(|(_, at)| *at == pressed)
                .map(|(link, _)| link);
            match row_of(app, &item) {
                Some(row) => {
                    let task = crate::menus::open_menu(app, row, at);
                    if let Some(link) = link {
                        crate::menus::add_link_rows(app, &link);
                        #[cfg(feature = "plugins")]
                        crate::menus::add_emoji_rows(app, &item, &link);
                    }
                    task
                }
                None => Task::none(),
            }
        }
        Event::PointReaction(item, key, entered) => app.point_reaction(item, key, entered),
        Event::ReactionDue(item, key) => {
            if app
                .pointed
                .reaction
                .as_ref()
                .is_some_and(|(i, k)| *i == item && *k == key)
            {
                app.client
                    .dispatch(Action::HoverReaction(Some((item, key))));
                return app.sync();
            }
            Task::none()
        }
        Event::OpenReactions(item, key) => {
            app.pointed.reaction = None;
            app.client.dispatch(Action::ShowReactions {
                item,
                key: Some(key),
            });
            Task::batch([
                app.sync(),
                iced::widget::operation::focus(crate::app::NOBODY),
            ])
        }
        Event::UseButton(item, custom_id) => {
            app.client.dispatch(Action::UseButton { item, custom_id });
            app.sync()
        }
        Event::OpenPerson(user) => {
            let at = app.pressed.get();
            app.open_card(user, Point::new(at.x + 8.0, at.y))
        }
        Event::UseCommand(name) => {
            app.client.dispatch(Action::SlashQuery(name));
            let draft = app.client.state().draft().to_owned();
            app.composer.draft.reset(&draft);
            app.composer.draft_known = draft;
            Task::batch([
                app.sync(),
                iced::widget::operation::focus(crate::composer::COMPOSER),
            ])
        }
        Event::JumpInRoom { room, item } => {
            app.client.dispatch(Action::JumpInRoom { room, item });
            app.sync()
        }
        // Discord's client asks first, unless Shift is held.
        Event::SuppressEmbeds(item) if app.modifiers.shift() => {
            app.client
                .dispatch(Action::SuppressEmbeds(item.to_string()));
            app.sync()
        }
        Event::SuppressEmbeds(item) => {
            app.suppressing = Some(item);
            Task::none()
        }
        Event::AcceptInvite(code) => {
            app.client.dispatch(Action::AcceptInlineInvite(code));
            app.sync()
        }
    }
}

/// A spoiler over a message's attachment was clicked: it shows.
pub fn reveal(app: &mut App, item: &str, attachment: usize) -> Task<Message> {
    // Show Message on a placeholder a plugin left for a hidden message.
    #[cfg(feature = "plugins")]
    if attachment == usize::MAX {
        app.client
            .dispatch(yapfast_core::application::Action::Plugin(
                yapfast_core::application::plugins::Action::ShowBlocked {
                    message: item.to_owned(),
                },
            ));
        return Task::none();
    }
    app.timeline
        .revealed
        .insert(crate::message::reveal_key(item, attachment));
    Task::none()
}

/// A long message shows whole, or folds again.
pub fn unfold(app: &mut App, item: &str) -> Task<Message> {
    let key = crate::message::fold_key(item);
    if !app.timeline.revealed.remove(&key) {
        app.timeline.revealed.insert(key);
    }
    Task::none()
}

/// Row `index`'s text laid out, as it shows now.
pub fn body_for(app: &App, index: usize) -> Option<Laid> {
    let message = row_message(app, index)?;
    let revealed = &app.timeline.revealed;
    Some(body_of(
        message,
        rgb(app.theme.mention),
        rgb(app.theme.text),
        rgb(app.theme.muted),
        |spoiler| revealed.contains(&format!("{}/{spoiler}", message.item)),
        |block| crate::code::spans(app.client.state(), block),
        |item| crate::code::decor(app.client.state(), item),
    ))
}

impl<'a> crate::ctx::Ctx<'a> {
    /// [`Lanes::row_message`].
    pub fn row_message(self, row: usize) -> Option<&'a Arc<ChatMessage>> {
        self.lanes.row_message(row)
    }

    /// [`Lanes::row_item`].
    pub fn row_item(self, row: usize) -> Arc<str> {
        self.lanes.row_item(row)
    }

    /// [`Lanes::row_look`].
    pub fn row_look(self, row: usize) -> Option<&'a RowLook> {
        self.lanes.row_look(row)
    }

    /// [`Lanes::selected`].
    pub fn selected(self, row: usize, part: crate::piece::PartNo) -> crate::piece::Part {
        self.lanes.selected(row, part)
    }

    /// Where row `row`'s timeline is in the window, and the row's top in
    /// it: among the rows, under the space a short history is held down
    /// by, less the view's.
    pub fn lane_place(self, row: usize) -> (LanePlace, f32) {
        match (row.checked_sub(ASIDE), self.lanes.aside) {
            (Some(index), Some(aside)) => (
                LanePlace {
                    left: self.look.window.width - aside.width,
                    width: aside.width,
                    top: crate::header::HEIGHT + 1.0 + crate::thread::HEAD + 1.0,
                },
                aside.tops.get(index).copied().unwrap_or(0.0)
                    + (aside.height - aside.total_height()).max(0.0)
                    - aside.view_top(),
            ),
            _ => {
                // Where the list really is, once it has been laid out: a
                // theme's narrower chat is centred in its lane (Zine), so
                // the list's left isn't the navigation's edge.
                let place = Some(self.lanes.timeline.place.get())
                    .filter(|place| place.width > 0.0 && place.height > 0.0);
                (
                    LanePlace {
                        left: place.map_or_else(
                            || crate::conversation::navigation_left_ctx(self),
                            |place| place.x,
                        ),
                        width: self.lanes.timeline.width,
                        top: place.map_or(crate::header::HEIGHT + 1.0, |place| place.y),
                    },
                    self.lanes.timeline.tops.get(row).copied().unwrap_or(0.0)
                        + (self.lanes.timeline.height - self.lanes.timeline.total_height())
                            .max(0.0)
                        - self.lanes.timeline.view_top(),
                )
            }
        }
    }

    /// Where row `row`'s message starts in the window, under its head (the
    /// history's edge over the first, a divider) and the space above it:
    /// the top of its hover bar's row and its avatar's padding.
    pub fn row_body_top(self, row: usize) -> f32 {
        let (lane, top) = self.lane_place(row);
        let edge = match row.checked_sub(ASIDE) {
            Some(0) if self.lanes.aside.is_some_and(|aside| aside.ready) => EDGE,
            Some(_) => 0.0,
            None if row == 0 => self.lanes.timeline.edge_height(),
            None => 0.0,
        };
        let spacing = row_spacing(
            self.look.theme,
            &self.layout.prefs,
            crate::message::compact(self),
        );
        lane.top
            + top
            + edge
            + self
                .row_look(row)
                .map_or(0.0, |look| top_space(look, spacing))
    }
}

#[cfg(all(test, feature = "plugins"))]
mod click_tests {
    use super::*;
    use iced::time::Instant;

    #[test]
    fn two_releases_on_one_message_soon_after_each_other_are_a_double_click() {
        let at = Instant::now();
        let soon = at + Duration::from_millis(250);
        let item: Arc<str> = Arc::from("d:1");
        assert!(is_double_click(Some((item.clone(), at)), "d:1", soon));
        assert!(
            !is_double_click(None, "d:1", soon),
            "the first release is alone"
        );
        assert!(
            !is_double_click(Some((item.clone(), at)), "d:2", soon),
            "another message"
        );
        assert!(
            !is_double_click(
                Some((item, at)),
                "d:1",
                at + DOUBLE_CLICK + Duration::from_millis(1)
            ),
            "too long after"
        );
    }
}
