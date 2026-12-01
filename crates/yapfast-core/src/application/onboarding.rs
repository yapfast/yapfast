//! Discord server onboarding questions and membership verification (rules
//! screening). When a user joins or opens a server whose onboarding prompts
//! are unfinished or whose member status is still `pending`, Yapfast opens
//! this flow natively in place of the conversation so they can answer the
//! questions, accept the rules, and start talking without leaving the app.

use std::collections::HashMap;

use super::*;
use crate::chat::{
    OnboardingData, OnboardingPrompt, OnboardingSubmission, VerificationAnswer, VerificationForm,
    VerificationKind,
};

/// The onboarding / membership verification flow on screen for a server.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OnboardingScreen {
    /// Server id (`discord:<guild>`).
    pub server: String,
    pub server_name: String,
    pub loading: bool,
    pub submitting: bool,
    pub error: Option<String>,
    /// True when re-editing existing answers after onboarding is complete.
    pub editing: bool,
    /// Prompts shown in this flow (`in_onboarding` on first join, all when editing).
    pub prompts: Vec<OnboardingPrompt>,
    /// Current step index: `0..prompts.len()` for questions, `prompts.len()`
    /// for the membership verification form when present.
    pub step: usize,
    /// Selected option ids per prompt id.
    pub selected: HashMap<String, Vec<String>>,
    /// Unix ms timestamps when each prompt/option was shown.
    pub prompts_seen: HashMap<String, u64>,
    pub responses_seen: HashMap<String, u64>,
    /// Membership verification (rules screening) form, when required.
    pub verification: Option<VerificationForm>,
}

impl OnboardingScreen {
    /// Total number of steps across onboarding prompts and verification.
    pub fn total_steps(&self) -> usize {
        self.prompts.len() + usize::from(self.verification.is_some())
    }

    /// The prompt shown on the current step, if not on the verification step.
    pub fn current_prompt(&self) -> Option<&OnboardingPrompt> {
        self.prompts.get(self.step)
    }

    /// Whether the current step is the membership verification form.
    pub fn on_verification(&self) -> bool {
        self.verification.is_some() && self.step == self.prompts.len()
    }

    /// Whether the user is on the final step of the flow.
    pub fn is_last_step(&self) -> bool {
        self.total_steps() == 0 || self.step + 1 >= self.total_steps()
    }

    /// Selected option ids for `prompt_id`.
    pub fn selected_for(&self, prompt_id: &str) -> &[String] {
        self.selected.get(prompt_id).map_or(&[], Vec::as_slice)
    }

    /// Whether the user may advance from (or submit) the current step.
    pub fn can_advance(&self) -> bool {
        if self.loading || self.submitting {
            return false;
        }
        if let Some(prompt) = self.current_prompt() {
            return !prompt.required || !self.selected_for(&prompt.id).is_empty();
        }
        if let Some(form) = &self.verification {
            return form.fields.iter().all(|field| {
                if !field.required {
                    return true;
                }
                match &field.kind {
                    VerificationKind::Terms => {
                        matches!(field.answer, Some(VerificationAnswer::Terms(true)))
                    }
                    VerificationKind::TextInput | VerificationKind::Paragraph => {
                        matches!(
                            &field.answer,
                            Some(VerificationAnswer::Text(text)) if !text.trim().is_empty()
                        )
                    }
                    VerificationKind::MultipleChoice => {
                        matches!(
                            field.answer,
                            Some(VerificationAnswer::Choice(index)) if index < field.choices.len()
                        )
                    }
                    VerificationKind::Other(_) => true,
                }
            });
        }
        true
    }

    fn record_seen(&mut self, now_ms: u64) {
        if let Some(prompt) = self.prompts.get(self.step) {
            self.prompts_seen.entry(prompt.id.clone()).or_insert(now_ms);
            for option in &prompt.options {
                self.responses_seen
                    .entry(option.id.clone())
                    .or_insert(now_ms);
            }
        }
    }
}

impl AppState {
    /// The onboarding / verification screen, when open for the current server.
    pub fn onboarding(&self) -> Option<&OnboardingScreen> {
        let Navigation::Server(server) = &self.navigation else {
            return None;
        };
        self.onboarding
            .as_ref()
            .filter(|screen| &screen.server == server)
    }

    /// The current Discord server if it still needs onboarding or verification
    /// and the flow isn't already open on screen.
    pub fn pending_server_onboarding(&self) -> Option<&ChatServer> {
        if self.onboarding().is_some() || !self.discord_online {
            return None;
        }
        let Navigation::Server(server) = &self.navigation else {
            return None;
        };
        self.servers.iter().map(Arc::as_ref).find(|known| {
            known.id == *server && (known.pending_verification || known.onboarding_needed)
        })
    }
}

impl Application {
    /// Opens the onboarding/verification flow automatically when navigating to
    /// a server that needs it (unless the user already dismissed it this session).
    pub(super) fn maybe_open_onboarding(&mut self, server: &str) -> Vec<Effect> {
        if !self.state.discord_online
            || self.state.onboarding.is_some()
            || self.dismissed_onboarding.contains(server)
        {
            return vec![];
        }
        let needs = self
            .state
            .servers
            .iter()
            .find(|known| known.id == server)
            .is_some_and(|known| known.onboarding_needed || known.pending_verification);
        if !needs {
            return vec![];
        }
        self.open_onboarding(server.to_owned(), false)
    }

    /// Opens the onboarding and/or membership verification flow for `server`.
    /// When `edit_prompts` is true, loads onboarding prompts even if already
    /// completed (e.g. from Browse Channels -> Customize).
    pub(super) fn open_onboarding(&mut self, server: String, edit_prompts: bool) -> Vec<Effect> {
        if !self.state.discord_online {
            return vec![];
        }
        let Some(known) = self
            .state
            .servers
            .iter()
            .find(|known| known.id == server)
            .cloned()
        else {
            return vec![];
        };
        let prompts = known.onboarding_needed || (edit_prompts && known.onboarding);
        let verification = known.pending_verification;
        if !prompts && !verification {
            return vec![];
        }
        let editing = !known.onboarding_needed && !known.pending_verification;
        self.dismissed_onboarding.remove(&server);
        self.state.browse = None;
        self.state.onboarding = Some(OnboardingScreen {
            server: server.clone(),
            server_name: known.name.clone(),
            loading: true,
            editing,
            ..OnboardingScreen::default()
        });
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::LoadOnboarding {
                server,
                prompts,
                verification,
            },
        ))]
    }

    /// Applies the loaded onboarding prompts and/or verification form.
    pub(super) fn onboarding_loaded(
        &mut self,
        server: String,
        result: Result<OnboardingData, String>,
    ) {
        let Some(screen) = self
            .state
            .onboarding
            .as_mut()
            .filter(|screen| screen.server == server)
        else {
            return;
        };
        screen.loading = false;
        match result {
            Ok(data) => {
                screen.error = None;
                let prompts: Vec<OnboardingPrompt> = data
                    .prompts
                    .into_iter()
                    .filter(|prompt| {
                        !prompt.options.is_empty() && (screen.editing || prompt.in_onboarding)
                    })
                    .collect();
                let mut selected: HashMap<String, Vec<String>> = HashMap::new();
                for prompt in &prompts {
                    let chosen: Vec<String> = prompt
                        .options
                        .iter()
                        .filter(|option| data.responses.contains(&option.id))
                        .map(|option| option.id.clone())
                        .collect();
                    if !chosen.is_empty() {
                        selected.insert(prompt.id.clone(), chosen);
                    }
                }
                screen.prompts = prompts;
                screen.selected = selected;
                screen.verification = data.verification.filter(|form| !form.fields.is_empty());
                screen.step = 0;
                if screen.total_steps() == 0 {
                    // Nothing to ask: the next snapshot would open and load
                    // it again, and again, while the server's marks stay.
                    self.dismissed_onboarding.insert(server);
                    self.state.onboarding = None;
                    return;
                }
                screen.record_seen(crate::clock::now_ms());
            }
            Err(error) => {
                screen.error = Some(error);
            }
        }
    }

    /// Toggles an option in the current onboarding prompt.
    pub(super) fn toggle_onboarding_option(&mut self, prompt_id: String, option_id: String) {
        let Some(screen) = self.state.onboarding.as_mut().filter(|s| !s.submitting) else {
            return;
        };
        let Some(prompt) = screen.prompts.iter().find(|p| p.id == prompt_id) else {
            return;
        };
        if !prompt.options.iter().any(|o| o.id == option_id) {
            return;
        }
        let single = prompt.single_select;
        let required = prompt.required;
        let chosen = screen.selected.entry(prompt_id).or_default();
        if single {
            if chosen.len() == 1 && chosen[0] == option_id {
                if !required {
                    chosen.clear();
                }
            } else {
                chosen.clear();
                chosen.push(option_id);
            }
        } else if let Some(at) = chosen.iter().position(|id| *id == option_id) {
            chosen.remove(at);
        } else {
            chosen.push(option_id);
        }
        screen.error = None;
    }

    /// Advances to the next onboarding step, or submits on the last step.
    pub(super) fn onboarding_next(&mut self) -> Vec<Effect> {
        let Some(screen) = self.state.onboarding.as_mut() else {
            return vec![];
        };
        if !screen.can_advance() {
            return vec![];
        }
        if screen.is_last_step() {
            return self.submit_onboarding();
        }
        screen.step += 1;
        screen.error = None;
        screen.record_seen(crate::clock::now_ms());
        vec![]
    }

    /// Steps back to the previous onboarding question.
    pub(super) fn onboarding_back(&mut self) {
        if let Some(screen) = self.state.onboarding.as_mut()
            && !screen.submitting
            && screen.step > 0
        {
            screen.step -= 1;
            screen.error = None;
        }
    }

    /// Updates a `TERMS` checkbox on the verification step.
    pub(super) fn set_verification_terms(&mut self, index: usize, agreed: bool) {
        if let Some(field) = self
            .state
            .onboarding
            .as_mut()
            .filter(|screen| !screen.submitting)
            .and_then(|screen| screen.verification.as_mut())
            .and_then(|form| form.fields.get_mut(index))
            && field.kind == VerificationKind::Terms
        {
            field.answer = Some(VerificationAnswer::Terms(agreed));
        }
    }

    /// Updates a `TEXT_INPUT` or `PARAGRAPH` field on the verification step.
    pub(super) fn set_verification_text(&mut self, index: usize, text: String) {
        if let Some(field) = self
            .state
            .onboarding
            .as_mut()
            .filter(|screen| !screen.submitting)
            .and_then(|screen| screen.verification.as_mut())
            .and_then(|form| form.fields.get_mut(index))
            && matches!(
                field.kind,
                VerificationKind::TextInput | VerificationKind::Paragraph
            )
        {
            field.answer = Some(VerificationAnswer::Text(text));
        }
    }

    /// Updates a `MULTIPLE_CHOICE` field on the verification step.
    pub(super) fn set_verification_choice(&mut self, index: usize, choice: usize) {
        if let Some(field) = self
            .state
            .onboarding
            .as_mut()
            .filter(|screen| !screen.submitting)
            .and_then(|screen| screen.verification.as_mut())
            .and_then(|form| form.fields.get_mut(index))
            && field.kind == VerificationKind::MultipleChoice
            && choice < field.choices.len()
        {
            field.answer = Some(VerificationAnswer::Choice(choice));
        }
    }

    /// Submits all selected onboarding answers and/or the verification form.
    pub(super) fn submit_onboarding(&mut self) -> Vec<Effect> {
        let Some(screen) = self.state.onboarding.as_mut() else {
            return vec![];
        };
        if !screen.can_advance() {
            return vec![];
        }
        let now = crate::clock::now_ms();
        for prompt in &screen.prompts {
            screen.prompts_seen.entry(prompt.id.clone()).or_insert(now);
            for option in &prompt.options {
                screen
                    .responses_seen
                    .entry(option.id.clone())
                    .or_insert(now);
            }
        }
        let onboarding = (!screen.prompts.is_empty()).then(|| {
            let responses = screen
                .prompts
                .iter()
                .flat_map(|prompt| {
                    screen
                        .selected
                        .get(&prompt.id)
                        .into_iter()
                        .flatten()
                        .cloned()
                })
                .collect();
            Box::new(OnboardingSubmission {
                responses,
                prompts_seen: screen
                    .prompts_seen
                    .iter()
                    .map(|(k, v)| (k.clone(), *v))
                    .collect(),
                responses_seen: screen
                    .responses_seen
                    .iter()
                    .map(|(k, v)| (k.clone(), *v))
                    .collect(),
                update: screen.editing,
            })
        });
        let verification = screen.verification.clone().map(Box::new);
        if onboarding.is_none() && verification.is_none() {
            self.state.onboarding = None;
            return vec![];
        }
        let server = screen.server.clone();
        screen.submitting = true;
        screen.error = None;
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::SubmitOnboarding {
                server,
                onboarding,
                verification,
            },
        ))]
    }

    /// Handles the backend answer to submitting onboarding/verification.
    pub(super) fn onboarding_submitted(&mut self, server: String, result: Result<(), String>) {
        let Some(screen) = self
            .state
            .onboarding
            .as_mut()
            .filter(|screen| screen.server == server)
        else {
            return;
        };
        screen.submitting = false;
        match result {
            Ok(()) => {
                // Keep it closed until Discord's GUILD_MEMBER_UPDATE clears
                // the server's flags in the snapshot.
                self.dismissed_onboarding.insert(server.clone());
                if let Some(known) = self
                    .state
                    .servers
                    .iter_mut()
                    .find(|known| known.id == server)
                {
                    let known = Arc::make_mut(known);
                    known.onboarding_needed = false;
                    known.pending_verification = false;
                }
                self.state.onboarding = None;
            }
            Err(error) => {
                screen.error = Some(error);
            }
        }
    }

    /// Closes the onboarding screen for now, keeping the banner available.
    pub(super) fn dismiss_onboarding(&mut self) {
        if let Some(screen) = self.state.onboarding.take() {
            self.dismissed_onboarding.insert(screen.server);
        }
    }
}
