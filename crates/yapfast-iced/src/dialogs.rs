//! Dialogs over the dimmed window, drawn in the kit's frame
//! ([`crate::dialog`]): Delete's confirmation, the question before
//! following a masked link and the one before removing a message's embeds.

use iced::{
    Element, Length, Task,
    keyboard::key,
    widget::{Space, column, container, row, text},
};
use yapfast_core::application::Action;

use crate::{
    app::{App, Message},
    controls::{Kind, action},
    ctx::Ctx,
    dialog::{CONFIRM_WIDTH, dialog},
    fonts::{BOLD, MEDIUM, SEMIBOLD},
};
use yapfast_core::i18n::tr;

/// The dialogs' answers.
#[derive(Clone, Debug)]
pub enum Event {
    /// The delete confirmation's answers.
    ConfirmDelete,
    CancelDelete,
    /// The question before a masked link: visit it, or go back.
    Leave(bool),
    /// The question before removing a message's embeds: remove them, or
    /// cancel.
    Suppress(bool),
}

/// What each answer does.
pub fn update(app: &mut App, event: Event) -> Task<Message> {
    match event {
        Event::ConfirmDelete => {
            app.client.dispatch(Action::ConfirmDelete);
            Task::batch([app.sync(), crate::composer::refocus(app)])
        }
        Event::CancelDelete => {
            app.client.dispatch(Action::CancelDelete);
            Task::batch([app.sync(), crate::composer::refocus(app)])
        }
        Event::Leave(visit) => leave(app, visit),
        Event::Suppress(remove) => suppress(app, remove),
    }
}

/// The confirmation's keys: Escape cancels, Enter does what the focused
/// button does, Tab and the side arrows go round the two buttons.
pub fn confirm_key(app: &mut App, named: Option<key::Named>) -> Task<Message> {
    match named {
        Some(key::Named::Escape) => app.update(Message::Dialog(Event::CancelDelete)),
        Some(key::Named::Enter) => {
            if app.confirm_focus {
                app.update(Message::Dialog(Event::ConfirmDelete))
            } else {
                app.update(Message::Dialog(Event::CancelDelete))
            }
        }
        Some(key::Named::Tab | key::Named::ArrowLeft | key::Named::ArrowRight) => {
            app.confirm_focus = !app.confirm_focus;
            Task::none()
        }
        _ => Task::none(),
    }
}

/// The message text parsed once when a delete confirmation opens.
#[derive(Default)]
pub struct DeletePreview {
    item: Option<String>,
    body: Option<crate::markdown::Body>,
    embeds: Vec<crate::timeline::EmbedText>,
}

impl DeletePreview {
    pub fn sync(
        &mut self,
        state: &yapfast_core::application::AppState,
        theme: &crate::theme::Theme,
    ) {
        let item = state.confirm_delete.as_deref();
        if self.item.as_deref() == item {
            return;
        }
        self.item = item.map(str::to_owned);
        let message = item.and_then(|item| state.message(item));
        use crate::theme::rgb;
        self.embeds = message
            .map(|message| crate::timeline::embed_text(message, rgb(theme.mention)))
            .unwrap_or_default();
        self.body = message.map(|message| {
            crate::timeline::message_body(
                message,
                rgb(theme.mention),
                rgb(theme.text),
                rgb(theme.muted),
                |_| false,
            )
        });
    }

    pub fn view<'a>(&'a self, focus: bool, cx: Ctx<'a>) -> Option<Element<'a, Message>> {
        const WIDTH: f32 = 520.0;
        let item = cx.state.confirm_delete.as_deref()?;
        let theme = cx.look.theme;
        let cancel = Message::Dialog(Event::CancelDelete);
        let header = container(
            column![
                cx.look.dialog_head(tr("Delete Message"), cancel.clone()),
                text(tr("Are you sure you want to delete this message?"))
                    .size(15)
                    .color(theme.secondary),
            ]
            .spacing(8),
        )
        .padding([16, 20]);
        let mut content = column![header];
        if let Some(message) = cx.state.message(item) {
            let heading = row![
                text(message.author.as_str())
                    .font(MEDIUM)
                    .color(message.color.map_or(theme.text, crate::style::hex)),
                text(message.time.as_str()).size(12).color(theme.secondary),
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center);
            let mut preview = column![heading].spacing(4).width(Length::Fill);
            if let Some(body) = &self.body {
                preview = preview.push(
                    cx.body_view(
                        body,
                        usize::MAX,
                        crate::markdown::FIRST_PART,
                        crate::markdown::Look {
                            size: crate::message::text_size(cx),
                            line_height: crate::message::line_height(cx),
                            ink: theme.text,
                        },
                    )
                    .map(|_| Message::Nothing),
                );
            }
            if cx.layout.prefs.link_previews.unwrap_or(true) {
                let width = WIDTH.min(cx.look.window.width - 48.0) - 116.0;
                for (place, (embed, laid)) in message.embeds.iter().zip(&self.embeds).enumerate() {
                    preview = preview.push(
                        crate::message::embed::embed(
                            cx,
                            usize::MAX,
                            message,
                            place,
                            embed,
                            laid,
                            width,
                        )
                        .map(|_| Message::Nothing),
                    );
                }
            }
            let card = container(
                row![
                    cx.face(crate::pictures::Face::new(
                        message.avatar.as_deref(),
                        &message.author,
                        40.0,
                    )),
                    preview,
                ]
                .spacing(12),
            )
            .width(Length::Fill)
            .padding(12)
            .style(move |_| crate::style::rounded(theme.sunken, 8));
            let preview = crate::widgets::scroll_view(container(card).padding([12, 20]))
                .height(Length::Shrink)
                .width(Length::Fill)
                .style(crate::style::scrollbar(theme));
            content = content
                .push(crate::form::rule(theme))
                .push(container(preview).max_height((cx.look.window.height - 272.0).max(60.0)))
                .push(crate::form::rule(theme));
        }
        // Discord's protip, word for word, "delete message" in bold.
        let tip: iced::widget::text::Rich<'_, (), Message> = iced::widget::rich_text![
            iced::widget::span(tr("You can hold down shift when clicking ")),
            iced::widget::span(tr("delete message")).font(BOLD),
            iced::widget::span(tr(" to bypass this confirmation entirely.")),
        ]
        .size(14)
        .line_height(iced::Pixels(16.0))
        .color(theme.text);
        let footer = column![
            column![
                text(tr("Protip:"))
                    .size(14)
                    .font(SEMIBOLD)
                    .color(theme.live),
                tip
            ],
            row![
                action(theme, tr("Cancel"), Kind::Plain, Some(cancel.clone()))
                    .wide(38.0)
                    .ring(!focus),
                action(
                    theme,
                    tr("Delete"),
                    Kind::Danger,
                    Some(Message::Dialog(Event::ConfirmDelete))
                )
                .wide(38.0)
                .ring(focus),
            ]
            .spacing(8),
        ]
        .spacing(10);
        content = content.push(container(footer).padding([16, 20]));
        Some(dialog(theme, content.into(), WIDTH, cancel))
    }
}

/// The question before following a masked link (one whose words aren't
/// where it goes): where it goes, Go back and Visit site. Escape goes back,
/// Enter visits.
pub fn leaving_view<'a>(link: Option<&'a str>, cx: Ctx<'a>) -> Option<Element<'a, Message>> {
    let link = link?;
    let theme = cx.look.theme;
    let sunken = theme.sunken;
    let body = column![
        text(tr("Leaving Yapfast"))
            .size(18)
            .font(BOLD)
            .color(theme.text),
        text(tr("This link goes to"))
            .size(15)
            .color(theme.secondary),
        text(yapfast_core::links::host(link))
            .size(17)
            .font(BOLD)
            .color(theme.text),
        container(
            text(link)
                .size(14)
                .color(theme.secondary)
                .wrapping(text::Wrapping::Glyph),
        )
        .padding([8, 10])
        .width(Length::Fill)
        .style(move |_| crate::style::rounded(sunken, 6)),
        row![
            Space::new().width(Length::Fill),
            action(
                theme,
                tr("Go back"),
                Kind::Ghost,
                Some(Message::Dialog(Event::Leave(false)))
            ),
            action(
                theme,
                tr("Visit site"),
                Kind::Primary,
                Some(Message::Dialog(Event::Leave(true)))
            ),
        ]
        .spacing(8),
    ]
    .spacing(12)
    .padding(20);
    Some(dialog(
        theme,
        body.into(),
        CONFIRM_WIDTH,
        Message::Dialog(Event::Leave(false)),
    ))
}

/// The question's answer: the link opens, or not.
pub fn leave(app: &mut App, visit: bool) -> Task<Message> {
    if let Some(link) = app.leaving.take()
        && visit
    {
        crate::browser::open(&link);
    }
    Task::none()
}

/// The question before removing a message's embeds, in Discord's words:
/// Cancel and Remove All Embeds, which Enter presses. Holding Shift on the
/// `×` skips it.
pub fn suppress_view<'a>(item: Option<&'a str>, cx: Ctx<'a>) -> Option<Element<'a, Message>> {
    item?;
    let theme = cx.look.theme;
    let cancel = Message::Dialog(Event::Suppress(false));
    let body = column![
        text(tr("Are you sure?"))
            .size(20)
            .font(BOLD)
            .color(theme.text),
        text(tr(
            "This will remove all embeds on this message for everyone."
        ))
        .size(16)
        .color(theme.text),
        text(tr("Hold shift when clearing embeds to skip this modal."))
            .size(16)
            .color(theme.secondary),
        row![
            Space::new().width(Length::Fill),
            action(theme, tr("Cancel"), Kind::Ghost, Some(cancel.clone())),
            action(
                theme,
                tr("Remove All Embeds"),
                Kind::Primary,
                Some(Message::Dialog(Event::Suppress(true)))
            )
            .ring(true),
        ]
        .spacing(8),
    ]
    .spacing(12)
    .padding(16);
    Some(dialog(theme, body.into(), CONFIRM_WIDTH, cancel))
}

/// The question's answer: the message's embeds go for everyone, or stay.
pub fn suppress(app: &mut App, remove: bool) -> Task<Message> {
    match app.suppressing.take() {
        Some(item) if remove => {
            app.client
                .dispatch(Action::SuppressEmbeds(item.to_string()));
            app.sync()
        }
        _ => Task::none(),
    }
}

/// An emoji to pick in a form: 40 px on a sunken ground, the emoji chosen
/// (`key`) or a smile with a plus, and with one, a small badge on its
/// corner that takes it off.
pub fn emoji_slot<'a>(
    ctx: crate::ctx::Ctx<'a>,
    key: Option<&'a str>,
    pick: Message,
    remove: Message,
) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let face: Element<'a, Message> = match key {
        Some(key) => crate::suggest::emoji_face(ctx, key, 22),
        None => ctx
            .look
            .glyph(crate::pictures::Icon::SmilePlus, 20, theme.secondary)
            .into(),
    };
    let pick = iced::widget::button(container(face).center(40))
        .padding(0)
        .width(40)
        .height(40)
        .on_press(pick)
        .style(crate::controls::lit_style(
            Some(theme.sunken),
            theme.hover,
            6.0,
        ));
    if key.is_none() {
        return pick.into();
    }
    let (faint, danger, raised) = (theme.faint, theme.danger, theme.raised);
    let remove = iced::widget::button(
        container(ctx.look.glyph(crate::pictures::Icon::X, 10, theme.text)).center(14),
    )
    .padding(0)
    .width(18)
    .height(18)
    .on_press(remove)
    .style(move |_, status| iced::widget::button::Style {
        background: Some(
            if crate::controls::lights(status) {
                danger
            } else {
                faint
            }
            .into(),
        ),
        border: iced::Border {
            color: raised,
            width: 2.0,
            radius: 9.0.into(),
        },
        ..Default::default()
    });
    iced::widget::stack![pick, crate::controls::placed(remove, 28.0, 0.0)].into()
}
