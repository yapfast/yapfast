//! The application and its backend: actions go to the application, its
//! effects to the backend, and the backend's events back to the
//! application.

use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use tokio::sync::mpsc::UnboundedReceiver;
use yapfast_core::{
    application::{Action, AppState, Application, Effect},
    backend::Backend,
    chat::Event,
    discord_link::{Cancellation, Progress},
    runtime::{BackgroundRuntime, BackgroundTask},
};

/// Rows reported beyond each end of those in view, so the core decodes
/// their previews before they show.
const VISIBLE_MARGIN: usize = 6;

/// The least time between two reports of the rows in view.
pub const REPORT_EVERY: Duration = Duration::from_millis(50);

pub struct Client {
    runtime: Arc<BackgroundRuntime>,
    root: PathBuf,
    pub app: Application,
    backend: Option<Backend>,
    events: Option<UnboundedReceiver<Event>>,
    /// The plugin system's notices. Its stream is the window's own rather than
    /// a session's: the plugin system outlives a session, and reopening it
    /// after a sign-out needs a stream that is still there.
    #[cfg(feature = "plugins")]
    plugin_events: Option<UnboundedReceiver<Event>>,
    #[cfg(feature = "plugins")]
    plugin_sender: Option<tokio::sync::mpsc::UnboundedSender<Event>>,
    /// What the plugin system asked of the window since it last looked
    /// ([`Client::take_plugin_outbox`]).
    #[cfg(feature = "plugins")]
    plugin_outbox: PluginOutbox,
    last_visible: Option<Instant>,
    /// Linking a Discord account, while it runs: dropping it stops it. Its
    /// progress goes to the window once ([`Client::take_linking`]); a stop
    /// is noted for the window to let go of its listener.
    linking: Option<BackgroundTask<()>>,
    link_progress: Option<UnboundedReceiver<Progress>>,
    link_stopped: bool,
    /// Importing the Discord app's accounts: which run is current (a newer
    /// linking or a stop makes the older one's steps stale), how to cancel
    /// it, and its progress, which the window follows to its end, as a
    /// credential save can finish after the import was stopped.
    link_run: u64,
    import_cancel: Option<Cancellation>,
    import_progress: Option<(u64, UnboundedReceiver<Progress>)>,
    /// Accounts were saved while the import ran or after it stopped; the
    /// account list is read again once no save holds the store.
    import_refresh: Option<bool>,
    /// Sounds the core asked for, for the window to play; new messages to
    /// tell of; a picture to put on the clipboard.
    /// Each with the share of its loudness it plays at.
    sounds: Vec<(yapfast_core::sounds::Sound, f32)>,
    alerts: Vec<yapfast_core::chat::Alert>,
    copied_picture: Option<Vec<u8>>,
    /// An address outside Yapfast to ask before opening, as a masked link
    /// does: a Rich Presence button's.
    leaving: Option<String>,
    /// Others see when this account types, as Messages' settings say; off,
    /// the core's typing commands go nowhere.
    pub share_typing: bool,
    /// A backend started since the window last looked, as an account
    /// signing in starts one: the window hands the core what this device
    /// kept for it.
    pub started: bool,
    /// What the core sent its backend, for the tests to read.
    #[cfg(test)]
    pub sent: Vec<yapfast_core::chat::Command>,
}

impl Client {
    pub fn new(runtime: Arc<BackgroundRuntime>, root: PathBuf) -> Self {
        Self {
            runtime,
            root,
            app: Application::default(),
            backend: None,
            events: None,
            #[cfg(feature = "plugins")]
            plugin_events: None,
            #[cfg(feature = "plugins")]
            plugin_sender: None,
            #[cfg(feature = "plugins")]
            plugin_outbox: PluginOutbox::default(),
            last_visible: None,
            linking: None,
            link_progress: None,
            started: false,
            link_stopped: false,
            link_run: 0,
            import_cancel: None,
            import_progress: None,
            import_refresh: None,
            sounds: Vec::new(),
            alerts: Vec::new(),
            copied_picture: None,
            leaving: None,
            share_typing: true,
            #[cfg(test)]
            sent: Vec::new(),
        }
    }

    /// The backend's runtime, for what runs beside the window.
    pub fn runtime(&self) -> &BackgroundRuntime {
        &self.runtime
    }

    /// A shared handle for iced tasks which hand work to the backend's
    /// runtime and may outlive the Settings update that started them.
    pub fn shared_runtime(&self) -> Arc<BackgroundRuntime> {
        self.runtime.clone()
    }

    /// The data folder.
    pub fn root(&self) -> &std::path::Path {
        &self.root
    }

    pub fn state(&self) -> &AppState {
        &self.app.state
    }

    /// The owner of the selected room's server, whose member row wears a
    /// crown.
    pub fn server_owner(&self) -> Option<String> {
        self.app
            .state
            .selected
            .as_deref()
            .and_then(|room| self.app.server_owner(room))
    }

    /// The backend's events once it has started; the window receives them
    /// on its executor and hands each to [`Client::apply`].
    pub fn take_events(&mut self) -> Option<UnboundedReceiver<Event>> {
        self.events.take()
    }

    /// The plugin system's notices, once: the window receives them on its
    /// executor and hands each to [`Client::apply`], as it does the backend's.
    #[cfg(feature = "plugins")]
    pub fn take_plugin_events(&mut self) -> Option<UnboundedReceiver<Event>> {
        self.plugin_events.take()
    }

    /// What the plugin system asked of the window since this was last asked.
    #[cfg(feature = "plugins")]
    pub fn take_plugin_outbox(&mut self) -> PluginOutbox {
        std::mem::take(&mut self.plugin_outbox)
    }

    /// With no store or development folder, wait for the first request
    /// from Settings. An existing store may have a crash record to recover
    /// even when every plugin is off.
    #[cfg(feature = "plugins")]
    pub fn start_plugins(&mut self) {
        use yapfast_core::plugins::{self, store::Store};
        if plugins::safe_mode() {
            return;
        }
        if std::env::var_os(plugins::FOLDER_VARIABLE).is_none()
            && Store::open(&self.root)
                .is_ok_and(|store| matches!(store.root().try_exists(), Ok(false)))
        {
            return;
        }
        self.open_plugins();
    }

    /// Open once per session, reusing the window's stream across sign-outs.
    #[cfg(feature = "plugins")]
    pub fn open_plugins(&mut self) {
        if self.app.state.plugins.is_some() || yapfast_core::plugins::safe_mode() {
            return;
        }
        let sender = self.plugin_sender.get_or_insert_with(|| {
            let (sender, events) = tokio::sync::mpsc::unbounded_channel();
            self.plugin_events = Some(events);
            sender
        });
        let effects = self
            .app
            .open_plugins(&self.root, &crate::build().version, sender.clone());
        self.execute(effects);
    }

    pub fn dispatch(&mut self, action: Action) {
        let effects = self.app.dispatch(action);
        self.execute(effects);
    }

    /// Carries out what Settings → Plugins asked for, executing what the core
    /// says the window must do about it.
    #[cfg(feature = "plugins")]
    pub fn plugin_request(&mut self, request: yapfast_core::plugins::page::Request) {
        // Asking the page for something with the system down starts it; when
        // it can't start, the request's own answer says why.
        self.open_plugins();
        let effects = self.app.plugins_page_request(request);
        self.execute(effects);
    }

    pub fn apply(&mut self, event: Event) {
        let effects = self.app.apply(event);
        self.execute(effects);
    }

    /// Linking's progress, once linking has started; the window hands each
    /// step to [`Client::linking`].
    pub fn take_linking(&mut self) -> Option<UnboundedReceiver<Progress>> {
        self.link_progress.take()
    }

    /// The sounds the core asked for since this was last asked.
    pub fn take_sounds(&mut self) -> Vec<(yapfast_core::sounds::Sound, f32)> {
        std::mem::take(&mut self.sounds)
    }

    /// The new messages to tell of since this was last asked.
    pub fn take_alerts(&mut self) -> Vec<yapfast_core::chat::Alert> {
        std::mem::take(&mut self.alerts)
    }

    /// The picture to put on the clipboard, since this was last asked.
    pub fn take_copied_picture(&mut self) -> Option<Vec<u8>> {
        self.copied_picture.take()
    }

    /// The address to ask before opening, since this was last asked.
    pub fn take_leaving(&mut self) -> Option<String> {
        self.leaving.take()
    }

    /// Whether linking stopped since this was last asked.
    pub fn link_stopped(&mut self) -> bool {
        std::mem::take(&mut self.link_stopped)
    }

    /// The import's progress with its run, once it has started; the window
    /// hands each step to [`Client::import_step`], and the end to
    /// [`Client::import_ended`].
    pub fn take_import(&mut self) -> Option<(u64, UnboundedReceiver<Progress>)> {
        self.import_progress.take()
    }

    /// One step of the import `run`. Saves report whichever run they
    /// belong to; the rest only while the run is current.
    pub fn import_step(&mut self, run: u64, step: Progress) {
        match step {
            Progress::ImportSaveStarted => {}
            Progress::ImportSaveFinished { linked } => {
                self.import_refresh = Some(self.import_refresh.unwrap_or(false) || linked);
            }
            _ if self.link_run != run => {}
            step => {
                self.import_cancel = None;
                self.linking = None;
                let effects = self.app.linking(step);
                let listed = effects.iter().any(|effect| {
                    matches!(
                        effect,
                        Effect::Backend(yapfast_core::chat::Command::Discord(
                            yapfast_core::chat::DiscordCommand::ListAccounts
                        ))
                    )
                });
                self.execute(effects);
                if listed && !yapfast_core::discord_link::saves_pending() {
                    self.import_refresh = None;
                }
            }
        }
        self.refresh_import_saves();
    }

    /// The import `run`'s progress ended. A worker that failed must not
    /// leave the sign-in screen waiting, cancelling included.
    pub fn import_ended(&mut self, run: u64) {
        use yapfast_core::application::DiscordLink;
        if self.link_run == run
            && matches!(
                self.app.state.discord_link,
                Some(DiscordLink::Importing | DiscordLink::CancellingImport)
            )
        {
            self.import_cancel = None;
            self.linking = None;
            let effects = self.app.linking(Progress::Failed(
                "Account import stopped. Please retry.".into(),
            ));
            self.execute(effects);
        }
        self.refresh_import_saves();
    }

    /// Saves finish after the worker that started them, and after a
    /// replacement linking: the store is only read again once none holds it.
    fn refresh_import_saves(&mut self) {
        use yapfast_core::application::DiscordLink;
        if yapfast_core::discord_link::saves_pending()
            || matches!(
                self.app.state.discord_link,
                Some(DiscordLink::Importing | DiscordLink::CancellingImport)
            )
        {
            return;
        }
        if let Some(linked) = self.import_refresh.take() {
            let effects = self.app.linking(Progress::ImportSaveFinished { linked });
            self.execute(effects);
        }
    }

    pub fn linking(&mut self, step: Progress) {
        let effects = self.app.linking(step);
        self.execute(effects);
    }

    /// The backend's events ended: it stopped.
    pub fn stopped(&mut self) {
        self.app.stopped();
        self.backend = None;
    }

    pub(crate) fn execute(&mut self, effects: Vec<Effect>) {
        for effect in effects {
            match effect {
                Effect::Start(start) => {
                    self.started = true;
                    self.backend = None;
                    let (backend, events) =
                        Backend::start(self.runtime.clone(), self.root.clone(), start);
                    self.backend = Some(backend);
                    self.events = Some(events);
                    // Signing out took the plugin system with the account's
                    // state; a session that starts opens it again.
                    #[cfg(feature = "plugins")]
                    self.start_plugins();
                }
                Effect::Backend(yapfast_core::chat::Command::Typing { .. })
                    if !self.share_typing => {}
                Effect::Backend(yapfast_core::chat::Command::Discord(
                    yapfast_core::chat::DiscordCommand::ListAccounts,
                )) if yapfast_core::discord_link::saves_pending() => {
                    // A save still holds the store: read it when it's done.
                    self.import_refresh = Some(self.import_refresh.unwrap_or(false));
                }
                Effect::Backend(command) => {
                    #[cfg(test)]
                    self.sent.push(command.clone());
                    let result = match &self.backend {
                        Some(backend) => backend.send(command),
                        None => Err(command),
                    };
                    if let Err(command) = result {
                        self.app.backend_failed(&command);
                    }
                }
                Effect::LinkDiscord => self.link_discord(None),
                Effect::LinkDiscordToken(token) => self.link_discord(Some(token)),
                Effect::ImportDiscord => self.import_discord(),
                Effect::CancelDiscordImport => {
                    if let Some(cancel) = &self.import_cancel {
                        cancel.cancel();
                    }
                }
                // A small file made at once, so the link after it finds it.
                Effect::KeepDiscordLoginInFile => yapfast_core::discord_link::keep_login_in_file(),
                Effect::StopDiscordLink => {
                    self.link_run += 1;
                    self.import_cancel = None;
                    self.linking = None;
                    self.link_progress = None;
                    self.link_stopped = true;
                }
                // Discord's captcha, while linking.
                Effect::OpenPage(page) => crate::browser::open(&page),
                // The window plays them, as loud as Voice's settings say.
                Effect::Sound(sound) => self.sounds.push((sound, 1.0)),
                Effect::SoundAt(sound, share) => self.sounds.push((sound, share)),
                // The window tells of them, as its focus and the settings
                // say (`shell.rs`).
                Effect::Notify(alert) => self.alerts.push(alert),
                Effect::CopyPicture(bytes) => self.copied_picture = Some(bytes),
                // A plugin's `clipboard.write`, which the core has gated on its
                // capability and the person's gesture.
                #[cfg(feature = "plugins")]
                Effect::CopyText(text) => self.plugin_outbox.copy = Some(text),
                // A plugin's `open.url`: the leaving dialog asks first, and
                // only Visit opens it.
                #[cfg(feature = "plugins")]
                Effect::ConfirmOpen { url, plugin } => {
                    self.plugin_outbox.open = Some((url, plugin));
                }
                #[cfg(feature = "plugins")]
                Effect::Plugin(effect) => self.plugin_effect(effect),
                // The window asks first (`dialogs::leaving_view`).
                Effect::AskToOpen(link) => self.leaving = Some(link),
                // The preview's device lists and camera come with the parts
                // of the window that use them.
                _ => {}
            }
        }
    }

    /// Notes what the plugin system did for the window's next sync. The view
    /// is drawn from the core's state after every message, so a slot, a card
    /// or a consent question needs nothing here; what the window keeps of its
    /// own (the plugins' overrides and names, the page's copy) is marked out
    /// of date.
    #[cfg(feature = "plugins")]
    fn plugin_effect(&mut self, effect: yapfast_core::application::plugins::Effect) {
        use yapfast_core::application::plugins::Effect as Plugin;
        match effect {
            Plugin::Interface => self.plugin_outbox.interface = true,
            Plugin::Status { .. } | Plugin::Page => self.plugin_outbox.page = true,
            // Drawn from `AppState::plugin_consent`, `plugin_slots` and the
            // profile and code-block tables, which the view reads each time.
            Plugin::Consent(_)
            | Plugin::Slots
            | Plugin::Identity
            | Plugin::CodeBlocks
            | Plugin::Overlay
            | Plugin::Recording => {}
            Plugin::SaveFile(ask) => self.plugin_outbox.save.push(ask),
            Plugin::OpenFile(ask) => self.plugin_outbox.open_file.push(ask),
            Plugin::VoiceSettings(change) => self.plugin_outbox.voice.push(change),
            Plugin::OpenSettings(section) => self.plugin_outbox.open_settings.push(section),
        }
    }

    /// Starts linking a Discord account, by QR code or with a pasted token,
    /// in place of any linking under way. The work runs on the backend's
    /// runtime.
    fn link_discord(&mut self, token: Option<String>) {
        self.link_run += 1;
        let (task, progress) = yapfast_core::discord_link::start(&self.runtime, token);
        self.linking = Some(task);
        self.link_progress = Some(progress);
    }

    /// Imports the accounts the Discord app keeps on this device, in place
    /// of any linking under way. Its progress reaches the window as
    /// linking's does.
    fn import_discord(&mut self) {
        self.link_run += 1;
        let run = self.link_run;
        let (task, progress, cancel) = yapfast_core::discord_link::import(&self.runtime);
        self.linking = Some(task);
        self.link_progress = None;
        self.import_cancel = Some(cancel);
        self.import_progress = Some((run, progress));
    }

    /// The rows from `first` to `last` of the open timeline are in view:
    /// report them with a margin, so the backend decodes their previews and
    /// lets go of distant ones, and ask for earlier history near the top,
    /// and newer near the end of a window of older messages.
    /// `reads` says whether someone reads the newest message: it's in view
    /// and the window is in front.
    /// Returns false when the last report was under [`REPORT_EVERY`] ago;
    /// the window reports again after.
    pub fn visible(&mut self, first: usize, last: usize, at_end: bool, reads: bool) -> bool {
        if self
            .last_visible
            .is_some_and(|last| last.elapsed() < REPORT_EVERY)
        {
            return false;
        }
        self.last_visible = Some(Instant::now());
        let state = &self.app.state;
        let Some(room) = state.selected.clone() else {
            return true;
        };
        let messages = &state.messages;
        if messages.is_empty() {
            return true;
        }
        let end = messages.len() - 1;
        let first = first.min(end);
        let last = last.max(first).min(end);
        let items = messages
            [first.saturating_sub(VISIBLE_MARGIN)..=(last + VISIBLE_MARGIN).min(end)]
            .iter()
            .map(|message| message.item.clone())
            .collect();
        self.dispatch(Action::VisibleMessages {
            room,
            items,
            at_end,
        });
        self.dispatch(Action::Reading(reads));
        // Near the top, the next page of history.
        let state = &self.app.state;
        if first < 5 && !state.loading_history && !state.history_start && !state.history_failed {
            self.dispatch(Action::Earlier);
        }
        let state = &self.app.state;
        if last + 5 >= end
            && state.detached
            && state.room_ready
            && !state.preview
            && !state.loading_later
            && !state.later_failed
        {
            self.dispatch(Action::Later);
        }
        true
    }

    /// Avatars and icons the rows show, which the backend downloads and
    /// decodes once; those already here are skipped.
    pub fn want_pictures(&mut self, urls: Vec<String>) {
        let urls: Vec<String> = urls
            .into_iter()
            .filter(|url| !url.is_empty() && !self.app.state.pictures.contains_key(url))
            .collect();
        if !urls.is_empty() {
            self.dispatch(Action::LoadPictures(urls));
        }
    }
}

/// What the plugin system asked of the window, kept until the window's next
/// sync takes it ([`Client::take_plugin_outbox`]).
#[cfg(feature = "plugins")]
#[derive(Default)]
pub struct PluginOutbox {
    /// The enabled plugins changed: their names and their changes to the
    /// interface are built again.
    pub interface: bool,
    /// What the plugins page draws changed.
    pub page: bool,
    /// A link a plugin asked to open, and the plugin's name, for the leaving
    /// dialog.
    pub open: Option<(String, String)>,
    /// Text a plugin put on the clipboard.
    pub copy: Option<String>,
    /// Files plugins asked the person to save, each in its own dialog.
    pub save: Vec<yapfast_core::application::plugins::SaveAsk>,
    /// Files plugins asked the person to pick, each in its own dialog.
    pub open_file: Vec<yapfast_core::application::plugins::OpenAsk>,
    /// Volumes and noise suppression plugins changed, kept and played as the
    /// Voice & video page keeps them.
    pub voice: Vec<yapfast_core::application::plugins::VoiceChange>,
    /// Settings sections plugins asked to open (`ui.open_page`), by name.
    pub open_settings: Vec<String>,
}
