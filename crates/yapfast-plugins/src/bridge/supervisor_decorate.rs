use super::*;
use decorate_cache::RowKey;
use yapfast_plugin_api::message::DecorateRequest;

impl Bridge {
    /// Asks every plugin that draws under messages what it draws under each row
    /// on screen.
    ///
    /// Only the rows the person can see are asked about, which is what keeps a
    /// long channel from costing one call per message, and a request that
    /// arrives while the helper has none is answered by the row staying plain.
    pub fn decorate(&mut self, rows: &[DecorateRequest]) {
        if rows.is_empty() {
            return;
        }
        // What a message says is `messages.read`'s, here as for code blocks
        // and events (PLAN.md §14: a plugin without it receives no message):
        // a plugin that decorates without it is asked with the body left out,
        // or one that also holds a network host could send every row on
        // screen away.
        let (plugins, enabled, scopes): (Vec<(PluginId, bool, u64)>, u64, _) = {
            let registry = self.shared.registry();
            let plugins = registry
                .decorators()
                .into_iter()
                .filter_map(|plugin| {
                    let entry = registry.entry(&plugin)?;
                    let reads = entry
                        .manifest
                        .permissions
                        .allows(yapfast_plugin_api::capability::Capability::MessagesRead);
                    // The version that answers is part of the key an answer is
                    // kept under, so an update is asked again.
                    let version = decorate_cache::version_key(
                        &entry.manifest.version.to_string(),
                        entry.module.as_ref().map(|module| module.sha.as_str()),
                    );
                    Some((plugin, reads, version))
                })
                .collect();
            // Where each runs, copied only when one is off somewhere.
            let scopes = registry.scopes().any().then(|| registry.scopes().clone());
            (plugins, registry.interface_key(), scopes)
        };
        if plugins.is_empty() {
            return;
        }
        let now = Instant::now();
        if self.decorate_asked.len() > MAX_DECORATE_ASKED {
            self.decorate_asked
                .retain(|_, asked| now.duration_since(*asked) < DECORATE_AGAIN_AFTER);
        }
        // One pass asks about a screenful, and a screenful is the most a person
        // can see: more than this is a report the interface got wrong.
        for row in rows.iter().take(MAX_DECORATE_ROWS) {
            let place = scopes
                .as_ref()
                .map(|_| crate::scopes::Place::of_room(&row.room));
            let mut keys = [None; 2];
            for (plugin, reads, version) in &plugins {
                // A plugin the person turned off here isn't asked about the
                // rows here, and keeps nothing it said elsewhere.
                if let (Some(scopes), Some(place)) = (&scopes, &place)
                    && !scopes.allows(plugin, place)
                {
                    continue;
                }
                // Two layers, each with its own saving. A scroll reports the
                // screen every 50 ms: a row that stayed on it is looked at
                // once a second, so a pass over a still screen costs a hash
                // per row and no notice at all.
                let generation = self.decorate_generation.get(plugin).copied().unwrap_or(0);
                // Hash each view of a row at most once, however many plugins draw it.
                let key =
                    *keys[usize::from(*reads)].get_or_insert_with(|| RowKey::new(row, *reads));
                if !due(
                    &mut self.decorate_asked,
                    question(enabled, generation, plugin, key),
                    now,
                ) {
                    continue;
                }
                // A row asked about before, with the same text and the same
                // version of the plugin, is answered from what was kept: a
                // scroll back costs a lookup, not a call into the guest.
                let look = self.shared.decorated().look(plugin, *version, key);
                match look {
                    decorate_cache::Look::Ask => {
                        self.send(Request::Decorate {
                            plugin: plugin.clone(),
                            request: request_for(row, *reads),
                        });
                    }
                    decorate_cache::Look::Waiting => {}
                    decorate_cache::Look::Answered(Some(output)) => {
                        self.shared.announce(Notice::Slot(*output));
                    }
                    decorate_cache::Look::Answered(None) => {}
                }
            }
        }
    }

    /// Lets the rows on screen be asked again at once, as a settings change
    /// does: the once-a-second window goes for every plugin.
    pub fn decorate_again(&mut self) {
        self.decorate_asked.clear();
    }

    /// Lets the rows on screen ask `plugin` again at once, for one that said
    /// its decorations changed (`ui.redecorate`). Its questions change, so
    /// only its own window goes: the other plugins' rows stay answered for the
    /// rest of their second, and a plugin that says so in a loop costs them
    /// nothing.
    pub fn decorate_again_for(&mut self, plugin: &PluginId) {
        let generation = self.decorate_generation.entry(plugin.clone()).or_default();
        *generation = generation.wrapping_add(1);
    }

    /// Asks every plugin that badges people what it badges the members on
    /// screen with.
    ///
    /// As with a message's decoration, only the rows in sight are asked about,
    /// so a large server costs what its list shows and not its whole roster.
    pub fn decorate_members(
        &mut self,
        rows: &[yapfast_plugin_api::message::DecorateMemberRequest],
    ) {
        let (plugins, scopes) = {
            let registry = self.shared.registry();
            let scopes = registry.scopes().any().then(|| registry.scopes().clone());
            (registry.member_decorators(), scopes)
        };
        if plugins.is_empty() || rows.is_empty() {
            return;
        }
        for row in rows.iter().take(MAX_DECORATE_ROWS) {
            let place = crate::scopes::Place::of_server(Some(&row.server));
            for plugin in &plugins {
                if scopes
                    .as_ref()
                    .is_some_and(|scopes| !scopes.allows(plugin, &place))
                {
                    continue;
                }
                self.send(Request::DecorateMember {
                    plugin: plugin.clone(),
                    request: row.clone(),
                });
            }
        }
    }

    /// Return the ticket from `Notice::Call` unchanged. Only its helper can
    /// translate it back to the guest's call number.
    pub fn answer_call(&mut self, plugin: &PluginId, call: u64, answer: HostReturn) {
        self.send(Request::CallAnswer {
            plugin: plugin.clone(),
            call,
            answer,
        });
    }

    /// See [`Registry::interface_key`].
    pub fn interface_key(&self) -> u64 {
        self.shared.registry().interface_key()
    }

    /// The enabled plugins' manifests as the interface reads them: their
    /// colours, hidden and resized parts, named parts and buttons. Read from the
    /// store, which is where a plugin installed from Settings keeps them; asked
    /// for only when [`Self::interface_key`] moved.
    pub fn interfaces(&self) -> Vec<crate::Manifest> {
        let enabled: Vec<PluginId> = self.shared.registry().enabled_ids().cloned().collect();
        if enabled.is_empty() {
            return Vec::new();
        }
        let store = self.shared.store();
        let Ok(lock) = store.lock() else {
            return Vec::new();
        };
        enabled
            .iter()
            .filter_map(|plugin| {
                let entry = lock.plugins.get(plugin)?;
                let text = store.manifest_text(entry).ok()?;
                match crate::Manifest::parse(&text) {
                    Ok(manifest) => Some(manifest),
                    Err(error) => {
                        tracing::warn!(%plugin, %error, "an enabled plugin's manifest couldn't be read for the interface");
                        None
                    }
                }
            })
            .collect()
    }

    /// One plugin's settings form: the schema its manifest declares, and the
    /// values it holds now.
    ///
    /// Read fresh for each edit, from the manifest and the store, so the person
    /// edits what is written down and nothing is held between edits.
    pub fn form(&self, plugin: &PluginId) -> Option<settings::Form> {
        let shared = self.shared();
        let manifest = shared.registry().entry(plugin)?.manifest.clone();
        let store = shared.store();
        let lock = store.lock().ok()?;
        let entry = lock.plugins.get(plugin)?;
        Some(crate::view::form(&store, plugin, &manifest, entry))
    }

    /// Hands a settings change to the instance that asked to hear about them.
    ///
    /// A change only reaches an instance that is running: starting a helper to
    /// tell a plugin something it reads when it starts would cost a process for
    /// nothing.
    pub fn settings_news(&mut self, plugin: &PluginId, news: SettingsNews) {
        // What it drew under messages may depend on what changed — a
        // translator's language is a setting — so its kept answers go, running
        // or not, and the rows on screen ask again.
        self.shared.decorated().forget(plugin);
        // The once-a-second window is keyed by a hash that can't be told
        // apart by plugin, and a settings change is rare: it all goes.
        self.decorate_asked.clear();
        if !matches!(self.helper(), HelperState::Running { .. }) {
            return;
        }
        self.send(Request::SettingsNews {
            plugin: plugin.clone(),
            news,
        });
    }

    /// The enabled plugins' commands, each with its plugin's own name: the
    /// composer's list says which plugin a row would run.
    pub fn commands_named(&self) -> Vec<(PluginId, String, CommandDecl)> {
        let registry = self.shared.registry();
        registry
            .commands()
            .into_iter()
            .filter_map(|(plugin, command)| {
                let name = registry.entry(&plugin)?.manifest.name.clone();
                Some((plugin, name, command))
            })
            .collect()
    }
}

/// Only build an owned request on a miss. A decorator without messages.read
/// gets neither the displayed text nor Discord's original text.
fn request_for(row: &DecorateRequest, reads: bool) -> DecorateRequest {
    if reads {
        return row.clone();
    }
    DecorateRequest {
        room: row.room.clone(),
        message: row.message.clone(),
        author: row.author.clone(),
        author_name: row.author_name.clone(),
        own: row.own,
        pinned: row.pinned,
        stickers: row.stickers.clone(),
        previous_message: row.previous_message.clone(),
        previous_author: row.previous_author.clone(),
        first_of_group: row.first_of_group,
        ..Default::default()
    }
}

/// Which question a row is for one plugin, as a hash: the row as the plugin
/// would see it, and the enabled plugins' versions. An edit, an update, or a
/// plugin turned off and on again is a new question, asked at once.
fn question(enabled: u64, generation: u64, plugin: &PluginId, row: RowKey<'_>) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    enabled.hash(&mut hasher);
    generation.hash(&mut hasher);
    plugin.as_str().hash(&mut hasher);
    row.hash(&mut hasher);
    hasher.finish()
}

/// Whether `question` is to be asked now, noting that it was when it is: one
/// asked under [`DECORATE_AGAIN_AFTER`] ago isn't.
fn due(asked: &mut std::collections::HashMap<u64, Instant>, question: u64, now: Instant) -> bool {
    match asked.entry(question) {
        std::collections::hash_map::Entry::Occupied(last)
            if now.duration_since(*last.get()) < DECORATE_AGAIN_AFTER =>
        {
            false
        }
        entry => {
            entry.insert_entry(now);
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(body: &str) -> DecorateRequest {
        DecorateRequest {
            room: "room-1".to_owned(),
            message: "message-1".to_owned(),
            author: "2".to_owned(),
            body: body.to_owned(),
            own: false,
            pinned: false,
            stickers: Vec::new(),
            ..Default::default()
        }
    }

    #[test]
    fn only_readers_receive_the_two_forms_of_message_text() {
        let mut message = row("hello @Sam");
        message.body_raw = "hello <@42>".into();
        let hidden = request_for(&message, false);
        assert!(hidden.body.is_empty() && hidden.body_raw.is_empty());
        assert_eq!(request_for(&message, true), message);
        assert_eq!(hidden.message, message.message);
        let plugin = PluginId::parse("com.example.badge").unwrap();
        let key = |row: &DecorateRequest, reads| question(1, 0, &plugin, RowKey::new(row, reads));
        let redacted = key(&message, false);
        let full = key(&message, true);
        message.body_raw = "hello <@43>".into();
        assert_ne!(key(&message, true), full);
        assert_eq!(key(&message, false), redacted);
        message.pinned = true;
        assert_ne!(key(&message, false), redacted);
    }

    /// A scroll reports the screen every 50 ms; a row that stayed on it is
    /// asked once, and again only after the window.
    #[test]
    fn a_row_that_stays_on_screen_is_asked_once_a_second() {
        let plugin = PluginId::parse("com.example.badge").unwrap();
        let mut asked = std::collections::HashMap::new();
        let start = Instant::now();
        let key = question(1, 0, &plugin, RowKey::new(&row("hi"), true));
        assert!(due(&mut asked, key, start), "the first time is asked");
        for step in 1..20 {
            let now = start + Duration::from_millis(50 * step);
            assert!(!due(&mut asked, key, now), "not again at {step}");
        }
        assert!(
            due(&mut asked, key, start + DECORATE_AGAIN_AFTER),
            "asked again once the window has passed"
        );
    }

    /// What changes the question asks it again at once.
    #[test]
    fn an_edit_an_update_or_another_plugin_is_a_new_question() {
        let plugin = PluginId::parse("com.example.badge").unwrap();
        let other = PluginId::parse("com.example.other").unwrap();
        let key = question(1, 0, &plugin, RowKey::new(&row("hi"), true));
        assert_ne!(
            key,
            question(1, 0, &plugin, RowKey::new(&row("hi, edited"), true))
        );
        assert_ne!(key, question(2, 0, &plugin, RowKey::new(&row("hi"), true)));
        assert_ne!(key, question(1, 0, &other, RowKey::new(&row("hi"), true)));
        // A plugin that said its decorations changed asks a new question.
        assert_ne!(key, question(1, 1, &plugin, RowKey::new(&row("hi"), true)));
        // Without messages.read the body isn't sent, so it isn't the question.
        assert_eq!(
            question(1, 0, &plugin, RowKey::new(&row("hi"), false)),
            question(1, 0, &plugin, RowKey::new(&row("hi, edited"), false))
        );
    }
}
