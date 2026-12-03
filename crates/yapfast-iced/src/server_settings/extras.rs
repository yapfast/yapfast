//! Integrations (webhooks & bots), AutoMod, Welcome Screen, and Server Template
//! pages in Discord Server Settings.

use iced::{
    Alignment, Element, Length,
    widget::{Space, column, container, row, text},
};
use yapfast_core::application::{
    AutoModPage, IntegrationsPage, ServerExtraInput, ServerSettings, TemplatePage,
    WelcomeScreenPage,
};

use super::{Drop, Event, Screen, View, message};
use crate::{
    app::Message,
    controls::{Kind, action},
    fonts::{BOLD, MEDIUM},
    form,
    style::rounded,
};

fn extra(input: ServerExtraInput) -> Message {
    message(Event::Extra(input))
}

const TRIGGERS: [(u8, &str); 4] = [
    (1, "Custom Keywords"),
    (4, "Commonly Flagged Words"),
    (3, "Suspected Spam Content"),
    (5, "Mention Spam"),
];

fn trigger_label(trigger_type: u8) -> &'static str {
    match trigger_type {
        1 => "Custom Keywords",
        3 => "Spam",
        4 => "Commonly Flagged Words",
        5 => "Mention Spam",
        6 => "Member Profile",
        _ => "Rule",
    }
}

fn webhook_kind_label(kind: u8) -> &'static str {
    match kind {
        1 => "Incoming",
        2 => "Channel Follower",
        3 => "Application",
        _ => "Webhook",
    }
}

impl<'a> View<'a> {
    /// Server Settings > Integrations (Webhooks & Bots).
    pub(super) fn integrations_page(
        self,
        core: &'a ServerSettings,
        page: &'a IntegrationsPage,
        screen: &'a Screen,
    ) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let ready = !page.busy;
        let channels = self.cx.app.settings_channels(&core.server, false);
        let channel_name = |id: Option<&str>| -> String {
            id.and_then(|id| {
                channels
                    .iter()
                    .find(|(cid, _)| cid == id)
                    .map(|(_, name)| format!("#{name}"))
            })
            .unwrap_or_else(|| "Unknown channel".to_owned())
        };
        let selected_idx = page
            .new_channel
            .as_deref()
            .and_then(|id| channels.iter().position(|(cid, _)| cid == id))
            .or((!channels.is_empty()).then_some(0));
        let channel_labels: Vec<String> = channels.iter().map(|(_, n)| format!("#{n}")).collect();
        let channel_ids: Vec<String> = channels.iter().map(|(id, _)| id.clone()).collect();
        let channel_drop = form::dropdown(
            channel_labels,
            selected_idx,
            screen.open == Some(Drop::WebhookChannel),
            message(Event::Drop(Drop::WebhookChannel)),
            move |index| {
                if let Some(id) = channel_ids.get(index) {
                    extra(ServerExtraInput::WebhookChannel(id.clone()))
                } else {
                    Message::Nothing
                }
            },
        )
        .enabled(ready && !channels.is_empty())
        .view(self.cx.look);

        let create_row = row![
            form::entry(theme, "webhook-name", "Webhook name", &page.new_name)
                .on_input_maybe(ready.then_some(|t| extra(ServerExtraInput::WebhookName(t))))
                .width(Length::FillPortion(2)),
            container(channel_drop).width(Length::FillPortion(2)),
            action(
                theme,
                "New Webhook",
                Kind::Primary,
                (ready && !channels.is_empty()).then(|| extra(ServerExtraInput::CreateWebhook)),
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let mut webhook_rows = column![].spacing(8).width(Length::Fill);
        if page.webhooks.is_empty() {
            webhook_rows = webhook_rows.push(form::note(theme, "No webhooks in this server yet."));
        } else {
            for hook in &page.webhooks {
                let surface = theme.raised;
                let mut buttons: Vec<Element<'a, Message>> = Vec::new();
                if let Some(token) = &hook.token {
                    let url = format!("https://discord.com/api/webhooks/{}/{token}", hook.id);
                    buttons.push(
                        action(
                            theme,
                            "Copy URL",
                            Kind::Plain,
                            Some(message(Event::Copy(url))),
                        )
                        .into(),
                    );
                }
                buttons.push(
                    action(
                        theme,
                        "Delete",
                        Kind::Danger,
                        ready.then(|| extra(ServerExtraInput::DeleteWebhook(hook.id.clone()))),
                    )
                    .into(),
                );
                let subtitle = format!(
                    "{} · {}",
                    webhook_kind_label(hook.kind),
                    channel_name(hook.channel_id.as_deref())
                );
                webhook_rows = webhook_rows.push(
                    container(
                        row![
                            column![
                                text(&hook.name).size(14).font(BOLD).color(theme.text),
                                text(subtitle).size(12).color(theme.muted),
                            ]
                            .spacing(2)
                            .width(Length::Fill),
                            form::buttons(buttons),
                        ]
                        .spacing(12)
                        .align_y(Alignment::Center),
                    )
                    .padding([10, 12])
                    .width(Length::Fill)
                    .style(move |_| rounded(surface, 8)),
                );
            }
        }

        let mut integration_rows = column![].spacing(8).width(Length::Fill);
        if page.integrations.is_empty() {
            integration_rows =
                integration_rows.push(form::note(theme, "No apps or bots connected."));
        } else {
            for item in &page.integrations {
                let surface = theme.raised;
                let mut detail = item.kind.clone();
                if let Some(account) = &item.account_name {
                    detail.push_str(" · ");
                    detail.push_str(account);
                }
                if !item.enabled {
                    detail.push_str(" · Disabled");
                }
                integration_rows = integration_rows.push(
                    container(
                        column![
                            text(&item.name).size(14).font(BOLD).color(theme.text),
                            text(detail).size(12).color(theme.muted),
                        ]
                        .spacing(2),
                    )
                    .padding([10, 12])
                    .width(Length::Fill)
                    .style(move |_| rounded(surface, 8)),
                );
            }
        }

        form::page([
            form::title(theme, "Integrations"),
            form::note(
                theme,
                "Manage incoming webhooks and view bots or apps connected to this server.",
            ),
            form::group([
                form::heading(theme, "WEBHOOKS"),
                create_row.into(),
                webhook_rows.into(),
            ]),
            form::group([
                form::heading(theme, "BOTS AND APPS"),
                integration_rows.into(),
            ]),
        ])
    }

    /// Server Settings > AutoMod.
    pub(super) fn automod_page(
        self,
        page: &'a AutoModPage,
        screen: &'a Screen,
    ) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let ready = !page.busy;
        let trigger_idx = TRIGGERS
            .iter()
            .position(|(code, _)| *code == page.new_trigger)
            .unwrap_or(0);
        let trigger_drop = form::dropdown(
            TRIGGERS.iter().map(|(_, label)| (*label).to_owned()).collect(),
            Some(trigger_idx),
            screen.open == Some(Drop::AutoModTrigger),
            message(Event::Drop(Drop::AutoModTrigger)),
            |index| extra(ServerExtraInput::AutoModTrigger(TRIGGERS[index].0)),
        )
        .enabled(ready)
        .view(self.cx.look);

        let mut creator = column![
            row![
                form::entry(theme, "automod-name", "Rule name", &page.new_name)
                    .on_input_maybe(ready.then_some(|t| extra(ServerExtraInput::AutoModName(t))))
                    .width(Length::FillPortion(2)),
                container(trigger_drop).width(Length::FillPortion(2)),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        ]
        .spacing(8);

        if page.new_trigger == 1 {
            creator = creator.push(
                form::entry(
                    theme,
                    "automod-keywords",
                    "Blocked words (comma-separated, e.g. spam, scam)",
                    &page.new_keywords,
                )
                .on_input_maybe(ready.then_some(|t| extra(ServerExtraInput::AutoModKeywords(t)))),
            );
        } else if page.new_trigger == 5 {
            creator = creator.push(
                row![
                    text("Max unique mentions per message:")
                        .size(13)
                        .color(theme.secondary),
                    form::entry(theme, "automod-mentions", "5", &page.new_mention_limit)
                        .on_input_maybe(
                            ready.then_some(|t| extra(ServerExtraInput::AutoModMentionLimit(t))),
                        )
                        .width(72),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            );
        }
        creator = creator.push(action(
            theme,
            "Create Rule",
            Kind::Primary,
            ready.then(|| extra(ServerExtraInput::CreateAutoModRule)),
        ));

        let mut rule_rows = column![].spacing(8).width(Length::Fill);
        if page.rules.is_empty() {
            rule_rows = rule_rows.push(form::note(theme, "No AutoMod rules configured yet."));
        } else {
            for rule in &page.rules {
                let surface = theme.raised;
                let summary = if !rule.keywords.is_empty() {
                    format!(
                        "{} · {}",
                        trigger_label(rule.trigger_type),
                        rule.keywords.join(", ")
                    )
                } else if let Some(limit) = rule.mention_limit {
                    format!("{} · limit {limit}", trigger_label(rule.trigger_type))
                } else {
                    trigger_label(rule.trigger_type).to_owned()
                };
                let toggle = form::switch(
                    &rule.name,
                    rule.enabled,
                    ready.then(|| {
                        extra(ServerExtraInput::ToggleAutoModRule {
                            id: rule.id.clone(),
                            enabled: !rule.enabled,
                        })
                    }),
                )
                .description(summary)
                .view(self.cx.look);

                rule_rows = rule_rows.push(
                    container(
                        row![
                            container(toggle).width(Length::Fill),
                            action(
                                theme,
                                "Delete",
                                Kind::Danger,
                                ready.then(|| {
                                    extra(ServerExtraInput::DeleteAutoModRule(rule.id.clone()))
                                }),
                            ),
                        ]
                        .spacing(12)
                        .align_y(Alignment::Center),
                    )
                    .padding([10, 12])
                    .width(Length::Fill)
                    .style(move |_| rounded(surface, 8)),
                );
            }
        }

        form::page([
            form::title(theme, "AutoMod"),
            form::note(
                theme,
                "Automatically detect and block unwanted messages before they are posted.",
            ),
            form::group([form::heading(theme, "NEW RULE"), creator.into()]),
            form::group([form::heading(theme, "ACTIVE RULES"), rule_rows.into()]),
        ])
    }

    /// Server Settings > Welcome Screen.
    pub(super) fn welcome_screen_page(
        self,
        core: &'a ServerSettings,
        page: &'a WelcomeScreenPage,
        screen: &'a Screen,
    ) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        if !page.saved.community {
            return form::page([
                form::title(theme, "Welcome Screen"),
                form::note(
                    theme,
                    "Welcome Screen is available on Community servers. Enable Community in Discord to configure recommended channels for new members.",
                ),
            ]);
        }

        let ready = !page.busy;
        let channels = self.cx.app.settings_channels(&core.server, false);
        let channel_name = |id: &str| -> String {
            channels
                .iter()
                .find(|(cid, _)| cid == id)
                .map(|(_, name)| format!("#{name}"))
                .unwrap_or_else(|| format!("#{id}"))
        };
        let selected_idx = page
            .add_channel
            .as_deref()
            .and_then(|id| channels.iter().position(|(cid, _)| cid == id))
            .or((!channels.is_empty()).then_some(0));
        let channel_labels: Vec<String> = channels.iter().map(|(_, n)| format!("#{n}")).collect();
        let channel_ids: Vec<String> = channels.iter().map(|(id, _)| id.clone()).collect();
        let channel_drop = form::dropdown(
            channel_labels,
            selected_idx,
            screen.open == Some(Drop::WelcomeChannel),
            message(Event::Drop(Drop::WelcomeChannel)),
            move |index| {
                if let Some(id) = channel_ids.get(index) {
                    extra(ServerExtraInput::WelcomeAddChannel(id.clone()))
                } else {
                    Message::Nothing
                }
            },
        )
        .enabled(ready && !channels.is_empty())
        .view(self.cx.look);

        let mut list = column![].spacing(8).width(Length::Fill);
        if page.channels.is_empty() {
            list = list.push(form::note(
                theme,
                "Add up to 5 recommended channels for new members.",
            ));
        } else {
            for (index, item) in page.channels.iter().enumerate() {
                let surface = theme.raised;
                let title = match &item.emoji_name {
                    Some(emoji) if !emoji.is_empty() => {
                        format!("{emoji}  {}", channel_name(&item.channel_id))
                    }
                    _ => channel_name(&item.channel_id),
                };
                list = list.push(
                    container(
                        row![
                            column![
                                text(title).size(14).font(BOLD).color(theme.text),
                                text(&item.description).size(12).color(theme.muted),
                            ]
                            .spacing(2)
                            .width(Length::Fill),
                            action(
                                theme,
                                "Remove",
                                Kind::Ghost,
                                ready.then(|| extra(ServerExtraInput::WelcomeRemoveChannel(index))),
                            ),
                        ]
                        .spacing(12)
                        .align_y(Alignment::Center),
                    )
                    .padding([8, 12])
                    .width(Length::Fill)
                    .style(move |_| rounded(surface, 8)),
                );
            }
        }

        let add_row = row![
            container(channel_drop).width(Length::FillPortion(2)),
            form::entry(theme, "welcome-emoji", "Emoji", &page.add_emoji)
                .on_input_maybe(ready.then_some(|t| extra(ServerExtraInput::WelcomeAddEmoji(t))))
                .width(64),
            form::entry(
                theme,
                "welcome-ch-desc",
                "Short channel description",
                &page.add_description,
            )
            .on_input_maybe(
                ready.then_some(|t| extra(ServerExtraInput::WelcomeAddDescription(t))),
            )
            .width(Length::FillPortion(3)),
            action(
                theme,
                "Add",
                Kind::Plain,
                (ready && page.channels.len() < 5 && !channels.is_empty())
                    .then(|| extra(ServerExtraInput::WelcomePushChannel)),
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let save_buttons = form::buttons(vec![
            action(
                theme,
                "Save Welcome Screen",
                Kind::Primary,
                (ready && page.changed()).then(|| extra(ServerExtraInput::WelcomeSave)),
            )
            .into(),
            action(
                theme,
                "Reset",
                Kind::Ghost,
                (ready && page.changed()).then(|| extra(ServerExtraInput::WelcomeReset)),
            )
            .into(),
        ]);

        form::page([
            form::title(theme, "Welcome Screen"),
            form::switch(
                "Enable Welcome Screen",
                page.enabled,
                ready.then(|| extra(ServerExtraInput::WelcomeToggle(!page.enabled))),
            )
            .description("Show new members a brief introduction and recommended channels.")
            .view(self.cx.look),
            form::group([
                form::heading(theme, "DESCRIPTION"),
                form::entry(
                    theme,
                    "welcome-desc",
                    "Tell new members what this server is about.",
                    &page.description,
                )
                .on_input_maybe(
                    ready.then_some(|t| extra(ServerExtraInput::WelcomeDescription(t))),
                )
                .into(),
            ]),
            form::group([
                form::heading(theme, "RECOMMENDED CHANNELS"),
                list.into(),
                add_row.into(),
            ]),
            save_buttons,
        ])
    }

    /// Server Settings > Server Template.
    pub(super) fn template_page(self, page: &'a TemplatePage) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let ready = !page.busy;

        if let Some(template) = &page.template {
            let link = format!("https://discord.new/{}", template.code);
            let surface = theme.raised;
            let mut meta = format!("Used {} times", template.usage_count);
            if !template.creator_name.is_empty() {
                meta.push_str(" · Created by ");
                meta.push_str(&template.creator_name);
            }
            if template.is_dirty {
                meta.push_str(" · Unsynced changes");
            }
            let card = container(
                column![
                    text(&template.name).size(16).font(BOLD).color(theme.text),
                    if template.description.is_empty() {
                        Element::from(Space::new().height(0))
                    } else {
                        text(&template.description)
                            .size(13)
                            .color(theme.secondary)
                            .into()
                    },
                    text(meta).size(12).color(theme.muted),
                    text(link.clone()).size(13).font(MEDIUM).color(theme.accent),
                    form::buttons(vec![
                        action(
                            theme,
                            "Copy Link",
                            Kind::Primary,
                            Some(message(Event::Copy(link))),
                        )
                        .into(),
                        action(
                            theme,
                            "Sync Template",
                            Kind::Plain,
                            ready.then(|| extra(ServerExtraInput::SyncTemplate)),
                        )
                        .into(),
                        action(
                            theme,
                            "Delete Template",
                            Kind::Danger,
                            ready.then(|| extra(ServerExtraInput::DeleteTemplate)),
                        )
                        .into(),
                    ]),
                ]
                .spacing(8),
            )
            .padding(14)
            .width(Length::Fill)
            .style(move |_| rounded(surface, 8));

            return form::page([
                form::title(theme, "Server Template"),
                form::note(
                    theme,
                    "Share a reusable blueprint of your server's channels, roles, and permissions.",
                ),
                card.into(),
            ]);
        }

        form::page([
            form::title(theme, "Server Template"),
            form::note(
                theme,
                "Generate a template link so others can create a new server with your channels, roles, and settings.",
            ),
            form::group([
                form::heading(theme, "TEMPLATE TITLE"),
                form::entry(theme, "template-name", "e.g. Gaming Community", &page.new_name)
                    .on_input_maybe(ready.then_some(|t| extra(ServerExtraInput::TemplateName(t))))
                    .into(),
            ]),
            form::group([
                form::heading(theme, "TEMPLATE DESCRIPTION"),
                form::entry(
                    theme,
                    "template-desc",
                    "Optional description",
                    &page.new_description,
                )
                .on_input_maybe(
                    ready.then_some(|t| extra(ServerExtraInput::TemplateDescription(t))),
                )
                .into(),
            ]),
            action(
                theme,
                "Generate Template",
                Kind::Primary,
                ready.then(|| extra(ServerExtraInput::CreateTemplate)),
            )
            .into(),
        ])
    }
}
