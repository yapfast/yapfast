//! The conversation's header: a DM's avatar with its presence or a
//! channel's icon, a thread's channel leading back, the name, a channel's
//! topic on one line after a dot, what a DM's person is up to in a bubble;
//! then the room's buttons (call, threads, notifications, pins, add people,
//! the member list, the profile) and the search box. The line under it is
//! the conversation's. The threads, pins and add people buttons open their
//! popovers (`header_popovers.rs`); the box searches (`search.rs`).

use std::sync::Arc;

use iced::{
    Alignment, Element, Length,
    widget::{Space, button, container, row, text, tooltip},
};
use yapfast_core::{
    application::{AppState, Relation},
    chat::{Presence, Topic},
    i18n::{self, tr},
};

use crate::{
    app::{App, Message},
    controls::{self, lit_style},
    fonts::{MEDIUM, SEMIBOLD},
    looks::Status,
    markdown::{self, Body},
    people::StatusInk,
    pictures::{Face, GroupIcon, Icon, room_group_icon},
    piece::Piece,
    sidebar::room_icon,
    style::rounded,
    theme::rgb,
    widgets::Spot,
};

/// The header's height; the line under it is one more pixel.
pub const HEIGHT: f32 = 49.0;
/// A DM's avatar, and the icons before a name.
const AVATAR: f32 = 26.0;
const ROOM_ICON: u32 = 22;
pub const BUTTON: f32 = 30.0;
const GLYPH: u32 = 20;
pub const VOICE_CHAT_TOGGLE: &str = "voice-chat-toggle";

/// What the header shows of the open room.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Header {
    pub name: String,
    pub direct: bool,
    /// A DM with one person, not a group's.
    pub one_to_one: bool,
    /// A thread, under its channel.
    pub thread: bool,
    pub avatar: Option<String>,
    pub group_icon: Option<GroupIcon>,
    pub presence: Option<Presence>,
    pub icon: Option<Icon>,
    /// A thread's channel: its id, name, and whether it's a forum.
    pub parent: Option<(String, String, bool)>,
    /// The topic as the core shares it, and on one line, laid out once
    /// each time it changes.
    pub topic: Option<(Arc<Topic>, Arc<Body>)>,
    /// What a DM's person is up to.
    pub activity: Status,
    pub can_call: bool,
    pub call_going: bool,
    /// A camera or screen share makes Join Video Call available.
    pub call_video: bool,
    /// Whether the call can be joined now: Discord online, no call
    /// joining or leaving. The call buttons are greyed while it can't.
    pub can_join: bool,
    /// A Discord DM's person who isn't a friend: their id, and whether
    /// they asked to be one (Accept) or not yet (Add Friend). None once
    /// this account asked, which the profile card says. The DM's opening
    /// offers it (Discord's header has no such button).
    pub befriend: Option<(String, bool)>,
    /// A voice channel with a chat: whether the chat shows.
    pub voice_chat: Option<bool>,
    pub can_threads: bool,
    pub can_notify: bool,
    pub muted: bool,
    pub can_pin: bool,
    /// Add people: to a DM (true) or a group.
    pub add_people: Option<bool>,
    /// The Discord group DM whose icon and name open Edit Group, by room
    /// id, as Discord's header does.
    pub edit_group: Option<String>,
    pub members_available: bool,
    /// How many members the selected room reports, for theme chrome that
    /// writes the count beside its topic.
    pub members_n: u64,
    pub members: String,
    pub profile_available: bool,
    pub search: Option<String>,
}

/// The header for `state`'s open room. The topic `was` shown is kept when
/// the core's is the same, so the topic is laid out only when it changes.
pub fn header(state: &AppState, was: &Header, link: u32) -> Header {
    let Some(room) = state.selected_room() else {
        return Header::default();
    };
    let parent = room
        .parent
        .as_deref()
        .and_then(|parent| state.rooms.iter().find(|listed| listed.id == parent))
        .map(|parent| (parent.id.clone(), parent.name.clone(), parent.forum));
    // A forum's topic is its post guidelines, which its form shows.
    let topic = state
        .topic
        .as_ref()
        .filter(|_| !room.forum)
        .map(|shown| match &was.topic {
            Some((topic, body)) if Arc::ptr_eq(topic, shown) => (topic.clone(), body.clone()),
            _ => (shown.clone(), Arc::new(one_line(shown, link, state))),
        });
    let dm_call = room.direct && room.capabilities.dm_calls && !room.request;
    let voice_here = state.voice.room.as_deref() == Some(room.id.as_str());
    let can_call = dm_call && !voice_here;
    let notify = yapfast_core::application::MenuChoice::ChannelNotifications;
    // Discord's forum post has its bell too, which mutes the post.
    let post = parent.as_ref().is_some_and(|(_, _, forum)| *forum)
        && !state.preview
        && state.discord_user.is_some();
    Header {
        name: room.name.clone(),
        direct: room.direct,
        one_to_one: room.person.is_some(),
        thread: room.parent.is_some(),
        avatar: room.avatar.clone(),
        group_icon: room_group_icon(room),
        // As in the DM list: Discord sends the presence of friends and of
        // those sharing a server, and anyone else in a one-to-one DM shows
        // offline. Discord's header bar draws a group DM's icon with no dot,
        // though its row in the DM list has one.
        presence: match (
            room.person.is_some(),
            room.network == yapfast_core::network::Network::Discord,
        ) {
            (true, true) => room.presence.or(Some(Presence::Offline)),
            (false, true) => None,
            (_, false) => room.presence,
        },
        icon: (!room.direct).then(|| room_icon(room)),
        parent,
        topic,
        activity: if room.direct {
            Status::of(room.activity.as_deref())
        } else {
            Status::default()
        },
        can_call,
        call_going: !room.people.is_empty(),
        call_video: can_call
            && room
                .people
                .iter()
                .any(|person| person.video || person.streaming),
        can_join: state.can_join_voice(&room.id),
        voice_chat: (!room.direct && room.voice_chat()).then_some(state.voice_chat),
        befriend: room
            .person
            .as_deref()
            .filter(|_| room.direct && room.capabilities.dm_calls)
            .and_then(|person| match state.relation(person) {
                Relation::Stranger if !state.is_blocked(person) => Some((person.to_owned(), false)),
                Relation::Incoming => Some((person.to_owned(), true)),
                _ => None,
            }),
        can_threads: state.threads_channel().is_some(),
        can_notify: post || state.menu_choices(&room.id).contains(&notify),
        muted: room.muted,
        can_pin: state
            .conversation_that(|can| can.pins)
            .is_some_and(|room| !room.forum),
        add_people: (state.discord_online && state.dm_that(|can| can.group_dms).is_some())
            .then_some(room.person.is_some()),
        edit_group: (state.discord_online
            && room.person.is_none()
            && state.dm_that(|can| can.group_dms).is_some())
        .then(|| room.id.clone()),
        members_available: state.lists_members(),
        members_n: room.members,
        members: match room.members {
            _ if room.forum => String::new(),
            0 => tr("Members").to_owned(),
            count => i18n::trn("{n} member", "{n} members", count as usize),
        },
        profile_available: state.one_to_one().is_some(),
        search: state.conversation_that(|can| can.search).map(|_| {
            let place = state.search_place();
            let looks_in = place
                .as_deref()
                .and_then(|place| state.servers.iter().find(|server| server.id == place))
                .map_or(room.name.as_str(), |server| server.name.as_str());
            i18n::fill(tr("Search {}"), &[&looks_in])
        }),
    }
}

/// A topic's Markdown on one line, as the header shows it.
fn one_line(topic: &Topic, link: u32, state: &AppState) -> Body {
    let words = topic.body.split_whitespace().collect::<Vec<_>>().join(" ");
    // The mentions' places are in the topic as written; on one line they
    // move, so they're found again by their text.
    let mentions: Vec<_> = topic
        .mentions
        .iter()
        .map(|mention| yapfast_core::mention::Mentioned {
            at: words
                .match_indices(&mention.text)
                .map(|(at, _)| at)
                .collect(),
            ..mention.clone()
        })
        .collect();
    let mut body = markdown::parse(&words, &mentions, link, "topic", |_| true);
    markdown::format_discord_links(&mut body, link, |guild, channel| {
        crate::timeline::discord_link_room(state, guild, channel)
    });
    for run in body.parts.iter_mut().flat_map(|part| &mut part.runs) {
        if run.text.contains('\n') {
            run.text = run.text.replace('\n', " ");
        }
    }
    body
}

/// A narrow window opens the member list over the chat, leaving the
/// timeline and composer their full width.
pub fn members_fit(app: &App) -> bool {
    app.window.width >= 1000.0
}

/// Until the first toggle, show the list only where it fits beside the chat.
pub fn members_shown(app: &App) -> bool {
    app.header.members_available
        && app.roster.open.unwrap_or_else(|| members_fit(app))
        && !crate::thread::aside_shown(app)
        && !crate::search::search_shown(app)
        // A plugin may hide the pane (`ui.hide_parts` `members`).
        && !app.plugin_hides_pane(crate::app::HiddenPane::Members)
}

/// Discord's small round dot between a name and its topic, with room
/// either side.
pub fn dot(theme: &crate::theme::Theme) -> Element<'static, Message> {
    let ink = if theme.bonfire {
        crate::style::hex(0x323238)
    } else {
        iced::Color {
            a: theme.faint.a * 0.75,
            ..theme.faint
        }
    };
    container(container(Space::new().width(4).height(4)).style(move |_| rounded(ink, 2)))
        .padding([0, 1])
        .width(6)
        .into()
}

pub fn view<'a>(ctx: crate::ctx::Ctx<'a>) -> Element<'a, Message> {
    let header = ctx.header;
    let theme = ctx.look.theme;
    let mut head = row![].spacing(10).align_y(Alignment::Center);
    // Streamer mode covers who a DM is with here as in the DM list: the
    // face with the avatars, the name with the display names and what
    // they're up to with the statuses.
    let private = |detail: crate::privacy::Detail, child: Element<'a, Message>| {
        if header.direct {
            ctx.cover(detail, child)
        } else {
            child
        }
    };
    let mut face = header.direct.then(|| {
        ctx.face(
            Face::new(header.avatar.as_deref(), &header.name, AVATAR)
                .group(header.group_icon.as_ref().map(GroupIcon::as_face))
                .dot(
                    header
                        .presence
                        .map(|presence| (presence, rgb(theme.chat), iced::Point::new(14.0, 14.0))),
                ),
        )
    });
    if header.edit_group.is_none()
        && let Some(face) = face.take()
    {
        head = head.push(private(crate::privacy::Detail::Avatars, face));
    }
    if let Some((id, name, forum)) = &header.parent {
        let icon = if *forum { Icon::ForumPost } else { Icon::Hash };
        head = head
            .push(ctx.look.glyph(icon, ROOM_ICON, theme.channel_read))
            .push(
                button(crate::theme_effects::label(
                    ctx,
                    yapfast_core::themes::package::art::TextRole::Headings,
                    name.clone(),
                    theme.header_size(16.0),
                    theme.header_font(SEMIBOLD),
                    theme.secondary,
                ))
                .padding(0)
                .on_press(Message::Side(crate::sidebar::Event::Select(id.clone())))
                .style(controls::ink_style(theme.secondary, theme.text)),
            )
            // Discord's chevron is a small one, close to the names it
            // parts.
            .push(ctx.look.glyph(Icon::ChevronRight, 10, theme.channel_read));
    }
    // A forum's post has no icon after its breadcrumb.
    let in_forum = header.parent.as_ref().is_some_and(|(_, _, forum)| *forum);
    if let Some(icon) = header.icon.filter(|_| !in_forum) {
        head = head.push(ctx.look.glyph(icon, ROOM_ICON, theme.channel_read));
    }
    let fills = header.topic.is_none() && header.activity.is_empty();
    let display_name = ctx
        .state
        .selected_room()
        .and_then(|room| room.person.as_deref())
        .map_or(header.name.as_str(), |user| {
            ctx.layout.display_name(ctx.state, user, &header.name)
        });
    let header_name = ctx.themes.marked(
        &theme.id,
        yapfast_core::themes::chrome::Place::Header,
        display_name,
    );
    let name = container(crate::theme_effects::slot(
        crate::theme_effects::label(
            ctx,
            yapfast_core::themes::package::art::TextRole::Headings,
            theme.heading(&header_name).into_owned(),
            theme.header_size(16.0),
            theme.header_font(SEMIBOLD),
            theme.surface_text("header").unwrap_or(theme.channel_white),
        ),
        ctx,
        yapfast_core::themes::package::Slot::ChannelName,
        None,
    ))
    .clip(true);
    if let Some(room) = &header.edit_group {
        let mut group = row![].spacing(10).align_y(Alignment::Center);
        if let Some(face) = face.take() {
            group = group.push(private(crate::privacy::Detail::Avatars, face));
        }
        group = group.push(private(crate::privacy::Detail::DisplayNames, name.into()));
        let edit = tooltip(
            button(container(group).clip(true))
                .padding([4, 6])
                .on_press(Message::ServerDialog(
                    crate::server_dialogs::Event::EditGroup(room.clone()),
                ))
                .style(controls::lit_style(None, theme.hover, 6.0)),
            controls::tip(theme, tr("Edit Group")),
            tooltip::Position::Bottom,
        );
        head = head.push(container(edit).width(Length::Fill).clip(true));
    } else {
        head = head.push(private(
            crate::privacy::Detail::DisplayNames,
            if fills {
                name.width(Length::Fill).into()
            } else {
                name.into()
            },
        ));
    }
    if let Some((_, topic)) = &header.topic {
        // A click shows it in full under the line, as Discord does;
        // its links open from there.
        let line = iced::widget::mouse_area(
            container(labelled_topic_line(ctx, topic))
                .width(Length::Fill)
                .clip(true),
        )
        .on_press(Message::Popover(crate::header_popovers::Event::Topic))
        .interaction(iced::mouse::Interaction::Pointer);
        head = head.push(dot(theme)).push(ctx.spot(line));
    } else if !header.activity.is_empty() {
        head = head.push(
            container(private(
                crate::privacy::Detail::Statuses,
                container(
                    ctx.status_line(&header.activity, StatusInk::under_name(ctx.look.theme, 1.0)),
                )
                .padding([0, 10])
                .height(24)
                .align_y(Alignment::Center)
                .style(move |_| rounded(theme.raised, 12))
                .into(),
            ))
            .width(Length::Fill),
        );
    }
    if !header.direct
        && header.members_n > 0
        && let Some((template, role)) = ctx.themes.chrome(&theme.id).and_then(|chrome| {
            chrome
                .labels
                .get(&yapfast_core::themes::chrome::Label::MemberCount)
                .map(|template| {
                    (
                        template,
                        chrome
                            .font
                            .map_or("small", yapfast_core::themes::package::Role::name),
                    )
                })
        })
    {
        let count = header.members_n.to_string();
        let words = yapfast_core::themes::chrome::fill(template, &[("n", count.as_str())]);
        head = head.push(
            text(words)
                .size(theme.type_size(role, 14.0))
                .font(theme.font(role, MEDIUM))
                .color(theme.muted)
                .wrapping(text::Wrapping::None),
        );
    }
    // A theme may keep the bar's buttons out of sight until the pointer is
    // on the bar; they stay a hover and a click away.
    let shy = crate::theme_chrome::hides(ctx, yapfast_core::themes::chrome::Hide::HeaderButtons);
    let mut shy_buttons = None;
    if shy {
        shy_buttons = Some(
            container(
                row(header_buttons(ctx))
                    .spacing(10)
                    .align_y(Alignment::Center),
            )
            .padding([0, 16])
            .width(Length::Fill)
            .height(HEIGHT)
            .align_x(Alignment::End)
            .align_y(Alignment::Center),
        );
    } else {
        head = head.extend(header_buttons(ctx));
    }
    let border = theme.surface_border("header", 0.0, 0.0, iced::Color::TRANSPARENT);
    let shadow = theme.surface_shadow("header", iced::Shadow::default());
    let background = theme.header_ground();
    let bar = container(head)
        .padding([0, 16])
        .width(Length::Fill)
        .height(HEIGHT)
        .align_y(Alignment::Center)
        .style(move |_| container::Style {
            background,
            border,
            shadow,
            ..Default::default()
        });
    match shy_buttons {
        Some(buttons) => crate::widgets::Hover::new(bar, buttons).into(),
        None => bar.into(),
    }
}

/// The topic's one line, in the muted ink.
fn topic_line<'a>(ctx: crate::ctx::Ctx<'a>, topic: &'a Body) -> Element<'a, Message> {
    let ink = ctx.look.theme.muted;
    let spans = topic
        .parts
        .iter()
        .flat_map(|part| &part.runs)
        .map(|run| ctx.run_span(run, ink))
        .collect();
    Piece::new(spans, usize::MAX, 0, Message::Link, Message::Select)
        .unlined(yapfast_core::emoji::card::LINK)
        .size(14.0, 18.0)
        .color(ink)
        .light(crate::theme_effects::text_light(
            ctx,
            yapfast_core::themes::package::art::TextRole::Body,
        ))
        .starts(false)
        // Too long for the room beside the buttons, as Discord's, it ends
        // in an ellipsis.
        .ellipsis()
        .into()
}

/// The topic with an installed package's safe text before and after its
/// `{topic}` placeholder. The markdown body itself stays the same selectable
/// piece, so links and mentions keep Wired's behaviour.
fn labelled_topic_line<'a>(ctx: crate::ctx::Ctx<'a>, topic: &'a Body) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let Some((before, after)) = ctx
        .themes
        .chrome(&theme.id)
        .and_then(|chrome| {
            chrome
                .labels
                .get(&yapfast_core::themes::chrome::Label::Topic)
        })
        .and_then(|template| template.split_once("{topic}"))
    else {
        return topic_line(ctx, topic);
    };
    let role = ctx
        .themes
        .chrome(&theme.id)
        .and_then(|chrome| chrome.font)
        .map_or("small", yapfast_core::themes::package::Role::name);
    let fixed = |words: &'a str| {
        text(words)
            .size(theme.type_size(role, 14.0))
            .font(theme.font(role, MEDIUM))
            .color(theme.muted)
            .wrapping(text::Wrapping::None)
    };
    row![fixed(before), topic_line(ctx, topic), fixed(after)]
        .align_y(Alignment::Center)
        .into()
}

/// One of the header's buttons: its glyph lit while what it opens is
/// open, and where it is as it's pressed, which what it opens opens
/// from.
fn header_icon_button<'a>(
    ctx: crate::ctx::Ctx<'a>,
    icon: Icon,
    label: impl Into<std::borrow::Cow<'a, str>>,
    message: impl Into<Option<Message>>,
    lit: bool,
) -> Element<'a, Message> {
    // Without a message, greyed.
    let message = message.into();
    let ink = if lit {
        ctx.look.theme.channel_white
    } else if message.is_some() {
        ctx.look.theme.nav_read
    } else {
        ctx.look.theme.faint
    };
    Spot::new(
        ctx.look
            .face_button(ctx.look.glyph(icon, GLYPH, ink), BUTTON, label, message)
            .below(),
        ctx.header_spot,
    )
    .into()
}

/// With Discord's bar off, its Inbox and Help, at a header's end after
/// its search, as Discord's header had them before its bar; none while
/// the bar holds them.
pub fn bar_tools<'a>(ctx: crate::ctx::Ctx<'a>) -> Vec<Element<'a, Message>> {
    let Some(inbox_open) = ctx.open.header_tools else {
        return Vec::new();
    };
    vec![
        header_icon_button(
            ctx,
            Icon::Inbox,
            tr("Inbox"),
            Message::Bar(crate::window_bar::Event::Inbox),
            inbox_open,
        ),
        header_icon_button(
            ctx,
            Icon::Help,
            tr("Help"),
            Message::Bar(crate::window_bar::Event::Help),
            false,
        ),
    ]
}

/// The buttons after the name.
fn header_buttons<'a>(ctx: crate::ctx::Ctx<'a>) -> Vec<Element<'a, Message>> {
    let header = ctx.header;
    let theme = ctx.look.theme;
    let shown = ctx.open.members;
    let members = if shown {
        tr("Hide member list")
    } else {
        tr("Show member list")
    };
    let mut buttons: Vec<Element<'a, Message>> = Vec::new();
    // A voice channel's chat, or its call again.
    if let Some(chat) = header.voice_chat {
        let (icon, label) = if crate::call::stage::stream_chat(ctx.state, ctx.call) {
            (Icon::Forum, tr("Hide chat"))
        } else if chat {
            (Icon::Volume, tr("Show voice channel"))
        } else {
            (Icon::Forum, tr("Open chat"))
        };
        buttons.push(
            container(
                ctx.look
                    .face_button(
                        ctx.look.glyph(
                            icon,
                            GLYPH,
                            if chat {
                                theme.channel_white
                            } else {
                                theme.secondary
                            },
                        ),
                        BUTTON,
                        label,
                        Message::Side(crate::sidebar::Event::VoiceChat(!chat)),
                    )
                    .below(),
            )
            .id(iced::widget::Id::new(VOICE_CHAT_TOGGLE))
            .into(),
        );
    }
    if header.can_call {
        let label = if header.call_going {
            tr("Join Voice Call")
        } else {
            tr("Start Voice Call")
        };
        let call = |video| {
            header
                .can_join
                .then(|| Message::Call(crate::call::Event::Start(video)))
        };
        buttons.push(header_icon_button(
            ctx,
            Icon::Phone,
            label,
            call(false),
            false,
        ));
        let video = match (header.call_going, header.call_video) {
            (true, false) => None,
            (true, true) => Some(tr("Join Video Call")),
            (false, _) => Some(tr("Start Video Call")),
        };
        if let Some(label) = video {
            buttons.push(header_icon_button(
                ctx,
                Icon::Video,
                label,
                call(true),
                false,
            ));
        }
    }
    let mut push = |icon, label, message: Message, lit| {
        buttons.push(header_icon_button(ctx, icon, label, message, lit));
    };
    if header.can_threads {
        let open = ctx.state.thread_list().is_some();
        push(
            Icon::Thread,
            tr("Threads"),
            Message::Popover(crate::header_popovers::Event::Threads),
            open,
        );
    }
    if header.can_notify {
        if header.muted {
            push(
                Icon::BellOff,
                tr("Notification settings, muted"),
                Message::Bell,
                false,
            );
        } else {
            push(
                Icon::Bell,
                tr("Notification settings"),
                Message::Bell,
                false,
            );
        }
    }
    if header.can_pin {
        push(
            Icon::Pin,
            tr("Pinned messages"),
            Message::Popover(crate::header_popovers::Event::Pins),
            false,
        );
    }
    if let Some(one_to_one) = header.add_people {
        let label = if one_to_one {
            tr("Add friends to DM")
        } else {
            tr("Add friends to the group")
        };
        push(
            Icon::UserPlus,
            label,
            Message::Popover(crate::header_popovers::Event::AddPeople),
            false,
        );
    }
    let mut push = |icon, label, message, lit| {
        buttons.push(header_icon_button(ctx, icon, label, message, lit));
    };
    if header.members_available && !header.direct {
        push(
            Icon::Users,
            members,
            Message::Members(crate::members::Event::Toggle),
            shown,
        );
    }
    // A thread's, after its member list, as in Discord's toolbar.
    if header.thread {
        push(
            Icon::Ellipsis,
            tr("More"),
            Message::Popover(crate::header_popovers::Event::ThreadMore),
            false,
        );
    }
    if header.profile_available {
        let open = ctx.state.profile_panel;
        let label = if open {
            tr("Hide profile")
        } else {
            tr("Show profile")
        };
        push(
            Icon::User,
            label,
            Message::Profile(crate::profile::Event::TogglePanel),
            open,
        );
    }
    if header.members_available && header.direct {
        buttons.push(members_toggle(ctx, members, shown));
    }
    if let Some(placeholder) = &header.search {
        // Streamer mode keeps who a DM is with out of the search box too.
        let placeholder =
            if header.direct && ctx.privacy.covers(crate::privacy::Detail::DisplayNames) {
                "Search"
            } else {
                placeholder.as_str()
            };
        buttons.push(crate::search::header_search(
            ctx.searching,
            placeholder,
            ctx,
        ));
    }
    buttons.extend(bar_tools(ctx));
    if !header.members_available && !header.profile_available && !header.members.is_empty() {
        buttons.push(
            row![
                ctx.look.glyph(Icon::Users, 18, theme.muted),
                text(header.members.as_str())
                    .size(14.0)
                    .font(MEDIUM)
                    .color(theme.muted)
            ]
            .spacing(6)
            .align_y(Alignment::Center)
            .into(),
        );
    }
    // The buttons plugins put at the end of the header, after Yapfast's.
    #[cfg(feature = "plugins")]
    if let Some(overrides) = ctx.plugins_ui {
        let target = ctx
            .state
            .selected_room()
            .map_or("", |room| room.id.as_str());
        for (button, plugin) in &overrides.header {
            if let Some((plugin, input)) =
                crate::plugins_ui::chosen(overrides, *plugin, &button.action, target)
            {
                // With an icon, one of the header's own icon buttons, its
                // label and plugin in its tooltip; else its words, named on
                // hover, so a plugin's button can't pass for Yapfast's own.
                let icon = button
                    .icon
                    .as_deref()
                    .and_then(crate::plugin_tree::kit_icon);
                buttons.push(match icon {
                    Some(icon) => header_icon_button(
                        ctx,
                        icon,
                        if ctx.layout.plugin_credits {
                            format!(
                                "{} \u{b7} {}",
                                button.label,
                                crate::plugin_slots::credit_line(&plugin.name)
                            )
                        } else {
                            button.label.clone()
                        },
                        Some(Message::Plugin(input)),
                        false,
                    ),
                    None => {
                        let action = controls::action(
                            theme,
                            button.label.clone(),
                            controls::Kind::Ghost,
                            Some(Message::Plugin(input)),
                        )
                        .small();
                        match crate::plugin_slots::credit_tip(ctx, plugin) {
                            Some(credit) => iced::widget::tooltip(
                                action,
                                controls::tip(theme, credit),
                                iced::widget::tooltip::Position::Bottom,
                            )
                            .into(),
                            None => action.into(),
                        }
                    }
                });
            }
        }
    }
    buttons
}

/// A group DM's member list toggle: its icon and count.
fn members_toggle<'a>(
    ctx: crate::ctx::Ctx<'a>,
    label: &'static str,
    open: bool,
) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let ink = if open {
        theme.channel_white
    } else {
        theme.nav_read
    };
    let face = row![
        ctx.look.glyph(Icon::Users, GLYPH, ink),
        text(ctx.header.members.as_str())
            .size(14.0)
            .font(MEDIUM)
            .color(ink)
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    let face = button(
        container(face)
            .padding([0, 8])
            .height(BUTTON)
            .align_y(Alignment::Center),
    )
    .padding(0)
    .on_press(Message::Members(crate::members::Event::Toggle))
    .style(lit_style(None, theme.wash(0.1), 6.0));
    tooltip(face, controls::tip(theme, label), tooltip::Position::Bottom)
        .gap(6)
        .into()
}
