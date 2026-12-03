//! What the application holds while the plugin system is on, and nothing else.
//!
//! `AppState` carries one `Option<Box<PluginState>>`. With no plugin enabled it
//! is `None` and the taps in the send path, the event path and the menus cost
//! one `Option` check; the helper process doesn't exist and no thread or timer
//! runs on its behalf.
//!
//! The methods below are the whole interface between the application's actions
//! and the plugin bridge. Anything else the bridge needs — spawning the helper,
//! answering a guest's host call, evicting an idle instance — happens behind
//! them, in `bridge`, `spawn`, `registry` and `store`.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use serde_json::Value;
use yapfast_plugin_api::PluginId;
use yapfast_plugin_api::call::{CommandInvocation, HostReturn, SettingsNews, WidgetInput};
use yapfast_plugin_api::event::{EventEnvelope, EventKind};
use yapfast_plugin_api::hook::{AttachmentPending, Draft};
use yapfast_plugin_api::manifest::CommandDecl;
use yapfast_plugin_api::message::PluginStatus;

use crate::plugins::bridge;
pub use crate::plugins::bridge::messages::{AppCall, MadeFile, Notice, PreSend};
use crate::plugins::settings;

/// Everything the application knows about plugins.
pub struct PluginState {
    /// The bridge's half: the registry, the helper and its mailboxes.
    bridge: bridge::Bridge,
    /// Where the files a plugin made wait for the upload that sends them:
    /// `<data>/plugins-attach`.
    attach_dir: std::path::PathBuf,
    /// The deleted rows `messages.retain` kept, per conversation, written down
    /// so they come back after a restart.
    pub retained: crate::plugins::retention::Kept,
    /// The application's state as the wire carries it, which the bridge answers
    /// a guest's reads from. Held here rather than asked of the bridge, because
    /// publishing is the application's side of it.
    world: Arc<crate::plugins::world::World>,
    /// What the person has allowed, which the gate asks and a page answers.
    grants: Arc<crate::plugins::grants::Grants>,
    /// The plugins' settings, written on a thread of its own so the interface
    /// never waits on the disk. A change is also handed to the instance that
    /// asked to hear of one, which is how a setting takes effect with no
    /// restart.
    settings: settings::Store,
    /// What a plugin's form refused, by plugin and by field, until that field
    /// changes. A refused value is never stored, so the page's own copy of the
    /// form — read back from the store — would otherwise forget why it refused.
    refused: BTreeMap<PluginId, BTreeMap<String, settings::Refused>>,
    /// What plugins said about how people look, kept once per (person, server)
    /// so the twentieth message from one author costs nothing.
    identities: crate::plugins::identity::Identities,
    /// What plugins made of the code blocks on screen, kept by each block's own
    /// content hash so the same snippet twice is one answer.
    code_blocks: crate::plugins::code_block::CodeBlocks,
    /// The presences the open room\'s members were last said to have, so a
    /// member list that arrives again reports only who moved.
    presences: crate::plugins::presence::Presences,
    /// Who the open room's member list held, for `member_join` and
    /// `member_leave`.
    roster: crate::plugins::presence::Roster,
    /// Pictures from the web plugins' drawings show, by plugin and address.
    pub web_pictures: WebPictures,
    /// Notifications held while the plugins that gate them answer: the
    /// chain's id, the notification, and whether Do Not Disturb held it.
    pub held_alerts: Vec<(u64, crate::chat::Alert, bool)>,
    /// Plugins' own notifications (`notify.send`) held while the plugins
    /// that gate toasts answer: the chain's id and the notification.
    pub held_toasts: Vec<(u64, crate::chat::Alert)>,
    /// Activities held while `activity_pre_publish` answers: the chain's id,
    /// the session's, and the activities as they were.
    pub held_presence: Vec<(u64, u64, serde_json::Value)>,
    /// The person's leave of the call, held while `voice_pre_leave` answers:
    /// the chain's id.
    pub held_leave: Option<u64>,
    /// This run's safe-mode record (`crate::plugins::safe_mode`): which
    /// plugins are on and what changed, for the next start to read if this
    /// one doesn't close properly. None until the application begins it.
    session: Option<crate::plugins::safe_mode::Session>,
}

/// What a picture from the web is while a drawing shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WebPictureState {
    /// Asked for; the cell shows its placeholder.
    Loading,
    Ready(Arc<yapfast_plugins::web_picture::WebPicture>),
    /// It couldn't be fetched or read; the cell shows its words.
    Failed,
}

/// The pictures from the web, least recently arrived going first past
/// [`WebPictures::KEPT`], so a plugin that cycles through addresses can't
/// fill Yapfast's memory.
#[derive(Default)]
pub struct WebPictures {
    kept: BTreeMap<(String, String), WebPictureState>,
    order: std::collections::VecDeque<(String, String)>,
    /// When each failed picture failed, and how many times it has: a failure
    /// (the network not up yet, a slow lookup) is asked again after a wait,
    /// not shown as a placeholder for the whole run.
    failures: BTreeMap<(String, String), (std::time::Instant, u32)>,
    /// Counts arrivals, so the window knows to read them again.
    pub changes: u64,
}

impl WebPictures {
    /// How many are kept: each is at most 512 px a side, a megabyte.
    pub const KEPT: usize = 48;

    /// How long a failed picture waits before it is asked for again, doubled
    /// by each failure, and how many times it is asked again at most.
    pub const RETRY_AFTER: std::time::Duration = std::time::Duration::from_secs(10);
    pub const RETRIES: u32 = 4;

    pub fn get(&self, plugin: &str, url: &str) -> Option<&WebPictureState> {
        self.kept.get(&(plugin.to_owned(), url.to_owned()))
    }

    /// Notes one asked for; false when it already was.
    pub fn ask(&mut self, plugin: &str, url: &str) -> bool {
        let key = (plugin.to_owned(), url.to_owned());
        if self.kept.contains_key(&key) {
            return false;
        }
        self.keep(key, WebPictureState::Loading);
        true
    }

    /// Whether a failed picture is due to be asked for again at `now`.
    pub fn retry_due(&self, plugin: &str, url: &str, now: std::time::Instant) -> bool {
        let key = (plugin.to_owned(), url.to_owned());
        matches!(self.kept.get(&key), Some(WebPictureState::Failed))
            && self.failures.get(&key).is_some_and(|(at, failed)| {
                *failed <= Self::RETRIES
                    && now.saturating_duration_since(*at) >= Self::RETRY_AFTER * (1 << (failed - 1))
            })
    }

    /// Asks for a failed picture again: it is loading once more. False when
    /// it isn't failed.
    pub fn retry(&mut self, plugin: &str, url: &str) -> bool {
        let key = (plugin.to_owned(), url.to_owned());
        if !matches!(self.kept.get(&key), Some(WebPictureState::Failed)) {
            return false;
        }
        self.kept.insert(key, WebPictureState::Loading);
        true
    }

    /// One arrived, or failed.
    pub fn arrived(&mut self, plugin: &str, url: &str, state: WebPictureState) {
        let key = (plugin.to_owned(), url.to_owned());
        if !self.kept.contains_key(&key) {
            return;
        }
        if state == WebPictureState::Failed {
            let failed = self.failures.get(&key).map_or(0, |(_, failed)| *failed);
            self.failures
                .insert(key.clone(), (std::time::Instant::now(), failed + 1));
        } else {
            self.failures.remove(&key);
        }
        self.kept.insert(key, state);
        self.changes = self.changes.wrapping_add(1);
    }

    /// Forgets one plugin's, as it stops drawing.
    pub fn forget(&mut self, plugin: &str) {
        self.kept.retain(|(owner, _), _| owner != plugin);
        self.order.retain(|(owner, _)| owner != plugin);
        self.failures.retain(|(owner, _), _| owner != plugin);
        self.changes = self.changes.wrapping_add(1);
    }

    fn keep(&mut self, key: (String, String), state: WebPictureState) {
        while self.order.len() >= Self::KEPT {
            if let Some(old) = self.order.pop_front() {
                self.kept.remove(&old);
                self.failures.remove(&old);
            }
        }
        self.order.push_back(key.clone());
        self.kept.insert(key, state);
    }
}

impl PluginState {
    /// Reads the store, the lock file and the enabled manifests, and starts
    /// nothing: the helper runs from the first activation onward.
    ///
    /// `wake` is called with every [`Notice`]; the application turns it into an
    /// event, so a hook's answer arrives without a poll.
    pub fn open(
        data_dir: &Path,
        version: &str,
        wake: Arc<dyn Fn(Notice) + Send + Sync>,
    ) -> anyhow::Result<Self> {
        let world = Arc::new(crate::plugins::world::World::new(version));
        // The bridge reads the same value through its own trait, so a guest's
        // answers come from what this side published.
        let as_wire: Arc<dyn yapfast_plugins::bridge::world::World> = world.clone();
        let mut bridge = bridge::Bridge::open(
            data_dir,
            wake,
            bridge::Host {
                tasks: Arc::new(crate::plugins::tasks::Tasks::default()),
                // The helper's own words are the application's log.
                stderr: || yapfast_plugins::spawn::Stderr::from_log(crate::logging::log_file()),
            },
            as_wire,
        )?;
        // The gate is this side's to build. It holds the grants and opens the
        // socket, because the helper has neither a person to ask nor a client
        // to open one with; until it is installed here, every `http.fetch`
        // answers `unsupported` and no plugin can reach the network at all.
        let grants = Arc::new(crate::plugins::grants::Grants::load(
            data_dir.join("grants.json"),
        )?);
        let gate = Arc::new(
            crate::plugins::network::NetworkGate::new(
                Arc::clone(&grants),
                Arc::new(crate::plugins::transport::PinnedTransport),
                data_dir.join("plugins-http"),
            )
            .with_resolver(Arc::new(crate::plugins::network::SystemResolver)),
        );
        bridge.install_network(gate);
        // `media.get` reads the picture store and nothing else, so a build with
        // no Discord client has no store and answers `unsupported`.
        #[cfg(feature = "discord")]
        bridge.install_pictures(Arc::new(crate::plugins::world::Disk));
        Ok(PluginState {
            bridge,
            attach_dir: data_dir.join("plugins-attach"),
            retained: crate::plugins::retention::Kept::new(data_dir.join("plugins-retained")),
            world,
            grants,
            settings: settings::Store::new(data_dir.join("plugins")),
            refused: BTreeMap::new(),
            identities: crate::plugins::identity::Identities::default(),
            code_blocks: crate::plugins::code_block::CodeBlocks::default(),
            presences: crate::plugins::presence::Presences::default(),
            roster: crate::plugins::presence::Roster::default(),
            web_pictures: WebPictures::default(),
            held_alerts: Vec::new(),
            held_toasts: Vec::new(),
            held_leave: None,
            held_presence: Vec::new(),
            session: None,
        })
    }

    /// What the application knows, for it to publish into: the account, the
    /// lists, the open room's messages and members. The bridge answers a
    /// guest's reads from the same value, which is why it is cheap to publish
    /// into: an `Arc` clone per change, and nothing at all when nothing moved.
    /// Where the files a plugin made are written for the upload that sends
    /// them.
    pub fn attach_dir(&self) -> &Path {
        &self.attach_dir
    }

    /// The keybind actions the enabled plugins offer, for Settings → Keybinds.
    pub fn keybind_actions(&self) -> Vec<bridge::supervisor_account::KeybindAction> {
        self.bridge.keybind_actions()
    }

    /// The enabled plugin that takes a click on a sidebar row (`row_clicks`)
    /// in place of the room opening.
    pub fn row_click_taker(&self, click: &str) -> Option<PluginId> {
        self.bridge.row_click_taker(click)
    }

    /// The enabled plugin that takes rows dragged onto a drop zone
    /// (`row_drags`): `beside`.
    pub fn row_drag_taker(&self, zone: &str) -> Option<PluginId> {
        self.bridge.row_drag_taker(zone)
    }

    /// The sound a plugin plays for one of Yapfast's sound events, and which
    /// plugin, when one replaces it.
    pub fn sound_for(&self, event: &str) -> Option<bridge::supervisor_account::ReplacedSound> {
        self.bridge.sound_for(event)
    }

    /// The events a plugin replaces the sound of, and whether the person
    /// picked their own file for each.
    pub fn replaced_sounds(&self, plugin: &PluginId) -> Vec<(String, bool)> {
        self.bridge.replaced_sounds(plugin)
    }

    /// The person's own file for one of a plugin's replaced sounds, or none.
    pub fn set_picked_sound(
        &self,
        plugin: &PluginId,
        event: &str,
        file: Option<Vec<u8>>,
    ) -> Result<(), String> {
        self.bridge.set_picked_sound(plugin, event, file)
    }

    pub fn world(&self) -> &Arc<crate::plugins::world::World> {
        &self.world
    }

    /// What the person has allowed, for the page that asks and revokes.
    pub fn grants(&self) -> &Arc<crate::plugins::grants::Grants> {
        &self.grants
    }

    /// Records the answer to a consent ask, so the plugin's next request is
    /// allowed or refused rather than waiting for a dialog nobody saw.
    ///
    /// The requests already waiting on that answer are let go here too: an
    /// allow makes its request again, and a refusal hands the guest the reason.
    pub fn answer_consent(
        &self,
        plugin: &PluginId,
        host: &yapfast_plugin_api::capability::HostPattern,
        allow: bool,
        lasts: crate::plugins::grants::Lasts,
    ) -> anyhow::Result<()> {
        self.grants.answer(plugin, host, allow, lasts)?;
        let waiting = self.bridge.answer_consent(plugin, host, allow);
        if waiting > 0 {
            tracing::debug!(
                %plugin,
                host = %host,
                waiting,
                "a consent answer let go the requests that were waiting on it"
            );
        }
        Ok(())
    }

    /// Takes a host back from a plugin: the gate refuses its next request for
    /// it, and the requests already waiting about it are refused now.
    /// Whether powerful plugins are allowed, the switch in Advanced.
    pub fn powerful_enabled(&self) -> bool {
        self.bridge.powerful_enabled()
    }

    /// Turns the switch in Advanced on or off.
    pub fn set_powerful_enabled(&mut self, enabled: bool) -> anyhow::Result<()> {
        self.bridge.set_powerful_enabled(enabled)
    }

    /// Asks the plugins that offer to open links on this one's host; the ids
    /// their offers come back under.
    pub fn link_open(&mut self, url: &str) -> Vec<u64> {
        self.bridge.link_open(url)
    }

    /// Asks for the pictures from the web these drawings show that nobody has
    /// asked for yet.
    pub fn want_pictures(&mut self, wanted: &[(String, String)]) {
        for (plugin, url) in wanted {
            if !self.web_pictures.ask(plugin, url) && !self.web_pictures.retry(plugin, url) {
                continue;
            }
            let asked = PluginId::parse(plugin)
                .ok()
                .is_some_and(|id| self.bridge.web_picture(&id, url));
            if !asked {
                self.web_pictures
                    .arrived(plugin, url, WebPictureState::Failed);
            }
        }
    }

    /// Whether an enabled plugin ranks the quick switcher.
    pub fn ranks_switcher(&self) -> bool {
        self.bridge.ranks_switcher()
    }

    /// Asks it about what the switcher found.
    pub fn switcher_rank(&mut self, pending: yapfast_plugin_api::hook::SwitcherPending) -> bool {
        self.bridge.switcher_rank(pending)
    }

    /// The person's answer to a powerful capability's first-use dialog.
    pub fn answer_powerful(
        &mut self,
        plugin: &PluginId,
        capability: yapfast_plugin_api::capability::Capability,
        allow: bool,
        folder: Option<std::path::PathBuf>,
    ) -> anyhow::Result<()> {
        self.bridge
            .answer_powerful(plugin, capability, allow, folder)
    }

    /// What the person pasted into a plugin's sign-in dialog.
    pub fn sign_in_pasted(&self, plugin: &PluginId, text: &str) -> anyhow::Result<()> {
        self.bridge.sign_in_pasted(plugin, text)
    }

    /// The token a `yapfast://plugin-oauth/<plugin>` link brought back.
    pub fn sign_in_link(&self, plugin: &PluginId, query: &str) -> anyhow::Result<()> {
        self.bridge.sign_in_link(plugin, query)
    }

    /// Keeps the copy of a file the person picked for a plugin's
    /// `files.open`, and gives the body number it is read by.
    pub fn keep_opened(&self, plugin: &PluginId, path: std::path::PathBuf, bytes: u64) -> u64 {
        self.bridge.keep_opened(plugin, path, bytes)
    }

    /// Where the copies of files people picked for plugins are held:
    /// `<data>/plugins-open/<plugin>`.
    pub fn open_dir(&self, plugin: &PluginId) -> std::path::PathBuf {
        self.attach_dir
            .with_file_name("plugins-open")
            .join(plugin.as_str())
    }

    /// A plugin's sign-in dialog was closed before it finished.
    pub fn sign_in_closed(&self, plugin: &PluginId) {
        self.bridge.sign_in_closed(plugin);
    }

    /// Takes a powerful capability back from a plugin.
    pub fn revoke_powerful(
        &mut self,
        plugin: &PluginId,
        capability: yapfast_plugin_api::capability::Capability,
    ) -> anyhow::Result<()> {
        self.bridge.revoke_powerful(plugin, capability)
    }

    /// What an installed plugin's manifest declares it may do.
    pub fn permissions(
        &self,
        plugin: &PluginId,
    ) -> Option<yapfast_plugin_api::capability::Permissions> {
        self.bridge.permissions(plugin)
    }

    /// What the person allowed a plugin of the powerful tier.
    pub fn powerful_granted(&self, plugin: &PluginId) -> crate::plugins::powerful::Granted {
        self.bridge.powerful_granted(plugin)
    }

    /// A plugin's local endpoint, while it serves.
    pub fn endpoint(
        &self,
        plugin: &PluginId,
    ) -> Option<crate::plugins::bridge::supervisor_powerful::EndpointView> {
        self.bridge.endpoint(plugin)
    }

    pub fn revoke_host(
        &self,
        plugin: &PluginId,
        host: &yapfast_plugin_api::capability::HostPattern,
    ) -> anyhow::Result<()> {
        self.grants.revoke(plugin, host)?;
        self.bridge.refuse_host(plugin, host);
        Ok(())
    }

    /// What the person allows the helper: its whole memory budget and how long
    /// an instance may sit without a call before it is evicted.
    pub fn limits(&self) -> yapfast_plugin_api::limits::Limits {
        self.bridge.limits()
    }

    /// Applies a new pair of limits, as [`Self::limits`] reports it from now on:
    /// written to `budget.json`, and sent to a helper that is already running.
    ///
    /// The choice applies now even when it couldn't be written down, which is
    /// what the error says: it is the save's, not the change's.
    pub fn set_limits(&mut self, chosen: yapfast_plugin_api::limits::Limits) -> anyhow::Result<()> {
        self.bridge.set_limits(chosen)
    }

    /// Whether an enabled plugin intercepts outgoing messages.
    ///
    /// The send path asks this before it builds a draft, so a plugin system
    /// with nothing intercepting costs one atomic load per send rather than a
    /// draft, a copy of the composer's text and a frame.
    pub fn intercepts_sends(&self) -> bool {
        self.bridge.intercepts_sends()
    }

    /// Whether anything subscribed to this kind of event, so a tap that is
    /// about to build an envelope can ask first.
    pub fn subscribes(&self, kind: EventKind) -> bool {
        self.bridge.subscribes(kind)
    }

    /// The commands the enabled plugins declare, as the composer's `/` parser
    /// reads them. Cheap enough to ask per keystroke that starts a command.
    pub fn commands(&self) -> Vec<(PluginId, CommandDecl)> {
        self.bridge.commands()
    }

    /// The same, with each plugin's own name, for the composer's list: two
    /// plugins may declare `ping`, and so may a Discord app, so a row says which
    /// plugin it would run.
    pub fn commands_named(&self) -> Vec<(PluginId, String, CommandDecl)> {
        self.bridge.commands_named()
    }

    /// Runs one command: the helper calls the plugin, and its answer comes
    /// back as [`Notice::Command`].
    pub fn run_command(&mut self, plugin: &PluginId, invocation: CommandInvocation) {
        self.bridge.run_command(plugin, invocation);
    }

    /// Hands a plugin what the person did with something it drew: a menu row
    /// it added was chosen, a widget it drew was clicked or changed, or a
    /// notice of its was closed.
    ///
    /// Nothing comes back, and the plugin is not woken for it: a plugin that
    /// isn't running has drawn nothing to click.
    pub fn deliver(&mut self, input: &crate::plugins::Input) {
        self.bridge.input(input);
    }

    /// Applies one change to a plugin's settings, stores what changed, and
    /// tells a running instance through `settings.on_change`.
    ///
    /// Answers the keys whose values changed: none for an edit the form refused,
    /// or one that changed nothing, which is what a hidden or disabled setting
    /// gets. Nothing restarts.
    pub fn set_setting(&mut self, plugin: &PluginId, edit: settings::Edit) -> Vec<String> {
        let Some(mut form) = self.bridge.form(plugin) else {
            return Vec::new();
        };
        // A refusal from the last edit of this plugin's form comes with it, so
        // the page keeps saying why until that field changes.
        form.refused = self.refused.get(plugin).cloned().unwrap_or_default();
        let changed = form.edit(edit);
        if form.refused.is_empty() {
            self.refused.remove(plugin);
        } else {
            self.refused.insert(plugin.clone(), form.refused.clone());
        }
        if changed.is_empty() {
            return changed;
        }
        // The disk is the store's thread's business; the running instance hears
        // now, so a setting takes effect at once rather than at the next start.
        self.settings.save(plugin.as_str(), &form.values);
        let held = form.values.to_json();
        let values: BTreeMap<String, Value> = changed
            .iter()
            .filter_map(|key| Some((key.clone(), held.get(key)?.clone())))
            .collect();
        self.bridge.settings_news(
            plugin,
            SettingsNews {
                changed: values,
                widget: None,
            },
        );
        changed
    }

    /// Sets a plugin's settings from another client's, as bringing it over
    /// does: each value checked by its setting's own rules ([`Form::replace`]),
    /// a number past a setting's range brought to its nearest end, the rest
    /// refused with the setting's reason. Stored once, and told to a running
    /// instance. Answers the keys set, and those refused with why.
    ///
    /// [`Form::replace`]: settings::Form::replace
    pub fn bring_settings(
        &mut self,
        plugin: &PluginId,
        values: &BTreeMap<String, Value>,
    ) -> (Vec<String>, Vec<(String, String)>) {
        if values.is_empty() {
            return (Vec::new(), Vec::new());
        }
        let Some(mut form) = self.bridge.form(plugin) else {
            return (
                Vec::new(),
                values
                    .keys()
                    .map(|key| (key.clone(), "its settings couldn't be read".to_owned()))
                    .collect(),
            );
        };
        let mut applied = Vec::new();
        let mut refused = Vec::new();
        let mut changed = Vec::new();
        for (key, value) in values {
            let tried = form.replace(key, value).or_else(|why| {
                let nearest = form
                    .schema
                    .setting(key)
                    .and_then(|setting| settings::nearest(&setting.kind, value));
                match nearest {
                    Some(nearest) => form.replace(key, &nearest),
                    None => Err(why),
                }
            });
            match tried {
                Ok(keys) => {
                    applied.push(key.clone());
                    changed.extend(keys);
                }
                Err(why) => refused.push((key.clone(), why)),
            }
        }
        if !changed.is_empty() {
            self.settings.save(plugin.as_str(), &form.values);
            let held = form.values.to_json();
            let news: BTreeMap<String, Value> = changed
                .iter()
                .filter_map(|key| Some((key.clone(), held.get(key)?.clone())))
                .collect();
            self.bridge.settings_news(
                plugin,
                SettingsNews {
                    changed: news,
                    widget: None,
                },
            );
        }
        (applied, refused)
    }

    /// `settings.set`: a plugin writes one of its own settings, checked as the
    /// page checks the person's typing; a select takes its option's value. A
    /// list setting is the person's to edit row by row and isn't written
    /// whole.
    pub fn set_own_setting(
        &mut self,
        plugin: &PluginId,
        key: &str,
        value: &Value,
    ) -> Result<(), String> {
        let form = self
            .bridge
            .form(plugin)
            .ok_or_else(|| format!("{plugin} has no settings"))?;
        let setting = form
            .schema
            .setting(key)
            .ok_or_else(|| format!("{plugin} declares no setting named `{key}`"))?;
        let input = match (&setting.kind, value) {
            // A list is written whole: its rows, each checked by its fields.
            (settings::Kind::List { .. }, _) => return self.replace_setting(plugin, key, value),
            (settings::Kind::Widget, _) | (settings::Kind::Heading, _) => {
                return Err(format!("`{key}` holds no value"));
            }
            // A picker of several takes its ids, one a line to the form.
            (settings::Kind::Pick { multiple: true, .. }, Value::Array(ids)) => {
                let ids = ids
                    .iter()
                    .map(|id| {
                        id.as_str()
                            .ok_or_else(|| format!("`{key}` takes a list of ids"))
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                settings::Input::Text(ids.join("\n"))
            }
            (settings::Kind::Select { options, .. }, Value::String(chosen)) => {
                let index = options
                    .iter()
                    .position(|option| option.value == *chosen)
                    .ok_or_else(|| format!("`{chosen}` isn't one of `{key}`'s options"))?;
                settings::Input::Text(index.to_string())
            }
            (_, Value::Bool(on)) => settings::Input::Bool(*on),
            (_, Value::String(text)) => settings::Input::Text(text.clone()),
            (_, Value::Number(number)) => settings::Input::Text(number.to_string()),
            _ => return Err(format!("`{key}` takes a string, a number or a boolean")),
        };
        self.set_setting(
            plugin,
            settings::Edit::Set {
                key: key.to_owned(),
                value: input,
            },
        );
        match self
            .refused
            .get(plugin)
            .and_then(|refused| refused.get(key))
        {
            Some(why) => Err(format!("`{key}` was refused: {}", why.message)),
            None => Ok(()),
        }
    }

    /// A setting the plugin writes whole, as `settings.set` does with a list:
    /// checked by its rules, stored, and told to the running plugin as a
    /// change, as the person's own edit is.
    fn replace_setting(
        &mut self,
        plugin: &PluginId,
        key: &str,
        value: &Value,
    ) -> Result<(), String> {
        let mut form = self
            .bridge
            .form(plugin)
            .ok_or_else(|| format!("{plugin} has no settings"))?;
        let changed = form
            .replace(key, value)
            .map_err(|why| format!("`{key}` was refused: {why}"))?;
        if changed.is_empty() {
            return Ok(());
        }
        self.refused.remove(plugin);
        self.settings.save(plugin.as_str(), &form.values);
        let held = form.values.to_json();
        let values: BTreeMap<String, Value> = changed
            .iter()
            .filter_map(|key| Some((key.clone(), held.get(key)?.clone())))
            .collect();
        self.bridge.settings_news(
            plugin,
            SettingsNews {
                changed: values,
                widget: None,
            },
        );
        Ok(())
    }

    /// Hands the input of a widget one of its settings draws to a running
    /// instance, the way a changed value is handed to it.
    ///
    /// A widget setting holds no value of its own, so nothing is stored: what
    /// the plugin does with the input is its own business.
    pub fn setting_widget(&mut self, plugin: &PluginId, key: &str, id: &str, value: &str) {
        self.bridge.settings_news(
            plugin,
            SettingsNews {
                changed: BTreeMap::new(),
                widget: Some(WidgetInput {
                    setting: key.to_owned(),
                    id: id.to_owned(),
                    value: value.to_owned(),
                }),
            },
        );
    }

    /// Drops every instance now, keeping the helper: for a moment the parent
    /// knows is idle, such as the window going to the tray.
    pub fn evict(&mut self) {
        self.bridge.evict();
    }

    /// Whether any plugin is enabled. The tap points test this first.
    pub fn enabled(&self) -> bool {
        self.bridge.enabled()
    }

    /// Activates what must run at startup: plugins whose manifest says
    /// `startup`, and any that intercept outgoing messages, since the first
    /// message must not go out before they are ready.
    pub fn start(&mut self) {
        self.bridge.start();
    }

    /// Hands one event to the plugins subscribed to it.
    ///
    /// The event is serialized once, only if someone subscribed, and its filter
    /// is applied here rather than in the helper.
    pub fn observe(&mut self, event: EventEnvelope) {
        self.bridge.observe(event);
    }

    /// Holds the activities about to be published for the plugins that
    /// rewrite them.
    pub fn activities(&mut self, activities: serde_json::Value) -> Option<u64> {
        self.bridge.activities(activities)
    }

    /// Holds the person's leaving the call in `room` while the plugins with
    /// `voice_pre_leave` answer; `None` when none is asked.
    pub fn voice_leaving(&mut self, room: &str) -> Option<u64> {
        self.bridge.voice_leaving(room)
    }

    /// Whether a plugin gates notifications.
    pub fn gates_notifications(&self) -> bool {
        self.bridge.gates_notifications()
    }

    /// Holds a notification for the plugins that gate them.
    pub fn notification(
        &mut self,
        pending: yapfast_plugin_api::hook::NotificationPending,
    ) -> Option<u64> {
        self.bridge.notification(pending)
    }

    /// Whether a plugin other than `from` gates toasts and plugin
    /// notifications.
    pub fn gates_toasts(&self, from: &PluginId) -> bool {
        self.bridge.gates_toasts(from)
    }

    /// Holds a plugin's notification for the plugins that gate toasts.
    pub fn toast(
        &mut self,
        pending: yapfast_plugin_api::hook::ToastPending,
        from: &PluginId,
    ) -> Option<u64> {
        self.bridge.toast(pending, from)
    }

    /// The same, for an event the person caused: each plugin told has the
    /// gesture.
    pub fn observe_gesture(&mut self, event: EventEnvelope) {
        self.bridge.observe_gesture(event);
    }

    /// Answers a call the application carried out, under the number the guest
    /// asked with.
    pub fn answer_call(&mut self, plugin: &PluginId, call: u64, answer: HostReturn) {
        self.bridge.answer_call(plugin, call, answer);
    }

    /// Whether an enabled plugin draws under messages, which a visible row
    /// checks before it costs anything.
    pub fn decorates(&self) -> bool {
        self.bridge.decorates()
    }

    /// Asks each of them what it draws under the rows on screen.
    pub fn decorate(&mut self, rows: &[yapfast_plugin_api::message::DecorateRequest]) {
        self.bridge.decorate(rows);
    }

    /// Whether an enabled plugin says how people look. A surface that shows a
    /// person asks this before it costs an answer.
    pub fn identifies(&self) -> bool {
        self.bridge.identifies()
    }

    /// How plugins say this person looks, when anything about them changed.
    ///
    /// It is one answer per (person, server) and not one per row: the cache is
    /// what makes a channel of twenty messages from one author cost one answer.
    pub fn identity(
        &mut self,
        person: &str,
        server: Option<&str>,
    ) -> Option<Arc<yapfast_plugin_api::identity::Identity>> {
        self.identities
            .get(person, server, std::time::Instant::now())
    }

    /// [`Self::identity`] for a surface that draws many people at once: it
    /// doesn't move them up the kept list, so it borrows nothing mutably.
    pub fn identity_of(
        &self,
        person: &str,
        server: Option<&str>,
    ) -> Option<Arc<yapfast_plugin_api::identity::Identity>> {
        self.identities
            .peek(person, server, std::time::Instant::now())
    }

    /// Asks the plugins about one person, when what is kept about them is
    /// missing or stale. A fresh answer costs nothing, which is what makes this
    /// safe to call from wherever a person is drawn.
    pub fn ask_identity(&mut self, request: yapfast_plugin_api::identity::IdentityRequest) {
        if !self.bridge.identifies() {
            return;
        }
        let pair = request.pair();
        if !self.identities.needs(
            &pair.0,
            Some(pair.1.as_str()).filter(|server| !server.is_empty()),
            std::time::Instant::now(),
        ) {
            return;
        }
        self.bridge.ask_identities(&[request]);
    }

    /// Keeps what a plugin answered about one person, and answers whether what
    /// a surface draws changed: the same answer again redraws nothing.
    pub fn note_identity(
        &mut self,
        person: &str,
        server: Option<&str>,
        rank: usize,
        identity: Option<yapfast_plugin_api::identity::Identity>,
    ) -> bool {
        self.identities
            .note(person, server, rank, identity, std::time::Instant::now())
    }

    /// Forgets every answer about how people look, which is what changing which
    /// plugins are enabled asks for: what a plugin that no longer runs said must
    /// not stay on screen. Answers whether anything was forgotten.
    pub fn forget_identities(&mut self) -> bool {
        self.identities.forget()
    }

    /// Forgets what plugins said about one person, so the next surface that
    /// shows them asks again.
    pub fn forget_identity(&mut self, person: &str) -> bool {
        self.identities.forget_person(person)
    }

    /// Asks again about one person, or everyone kept (`identity.refresh`),
    /// keeping what was said drawn until each new answer replaces it: a
    /// refresh never draws a name plain in between. True when anything was
    /// kept to ask about.
    pub fn refresh_identities(&mut self, person: Option<&str>) -> bool {
        match person {
            Some(person) => self.identities.refresh_person(person),
            None => self.identities.refresh(),
        }
    }

    /// What a recording answers its plugin through, once the plugin system
    /// runs.
    pub fn answerer(&mut self) -> Option<crate::plugins::bridge::Answerer> {
        self.bridge.answerer()
    }

    /// What paces plugins' overlays, once the plugin system runs.
    pub fn overlay_ticker(&mut self) -> Option<crate::plugins::bridge::OverlayTicker> {
        self.bridge.overlay_ticker()
    }

    /// Lets the rows on screen be asked for their decorations again now.
    pub fn decorate_again(&mut self) {
        self.bridge.decorate_again();
    }

    /// Lets the rows on screen ask one plugin again now, for one that said
    /// its decorations changed; the others keep their once-a-second window.
    pub fn decorate_again_for(&mut self, plugin: &PluginId) {
        self.bridge.decorate_again_for(plugin);
    }

    /// The count of answers that changed how somebody looks, so a redraw
    /// happens on a change and not on every answer.
    pub fn identity_changes(&self) -> u64 {
        self.identities.changes()
    }

    /// Whether an enabled plugin colours code blocks. A row reads its own
    /// markdown for fences only when one does.
    pub fn colours_code(&self) -> bool {
        self.bridge.colours_code()
    }

    /// Whether an enabled plugin keeps deleted messages visible, which is the
    /// only reason the timeline merges what the backend dropped.
    pub fn retains(&self) -> bool {
        self.bridge.retains()
    }

    /// Whether this block has been asked about, either way: a block whose
    /// answer is kept is never asked about again.
    pub fn knows_code_block(&self, block: &str) -> bool {
        self.code_blocks.knows(block)
    }

    /// The colours of one code block, or nothing: a block nobody coloured is
    /// drawn plain, the same as one nobody asked about.
    pub fn code_block(&self, block: &str) -> Option<Arc<Vec<yapfast_plugin_api::code::Span>>> {
        self.code_blocks.get(block)
    }

    /// Asks the plugins about these code blocks, which the caller takes from the
    /// fences of the messages on screen.
    pub fn ask_code_blocks(
        &mut self,
        blocks: &[yapfast_plugin_api::code::CodeBlockRequest],
        room: &str,
    ) {
        if !self.bridge.colours_code() || blocks.is_empty() {
            return;
        }
        self.bridge.ask_code_blocks(blocks, room);
    }

    /// Where a plugin runs (`crate::plugins::scopes`).
    pub fn scope(&self, plugin: &PluginId) -> crate::plugins::scopes::Scope {
        self.bridge.scope(plugin)
    }

    /// Changes where a plugin runs, kept in `scopes.json`; true when it
    /// changed. An error is a change that applies and couldn't be written down.
    pub fn set_scope(
        &mut self,
        plugin: &PluginId,
        scope: crate::plugins::scopes::Scope,
    ) -> anyhow::Result<bool> {
        self.bridge.set_scope(plugin, scope)
    }

    /// Whether a plugin runs in `place`.
    pub fn runs_in(&self, plugin: &PluginId, place: &crate::plugins::scopes::Place) -> bool {
        self.bridge.runs_in(plugin, place)
    }

    /// The plugins turned off in `place`.
    pub fn off_in(&self, place: &crate::plugins::scopes::Place) -> Vec<PluginId> {
        self.bridge.off_in(place)
    }

    /// Counts one Discord request made for a plugin, and answers the warning
    /// to show, if this one is worth one.
    pub fn note_rate(
        &self,
        plugin: &PluginId,
        note: &crate::plugins::rates::Note,
    ) -> Option<crate::plugins::rates::Warning> {
        self.bridge.note_rate(plugin, note)
    }

    /// A number that moves whenever where any plugin runs does.
    pub fn scope_changes(&self) -> u64 {
        self.bridge.scope_changes()
    }

    /// Keeps what a plugin made of one code block, and answers whether what a
    /// surface draws changed.
    pub fn note_code_block(
        &mut self,
        block: &str,
        rank: usize,
        spans: Option<Vec<yapfast_plugin_api::code::Span>>,
    ) -> bool {
        self.code_blocks.note(block, rank, spans)
    }

    /// Forgets every code block's colours, which is what changing which plugins
    /// are enabled asks for. Answers whether anything was forgotten.
    pub fn forget_code_blocks(&mut self) -> bool {
        self.code_blocks.forget()
    }

    /// The count of answers that changed how a block draws, so the interface
    /// redraws a block that was coloured and not every block asked about.
    pub fn code_block_changes(&self) -> u64 {
        self.code_blocks.changes()
    }

    /// The people in this member list whose presence moved, which is what a
    /// `presence` subscriber is told. The first list of a conversation reports
    /// nobody: a plugin can read who is there with `people.member`.
    ///
    /// It costs one comparison per member and nothing else, so a member list
    /// that arrives again with the same presences makes no event at all.
    pub fn presence_changes(
        &mut self,
        people: &[crate::chat::ChatMember],
    ) -> Vec<(String, &'static str)> {
        let first = self.presences.empty();
        self.presences.changes(people, first)
    }

    /// Who appeared in and who left the open room's member list since its last
    /// list: one comparison per member.
    pub fn roster_changes(
        &mut self,
        room: &str,
        people: &[crate::chat::ChatMember],
    ) -> (Vec<(String, String)>, Vec<String>) {
        self.roster.changes(room, people)
    }

    /// Forgets every presence said, for when the people it was about are no
    /// longer the ones on screen.
    pub fn forget_presences(&mut self) {
        self.presences.forget();
        self.roster.forget();
    }

    /// Whether an enabled plugin badges people in the member list, which a list
    /// that scrolls checks before it costs anything.
    pub fn decorates_members(&self) -> bool {
        self.bridge.decorates_members()
    }

    /// How many plugins badge people in the member list.
    pub fn member_decorator_count(&self) -> usize {
        self.bridge.member_decorator_count()
    }

    /// Asks each of them for the badge of a person the member list shows.
    pub fn decorate_members(
        &mut self,
        rows: &[yapfast_plugin_api::message::DecorateMemberRequest],
    ) {
        self.bridge.decorate_members(rows);
    }

    /// Runs the `message.pre_send` chain, if anything intercepts sends.
    pub fn pre_send(&mut self, draft: Draft) -> PreSend {
        self.bridge.pre_send(draft)
    }

    /// Runs the chain in front of an edit, which is its own set of plugins.
    pub fn pre_edit(&mut self, draft: Draft) -> PreSend {
        self.bridge.pre_edit(draft)
    }

    /// Runs the chain in front of a typing indicator, and answers the id it is
    /// held under when a plugin may withhold it.
    pub fn typing(&mut self, room: &str) -> Option<u64> {
        self.bridge.typing(room)
    }

    /// Runs the chain in front of an upload, and answers the id it is held
    /// under when a plugin may rename, withhold, read or replace it: the file
    /// is at `path`, and a replacement is held to `limit`, the room's.
    pub fn attachment(
        &mut self,
        pending: AttachmentPending,
        path: &Path,
        limit: u64,
    ) -> Option<u64> {
        self.bridge.attachment(pending, path, limit)
    }

    /// Turns a plugin on or off: the registry entry, the helper's instances and
    /// the interface all follow, without a restart.
    pub fn set_enabled(&mut self, plugin: &PluginId, enabled: bool) -> anyhow::Result<()> {
        self.bridge.set_enabled(plugin, enabled)?;
        if enabled {
            self.noted(plugin, crate::plugins::safe_mode::How::TurnedOn);
        }
        self.note_on();
        Ok(())
    }

    /// Starts this run's safe-mode record under `plugins_dir`, with the
    /// plugins on now.
    pub fn begin_session(&mut self, plugins_dir: &Path) {
        self.session = Some(crate::plugins::safe_mode::Session::begin(
            plugins_dir,
            self.bridge.on_named(),
        ));
    }

    /// This run's safe-mode record, once begun.
    pub fn session(&self) -> Option<&crate::plugins::safe_mode::Session> {
        self.session.as_ref()
    }

    /// The plugins on now, by id, with their names.
    pub fn on_named(&self) -> std::collections::BTreeMap<String, String> {
        self.bridge.on_named()
    }

    /// The record follows what is on.
    fn note_on(&self) {
        if let Some(session) = &self.session {
            session.set_on(self.bridge.on_named());
        }
    }

    /// The record notes what this run did to a plugin: the evidence a start
    /// after a crash reads.
    fn noted(&self, plugin: &PluginId, how: crate::plugins::safe_mode::How) {
        if let Some(session) = &self.session {
            let name = self.bridge.name(plugin).unwrap_or_default();
            session.changed(plugin.as_str(), &name, how);
        }
    }

    /// Every plugin's state, for the page that lists them.
    pub fn statuses(&self) -> Vec<(PluginId, PluginStatus)> {
        self.bridge.statuses()
    }

    /// One plugin's name as its manifest writes it, for the dialog that asks
    /// about it: a person answers about a name, not about an id.
    pub fn name(&self, plugin: &PluginId) -> Option<String> {
        self.bridge.name(plugin)
    }

    /// A number that moves when what the interface draws for plugins does; see
    /// [`Self::interfaces`].
    pub fn interface_key(&self) -> u64 {
        self.bridge.interface_key()
    }

    /// The enabled plugins' manifests as the interface reads them, from the
    /// store.
    pub fn interfaces(&self) -> Vec<crate::plugins::Manifest> {
        self.bridge.interfaces()
    }

    /// A plugin's settings as `settings.get` reads them, the defaults where
    /// nothing was set: what a manifest's setting tests are tested against.
    pub fn setting_values(&self, plugin: &PluginId) -> Option<Value> {
        self.bridge.form(plugin).map(|form| form.values.to_json())
    }

    /// Every installed plugin's manifest, state and recent log, for the page
    /// that lists them.
    pub fn listed(&self) -> Vec<crate::plugins::registry::Listed> {
        self.bridge.listed()
    }

    /// The folder a development plugin was loaded from, which Restart loads
    /// again (`Bridge::package_folder`).
    pub fn package_folder(&self, plugin: &str) -> Option<&Path> {
        self.bridge.package_folder(plugin)
    }

    /// One of a plugin's own pictures from the store, as `assets.get` reads
    /// it (`Bridge::picture`).
    pub fn picture(&self, plugin: &str, name: &str) -> Option<Vec<u8>> {
        self.bridge.picture(plugin, name)
    }

    /// Installs a plugin from a folder and watches it, which is the development
    /// loop: a save in that folder reloads it.
    pub fn load_folder(&mut self, folder: &Path) -> anyhow::Result<PluginId> {
        let plugin = self.bridge.load_folder(folder)?;
        self.noted(&plugin, crate::plugins::safe_mode::How::Loaded);
        self.note_on();
        Ok(plugin)
    }

    /// Reads a plugin out of its repository, for the page: the answer comes back
    /// as [`Notice::Fetched`], so the window never waits.
    pub fn fetch(&mut self, url: String) {
        self.bridge.fetch(url);
    }

    /// Reads the marketplace's registry for the page: the answer comes back as
    /// [`Notice::Catalog`], so the window never waits on it either.
    pub fn catalog(&mut self, url: String) {
        self.bridge.catalog(url);
    }

    /// Writes a fetched plugin into the store, once the person accepted its
    /// review, and tells the page what the store holds now.
    pub fn install(&mut self, package: &crate::plugins::store::Package) -> anyhow::Result<()> {
        let update = self.bridge.name(&package.id).is_some();
        self.bridge.install(package)?;
        self.noted(
            &package.id,
            if update {
                crate::plugins::safe_mode::How::Updated
            } else {
                crate::plugins::safe_mode::How::Installed
            },
        );
        self.note_on();
        Ok(())
    }

    /// Removes a plugin, and its storage and settings when `delete_data`.
    pub fn uninstall(&mut self, plugin: &PluginId, delete_data: bool) -> anyhow::Result<()> {
        self.bridge.uninstall(plugin, delete_data)?;
        self.note_on();
        Ok(())
    }

    /// Goes back to the version the last install replaced.
    pub fn roll_back(&mut self, plugin: &PluginId) -> anyhow::Result<()> {
        self.bridge.roll_back(plugin)?;
        self.noted(plugin, crate::plugins::safe_mode::How::RolledBack);
        self.note_on();
        Ok(())
    }

    /// What Settings → Plugins shows: a copy of what the runtime knows, so
    /// the page reads it without touching a lock. What a form refused comes
    /// with it, because a refused value is never stored and the page's copy of
    /// the form is read back from the store.
    pub fn page(&self) -> crate::plugins::page::View {
        // A log line's time is the application's clock: its hour format and its
        // time zone are settings this side holds.
        let mut view = self.bridge.page(&self.grants, &|at: u64| {
            crate::clock::time_with(at / 1000, false, true)
        });
        for installed in &mut view.installed {
            let Ok(id) = PluginId::parse(&installed.id) else {
                continue;
            };
            if let Some(refused) = self.refused.get(&id) {
                installed.settings.refused = refused.clone();
            }
        }
        view
    }

    /// What the helper process is doing, for the page that says so.
    pub fn helper(&self) -> crate::plugins::bridge::HelperState {
        self.bridge.helper()
    }

    /// Why the plugin system is off, when it is.
    pub fn off(&self) -> Option<String> {
        self.bridge.off()
    }

    /// Stops the helper, if it is running. Called when the application exits.
    pub fn shutdown(&mut self) {
        self.bridge.shutdown();
    }
}

#[cfg(test)]
mod web_picture_tests {
    use super::*;
    use std::time::{Duration, Instant};

    const PLUGIN: &str = "io.example.player";
    const COVER: &str = "https://i.scdn.co/image/ab67616d0000b273abc";

    /// A cover that failed to come (the network not up yet at launch, a slow
    /// lookup) is asked for again after a wait instead of staying a
    /// placeholder for the whole run, a few times and then no more.
    #[test]
    fn a_failed_picture_is_asked_for_again_after_a_wait() {
        let mut pictures = WebPictures::default();
        assert!(pictures.ask(PLUGIN, COVER));
        assert!(!pictures.ask(PLUGIN, COVER), "asked once while it loads");
        pictures.arrived(PLUGIN, COVER, WebPictureState::Failed);
        let failed = Instant::now();
        assert!(!pictures.retry_due(PLUGIN, COVER, failed), "not at once");
        assert!(
            !pictures.retry(PLUGIN, "https://i.scdn.co/other"),
            "only a failed one"
        );

        let mut attempts = 1;
        let mut failed = failed;
        loop {
            // Each failure doubles the wait.
            let wait = WebPictures::RETRY_AFTER * (1 << (attempts - 1));
            assert!(!pictures.retry_due(PLUGIN, COVER, failed + wait - Duration::from_secs(1)));
            if !pictures.retry_due(PLUGIN, COVER, failed + wait + Duration::from_secs(1)) {
                break;
            }
            assert!(pictures.retry(PLUGIN, COVER));
            assert_eq!(pictures.get(PLUGIN, COVER), Some(&WebPictureState::Loading));
            pictures.arrived(PLUGIN, COVER, WebPictureState::Failed);
            failed = Instant::now();
            attempts += 1;
        }
        assert_eq!(
            attempts,
            1 + WebPictures::RETRIES,
            "the first ask and its retries"
        );
        assert!(!pictures.retry_due(PLUGIN, COVER, failed + Duration::from_secs(3600)));
    }

    /// One that comes after a failure is the picture, with no more retries.
    #[test]
    fn a_picture_that_comes_after_a_failure_stays() {
        let mut pictures = WebPictures::default();
        pictures.ask(PLUGIN, COVER);
        pictures.arrived(PLUGIN, COVER, WebPictureState::Failed);
        assert!(pictures.retry(PLUGIN, COVER));
        let picture = std::sync::Arc::new(yapfast_plugins::web_picture::WebPicture {
            width: 1,
            height: 1,
            rgba: vec![0; 4],
        });
        pictures.arrived(PLUGIN, COVER, WebPictureState::Ready(picture));
        assert!(matches!(
            pictures.get(PLUGIN, COVER),
            Some(WebPictureState::Ready(_))
        ));
        assert!(!pictures.retry_due(PLUGIN, COVER, Instant::now() + Duration::from_secs(3600)));
        pictures.forget(PLUGIN);
        assert!(pictures.get(PLUGIN, COVER).is_none());
    }
}
