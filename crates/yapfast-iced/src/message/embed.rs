//! A link's or a bot's embed, as Discord's client draws one: its colour
//! bar, author, title, text, fields, pictures and footer.

use iced::{
    Alignment, Color, Element, Length, Padding, Point, Size,
    widget::{Column, button, column, container, row, text},
};
use yapfast_core::chat::{self, ChatMessage, Placement};

use crate::{
    app::Message,
    controls,
    fonts::{MEDIUM, REGULAR, SEMIBOLD},
    markdown::Look,
    media::{self, Fit, Gallery, Shot},
    pictures::Icon,
    style::{hex, rounded},
    timeline::EmbedText,
};

use super::{EMBED_BAR, EMBED_PADDING, EMBED_WIDTH, PICTURE_RADIUS, THUMBNAIL};
use yapfast_core::i18n::{self, tr};

/// A card whose embeds this account may remove, with Discord's `×` past its
/// top right corner while the pointer is on the card, `width` the room it
/// has. Discord's client hangs
/// the button 20 px outside the card, in the message's right padding, and
/// shows it on the card's hover only; here it takes 20 px beside the card,
/// which narrows only a card that would fill the message's width. Discord's
/// pictures and GIFs shown on their own, without a card, have no button.
pub(super) fn with_suppress<'a>(
    ctx: crate::ctx::Ctx<'a>,
    index: usize,
    card: Element<'a, Message>,
    width: f32,
) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let button: Element<'a, Message> = ctx
        .look
        .icon_button(
            Icon::X,
            "",
            Message::Timeline(crate::timeline::Event::SuppressEmbeds(ctx.row_item(index))),
        )
        .size(SUPPRESS_BUTTON, 16)
        .ink(theme.secondary)
        .into();
    // Reserve the button's room without forcing the card to shrink. A
    // shrinking row sizes the card from its title before laying out the
    // description, which fills only the width the title took.
    let base = container(card)
        .max_width(width.min(EMBED_WIDTH + SUPPRESS_BUTTON))
        .padding(Padding::ZERO.right(SUPPRESS_BUTTON));
    // 2 px over the card's top, as Discord's `top: -2px`; the card starts
    // 4 px down.
    let over = container(button)
        .padding(Padding::ZERO.top(2))
        .width(Length::Fill)
        .align_x(Alignment::End);
    crate::widgets::Hover::new(base, over).into()
}

/// The suppress button's side: Discord's 16 px icon with 2 px round it.
const SUPPRESS_BUTTON: f32 = 20.0;

/// What a message whose only content is a card says while link previews are
/// off.
pub(super) fn hidden_card(message: &ChatMessage) -> Option<String> {
    let embed = message.embeds.first()?;
    let pictures = message.attachments.iter().any(|attachment| {
        matches!(
            attachment.placement,
            Placement::Message | Placement::Sticker
        )
    });
    if !message.body.trim().is_empty() || pictures {
        return None;
    }
    Some(if embed.title.is_empty() {
        tr("A card, hidden while link previews are off.").to_owned()
    } else {
        i18n::fill(
            tr("A card, \"{}\", hidden while link previews are off."),
            &[&embed.title],
        )
    })
}

/// A link preview or bot card: behind a bar of its colour, its site,
/// author, title (a link to its page), description, fields (inline ones
/// sharing a row), its large picture and its footer.
pub(crate) fn embed<'a>(
    ctx: crate::ctx::Ctx<'a>,
    index: usize,
    message: &'a ChatMessage,
    place: usize,
    laid: &'a EmbedText,
    next_part: &mut crate::piece::PartNo,
    width: f32,
) -> Element<'a, Message> {
    let embed = &message.embeds[place];
    let thumbnail = message
        .attachments
        .iter()
        .position(|attachment| attachment.placement == Placement::Thumbnail(place));
    // Its padding, and a thumbnail beside the text, take from the room.
    let room = (width.min(EMBED_WIDTH)
        - EMBED_PADDING
        - if thumbnail.is_some() {
            THUMBNAIL + 16.0
        } else {
            0.0
        })
    .max(1.0);
    let gallery = Gallery::of(&message.attachments, Placement::Embed(place), room);
    let media = (!gallery.is_empty()).then(|| {
        // Discord leaves 16px above a picture, 8 of them the spacing and,
        // under a title, 2 its own.
        container(crate::message::attachments::embed_gallery(
            ctx, index, message, &gallery, embed,
        ))
        .padding(Padding::ZERO.top(if embed.title.is_empty() { 8 } else { 5 }))
        .into()
    });
    let card = text_card(ctx, embed, laid, index, next_part, true, media);
    let mut beside = row![card].spacing(16);
    if let Some(at) = thumbnail {
        let attachment = &message.attachments[at];
        let size = media::coming_size(attachment);
        let scale = (THUMBNAIL / size.width.max(size.height)).min(1.0);
        let size = Size::new((size.width * scale).round(), (size.height * scale).round());
        let shot = ctx.shot(
            Shot::new(attachment.preview.as_ref(), size)
                .fit(Fit::Contain)
                .radius(PICTURE_RADIUS)
                .covered(crate::message::attachments::covered(ctx, message, at))
                .worded(crate::message::attachments::cover_words(ctx, message)),
        );
        beside = beside.push(crate::message::attachments::pressed(
            ctx, index, message, at, shot,
        ));
    }
    card_frame(ctx, beside.into(), embed.color)
}

/// A found message's embed: its card's text alone, with no pictures and no
/// link of its own, since a click on it goes to the message. Its parts are
/// not selected: a found card has no timeline row. `None` for an embed with
/// no text, which would be an empty bar.
pub(crate) fn compact<'a>(
    ctx: crate::ctx::Ctx<'a>,
    embed: &'a chat::Embed,
    laid: &'a EmbedText,
) -> Option<Element<'a, Message>> {
    let words = !embed.provider.is_empty()
        || !embed.author.is_empty()
        || !embed.title.is_empty()
        || !embed.footer.is_empty()
        || !embed.fields.is_empty()
        || !laid.description.parts.is_empty();
    if !words {
        return None;
    }
    let mut next_part = crate::markdown::FIRST_PART;
    let card = text_card(ctx, embed, laid, usize::MAX, &mut next_part, false, None);
    Some(card_frame(ctx, card.into(), embed.color))
}

/// An embed's text: its site, author, title, description, fields (inline
/// ones sharing a row, up to three) and footer, with `media` between the
/// fields and the footer. `link_title` makes the title open its page when it
/// has one; a found card's title is plain text. The text is laid out in
/// `row` from `next_part`.
fn text_card<'a>(
    ctx: crate::ctx::Ctx<'a>,
    embed: &'a chat::Embed,
    laid: &'a EmbedText,
    row: usize,
    next_part: &mut crate::piece::PartNo,
    link_title: bool,
    media: Option<Element<'a, Message>>,
) -> Column<'a, Message> {
    let theme = ctx.look.theme;
    let theme_embeds = ctx
        .themes
        .content(&theme.id, ctx.layout.theme_content.contains(&theme.id))
        .is_some_and(|c| c.embeds == yapfast_core::themes::content::Follow::Theme);
    let small = |size: f32, ink: Color| Look {
        size,
        line_height: (size * 1.3).round(),
        ink,
    };
    // As wide as what's in it, as Discord's card is, up to `EMBED_WIDTH`.
    let mut card = column![].spacing(8);
    if !embed.provider.is_empty() {
        card = card.push(
            container(
                ctx.cover_plain(
                    &embed.provider,
                    text(embed.provider.as_str())
                        .size(theme.type_size("small", 12.0))
                        .font(theme.font("small", crate::fonts::REGULAR))
                        .color(theme.text),
                ),
            )
            .padding(Padding::ZERO.bottom(1)),
        );
    }
    if !embed.author.is_empty() {
        card = card.push(
            ctx.cover_plain(
                &embed.author,
                text(embed.author.as_str())
                    .size(theme.type_size("names", 14.0))
                    .font(theme.font("names", MEDIUM))
                    .color(theme.text),
            ),
        );
    }
    if !embed.title.is_empty() {
        // A found card's plain title has no control to reveal a spoiler.
        let heading = theme.heading(&embed.title);
        let heading = if !link_title && heading.contains("||") {
            std::borrow::Cow::Owned(yapfast_core::spoiler::hide(&heading))
        } else {
            heading
        };
        let title = text(heading)
            .size(theme.type_size("headings", 16.0))
            .font(theme.font("headings", SEMIBOLD));
        card = card.push(
            container(if !link_title || embed.url.is_empty() {
                ctx.cover_plain(&embed.title, title.color(theme.text))
            } else {
                let link_ink = if theme_embeds {
                    theme.accent_text()
                } else {
                    theme.link
                };
                button(ctx.cover_plain(&embed.title, title.color(link_ink)))
                    .padding(0)
                    .on_press(Message::Link(embed.url.clone(), Point::ORIGIN))
                    .style(|_, _| button::Style::default())
                    .into()
            })
            .padding(Padding::ZERO.bottom(2)),
        );
    }
    // Discord's mentions in an embed arrive as names, without the
    // mention spans that would let body_view cover them individually.
    let mut body = |words: &str, body: &'a crate::markdown::Body| {
        let first = EmbedText::number_body(next_part, body);
        ctx.cover_plain(
            words,
            ctx.body_view(body, row, first, small(14.0, theme.text)),
        )
    };
    if !laid.description.parts.is_empty() {
        card = card.push(body(&embed.description, &laid.description));
    }
    // Inline fields share a row, up to three; others have one each.
    let mut fields = column![].spacing(8);
    let mut shared = row![].spacing(8);
    let mut in_row = 0;
    for ((name, value), field) in laid.fields.iter().zip(&embed.fields) {
        let cell = column![body(&field.name, name), body(&field.value, value),]
            .spacing(2)
            .width(Length::Fill);
        if !field.inline || in_row == 3 {
            if in_row > 0 {
                fields = fields.push(std::mem::replace(&mut shared, row![].spacing(8)));
                in_row = 0;
            }
            if !field.inline {
                fields = fields.push(cell);
                continue;
            }
        }
        shared = shared.push(cell);
        in_row += 1;
    }
    if in_row > 0 {
        fields = fields.push(shared);
    }
    if !embed.fields.is_empty() {
        card = card.push(fields);
    }
    if let Some(media) = media {
        card = card.push(media);
    }
    if !embed.footer.is_empty() {
        card = card.push(
            ctx.cover_plain(
                &embed.footer,
                text(embed.footer.as_str())
                    .size(theme.type_size("small", 12.0))
                    .font(theme.font("small", REGULAR))
                    .color(theme.text),
            ),
        );
    }
    card
}

/// An embed's card round `content`: the bar at its left in `colour` (the
/// card's own grey without one, the accent in a theme that styles embeds),
/// its ground, the 1 px line a dark card has, its padding (10 above, 16
/// below and at its end, 12 after the bar), a theme's embed art and
/// outline, at most `EMBED_WIDTH` wide. A plugin's card under a message is
/// drawn in it too.
pub(crate) fn card_frame<'a>(
    ctx: crate::ctx::Ctx<'a>,
    beside: Element<'a, Message>,
    colour: Option<u32>,
) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let theme_embeds = ctx
        .themes
        .content(&theme.id, ctx.layout.theme_content.contains(&theme.id))
        .is_some_and(|c| c.embeds == yapfast_core::themes::content::Follow::Theme);
    // Discord's dark card has a 1px line round it, in a step above its
    // ground, that its bar covers on the left.
    let (stock_bar, stock_ground, line) = if theme.bonfire {
        (
            colour.map_or(hex(0x3a3a40), hex),
            hex(0x242429),
            Some(hex(0x313137)),
        )
    } else {
        (colour.map_or(theme.edge, hex), theme.sidebar, None)
    };
    let bar_ink = if theme_embeds {
        theme.accent
    } else {
        stock_bar
    };
    let surface = yapfast_core::themes::package::art::ArtSurface::Embed;
    let decorated =
        ctx.themes.decorates(&theme.id, surface) || theme.package_paint("embed").is_some();
    let ground = if decorated {
        Color::TRANSPARENT
    } else {
        stock_ground
    };
    let line = line.filter(|_| !decorated);
    let mut border = theme.surface_border("embed", 4.0, 0.0, Color::TRANSPARENT);
    let outline_fallback = border;
    if theme.outline("embed").is_some() {
        border.width = 0.0;
    }
    let shadow = theme.surface_shadow("embed", iced::Shadow::default());
    let inset = if line.is_some() { 1.0 } else { 0.0 };
    let body = container(
        container(beside)
            .padding(Padding {
                top: 10.0,
                bottom: 16.0,
                left: 12.0,
                right: 16.0,
            })
            .style(move |_| rounded(ground, 0)),
    )
    .padding(Padding {
        top: inset,
        bottom: inset,
        right: inset,
        left: 0.0,
    });
    let shown = row![controls::bar(bar_ink, EMBED_BAR, Length::Fill), body].height(Length::Shrink);
    let edge = line.unwrap_or(ground);
    // Discord leaves 3px under an embed, measured against its next message.
    let shown = container(
        container(shown)
            .max_width(EMBED_WIDTH)
            .clip(true)
            .style(move |_| iced::widget::container::Style {
                background: Some(edge.into()),
                border,
                shadow,
                ..Default::default()
            }),
    )
    .padding(Padding::ZERO.top(4).bottom(3));
    let shown = crate::theme_art::surface(shown, ctx, surface);
    let shown = crate::theme_art::outlined(
        shown,
        ctx,
        yapfast_core::themes::layout::BorderPlace::Embed,
        "embed",
        4.0,
        outline_fallback.width,
        outline_fallback.color,
    );
    // A theme's ground, art or outline round the card takes the room it's
    // given, so the card's cap holds them too: else a packaged theme's card
    // runs to the timeline's right edge in a wide window.
    container(shown).max_width(EMBED_WIDTH).into()
}
