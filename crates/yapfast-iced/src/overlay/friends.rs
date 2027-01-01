//! The friends' widget, as Discord's overlay has it: the account's own
//! status, to change with a click, then the friends who are around, those in
//! a game first, the DMs, or the voice channels with people in them.

use iced::{
    Alignment, Element, Length, Padding, Point, Rectangle, Size,
    widget::{Space, button, column, container, row, stack, text},
};
use yapfast_core::{
    chat::{Activity, ActivityKind, Friend, Presence},
    i18n::tr,
};

use super::{Event, SEARCH, widgets};
use crate::{
    app::{App, Message},
    controls,
    elide::elide,
    fonts::{MEDIUM, SEMIBOLD},
    layout::AnimationKind,
    looks::Status,
    people::StatusInk,
    pictures::{Face, Icon, Mark},
    privacy::Detail,
    style::faded,
    theme::rgb,
    widgets::Pic,
};

/// The banner's height, and the most friends listed: past those there's the
/// search.
const BANNER: f32 = 104.0;
const LISTED: usize = 100;
/// A friend's picture, and their game's.
const FACE: f32 = 32.0;
const GAME: f32 = 28.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Friends,
    Messages,
    Voice,
}

fn send(event: Event) -> Message {
    Message::Overlay(event)
}

/// What a friend plays, if they do.
fn playing(friend: &Friend) -> Option<&Activity> {
    let mut activities = friend.activities.iter();
    activities.find(|activity| activity.kind == ActivityKind::Playing)
}

/// The friends listed: those in a game, the others around, and, only for a
/// search, those who aren't.
fn listed(app: &App) -> [Vec<&Friend>; 3] {
    let state = app.client.state();
    let query = app.overlay.filter.trim().to_lowercase();
    let mut groups: [Vec<&Friend>; 3] = Default::default();
    let found = state.friends.iter().filter(|friend| {
        let name = app.layout.display_name(state, &friend.id, &friend.name);
        query.is_empty()
            || name.to_lowercase().contains(&query)
            || friend.name.to_lowercase().contains(&query)
    });
    for friend in found {
        let group = match crate::friends::around(friend) {
            true if playing(friend).is_some() => 0,
            true => 1,
            false if query.is_empty() => continue,
            false => 2,
        };
        groups[group].push(friend);
    }
    let mut left = LISTED;
    for group in &mut groups {
        group.truncate(left);
        left -= group.len();
    }
    groups
}

fn banner(app: &App) -> Option<&str> {
    let state = app.client.state();
    let profile = state.account_profile.as_deref()?;
    state.cosmetics.background(profile.banner.as_deref())
}

/// The banner's moving version, while it plays: only with the overlay open, as
/// pinned over a game it would have the overlay drawn for each frame.
fn moving_banner(app: &App) -> Option<String> {
    let plays = app.overlay.open && app.ctx().plays_kind(AnimationKind::Other);
    banner(app)
        .filter(|_| plays)
        .and_then(yapfast_core::chat::moving_banner)
}

/// The pictures it shows, by address.
pub fn wanted(app: &App) -> Vec<String> {
    let mut urls = Vec::new();
    if !app.layout.overlay.left(super::Part::Friends).shown {
        return urls;
    }
    urls.extend(app.account.avatar.clone());
    urls.extend(banner(app).map(str::to_owned));
    urls.extend(moving_banner(app));
    for friend in listed(app).into_iter().flatten() {
        urls.extend(friend.avatar.clone());
        let game = playing(friend).and_then(|game| game.large_image.as_deref());
        urls.extend(game.map(str::to_owned));
    }
    urls
}

pub fn view(app: &App, size: Size) -> Element<'_, Message> {
    let theme = &app.theme;
    let line = || controls::separator(theme);
    let mut filled = column![own(app, size.width)];
    if app.overlay.statuses {
        filled = filled.push(statuses(app));
    }
    filled = filled.push(line()).push(tabs(app)).push(line());
    filled
        .push(match app.overlay.tab {
            Tab::Friends => friends(app),
            Tab::Messages => widgets::conversations(app),
            Tab::Voice => widgets::channels(app),
        })
        .into()
}

/// The account: its picture and name, and what it's up to, over its banner.
fn own(app: &App, width: f32) -> Element<'_, Message> {
    let theme = &app.theme;
    let ctx = app.ctx();
    let account = &app.account;
    let room = Size::new(width, BANNER);
    let still = banner(app)
        .and_then(|url| ctx.picture(url, width.round().max(1.0) as u32, BANNER as u32, true));
    let moving =
        moving_banner(app).and_then(|url| ctx.moving(&url, room, Rectangle::with_size(room), true));
    let picture: Option<Element<'_, Message>> = match (moving, still) {
        (Some(moving), still) => Some(moving.still(still).into()),
        (None, still) => still.map(|still| Pic::new(still, room).into()),
    };
    let dot = account
        .presence
        .map(|presence| (presence, rgb(theme.panel), Point::new(26.0, 26.0)));
    let face = ctx.face(Face::new(account.avatar.as_deref(), &account.name, 40.0).dot(dot));
    let name = ctx.cover(
        Detail::DisplayNames,
        elide(account.name.as_str())
            .size(15)
            .font(SEMIBOLD)
            .color(theme.text),
    );
    let doing: Element<'_, Message> = if account.status.is_empty() {
        let presence = account.presence.unwrap_or(Presence::Offline);
        text(crate::friends::presence_word(presence))
            .size(12)
            .color(theme.secondary)
            .into()
    } else {
        ctx.status_line(
            &account.status,
            StatusInk {
                ink: theme.secondary,
                ..StatusInk::under_name(theme, 1.0)
            },
        )
    };
    let words = column![name, ctx.cover(Detail::Statuses, doing)]
        .spacing(2)
        .width(Length::Fill);
    let mut who = row![face, words].spacing(10).align_y(Alignment::Center);
    if account.linked {
        let icon = if app.overlay.statuses {
            Icon::ChevronUp
        } else {
            Icon::ChevronDown
        };
        who = who.push(app.look().glyph(icon, 16, theme.secondary));
    }
    let who = container(who).padding([10, 12]).width(Length::Fill);
    let face: Element<'_, Message> = match picture {
        Some(picture) => {
            // The banner goes into the panel under the name.
            let (clear, ground) = (faded(theme.panel, 0.0), theme.panel);
            let shade = iced::gradient::Linear::new(iced::Radians(std::f32::consts::PI))
                .add_stop(0.2, clear)
                .add_stop(0.85, ground);
            stack![
                picture,
                container(Space::new())
                    .width(Length::Fill)
                    .height(BANNER)
                    .style(move |_| container::Style {
                        background: Some(iced::Background::Gradient(shade.into())),
                        ..Default::default()
                    }),
                container(who).height(BANNER).align_y(Alignment::End),
            ]
            .into()
        }
        None => who.into(),
    };
    button(face)
        .padding(0)
        .width(Length::Fill)
        .on_press_maybe(account.linked.then(|| send(Event::Statuses)))
        .style(controls::lit_style(None, theme.wash(0.04), 0.0))
        .into()
}

/// The statuses to choose from.
fn statuses(app: &App) -> Element<'_, Message> {
    let theme = &app.theme;
    let current = app.client.state().discord_presence.unwrap_or_default();
    let mut list = column![].padding(Padding::from([0, 6]).bottom(6));
    for (status, name, _) in crate::status::STATUSES {
        let mut line = row![].spacing(10).align_y(Alignment::Center);
        let dot = Mark::Dot(status.indicator(), rgb(theme.panel));
        if let Some(dot) = app.ctx().mark(dot) {
            line = line.push(Pic::square(dot, 16.0));
        }
        line = line.push(
            text(tr(name))
                .size(14)
                .font(MEDIUM)
                .color(theme.text)
                .width(Length::Fill),
        );
        if status == current {
            line = line.push(app.look().glyph(Icon::Check, 16, theme.accent));
        }
        list = list.push(
            button(line)
                .padding([7, 8])
                .width(Length::Fill)
                .on_press(send(Event::Status(status)))
                .style(controls::lit_style(None, theme.hover, 6.0)),
        );
    }
    list.into()
}

fn tabs(app: &App) -> Element<'_, Message> {
    let theme = &app.theme;
    let mut tabs = row![].spacing(4).padding(8);
    for (tab, name) in [
        (Tab::Friends, tr("Friends")),
        (Tab::Messages, tr("Messages")),
        (Tab::Voice, tr("Voice")),
    ] {
        let on = app.overlay.tab == tab;
        let ink = if on { theme.text } else { theme.muted };
        let name = text(name).size(13).font(SEMIBOLD).color(ink);
        tabs = tabs.push(
            button(container(name).center(Length::Fill))
                .padding(0)
                .width(Length::Fill)
                .height(30)
                .on_press(send(Event::Tab(tab)))
                .style(controls::lit_style(
                    on.then_some(theme.active),
                    theme.hover,
                    6.0,
                )),
        );
    }
    tabs.into()
}

fn friends(app: &App) -> Element<'_, Message> {
    let theme = &app.theme;
    let search = controls::field(
        theme,
        SEARCH,
        tr("Search friends"),
        &app.overlay.filter,
        false,
        true,
    )
    .size(14)
    .on_input(|text| send(Event::Filter(text)));
    let mut list = column![].spacing(2).width(Length::Fill).padding(8);
    let mut any = false;
    let names = [tr("In a game"), tr("Online"), tr("Offline")];
    for (name, group) in names.into_iter().zip(listed(app)) {
        if group.is_empty() {
            continue;
        }
        any = true;
        list = list.push(
            container(
                text(format!("{name} \u{2014} {}", group.len()))
                    .size(12)
                    .font(SEMIBOLD)
                    .color(theme.muted),
            )
            .padding(Padding::from([4, 6]).top(8)),
        );
        for friend in group {
            list = list.push(friend_row(app, friend));
        }
    }
    let found = if any {
        crate::widgets::scroll_view(list)
            .height(Length::Fill)
            .into()
    } else if app.overlay.filter.trim().is_empty() {
        widgets::note(theme, tr("No friends are online."))
    } else {
        widgets::note(theme, tr("No friends found."))
    };
    column![
        container(search).padding(Padding::from([8, 8]).bottom(0)),
        found
    ]
    .into()
}

/// A friend: what they're up to, for how long, and their game's picture. A
/// click writes to them.
fn friend_row<'a>(app: &'a App, friend: &'a Friend) -> Element<'a, Message> {
    let theme = &app.theme;
    let ctx = app.ctx();
    let game = playing(friend);
    let presence = friend.presence.unwrap_or(Presence::Offline);
    let around = presence != Presence::Offline;
    let opacity = if around { 1.0 } else { 0.5 };
    let shown = app
        .layout
        .display_name(app.client.state(), &friend.id, &friend.name);
    let face = Face::new(friend.avatar.as_deref(), &friend.name, FACE)
        .opacity(opacity)
        .dot(Some((
            presence,
            rgb(theme.panel),
            Point::new(FACE - 12.0, FACE - 12.0),
        )));
    let name = ctx.cover(
        Detail::DisplayNames,
        elide(shown)
            .size(14)
            .font(MEDIUM)
            .color(faded(theme.text, opacity)),
    );
    let status = Status::of(friend.activity.as_deref());
    let mut under = row![].spacing(6).align_y(Alignment::Center);
    under = if status.is_empty() {
        under.push(
            text(crate::friends::presence_word(presence))
                .size(12)
                .color(faded(theme.muted, opacity)),
        )
    } else {
        under.push(ctx.status_line(status, StatusInk::under_name(theme, opacity)))
    };
    // How long they've played, by the clock as the overlay was last drawn.
    if let Some(start) = game.and_then(|game| game.start) {
        let now = chrono::Utc::now().timestamp_millis().max(0) as u64;
        let played = crate::active_now::since(now.saturating_sub(start) / 1000);
        under = under.push(
            text(format!("\u{2022} {played}"))
                .size(12)
                .color(theme.muted),
        );
    }
    let words = column![name, ctx.cover(Detail::Statuses, under)]
        .spacing(1)
        .width(Length::Fill);
    let mut line = row![ctx.face(face), words]
        .spacing(10)
        .align_y(Alignment::Center);
    if app.client.state().can_message(&friend.id) {
        line = line.push(app.look().glyph(Icon::Send, 16, theme.muted));
    }
    if let Some(url) = game.and_then(|game| game.large_image.as_deref())
        && let Some(picture) = ctx.picture(url, GAME as u32, GAME as u32, true)
    {
        line = line.push(ctx.cover(Detail::Statuses, Pic::square(picture, GAME).radius(6.0)));
    }
    button(line)
        .padding([5, 6])
        .width(Length::Fill)
        .on_press(send(Event::Write(friend.id.clone())))
        .style(controls::lit_style(None, theme.hover, 6.0))
        .into()
}
