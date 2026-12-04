//! Integrations (webhooks, bots and apps) and Server Template in a Discord
//! server's settings, with the questions Discord's client asks before
//! deleting a webhook or the template.

use iced::{
    Alignment, Element, Length,
    widget::{Space, column, container, row, text},
};
use yapfast_core::application::{IntegrationsPage, ServerExtraInput, ServerSettings, TemplatePage};

use super::{Drop, Event, Screen, View, message};
use crate::{
    app::Message,
    controls::{Kind, action},
    fonts::{BOLD, MEDIUM},
    form,
    style::rounded,
};

const CONFIRM_DIALOG: f32 = 440.0;

fn extra(input: ServerExtraInput) -> Message {
    message(Event::Extra(input))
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
    /// Server Settings > Integrations: the webhooks with Manage Webhooks,
    /// the bots and apps with Manage Server.
    pub(super) fn integrations_page(
        self,
        core: &'a ServerSettings,
        page: &'a IntegrationsPage,
        screen: &'a Screen,
    ) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let mut parts = vec![
            form::title(theme, "Integrations"),
            form::note(
                theme,
                "Manage incoming webhooks and view bots or apps connected to this server.",
            ),
        ];
        if let Some(webhooks) = &page.webhooks {
            parts.push(self.webhooks_group(core, page, webhooks, screen));
        }
        if let Some(integrations) = &page.integrations {
            let mut rows = column![].spacing(8).width(Length::Fill);
            if integrations.is_empty() {
                rows = rows.push(form::note(theme, "No apps or bots connected."));
            }
            for item in integrations {
                let surface = theme.raised;
                let mut detail = item.kind.clone();
                if let Some(account) = &item.account_name {
                    detail.push_str(" · ");
                    detail.push_str(account);
                }
                if !item.enabled {
                    detail.push_str(" · Disabled");
                }
                rows = rows.push(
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
            parts.push(form::group([
                form::heading(theme, "BOTS AND APPS"),
                rows.into(),
            ]));
        }
        form::page(parts)
    }

    fn webhooks_group(
        self,
        core: &'a ServerSettings,
        page: &'a IntegrationsPage,
        webhooks: &'a [yapfast_core::chat::ServerWebhook],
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

        let mut rows = column![].spacing(8).width(Length::Fill);
        if webhooks.is_empty() {
            rows = rows.push(form::note(theme, "No webhooks in this server yet."));
        }
        for hook in webhooks {
            let surface = theme.raised;
            let mut buttons: Vec<Element<'a, Message>> = Vec::new();
            if let Some(token) = hook.token.as_deref().filter(|token| !token.is_empty()) {
                let url = format!("https://discord.com/api/webhooks/{}/{token}", hook.id);
                buttons.push(
                    action(
                        theme,
                        "Copy Webhook URL",
                        Kind::Plain,
                        Some(message(Event::Copy(url))),
                    )
                    .into(),
                );
            }
            buttons.push(
                action(
                    theme,
                    "Delete Webhook",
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
            rows = rows.push(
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
        form::group([
            form::heading(theme, "WEBHOOKS"),
            create_row.into(),
            rows.into(),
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
            let mut buttons: Vec<Element<'a, Message>> = vec![
                action(
                    theme,
                    "Copy Link",
                    Kind::Primary,
                    Some(message(Event::Copy(link.clone()))),
                )
                .into(),
            ];
            // Discord's client offers Sync only while the template is
            // behind the server.
            if template.is_dirty {
                buttons.push(
                    action(
                        theme,
                        "Sync Template",
                        Kind::Plain,
                        ready.then(|| extra(ServerExtraInput::SyncTemplate)),
                    )
                    .into(),
                );
            }
            buttons.push(
                action(
                    theme,
                    "Delete Template",
                    Kind::Danger,
                    ready.then(|| extra(ServerExtraInput::DeleteTemplate)),
                )
                .into(),
            );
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
                    text(link).size(13).font(MEDIUM).color(theme.accent),
                    if template.is_dirty {
                        Element::from(
                            text(
                                "* You have unsynced changes. Update the channels, roles and \
                                 permissions in your template by syncing.",
                            )
                            .size(12)
                            .color(theme.secondary),
                        )
                    } else {
                        Element::from(Space::new().height(0))
                    },
                    form::buttons(buttons),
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
                form::group([form::heading(theme, "TEMPLATE LINK"), card.into()]),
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
                form::entry(
                    theme,
                    "template-name",
                    "Who is this server for? E.g. School Club, Artists' Community",
                    &page.new_name,
                )
                .on_input_maybe(ready.then_some(|t| extra(ServerExtraInput::TemplateName(t))))
                .into(),
            ]),
            form::group([
                form::heading(theme, "TEMPLATE DESCRIPTION"),
                form::entry(
                    theme,
                    "template-desc",
                    "What can people do in this server?",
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
                page.ready()
                    .then(|| extra(ServerExtraInput::CreateTemplate)),
            )
            .into(),
        ])
    }

    /// The question Discord's client asks before deleting a webhook or the
    /// template.
    pub(super) fn extras_dialog(self, core: &'a ServerSettings) -> Option<Element<'a, Message>> {
        let (title, body, confirm) = match core.page.as_ref()? {
            yapfast_core::application::SettingsPage::Integrations(page) => {
                let name = &page.webhook(page.confirm.as_deref()?)?.name;
                (
                    format!("Delete {name}"),
                    format!(
                        "Are you sure you want to delete the {name} webhook? This action \
                         cannot be undone."
                    ),
                    "Delete",
                )
            }
            yapfast_core::application::SettingsPage::Template(page) if page.confirm => (
                "Delete Template".to_owned(),
                "Are you sure you want to delete your template? This will prevent anyone \
                 with the link from using it."
                    .to_owned(),
                "Delete Template",
            ),
            _ => return None,
        };
        let theme = self.cx.look.theme;
        let body = column![
            text(title).size(20).font(BOLD).color(theme.text),
            text(body).size(15).color(theme.secondary),
            row![
                Space::new().width(Length::Fill),
                action(
                    theme,
                    "Cancel",
                    Kind::Ghost,
                    Some(extra(ServerExtraInput::Cancel)),
                ),
                action(
                    theme,
                    confirm,
                    Kind::Danger,
                    Some(extra(ServerExtraInput::ConfirmDelete)),
                ),
            ]
            .spacing(8),
        ]
        .spacing(12)
        .padding(16);
        Some(crate::theme_art::panel_dialog(
            self.cx,
            body,
            CONFIRM_DIALOG,
            None,
            extra(ServerExtraInput::Cancel),
        ))
    }
}
