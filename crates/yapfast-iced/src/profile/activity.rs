//! One of someone's activities on their profile, as Discord's client lays
//! its card out: a heading, the picture with the small one at its corner,
//! the title and up to two lines, then small lines with an icon (the
//! party, an episode, how long it's run) or a song's bar.

use iced::{
    Alignment, Color, Element, Length, Point, Rectangle, Size,
    widget::{Space, button, column, container, row, stack, text},
};

use super::look::{ActivityLook, Inks, clock, timer};
use crate::{
    app::Message,
    controls::{Kind, action, ink_style},
    elide::elide,
    fonts::{MEDIUM, SEMIBOLD},
    looks::Status,
    people::StatusInk,
    pictures::Icon,
    style::rounded,
    widgets::Pic,
};
use yapfast_core::i18n::tr;

/// The picture and the small one at its corner: 60 and 24 on a card, 100
/// and 32 on the full profile, as Discord's `size-60` and `size-100`.
/// Whether the theme dresses activity cards (its content follows the
/// theme): its accent fills a song's bar and its card shape rounds the art.
fn activity_themed(ctx: crate::ctx::Ctx<'_>) -> bool {
    ctx.themes
        .content(
            &ctx.look.theme.id,
            ctx.layout.theme_content.contains(&ctx.look.theme.id),
        )
        .is_some_and(|c| c.activity == yapfast_core::themes::content::Follow::Theme)
}

fn sizes(big: bool) -> (f32, f32) {
    if big { (100.0, 32.0) } else { (60.0, 24.0) }
}

/// Now, in Unix seconds, as the activities' times count.
fn now_seconds() -> u64 {
    yapfast_core::clock::now_ms() / 1000
}

/// A song's bar: its `track` across `bounds`, `share` of it filled with
/// `ink`, both round at their ends.
fn progress(
    renderer: &mut crate::widgets::Renderer,
    bounds: Rectangle,
    share: f32,
    track: Color,
    ink: Color,
) {
    use iced::advanced::{Renderer as _, renderer::Quad};
    let round = crate::style::round(bounds.height / 2.0);
    renderer.fill_quad(
        Quad {
            bounds,
            border: round,
            ..Default::default()
        },
        track,
    );
    let width = bounds.width * share.clamp(0.0, 1.0);
    if width > 0.0 {
        renderer.fill_quad(
            Quad {
                bounds: Rectangle { width, ..bounds },
                border: round,
                ..Default::default()
            },
            ink,
        );
    }
}

/// An activity's card; its times move as the clock does. `big` is the
/// full profile's, with the larger picture; `bot` leaves the picture out,
/// as Discord does on a bot's card.
pub fn activity_card_view<'a>(
    ctx: crate::ctx::Ctx<'a>,
    activity: &'a ActivityLook,
    inks: &Inks,
    menu: Option<bool>,
    big: bool,
    bot: bool,
) -> Element<'a, Message> {
    card_view(ctx, activity, inks, menu, big, bot)
}

/// The account menu uses the same card as a profile, without its menu:
/// the time runs in green beside the kind's icon there too.
pub fn account_activity_view<'a>(
    ctx: crate::ctx::Ctx<'a>,
    activity: &'a ActivityLook,
    inks: &Inks,
) -> Element<'a, Message> {
    card_view(ctx, activity, inks, None, false, false)
}

fn card_view<'a>(
    ctx: crate::ctx::Ctx<'a>,
    activity: &'a ActivityLook,
    inks: &Inks,
    menu: Option<bool>,
    big: bool,
    bot: bool,
) -> Element<'a, Message> {
    // The heading ends with "…" short of the more button, never under it.
    let mut head = row![
        container(
            elide(activity.heading.as_str())
                .size(12)
                .font(MEDIUM)
                .color(inks.ink)
        )
        .width(Length::Fill)
    ]
    .spacing(4)
    .height(16)
    .align_y(Alignment::Center);
    // Discord's more menu, on anyone's card but a bot's; on one's own
    // game it offers its privacy too.
    if let Some(own) = menu {
        let face = ctx.look.glyph(Icon::Ellipsis, 14, inks.ink2);
        head = head.push(ctx.look.face_button(
            face,
            20.0,
            tr("More"),
            Message::Profile(super::Event::ActivityMenu(own && activity.game)),
        ));
    }
    let mut card = column![head].spacing(8);
    let mut body = row![]
        .spacing(if big { 12 } else { 8 })
        .align_y(Alignment::Center);
    if !bot {
        body = body.push(activity_art(
            ctx,
            activity.large.as_deref(),
            activity.small.as_deref(),
            inks,
            big,
        ));
    }
    let mut lines = column![].spacing(4).width(Length::Fill);
    let title: Element<'a, Message> = match &activity.link {
        // A song's title opens its page, as in Discord.
        Some(link) => button(
            elide(activity.name.as_str())
                .size(14)
                .font(SEMIBOLD)
                .color(inks.ink),
        )
        .padding(0)
        .on_press(Message::Link(link.clone(), Point::ORIGIN))
        .style(ink_style(inks.ink, ctx.look.theme.link))
        .into(),
        None => {
            let status = Status {
                words: activity.name.clone(),
                emoji: activity.name_emoji.clone(),
                ..Status::default()
            };
            ctx.status_line(status, StatusInk::words(14.0, SEMIBOLD, inks.ink))
        }
    };
    lines = lines.push(title);
    for line in &activity.lines {
        lines = lines.push(elide(line.as_str()).size(12).color(inks.ink2));
    }
    // The small lines, each with its icon: the party, the episode, then
    // how long it's run in the online green.
    let green = ctx.look.theme.live;
    let small =
        |icon: Icon, color: Color| ctx.look.icons.coloured(icon, 12, crate::theme::rgb(color));
    let mut chips = row![].spacing(8).align_y(Alignment::Center);
    let mut any = false;
    for (icon, words) in [
        (Icon::Users, &activity.party),
        (Icon::Tv, &activity.episode),
    ] {
        if let Some(words) = words {
            any = true;
            chips = chips.push(
                row![
                    Pic::square(small(icon, inks.ink2), 12.0),
                    elide(words.as_str()).size(12).color(inks.ink2)
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            );
        }
    }
    // Its times move by themselves, each second: no message, no view.
    let second = std::time::Duration::from_secs(1);
    if let Some(since) = activity.since {
        any = true;
        let until = activity.until;
        let icon = Icon::activity(activity.icon).unwrap_or(Icon::Gamepad);
        chips = chips.push(
            row![
                Pic::square(small(icon, green), 12.0),
                crate::widgets::live_text(second, move || {
                    let now = until.map_or(now_seconds(), |until| now_seconds().min(until));
                    timer(now.saturating_sub(since))
                })
                .size(12)
                .color(green),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        );
    }
    if any {
        lines = lines.push(chips);
    }
    // A song or show with its start and end shows how far it's got on a
    // bar, with how long it is either side.
    if let Some((start, end)) = activity.bar {
        let length = end - start;
        let played = move || now_seconds().saturating_sub(start).min(length);
        let track = Color {
            a: if inks.themed { 0.2 } else { 0.12 },
            ..inks.ink
        };
        let ink = if activity_themed(ctx) {
            ctx.look.theme.accent
        } else {
            inks.ink
        };
        let filled = crate::widgets::gauge(second, move |renderer, bounds| {
            let share = played() as f32 / length.max(1) as f32;
            progress(renderer, bounds, share, track, ink);
        })
        .height(2);
        lines = lines.push(
            row![
                crate::widgets::live_text(second, move || clock(played()))
                    .size(12)
                    .font(iced::Font::MONOSPACE)
                    .color(inks.ink2),
                filled,
                text(clock(length))
                    .size(12)
                    .font(iced::Font::MONOSPACE)
                    .color(inks.ink2),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        );
    }
    body = body.push(lines);
    card = card.push(body);
    if let Some(url) = &activity.url
        && menu != Some(true)
    {
        card = card.push(
            action(
                ctx.look.theme,
                tr("Watch"),
                Kind::Plain,
                Some(Message::Link(url.clone(), Point::ORIGIN)),
            )
            .small(),
        );
    }
    // Spotify's card: Play on Spotify and Listen Along, as Discord's
    // popout has them (a wide Play with Spotify's mark and an icon button)
    // and its full profile (two buttons in words).
    if let Some(user) = &activity.spotify_sync
        && menu != Some(true)
    {
        card = card.push(spotify_buttons(ctx, activity, user, inks, big));
    }
    // Its Rich Presence buttons, each opening its address once asked.
    for (label, press) in &activity.buttons {
        card = card.push(
            action(
                ctx.look.theme,
                label.as_str(),
                Kind::Plain,
                Some(Message::Profile(super::Event::ActivityButton(
                    press.clone(),
                ))),
            )
            .small(),
        );
    }
    card.into()
}

/// What Discord's card knows to draw its Spotify buttons (`useSpotifyData`,
/// module 286617), for someone else's song.
pub(crate) struct SpotifyData {
    /// This account has Spotify linked.
    linked: bool,
    /// Linked, but no active device and no way to start one: "Spotify is
    /// not detected".
    pub(crate) not_playable: bool,
    /// This account plays their song already.
    pub(crate) same_track: bool,
    /// Following them, or in their party already.
    pub(crate) syncing: bool,
    /// Following them is on its way (the button's loading).
    loading: bool,
}

impl SpotifyData {
    pub(crate) fn of(ctx: &crate::ctx::Ctx<'_>, activity: &ActivityLook, user: &str) -> Self {
        use yapfast_core::chat::ListenAlongStatus;
        let state = ctx.state;
        let player = &state.spotify_player;
        let own = state
            .discord_activities
            .iter()
            .find(|activity| activity.spotify());
        // The song playing here, else the one this account shares.
        let current = player
            .track
            .as_deref()
            .or_else(|| own.and_then(|own| own.sync_id.as_deref()));
        let theirs = activity.spotify_track.as_deref();
        let party = activity.spotify_party.as_deref();
        let in_party = party.is_some() && own.and_then(|own| own.party_id.as_deref()) == party;
        Self {
            linked: player.linked,
            not_playable: player.linked && !player.device,
            same_track: current.is_some() && current == theirs,
            syncing: matches!(&state.listen_along, ListenAlongStatus::Following { host, .. } if host == user)
                || in_party,
            loading: matches!(&state.listen_along, ListenAlongStatus::Starting { host } if host == user),
        }
    }
}

/// Discord's "is not detected" for Spotify.
const NOT_DETECTED: &str = "Spotify is not detected";

/// Play on Spotify and Listen Along on someone's Spotify card, as Discord's
/// (the hooks of module 353411, tooltips 341335): always shown, faint and
/// unclickable with Discord's reason when they can't be used. Play is faint
/// when Spotify is not detected or this account plays their song already;
/// Listen Along when Spotify is not detected or this account follows them
/// or is in their party already.
fn spotify_buttons<'a>(
    ctx: crate::ctx::Ctx<'a>,
    activity: &'a ActivityLook,
    user: &'a str,
    inks: &Inks,
    big: bool,
) -> Element<'a, Message> {
    use iced::widget::tooltip;
    let theme = ctx.look.theme;
    let data = SpotifyData::of(&ctx, activity, user);
    let play_why = if data.same_track {
        Some("You're already playing this.")
    } else if data.not_playable {
        Some(NOT_DETECTED)
    } else {
        None
    };
    let along_why = if data.syncing {
        Some("You're already along for this ride.".to_owned())
    } else if data.not_playable {
        Some(NOT_DETECTED.to_owned())
    } else {
        None
    };
    let name = ctx
        .state
        .spotify_activity_of(user)
        .map_or_else(|| user.to_owned(), |(_, member)| member.name);
    let along_tip = along_why
        .clone()
        .unwrap_or_else(|| format!("Listen along with {name}"));
    // Without Spotify linked Discord offers to connect it, which Yapfast
    // has no page for.
    let play = (play_why.is_none() && data.linked)
        .then(|| Message::Profile(super::Event::PlayOnSpotify(user.to_owned())));
    let along = (along_why.is_none() && !data.loading)
        .then(|| Message::Profile(super::Event::ListenAlong(user.to_owned())));
    let play_label = if data.linked {
        "Play on Spotify"
    } else {
        "Connect Spotify"
    };
    let tipped = |button: Element<'a, Message>, why: Option<String>| -> Element<'a, Message> {
        match why {
            Some(why) => tooltip(
                button,
                crate::controls::tip(theme, why),
                tooltip::Position::Top,
            )
            .gap(4)
            .into(),
            None => button,
        }
    };
    if big {
        return row![
            tipped(
                action(theme, "Listen Along", Kind::Plain, along)
                    .small()
                    .faint(theme)
                    .into(),
                Some(along_tip),
            ),
            tipped(
                action(theme, play_label, Kind::Plain, play)
                    .small()
                    .faint(theme)
                    .into(),
                play_why.map(str::to_owned),
            ),
        ]
        .spacing(crate::form::TIGHT)
        .into();
    }
    // The faint button draws its mark at half strength too.
    let half = |color: Color| Color {
        a: color.a * 0.5,
        ..color
    };
    let mark = ctx
        .look
        .icon(Icon::Spotify, 16, crate::theme::rgb(inks.ink));
    let along_faint = along.is_none() && !data.loading;
    row![
        tipped(
            action(theme, play_label, Kind::Plain, play)
                .icon(mark)
                .small()
                .wide(28.0)
                .faint(theme)
                .into(),
            play_why.map(str::to_owned),
        ),
        ctx.look
            .icon_button(Icon::UserPlay, along_tip, along)
            .ink(if along_faint {
                half(inks.ink)
            } else {
                inks.ink
            })
            .fill(if along_faint {
                half(theme.button_default)
            } else {
                theme.button_default
            }),
    ]
    .spacing(crate::form::TIGHT)
    .align_y(Alignment::Center)
    .into()
}

/// The picture, or a plain square when there's none, with the small one
/// on a ring of the card's ground at its lower corner, overhanging it by
/// 4 px as Discord's does.
fn activity_art<'a>(
    ctx: crate::ctx::Ctx<'a>,
    large: Option<&str>,
    small: Option<&str>,
    inks: &Inks,
    big: bool,
) -> Element<'a, Message> {
    let (side, small_side) = sizes(big);
    let ring = small_side + 4.0;
    let ring_at = side + 4.0 - ring;
    // The square under the picture, and all there is without one: the
    // field's shade, which stands apart from the card's tile.
    let under = inks.field;
    let themed = activity_themed(ctx);
    let radius = if themed {
        ctx.look.theme.surface_radius("card", 8.0)
    } else {
        8.0
    };
    let border = if themed {
        ctx.look
            .theme
            .surface_border("card", 8.0, 0.0, Color::TRANSPARENT)
    } else {
        crate::style::round(radius)
    };
    let mut pictures = stack![
        container(Space::new())
            .width(side)
            .height(side)
            .style(move |_| iced::widget::container::Style {
                background: Some(under.into()),
                border,
                ..Default::default()
            })
    ];
    let size = Size::new(side, side);
    let at = Rectangle::with_size(size);
    if let Some(picture) = large.and_then(|url| art_picture(ctx, url, size, at, radius)) {
        pictures = pictures.push(picture);
    }
    let mut outer = side;
    if let Some(small) = small {
        outer = ring_at + ring;
        let ground = inks.ground;
        pictures = pictures.push(crate::controls::placed(
            container(Space::new())
                .width(ring)
                .height(ring)
                .style(move |_| rounded(ground, ring / 2.0)),
            ring_at,
            ring_at,
        ));
        let inset = ring_at + 2.0;
        let at = Rectangle::new(Point::new(inset, inset), Size::new(small_side, small_side));
        if let Some(picture) =
            art_picture(ctx, small, Size::new(outer, outer), at, small_side / 2.0)
        {
            pictures = pictures.push(picture);
        }
    }
    container(pictures).width(outer).height(outer).into()
}

/// One of the card's pictures, drawn at `at` within `size`: playing when it
/// moves, its still showing until the first frame.
fn art_picture<'a>(
    ctx: crate::ctx::Ctx<'a>,
    url: &str,
    size: Size,
    at: Rectangle,
    radius: f32,
) -> Option<Element<'a, Message>> {
    let still = ctx.picture(url, at.width as u32, at.height as u32, true);
    if let Some(moving) = ctx.moving(url, size, at, true) {
        return Some(moving.radius(radius).still(still).into());
    }
    Some(Pic::new(still?, size).at(at).radius(radius).into())
}

/// The voice channel someone is in, as Discord's voice card shows it on
/// their profile: "In voice", the channel and its server, up to four of
/// the faces there, and Join, or Open once this account is in it ("Join
/// Voice" and "Open Voice" on the popout, as there), with no button for a
/// channel this account may not join. None when they're in no voice
/// channel this account can see.
pub fn voice_card<'a>(
    ctx: crate::ctx::Ctx<'a>,
    person: &str,
    inks: &Inks,
    popout: bool,
) -> Option<Element<'a, Message>> {
    let state = ctx.state;
    let (room, channel, server) = crate::people::voice_spot(state, person)?;
    let listed = state.rooms.iter().find(|listed| listed.id == room);
    let people: Vec<&yapfast_core::chat::VoicePerson> = listed
        .map(|listed| listed.people.iter().collect())
        .unwrap_or_default();
    let mut faces = row![].spacing(2);
    for face in people.iter().take(4) {
        faces = faces.push(ctx.avatar(face.avatar.as_deref(), &face.name, 24.0, 12.0, 1.0));
    }
    let here = state.voice.room.as_deref() == Some(room);
    let (label, press) = if here {
        (
            if popout { tr("Open Voice") } else { tr("Open") },
            Message::Side(crate::sidebar::Event::Open(room.to_owned())),
        )
    } else {
        (
            if popout { tr("Join Voice") } else { tr("Join") },
            Message::Call(crate::call::Event::Join(room.to_owned())),
        )
    };
    let may_join = !listed.is_some_and(|listed| listed.join_locked);
    let words = column![
        row![
            ctx.look.glyph(Icon::Speaker, 12, inks.ink),
            elide(channel.to_owned())
                .size(12)
                .font(SEMIBOLD)
                .color(inks.ink)
        ]
        .spacing(4)
        .align_y(Alignment::Center),
        elide(format!("in {server}")).size(12).color(inks.ink2),
    ]
    .spacing(4)
    .width(Length::Fill);
    let mut card = column![
        elide(tr("In voice")).size(12).font(MEDIUM).color(inks.ink),
        row![faces, words].spacing(12).align_y(Alignment::Center),
    ]
    .spacing(8);
    if may_join {
        card = card.push(action(ctx.look.theme, label, Kind::Plain, Some(press)).small());
    }
    Some(card.into())
}
