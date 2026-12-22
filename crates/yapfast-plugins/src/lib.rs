//! The plugin system's knowledge: what a manifest may say ([`ui`]), its own
//! settings ([`settings`]), the points it switches in Yapfast's behaviour
//! ([`tweaks`]), the marketplace and the store that hold what is installed
//! ([`marketplace`], [`store`], [`registry`]), what a plugin may do and reach
//! ([`permissions`], [`grants`], [`network`]), and what the Plugins page in
//! settings shows ([`page`]).
//!
//! This crate is the half of the plugin system that knows about plugins and
//! nothing about Yapfast. It never names the application's state, a message, a
//! window or a Discord route: the application hands it values and takes back
//! decisions, and the tap points — the send path, the event path and the menus
//! — live in `yapfast-core`, in `plugins`. Keeping that line is what makes this
//! crate readable on its own, so a type from the application appearing here is
//! the mistake to look for.
//!
//! [`bridge`] is the one part that talks to the helper process: it is here
//! because what crosses the pipe is a plugin's business, and it asks the
//! application for the two things it can't give itself — the threads its work
//! runs on ([`bridge::tasks::Spawn`]) and the application's state as the wire
//! carries it ([`bridge::world::World`]). See `docs/plugins/`.

pub mod bridge;
pub mod bring;
mod budget;
pub mod code_block;
pub mod devtools;
pub mod fetch;
pub mod files;
pub mod grants;
pub mod installing;
mod json_file;
pub mod listen;
pub mod marketplace;
pub mod media;
pub mod network;
pub mod oauth;
pub mod page;
pub mod permissions;
pub mod places;
pub mod powerful;
pub mod prefs;
pub mod rates;
pub mod registry;
pub mod safe_mode;
pub mod scopes;
pub mod settings;
pub mod slots;
pub mod socket;
pub mod spawn;
pub mod store;
pub mod transport;
pub mod tweaks;
pub mod ui;
pub mod uploads;
pub mod usage;
pub mod view;
pub mod web_picture;

use std::path::{Path, PathBuf};

use serde::Deserialize;

/// The plugin API version this Yapfast speaks; a manifest names it as `api`.
pub const API: u32 = yapfast_plugin_api::API_VERSION;

/// What a plugin's folder names its manifest.
pub const MANIFEST: &str = "yapfast-plugin.json";

/// The variable naming a folder of plugins to load as they are, one
/// subfolder each, for writing and trying a plugin.
pub const FOLDER_VARIABLE: &str = "YAPFAST_PLUGINS_DIR";

/// What the person did with something a plugin put in the interface, for
/// the plugin runtime to deliver to that plugin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Input {
    /// Chose the plugin's menu row `action`, in the menu of `target`: a
    /// person's, conversation's or server's id, as the menu names it.
    Menu {
        plugin: String,
        action: String,
        target: String,
        /// For an emoji's menu, the emoji the target names.
        emoji: Option<Box<yapfast_plugin_api::shapes::EmojiView>>,
    },
    /// Clicked or changed the widget `id` the plugin drew in `slot`, with
    /// its value: a toggle's `true` or `false`, a select's option, an
    /// input's text, a slider's number, a link's own value, and nothing for
    /// a button. `subject` is what the widget is drawn on: the message, for
    /// one under a message or on its hover bar; the open conversation, for
    /// the composer's; and nothing elsewhere.
    Widget {
        plugin: String,
        slot: slots::Slot,
        id: String,
        value: String,
        subject: String,
    },
    /// Closed the plugin's notice or toast, which leaves the interface:
    /// `toast` is which of its toasts (its `Tree::subject`), none for the
    /// whole slot.
    Dismissed {
        plugin: String,
        slot: slots::Slot,
        toast: Option<String>,
    },
    /// Pressed the keys bound to the plugin's keybind `action` in Settings →
    /// Keybinds. The keys themselves never reach a plugin.
    Keybind { plugin: String, action: String },
    /// Clicked a sprite of the plugin's overlay that it made clickable.
    OverlayClick { plugin: String, id: String },
    /// Clicked the plugin's own toast or OS notification that asked for a
    /// click ([`ui::Click`]): `notification` says which, and `room` is what
    /// the click opens.
    Clicked {
        plugin: String,
        notification: bool,
        id: String,
        room: Option<String>,
        /// The message in `room` the click jumps to.
        message: Option<String>,
        /// Which of the plugin's toasts was clicked (its `Tree::subject`),
        /// which goes; none for a notification, or a toast tree the plugin
        /// drew itself, whose whole slot goes.
        toast: Option<String>,
    },
    /// Clicked a channel or DM row of the sidebar in a way the plugin's
    /// manifest takes (`row_clicks`), in place of opening it.
    RowClick {
        plugin: String,
        room: String,
        click: String,
    },
    /// Dragged a channel, thread or DM row of the sidebar onto a drop zone
    /// the plugin's manifest takes (`row_drags`), and let go there.
    RowDrop {
        plugin: String,
        room: String,
        zone: String,
    },
    /// Clicked, closed, dragged or added a tab of the plugin's strip
    /// (`ui.set_tabs`), or a bookmark under it.
    Tab { plugin: String, act: TabAct },
    /// Clicked an entry of the plugin's column (`ui.set_column`).
    Column {
        plugin: String,
        kind: String,
        id: String,
    },
}

/// What the person did on a plugin's tab strip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TabAct {
    Select { id: String, bookmark: bool },
    Close { id: String },
    Reorder { id: String, to: usize },
    Add,
}

/// The parts of a plugin's manifest the interface reads. The file is strict
/// JSON; fields this struct doesn't name belong to the runtime and are
/// skipped here, but the `ui` section, its menu rows and each setting take
/// no field they don't know.
///
/// The sections the interface draws are the API crate's to define — `menus`,
/// `rail_items`, `header_buttons`, `ui` and `parts` — because one file is
/// read by two parsers: an install reads it with
/// [`yapfast_plugin_api::PluginManifest`], which is what a plugin is once the
/// store holds it, and a folder is read with this. The shape of those sections
/// lives there (`wire` turns it into what [`ui`] draws), so a field added to
/// one and not the other stops the build instead of letting the two disagree
/// about what a plugin may say.
#[derive(Clone, Debug, Deserialize)]
pub struct Manifest {
    pub api: u32,
    /// Reverse-DNS, stable forever, as `com.example.word-filter`.
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub version: String,
    /// The module, if the plugin runs code; a plugin without one only changes
    /// what its manifest names.
    #[serde(default)]
    pub script: Option<String>,
    #[serde(default)]
    pub permissions: Permissions,
    /// Rows the plugin adds to menus.
    #[serde(default, deserialize_with = "wire::menus")]
    pub menus: Vec<ui::MenuItem>,
    /// Buttons it adds to the bottom of the server rail, from its manifest, so
    /// they show without it running.
    #[serde(default, deserialize_with = "wire::buttons")]
    pub rail_items: Vec<ui::Button>,
    /// Buttons it adds to a conversation's header, the same way.
    #[serde(default, deserialize_with = "wire::buttons")]
    pub header_buttons: Vec<ui::Button>,
    /// Changes to Yapfast's own interface.
    #[serde(default, deserialize_with = "wire::ui_section")]
    pub ui: Option<ui::Ui>,
    /// The names it gives what it draws in its slots.
    #[serde(default)]
    pub parts: Vec<yapfast_plugin_api::manifest::PartDecl>,
    /// The plugin's own settings, checked as the manifest is read: one that
    /// can't be used refuses the manifest.
    #[serde(default)]
    pub settings: std::sync::Arc<settings::Schema>,
    /// Setting points it sets, by name; see `crate::tweaks`.
    #[serde(default)]
    pub tweaks: serde_json::Map<String, serde_json::Value>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Permissions {
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub network: Vec<String>,
}

impl Manifest {
    /// Whether a menu row of its own, or a change to one of Yapfast's,
    /// follows one of its settings: then a change to its settings builds the
    /// window's plugin changes again.
    pub fn menus_follow_settings(&self) -> bool {
        self.menus.iter().any(|row| row.when.setting.is_some())
            || self
                .ui
                .as_ref()
                .is_some_and(|ui| ui.menu.iter().any(|row| row.when.setting.is_some()))
    }

    /// Leaves out the menu rows whose setting test fails against `values`,
    /// the plugin's settings as `settings.get` reads them.
    pub fn keep_menus_for(&mut self, values: &serde_json::Value) {
        self.menus.retain(|row| row.when.setting_holds(values));
        if let Some(ui) = &mut self.ui {
            ui.menu.retain(|row| row.when.setting_holds(values));
        }
    }

    /// A manifest from its file's text, refused with the reason when it
    /// isn't one this Yapfast can use.
    pub fn parse(text: &str) -> Result<Self, String> {
        let manifest: Self = serde_json::from_str(text).map_err(|error| error.to_string())?;
        if manifest.api == 1 {
            return Err(yapfast_plugin_api::manifest::OLD_API.into());
        }
        if manifest.api != API {
            return Err(format!(
                "it needs plugin API {}, and this Yapfast has {API}",
                manifest.api
            ));
        }
        let id_ok = manifest.id.len() <= 128
            && manifest.id.contains('.')
            && manifest.id.split('.').all(|part| {
                !part.is_empty()
                    && part.bytes().all(|byte| {
                        byte.is_ascii_lowercase()
                            || byte.is_ascii_digit()
                            || byte == b'-'
                            || byte == b'_'
                    })
            });
        if !id_ok {
            return Err(format!(
                "its id, {:?}, isn't reverse-DNS such as com.example.name",
                manifest.id
            ));
        }
        if manifest.name.trim().is_empty() || manifest.name.chars().count() > ui::LABEL_CHARS {
            return Err(format!(
                "its name must have 1 to {} characters",
                ui::LABEL_CHARS
            ));
        }
        yapfast_plugin_api::manifest::check_parts(&manifest.parts)
            .map_err(|error| error.to_string())?;
        Ok(manifest)
    }

    pub fn has(&self, capability: &str) -> bool {
        self.permissions
            .capabilities
            .iter()
            .any(|declared| declared == capability)
    }
}

/// The manifest's drawn sections, read as the API crate writes them and taken
/// as [`ui`] draws them.
///
/// Written out field by field rather than made the same type, because the two
/// sides want different things from them: the file's shape is the contract with
/// a plugin's author, and the interface's is what a menu builder can hold. It is
/// a few lines of `From` for a manifest read once per load, and it buys the one
/// property that matters — a field added to either side, or a target, a
/// condition or a button given a new name, stops this compiling.
mod wire {
    use serde::Deserialize;

    use yapfast_plugin_api::manifest::{
        ButtonDecl, MenuDecl, MenuTarget, NetworkName, UiDecl, UiRow, WhenClause,
    };

    use super::ui;

    /// `menus` as the file writes them.
    pub(super) fn menus<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<ui::MenuItem>, D::Error> {
        let rows: Vec<MenuDecl> = Deserialize::deserialize(deserializer)?;
        Ok(rows.into_iter().map(ui::MenuItem::from).collect())
    }

    /// `rail_items` and `header_buttons`, which are one shape.
    pub(super) fn buttons<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<ui::Button>, D::Error> {
        let items: Vec<ButtonDecl> = Deserialize::deserialize(deserializer)?;
        Ok(items.into_iter().map(ui::Button::from).collect())
    }

    /// The `ui` section, which a manifest may leave out.
    pub(super) fn ui_section<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<ui::Ui>, D::Error> {
        let section: Option<UiDecl> = Deserialize::deserialize(deserializer)?;
        Ok(section.map(ui::Ui::from))
    }

    impl From<MenuDecl> for ui::MenuItem {
        fn from(item: MenuDecl) -> Self {
            ui::MenuItem {
                target: ui::Target::from(item.target),
                label: item.label,
                icon: item.icon,
                action: item.action,
                when: item.when.map(ui::When::from).unwrap_or_default(),
            }
        }
    }

    impl From<ButtonDecl> for ui::Button {
        fn from(item: ButtonDecl) -> Self {
            ui::Button {
                label: item.label,
                action: item.action,
                icon: item.icon,
            }
        }
    }

    impl From<UiDecl> for ui::Ui {
        fn from(section: UiDecl) -> Self {
            ui::Ui {
                menu: section.menu.into_iter().map(ui::RowEdit::from).collect(),
                parts: ui::Parts {
                    hide: section.parts.hide,
                    replace: section.parts.replace,
                },
                colors: section.colors,
                sizes: section.sizes,
            }
        }
    }

    impl From<UiRow> for ui::RowEdit {
        fn from(item: UiRow) -> Self {
            ui::RowEdit {
                target: ui::Target::from(item.target),
                row: item.row,
                hide: item.hide,
                label: item.label,
                before: item.before,
                after: item.after,
                when: item.when.map(ui::When::from).unwrap_or_default(),
            }
        }
    }

    impl From<WhenClause> for ui::When {
        fn from(clause: WhenClause) -> Self {
            ui::When {
                network: clause.network.map(|network| match network {
                    NetworkName::Discord => ui::NetworkName::Discord,
                    NetworkName::Matrix => ui::NetworkName::Matrix,
                }),
                own: clause.own,
                permission: clause.permission,
                dm: clause.dm,
                has_attachment: clause.has_attachment,
                has_embeds: clause.has_embeds,
                voice: clause.voice,
                is_bot: clause.is_bot,
                role: clause.role,
                setting: clause.setting.map(Box::new),
            }
        }
    }

    impl From<MenuTarget> for ui::Target {
        fn from(target: MenuTarget) -> Self {
            match target {
                MenuTarget::Message => ui::Target::Message,
                MenuTarget::User => ui::Target::User,
                MenuTarget::UserProfile => ui::Target::UserProfile,
                MenuTarget::Channel => ui::Target::Channel,
                MenuTarget::Thread => ui::Target::Thread,
                MenuTarget::GroupDm => ui::Target::GroupDm,
                MenuTarget::Dm => ui::Target::Dm,
                MenuTarget::Server => ui::Target::Server,
                MenuTarget::ServerHeader => ui::Target::ServerHeader,
                MenuTarget::Role => ui::Target::Role,
                MenuTarget::Emoji => ui::Target::Emoji,
                MenuTarget::Sticker => ui::Target::Sticker,
                MenuTarget::Image => ui::Target::Image,
                MenuTarget::Stream => ui::Target::Stream,
                MenuTarget::Game => ui::Target::Game,
                MenuTarget::ForumTag => ui::Target::ForumTag,
                MenuTarget::Composer => ui::Target::Composer,
                MenuTarget::Attach => ui::Target::Attach,
                MenuTarget::Folder => ui::Target::Folder,
                MenuTarget::Category => ui::Target::Category,
                MenuTarget::VoiceMessage => ui::Target::VoiceMessage,
                MenuTarget::Tab => ui::Target::Tab,
            }
        }
    }
}

/// A plugin found on disk, with its manifest read.
#[derive(Clone, Debug)]
pub struct Found {
    pub folder: PathBuf,
    pub manifest: Manifest,
}

/// The plugins in a folder: each subfolder holding a manifest, in the order
/// of their names, which is the order their changes win in. A folder whose
/// manifest can't be used is skipped and logged, as is a second plugin with
/// an id already found.
pub fn load_folder(folder: &Path) -> Vec<Found> {
    let mut folders: Vec<PathBuf> = match std::fs::read_dir(folder) {
        Ok(entries) => entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.join(MANIFEST).is_file())
            .collect(),
        Err(error) => {
            tracing::warn!(folder = %folder.display(), %error, "could not read the plugins folder");
            return Vec::new();
        }
    };
    folders.sort();
    let mut found: Vec<Found> = Vec::new();
    for folder in folders {
        let path = folder.join(MANIFEST);
        let read = std::fs::read_to_string(&path).map_err(|error| error.to_string());
        match read.and_then(|text| Manifest::parse(&text)) {
            Ok(manifest) if found.iter().any(|other| other.manifest.id == manifest.id) => {
                tracing::warn!(plugin = %manifest.id, folder = %folder.display(), "skipped a second plugin with this id");
            }
            Ok(manifest) => found.push(Found { folder, manifest }),
            Err(reason) => {
                tracing::warn!(manifest = %path.display(), reason, "skipped a plugin");
            }
        }
    }
    found
}

/// What a plugin's folder shows as it loads, from its `slots.json`: an
/// object from a slot's id to a widget tree, or from `message:` and a
/// message's id to what the plugin draws under that message. A stand-in for
/// the runtime's `ui.set_slot` and decorate replies while there is none,
/// for trying the widgets; a file that can't be used is logged and shows
/// nothing.
pub fn preview(found: &Found) -> Vec<slots::Output> {
    let path = found.folder.join("slots.json");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    let trees: std::collections::BTreeMap<String, serde_json::Value> =
        match serde_json::from_str(&text) {
            Ok(trees) => trees,
            Err(error) => {
                tracing::warn!(path = %path.display(), %error, "skipped a plugin's slots");
                return Vec::new();
            }
        };
    let plugin = &found.manifest.id;
    trees
        .into_iter()
        .filter_map(|(key, tree)| {
            // Checked as its slot checks what a running plugin draws there.
            let limits = slots::Slot::from_id(&key).map_or(ui::Limits::SMALL, slots::Slot::limits);
            let tree = serde_json::from_value::<ui::Tree>(tree)
                .map_err(|error| error.to_string())
                .and_then(|tree| tree.checked_within(limits));
            // Each tree is the part the manifest names first for its slot.
            let named = |mut tree: ui::Tree, slot| {
                tree.part =
                    ui::part_id(plugin, &found.manifest.parts, slot, None).unwrap_or_default();
                tree
            };
            let output = tree.and_then(|tree| match key.strip_prefix("message:") {
                Some(message) => Ok(slots::Output::Decorate {
                    hide: slots::Hidden::default(),
                    inline: slots::Inline::default(),
                    plugin: plugin.clone(),
                    message: message.to_owned(),
                    tree: Some(named(tree, slots::Slot::Message)),
                }),
                None => match slots::Slot::from_id(&key) {
                    Some(slot) if slot != slots::Slot::Message => Ok(slots::Output::SetSlot {
                        plugin: plugin.clone(),
                        slot,
                        tree: named(tree, slot),
                    }),
                    _ => Err(format!("there's no slot {key:?}")),
                },
            });
            output
                .inspect_err(|reason| {
                    tracing::warn!(path = %path.display(), reason, "skipped a plugin's slot");
                })
                .ok()
        })
        .collect()
}

/// The plugins in the folder [`FOLDER_VARIABLE`] names: none when it names
/// none, or when `safe`.
///
/// `safe` is the application's, not this crate's: started with `--no-plugins`,
/// the way back from an interface a plugin made unusable, no plugin's `ui`
/// section applies, and which plugins are enabled stays.
pub fn load_from_environment(safe: bool) -> Vec<Found> {
    if safe {
        return Vec::new();
    }
    match std::env::var_os(FOLDER_VARIABLE) {
        Some(folder) if !folder.is_empty() => load_folder(Path::new(&folder)),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_manifest_is_strict_json_with_the_api_this_yapfast_speaks() {
        let good = r#"{ "api": 2, "id": "com.example.quiet", "name": "Quiet", "activation": {} }"#;
        let manifest = Manifest::parse(good).unwrap();
        assert_eq!(manifest.name, "Quiet");
        assert!(manifest.ui.is_none());
        // Comments and trailing commas are refused, as JSON refuses them.
        assert!(Manifest::parse(r#"{ "api": 2, "id": "a.b", "name": "x", }"#).is_err());
        assert!(Manifest::parse("{ // no\n \"api\": 2 }").is_err());
        assert!(
            Manifest::parse(r#"{ "api": 3, "id": "a.b", "name": "x" }"#)
                .unwrap_err()
                .contains("API 3")
        );
        assert!(Manifest::parse(r#"{ "api": 2, "id": "Quiet", "name": "x" }"#).is_err());
        assert!(Manifest::parse(r#"{ "api": 2, "id": "a.b", "name": " " }"#).is_err());
    }

    #[test]
    fn the_example_plugins_apply_whole() {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testing/plugins");
        let found = load_folder(&folder);
        assert!(!found.is_empty());
        let mut previews = 0;
        for plugin in found {
            let checked = ui::check(&plugin.manifest);
            assert!(checked.refused.is_empty(), "{:?}", checked.refused);
            let slots = plugin.folder.join("slots.json");
            if slots.exists() {
                let keys = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(
                    &std::fs::read_to_string(slots).unwrap(),
                )
                .unwrap()
                .len();
                assert_eq!(preview(&plugin).len(), keys, "every slot shows");
                previews += keys;
            }
        }
        assert!(previews > 0);
    }

    #[test]
    fn a_folder_loads_each_plugin_once_in_name_order() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../.local/test-plugins-folder");
        let _ = std::fs::remove_dir_all(&root);
        let write = |folder: &str, text: &str| {
            std::fs::create_dir_all(root.join(folder)).unwrap();
            std::fs::write(root.join(folder).join(MANIFEST), text).unwrap();
        };
        write("b", r#"{ "api": 2, "id": "com.example.b", "name": "B" }"#);
        write("a", r#"{ "api": 2, "id": "com.example.a", "name": "A" }"#);
        write(
            "c",
            r#"{ "api": 2, "id": "com.example.a", "name": "Again" }"#,
        );
        write("d", "not json");
        let found = load_folder(&root);
        let names: Vec<_> = found
            .iter()
            .map(|found| found.manifest.name.as_str())
            .collect();
        assert_eq!(names, ["A", "B"]);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
