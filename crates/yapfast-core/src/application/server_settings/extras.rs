//! Remaining Discord Server Settings pages: Integrations (webhooks & bots),
//! AutoMod, Welcome Screen, and Server Template. Each page holds its state
//! only while open and drops it when leaving the section or closing settings.

use super::*;
use crate::chat::{
    ServerAutoModRule, ServerIntegration, ServerSettingsExtraAction, ServerSettingsExtraOutcome,
    ServerTemplate, ServerWebhook, ServerWelcomeChannel, ServerWelcomeScreen,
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

/// State for Server Settings > AutoMod.
#[derive(Clone, Debug, Default)]
pub struct AutoModPage {
    pub rules: Vec<ServerAutoModRule>,
    pub new_name: String,
    /// 1 keyword, 3 spam, 4 keyword preset, 5 mention spam.
    pub new_trigger: u8,
    /// Comma-separated keywords when `new_trigger == 1`.
    pub new_keywords: String,
    /// Mention limit text when `new_trigger == 5`.
    pub new_mention_limit: String,
    pub busy: bool,
}

impl AutoModPage {
    pub(super) fn new(rules: Vec<ServerAutoModRule>) -> Self {
        Self {
            rules,
            new_name: String::new(),
            new_trigger: 1,
            new_keywords: String::new(),
            new_mention_limit: "5".to_owned(),
            busy: false,
        }
    }
}

/// State for Server Settings > Welcome Screen.
#[derive(Clone, Debug, Default)]
pub struct WelcomeScreenPage {
    pub saved: ServerWelcomeScreen,
    pub enabled: bool,
    pub description: String,
    pub channels: Vec<ServerWelcomeChannel>,
    pub add_channel: Option<String>,
    pub add_description: String,
    pub add_emoji: String,
    pub busy: bool,
}

impl WelcomeScreenPage {
    pub(super) fn new(screen: ServerWelcomeScreen) -> Self {
        let enabled = screen.enabled;
        let description = screen.description.clone();
        let channels = screen.channels.clone();
        Self {
            saved: screen,
            enabled,
            description,
            channels,
            add_channel: None,
            add_description: String::new(),
            add_emoji: String::new(),
            busy: false,
        }
    }

    pub fn changed(&self) -> bool {
        self.enabled != self.saved.enabled
            || self.description.trim() != self.saved.description.trim()
            || self.channels != self.saved.channels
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

/// User actions for Integrations, AutoMod, Welcome Screen, and Server Template.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServerExtraInput {
    // Integrations
    WebhookName(String),
    WebhookChannel(String),
    CreateWebhook,
    DeleteWebhook(String),
    // AutoMod
    AutoModName(String),
    AutoModTrigger(u8),
    AutoModKeywords(String),
    AutoModMentionLimit(String),
    CreateAutoModRule,
    ToggleAutoModRule { id: String, enabled: bool },
    DeleteAutoModRule(String),
    // Welcome Screen
    WelcomeToggle(bool),
    WelcomeDescription(String),
    WelcomeAddChannel(String),
    WelcomeAddDescription(String),
    WelcomeAddEmoji(String),
    WelcomePushChannel,
    WelcomeRemoveChannel(usize),
    WelcomeSave,
    WelcomeReset,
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
            (Some(Page::AutoMod(page)), ServerExtraInput::AutoModName(text)) => {
                page.new_name = text.chars().take(100).collect();
                return vec![];
            }
            (Some(Page::AutoMod(page)), ServerExtraInput::AutoModTrigger(trigger)) => {
                if matches!(trigger, 1 | 3 | 4 | 5) {
                    page.new_trigger = trigger;
                }
                return vec![];
            }
            (Some(Page::AutoMod(page)), ServerExtraInput::AutoModKeywords(text)) => {
                page.new_keywords = text;
                return vec![];
            }
            (Some(Page::AutoMod(page)), ServerExtraInput::AutoModMentionLimit(text)) => {
                page.new_mention_limit = text.chars().filter(|c| c.is_ascii_digit()).take(2).collect();
                return vec![];
            }
            (Some(Page::AutoMod(page)), ServerExtraInput::CreateAutoModRule) => {
                if page.busy {
                    return vec![];
                }
                let name = page.new_name.trim().to_owned();
                if name.is_empty() {
                    settings.error = Some("Enter a rule name.".to_owned());
                    return vec![];
                }
                let keywords: Vec<String> = page
                    .new_keywords
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect();
                if page.new_trigger == 1 && keywords.is_empty() {
                    settings.error = Some("Enter at least one keyword (comma-separated).".to_owned());
                    return vec![];
                }
                let mention_limit = if page.new_trigger == 5 {
                    let parsed = page.new_mention_limit.parse::<u8>().unwrap_or(5).clamp(1, 50);
                    Some(parsed)
                } else {
                    None
                };
                page.busy = true;
                ServerSettingsExtraAction::CreateAutoModRule {
                    name,
                    trigger_type: page.new_trigger,
                    keywords,
                    mention_limit,
                }
            }
            (Some(Page::AutoMod(page)), ServerExtraInput::ToggleAutoModRule { id, enabled }) => {
                if page.busy {
                    return vec![];
                }
                page.busy = true;
                ServerSettingsExtraAction::ToggleAutoModRule { id, enabled }
            }
            (Some(Page::AutoMod(page)), ServerExtraInput::DeleteAutoModRule(id)) => {
                if page.busy {
                    return vec![];
                }
                page.busy = true;
                ServerSettingsExtraAction::DeleteAutoModRule { id }
            }
            (Some(Page::WelcomeScreen(page)), ServerExtraInput::WelcomeToggle(on)) => {
                page.enabled = on;
                return vec![];
            }
            (Some(Page::WelcomeScreen(page)), ServerExtraInput::WelcomeDescription(text)) => {
                page.description = text.chars().take(140).collect();
                return vec![];
            }
            (Some(Page::WelcomeScreen(page)), ServerExtraInput::WelcomeAddChannel(channel)) => {
                page.add_channel = Some(channel);
                return vec![];
            }
            (Some(Page::WelcomeScreen(page)), ServerExtraInput::WelcomeAddDescription(text)) => {
                page.add_description = text.chars().take(50).collect();
                return vec![];
            }
            (Some(Page::WelcomeScreen(page)), ServerExtraInput::WelcomeAddEmoji(text)) => {
                page.add_emoji = text.chars().take(8).collect();
                return vec![];
            }
            (Some(Page::WelcomeScreen(page)), ServerExtraInput::WelcomePushChannel) => {
                if page.channels.len() >= 5 {
                    settings.error = Some("Welcome Screen supports up to 5 channels.".to_owned());
                    return vec![];
                }
                let Some(channel_id) = page.add_channel.clone().or(default_channel) else {
                    settings.error = Some("Choose a text channel first.".to_owned());
                    return vec![];
                };
                let description = page.add_description.trim().to_owned();
                if description.is_empty() {
                    settings.error = Some("Enter a short description for the channel.".to_owned());
                    return vec![];
                }
                let emoji_name = (!page.add_emoji.trim().is_empty())
                    .then(|| page.add_emoji.trim().to_owned());
                page.channels.push(ServerWelcomeChannel {
                    channel_id,
                    description,
                    emoji_name,
                });
                page.add_description.clear();
                page.add_emoji.clear();
                return vec![];
            }
            (Some(Page::WelcomeScreen(page)), ServerExtraInput::WelcomeRemoveChannel(index)) => {
                if index < page.channels.len() {
                    page.channels.remove(index);
                }
                return vec![];
            }
            (Some(Page::WelcomeScreen(page)), ServerExtraInput::WelcomeReset) => {
                page.enabled = page.saved.enabled;
                page.description.clone_from(&page.saved.description);
                page.channels.clone_from(&page.saved.channels);
                return vec![];
            }
            (Some(Page::WelcomeScreen(page)), ServerExtraInput::WelcomeSave) => {
                if page.busy {
                    return vec![];
                }
                if !page.saved.community {
                    settings.error =
                        Some("Welcome Screen is only available on Community servers.".to_owned());
                    return vec![];
                }
                if page.enabled && page.channels.is_empty() {
                    settings.error =
                        Some("Add at least one channel before enabling the Welcome Screen.".to_owned());
                    return vec![];
                }
                page.busy = true;
                ServerSettingsExtraAction::SaveWelcomeScreen {
                    enabled: page.enabled,
                    description: page.description.trim().to_owned(),
                    channels: page.channels.clone(),
                }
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
            Some(Page::AutoMod(page)) => {
                page.busy = false;
                match result {
                    Ok(ServerSettingsExtraOutcome::AutoModSaved(rule)) => {
                        if let Some(existing) = page.rules.iter_mut().find(|r| r.id == rule.id) {
                            *existing = rule;
                        } else {
                            page.rules.push(rule);
                            page.new_name.clear();
                            page.new_keywords.clear();
                        }
                    }
                    Ok(ServerSettingsExtraOutcome::AutoModDeleted(id)) => {
                        page.rules.retain(|r| r.id != id);
                    }
                    Err(error) => settings.error = Some(error),
                    _ => {}
                }
            }
            Some(Page::WelcomeScreen(page)) => {
                page.busy = false;
                match result {
                    Ok(ServerSettingsExtraOutcome::WelcomeSaved(screen)) => {
                        page.enabled = screen.enabled;
                        page.description.clone_from(&screen.description);
                        page.channels.clone_from(&screen.channels);
                        page.saved = screen;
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
