//! What each row is before it's drawn: its look (grouping, the dividers
//! above it, its time, its body laid out), the history's edge over the
//! first, and the height a row is placed at until it's measured.

use std::sync::Arc;

pub use yapfast_core::chat::continues_group as continues;

use yapfast_core::{
    application::{AppState, Navigation},
    chat::{self, ChatMessage, Placement},
    network::Network,
};

use crate::{
    markdown::{self, Body},
    media::Gallery,
};

use super::{
    AUTHOR_GAP, AUTHOR_LINE, AVATAR, CHAR, CONTENT_PAD, Clock, DIVIDED_GAP, DIVIDER, EDGE, EMBED,
    EMBED_ROOM, END_PAD, FILE_CARD, GROUP_GAP, GUTTER, INTRO_CHANNEL, INTRO_DIRECT, INTRO_SERVER,
    LINE_HEIGHT, ROW_GAP, TAIL, THREAD_CARD,
};

/// How tall the muted line a plugin leaves for a message it hides is.
pub const COLLAPSED: f32 = 28.0;

/// What a row shows beyond its message: whether it starts a group, a new
/// day's date, the "New" divider, the marigold tint, whether it's the
/// last, and its text laid out.
#[derive(Clone, Debug)]
pub struct RowLook {
    /// Its message's item, shared, so what a click on the row sends names
    /// the message whatever place it holds by the time it's handled.
    pub item: Arc<str>,
    pub first: bool,
    pub day: Option<String>,
    pub unread_start: bool,
    pub highlighted: bool,
    pub last: bool,
    /// The last of its group: the next message starts one of its own.
    pub group_end: bool,
    /// Its group's first message's item, which seeds the group's looks
    /// (a card's lean), as Slint's `group_seed`.
    pub group: Arc<str>,
    pub body: Arc<Laid>,
    /// Its message's local date, worked out once.
    pub date: Option<chrono::NaiveDate>,
    /// When it was sent, on the clock Messages' settings chose, shared
    /// with the look it was worked out for.
    pub time: Arc<str>,
    /// When a forwarded message's original was sent, on the chosen clock.
    pub forward_time: Option<Arc<str>>,
}

/// A message's text laid out: its body, which it derefs to, and its
/// embeds' Markdown.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Laid {
    pub body: Body,
    pub embeds: Vec<EmbedText>,
    /// Each of its apps' cards' text rows.
    pub cards: Vec<Vec<Body>>,
    /// The reply quote's single-line snippet, whitespace collapsed.
    pub reply: String,
    /// Discord invite codes found in the message body (for inline invite cards).
    pub invites: Vec<String>,
    /// Hash of the Discord channel/message link rooms used when laying out
    /// the message, or `0` when none matched.
    pub link_rooms: u64,
    /// What plugins drew on the message when its text was laid out — their
    /// marks over its words, their lines and cards under it — as one number,
    /// so a row whose decorations changed is laid out and measured again.
    pub decor: u64,
    /// A plugin hides the row (`hide`): it keeps its place in the list and
    /// draws nothing, so the rows around it group as if it weren't there.
    pub plugin_hidden: bool,
    /// With `plugin_hidden`: the row draws a muted "blocked message" line
    /// with Show Message where it was (`collapse`).
    pub plugin_collapsed: bool,
    /// A plugin hides the row's pictures and files (`hide_media`).
    pub media_hidden: bool,
    /// The message's attachments as plugins place them, when one hides a
    /// linked picture (`hide_links`) or shows it as a sticker
    /// (`sticker_links`): in the same order, so a picture's index still
    /// names it. `None` when no plugin moved any.
    pub media: Option<Vec<chat::Attachment>>,
}

impl Laid {
    /// The message's attachments as they show: as plugins placed them, or
    /// as they came.
    pub fn attachments<'a>(&'a self, message: &'a ChatMessage) -> &'a [chat::Attachment] {
        self.media.as_deref().unwrap_or(&message.attachments)
    }
}

/// Where a picture a plugin hides goes: the place of an embed no message
/// has, which nothing draws.
pub const NOWHERE: Placement = Placement::Embed(usize::MAX);

/// `message`'s attachments with each linked picture whose link plugins name
/// hidden or shown as a sticker; `None` when they name none it has.
fn placed(message: &ChatMessage, marks: &crate::markdown::Decor) -> Option<Vec<chat::Attachment>> {
    if marks.hide_links.is_empty() && marks.sticker_links.is_empty() {
        return None;
    }
    let mut attachments = message.attachments.clone();
    let mut moved = false;
    for (at, link) in &message.linked {
        let Some(attachment) = attachments.get_mut(*at) else {
            continue;
        };
        if marks.hides_link(link) {
            attachment.placement = NOWHERE;
            moved = true;
        } else if marks.sticker_link(link) {
            attachment.placement = Placement::Sticker;
            moved = true;
        }
    }
    moved.then_some(attachments)
}

impl std::ops::Deref for Laid {
    type Target = Body;

    fn deref(&self) -> &Body {
        &self.body
    }
}

/// An embed's Markdown: its description and each field's name and value.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EmbedText {
    pub description: Body,
    pub fields: Vec<(Body, Body)>,
}

impl EmbedText {
    /// Give each Markdown body its own consecutive selection parts.
    pub fn number_body(next: &mut crate::piece::PartNo, body: &Body) -> crate::piece::PartNo {
        let first = *next;
        *next = next.saturating_add(
            crate::piece::PartNo::try_from(body.parts.len()).unwrap_or(crate::piece::PartNo::MAX),
        );
        first
    }
}

impl RowLook {
    /// Whether it's laid out as `other` is, so a height measured for one
    /// fits the other.
    pub fn same_place(&self, other: &RowLook) -> bool {
        self.first == other.first
            && self.day == other.day
            && self.unread_start == other.unread_start
            && self.last == other.last
            && self.group_end == other.group_end
            && Arc::ptr_eq(&self.body, &other.body)
    }

    pub(crate) fn divided(&self) -> bool {
        self.day.is_some() || self.unread_start
    }
}

/// What a timeline's rows are marked by: the last message read (those
/// after it that call on this account are tinted), and the first unread,
/// over which the "New" divider shows.
#[derive(Clone, Copy, Debug, Default)]
pub struct Marks<'a> {
    pub seen: Option<&'a str>,
    pub first_unread: Option<&'a str>,
}

/// The rows' looks: a message's text laid out and its date are those of
/// its `old` look, or made (`body`).
pub fn row_looks<'a>(
    messages: &[Arc<ChatMessage>],
    marks: Marks<'_>,
    clock: Clock,
    old: impl Fn(usize) -> Option<&'a RowLook>,
    mut body: impl FnMut(usize) -> Arc<Laid>,
) -> Vec<RowLook> {
    let first_new = chat::first_new(messages, marks.seen);
    let now = yapfast_core::clock::now_ms() / 1000;
    let mut before_date = None;
    // The last row drawn: a row a plugin hides draws nothing, so the next
    // one groups with, and dates itself against, the one before it.
    let mut shown: Option<usize> = None;
    messages
        .iter()
        .enumerate()
        .map(|(index, message)| {
            let before = shown.map(|before| &*messages[before]);
            let (item, laid, date, time, forward_time) = match old(index) {
                Some(look) => (
                    look.item.clone(),
                    look.body.clone(),
                    look.date,
                    look.time.clone(),
                    look.forward_time.clone(),
                ),
                None => (
                    Arc::from(message.item.as_str()),
                    body(index),
                    yapfast_core::clock::date(message.timestamp),
                    clock.sent(message, now).into(),
                    clock.forwarded(message, now),
                ),
            };
            let last = index + 1 == messages.len();
            if laid.plugin_hidden {
                return RowLook {
                    item,
                    first: false,
                    day: None,
                    unread_start: false,
                    highlighted: false,
                    last,
                    body: laid,
                    date,
                    time,
                    forward_time,
                    group_end: true,
                    group: Arc::from(""),
                };
            }
            shown = Some(index);
            let new_day = date.is_some() && (before.is_none() || before_date != date);
            before_date = date;
            // The author shows again below the "New" divider.
            let unread_start = marks.first_unread == Some(message.item.as_str());
            let group = Arc::clone(&item);
            RowLook {
                item,
                first: new_day
                    || unread_start
                    || before.is_none_or(|before| !continues(before, message)),
                day: new_day.then(|| yapfast_core::clock::day(message.timestamp)),
                unread_start,
                highlighted: message.highlighted(index >= first_new),
                last,
                group_end: true,
                group,
                body: laid,
                date,
                time,
                forward_time,
            }
        })
        .collect::<Vec<_>>()
        .tap_group_ends()
}

trait GroupEnds {
    fn tap_group_ends(self) -> Self;
}

impl GroupEnds for Vec<RowLook> {
    /// Marks each look whose next starts a group of its own.
    fn tap_group_ends(mut self) -> Self {
        for index in 1..self.len() {
            let next_first = self[index].first;
            self[index - 1].group_end = next_first;
            if !next_first {
                self[index].group = Arc::clone(&self[index - 1].group);
            }
        }
        self
    }
}

/// Whether [`body_of`] lays two forms of a message out the same: its text,
/// mentions, emoji, embeds' and cards' text. A notice's words name people,
/// so a notice is the same only when it's equal.
pub fn same_text(a: &ChatMessage, b: &ChatMessage) -> bool {
    if a.notice.is_some() || b.notice.is_some() {
        return a == b;
    }
    a.item == b.item
        && a.formatted == b.formatted
        && a.body == b.body
        && a.mentions == b.mentions
        && a.emoji == b.emoji
        && a.reply.as_ref().map(|reply| reply.body.as_str())
            == b.reply.as_ref().map(|reply| reply.body.as_str())
        && a.cards == b.cards
        && a.embeds.len() == b.embeds.len()
        && a.embeds
            .iter()
            .zip(&b.embeds)
            .all(|(a, b)| a.description == b.description && a.fields == b.fields)
}

/// Looks up a Discord room named by a channel or message link.
pub fn discord_link_room<'a>(
    state: &'a AppState,
    guild: &str,
    channel: &str,
) -> Option<markdown::LinkRoom<'a>> {
    let id = yapfast_core::discord::room_id(guild, channel);
    if let Some(room) = state.rooms.iter().find(|room| room.id == id) {
        let icon = if room.locked {
            yapfast_iced_kit::icons::Icon::Lock
        } else if room.direct && room.person.is_some() {
            yapfast_iced_kit::icons::Icon::AtSign
        } else if room.direct {
            yapfast_iced_kit::icons::Icon::Dm
        } else {
            crate::sidebar::room_icon(room)
        };
        Some(markdown::LinkRoom::Known {
            name: &room.name,
            icon,
        })
    } else if state.discord_linked || state.preview {
        Some(markdown::LinkRoom::Unknown)
    } else {
        None
    }
}

/// Whether every Discord channel/message link pill laid out in `laid` still
/// resolves to the same room names and icons in `state`.
pub fn laid_links_same(laid: &Laid, state: &AppState) -> bool {
    if laid.link_rooms == 0 {
        return true;
    }
    let bodies = std::iter::once(&laid.body)
        .chain(laid.embeds.iter().flat_map(|embed| {
            std::iter::once(&embed.description)
                .chain(embed.fields.iter().flat_map(|(name, value)| [name, value]))
        }))
        .chain(laid.cards.iter().flatten());
    markdown::discord_links_hash(bodies, |guild, channel| {
        discord_link_room(state, guild, channel)
    }) == laid.link_rooms
}

/// A message's text laid out: a notice's words, plain text as typed, or
/// its Markdown with mentions in `mention` (`0xrrggbb`) and its spoilers
/// covered but those `revealed`; and its embeds' Markdown.
///
/// `colours` answers for a code block's key with what a plugin made of it, so a
/// fenced block of the message's own text carries its tones.
#[allow(
    clippy::too_many_arguments,
    reason = "each closure supplies a distinct render-time lookup without allocating"
)]
pub fn body_of<'a>(
    message: &ChatMessage,
    mention: u32,
    text: u32,
    muted: u32,
    revealed: impl Fn(usize) -> bool,
    colours: impl Fn(&str) -> Option<crate::code::Spans>,
    decor: impl Fn(&str) -> (u64, crate::markdown::Decor),
    link_room: impl Fn(&str, &str) -> Option<markdown::LinkRoom<'a>>,
) -> Laid {
    let mut link_hash = markdown::LinkHash::default();
    let (decor, marks) = if message.notice.is_some() {
        (0, crate::markdown::Decor::default())
    } else {
        decor(&message.item)
    };
    // Words plugins show as other words, on this screen only, and the custom
    // emoji their replacements write.
    let (source, replaced_emoji) = marks.shown_with_emoji(&message.body, &message.left_out);
    let emoji: std::borrow::Cow<'_, [yapfast_core::chat::CustomEmoji]> =
        if replaced_emoji.is_empty() {
            std::borrow::Cow::Borrowed(&message.emoji)
        } else {
            let mut all = message.emoji.clone();
            all.extend(
                replaced_emoji
                    .into_iter()
                    .filter(|found| !message.emoji.iter().any(|own| own.text == found.text)),
            );
            std::borrow::Cow::Owned(all)
        };
    let body = if let Some(notice) = &message.notice {
        markdown::notice(message, notice, text, muted)
    } else if !message.formatted {
        let mut body = markdown::plain(&source);
        markdown::mark(&mut body, &marks, &message.item, &revealed);
        body
    } else {
        let mut body = markdown::parse(
            &source,
            &message.mentions,
            mention,
            &message.item,
            &revealed,
        );
        // Only a message's own fenced blocks are asked about, so only its
        // text takes their tones: an embed's markdown is nobody's block.
        #[cfg(feature = "plugins")]
        markdown::colour_code(&mut body, &source, &colours);
        #[cfg(not(feature = "plugins"))]
        let _ = &colours;
        markdown::with_emoji(&mut body, &emoji);
        markdown::link_emoji(&mut body, &emoji, crate::picker::drawn);
        markdown::format_discord_links_into(&mut body, mention, &mut link_hash, &link_room);
        markdown::mark(&mut body, &marks, &message.item, &revealed);
        body
    };
    // A pin or search result must not give away a link the message still
    // covers. Its preview can show once the link is revealed in the timeline.
    let embeds = if marks.hide_embeds
        || (!message.embeds.is_empty()
            && message.formatted
            && yapfast_core::spoiler::hides_link(&source, &revealed))
    {
        vec![]
    } else {
        embed_text_into(message, mention, &revealed, &mut link_hash, &link_room)
    };
    let mut cards: Vec<Vec<Body>> = message
        .cards
        .iter()
        // The parser appends link previews after the message's own cards.
        .take_while(|card| !marks.hide_embeds || !card.from_embed)
        .map(|card| {
            crate::components::laid(card, |text| {
                let mut body = markdown::parse(text, &[], mention, &message.item, |_| true);
                markdown::with_emoji(&mut body, &message.emoji);
                body
            })
        })
        .collect();
    for body in cards.iter_mut().flatten() {
        markdown::format_discord_links_into(body, mention, &mut link_hash, &link_room);
    }
    let reply = message
        .reply
        .as_ref()
        .map(|reply| reply.body.split_whitespace().collect::<Vec<_>>().join(" "))
        .unwrap_or_default();
    // Discord's messages' invites: a Matrix message's are left to its link.
    let invites = if message.notice.is_none()
        && message.formatted
        && yapfast_core::discord::sender_user(&message.sender).is_some()
    {
        yapfast_core::discord::invite_codes(&message.body)
    } else {
        Vec::new()
    };
    Laid {
        body,
        embeds,
        cards,
        reply,
        invites,
        link_rooms: link_hash.finish_hash(),
        decor,
        plugin_hidden: marks.hide,
        plugin_collapsed: marks.hide && marks.collapse,
        media_hidden: marks.hide_media,
        media: placed(message, &marks),
    }
}

/// What no plugin drew on a message: nothing, as the selection's tests lay it
/// out.
#[cfg(test)]
pub fn undecorated(_item: &str) -> (u64, crate::markdown::Decor) {
    (0, crate::markdown::Decor::default())
}

pub fn message_body(
    message: &ChatMessage,
    mention: u32,
    text: u32,
    muted: u32,
    revealed: impl Fn(usize) -> bool,
) -> Body {
    if let Some(notice) = &message.notice {
        markdown::notice(message, notice, text, muted)
    } else if !message.formatted {
        markdown::plain(&message.body)
    } else {
        let mut body = markdown::parse(
            &message.body,
            &message.mentions,
            mention,
            &message.item,
            &revealed,
        );
        markdown::with_emoji(&mut body, &message.emoji);
        markdown::link_emoji(&mut body, &message.emoji, crate::picker::drawn);
        body
    }
}

pub fn embed_text(
    message: &ChatMessage,
    mention: u32,
    revealed: impl Fn(usize) -> bool,
) -> Vec<EmbedText> {
    embed_text_into(
        message,
        mention,
        revealed,
        &mut markdown::LinkHash::default(),
        |_, _| None,
    )
}

pub(crate) fn embed_text_into<'a>(
    message: &ChatMessage,
    mention: u32,
    revealed: impl Fn(usize) -> bool,
    link_hash: &mut markdown::LinkHash,
    link_room: impl Fn(&str, &str) -> Option<markdown::LinkRoom<'a>>,
) -> Vec<EmbedText> {
    // Keep embed spoilers separate from the message's own and from plugin marks.
    let mut spoilers = markdown::PLUGIN_SPOILERS / 2;
    let mut laid = |markdown: &str| {
        let mut body = markdown::parse_from(
            markdown,
            &[],
            mention,
            &message.item,
            &mut spoilers,
            &revealed,
        );
        markdown::with_emoji(&mut body, &message.emoji);
        // Discord enlarges emoji-only messages, but keeps embed text inline.
        body.jumbo = false;
        markdown::link_emoji(&mut body, &message.emoji, crate::picker::drawn);
        markdown::format_discord_links_into(&mut body, mention, link_hash, &link_room);
        body
    };
    message
        .embeds
        .iter()
        .map(|embed| EmbedText {
            description: if embed.description.is_empty() {
                Body::default()
            } else {
                laid(&embed.description)
            },
            fields: embed
                .fields
                .iter()
                .map(|field| (laid(&field.name), laid(&field.value)))
                .collect(),
        })
        .collect()
}

/// What the history's edge shows, at the timeline's first row.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Edge {
    pub ready: bool,
    pub loading: bool,
    pub failed: bool,
    pub start: bool,
    /// The timeline is a window of older messages: newer ones follow its
    /// last row, loading or failed to.
    pub detached: bool,
    pub loading_later: bool,
    pub later_failed: bool,
    pub direct: bool,
    pub thread: bool,
    pub name: String,
    pub intro: Intro,
}

/// Discord's welcome at the start of a server channel's history.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Intro {
    #[default]
    None,
    /// The server's first text channel: welcome to the server.
    Server(String),
    Channel,
    /// A one-to-one DM's: the other person, with what is shared.
    Direct,
}

impl Edge {
    /// The open room's, with its welcome: a server's for its first
    /// channel, else the channel's own.
    pub fn of(state: &AppState) -> Self {
        let room = state.selected_room();
        let intro = match (room, &state.navigation) {
            (Some(room), Navigation::Server(id))
                if room.network == Network::Discord
                    && !room.direct
                    && !room.voice
                    && room.parent.is_none() =>
            {
                let server = state.servers.iter().find(|server| &server.id == id);
                let first = server.is_some_and(|server| {
                    server
                        .channels
                        .iter()
                        .filter_map(|channel| state.rooms.iter().find(|room| &room.id == channel))
                        .find(|room| !room.voice && room.parent.is_none() && !room.forum)
                        .is_some_and(|first| first.id == room.id)
                });
                match server {
                    Some(server) if first => Intro::Server(server.name.clone()),
                    _ => Intro::Channel,
                }
            }
            // A one-to-one DM opens with the other person.
            (Some(room), _)
                if room.network == Network::Discord
                    && room.direct
                    && room.person.is_some()
                    && room.capabilities.dm_calls =>
            {
                Intro::Direct
            }
            _ => Intro::None,
        };
        Edge {
            ready: state.room_ready,
            loading: state.loading_history,
            failed: state.history_failed,
            start: state.history_start,
            detached: state.detached,
            loading_later: state.loading_later,
            later_failed: state.later_failed,
            direct: room.is_some_and(|room| room.direct),
            thread: room.is_some_and(|room| room.parent.is_some()),
            name: room.map(|room| room.name.clone()).unwrap_or_default(),
            intro,
        }
    }

    pub(super) fn welcome(&self) -> bool {
        self.start && self.intro != Intro::None
    }

    /// The height under the last row's message: Newer messages, while the
    /// timeline is a window of older ones.
    pub fn foot(&self) -> f32 {
        if self.ready && self.detached {
            EDGE
        } else {
            0.0
        }
    }

    /// Its height above the first row's message.
    pub fn height(&self) -> f32 {
        match &self.intro {
            _ if !self.ready => 0.0,
            Intro::Server(_) if self.start => INTRO_SERVER,
            Intro::Channel if self.start => INTRO_CHANNEL,
            Intro::Direct if self.start => INTRO_DIRECT,
            _ => EDGE,
        }
    }
}

/// Whether a message shows the same kinds of parts as before, so that what
/// [`row_height`] missed of its height then it misses now: the estimate
/// doesn't read an embed's text or lay out a card.
pub fn same_parts(
    (old, old_look): (&ChatMessage, &RowLook),
    (new, look): (&ChatMessage, &RowLook),
) -> bool {
    let (a, b) = (&old_look.body, &look.body);
    a.plugin_hidden == b.plugin_hidden
        && a.plugin_collapsed == b.plugin_collapsed
        && a.media_hidden == b.media_hidden
        && a.embeds.len() == b.embeds.len()
        && old.cards.len() == new.cards.len()
        && old.poll.is_some() == new.poll.is_some()
}

/// A row's height before it's measured: the lines its text wraps to,
/// estimated by character count at the timeline's width, its pictures and
/// reactions, and the space and dividers above it. In a log (`irc`, where
/// its text column starts) the nick shares the first line, with no author
/// line or avatar over it.
pub fn row_height(
    message: &ChatMessage,
    look: &RowLook,
    width: f32,
    edge: f32,
    spacing: crate::theme::Spacing,
    irc: Option<f32>,
) -> f32 {
    // A row a plugin hides draws only what the list puts around it.
    if look.body.plugin_hidden {
        let tail = if look.last {
            (TAIL - row_gap(spacing)).max(0.0)
        } else {
            0.0
        };
        let line = if look.body.plugin_collapsed {
            COLLAPSED
        } else {
            0.0
        };
        return (edge + line + tail).round();
    }
    let avatar = spacing.avatar_size.unwrap_or(AVATAR);
    let gutter = avatar + 2.0 * spacing.chat_padding.unwrap_or((GUTTER - AVATAR) / 2.0);
    let irc = irc.filter(|_| message.notice.is_none());
    let text_width = (width - irc.unwrap_or(gutter) - END_PAD).max(100.0);
    let headed = look.first && message.notice.is_none() && irc.is_none();
    let per_line = (text_width / CHAR).floor().max(1.0) as usize;
    let text = look.body.plain();
    let lines: usize = if text.is_empty() {
        0
    } else {
        text.split('\n')
            .map(|line| line.chars().count().div_ceil(per_line).max(1))
            .sum()
    };
    let mut content = lines as f32 * LINE_HEIGHT;
    if look.body.jumbo {
        content *= 2.2;
    }
    let header = message.reply.is_some() || message.used.is_some();
    if header {
        content += LINE_HEIGHT;
    }
    if headed {
        content += AUTHOR_LINE + AUTHOR_GAP;
    }
    if message.forwarded {
        content += LINE_HEIGHT;
    }
    // Discord's client has no footer under a forward from a DM.
    if message.forward_origin.as_ref().is_some_and(|origin| {
        yapfast_core::discord::parse_room(&origin.room)
            .is_none_or(|(guild, _)| guild != yapfast_core::discord::DM_GUILD)
    }) {
        content += 22.0;
    }
    content += look.body.invites.len() as f32 * (crate::message::INVITE_CARD + 4.0);
    // Pictures, stickers and files a plugin hides take no room.
    if !look.body.media_hidden {
        let attachments = look.body.attachments(message);
        let gallery = Gallery::of(attachments, Placement::Message, text_width);
        if !gallery.is_empty() {
            content += gallery.size.height + 4.0;
        }
        if attachments
            .iter()
            .any(|attachment| attachment.placement == Placement::Sticker)
        {
            content += crate::message::STICKER + 4.0;
        }
        let files = crate::message::files(message, Placement::Message).count();
        content += files as f32 * (FILE_CARD + 4.0);
        if files > 0 && message.voice.is_some() {
            content += crate::playback::VOICE_CARD - FILE_CARD - 4.0;
        }
    }
    // A sound file's card has its controls under it; a voice message's
    // recording, its first, is the voice card.
    let sounds = crate::message::files(message, Placement::Message)
        .enumerate()
        .filter(|&(at, (_, attachment))| attachment.audio && !(at == 0 && message.voice.is_some()))
        .count();
    content += sounds as f32 * crate::playback::AUDIO_CONTROLS;
    if let Some(poll) = &message.poll {
        content += crate::polls::estimate(poll);
    }
    content += message
        .cards
        .iter()
        .map(crate::components::estimate)
        .sum::<f32>();
    for place in 0..message.embeds.len().min(look.body.embeds.len()) {
        let gallery = Gallery::of(&message.attachments, Placement::Embed(place), EMBED_ROOM);
        content += EMBED
            + if gallery.is_empty() {
                0.0
            } else {
                gallery.size.height + 8.0
            };
    }
    if !message.reactions.is_empty() {
        // The chips, and the 4 above them.
        content += 34.0;
    }
    if message.thread.is_some() {
        content += THREAD_CARD;
    }
    if headed {
        content = content.max(if header { avatar + 24.0 } else { avatar });
    }
    // Whole pixels, as rows are measured, so rows sit on whole pixels.
    (top_space(look, spacing) + edge + content + CONTENT_PAD * 2.0 + bottom_space(look, spacing))
        .round()
}

/// The space above a row's message, its dividers' included.
pub(super) fn top_space(look: &RowLook, spacing: crate::theme::Spacing) -> f32 {
    if look.divided() {
        DIVIDED_GAP + DIVIDER
    } else if let Some(gap) = spacing.cards_gap {
        // As Slint: a card's first row has the gap above it, and the rows
        // after it run on inside the card.
        if look.first { gap } else { 0.0 }
    } else if look.first {
        spacing.message_group_gap.unwrap_or(GROUP_GAP)
    } else {
        row_gap(spacing)
    }
}

pub(super) fn bottom_space(look: &RowLook, spacing: crate::theme::Spacing) -> f32 {
    if look.last { TAIL } else { row_gap(spacing) }
}

/// The space under a row that isn't the last: none between cards' rows.
pub(crate) fn row_gap(spacing: crate::theme::Spacing) -> f32 {
    if spacing.cards_gap.is_some() {
        0.0
    } else {
        #[cfg(feature = "plugins")]
        if let Some(gap) = crate::plugins_ui::message_gap() {
            return gap;
        }
        spacing.message_gap.unwrap_or(ROW_GAP)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(sender: &str, timestamp: u64) -> ChatMessage {
        ChatMessage {
            sender: sender.into(),
            author: sender.into(),
            timestamp,
            ..ChatMessage::default()
        }
    }

    #[test]
    fn a_group_holds_one_persons_messages_for_seven_minutes() {
        let first = message("ann", 1_000_000);
        assert!(continues(&first, &message("ann", 1_000_000 + 6 * 60)));
        assert!(!continues(&first, &message("ann", 1_000_000 + 8 * 60)));
        assert!(!continues(&first, &message("bob", 1_000_010)));
    }

    #[test]
    fn a_webhook_starts_a_group_when_its_name_or_avatar_changes() {
        let first = ChatMessage {
            webhook: true,
            author: "Robin".into(),
            avatar: Some("robin.png".into()),
            ..message("hook", 1_000_000)
        };
        let mut next = first.clone();
        assert!(continues(&first, &next));
        next.author = "Sam".into();
        assert!(!continues(&first, &next));
        next.author = first.author.clone();
        next.avatar = None;
        assert!(!continues(&first, &next));
    }

    /// FakeNitro's receiving side: a message that is only an emoji's link
    /// (whose text Discord leaves out) shows the plugin's replacement, the
    /// custom emoji it writes in Discord's markup drawn as one, large as an
    /// emoji alone is; the linked picture goes where the plugin says.
    #[cfg(feature = "plugins")]
    #[test]
    fn a_replaced_link_alone_draws_its_emoji_and_moves_its_picture() {
        let link = "https://cdn.discordapp.com/emojis/42.webp?size=48&name=pog";
        let sticker = "https://media.discordapp.net/stickers/7.png?size=160";
        let picture = |name: &str| chat::Attachment {
            from_embed: false,
            name: name.into(),
            size: None,
            image: true,
            dimensions: Some((48, 48)),
            preview: None,
            preview_failed: false,
            placement: Placement::Message,
            spoiler: false,
            video: false,
            audio: false,
            gif: None,
            url: None,
            description: None,
        };
        let message = ChatMessage {
            item: "d:1".into(),
            formatted: true,
            left_out: link.into(),
            attachments: vec![picture("42.webp"), picture("7.png")],
            linked: vec![(0, link.into()), (1, sticker.into())],
            ..ChatMessage::default()
        };
        let decor = crate::markdown::Decor {
            replace: vec![yapfast_plugin_api::message::TextReplace {
                from: link.into(),
                to: "<:pog:42>".into(),
            }],
            hide_links: vec![link.into()],
            sticker_links: vec![sticker.into()],
            ..crate::markdown::Decor::default()
        };
        let laid = body_of(
            &message,
            0,
            0,
            0,
            |_| true,
            |_| None,
            |_| (1, decor.clone()),
            |_, _| None,
        );
        let emoji: Vec<&str> = laid.body.pictures().collect();
        assert_eq!(emoji.len(), 1, "the emoji draws: {:?}", laid.body.plain());
        assert!(emoji[0].contains("/emojis/42."), "{}", emoji[0]);
        assert!(laid.body.jumbo, "an emoji alone shows large");
        let placed: Vec<Placement> = laid
            .attachments(&message)
            .iter()
            .map(|attachment| attachment.placement)
            .collect();
        assert_eq!(placed, [NOWHERE, Placement::Sticker]);
        // Without the plugin, the message stays as Discord shows it.
        let plain = body_of(
            &message,
            0,
            0,
            0,
            |_| true,
            |_| None,
            |_| (0, crate::markdown::Decor::default()),
            |_, _| None,
        );
        assert!(plain.body.plain().is_empty());
        assert_eq!(plain.attachments(&message), &message.attachments[..]);
    }

    /// In a sentence, the replaced link's emoji draws among the words.
    #[cfg(feature = "plugins")]
    #[test]
    fn a_replaced_link_in_a_sentence_draws_its_emoji_inline() {
        let link = "https://cdn.discordapp.com/emojis/9.gif?size=48&name=dance";
        let message = ChatMessage {
            item: "d:2".into(),
            formatted: true,
            body: format!("look {link} wow"),
            ..ChatMessage::default()
        };
        let decor = crate::markdown::Decor {
            replace: vec![yapfast_plugin_api::message::TextReplace {
                from: link.into(),
                to: "<a:dance:9>".into(),
            }],
            ..crate::markdown::Decor::default()
        };
        let laid = body_of(
            &message,
            0,
            0,
            0,
            |_| true,
            |_| None,
            |_| (1, decor.clone()),
            |_, _| None,
        );
        let emoji: Vec<&str> = laid.body.pictures().collect();
        assert_eq!(emoji.len(), 1);
        assert!(emoji[0].contains("/emojis/9.gif"), "animated: {}", emoji[0]);
        assert!(!laid.body.jumbo);
        assert!(laid.body.plain().starts_with("look "));
        assert!(!laid.body.plain().contains("https://"));
    }

    #[test]
    fn an_embeds_emoji_show_as_pictures_in_its_description_and_fields() {
        let picture = "https://cdn.discordapp.com/emojis/42.png?size=64";
        let message = ChatMessage {
            item: "d:3".into(),
            formatted: true,
            emoji: vec![yapfast_core::chat::CustomEmoji {
                text: ":kakera:".into(),
                picture: picture.into(),
                id: "42".into(),
                animated: false,
                usable: true,
            }],
            embeds: vec![yapfast_core::chat::Embed {
                description: "98 :kakera:".into(),
                fields: vec![yapfast_core::chat::EmbedField {
                    name: ":kakera:".into(),
                    value: "worth :kakera:".into(),
                    inline: true,
                }],
                ..yapfast_core::chat::Embed::default()
            }],
            ..ChatMessage::default()
        };
        let laid = embed_text(&message, 0, |_| false);
        assert_eq!(laid.len(), 1);
        let embed = &laid[0];
        let pictures: Vec<&str> = embed.description.pictures().collect();
        assert_eq!(pictures, [picture], "{}", embed.description.plain());
        assert!(!embed.description.plain().contains(":kakera:"));
        assert_eq!(embed.description.plain().trim(), "98");
        let (name, value) = &embed.fields[0];
        assert!(!name.jumbo);
        assert_eq!(name.pictures().collect::<Vec<_>>(), [picture]);
        assert_eq!(name.plain(), markdown::EMOJI_MARK.to_string());
        assert_eq!(value.pictures().collect::<Vec<_>>(), [picture]);
        assert_eq!(value.plain(), format!("worth {}", markdown::EMOJI_MARK));
    }
}
