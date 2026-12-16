//! The inbox's Unreads tab, as Discord's: each channel or conversation with
//! messages waiting, in Discord's order, under a header with its server's
//! icon, its name and where it is, a bell for its notification settings,
//! Mark As Read and a fold; under it the unread messages themselves, the
//! oldest first, each jumping to itself in its channel, and "View all
//! unreads" when there are more than it shows. The messages of the rooms
//! near the top are asked for as the tab opens, more as it's scrolled
//! (`Action::LoadUnreads`); nothing is opened or read by it.

use std::{collections::HashMap, sync::Arc};

use iced::{
    Alignment, Element, Length, Padding,
    widget::{Space, button, column, container, row, text},
};
use yapfast_core::{
    chat::{ChatMessage, ChatRoom, NotifyLevel, UnreadPage},
    i18n::{self, tr},
};

use crate::{
    app::{App, Message},
    controls::{self, Kind, lit_style},
    elide::elide,
    fonts::{BOLD, SEMIBOLD},
    found::Found,
    pictures::{Face, GroupIcon, Icon, room_group_icon},
    window_bar::Event,
};

/// How many rooms' messages are asked for as the tab opens, and each time
/// it's scrolled near its foot.
pub const ASK_FIRST: usize = 10;
pub const ASK_MORE: usize = 10;
/// How near its foot, in pixels, the list asks for more.
pub const MORE_WITHIN: f32 = 600.0;
/// How many shown rooms the tab wants before it stops asking on its own,
/// as Discord's keeps loading while its list is short.
const WANTED: usize = 6;

/// The list's padding, a header's padding and its picture's side, an
/// avatar's side and the room left of a message's words, as Discord's.
const LIST_PAD: f32 = 16.0;
const HEAD_PAD: f32 = 12.0;
const PICTURE: f32 = 32.0;
const AVATAR: f32 = 40.0;
const GUTTER: f32 = 16.0;
/// A header's buttons, and the gap between rooms.
const BUTTON: f32 = 32.0;
const ROOM_GAP: f32 = 16.0;

/// Where a room comes in the list, as Discord's client sorts its Unreads
/// (`sortOrder`): DMs, then rooms with mentions, rooms notifying for every
/// message, the rest, and those whose notifications are off last, under a
/// divider.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Order {
    Direct = 1,
    Mentioned = 2,
    AllMessages = 4,
    Default = 5,
    NoNotifications = 7,
}

/// One room the tab lists, as its header shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub room: String,
    /// The channel's or DM's name; the glyph beside it says its kind.
    pub name: String,
    /// The channel's kind, as the channel list shows it; none for a DM.
    pub glyph: Option<Icon>,
    /// "Server › Category", or for a group DM how many are in it.
    pub place: String,
    /// The server's icon or the DM's picture, and what its tint and
    /// initials are taken from.
    pub picture: Option<String>,
    pub picture_name: String,
    pub picture_key: String,
    pub group_icon: Option<GroupIcon>,
    pub direct: bool,
    pub mentions: u64,
    pub unread: u64,
    pub order: Order,
    pub last_read: Option<String>,
    /// Whether its messages can be asked for: a Discord channel or DM (or
    /// the preview's) but not a forum. Another shows its header alone, so
    /// it can still be opened and marked read.
    pub fetches: bool,
}

/// A room's unread messages as the tab shows them, made once as they came.
pub struct Shown {
    pub lines: Vec<Line>,
    pub more: bool,
    pub error: Option<String>,
    /// What they were made from, so the same page isn't made again.
    made_from: (usize, Option<String>, Option<String>),
}

/// One message under a room's header: its card's words, whether it starts
/// a group (its author's avatar and name over it), and the day over it
/// when it's another than the one before.
pub struct Line {
    pub found: Found,
    pub starts: bool,
    pub day: Option<String>,
}

/// The rooms with something waiting, as Discord's Unreads lists them: a
/// muted one never (nor one in a muted category or server), a DM only with
/// a mention, a channel with unread messages or a mention, this account
/// able to read it; a request, a voice channel without chat and an
/// unlisted channel stay out.
pub fn blocks(app: &App) -> Vec<Block> {
    let state = app.client.state();
    let core = &app.client.app;
    // Each channel's server, found once.
    let servers: HashMap<&str, &yapfast_core::chat::ChatServer> = state
        .servers
        .iter()
        .flat_map(|server| {
            server
                .channels
                .iter()
                .map(move |channel| (channel.as_str(), server.as_ref()))
        })
        .collect();
    let mut blocks: Vec<Block> = state
        .rooms
        .iter()
        .filter(|room| listed(room))
        .filter_map(|room| {
            let server = servers.get(room.id.as_str()).copied();
            if server.is_some_and(|server| server.muted) {
                return None;
            }
            let notify = core.notifications(&room.id);
            let order = if room.direct {
                Order::Direct
            } else if room.mentions > 0 {
                Order::Mentioned
            } else {
                match notify.map(|notify| notify.level.unwrap_or(notify.inherited)) {
                    Some(NotifyLevel::All) => Order::AllMessages,
                    Some(NotifyLevel::Nothing) => Order::NoNotifications,
                    _ => Order::Default,
                }
            };
            Some(block(app, room, server, order))
        })
        .collect();
    // Stable: in each kind, the DM list's order, then the servers' and
    // their channels', as Discord's.
    blocks.sort_by_key(|block| block.order);
    blocks
}

/// Whether a room is one the tab lists.
fn listed(room: &ChatRoom) -> bool {
    if room.request || room.unlisted || room.locked || room.muted || !room.has_text() {
        return false;
    }
    if room.direct {
        room.mentions > 0
    } else {
        room.unread > 0 || room.mentions > 0
    }
}

fn block(
    app: &App,
    room: &ChatRoom,
    server: Option<&yapfast_core::chat::ChatServer>,
    order: Order,
) -> Block {
    let place = match server {
        Some(server) if room.category.is_empty() => server.name.clone(),
        Some(server) => format!("{} \u{203A} {}", server.name, room.category),
        None if room.direct && room.person.is_none() => {
            i18n::trn("{n} Member", "{n} Members", room.members.max(1) as usize)
        }
        None => String::new(),
    };
    let (picture, picture_name, picture_key) = match server {
        Some(server) => (server.icon.clone(), server.name.clone(), server.id.clone()),
        None => (room.avatar.clone(), room.name.clone(), room.id.clone()),
    };
    let fetches = !room.forum
        && (app.client.state().preview || yapfast_core::discord::parse_room(&room.id).is_some());
    Block {
        room: room.id.clone(),
        // The channel's glyph says what it is, as Discord's header does.
        name: room.name.clone(),
        glyph: (!room.direct).then(|| crate::sidebar::room_icon(room)),
        place,
        picture,
        picture_name,
        picture_key,
        group_icon: room.direct.then(|| room_group_icon(room)).flatten(),
        direct: room.direct,
        mentions: room.mentions,
        unread: room.unread,
        order,
        last_read: room.last_read.clone(),
        fetches,
    }
}

/// Lays out a room's page for the tab, or keeps what was laid out for the
/// same page.
pub fn shown(app: &App, page: &Result<UnreadPage, String>, kept: Option<Shown>) -> Shown {
    let made_from = match page {
        Ok(page) => (
            page.messages.len(),
            page.messages.first().map(|message| message.item.clone()),
            page.messages.last().map(|message| message.item.clone()),
        ),
        Err(_) => (0, None, None),
    };
    if let Some(kept) = kept.filter(|kept| kept.made_from == made_from) {
        return kept;
    }
    let page = match page {
        Ok(page) => page,
        Err(error) => {
            return Shown {
                lines: Vec::new(),
                more: false,
                error: Some(error.clone()),
                made_from,
            };
        }
    };
    // Today's messages show no day; another day's do, at each change.
    let now = yapfast_core::clock::now_ms() / 1000;
    let today = yapfast_core::clock::day(now);
    let dated = page
        .messages
        .first()
        .is_some_and(|first| yapfast_core::clock::day(first.timestamp) != today);
    let mut lines = Vec::with_capacity(page.messages.len());
    let mut before: Option<&ChatMessage> = None;
    let mut last_day = String::new();
    for message in &page.messages {
        let day = yapfast_core::clock::day(message.timestamp);
        let new_day = dated && day != last_day;
        let starts =
            new_day || before.is_none_or(|before| !crate::timeline::continues(before, message));
        lines.push(Line {
            found: crate::found::found(app, Arc::new(message.clone())),
            starts,
            day: new_day.then(|| day.clone()),
        });
        last_day = day;
        before = Some(message);
    }
    Shown {
        lines,
        more: page.more,
        error: None,
        made_from,
    }
}

/// The rooms of `blocks` the tab shows: those whose messages came (or
/// why not), and folded ones and those it can't ask for, which need none.
pub fn visible<'a>(
    blocks: &'a [Block],
    shown: &'a HashMap<String, Shown>,
    folded: &'a std::collections::HashSet<String>,
) -> impl Iterator<Item = (usize, &'a Block)> + 'a {
    blocks.iter().enumerate().filter(move |(_, block)| {
        !block.fetches || folded.contains(&block.room) || shown.contains_key(&block.room)
    })
}

/// Whether the tab should ask for more rooms on its own: what it asked for
/// all came, and it shows fewer than it wants.
pub fn wants_more(blocks: &[Block], asked: usize, waiting: usize, visible: usize) -> bool {
    asked < blocks.len() && waiting == 0 && visible < WANTED
}

/// The tab's list: each room shown, the notifications-off divider before
/// the first of those, and a note while more are on their way.
pub fn list<'a>(app: &'a App, inbox: &'a crate::window_bar::Inbox) -> Element<'a, Message> {
    let theme = &app.theme;
    let mut list = column![].spacing(ROOM_GAP).width(Length::Fill);
    let mut divided = false;
    for (index, block) in visible(&inbox.blocks, &inbox.shown, &inbox.folded) {
        if block.order == Order::NoNotifications && !divided {
            divided = true;
            list = list.push(divider(app, tr("Notifications disabled")));
        }
        list = list.push(room_view(app, inbox, index, block));
    }
    let loading = inbox.asked < inbox.blocks.len() || inbox.waiting > 0;
    if loading {
        list = list.push(
            container(
                text(tr("Loading more unreads..."))
                    .size(12)
                    .color(theme.muted),
            )
            .width(Length::Fill)
            .center_x(Length::Fill)
            .padding(16),
        );
    }
    container(list).padding(LIST_PAD).into()
}

/// A line across the list with words in its middle.
fn divider<'a>(app: &'a App, words: &'a str) -> Element<'a, Message> {
    let theme = &app.theme;
    let ctx = app.ctx();
    let line = || {
        container(crate::theme_art::rule(
            ctx,
            yapfast_core::themes::layout::BorderPlace::Divider,
            theme.line,
            1.0,
        ))
        .width(Length::Fill)
        .center_y(16)
    };
    row![
        line(),
        container(text(words).size(12).font(SEMIBOLD).color(theme.muted)).padding([0, 8]),
        line(),
    ]
    .align_y(Alignment::Center)
    .into()
}

/// A room: its header, then, unless folded, its messages.
fn room_view<'a>(
    app: &'a App,
    inbox: &'a crate::window_bar::Inbox,
    index: usize,
    block: &'a Block,
) -> Element<'a, Message> {
    let theme = &app.theme;
    let folded = inbox.folded.contains(&block.room);
    let focused = inbox.focus == Some(index);
    let mut parts = column![header(app, block, folded, focused)];
    if !folded && let Some(shown) = inbox.shown.get(&block.room) {
        parts = parts.push(messages(app, block, shown));
    }
    let (ground, line) = (theme.chat, theme.line);
    let ring = if focused { theme.accent } else { line };
    // Inside its 1 px edge, so a lit message doesn't cover it.
    container(parts)
        .padding(1)
        .width(Length::Fill)
        .clip(true)
        .style(move |_| iced::widget::container::Style {
            background: Some(ground.into()),
            border: crate::style::edge(ring, 8.0),
            ..Default::default()
        })
        .into()
}

/// A room's header, as Discord's: its server's icon (a DM's picture), an
/// arrow, its kind's glyph, name and mentions over where it is, and its
/// bell, Mark As Read and fold. A click on the name or picture opens it.
fn header<'a>(app: &'a App, block: &'a Block, folded: bool, focused: bool) -> Element<'a, Message> {
    let theme = &app.theme;
    let ctx = app.ctx();
    let look = app.look();
    let open = Message::Bar(Event::InboxOpen(block.room.clone()));
    let picture = match &block.group_icon {
        Some(group) if block.picture.is_none() => {
            ctx.face(Face::new(None, &block.picture_name, PICTURE).group(Some(group.as_face())))
        }
        _ => ctx.avatar_tinted(
            block.picture.as_deref(),
            &block.picture_name,
            &block.picture_key,
            PICTURE,
            if block.direct { PICTURE / 2.0 } else { 8.0 },
            1.0,
        ),
    };
    let picture = if block.direct {
        picture
    } else {
        ctx.private_shape(crate::privacy::Detail::Servers, picture, 8.0)
    };
    let picture = button(picture)
        .padding(0)
        .on_press(open.clone())
        .style(lit_style(None, iced::Color::TRANSPARENT, 0.0));
    let mut name = row![].spacing(4).align_y(Alignment::Center);
    if let Some(glyph) = block.glyph {
        name = name.push(ctx.look.glyph(glyph, 16, theme.secondary));
    }
    name = name.push(
        ctx.cover_dm(
            block.direct,
            elide(block.name.as_str())
                .size(theme.type_size("names", 16.0))
                .font(theme.font("names", SEMIBOLD))
                .color(theme.text),
        ),
    );
    if block.mentions > 0 {
        name = name.push(
            container(controls::count_pill(
                theme,
                &controls::count_badge(block.mentions),
                controls::INBOX_COUNT,
                None,
            ))
            .padding(Padding::ZERO.left(4)),
        );
    }
    let mut words = column![name].spacing(2);
    if !block.place.is_empty() {
        words = words.push(ctx.cover_server(
            !block.direct,
            elide(block.place.as_str()).size(12).color(theme.secondary),
        ));
    }
    let words = button(words)
        .padding(0)
        .width(Length::Fill)
        .on_press(open)
        .style(lit_style(None, iced::Color::TRANSPARENT, 0.0));
    let mut buttons = row![].spacing(4).align_y(Alignment::Center);
    if !block.direct {
        buttons = buttons.push(
            look.icon_button(
                Icon::Bell,
                tr("Notification Settings"),
                Message::Bar(Event::InboxBell(block.room.clone())),
            )
            .size(BUTTON, 18),
        );
    }
    buttons = buttons
        .push(
            look.icon_button(
                Icon::Check,
                tr("Mark As Read"),
                Message::Bar(Event::InboxMarkRead(block.room.clone())),
            )
            .size(BUTTON, 18),
        )
        .push(
            look.icon_button(
                if folded {
                    Icon::ChevronRight
                } else {
                    Icon::ChevronDown
                },
                if folded { tr("Expand") } else { tr("Collapse") },
                Message::Bar(Event::InboxFold(block.room.clone())),
            )
            .size(BUTTON, 16),
        );
    // Its ground a shade over the room's, as Discord's header is a step
    // above its popout; lighter while the keyboard is on it.
    let ground = theme.wash(if focused { 0.08 } else { 0.03 });
    container(
        row![
            picture,
            ctx.look.glyph(Icon::ChevronRight, 12, theme.muted),
            words,
            buttons,
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .padding(HEAD_PAD)
    .width(Length::Fill)
    .style(move |_| iced::widget::container::Style {
        background: Some(ground.into()),
        ..Default::default()
    })
    .into()
}

/// A room's unread messages, grouped as the timeline groups them, each
/// with Jump under the pointer; "View all unreads" under them when more
/// are waiting; or why they didn't come.
fn messages<'a>(app: &'a App, block: &'a Block, shown: &'a Shown) -> Element<'a, Message> {
    let theme = &app.theme;
    let ctx = app.ctx();
    if let Some(error) = &shown.error {
        return container(
            row![
                ctx.look.glyph(Icon::TriangleAlert, 16, theme.danger),
                elide(error.as_str()).size(14).color(theme.muted),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .center_x(Length::Fill)
        .padding(HEAD_PAD)
        .into();
    }
    if shown.lines.is_empty() {
        return container(
            text(tr("Its unread messages aren't here anymore."))
                .size(14)
                .color(theme.muted),
        )
        .padding(HEAD_PAD)
        .into();
    }
    let mut lines = column![controls::bar(theme.line, Length::Fill, 1)].width(Length::Fill);
    for line in &shown.lines {
        if let Some(day) = &line.day {
            lines = lines.push(container(day_line(app, day)).padding(Padding {
                top: 16.0,
                bottom: 0.0,
                left: GUTTER,
                right: GUTTER,
            }));
        }
        lines = lines.push(message_line(app, block, line));
    }
    if shown.more
        && let Some(last) = shown.lines.last()
    {
        let all = Message::Bar(Event::InboxOpenMessage {
            room: block.room.clone(),
            item: last.found.message.item.clone(),
        });
        lines = lines.push(
            container(
                controls::action(
                    theme,
                    tr("View all unreads \u{203A}"),
                    Kind::Ghost,
                    Some(all),
                )
                .small(),
            )
            .padding(Padding {
                top: 8.0,
                bottom: 0.0,
                left: GUTTER,
                right: 0.0,
            }),
        );
    }
    container(lines)
        .padding(Padding::ZERO.bottom(GUTTER))
        .into()
}

/// The day over the messages of another day than today.
fn day_line<'a>(app: &'a App, day: &'a str) -> Element<'a, Message> {
    let theme = &app.theme;
    let ctx = app.ctx();
    let day = ctx.themes.label(
        &theme.id,
        yapfast_core::themes::chrome::Label::Day,
        day,
        &[("date", day)],
    );
    let line = || {
        container(crate::theme_art::rule(
            ctx,
            yapfast_core::themes::layout::BorderPlace::Divider,
            theme.line,
            1.0,
        ))
        .width(Length::Fill)
        .center_y(16)
    };
    row![
        line(),
        container(text(day).size(12).font(SEMIBOLD).color(theme.muted)).padding([0, 10]),
        line(),
    ]
    .align_y(Alignment::Center)
    .into()
}

/// One unread message: at a group's start its author's avatar beside their
/// name and when, then its words, pictures and files, and what its embeds
/// are; the pointer on it lights it and shows Jump, which, as a click on
/// it, shows the message in its channel.
fn message_line<'a>(app: &'a App, block: &'a Block, line: &'a Line) -> Element<'a, Message> {
    let theme = &app.theme;
    let ctx = app.ctx();
    let message = &line.found.message;
    let jump = Message::Bar(Event::InboxOpenMessage {
        room: block.room.clone(),
        item: message.item.clone(),
    });
    let mut words =
        crate::found::found_words(ctx, &line.found, line.starts.then_some(56.0), f32::MAX);
    for embed in &message.embeds {
        let title = [&embed.title, &embed.author, &embed.provider, &embed.url]
            .into_iter()
            .find(|said| !said.is_empty());
        if let Some(title) = title {
            words = words.push(
                row![
                    ctx.look.glyph(Icon::Link, 14, theme.muted),
                    ctx.cover_preview(title, elide(title.as_str()).size(13).color(theme.secondary)),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            );
        }
    }
    let face: Element<'a, Message> = if line.starts {
        ctx.face(Face::new(
            message.avatar.as_deref(),
            &message.author,
            AVATAR,
        ))
    } else {
        Space::new().width(AVATAR).height(1).into()
    };
    let content = row![container(face).align_y(Alignment::Start), words]
        .spacing(GUTTER)
        .padding(Padding {
            top: if line.starts { 12.0 } else { 2.0 },
            bottom: 2.0,
            left: GUTTER,
            right: GUTTER,
        });
    let base = button(content)
        .padding(0)
        .width(Length::Fill)
        .on_press(jump.clone())
        .style(lit_style(None, theme.hover, 0.0));
    let jump = container(controls::action(theme, tr("Jump"), Kind::Plain, Some(jump)).small())
        .width(Length::Fill)
        .padding(Padding {
            top: 4.0,
            right: 8.0,
            bottom: 0.0,
            left: 0.0,
        })
        .align_x(Alignment::End);
    crate::widgets::Hover::new(base, jump).into()
}

/// What the tab says with nothing waiting, as Discord's: its icon, "You're
/// all caught up!" and its tip about the keys.
pub fn caught_up<'a>(app: &'a App) -> Element<'a, Message> {
    let theme = &app.theme;
    let ctx = app.ctx();
    let tip = if cfg!(target_os = "macos") {
        tr("Open the Inbox by pressing CMD+I, and mark your top message as read with CMD+Shift+E.")
    } else {
        tr(
            "Open the Inbox by pressing CTRL+I, and mark your top message as read with CTRL+Shift+E.",
        )
    };
    let tip: iced::widget::text::Rich<'_, (), Message> = iced::widget::rich_text![
        iced::widget::span(tr("Protip: "))
            .font(theme.font("small", BOLD))
            .color(theme.live),
        iced::widget::span(tip).color(theme.secondary),
    ]
    .size(12)
    .align_x(Alignment::Center);
    column![
        ctx.look.glyph(Icon::Inbox, 36, theme.secondary),
        text(tr("You're all caught up!"))
            .size(20)
            .font(theme.font("headings", SEMIBOLD))
            .color(theme.text),
        container(tip).width(Length::Fill).center_x(Length::Fill),
    ]
    .spacing(12)
    .padding(Padding {
        top: 48.0,
        left: 32.0,
        right: 32.0,
        bottom: 32.0,
    })
    .width(Length::Fill)
    .align_x(Alignment::Center)
    .into()
}

/// Mark all as read's question over the window, as Discord asks it unless
/// Shift is held.
pub fn confirm_all<'a>(app: &'a App) -> Element<'a, Message> {
    let theme = &app.theme;
    let body = column![
        text(tr("Mark all as read?"))
            .size(20)
            .font(BOLD)
            .color(theme.text),
        text(tr(
            "This will mark all your unmuted channels as read. Are you sure you want to continue?"
        ))
        .size(14)
        .color(theme.secondary),
        row![
            Space::new().width(Length::Fill),
            controls::action(
                theme,
                tr("Cancel"),
                Kind::Ghost,
                Some(Message::Bar(Event::InboxMarkAll(Some(false))))
            ),
            controls::action(
                theme,
                tr("Mark As Read"),
                Kind::Primary,
                Some(Message::Bar(Event::InboxMarkAll(Some(true))))
            )
            .ring(true),
        ]
        .spacing(8),
    ]
    .spacing(12)
    .padding(16);
    crate::dialog::dialog(
        theme,
        body.into(),
        crate::dialog::CONFIRM_WIDTH,
        Message::Bar(Event::InboxMarkAll(Some(false))),
    )
}

/// Words Mark All as Read's tooltip and Discord's own menu name it by.
pub fn mark_all() -> &'static str {
    tr("Mark All as Read")
}
