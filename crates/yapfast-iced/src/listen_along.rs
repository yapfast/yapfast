//! The Spotify party panel above the account's card, as Discord's client
//! shows it: "Listening Along" (following someone) or "N Listeners"
//! (others follow this account), "on Spotify", the party's faces with the
//! host first, and a stop for the follower. Shown while following, and
//! while anyone else is in this account's party.
//!
//! Also Discord's auto-pause notice, "Spotify playback paused while
//! transmitting audio.", as a card in the window's corner rather than a
//! strip over the chat, until its X closes it.

use iced::{
    Alignment, Element, Length, Padding,
    widget::{column, container, mouse_area, opaque, row, text},
};
use yapfast_core::{
    application::listen_along::{AUTO_PAUSED, PartyMember},
    chat::ListenAlongStatus,
};

use crate::{
    app::Message,
    fonts::{BOLD, MEDIUM, SEMIBOLD},
    form,
    pictures::Icon,
    profile::Event,
};

/// The panel's left column, where its mark sits on the rail's axis, as
/// the call's dock.
const LEAD: f32 = 64.0;
/// The notice card's stock sizes, which a theme's `toast` surface changes:
/// its width, its inset, its corners, and its room from the window's edge.
const CARD_WIDTH: f32 = 340.0;
const CARD_INSET: (f32, f32) = (12.0, 12.0);
const CARD_RADIUS: f32 = 8.0;
/// The card's mark (glyph and box) and its X (side and glyph).
const MARK: (u32, f32) = (20, 28.0);
const CLOSE: (f32, u32) = (20.0, 14);
/// How many faces show before "+N".
const FACES: usize = 4;
const FACE: f32 = 24.0;

pub fn panel<'a>(ctx: crate::ctx::Ctx<'a>) -> Option<Element<'a, Message>> {
    let state = ctx.state;
    let theme = ctx.look.theme;
    let following = match &state.listen_along {
        ListenAlongStatus::Starting { .. } | ListenAlongStatus::Following { .. } => true,
        ListenAlongStatus::Off | ListenAlongStatus::Stopped { .. } => false,
    };
    // The party: the host's while following, else this account's own
    // Spotify party, which shows once anyone else is in it.
    let party = match &state.listen_along {
        ListenAlongStatus::Following { party, .. } => Some(party.clone()),
        ListenAlongStatus::Starting { host } => Some(format!("spotify:{host}")),
        _ => state
            .discord_activities
            .iter()
            .find(|activity| activity.spotify())
            .and_then(|activity| activity.party_id.as_deref())
            .map(str::to_owned),
    };
    let members: Vec<PartyMember> = party
        .as_deref()
        .map(|party| state.spotify_party(party))
        .unwrap_or_default();
    let me = state.discord_user.as_deref();
    let listeners = members
        .iter()
        .filter(|member| Some(member.id.as_str()) != me)
        .count();
    if !following && listeners == 0 {
        return None;
    }
    let title = if following {
        "Listening Along".to_owned()
    } else if listeners == 1 {
        "1 Listener".to_owned()
    } else {
        format!("{listeners} Listeners")
    };
    let words = column![
        text(title)
            .size(theme.type_size("names", 15.0))
            .font(theme.font("names", BOLD))
            .color(theme.live)
            .wrapping(text::Wrapping::None),
        text("on Spotify")
            .size(theme.type_size("small", 13.0))
            .color(theme.muted),
    ]
    .spacing(form::TIGHT / 4.0);
    let mut faces = row![].spacing(form::TIGHT / 2.0).align_y(Alignment::Center);
    for member in members.iter().take(FACES) {
        faces = faces.push(ctx.avatar(
            member.avatar.as_deref(),
            &member.name,
            FACE,
            FACE / 2.0,
            1.0,
        ));
    }
    if members.len() > FACES {
        faces = faces.push(
            text(format!("+{}", members.len() - FACES))
                .size(theme.type_size("small", 12.0))
                .color(theme.muted),
        );
    }
    let mut top = row![
        container(ctx.look.glyph(Icon::Spotify, 24, theme.live))
            .width(LEAD)
            .padding(Padding {
                left: 24.0,
                ..Padding::ZERO
            })
            .align_y(Alignment::Center),
        container(words.width(Length::Fill))
            .width(Length::Fill)
            .clip(true),
        faces,
    ]
    .spacing(form::TIGHT)
    .align_y(Alignment::Center);
    if following {
        top = top.push(
            ctx.look
                .icon_button(
                    Icon::X,
                    "Stop",
                    Some(Message::Profile(Event::StopListenAlong)),
                )
                .ink(theme.secondary),
        );
    }
    Some(
        container(column![top].padding(Padding {
            top: 10.0,
            bottom: 8.0,
            right: 8.0,
            left: 0.0,
        }))
        .width(Length::Fill)
        .into(),
    )
}

/// Discord's auto-pause notice in the window's lower right corner, drawn
/// as the zoom level's note is, on the theme's `toast` surface (its width,
/// inset, radius, border, shadow and art) over the menus' ground: Spotify's
/// mark, "Spotify", Discord's words, and an X. None while it's closed.
pub fn auto_paused_card<'a>(ctx: crate::ctx::Ctx<'a>) -> Option<Element<'a, Message>> {
    if !ctx.state.spotify_auto_paused {
        return None;
    }
    let theme = ctx.look.theme;
    let ink = theme.surface_text("toast").unwrap_or(theme.text);
    let mark = container(ctx.look.glyph(Icon::Spotify, MARK.0, theme.live))
        .center_x(MARK.1)
        .center_y(MARK.1);
    let lines = column![
        text("Spotify")
            .size(theme.type_size("names", 15.0))
            .font(theme.font("names", SEMIBOLD))
            .color(ink)
            .wrapping(text::Wrapping::None),
        text(AUTO_PAUSED)
            .size(theme.type_size("small", 12.0))
            .font(theme.font("small", MEDIUM))
            .color(theme.muted)
            .wrapping(text::Wrapping::WordOrGlyph),
    ]
    .spacing(form::TIGHT / 4.0)
    .width(Length::Fill);
    let close = ctx
        .look
        .icon_button(
            Icon::X,
            "Close",
            Some(Message::Profile(Event::CloseAutoPaused)),
        )
        .size(CLOSE.0, CLOSE.1)
        .radius(theme.radius(4.0));
    let body = row![mark, lines, close]
        .spacing(form::TIGHT * 1.5)
        .align_y(Alignment::Start);
    let surface = yapfast_core::themes::package::art::ArtSurface::Toast;
    let decorated = ctx.themes.decorates(&theme.id, surface);
    let radius = theme.surface_radius("toast", CARD_RADIUS);
    let (inset_x, inset_y) = theme.surface_inset("toast").unwrap_or(CARD_INSET);
    let ground = theme.surface_paint("menu");
    let shadow = theme.surface_shadow("toast", crate::style::raised_shadow());
    let border = theme.surface_border("toast", radius, 1.0, theme.menu_line);
    let width = theme
        .surface_widths("toast")
        .0
        .unwrap_or(CARD_WIDTH)
        .min((ctx.look.window.width - 2.0 * form::GAP).max(160.0));
    let card = container(body)
        .width(width)
        .padding([inset_y, inset_x])
        .style(move |_| iced::widget::container::Style {
            background: (!decorated).then_some(ground),
            border,
            shadow,
            text_color: Some(ink),
            snap: false,
        });
    let card = crate::theme_art::surface(card, ctx, surface);
    Some(
        container(opaque(mouse_area(card)))
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(form::GAP)
            .align_x(Alignment::End)
            .align_y(Alignment::End)
            .into(),
    )
}
