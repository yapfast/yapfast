//! What the application asks of the plugins about the account's own
//! surfaces: the keybind actions Settings → Keybinds offers, and the sounds a
//! plugin plays in place of Yapfast's.

use super::*;

/// What an enabled plugin plays for one of Yapfast's sound events, and which
/// plugin it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplacedSound {
    pub plugin: PluginId,
    pub with: Replacement,
    /// A percentage of the event's loudness, as `audio.play`'s `volume`;
    /// none plays it as loud as the event's own.
    pub volume: Option<u8>,
}

/// What plays in place of an event's sound.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Replacement {
    /// A sound file: the plugin's, its asset, or one the person picked.
    File(Arc<[u8]>),
    /// Another of Yapfast's own sounds, by its event name (one of
    /// [`yapfast_plugin_api::account::SOUND_EVENTS`]); the event's own name
    /// plays it as it is, at the replacement's volume.
    Builtin(&'static str),
}

/// What one `sounds.replace` set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Replaced {
    with: Replacement,
    volume: Option<u8>,
}

/// A keybind action an enabled plugin offers, as the Keybinds page lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeybindAction {
    pub plugin: PluginId,
    /// The plugin's name, which the page shows before the label.
    pub name: String,
    pub action: String,
    pub label: String,
    /// The keys its manifest suggests, as [`yapfast_plugin_api::keys::parse`]
    /// names them; empty for none.
    pub default: Vec<&'static str>,
    /// Its keys work only in Yapfast's window (`scope: "window"`), and with
    /// `when_split` only while a room shows in split view.
    pub window: bool,
    pub when_split: bool,
}

impl Bridge {
    /// Every keybind action the enabled plugins with `keybinds` offer, in the
    /// registry's order and then the manifest's.
    pub fn keybind_actions(&self) -> Vec<KeybindAction> {
        self.shared.keybind_actions()
    }

    /// The enabled plugin that takes this click on a sidebar row instead of
    /// the room opening, if any: `ctrl`, `shift`, `alt`, `ctrl+shift` or
    /// `middle`.
    pub fn row_click_taker(&self, click: &str) -> Option<PluginId> {
        self.shared.row_click_taker(click)
    }

    /// The enabled plugin that takes rows dragged onto this drop zone
    /// (`row_drags`), if any: `beside`.
    pub fn row_drag_taker(&self, zone: &str) -> Option<PluginId> {
        self.shared.row_drag_taker(zone)
    }

    /// The sound an enabled plugin with `sounds.replace` plays for `event`
    /// (one of [`yapfast_plugin_api::account::SOUND_EVENTS`]), and which
    /// plugin it is: a file the person picked for it, else what the plugin
    /// asked for while it runs (`sounds.replace`), else its manifest's
    /// asset. The first in the registry's order wins, so which sound plays
    /// doesn't depend on which loaded first.
    pub fn sound_for(&self, event: &str) -> Option<ReplacedSound> {
        self.shared.sound_for(event)
    }

    /// The sound events a plugin's manifest replaces, each with whether the
    /// person picked a file of their own for it: what its page lists.
    pub fn replaced_sounds(&self, plugin: &PluginId) -> Vec<(String, bool)> {
        let events: Vec<String> = self
            .shared
            .registry()
            .entry(plugin)
            .filter(|entry| entry.manifest.permissions.allows(Capability::SoundsReplace))
            .map(|entry| entry.manifest.sounds.keys().cloned().collect())
            .unwrap_or_default();
        let folder = self.shared.picked_sounds(plugin);
        events
            .into_iter()
            .map(|event| {
                let picked = folder.join(&event).is_file();
                (event, picked)
            })
            .collect()
    }

    /// The person's own file for one of the events a plugin replaces, in place
    /// of the plugin's sound, or none to go back to the plugin's. Kept in the
    /// plugin's data folder, so uninstalling with its data takes it too.
    pub fn set_picked_sound(
        &self,
        plugin: &PluginId,
        event: &str,
        file: Option<Vec<u8>>,
    ) -> Result<(), String> {
        let mapped = self.shared.registry().entry(plugin).is_some_and(|entry| {
            entry.manifest.permissions.allows(Capability::SoundsReplace)
                && entry.manifest.sounds.contains_key(event)
        });
        if !mapped {
            return Err(format!("{plugin} doesn't replace the {event} sound"));
        }
        let path = self.shared.picked_sounds(plugin).join(event);
        let Some(bytes) = file else {
            let _ = std::fs::remove_file(&path);
            return Ok(());
        };
        if bytes.len() as u64 > PICKED_SOUND_BYTES {
            return Err(format!(
                "a sound is at most {} MiB",
                PICKED_SOUND_BYTES >> 20
            ));
        }
        if !yapfast_plugin_api::assets::AssetKind::sniff(&bytes).is_some_and(|kind| kind.is_sound())
        {
            return Err("that file isn't a WAV, Ogg or MP3 sound".to_owned());
        }
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
        }
        std::fs::write(&path, bytes).map_err(|error| error.to_string())
    }
}

/// The most a sound the person picks may hold: it is decoded whole to play.
const PICKED_SOUND_BYTES: u64 = 16 << 20;

impl Shared {
    /// Whether `plugin` declares `keybinds` and the keybind `action`.
    pub(super) fn declares_keybind(&self, plugin: &PluginId, action: &str) -> bool {
        self.registry().entry(plugin).is_some_and(|entry| {
            entry.manifest.permissions.allows(Capability::Keybinds)
                && entry
                    .manifest
                    .keybinds
                    .iter()
                    .any(|keybind| keybind.action == action)
        })
    }

    /// The enabled plugin that takes a click on a sidebar row (`row_clicks`),
    /// the first in the registry's order, so which one doesn't depend on
    /// which loaded first.
    pub(super) fn row_click_taker(&self, click: &str) -> Option<PluginId> {
        let registry = self.registry();
        registry
            .enabled_ids()
            .filter_map(|id| registry.entry(id))
            .find(|entry| {
                entry
                    .manifest
                    .permissions
                    .allows(Capability::ChannelsDecorate)
                    && entry.manifest.row_clicks.iter().any(|taken| taken == click)
            })
            .map(|entry| entry.manifest.id.clone())
    }

    /// The enabled plugin that takes rows dragged onto a drop zone
    /// (`row_drags`), the first in the registry's order.
    pub(super) fn row_drag_taker(&self, zone: &str) -> Option<PluginId> {
        let registry = self.registry();
        registry
            .enabled_ids()
            .filter_map(|id| registry.entry(id))
            .find(|entry| {
                entry
                    .manifest
                    .permissions
                    .allows(Capability::ChannelsDecorate)
                    && entry.manifest.row_drags.iter().any(|taken| taken == zone)
            })
            .map(|entry| entry.manifest.id.clone())
    }

    pub(super) fn keybind_actions(&self) -> Vec<KeybindAction> {
        let registry = self.registry();
        registry
            .enabled_ids()
            .filter_map(|id| registry.entry(id))
            .filter(|entry| entry.manifest.permissions.allows(Capability::Keybinds))
            .flat_map(|entry| {
                entry.manifest.keybinds.iter().map(|keybind| KeybindAction {
                    plugin: entry.manifest.id.clone(),
                    name: entry.manifest.name.clone(),
                    action: keybind.action.clone(),
                    label: keybind.label.trim().to_owned(),
                    default: keybind
                        .default
                        .as_deref()
                        .and_then(yapfast_plugin_api::keys::parse)
                        .unwrap_or_default(),
                    window: keybind.in_window(),
                    when_split: keybind.in_window() && keybind.when_split(),
                })
            })
            .collect()
    }

    /// Where the person's own picks for a plugin's sounds are kept.
    pub(super) fn picked_sounds(&self, plugin: &PluginId) -> std::path::PathBuf {
        self.store().data_dir(plugin).join("sounds")
    }

    pub(super) fn sound_for(&self, event: &str) -> Option<ReplacedSound> {
        let wanted: Vec<(PluginId, Option<String>)> = {
            let registry = self.registry();
            let runtime = self
                .runtime_sounds
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            registry
                .enabled_ids()
                .filter_map(|id| registry.entry(id))
                .filter(|entry| entry.manifest.permissions.allows(Capability::SoundsReplace))
                .filter_map(|entry| {
                    let asset = entry.manifest.sounds.get(event).cloned();
                    let replaced = runtime
                        .get(&entry.manifest.id)
                        .is_some_and(|events| events.contains_key(event));
                    (asset.is_some() || replaced).then(|| (entry.manifest.id.clone(), asset))
                })
                .collect()
        };
        wanted.into_iter().find_map(|(plugin, asset)| {
            let file = |bytes: Vec<u8>| ReplacedSound {
                plugin: plugin.clone(),
                with: Replacement::File(bytes.into()),
                volume: None,
            };
            // A file the person picked for this event comes first.
            if asset.is_some()
                && let Ok(bytes) = std::fs::read(self.picked_sounds(&plugin).join(event))
            {
                return Some(file(bytes));
            }
            // Then what the plugin asked for while it runs.
            if let Some(replaced) = self
                .runtime_sounds
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(&plugin)
                .and_then(|events| events.get(event))
            {
                return Some(ReplacedSound {
                    plugin: plugin.clone(),
                    with: replaced.with.clone(),
                    volume: replaced.volume,
                });
            }
            let asset = asset?;
            match self.asset(&plugin, &asset) {
                Ok((kind, bytes)) if kind.is_sound() => Some(file(bytes)),
                Ok(_) => None,
                Err(error) => {
                    tracing::debug!(%plugin, %asset, %error, "a replaced sound couldn't be read");
                    None
                }
            }
        })
    }

    /// `sounds.replace`: what `plugin` plays for one event from now on, while
    /// it runs. The bytes are checked to be a sound here, so a file that
    /// isn't one is refused to the plugin rather than failing as it plays.
    pub(super) fn replace_sound(
        &self,
        plugin: &PluginId,
        asked: yapfast_plugin_api::call::SoundsReplace,
    ) -> Result<(), String> {
        use yapfast_plugin_api::account::{SOUND_EVENTS, builtin_sound};
        use yapfast_plugin_api::call::PlaySound;
        let Some(event) = SOUND_EVENTS.iter().find(|event| **event == asked.event) else {
            return Err(format!(
                "`{}` isn't a sound Yapfast plays; it plays {}",
                asked.event,
                SOUND_EVENTS.join(", ")
            ));
        };
        if asked.volume.is_some_and(|volume| volume > 100) {
            return Err("a replaced sound's `volume` is 0 to 100".to_owned());
        }
        let with = match (asked.sound_base64, asked.asset, asked.body, asked.builtin) {
            (None, None, None, None) => Replacement::Builtin(event),
            (None, None, None, Some(name)) => Replacement::Builtin(
                builtin_sound(&name)
                    .ok_or_else(|| format!("`{name}` isn't one of the sounds Yapfast plays"))?,
            ),
            (Some(encoded), None, None, None) => {
                Replacement::File(super::helpers::brought(&encoded, MAX_PLAYED_SOUND_BYTES)?.into())
            }
            (None, Some(asset), None, None) => {
                let (kind, bytes) = self.asset(plugin, &asset)?;
                if !kind.is_sound() {
                    return Err(format!(
                        "the asset `{asset}` is {kind}, which isn't a sound"
                    ));
                }
                Replacement::File(bytes.into())
            }
            (None, None, Some(body), None) => Replacement::File(
                self.body_bytes(plugin, body, PlaySound::MAX_KEPT_BYTES)?
                    .into(),
            ),
            _ => {
                return Err(
                    "`sounds.replace` takes one of `sound_base64`, `asset`, `body` and `builtin`, \
                     or none for the event's own sound"
                        .to_owned(),
                );
            }
        };
        if let Replacement::File(bytes) = &with
            && !yapfast_plugin_api::assets::AssetKind::sniff(bytes)
                .is_some_and(|kind| kind.is_sound())
        {
            return Err("that file isn't a WAV, Ogg or MP3 sound".to_owned());
        }
        self.runtime_sounds
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(plugin.clone())
            .or_default()
            .insert(
                (*event).to_owned(),
                Replaced {
                    with,
                    volume: asked.volume,
                },
            );
        Ok(())
    }

    /// `sounds.clear`: `plugin`'s replacement for `event` undone, or every
    /// one of its replacements.
    pub(super) fn clear_sounds(&self, plugin: &PluginId, event: Option<&str>) {
        let mut runtime = self
            .runtime_sounds
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        match event {
            None => {
                runtime.remove(plugin);
            }
            Some(event) => {
                if let Some(events) = runtime.get_mut(plugin) {
                    events.remove(event);
                    if events.is_empty() {
                        runtime.remove(plugin);
                    }
                }
            }
        }
    }
}
