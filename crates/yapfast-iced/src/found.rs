//! A message found: a pinned message, a search's result, or the message a
//! thread starts from. Its author's avatar, name in their role colour and
//! when it was sent, its text (eight lines at most), its first pictures
//! smaller, its poll's card (not to be voted in), its embeds' cards (text
//! alone) and its other files' names. A click on it, or on Jump under the
//! pointer, shows the message.

use std::sync::Arc;

use iced::{
    Alignment, Element, Length, Padding,
    widget::{Space, button, column, container, row, stack},
};
use yapfast_core::chat::{ChatMessage, FOUND_PICTURES, Placement};

use crate::{
    app::{App, Message},
    controls::{self, Kind},
    elide::elide,
    fonts::SEMIBOLD,
    markdown::{FIRST_PART, Look},
    media::{Gallery, Shot},
    pictures::{Face, Icon},
    style::hex,
    timeline::{LINE_HEIGHT, Laid},
};
use yapfast_core::i18n::{self, tr};

/// Its pictures' gallery at its widest, its text at its most lines, its
/// avatar.
const GALLERY: f32 = 300.0;
const LINES: f32 = 8.0;
const AVATAR: f32 = 36.0;
/// A sticker's picture on the card.
const STICKER: f32 = 64.0;
/// No timeline's row: its text's pieces select nothing.
const NO_ROW: usize = usize::MAX;

/// A message found and its text laid out, made once as it's found.
#[derive(Clone)]
pub struct Found {
    pub message: Arc<ChatMessage>,
    pub body: Arc<Laid>,
    /// When it was sent, as its card says it.
    pub when: String,
}

/// `message` found, laid out once for its card.
pub fn found(app: &App, message: Arc<ChatMessage>) -> Found {
    found_marked(app, message, &yapfast_core::search_words::Words::default())
}

/// `message` found by a search for `words`, which its text highlights.
pub fn found_marked(
    app: &App,
    message: Arc<ChatMessage>,
    words: &yapfast_core::search_words::Words,
) -> Found {
    let revealed = &app.timeline.revealed;
    let mut body = crate::timeline::body_of(
        &message,
        crate::theme::rgb(app.theme.mention),
        crate::theme::rgb(app.theme.text),
        crate::theme::rgb(app.theme.muted),
        |spoiler| revealed.contains(&format!("{}/{spoiler}", message.item)),
        |block| crate::code::spans(app.client.state(), block),
        |item| crate::code::decor(app.client.state(), item),
        |guild, channel| crate::timeline::discord_link_room(app.client.state(), guild, channel),
    );
    crate::markdown::highlight(&mut body.body, words);
    let now = yapfast_core::clock::now_ms() / 1000;
    let when = if message.timestamp == 0 {
        String::new()
    } else {
        yapfast_core::clock::sent(
            message.timestamp,
            now,
            app.layout.prefs.twelve_hour(),
            false,
        )
    };
    Found {
        message,
        body: Arc::new(body),
        when,
    }
}

/// A found message's card; a click on it sends `jump`.
pub fn found_view<'a>(
    ctx: crate::ctx::Ctx<'a>,
    found: &'a Found,
    jump: Message,
) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let message = &found.message;
    let words = found_words(ctx, found, Some(52.0), LINES);
    let face = ctx.face(Face::new(
        message.avatar.as_deref(),
        &message.author,
        AVATAR,
    ));
    let content = row![container(face).align_y(Alignment::Start), words]
        .spacing(12)
        .padding(12);
    let (rest, lit, edge) = (theme.chat, theme.hover, theme.line);
    let card = button(content)
        .padding(0)
        .width(Length::Fill)
        .on_press(jump.clone())
        .style(controls::outlined_lit_style(rest, lit, edge, edge, 8.0));
    let jump_button =
        container(controls::action(theme, tr("Jump"), Kind::Plain, Some(jump)).small())
            .width(Length::Fill)
            .padding(8)
            .align_x(Alignment::End);
    crate::widgets::Hover::new(card, jump_button).into()
}

/// What a found message shows beside its avatar: with `head`, its author's
/// name and when it was sent, that much room kept at their right; then its
/// text, `lines` lines at most, its stickers, first pictures, poll, embeds'
/// cards (text alone) and other files' names.
pub fn found_words<'a>(
    ctx: crate::ctx::Ctx<'a>,
    found: &'a Found,
    head: Option<f32>,
    lines: f32,
) -> iced::widget::Column<'a, Message> {
    let theme = ctx.look.theme;
    let message = &found.message;
    let name_ink = message.color.map_or(theme.text, hex);
    let mut words = column![].spacing(2).width(Length::Fill);
    if let Some(room) = head {
        words = words.push(
            container(
                row![
                    ctx.cover(
                        crate::privacy::Detail::DisplayNames,
                        elide(message.author.as_str())
                            .size(theme.type_size("names", 15.0))
                            .font(theme.font("names", SEMIBOLD))
                            .color(name_ink)
                    ),
                    elide(found.when.as_str())
                        .size(theme.type_size("time", 12.0))
                        .font(theme.font("time", crate::fonts::REGULAR))
                        .color(theme.muted),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .padding(Padding::ZERO.right(room)),
        );
    }
    if !message.body.trim().is_empty() {
        let body = ctx.body_view(
            &found.body.body,
            NO_ROW,
            FIRST_PART,
            Look {
                size: 15.0,
                line_height: LINE_HEIGHT,
                ink: theme.text,
            },
        );
        words = words
            .push(ctx.cover_message(container(body).max_height(LINE_HEIGHT * lines).clip(true)));
    }
    // Its stickers: each picture, small, when it's already here, or else
    // its name, so a message of a sticker alone isn't an empty card.
    for sticker in message
        .attachments
        .iter()
        .filter(|attachment| attachment.placement == Placement::Sticker)
    {
        words = words.push(
            ctx.private_shape(
                crate::privacy::Detail::Messages,
                match sticker.preview.as_ref() {
                    Some(picture) => ctx.shot(
                        Shot::new(Some(picture), iced::Size::new(STICKER, STICKER))
                            .animation_kind(crate::layout::AnimationKind::Sticker)
                            .fit(crate::media::Fit::Contain)
                            .bare(),
                    ),
                    None => elide(i18n::fill(tr("Sticker: {}"), &[&sticker.name]))
                        .size(14)
                        .color(theme.secondary)
                        .into(),
                },
                crate::message::PICTURE_RADIUS,
            ),
        );
    }
    let gallery = Gallery::of(
        &message.attachments[..message.attachments.len().min(FOUND_PICTURES + 4)],
        Placement::Message,
        GALLERY,
    );
    let mut shown = Vec::new();
    if !gallery.is_empty() {
        let mut cells = stack![
            Space::new()
                .width(gallery.size.width)
                .height(gallery.size.height)
        ];
        for &(at, cell) in gallery.cells.iter().take(FOUND_PICTURES) {
            shown.push(at);
            let attachment = &message.attachments[at];
            let shot = ctx.shot(
                Shot::new(attachment.preview.as_ref(), cell.size())
                    .radius(crate::message::PICTURE_RADIUS)
                    .covered(attachment.spoiler),
            );
            let shot: Element<'a, Message> = if attachment.video && !attachment.spoiler {
                stack![
                    shot,
                    container(crate::message::attachments::play_badge(ctx)).center(Length::Fill)
                ]
                .into()
            } else {
                shot
            };
            cells = cells.push(controls::placed(shot, cell.x, cell.y));
        }
        words = words.push(
            container(ctx.private_shape(
                crate::privacy::Detail::Messages,
                cells,
                crate::message::PICTURE_RADIUS,
            ))
            .padding(Padding::ZERO.top(4)),
        );
    }
    // Nothing is done in it: a click on it goes to the card.
    if let Some(poll) = &message.poll {
        words = words.push(crate::polls::found_view(ctx, message, poll));
    }
    // Its embeds, text alone: a found card has no room for their pictures.
    // Turning link previews off hides them, as it does on the timeline.
    if ctx.layout.prefs.link_previews.unwrap_or(true) {
        for (embed, laid) in message.embeds.iter().zip(&found.body.embeds) {
            if let Some(card) = crate::message::embed::compact(ctx, embed, laid) {
                words = words.push(ctx.cover_message(card));
            }
        }
    }
    let files: Vec<&str> = message
        .attachments
        .iter()
        .enumerate()
        .filter(|(index, attachment)| {
            attachment.placement == Placement::Message && !shown.contains(index)
        })
        .map(|(_, attachment)| attachment.name.as_str())
        .collect();
    if !files.is_empty() {
        words = words.push(
            row![
                ctx.look.glyph(Icon::File, 14, theme.muted),
                ctx.cover_message(elide(files.join(", ")).size(13).color(theme.muted)),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        );
    }
    words
}
