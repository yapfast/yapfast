//! Discord server onboarding questions and membership verification (rules
//! screening), shown in place of a server's conversation.

use iced::{
    Alignment, Color, Element, Length, Padding, Task,
    widget::{Row, Space, button, column, container, row, text},
};
use yapfast_core::{
    application::{Action, OnboardingScreen},
    chat::{OnboardingPrompt, ShownEmoji, VerificationAnswer, VerificationForm, VerificationKind},
};

use crate::{
    app::{App, Message},
    controls::{self, Kind},
    fonts::{BOLD, MEDIUM, SEMIBOLD},
    pictures::Icon,
    style::{outlined, rounded, scrollbar},
    widgets::{Pic, scroll_view},
};

const CARD_MAX_WIDTH: f32 = 680.0;
const OPTION_EMOJI: u32 = 20;

#[derive(Clone, Debug)]
pub enum Event {
    Open { server: String, edit_prompts: bool },
    ToggleOption { prompt: String, option: String },
    Next,
    Back,
    Submit,
    Dismiss,
    Retry,
    Terms(usize, bool),
    Text(usize, String),
    Choice(usize, usize),
}

pub fn update(app: &mut App, event: Event) -> Task<Message> {
    match event {
        Event::Open {
            server,
            edit_prompts,
        } => app.client.dispatch(Action::OpenOnboarding {
            server,
            edit_prompts,
        }),
        Event::ToggleOption { prompt, option } => {
            app.client
                .dispatch(Action::ToggleOnboardingOption { prompt, option });
        }
        Event::Next => app.client.dispatch(Action::OnboardingNext),
        Event::Back => app.client.dispatch(Action::OnboardingBack),
        Event::Submit => app.client.dispatch(Action::SubmitOnboarding),
        Event::Dismiss => app.client.dispatch(Action::DismissOnboarding),
        Event::Retry => {
            if let Some(screen) = app.client.state().onboarding() {
                let server = screen.server.clone();
                let edit_prompts = screen.editing;
                app.client.dispatch(Action::OpenOnboarding {
                    server,
                    edit_prompts,
                });
            }
        }
        Event::Terms(index, agreed) => {
            app.client
                .dispatch(Action::SetVerificationTerms { index, agreed });
        }
        Event::Text(index, text) => {
            app.client
                .dispatch(Action::SetVerificationText { index, text });
        }
        Event::Choice(index, choice) => {
            app.client
                .dispatch(Action::SetVerificationChoice { index, choice });
        }
    }
    app.sync()
}

/// Custom emoji picture URLs shown by the open onboarding screen, so the
/// picture pipeline downloads them while the flow is visible.
pub fn onboarding_pictures(app: &App) -> Vec<&str> {
    let Some(screen) = app.client.state().onboarding() else {
        return Vec::new();
    };
    screen
        .prompts
        .iter()
        .flat_map(|prompt| &prompt.options)
        .filter_map(|option| option.emoji.as_ref()?.picture.as_deref())
        .collect()
}

/// The onboarding / membership verification view, while open for the current server.
pub fn view<'a>(ctx: crate::ctx::Ctx<'a>) -> Option<Element<'a, Message>> {
    let screen = ctx.state.onboarding()?;
    let theme = ctx.look.theme;

    let body: Element<'a, Message> = if screen.loading {
        container(
            column![
                text(screen.server_name.as_str())
                    .size(15)
                    .font(SEMIBOLD)
                    .color(theme.secondary),
                text(crate::i18n::tr!(ctx.i18n, "Loading server onboarding..."))
                    .size(18)
                    .font(BOLD)
                    .color(theme.text),
            ]
            .spacing(8)
            .align_x(Alignment::Center),
        )
        .padding(40)
        .center_x(Length::Fill)
        .into()
    } else if screen.total_steps() == 0 {
        let error = screen
            .error
            .as_deref()
            .unwrap_or(crate::i18n::tr!(ctx.i18n, "Nothing to complete right now."));
        column![
            text(screen.server_name.as_str())
                .size(15)
                .font(SEMIBOLD)
                .color(theme.secondary),
            text(error).size(15).color(theme.danger),
            row![
                controls::action(
                    theme,
                    crate::i18n::tr!(ctx.i18n, "Retry"),
                    Kind::Primary,
                    Some(Message::Onboarding(Event::Retry)),
                ),
                controls::action(
                    theme,
                    crate::i18n::tr!(ctx.i18n, "Dismiss"),
                    Kind::Ghost,
                    Some(Message::Onboarding(Event::Dismiss)),
                ),
            ]
            .spacing(8),
        ]
        .spacing(16)
        .padding(28)
        .into()
    } else if let Some(prompt) = screen.current_prompt() {
        prompt_view(ctx, screen, prompt)
    } else if let Some(form) = &screen.verification {
        verification_view(ctx, screen, form)
    } else {
        Space::new().into()
    };

    let (ground, edge) = (theme.sidebar, theme.line);
    let card = container(body)
        .width(Length::Fill)
        .max_width(CARD_MAX_WIDTH)
        .style(move |_| outlined(ground, edge, 12.0));

    let page = container(card)
        .padding(24)
        .width(Length::Fill)
        .center_x(Length::Fill);

    Some(
        scroll_view(page)
            .height(Length::Fill)
            .width(Length::Fill)
            .style(scrollbar(theme))
            .into(),
    )
}

fn prompt_view<'a>(
    ctx: crate::ctx::Ctx<'a>,
    screen: &'a OnboardingScreen,
    prompt: &'a OnboardingPrompt,
) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let total = screen.total_steps();
    let step_label = crate::i18n::tr!(ctx.i18n, "Question {current} of {total}")
        .replace("{current}", &(screen.step + 1).to_string())
        .replace("{total}", &total.to_string());
    let selected = screen.selected_for(&prompt.id);

    let mut option_cards: Vec<Element<'a, Message>> = Vec::with_capacity(prompt.options.len());
    for option in &prompt.options {
        let active = selected.iter().any(|id| id == &option.id);
        let (ground, hover_ground, edge, edge_lit) = if active {
            (
                theme.accent_soft,
                theme.accent_soft,
                Color {
                    a: 0.85,
                    ..theme.accent
                },
                theme.accent,
            )
        } else {
            (theme.raised, theme.hover, theme.line, theme.active)
        };
        let mut label_col = column![
            text(option.title.as_str())
                .size(15)
                .font(SEMIBOLD)
                .color(theme.text)
        ]
        .spacing(2);
        if !option.description.is_empty() {
            label_col = label_col.push(
                text(option.description.as_str())
                    .size(13)
                    .color(theme.secondary),
            );
        }
        let mut content = row![].spacing(10).align_y(Alignment::Center);
        if let Some(emoji) = &option.emoji {
            content = content.push(option_emoji(ctx, emoji));
        }
        content = content.push(label_col);
        if active {
            content = content.push(ctx.look.glyph(Icon::Check, 16, theme.accent));
        }
        let press = (!screen.submitting).then(|| {
            Message::Onboarding(Event::ToggleOption {
                prompt: prompt.id.clone(),
                option: option.id.clone(),
            })
        });
        let pill = button(
            container(content)
                .padding([10, 14])
                .align_y(Alignment::Center),
        )
        .padding(0)
        .on_press_maybe(press)
        .style(controls::outlined_lit_style(
            ground,
            hover_ground,
            edge,
            edge_lit,
            10.0,
        ));
        option_cards.push(pill.into());
    }

    let options = Row::from_vec(option_cards)
        .spacing(10)
        .wrap()
        .vertical_spacing(10);

    let hint = if prompt.required && prompt.single_select {
        crate::i18n::tr!(ctx.i18n, "Required. Choose one.")
    } else if prompt.required {
        crate::i18n::tr!(ctx.i18n, "Required. Choose at least one.")
    } else if prompt.single_select {
        crate::i18n::tr!(ctx.i18n, "Choose one.")
    } else {
        crate::i18n::tr!(ctx.i18n, "Choose all that apply.")
    };

    let primary_label = if screen.submitting {
        crate::i18n::tr!(ctx.i18n, "Saving...")
    } else if screen.is_last_step() {
        if screen.editing {
            crate::i18n::tr!(ctx.i18n, "Save")
        } else {
            crate::i18n::tr!(ctx.i18n, "Finish")
        }
    } else if selected.is_empty() && !prompt.required {
        crate::i18n::tr!(ctx.i18n, "Skip")
    } else {
        crate::i18n::tr!(ctx.i18n, "Next")
    };

    let mut content = column![
        row![
            text(screen.server_name.as_str())
                .size(13)
                .font(SEMIBOLD)
                .color(theme.secondary),
            Space::new().width(Length::Fill),
            text(step_label).size(13).font(MEDIUM).color(theme.muted),
        ]
        .align_y(Alignment::Center),
        text(prompt.title.as_str())
            .size(22)
            .font(BOLD)
            .color(theme.text),
        options,
    ]
    .spacing(16)
    .padding(28);

    if let Some(error) = &screen.error {
        content = content.push(text(error.as_str()).size(13).color(theme.danger));
    }

    let mut footer = row![].spacing(10).align_y(Alignment::Center);
    if screen.step > 0 {
        footer = footer.push(controls::action(
            theme,
            crate::i18n::tr!(ctx.i18n, "Back"),
            Kind::Ghost,
            (!screen.submitting).then_some(Message::Onboarding(Event::Back)),
        ));
    } else {
        footer = footer.push(controls::action(
            theme,
            crate::i18n::tr!(ctx.i18n, "Dismiss"),
            Kind::Ghost,
            (!screen.submitting).then_some(Message::Onboarding(Event::Dismiss)),
        ));
    }
    footer = footer
        .push(Space::new().width(Length::Fill))
        .push(text(hint).size(13).color(theme.muted))
        .push(controls::action(
            theme,
            primary_label,
            Kind::Primary,
            screen
                .can_advance()
                .then_some(Message::Onboarding(Event::Next)),
        ));

    let bar_ground = theme.raised;
    let line = theme.line;
    column![
        content,
        controls::bar(line, Length::Fill, 1),
        container(footer)
            .padding([14, 24])
            .width(Length::Fill)
            .style(move |_| rounded(bar_ground, 0)),
    ]
    .into()
}

fn verification_view<'a>(
    ctx: crate::ctx::Ctx<'a>,
    screen: &'a OnboardingScreen,
    verification: &'a VerificationForm,
) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let mut content = column![
        text(screen.server_name.as_str())
            .size(13)
            .font(SEMIBOLD)
            .color(theme.secondary),
        text(crate::i18n::tr!(ctx.i18n, "Before you can talk here..."))
            .size(22)
            .font(BOLD)
            .color(theme.text),
    ]
    .spacing(12)
    .padding(28);

    if let Some(description) = &verification.description {
        content = content.push(text(description.as_str()).size(14).color(theme.secondary));
    }

    for (index, field) in verification.fields.iter().enumerate() {
        match &field.kind {
            VerificationKind::Terms => {
                let mut rules = column![
                    text(field.label.as_str())
                        .size(13)
                        .font(BOLD)
                        .color(theme.muted)
                ]
                .spacing(8);
                for (rule_index, rule) in field.values.iter().enumerate() {
                    rules = rules.push(
                        row![
                            text(format!("{}.", rule_index + 1))
                                .size(14)
                                .font(SEMIBOLD)
                                .color(theme.muted),
                            text(rule.as_str()).size(14).color(theme.text),
                        ]
                        .spacing(8),
                    );
                }
                let agreed = matches!(field.answer, Some(VerificationAnswer::Terms(true)));
                let agree_row = button(
                    row![
                        ctx.look.checkbox(agreed, screen.submitting),
                        text(crate::i18n::tr!(
                            ctx.i18n,
                            "I have read and agree to the rules"
                        ))
                        .size(14)
                        .font(MEDIUM)
                        .color(theme.text),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                )
                .padding([4, 2])
                .on_press_maybe(
                    (!screen.submitting)
                        .then_some(Message::Onboarding(Event::Terms(index, !agreed))),
                )
                .style(controls::lit_style(None, theme.hover, 6.0));
                let raised = theme.raised;
                content = content.push(
                    container(column![rules, agree_row].spacing(14))
                        .padding(16)
                        .width(Length::Fill)
                        .style(move |_| rounded(raised, 8)),
                );
            }
            VerificationKind::TextInput | VerificationKind::Paragraph => {
                let value = match &field.answer {
                    Some(VerificationAnswer::Text(text)) => text.as_str(),
                    _ => "",
                };
                let input = controls::field(
                    theme,
                    iced::widget::Id::unique(),
                    crate::i18n::tr!(ctx.i18n, "Write your answer..."),
                    value,
                    false,
                    !screen.submitting,
                )
                .on_input(move |text| Message::Onboarding(Event::Text(index, text)));
                content = content.push(
                    column![
                        text(field.label.as_str())
                            .size(14)
                            .font(SEMIBOLD)
                            .color(theme.text),
                        input,
                    ]
                    .spacing(6),
                );
            }
            VerificationKind::MultipleChoice => {
                let chosen = match field.answer {
                    Some(VerificationAnswer::Choice(choice)) => Some(choice),
                    _ => None,
                };
                let mut choices = column![
                    text(field.label.as_str())
                        .size(14)
                        .font(SEMIBOLD)
                        .color(theme.text)
                ]
                .spacing(6);
                for (choice_index, label) in field.choices.iter().enumerate() {
                    let active = chosen == Some(choice_index);
                    let (ground, edge) = if active {
                        (theme.accent_soft, theme.accent)
                    } else {
                        (theme.raised, theme.line)
                    };
                    let mut choice_row = row![
                        text(label.as_str()).size(14).color(theme.text),
                        Space::new().width(Length::Fill),
                    ]
                    .align_y(Alignment::Center);
                    if active {
                        choice_row = choice_row.push(ctx.look.glyph(Icon::Check, 16, theme.accent));
                    }
                    let btn = button(choice_row)
                        .padding([8, 12])
                        .width(Length::Fill)
                        .on_press_maybe(
                            (!screen.submitting)
                                .then_some(Message::Onboarding(Event::Choice(index, choice_index))),
                        )
                        .style(controls::outlined_lit_style(
                            ground,
                            theme.hover,
                            edge,
                            theme.active,
                            8.0,
                        ));
                    choices = choices.push(btn);
                }
                content = content.push(choices);
            }
            VerificationKind::Other(_) => {}
        }
    }

    if let Some(error) = &screen.error {
        content = content.push(text(error.as_str()).size(13).color(theme.danger));
    }

    let mut footer = row![].spacing(10).align_y(Alignment::Center);
    if screen.step > 0 {
        footer = footer.push(controls::action(
            theme,
            crate::i18n::tr!(ctx.i18n, "Back"),
            Kind::Ghost,
            (!screen.submitting).then_some(Message::Onboarding(Event::Back)),
        ));
    } else {
        footer = footer.push(controls::action(
            theme,
            crate::i18n::tr!(ctx.i18n, "Dismiss"),
            Kind::Ghost,
            (!screen.submitting).then_some(Message::Onboarding(Event::Dismiss)),
        ));
    }
    footer = footer
        .push(Space::new().width(Length::Fill))
        .push(controls::action(
            theme,
            if screen.submitting {
                crate::i18n::tr!(ctx.i18n, "Submitting...")
            } else {
                crate::i18n::tr!(ctx.i18n, "Submit")
            },
            Kind::Primary,
            screen
                .can_advance()
                .then_some(Message::Onboarding(Event::Submit)),
        ));

    let bar_ground = theme.raised;
    let line = theme.line;
    column![
        content,
        controls::bar(line, Length::Fill, 1),
        container(footer)
            .padding(Padding::from([14, 24]))
            .width(Length::Fill)
            .style(move |_| rounded(bar_ground, 0)),
    ]
    .into()
}

fn option_emoji<'a>(ctx: crate::ctx::Ctx<'a>, emoji: &'a ShownEmoji) -> Element<'a, Message> {
    let handle = match &emoji.picture {
        Some(url) => ctx.picture(url, OPTION_EMOJI, OPTION_EMOJI, false),
        None => emojis::get(&emoji.text)
            .and_then(|found| ctx.emoji_picture(found.as_str(), OPTION_EMOJI)),
    };
    match handle {
        Some(handle) => Pic::square(handle, OPTION_EMOJI as f32).into(),
        None => text(emoji.text.as_str()).size(16).into(),
    }
}

/// Banner shown above a server's conversation while onboarding or membership
/// verification is still unfinished (e.g. after dismissing the flow).
pub fn banner<'a>(ctx: crate::ctx::Ctx<'a>) -> Option<Element<'a, Message>> {
    let server = ctx.state.pending_server_onboarding()?;
    let theme = ctx.look.theme;
    let raised = theme.surface_paint("raised");
    let (words, button_label) = if server.pending_verification {
        (
            crate::i18n::tr!(
                ctx.i18n,
                "You must complete a few more steps before you can talk in this server."
            ),
            crate::i18n::tr!(ctx.i18n, "Complete"),
        )
    } else {
        (
            crate::i18n::tr!(
                ctx.i18n,
                "Finish this server's onboarding questions to customize your channels and roles."
            ),
            crate::i18n::tr!(ctx.i18n, "Start"),
        )
    };
    let note = container(
        row![
            ctx.look.glyph(Icon::Shield, 18, theme.accent),
            text(words).size(14).color(theme.text).width(Length::Fill),
            controls::action(
                theme,
                button_label,
                Kind::Primary,
                Some(Message::Onboarding(Event::Open {
                    server: server.id.clone(),
                    edit_prompts: false,
                })),
            )
            .small(),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
    )
    .padding(Padding {
        top: 6.0,
        bottom: 6.0,
        left: 16.0,
        right: 12.0,
    })
    .width(Length::Fill)
    .style(move |_| container::Style {
        background: Some(raised),
        ..Default::default()
    });
    Some(note.into())
}
