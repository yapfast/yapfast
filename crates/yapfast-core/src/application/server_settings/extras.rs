//! Integrations (webhooks, bots and apps) and Server Template in a Discord
//! server's settings. Each page holds its state only while open and drops it
//! when leaving the section or closing settings.

use super::*;
use crate::chat::{
    ServerIntegration, ServerSettingsExtraAction, ServerSettingsExtraOutcome, ServerTemplate,
    ServerWebhook,
};

/// State for Server Settings > Integrations.
#[derive(Clone, Debug, Default)]
pub struct IntegrationsPage {
    pub webhooks: Vec<ServerWebhook>,
    pub integrations: Vec<ServerIntegration>,
    pub new_name: String,
    pub new_channel: Option<String>,
    pub busy: bool,
}

impl IntegrationsPage {
    pub(super) fn new(
        webhooks: Vec<ServerWebhook>,
        integrations: Vec<ServerIntegration>,
    ) -> Self {
        Self {
            webhooks,
            integrations,
            new_name: String::new(),
            new_channel: None,
            busy: false,
        }
    }
}

/// State for Server Settings > Server Template.
#[derive(Clone, Debug, Default)]
pub struct TemplatePage {
    pub template: Option<ServerTemplate>,
    pub new_name: String,
    pub new_description: String,
    pub busy: bool,
}

impl TemplatePage {
    pub(super) fn new(template: Option<ServerTemplate>) -> Self {
        Self {
            template,
            new_name: String::new(),
            new_description: String::new(),
            busy: false,
        }
    }
}

/// Something done on Integrations or Server Template in Server Settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServerExtraInput {
    // Integrations
    WebhookName(String),
    WebhookChannel(String),
    CreateWebhook,
    DeleteWebhook(String),
    // Template
    TemplateName(String),
    TemplateDescription(String),
    CreateTemplate,
    SyncTemplate,
    DeleteTemplate,
}

impl Application {
    pub(crate) fn server_extra_input(&mut self, input: ServerExtraInput) -> Vec<Effect> {
        let Some(server) = self
            .state
            .server_settings
            .as_ref()
            .map(|s| s.server.clone())
        else {
            return vec![];
        };
        let default_channel = self
            .settings_channels(&server, false)
            .into_iter()
            .next()
            .map(|(id, _)| id);
        let Some(settings) = self.state.server_settings.as_mut() else {
            return vec![];
        };
        settings.error = None;
        let action = match (&mut settings.page, input) {
            (Some(Page::Integrations(page)), ServerExtraInput::WebhookName(text)) => {
                page.new_name = text.chars().take(80).collect();
                return vec![];
            }
            (Some(Page::Integrations(page)), ServerExtraInput::WebhookChannel(channel)) => {
                page.new_channel = Some(channel);
                return vec![];
            }
            (Some(Page::Integrations(page)), ServerExtraInput::CreateWebhook) => {
                if page.busy {
                    return vec![];
                }
                let name = page.new_name.trim().to_owned();
                if name.is_empty() {
                    settings.error = Some("Enter a webhook name.".to_owned());
                    return vec![];
                }
                let Some(channel_id) = page.new_channel.clone().or(default_channel) else {
                    settings.error = Some("Choose a text channel for this webhook.".to_owned());
                    return vec![];
                };
                page.busy = true;
                ServerSettingsExtraAction::CreateWebhook { channel_id, name }
            }
            (Some(Page::Integrations(page)), ServerExtraInput::DeleteWebhook(id)) => {
                if page.busy {
                    return vec![];
                }
                page.busy = true;
                ServerSettingsExtraAction::DeleteWebhook { id }
            }
            (Some(Page::Template(page)), ServerExtraInput::TemplateName(text)) => {
                page.new_name = text.chars().take(100).collect();
                return vec![];
            }
            (Some(Page::Template(page)), ServerExtraInput::TemplateDescription(text)) => {
                page.new_description = text.chars().take(120).collect();
                return vec![];
            }
            (Some(Page::Template(page)), ServerExtraInput::CreateTemplate) => {
                if page.busy {
                    return vec![];
                }
                let name = page.new_name.trim().to_owned();
                if name.is_empty() {
                    settings.error = Some("Enter a template title.".to_owned());
                    return vec![];
                }
                page.busy = true;
                ServerSettingsExtraAction::CreateTemplate {
                    name,
                    description: page.new_description.trim().to_owned(),
                }
            }
            (Some(Page::Template(page)), ServerExtraInput::SyncTemplate) => {
                if page.busy {
                    return vec![];
                }
                let Some(code) = page.template.as_ref().map(|t| t.code.clone()) else {
                    return vec![];
                };
                page.busy = true;
                ServerSettingsExtraAction::SyncTemplate { code }
            }
            (Some(Page::Template(page)), ServerExtraInput::DeleteTemplate) => {
                if page.busy {
                    return vec![];
                }
                let Some(code) = page.template.as_ref().map(|t| t.code.clone()) else {
                    return vec![];
                };
                page.busy = true;
                ServerSettingsExtraAction::DeleteTemplate { code }
            }
            _ => return vec![],
        };
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::ServerSettingsExtra {
                server,
                action: Box::new(action),
            },
        ))]
    }

    pub(crate) fn server_settings_extra_done(
        &mut self,
        server: String,
        result: Result<ServerSettingsExtraOutcome, String>,
    ) {
        let Some(settings) = self
            .state
            .server_settings
            .as_mut()
            .filter(|s| s.server == server)
        else {
            return;
        };
        match &mut settings.page {
            Some(Page::Integrations(page)) => {
                page.busy = false;
                match result {
                    Ok(ServerSettingsExtraOutcome::WebhookCreated(webhook)) => {
                        page.webhooks.push(webhook);
                        page.new_name.clear();
                    }
                    Ok(ServerSettingsExtraOutcome::WebhookDeleted(id)) => {
                        page.webhooks.retain(|w| w.id != id);
                    }
                    Err(error) => settings.error = Some(error),
                    _ => {}
                }
            }
            Some(Page::Template(page)) => {
                page.busy = false;
                match result {
                    Ok(ServerSettingsExtraOutcome::TemplateChanged(template)) => {
                        page.template = template;
                        page.new_name.clear();
                        page.new_description.clear();
                    }
                    Err(error) => settings.error = Some(error),
                    _ => {}
                }
            }
            _ => {}
        }
    }
}
