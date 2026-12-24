//! A profile's card, drawn in each of its places: the banner with the
//! avatar over its edge and the status in a bubble beside it, the name in
//! its style, the username, pronouns and server tag; the full profile's
//! actions; the badges, activities, the mutual line, the bio, the dates,
//! the roles, connections and note; and the card's own message box and
//! buttons over the banner.

use std::sync::Arc;

use iced::{
    Alignment, Border, Color, Element, Length, Padding, Point, Rectangle, Size,
    advanced::graphics::text::font_system,
    widget::{Space, button, column, container, mouse_area, row, stack, text, text_input, tooltip},
};
use yapfast_core::chat::{self, Presence};

use super::{
    Event, MESSAGE_FIELD, Mode, NOTE_FIELD, Shown, StyledName, WIDTH, frame_style,
    look::{Inks, Offer, Tab},
};
use crate::{
    app::Message,
    controls::{self, Kind, action, lit_style, placed},
    fonts::{BOLD, MEDIUM, REGULAR, SEMIBOLD},
    looks::{self, Chip},
    markdown, paint,
    pictures::{Icon, Mark},
    style::{corners, faded, hex, rounded},
    theme::rgb,
    widgets::{Above, Fold, Pic},
};
use yapfast_core::i18n::{self, tr};

/// The selection row the bio's pieces say they're in: none of the
/// timeline's.
const BIO_ROW: usize = usize::MAX - 2;

/// A badge's tooltip waits for the pointer to rest on it, as Discord's;
/// a levelled one's card is this wide, its picture this high, its edge
/// Discord's.
const BADGE_TIP_DELAY: std::time::Duration = std::time::Duration::from_millis(500);
const BADGE_TIP_WIDTH: f32 = 200.0;
const BADGE_TIP_PICTURE: f32 = 64.0;
const BADGE_TIP_EDGE: Color = Color {
    r: 0x97 as f32 / 255.0,
    g: 0x97 as f32 / 255.0,
    b: 0x9f as f32 / 255.0,
    a: 0x1f as f32 / 255.0,
};

/// A mode's banner, avatar and padding.
struct Metrics {
    banner: f32,
    avatar: f32,
    pad: f32,
    name: f32,
}

impl Mode {
    fn metrics(self) -> Metrics {
        match self {
            Mode::Card | Mode::Docked => Metrics {
                banner: 105.0,
                avatar: 80.0,
                pad: 16.0,
                name: 20.0,
            },
            Mode::Side => Metrics {
                banner: 152.0,
                avatar: 120.0,
                pad: 24.0,
                name: 22.0,
            },
        }
    }
}

/// A section's title on a card, as Discord writes it: small, bold, in the
/// card's ink.
fn title<'a>(words: &'a str, ink: Color) -> Element<'a, Message> {
    text(words).size(12).font(BOLD).color(ink).into()
}

/// A stock profile section is only its title and content. An installed
/// theme that names `card_section` gives it a frame and a 22 px title bar,
/// as the Slint theme's `SectionBox` did.
pub(crate) fn section_box<'a>(
    theme: &crate::theme::Theme,
    words: &'a str,
    content: Element<'a, Message>,
    ink: Color,
    stock_title: bool,
) -> Element<'a, Message> {
    if !theme.has_surface("card_section") {
        let mut section = column![].spacing(6);
        if stock_title {
            section = section.push(title(words, ink));
        }
        return section.push(content).into();
    }

    let words = theme.surface_words("card_section", words);
    let (bar, bar_ink) = theme
        .surface_bar("card_section")
        .map_or((Color::TRANSPARENT.into(), ink), |(bar, text)| {
            (bar, text.unwrap_or(ink))
        });
    let heading = container(
        text(words)
            .size(12)
            .font(BOLD)
            .color(bar_ink)
            .wrapping(text::Wrapping::None),
    )
    .padding([0, 8])
    .height(22)
    .align_y(Alignment::Center)
    .style(move |_| container::Style {
        background: Some(bar),
        ..Default::default()
    });
    let background = theme.surface_ground("card_section");
    let border = theme.surface_border("card_section", 0.0, 0.0, Color::TRANSPARENT);
    let shadow = theme.surface_shadow("card_section", iced::Shadow::default());
    container(column![heading, container(content).padding(8)].spacing(0))
        .style(move |_| container::Style {
            background,
            border,
            shadow,
            ..Default::default()
        })
        .into()
}

/// A thought's bubble over a profile's top: two dots, each `(x, y,
/// side)`, rising from the avatar to `content` at `at`, in the bubble's
/// inks. A stack is the size of its first child, which lays out the rest:
/// the whole top, so the second dot and the bubble have room.
pub(crate) fn thought<'a>(
    inks: &Inks,
    dots: [(f32, f32, f32); 2],
    at: Point,
    content: Element<'a, Message>,
) -> Element<'a, Message> {
    let (bubble, edge) = (inks.bubble, inks.bubble_edge);
    let dot = move |(x, y, side): (f32, f32, f32)| {
        placed(
            container(Space::new())
                .width(side)
                .height(side)
                .style(move |_| crate::style::outlined(bubble, edge, side / 2.0)),
            x,
            y,
        )
    };
    stack![
        Space::new().width(Length::Fill).height(Length::Fill),
        dot(dots[0]),
        dot(dots[1]),
        placed(content, at.x, at.y),
    ]
    .into()
}

/// A profile's card in `mode`; `pointed` plays its decoration.
/// `width` is the profile's across: the card's, the docked panel's
/// inside its inset, or the full profile's side column's, which grows
/// with the window.
pub(super) fn profile_body<'a>(
    ctx: crate::ctx::Ctx<'a>,
    shown: &'a Shown,
    mode: Mode,
    width: f32,
    pointed: bool,
) -> Element<'a, Message> {
    let look = &shown.look;
    let profile = look.profile();
    let inks = crate::profile::inks(ctx, look, mode);
    let metrics = mode.metrics();
    let theme = ctx.look.theme;
    let mut body = column![].spacing(12).padding([0.0, metrics.pad]);
    // Discord's panel beside a DM names a private profile in a bar above
    // the banner, and says why the rest is bare.
    let private = mode == Mode::Docked && profile.private && !look.own;
    // A plain name selects, to copy, as in Discord; a styled one is a
    // picture, which opens the full profile as the avatar does.
    let display_name = ctx
        .layout
        .display_name(ctx.state, &profile.id, &profile.name);
    let name = match (display_name == profile.name)
        .then(|| styled_name(ctx, shown, metrics.name))
        .flatten()
    {
        Some(name) if !mode.large() => mouse_area(name)
            .on_press(Message::Profile(Event::Enlarge(None, mode == Mode::Docked)))
            .interaction(iced::mouse::Interaction::Pointer)
            .into(),
        Some(name) => name,
        // A theme that cuts names cuts a plain one here, as Slint's card.
        None => {
            crate::theme_chrome::name_ransom(ctx, display_name, theme_size(ctx, metrics.name))
                .unwrap_or_else(|| {
                    // In the theme's names face and weight, as Slint's
                    // `Look.name-font` (Hurt's blackletter).
                    selectable(
                        ctx,
                        display_name,
                        metrics.name,
                        plain_name_font(ctx, shown),
                        inks.ink,
                    )
                })
        }
    };
    // Discord's card has the badges beside the username, up to six of
    // them (any number in the DM's panel); more go under the name, 2 px
    // below it, and the panel's own keep to their row below.
    let badges = ctx.state.cosmetics.badges;
    let beside = badges
        && !mode.large()
        && !profile.handle.is_empty()
        && !profile.badges.is_empty()
        && (mode == Mode::Docked || profile.badges.len() <= 6);
    let under =
        badges && mode == Mode::Card && !ctx.state.preview && !beside && !profile.badges.is_empty();
    // Streamer mode covers the name with the display names, or with the
    // usernames when the name is the username.
    let name = ctx.cover_name(&profile.name, Some(&profile.handle), name);
    let mut names = column![name].spacing(2);
    if let Some(line) = handle_line(ctx, shown, &inks, mode, beside) {
        names = names.push(line);
    }
    if under {
        names = names.push(badge_rows(ctx, shown));
    }
    body = body.push(names);
    if mode == Mode::Side && badges && !profile.badges.is_empty() {
        body = body.push(badge_rows(ctx, shown));
    }
    if mode.large()
        && let Some(actions) = profile_actions(ctx, shown, &inks)
    {
        body = body.push(actions);
    }
    if mode != Mode::Side && badges && !profile.badges.is_empty() && !beside && !under {
        body = body.push(badge_rows(ctx, shown));
    }
    // What a plugin adds to the open person's card: under their own
    // details, above its notes, as the `profile.badges` slot says.
    #[cfg(feature = "plugins")]
    if let Some(badges) = crate::plugin_slots::badges(
        ctx,
        &profile.id,
        &inks,
        badges && !profile.badges.is_empty(),
    ) {
        body = body.push(badges);
    }
    // Discord's card shows the first activity on its own tile, with the
    // edge of the next behind it when there are more; that edge opens the
    // full profile's Activity tab.
    if !mode.large()
        && let Some(first) = look.activities.first()
    {
        let menu = (mode == Mode::Card && !look.bot && !ctx.state.preview).then_some(look.own);
        let card =
            crate::profile::activity::activity_card_view(ctx, first, &inks, menu, false, look.bot);
        // The voice card is the last of Discord's cards: one more behind.
        let voice = crate::people::voice_spot(ctx.state, &profile.id).is_some();
        body = body.push(ctx.cover(
            crate::privacy::Detail::Statuses,
            activity_tiles(card, look.activities.len() > 1 || voice, &inks, mode),
        ));
    } else if !mode.large()
        && let Some(card) = crate::profile::activity::voice_card(ctx, &profile.id, &inks, true)
    {
        // With nothing else going on, the call they're in is the card.
        body = body.push(ctx.cover(
            crate::privacy::Detail::Statuses,
            activity_tiles(card, false, &inks, mode),
        ));
    }
    if !mode.large() && !look.own && (!profile.friends.is_empty() || !profile.servers.is_empty()) {
        body = body.push(ctx.cover(
            crate::privacy::Detail::Profiles,
            mutual_line(ctx, shown, &inks, mode),
        ));
    }
    if private {
        body = body.push(private_note(profile, &inks));
    }
    if let Some(bio) = &look.bio {
        body = body.push(ctx.cover(
            crate::privacy::Detail::Profiles,
            bio_view(ctx, bio, &inks, mode),
        ));
    }
    if mode.full() && (profile.created.is_some() || profile.joined.is_some()) {
        // The DM's panel writes the account's date as plain text in the
        // card's ink, 7 px under its title.
        let panel = mode == Mode::Docked;
        body = body.push(section_box(
            theme,
            tr("Member Since"),
            ctx.cover(
                crate::privacy::Detail::Profiles,
                member_since(ctx, shown, &inks, panel),
            ),
            inks.ink,
            true,
        ));
    }
    if mode.large() && !look.friends_since.is_empty() {
        body = body.push(
            column![
                title(tr("Friends Since"), inks.ink),
                ctx.cover(
                    crate::privacy::Detail::Profiles,
                    text(look.friends_since.as_str()).size(14).color(inks.ink2),
                ),
            ]
            .spacing(6),
        );
    }
    if !profile.roles.is_empty() {
        body = body.push(section_box(
            theme,
            tr("Roles"),
            ctx.cover(
                crate::privacy::Detail::Profiles,
                role_chips(ctx, shown, &inks),
            ),
            inks.ink,
            mode.full(),
        ));
    }
    // The floating card shows them too, once Appearance says so.
    if (mode.large() || (mode == Mode::Card && ctx.layout.prefs.card_connections))
        && !profile.connections.is_empty()
    {
        body = body.push(
            column![
                title(tr("Connections"), inks.ink),
                connection_rows(ctx, &profile.connections, &inks),
            ]
            .spacing(8),
        );
    }
    if mode.large() && look.note_editable {
        body = body.push(ctx.cover(crate::privacy::Detail::Profiles, note_editor(ctx, &inks)));
    }
    if !look.note.is_empty() {
        body = body.push(ctx.cover(
            crate::privacy::Detail::Profiles,
            text(look.note.as_str()).size(13).color(inks.ink3),
        ));
    }
    // The sections plugins add to a person's card and full profile
    // (`profile.section`), each a section as Member Since and Roles are,
    // after Yapfast's own.
    #[cfg(feature = "plugins")]
    {
        body = body.extend(crate::plugin_slots::profile_sections(
            ctx,
            &profile.id,
            &inks,
        ));
    }
    if mode == Mode::Card && look.own && !look.previewing {
        let pencil = ctx.look.icon(Icon::Pencil, 18, rgb(theme.on_accent));
        body = body.push(
            action(
                theme,
                tr("Edit Profile"),
                Kind::Primary,
                Some(Message::Profile(Event::EditProfile)),
            )
            .icon(pencil)
            .wide(36.0),
        );
    }
    if mode != Mode::Side && !look.message_hint.is_empty() {
        body = body.push(message_box(ctx, shown, &inks));
    }
    let inset_top = (!inks.themed && mode != Mode::Docked)
        .then(|| theme.surface_inset_top("card"))
        .flatten()
        .unwrap_or(0.0);
    let mut content = column![Space::new().height(inset_top)].padding(Padding {
        bottom: metrics.pad,
        ..Padding::ZERO
    });
    if private {
        content = content.push(private_bar(ctx, &inks));
    }
    let top = profile_top(ctx, shown, mode, width, pointed, &inks);
    let body: Element<'a, Message> = if mode == Mode::Side {
        crate::widgets::scroll_view(body.width(Length::Fill))
            .height(Length::Fill)
            .style(crate::style::scrollbar(theme))
            .into()
    } else {
        body.into()
    };
    let content = content.push(top).push(body);
    match mode {
        Mode::Card => {
            // A theme's card art (Zine's paper) lies on the card's ground,
            // under its words; its pinning tape goes over the card's top
            // edge in `card_view`, outside the card's scroll.
            let content: Element<'a, Message> = match (!inks.themed)
                .then(|| {
                    crate::theme_art::art_under(
                        ctx,
                        yapfast_core::themes::package::art::ArtSurface::Card,
                    )
                })
                .flatten()
            {
                // The words size the card; the art fills what they take.
                Some(art) => iced::widget::Stack::with_children([content.into()])
                    .push_under(art)
                    .into(),
                None => content.into(),
            };
            container(content)
                .width(WIDTH)
                .style(frame_style(inks, theme, theme.edge, 12.0, true))
                .into()
        }
        Mode::Side | Mode::Docked => content.into(),
    }
}

/// The bar above a private profile's banner, in the profile's colour
/// mostly dark: a lock and "Private Profile", in white.
fn private_bar<'a>(ctx: crate::ctx::Ctx<'a>, inks: &Inks) -> Element<'a, Message> {
    let ground = crate::theme::mix(inks.primary, Color::from_rgb8(0x1a, 0x1a, 0x1e), 0.15);
    container(
        row![
            ctx.look.glyph(Icon::Lock, 14, Color::WHITE),
            text(tr("Private Profile"))
                .size(14)
                .font(BOLD)
                .color(Color::WHITE)
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .center_x(Length::Fill)
    .center_y(32)
    .style(move |_| container::Style {
        background: Some(ground.into()),
        ..Default::default()
    })
    .into()
}

/// A private profile's note, in a tile: why it shows so little.
fn private_note<'a>(profile: &chat::Profile, inks: &Inks) -> Element<'a, Message> {
    let who = if profile.handle.is_empty() {
        profile.name.as_str()
    } else {
        profile.handle.as_str()
    };
    let words = format!(
        "{who}'s profile is private, so some information is hidden. Add them as a friend to see more."
    );
    container(text(words).size(14).color(inks.ink))
        .padding(12)
        .width(Length::Fill)
        .style(|_| rounded(Color::from_rgba8(255, 255, 255, 20.0 / 255.0), 8))
        .into()
}

/// The banner, with the avatar over its lower edge on a ring of the
/// card's ground, the status's bubble beside it, and on the card the
/// friend and More buttons over its top right corner.
fn profile_top<'a>(
    ctx: crate::ctx::Ctx<'a>,
    shown: &'a Shown,
    mode: Mode,
    width: f32,
    pointed: bool,
    inks: &Inks,
) -> Element<'a, Message> {
    let look = &shown.look;
    let profile = look.profile();
    let metrics = mode.metrics();
    let (banner_height, avatar, pad) = (metrics.banner, metrics.avatar, metrics.pad);
    // The banner: its picture, playing while shown, else the accent
    // colour (the theme's first colour on a themed card), else the
    // raised grey.
    let banner_size = Size::new(width, banner_height);
    // The card's own corners: a theme's `card` shape (Zine's square cut).
    let corner = ctx.look.theme.surface_radius("card", 12.0);
    let top_corners = [corner, corner, 0.0, 0.0];
    let background = ctx.state.cosmetics.background;
    let moving = profile
        .banner
        .as_deref()
        .filter(|_| background)
        .and_then(chat::moving_banner)
        .and_then(|url| ctx.moving(&url, banner_size, Rectangle::with_size(banner_size), true));
    let still = profile
        .banner
        .as_deref()
        .filter(|_| background)
        .and_then(|url| {
            crate::profile::profile_picture(
                ctx,
                shown,
                url,
                width as u32,
                banner_height as u32,
                true,
            )
        });
    let banner_ground = background
        .then(|| crate::profile::banner_ground(ctx, shown))
        .flatten()
        .map(hex)
        .or(inks.themed.then_some(inks.primary))
        .unwrap_or(ctx.look.theme.raised);
    let mut banner = stack![
        container(Space::new())
            .width(Length::Fill)
            .height(banner_height)
            .style(move |_| rounded(banner_ground, corners(top_corners)))
    ];
    if let Some(moving) = moving {
        banner = banner.push(moving.radius_each(top_corners).still(still));
    } else if let Some(still) = still {
        banner = banner.push(Pic::new(still, banner_size).radius_each(top_corners));
    }
    let face = mouse_area(profile_avatar(
        ctx,
        shown,
        avatar,
        pointed,
        inks.ground,
        mode,
    ));
    let view_avatar = profile
        .avatar
        .as_ref()
        .filter(|url| !url.is_empty())
        .map(|url| {
            Message::Image(crate::image_viewer::Event::OpenAvatar(
                profile.name.clone(),
                url.clone(),
            ))
        });
    let face = match (mode.large(), view_avatar) {
        (true, Some(view)) => face
            .on_press(view)
            .interaction(iced::mouse::Interaction::Pointer),
        (true, None) => face,
        (false, view) => {
            let face = face
                .on_press(Message::Profile(Event::Enlarge(None, mode == Mode::Docked)))
                .interaction(iced::mouse::Interaction::Pointer);
            if let Some(view) = view {
                face.on_right_press(view)
            } else {
                face
            }
        }
    };
    let mut top = stack![
        Space::new()
            .width(Length::Fill)
            .height(banner_height + avatar / 2.0 + 8.0),
        banner,
        container(Above::new(face, 10.0)).padding(Padding {
            top: banner_height - avatar / 2.0 - 6.0,
            left: pad - 6.0,
            ..Padding::ZERO
        }),
    ];
    if !look.thought.is_empty() {
        top = top.push(ctx.cover(
            crate::privacy::Detail::Statuses,
            thought_bubble(ctx, shown, mode, width, inks),
        ));
    }
    if mode != Mode::Side && (look.offer != Offer::None || !profile.id.is_empty()) {
        top = top.push(
            container(banner_buttons(ctx, shown))
                .width(Length::Fill)
                .align_x(Alignment::End)
                .padding(10),
        );
    }
    top.into()
}

/// The avatar on its ring, with its decoration and presence.
pub(super) fn profile_avatar<'a>(
    ctx: crate::ctx::Ctx<'a>,
    shown: &'a Shown,
    size: f32,
    pointed: bool,
    ground: Color,
    mode: Mode,
) -> Element<'a, Message> {
    let profile = shown.look.profile();
    let ring = size + 12.0;
    let ring_size = Size::new(ring, ring);
    // The ring takes the avatars' shape (Zine's square prints), as the
    // face in it does.
    let content = ctx.themes.content(
        &ctx.look.theme.id,
        ctx.layout.theme_content.contains(&ctx.look.theme.id),
    );
    let ring_radius = match content.map(|content| content.avatars.shape) {
        Some(yapfast_core::themes::content::AvatarShape::Square) => 0.0,
        Some(yapfast_core::themes::content::AvatarShape::Circle) => ring / 2.0,
        Some(yapfast_core::themes::content::AvatarShape::Rounded) => {
            content.map_or(8.0, |content| content.avatars.radius) + 6.0
        }
        _ => ctx.look.theme.avatar_radius(ring, ring / 2.0),
    };
    let mut avatar = stack![
        container(Space::new())
            .width(ring)
            .height(ring)
            .style(move |_| rounded(ground, ring_radius))
    ];
    let at = Rectangle::new(Point::new(6.0, 6.0), Size::new(size, size));
    let still = profile.avatar.as_deref().and_then(|url| {
        crate::profile::profile_picture(ctx, shown, url, size as u32, size as u32, true)
    });
    // A Nitro avatar plays while the card is pointed at, as its decoration.
    let moving = profile
        .avatar
        .as_deref()
        .filter(|_| pointed)
        .and_then(looks::moving_avatar)
        .and_then(|url| ctx.moving(&url, ring_size, at, true));
    let face: Element<'a, Message> = match (moving, still) {
        (Some(moving), still) => moving.radius(size / 2.0).still(still).into(),
        (None, Some(picture)) => Pic::new(picture, ring_size)
            .at(at)
            .radius(size / 2.0)
            .into(),
        (None, None) => container(ctx.avatar(None, &profile.name, size, size / 2.0, 1.0))
            .padding(6)
            .into(),
    };
    avatar = avatar.push(face);
    if let Some(decoration) = ctx
        .state
        .cosmetics
        .decoration(profile.decoration.as_deref())
    {
        let side = (size * 1.2).round();
        let inset = 6.0 - (side - size) / 2.0;
        let at = Rectangle::new(Point::new(inset, inset), Size::new(side, side));
        let moving = pointed
            .then(|| ctx.moving(&looks::animated_url(decoration), ring_size, at, false))
            .flatten();
        if let Some(moving) = moving {
            avatar = avatar.push(moving);
        } else if let Some(still) =
            crate::profile::profile_picture(ctx, shown, decoration, side as u32, side as u32, false)
        {
            avatar = avatar.push(Pic::new(still, ring_size).at(at));
        }
    }
    if let Some(presence) = shown
        .look
        .presence
        .filter(|presence| *presence != Presence::Offline)
        && let Some(dot) = ctx.mark(Mark::Dot(presence, rgb(ground)))
    {
        // The phone stands 5 px taller than the dot.
        let tall = if presence == Presence::Mobile {
            5.0
        } else {
            0.0
        };
        let inset = if mode.large() { 14.0 } else { 10.0 } + 16.0;
        let at = Rectangle::new(
            Point::new(ring - inset, ring - inset - tall),
            Size::new(16.0, 16.0 + tall),
        );
        avatar = avatar.push(Pic::new(dot, ring_size).at(at));
    }
    // Streamer mode covers the picture whole, with the avatars.
    ctx.private_shape(
        crate::privacy::Detail::Avatars,
        avatar.width(ring).height(ring),
        ring / 2.0,
    )
}

/// What they're up to, a thought beside the picture: two lines at most,
/// all of it while pointed at, as Discord's.
fn thought_bubble<'a>(
    ctx: crate::ctx::Ctx<'a>,
    shown: &'a Shown,
    mode: Mode,
    width: f32,
    inks: &Inks,
) -> Element<'a, Message> {
    let metrics = mode.metrics();
    let (banner, avatar, pad) = (metrics.banner, metrics.avatar, metrics.pad);
    let (bubble, edge) = (inks.bubble, inks.bubble_edge);
    let large = mode.large();
    let (dots, at, size, lines, radius, inset) = if large {
        let y = banner - avatar / 2.0;
        (
            [
                (pad + avatar + 14.0, y + 30.0, 10.0),
                (pad + avatar + 26.0, y + 37.0, 18.0),
            ],
            Point::new(pad + avatar + 18.0, y + 45.0),
            14.0,
            42.0,
            16.0,
            (13.0, 8.0),
        )
    } else {
        (
            [
                (pad + avatar + 2.0, banner - 16.0, 7.0),
                (pad + avatar + 11.0, banner - 9.0, 11.0),
            ],
            Point::new(pad + avatar + 12.0, banner + 4.0),
            13.0,
            38.0,
            14.0,
            (12.0, 7.0),
        )
    };
    let room = width - at.x - 12.0;
    let room = if large { room.min(180.0) } else { room };
    let words = thought_words(ctx, &shown.look.thought, size, inks.ink);
    let whole = ctx.profiles.bubble;
    let mut bubble_box = container(words)
        .padding([inset.1, inset.0])
        .max_width(room)
        .clip(true)
        .style(move |_| crate::style::outlined(bubble, edge, radius));
    if !whole {
        bubble_box = bubble_box.max_height(lines + 2.0 * inset.1);
    }
    let bubble_box = mouse_area(bubble_box)
        .on_enter(Message::Profile(Event::Bubble(true)))
        .on_exit(Message::Profile(Event::Bubble(false)));
    thought(inks, dots, at, bubble_box.into())
}

pub(super) fn thought_words<'a>(
    ctx: crate::ctx::Ctx<'a>,
    status: &'a crate::looks::Status,
    size: f32,
    ink: Color,
) -> iced::widget::Row<'a, Message> {
    let alone = emoji_alone(status);
    let side = if alone { 32 } else { size.round() as u32 + 3 };
    let mut words = status.words.as_str();
    let picture = if let Some(emoji) = &status.emoji {
        ctx.picture(emoji, side, side, false)
    } else {
        let (first, rest) = words.split_once(' ').unwrap_or((words, ""));
        emojis::get(first).and_then(|emoji| {
            let picture = ctx.emoji_picture(emoji.as_str(), side)?;
            words = rest.trim_start();
            Some(picture)
        })
    };
    let mut content = row![].spacing(4).align_y(Alignment::Center);
    if let Some(picture) = picture {
        content = content.push(Pic::square(picture, side as f32));
    }
    if !words.is_empty() {
        content = content.push(text(words).size(if alone { 29.0 } else { size }).color(ink));
    }
    content
}

/// Whether a status is emoji alone: a custom emoji with no words, or a
/// few characters none of which is a letter, digit or ASCII.
pub(crate) fn emoji_alone(status: &crate::looks::Status) -> bool {
    let words = status.words.trim();
    match &status.emoji {
        Some(_) => words.is_empty(),
        None => {
            !words.is_empty()
                && words.chars().count() <= 12
                && words
                    .chars()
                    .all(|c| !c.is_ascii() && !c.is_alphanumeric() || c == ' ')
        }
    }
}

/// The friend request and the person's menu, over the banner's top
/// right corner, as in Discord.
fn banner_buttons<'a>(ctx: crate::ctx::Ctx<'a>, shown: &'a Shown) -> Element<'a, Message> {
    let look = &shown.look;
    let id = look.profile().id.clone();
    let round = |icon: Icon, label: &'static str, message: Option<Message>| {
        let theme = ctx.look.theme;
        let enabled = message.is_some();
        let rest = theme.token_colour(
            "card-button",
            Color {
                a: 0.5,
                ..Color::BLACK
            },
        );
        let lit = theme.token_colour(
            "card-button-hover",
            Color {
                a: 0.7,
                ..Color::BLACK
            },
        );
        let icon_ink = theme.token_colour("card-button-icon", Color::WHITE);
        let glyph = ctx
            .look
            .glyph(icon, 18, icon_ink)
            .opacity(if enabled { 1.0 } else { 0.5 });
        let face = button(glyph.boxed(32))
            .padding(0)
            .width(32)
            .height(32)
            .on_press_maybe(message)
            .style(move |_, status| iced::widget::button::Style {
                background: Some(
                    if enabled && controls::lights(status) {
                        lit
                    } else {
                        rest
                    }
                    .into(),
                ),
                border: crate::style::round(16),
                ..Default::default()
            });
        Element::from(
            tooltip(
                face,
                controls::tip(ctx.look.theme, label),
                tooltip::Position::Top,
            )
            .gap(6),
        )
    };
    let mut buttons = row![].spacing(8);
    if let Some((icon, label, message)) = look.offer.button(&id) {
        buttons = buttons.push(round(icon, label, message));
    }
    if !id.is_empty() {
        buttons = buttons.push(round(
            Icon::Ellipsis,
            tr("More actions"),
            Some(Message::Profile(Event::More(id))),
        ));
    }
    buttons.into()
}

/// The name, with its whole style drawn once while the profile shows,
/// or in plain bold.
pub(crate) fn profile_name<'a>(
    ctx: crate::ctx::Ctx<'a>,
    shown: &Shown,
    size: f32,
    ink: Color,
) -> Element<'a, Message> {
    // A theme that cuts names cuts a plain one here too, as Slint's card.
    let name: Element<'a, Message> = styled_name(ctx, shown, size)
        .or_else(|| {
            crate::theme_chrome::name_ransom(ctx, &shown.look.profile().name, theme_size(ctx, size))
        })
        .unwrap_or_else(|| {
            text(shown.look.profile().name.clone())
                .size(theme_size(ctx, size))
                .font(plain_name_font(ctx, shown))
                .color(ink)
                .into()
        });
    crate::theme_effects::slot(
        name,
        ctx,
        yapfast_core::themes::package::Slot::ProfileName,
        None,
    )
}

fn theme_size(ctx: crate::ctx::Ctx<'_>, stock: f32) -> f32 {
    ctx.look.theme.type_size("names", stock)
}

/// The name in its style, if it has one.
fn styled_name<'a>(
    ctx: crate::ctx::Ctx<'a>,
    shown: &Shown,
    size: f32,
) -> Option<Element<'a, Message>> {
    let state = ctx.state;
    let profile = shown.look.profile();
    let style = state.cosmetics.style(profile.style.as_deref());
    let dark = name_on_dark(ctx.look.theme, profile.theme);
    // A style without colours is its font alone: [`plain_name_font`].
    let style = looks::name_look(style, &profile.name, false, dark)
        .filter(|style| !style.colors.is_empty())?;
    let key = (
        profile
            .style
            .as_ref()
            .map_or(0, |style| Arc::as_ptr(style) as *const () as usize),
        size as u32,
        font_system().read().expect("font system").version(),
        dark,
    );
    let mut cached = shown.name.borrow_mut();
    if cached
        .as_ref()
        .is_none_or(|made| made.name != profile.name || made.key != key)
    {
        *cached = Some(StyledName {
            name: profile.name.clone(),
            key,
            picture: paint::NamePicture::new(&style, &profile.name, size, 700),
        });
    }
    Some(cached.as_ref().expect("made above").picture.view())
}

/// The font of a name drawn as text: its style's font when the style
/// has no colours, as Discord draws it, else the usual bold.
fn plain_name_font(ctx: crate::ctx::Ctx<'_>, shown: &Shown) -> iced::Font {
    let profile = shown.look.profile();
    let font = ctx
        .state
        .cosmetics
        .style(profile.style.as_deref())
        .and_then(|style| looks::name_look(Some(style), &profile.name, true, true))
        .and_then(|look| look.font());
    // No style font: the theme's names face, as a plain name takes it.
    match font {
        Some(_) => crate::fonts::style_font(font, 700),
        None => ctx.look.theme.font("names", crate::fonts::BOLD),
    }
}

/// Whether a styled name lies on a dark ground: a profile's own theme
/// decides that, as its card is drawn in it, and the app's theme only
/// without one. Taking the app's on a light profile theme drew a white
/// name's style for a dark ground, white on the white card: that
/// card showed no name.
pub(crate) fn name_on_dark(theme: &crate::theme::Theme, colors: Option<[u32; 2]>) -> bool {
    let inks = Inks::new(theme, colors, theme.sidebar);
    if inks.themed { !inks.light } else { theme.dark }
}

/// Text on a profile that selects, to copy, as its plain name and its
/// username do in Discord. A press on it clears the timeline's
/// selection, so one thing is selected at a time.
fn selectable<'a>(
    ctx: crate::ctx::Ctx<'a>,
    words: impl Into<std::borrow::Cow<'a, str>>,
    size: f32,
    font: iced::Font,
    ink: Color,
) -> Element<'a, Message> {
    crate::widgets::Selectable::new(words, |copied| Message::Profile(Event::Copy(copied)))
        .size(size)
        .font(font)
        .color(ink)
        .highlight(ctx.look.theme.selection)
        .on_press(
            ctx.lanes
                .timeline
                .selection
                .is_some()
                .then_some(Message::SelectClear),
        )
        .into()
}

/// The username and pronouns, the badges beside them when they fit, and the
/// server tag's chip.
fn handle_line<'a>(
    ctx: crate::ctx::Ctx<'a>,
    shown: &'a Shown,
    inks: &Inks,
    mode: Mode,
    badges: bool,
) -> Option<Element<'a, Message>> {
    let profile = shown.look.profile();
    let tag = ctx.state.cosmetics.tag(profile.tag.as_ref());
    if profile.handle.is_empty() && tag.is_none() {
        return None;
    }
    let mut line = row![].spacing(6).align_y(Alignment::Center);
    if !profile.handle.is_empty() {
        let hides = |detail| ctx.privacy.covers(detail);
        if profile.pronouns.is_empty() {
            line = line.push(ctx.cover(
                crate::privacy::Detail::Usernames,
                selectable(ctx, profile.handle.as_str(), 14.0, REGULAR, inks.ink),
            ));
        } else if hides(crate::privacy::Detail::Usernames)
            || hides(crate::privacy::Detail::Profiles)
        {
            // Each covered as it is chosen: the username, then the
            // pronouns.
            line = line
                .push(ctx.cover(
                    crate::privacy::Detail::Usernames,
                    selectable(ctx, profile.handle.as_str(), 14.0, REGULAR, inks.ink),
                ))
                .push(selectable(ctx, "\u{2022}", 14.0, REGULAR, inks.ink))
                .push(ctx.cover(
                    crate::privacy::Detail::Profiles,
                    selectable(ctx, profile.pronouns.as_str(), 14.0, REGULAR, inks.ink),
                ));
        } else {
            line = line.push(selectable(
                ctx,
                format!("{} \u{2022} {}", profile.handle, profile.pronouns),
                14.0,
                REGULAR,
                inks.ink,
            ));
        }
    }
    if badges {
        line = line.push(badge_rows(ctx, shown));
    }
    if let Some(tag) = tag {
        let fill = if inks.light {
            Color {
                a: 0.24,
                ..Color::WHITE
            }
        } else {
            crate::style::MEMBER_HOVER
        };
        let chip = ctx.tag_chip(
            &tag.text,
            tag.badge.as_deref(),
            Chip {
                size: 12.0,
                font: REGULAR,
                height: 24.0,
                pad: 8.0,
                radius: 8.0,
                fill,
                ink: if inks.themed {
                    inks.ink
                } else {
                    ctx.look.theme.text
                },
            },
            1.0,
        );
        line = line.push(crate::tag_card::opens(chip, tag));
    }
    // Discord's panel keeps the row 21 px high with or without badges.
    if mode == Mode::Docked {
        line = line.height(21);
    }
    Some(line.into())
}

/// The full profile's actions under the name: the friend button, the
/// message button and the menu, as Discord sets them; one's own has
/// Edit Profile in their place.
fn profile_actions<'a>(
    ctx: crate::ctx::Ctx<'a>,
    shown: &'a Shown,
    inks: &Inks,
) -> Option<Element<'a, Message>> {
    let look = &shown.look;
    let theme = ctx.look.theme;
    if look.own {
        let pencil = ctx.look.icon(Icon::Pencil, 16, rgb(theme.on_accent));
        return Some(
            action(
                theme,
                tr("Edit Profile"),
                Kind::Primary,
                Some(Message::Profile(Event::EditProfile)),
            )
            .icon(pencil)
            .small()
            .into(),
        );
    }
    let id = look.profile().id.clone();
    if look.offer == Offer::None && !look.can_message && id.is_empty() {
        return None;
    }
    let ink = inks.ink;
    let rest = theme.token_colour("card-button", Color { a: 0.12, ..ink });
    let lit = theme.token_colour("card-button-hover", Color { a: 0.2, ..ink });
    let btn_ink = theme.token_colour("card-button-icon", ink);
    let mut row = row![].spacing(8).align_y(Alignment::Center);
    if let Some((icon, label, message)) = look.offer.button(&id) {
        let accept = look.offer == Offer::Accept;
        let (accent, on_accent) = (theme.accent, theme.on_accent);
        let face_ink = if accept { on_accent } else { btn_ink };
        let enabled = message.is_some();
        row = row.push(
            button(
                container(
                    row![
                        ctx.look.glyph(icon, 16, face_ink),
                        text(label).size(14).font(MEDIUM).color(face_ink),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .padding([0, 12])
                .height(32)
                .align_y(Alignment::Center),
            )
            .padding(0)
            .on_press_maybe(message)
            .style(move |_, status| iced::widget::button::Style {
                background: Some(
                    if accept {
                        accent
                    } else if enabled && controls::lights(status) {
                        lit
                    } else if enabled {
                        rest
                    } else {
                        faded(rest, 0.5)
                    }
                    .into(),
                ),
                border: crate::style::round(4),
                ..Default::default()
            }),
        );
    }
    let round = |icon: Icon, message: Message| {
        button(ctx.look.glyph(icon, 18, btn_ink).boxed(32))
            .padding(0)
            .width(32)
            .height(32)
            .on_press(message)
            .style(lit_style(Some(rest), lit, 16.0))
    };
    if look.can_message {
        row = row.push(round(
            Icon::MessageCircle,
            Message::Profile(Event::Message(id.clone())),
        ));
    }
    if !id.is_empty() {
        row = row.push(round(Icon::Ellipsis, Message::Profile(Event::More(id))));
    }
    Some(row.into())
}

/// Someone's badges as Discord's profile sets them: twelve to a row,
/// 20 px icons 2 px apart, each row a pill of its own; a badge's name
/// shows over it, and a click opens its page when it has one.
pub(crate) fn badge_rows<'a>(ctx: crate::ctx::Ctx<'a>, shown: &'a Shown) -> Element<'a, Message> {
    let profile = shown.look.profile();
    let mut faces: Vec<Element<'a, Message>> = Vec::new();
    for badge in &profile.badges {
        let picture: Element<'a, Message> =
            match crate::profile::profile_picture(ctx, shown, &badge.icon, 20, 20, false) {
                Some(picture) => Pic::square(picture, 20.0).into(),
                None => Space::new().width(20).height(20).into(),
            };
        let face: Element<'a, Message> = match &badge.link {
            Some(link) => button(picture)
                .padding(0)
                .on_press(Message::Link(link.clone(), Point::ORIGIN))
                .style(|_, _| iced::widget::button::Style::default())
                .into(),
            None => picture,
        };
        // A badge that levels up has Discord's card for a tooltip,
        // after the pointer rests on it, as Discord's waits.
        let tip = match &badge.level {
            Some(level) => badge_level_tip(ctx, shown, level),
            None => controls::tip(ctx.look.theme, badge.description.as_str()),
        };
        faces.push(
            tooltip(face, tip, tooltip::Position::Top)
                .gap(6)
                .delay(BADGE_TIP_DELAY)
                .into(),
        );
    }
    // A plugin's picture badges stand in the same row after the person's
    // own, as Discord's badges do, not in a pill of their own below it.
    #[cfg(feature = "plugins")]
    faces.extend(crate::plugin_slots::badge_faces(ctx, &profile.id));
    let mut rows = column![].spacing(4);
    let mut faces = faces.into_iter().peekable();
    while faces.peek().is_some() {
        let mut pill = row![].spacing(2);
        for face in faces.by_ref().take(12) {
            pill = pill.push(face);
        }
        rows = rows.push(badge_pill(pill));
    }
    rows.into()
}

/// A row of badges in Discord's pill: 24 px tall, the member hover's ground
/// in a faint edge, 8 px corners. A plugin's picture badges are drawn in one.
pub(crate) fn badge_pill<'a>(pill: iced::widget::Row<'a, Message>) -> Element<'a, Message> {
    let (ground, edge) = (
        crate::style::MEMBER_HOVER,
        crate::style::faded(crate::style::MEMBER_HOVER, 0.33),
    );
    container(pill)
        .padding([1, 3])
        .height(24)
        .align_y(Alignment::Center)
        .style(move |_| crate::style::outlined(ground, edge, 8.0))
        .into()
}

/// The tooltip of a badge that levels up, set by Discord's own values:
/// 200 px wide on the tooltip's ground, the level's picture 64 px high,
/// then the kind, the level in capitals and the progress.
fn badge_level_tip<'a>(
    ctx: crate::ctx::Ctx<'a>,
    shown: &'a Shown,
    level: &'a chat::ProfileBadgeLevel,
) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let mut card = column![].spacing(16).padding(Padding {
        left: 12.0,
        right: 12.0,
        top: 16.0,
        bottom: if level.progress.is_empty() {
            24.0
        } else {
            16.0
        },
    });
    // As wide as the picture's shape makes it at its height.
    let picture = ctx
        .state
        .pictures
        .get(&level.picture)
        .filter(|picture| picture.height > 0)
        .and_then(|picture| {
            let width = (BADGE_TIP_PICTURE * picture.width as f32 / picture.height as f32)
                .round()
                .max(1.0);
            let height = BADGE_TIP_PICTURE as u32;
            crate::profile::profile_picture(ctx, shown, &level.picture, width as u32, height, false)
                .map(|handle| Pic::new(handle, Size::new(width, BADGE_TIP_PICTURE)))
        });
    card = card.push(match picture {
        Some(picture) => container(picture)
            .center_x(Length::Fill)
            .height(BADGE_TIP_PICTURE),
        None => container(Space::new()).height(BADGE_TIP_PICTURE),
    });
    let line = |words: String, size: u32, font, ink| {
        text(words)
            .size(size)
            .font(font)
            .color(ink)
            .width(Length::Fill)
            .align_x(Alignment::Center)
    };
    let mut words = column![].spacing(4);
    if let Some(kind) = &level.kind {
        words = words.push(line(kind.clone(), 14, MEDIUM, theme.secondary));
    }
    words = words.push(line(level.title.to_uppercase(), 16, BOLD, theme.text));
    if !level.progress.is_empty() {
        words = words.push(line(level.progress.clone(), 14, MEDIUM, theme.secondary));
    }
    let ground = theme.tooltip;
    container(card.push(words))
        .width(BADGE_TIP_WIDTH)
        .style(move |_| crate::style::surface_panel(theme, "tooltip", ground, BADGE_TIP_EDGE, 8.0))
        .into()
}

/// What is shared, with a few of the faces: "5 Mutual Friends", a
/// bullet, "2 Mutual Servers", each opening the full profile on its tab.
fn mutual_line<'a>(
    ctx: crate::ctx::Ctx<'a>,
    shown: &'a Shown,
    inks: &Inks,
    mode: Mode,
) -> Element<'a, Message> {
    let look = &shown.look;
    let profile = look.profile();
    let panel = mode == Mode::Docked;
    // Discord's counts are plain and muted, a step fainter in the DM's panel.
    let ink2 = if panel {
        faded(inks.ink3, 0.8)
    } else {
        inks.ink3
    };
    let mut line = row![].spacing(4).align_y(Alignment::Center);
    let link = |label: Element<'a, Message>, tab: Tab| {
        button(label)
            .padding(0)
            .on_press(Message::Profile(Event::Enlarge(Some(tab), panel)))
            .style(|_, _| iced::widget::button::Style::default())
    };
    if !profile.friends.is_empty() {
        let shown_faces = profile.friends.len().min(3);
        let ground = inks.ground;
        let mut faces = stack![
            Space::new()
                .width(shown_faces as f32 * 12.0 + 6.0)
                .height(18)
        ];
        for (index, friend) in profile.friends.iter().take(3).enumerate() {
            // Yapfast's own: a face names its person when pointed at.
            let face =
                container(ctx.avatar(friend.avatar.as_deref(), &friend.name, 16.0, 8.0, 1.0))
                    .padding(1)
                    .style(move |_| rounded(ground, 9));
            faces = faces.push(placed(
                tooltip(
                    face,
                    controls::tip(ctx.look.theme, friend.name.as_str()),
                    tooltip::Position::Top,
                )
                .gap(6),
                index as f32 * 12.0,
                0.0,
            ));
        }
        line = line.push(link(
            row![
                faces,
                text(look.mutual_friends.as_str())
                    .size(12)
                    .font(REGULAR)
                    .color(ink2),
            ]
            .spacing(4)
            .align_y(Alignment::Center)
            .into(),
            Tab::Friends,
        ));
    }
    if !profile.friends.is_empty() && !profile.servers.is_empty() {
        line = line.push(text("\u{2022}").size(12).color(ink2));
    }
    if !profile.servers.is_empty() {
        let mut servers = row![].spacing(4).align_y(Alignment::Center);
        // The DM's panel shows the servers' icons first, when no friends
        // show theirs.
        if panel && profile.friends.is_empty() {
            let shown_icons = profile.servers.len().min(3);
            let mut icons = stack![
                Space::new()
                    .width(shown_icons as f32 * 12.0 + 6.0)
                    .height(16)
            ];
            for (index, server) in profile.servers.iter().take(3).enumerate() {
                icons = icons.push(placed(
                    tooltip(
                        ctx.avatar(server.icon.as_deref(), &server.name, 16.0, 4.0, 1.0),
                        controls::tip(ctx.look.theme, server.name.as_str()),
                        tooltip::Position::Top,
                    )
                    .gap(6),
                    index as f32 * 12.0,
                    0.0,
                ));
            }
            servers = servers.push(icons);
        }
        servers = servers.push(
            text(look.mutual_servers.as_str())
                .size(12)
                .font(REGULAR)
                .color(ink2),
        );
        line = line.push(link(servers.into(), Tab::Servers));
    }
    container(line).height(20).align_y(Alignment::Center).into()
}

/// The bio: three lines and "View full bio" on the card, whole
/// elsewhere.
pub(super) fn bio_view<'a>(
    ctx: crate::ctx::Ctx<'a>,
    bio: &'a markdown::Body,
    inks: &Inks,
    mode: Mode,
) -> Element<'a, Message> {
    let size: f32 = if mode.full() { 14.0 } else { 13.0 };
    let line_height = (size * 1.3).round();
    let shown = ctx.body_view(
        bio,
        BIO_ROW,
        0,
        markdown::Look {
            size,
            line_height,
            ink: inks.ink,
        },
    );
    if mode.full() {
        return shown;
    }
    // Cut to three lines as laid out, with the link under them only
    // when the whole bio is taller than the three lines.
    let three = line_height * 3.0;
    Fold::new(
        shown,
        button(
            text(tr("View full bio"))
                .size(12)
                .font(BOLD)
                .color(inks.ink),
        )
        .padding(0)
        .on_press(Message::Profile(Event::Enlarge(None, false)))
        .style(|_, _| iced::widget::button::Style::default()),
        true,
        (three + 2.0, three, 6.0),
    )
    .into()
}

/// Member Since's dates in one row, as Discord's: the Discord logo and
/// the account's date, then a bullet, the server's icon and the date of
/// joining it.
pub(super) fn member_since<'a>(
    ctx: crate::ctx::Ctx<'a>,
    shown: &'a Shown,
    inks: &Inks,
    plain: bool,
) -> Element<'a, Message> {
    let profile = shown.look.profile();
    let ink = if plain { inks.ink } else { inks.ink2 };
    let mut line = row![].spacing(8).align_y(Alignment::Center);
    if let Some(created) = &profile.created {
        if !plain {
            line = line.push(ctx.look.glyph(Icon::Discord, 16, ink));
        }
        line = line.push(text(created.as_str()).size(14).color(ink));
    }
    if profile.created.is_some() && profile.joined.is_some() {
        line = line.push(text("\u{2022}").size(14).color(ink));
    }
    if let Some(joined) = &profile.joined {
        let icon: Element<'a, Message> = match profile
            .server_icon
            .as_deref()
            .and_then(|url| crate::profile::profile_picture(ctx, shown, url, 16, 16, true))
        {
            Some(picture) => Pic::square(picture, 16.0).radius(4.0).into(),
            None => {
                let raised = ctx.look.theme.raised;
                container(
                    text(crate::pictures::initials(&profile.server_name))
                        .size(8)
                        .font(BOLD)
                        .color(ink),
                )
                .center(16)
                .style(move |_| rounded(raised, 4))
                .into()
            }
        };
        line = line
            .push(icon)
            .push(text(joined.as_str()).size(14).color(ink));
    }
    line.into()
}

/// Their roles as chips: the role's colour in a dot, its name.
fn role_chips<'a>(ctx: crate::ctx::Ctx<'a>, shown: &'a Shown, inks: &Inks) -> Element<'a, Message> {
    let profile = shown.look.profile();
    let ink = inks.ink;
    let faint = ctx.look.theme.faint;
    // The theme's radii (square on Zine), as Slint's `Look.radius`.
    let (dot_radius, chip_radius) = (ctx.look.theme.radius(6.0), ctx.look.theme.radius(8.0));
    let mut chips = row![].spacing(4);
    for role in &profile.roles {
        let dot = role.color.map_or(faint, hex);
        let chip: Element<'a, Message> = container(
            row![
                container(Space::new())
                    .width(12)
                    .height(12)
                    .style(move |_| rounded(dot, dot_radius)),
                text(role.name.as_str()).size(12).font(SEMIBOLD).color(ink)
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding(Padding {
            right: 8.0,
            left: 6.0,
            ..Padding::ZERO
        })
        .height(24)
        .align_y(Alignment::Center)
        .style(move |_| container::Style {
            border: crate::style::edge(faded(ink, 0.2), chip_radius),
            ..Default::default()
        })
        .into();
        // What plugins add about the role.
        #[cfg(feature = "plugins")]
        let chip: Element<'a, Message> = iced::widget::mouse_area(chip)
            .on_right_press(Message::PluginRows(
                yapfast_core::plugins::ui::Target::Role,
                role_subject(ctx, &role.id),
            ))
            .into();
        chips = chips.push(chip);
    }
    chips.wrap().vertical_spacing(4).into()
}

/// What a role's menu names it by: `<server>:<role>`, the server the
/// profile is shown in (the open conversation's), so a plugin can read the
/// server's roles or open its settings; the role's id alone outside one.
#[cfg(feature = "plugins")]
fn role_subject(ctx: crate::ctx::Ctx<'_>, role: &str) -> String {
    match ctx
        .state
        .selected
        .as_deref()
        .and_then(yapfast_core::discord::parse_room)
        .filter(|(server, _)| *server != yapfast_core::discord::DM_GUILD)
    {
        Some((server, _)) => format!("{server}:{role}"),
        None => role.to_owned(),
    }
}

/// Their accounts on other services: each one's name, verified, and
/// where it opens.
pub(super) fn connection_rows<'a>(
    ctx: crate::ctx::Ctx<'a>,
    connections: &'a [chat::ProfileConnection],
    inks: &Inks,
) -> Element<'a, Message> {
    let mut list = column![].spacing(8);
    for connection in connections {
        let mut name = row![
            text(connection.name.as_str())
                .size(14)
                .font(MEDIUM)
                .color(inks.ink)
                .wrapping(text::Wrapping::None)
        ]
        .spacing(4)
        .align_y(Alignment::Center);
        if connection.verified {
            name = name.push(ctx.look.glyph(Icon::Check, 14, inks.ink2));
        }
        if connection.url.is_some() {
            name = name.push(ctx.look.glyph(Icon::Link, 14, inks.ink2));
        }
        let mut words = column![name];
        if let Some(since) = &connection.since {
            words = words.push(
                text(i18n::fill(tr("Member since {}"), &[&since]))
                    .size(12)
                    .color(inks.ink3),
            );
        }
        let icon = Icon::for_connection(&connection.kind);
        let entry = row![ctx.look.glyph(icon, 24, inks.ink2), words]
            .spacing(8)
            .align_y(Alignment::Center);
        // Streamer mode covers each account, as Discord's Hide Personal
        // Information hides connections; a click still opens it.
        let entry = ctx.cover(crate::privacy::Detail::Profiles, entry);
        list = list.push(match &connection.url {
            Some(url) => Element::from(
                button(entry)
                    .padding(0)
                    .on_press(Message::Link(url.clone(), Point::ORIGIN))
                    .style(|_, _| iced::widget::button::Style::default()),
            ),
            None => entry,
        });
    }
    list.into()
}

/// The note this account keeps on them, saved on Enter or as the full
/// profile closes.
fn note_editor<'a>(ctx: crate::ctx::Ctx<'a>, inks: &Inks) -> Element<'a, Message> {
    let (ground, ink, hint, accent) = (inks.field, inks.ink, inks.ink3, ctx.look.theme.accent);
    let field = text_input(tr("Click to add a note"), &ctx.profiles.note)
        .id(iced::widget::Id::new(NOTE_FIELD))
        .size(14)
        .padding(8)
        .on_input(|text| Message::Profile(Event::Note(text)))
        .on_submit(Message::Profile(Event::SaveNote))
        .style(move |_, status| text_input::Style {
            background: ground.into(),
            border: Border {
                color: accent,
                width: if matches!(status, text_input::Status::Focused { .. }) {
                    1.0
                } else {
                    0.0
                },
                radius: 4.0.into(),
            },
            icon: ink,
            placeholder: hint,
            value: ink,
            selection: Color { a: 0.35, ..accent },
        });
    column![title(tr("Note (only visible to you)"), inks.ink), field]
        .spacing(6)
        .into()
}

/// The card's box that messages them in their DM, its smile at the end.
fn message_box<'a>(
    ctx: crate::ctx::Ctx<'a>,
    shown: &'a Shown,
    inks: &Inks,
) -> Element<'a, Message> {
    let (ground, ink, hint, accent) = (inks.message, inks.ink, inks.ink2, ctx.look.theme.accent);
    // The theme's field shape (Zine's square 2 px ink), as Slint's.
    let border = ctx
        .look
        .theme
        .surface_border("field", 8.0, 0.0, Color::TRANSPARENT);
    let field = text_input(&shown.look.message_hint, &ctx.profiles.field)
        .id(iced::widget::Id::new(MESSAGE_FIELD))
        .size(14)
        .padding(iced::Padding {
            top: 10.0,
            right: 36.0,
            bottom: 10.0,
            left: 12.0,
        })
        .on_input(|text| Message::Profile(Event::Field(text)))
        .on_submit(Message::Profile(Event::Send))
        .style(move |_, _| text_input::Style {
            background: ground.into(),
            border,
            icon: ink,
            placeholder: hint,
            value: ink,
            selection: Color { a: 0.35, ..accent },
        });
    stack![
        field,
        container(ctx.look.glyph(Icon::Smile, 20, inks.ink2))
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::End)
            .align_y(Alignment::Center)
            .padding([0, 10]),
    ]
    .into()
}

/// The first activity's card on its tile, as Discord's popout stacks it:
/// with more, a sliver of the next tile shows under it, which opens the
/// full profile's Activity tab.
fn activity_tiles<'a>(
    card: Element<'a, Message>,
    more: bool,
    inks: &Inks,
    mode: Mode,
) -> Element<'a, Message> {
    let (tile, hover) = (inks.tile, inks.hover);
    let tile_style = move |_: &iced::Theme| container::Style {
        background: Some(tile.into()),
        border: Border {
            radius: 8.0.into(),
            ..Border::default()
        },
        ..Default::default()
    };
    let front = container(card)
        .padding(8)
        .width(Length::Fill)
        .style(tile_style);
    if !more {
        return front.into();
    }
    let behind = button(Space::new().width(Length::Fill).height(6))
        .padding(0)
        .on_press(Message::Profile(Event::Enlarge(
            Some(Tab::Activity),
            mode == Mode::Docked,
        )))
        .style(move |_, status| button::Style {
            background: Some(
                match status {
                    button::Status::Hovered | button::Status::Pressed => mix_tile(tile, hover),
                    _ => Color {
                        a: tile.a * 0.6,
                        ..tile
                    },
                }
                .into(),
            ),
            border: Border {
                radius: corners([0.0, 0.0, 8.0, 8.0]),
                ..Border::default()
            },
            ..Default::default()
        });
    column![front, container(behind).padding([0.0, 8.0])].into()
}

/// A tile's colour with the pointer's wash over it.
fn mix_tile(tile: Color, hover: Color) -> Color {
    crate::theme::mix(tile, Color { a: 1.0, ..hover }, hover.a)
}
