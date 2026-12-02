//! Bringing plugins over from another client, the way a browser imports
//! bookmarks: Vencord, Equicord, their desktop apps (Vesktop, Equibop) and
//! BetterDiscord keep which plugins are on, and each one's settings, in files
//! on this computer. This reads them, says which of them the marketplace has a
//! port of, and turns a client's saved settings into a port's.
//!
//! **Nothing here runs on its own.** Nothing looks at another client's folder
//! until the person asks ("Look for clients", or a folder they chose), every
//! read is read-only, nothing leaves the computer and nothing read is kept:
//! what [`look`] returns lives as long as the screen that asked for it.
//!
//! The formats, from the clients' own source:
//!
//! - Vencord: `DATA_DIR/settings/settings.json`, where `DATA_DIR` is the
//!   folder beside Discord's own (`app.getPath("userData")/../Vencord`,
//!   `src/main/utils/constants.ts`). Plugins are `plugins.<Name>`, an object
//!   with `enabled` and the plugin's settings by key, flat
//!   (`src/api/Settings.ts`).
//! - Equicord: the same file under `../Equicord` (its `constants.ts`).
//! - Vesktop and Equibop: Vencord's file in their own data folder,
//!   `userData/settings/settings.json` (`VENCORD_SETTINGS_FILE` in their
//!   `src/main/constants.ts`), `userData` being `vesktop` or `equibop`.
//! - BetterDiscord: `~/.config/BetterDiscord` on Linux (`XDG_CONFIG_HOME`
//!   first), the folder beside Discord's elsewhere
//!   (`src/electron/main/modules/betterdiscord.ts`). `plugins/*.plugin.js`
//!   are the plugins, named by the `@name` in their `/** */` header
//!   (`src/common/utils/jsdoc.ts`, `addonmanager.ts`: the id is the name, or
//!   the file's name); `data/<channel>/plugins.json` says which are on, by
//!   that id (`stores/json.ts`, `stores/config.ts`), one file per Discord
//!   release channel; `plugins/<Name>.config.json` is a plugin's own data,
//!   by the key it saved it under (`BdApi.Data.save(name, key, data)`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde_json::{Map, Value as Json};

/// Which kind of client a plugin's state comes from: what its names and its
/// settings are written for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Family {
    Vencord,
    Equicord,
    BetterDiscord,
}

impl Family {
    pub fn name(self) -> &'static str {
        match self {
            Family::Vencord => "Vencord",
            Family::Equicord => "Equicord",
            Family::BetterDiscord => "BetterDiscord",
        }
    }

    /// The family a catalog's `ported_from` `mod` names, or `None` for an
    /// original that isn't a client's plugin (a library, another app).
    pub fn of_mod(name: &str) -> Option<Family> {
        match key(name).as_str() {
            "vencord" => Some(Family::Vencord),
            "equicord" => Some(Family::Equicord),
            "betterdiscord" | "bd" => Some(Family::BetterDiscord),
            _ => None,
        }
    }
}

/// The folders and the system this is looking from. Built from the process's
/// environment by [`Env::current`], and by hand in tests, so no test reads a
/// real client's folder.
#[derive(Clone, Debug, Default)]
pub struct Env {
    pub home: Option<PathBuf>,
    /// `XDG_CONFIG_HOME`, when set.
    pub xdg_config: Option<PathBuf>,
    /// `%APPDATA%`, on Windows.
    pub appdata: Option<PathBuf>,
    pub os: Os,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Os {
    #[default]
    Linux,
    Windows,
    Mac,
}

impl Env {
    pub fn current() -> Env {
        let os = if cfg!(windows) {
            Os::Windows
        } else if cfg!(target_os = "macos") {
            Os::Mac
        } else {
            Os::Linux
        };
        let var = |name: &str| {
            std::env::var_os(name)
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        };
        Env {
            home: var(if os == Os::Windows {
                "USERPROFILE"
            } else {
                "HOME"
            })
            .or_else(|| var("HOME")),
            xdg_config: var("XDG_CONFIG_HOME"),
            appdata: var("APPDATA"),
            os,
        }
    }

    /// Where Electron apps keep their folders: `~/.config` (or
    /// `XDG_CONFIG_HOME`), `%APPDATA%`, `~/Library/Application Support`.
    fn config(&self) -> Option<PathBuf> {
        match self.os {
            Os::Linux => self
                .xdg_config
                .clone()
                .or_else(|| Some(self.home.as_ref()?.join(".config"))),
            Os::Windows => self
                .appdata
                .clone()
                .or_else(|| Some(self.home.as_ref()?.join("AppData").join("Roaming"))),
            Os::Mac => Some(self.home.as_ref()?.join("Library/Application Support")),
        }
    }
}

/// How a client lays its files out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// A folder holding `settings/settings.json`.
    Vencord,
    /// A folder holding `plugins/` and `data/`.
    BetterDiscord,
}

/// A folder a client keeps its plugins in, which may or may not exist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    /// What the person calls it: `Vesktop`, `Vencord (Flatpak)`.
    pub client: String,
    pub family: Family,
    pub layout: Layout,
    pub folder: PathBuf,
}

/// Every folder a client could keep its plugins in on this system, in the
/// order they're offered. Nothing is read: [`look`] checks them.
pub fn places(env: &Env) -> Vec<Place> {
    let mut out = Vec::new();
    let place = |client: &str, family, layout, folder: PathBuf| Place {
        client: client.to_owned(),
        family,
        layout,
        folder,
    };
    if let Some(config) = env.config() {
        out.push(place(
            "Vencord",
            Family::Vencord,
            Layout::Vencord,
            config.join("Vencord"),
        ));
        out.push(place(
            "Equicord",
            Family::Equicord,
            Layout::Vencord,
            config.join("Equicord"),
        ));
        out.push(place(
            "Vesktop",
            Family::Vencord,
            Layout::Vencord,
            config.join("vesktop"),
        ));
        out.push(place(
            "Equibop",
            Family::Equicord,
            Layout::Vencord,
            config.join("equibop"),
        ));
        out.push(place(
            "BetterDiscord",
            Family::BetterDiscord,
            Layout::BetterDiscord,
            config.join("BetterDiscord"),
        ));
    }
    // Flatpak keeps each app's config under its own folder.
    if env.os == Os::Linux
        && let Some(home) = &env.home
    {
        let apps = home.join(".var/app");
        let discord = apps.join("com.discordapp.Discord/config");
        out.push(place(
            "Vencord (Flatpak Discord)",
            Family::Vencord,
            Layout::Vencord,
            discord.join("Vencord"),
        ));
        out.push(place(
            "Equicord (Flatpak Discord)",
            Family::Equicord,
            Layout::Vencord,
            discord.join("Equicord"),
        ));
        out.push(place(
            "BetterDiscord (Flatpak Discord)",
            Family::BetterDiscord,
            Layout::BetterDiscord,
            discord.join("BetterDiscord"),
        ));
        out.push(place(
            "Vesktop (Flatpak)",
            Family::Vencord,
            Layout::Vencord,
            apps.join("dev.vencord.Vesktop/config/vesktop"),
        ));
    }
    out
}

/// One plugin as another client has it.
#[derive(Clone, Debug, PartialEq)]
pub struct Their {
    /// The name the client keys it by.
    pub name: String,
    /// On there.
    pub enabled: bool,
    /// Its saved settings, as that client wrote them: an object.
    pub settings: Json,
}

/// A client found, and its plugins.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub client: String,
    pub family: Family,
    pub folder: PathBuf,
    /// Its plugins, by name.
    pub plugins: Vec<Their>,
    /// Plugins the client keeps for itself (its APIs, its settings page),
    /// left out of `plugins`.
    pub internal: usize,
}

impl Found {
    pub fn enabled(&self) -> usize {
        self.plugins.iter().filter(|plugin| plugin.enabled).count()
    }
}

/// The largest settings file read, so a stray huge file can't hang the page.
const MOST_BYTES: u64 = 16 << 20;
/// How much of a BetterDiscord plugin is read for its header.
const HEADER_BYTES: usize = 16 << 10;

/// Looks in every [`places`] folder, and returns the clients found there with
/// their plugins. A folder with no client's files is left out; one whose files
/// can't be read is left out too, and said in the log.
pub fn look(env: &Env) -> Vec<Found> {
    let mut found: Vec<Found> = Vec::new();
    for place in places(env) {
        match read_place(&place) {
            Ok(Some(client)) => {
                // Two names for one folder (a symlink): once is enough.
                if !found
                    .iter()
                    .any(|other| same_file(&other.folder, &client.folder))
                {
                    found.push(client);
                }
            }
            Ok(None) => {}
            Err(error) => {
                tracing::info!(client = %place.client, %error, "a client's plugins couldn't be read")
            }
        }
    }
    found
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// Reads one place: `None` when no client's files are there.
pub fn read_place(place: &Place) -> Result<Option<Found>, String> {
    match place.layout {
        Layout::Vencord => {
            let file = place.folder.join("settings").join("settings.json");
            if !file.is_file() {
                return Ok(None);
            }
            let text = read_text(&file)?;
            let (plugins, internal) = read_vencord(&text)?;
            Ok(Some(Found {
                client: place.client.clone(),
                family: place.family,
                folder: place.folder.clone(),
                plugins,
                internal,
            }))
        }
        Layout::BetterDiscord => {
            if !place.folder.join("plugins").is_dir() {
                return Ok(None);
            }
            Ok(Some(Found {
                client: place.client.clone(),
                family: place.family,
                folder: place.folder.clone(),
                plugins: read_better_discord(&place.folder)?,
                internal: 0,
            }))
        }
    }
}

/// Reads a folder (or a `settings.json`) the person chose: a Vencord-like
/// data folder, its `settings` folder, the file itself, a BetterDiscord folder
/// or its `plugins` folder.
pub fn read_chosen(path: &Path) -> Result<Found, String> {
    let named = path.to_string_lossy().to_lowercase();
    let family_by_name = if named.contains("equi") {
        Family::Equicord
    } else {
        Family::Vencord
    };
    let client_name = |family: Family| {
        let folder = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        format!("{} ({folder})", family.name())
    };
    let vencord_file = if path.is_file() {
        Some(path.to_path_buf())
    } else {
        [
            path.join("settings").join("settings.json"),
            path.join("settings.json"),
        ]
        .into_iter()
        .find(|file| file.is_file() && looks_like_vencord(file))
    };
    if let Some(file) = vencord_file {
        let text = read_text(&file)?;
        let (plugins, internal) = read_vencord(&text)?;
        let folder = file
            .parent()
            .map(|settings| {
                if settings.file_name().is_some_and(|name| name == "settings") {
                    settings.parent().unwrap_or(settings).to_path_buf()
                } else {
                    settings.to_path_buf()
                }
            })
            .unwrap_or_else(|| path.to_path_buf());
        return Ok(Found {
            client: client_name(family_by_name),
            family: family_by_name,
            folder,
            plugins,
            internal,
        });
    }
    let bd = if path.join("plugins").is_dir() {
        Some(path.to_path_buf())
    } else if path.is_dir() && has_bd_plugins(path) {
        // Its plugins folder: the data folder is beside it.
        Some(path.parent().unwrap_or(path).to_path_buf())
    } else {
        None
    };
    if let Some(folder) = bd {
        return Ok(Found {
            client: client_name(Family::BetterDiscord),
            family: Family::BetterDiscord,
            plugins: read_better_discord(&folder)?,
            folder,
            internal: 0,
        });
    }
    Err("there are no Vencord, Equicord or BetterDiscord plugins in that folder".into())
}

fn looks_like_vencord(file: &Path) -> bool {
    read_text(file)
        .ok()
        .and_then(|text| serde_json::from_str::<Json>(&text).ok())
        .is_some_and(|json| json.get("plugins").is_some_and(Json::is_object))
}

fn has_bd_plugins(folder: &Path) -> bool {
    std::fs::read_dir(folder).is_ok_and(|entries| {
        entries
            .flatten()
            .any(|entry| entry.file_name().to_string_lossy().ends_with(".plugin.js"))
    })
}

fn read_text(file: &Path) -> Result<String, String> {
    let size = std::fs::metadata(file)
        .map_err(|error| format!("{}: {error}", file.display()))?
        .len();
    if size > MOST_BYTES {
        return Err(format!("{} is over 16 MB", file.display()));
    }
    std::fs::read_to_string(file).map_err(|error| format!("{}: {error}", file.display()))
}

/// Plugins Vencord and Equicord keep for themselves: required parts, their
/// own settings page and helpers, which no person turned on.
fn internal(name: &str) -> bool {
    const PARTS: [&str; 14] = [
        "Settings",
        "NoTrack",
        "CrashHandler",
        "SupportHelper",
        "WebContextMenus",
        "WebKeybinds",
        "WebScreenShareFixes",
        "DisableDeepLinks",
        "EquicordHelper",
        "EquicordSettings",
        "VencordToolbox",
        "EquicordToolbox",
        "VesktopSettings",
        "_core",
    ];
    name.ends_with("API") || name.ends_with("Api") || PARTS.contains(&name)
}

/// Vencord's (and Equicord's) `settings.json`: its plugins, and how many it
/// keeps for itself.
pub fn read_vencord(text: &str) -> Result<(Vec<Their>, usize), String> {
    let json: Json = serde_json::from_str(text)
        .map_err(|error| format!("its settings.json isn't JSON: {error}"))?;
    let Some(plugins) = json.get("plugins").and_then(Json::as_object) else {
        return Err("its settings.json has no plugins".into());
    };
    let mut out = Vec::with_capacity(plugins.len());
    let mut skipped = 0;
    for (name, saved) in plugins {
        if internal(name) {
            skipped += 1;
            continue;
        }
        let Some(saved) = saved.as_object() else {
            continue;
        };
        let enabled = saved
            .get("enabled")
            .and_then(Json::as_bool)
            .unwrap_or(false);
        let settings: Map<String, Json> = saved
            .iter()
            .filter(|(key, _)| key.as_str() != "enabled")
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        out.push(Their {
            name: name.clone(),
            enabled,
            settings: Json::Object(settings),
        });
    }
    out.sort_by_key(|plugin| plugin.name.to_lowercase());
    Ok((out, skipped))
}

/// A BetterDiscord plugin's `@name`, from its `/** */` header, as
/// BetterDiscord's `parseJsDoc` reads it: `None` without a header.
pub fn better_discord_name(text: &str) -> Option<String> {
    let first_line = text.lines().next()?;
    if !first_line.contains("/**") {
        return None;
    }
    let block = text.split_once("/**")?.1.split("*/").next()?;
    for line in block.lines() {
        let line = line.trim_start().trim_start_matches('*').trim_start();
        if let Some(rest) = line.strip_prefix("@name")
            && rest.starts_with([' ', '\t'])
        {
            let name = rest.trim();
            if !name.is_empty() {
                return Some(name.to_owned());
            }
        }
    }
    None
}

/// A BetterDiscord folder's plugins: each `plugins/*.plugin.js` by its
/// header's name, on when any release channel's `plugins.json` says so, with
/// its `<Name>.config.json` as its settings.
pub fn read_better_discord(folder: &Path) -> Result<Vec<Their>, String> {
    let plugins_folder = folder.join("plugins");
    let entries = std::fs::read_dir(&plugins_folder)
        .map_err(|error| format!("{}: {error}", plugins_folder.display()))?;
    // Which are on: every channel's file (stable, canary, ptb), any one
    // saying on.
    let mut on: BTreeSet<String> = BTreeSet::new();
    let mut known: BTreeSet<String> = BTreeSet::new();
    if let Ok(channels) = std::fs::read_dir(folder.join("data")) {
        for channel in channels.flatten() {
            let file = channel.path().join("plugins.json");
            let Ok(text) = read_text(&file) else {
                continue;
            };
            let Ok(Json::Object(state)) = serde_json::from_str::<Json>(&text) else {
                continue;
            };
            for (id, enabled) in state {
                known.insert(id.clone());
                if enabled.as_bool() == Some(true) {
                    on.insert(id);
                }
            }
        }
    }
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let file_name = entry.file_name().to_string_lossy().into_owned();
        let Some(stem) = file_name.strip_suffix(".plugin.js") else {
            continue;
        };
        let header = read_head(&entry.path());
        let name = header
            .as_deref()
            .and_then(better_discord_name)
            .unwrap_or_else(|| stem.to_owned());
        // BetterDiscord's id is the name, or the file's name without one.
        let id = if header.as_deref().and_then(better_discord_name).is_some() {
            name.clone()
        } else {
            file_name.clone()
        };
        let config = plugins_folder.join(format!("{name}.config.json"));
        let settings = read_text(&config)
            .ok()
            .and_then(|text| serde_json::from_str::<Json>(&text).ok())
            .filter(Json::is_object)
            .unwrap_or_else(|| Json::Object(Map::new()));
        let _ = &known;
        out.push(Their {
            enabled: on.contains(&id),
            name,
            settings,
        });
    }
    out.sort_by_key(|plugin| plugin.name.to_lowercase());
    Ok(out)
}

fn read_head(file: &Path) -> Option<String> {
    use std::io::Read;
    let mut bytes = Vec::with_capacity(HEADER_BYTES);
    std::fs::File::open(file)
        .ok()?
        .take(HEADER_BYTES as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// A name as matching compares it: lowercase letters and digits only, so
/// `Silent Typing`, `silent-typing` and `SilentTyping` are one name.
pub fn key(name: &str) -> String {
    name.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|character| character.to_ascii_lowercase())
        .collect()
}

/// What a port says about bringing it over: the names clients store it
/// under, and how a client's settings become its own (`import` in its
/// `port.json`, copied into its registry entry).
#[derive(Clone, Debug, Default)]
pub struct Spec {
    pub names: BTreeMap<Family, Vec<String>>,
    pub settings: BTreeMap<Family, Vec<(String, Rule)>>,
    /// The JSON it was read from, which is what two specs compare by.
    raw: String,
}

impl PartialEq for Spec {
    fn eq(&self, other: &Self) -> bool {
        self.raw == other.raw
    }
}

impl Eq for Spec {}

/// How one of their settings becomes one of ours.
#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    pub to: String,
    pub how: How,
}

#[derive(Clone, Debug, PartialEq)]
pub enum How {
    /// The value as it is.
    Same,
    /// Their value, as text, to ours; a value not listed is dropped.
    Map(BTreeMap<String, Json>),
    /// A number `0xRRGGBB`, or CSS text, to `#rrggbb`.
    Colour,
    /// An array, or text split on commas and new lines; each item a row of
    /// `field` when named.
    List {
        field: Option<String>,
        /// Put before each item: `discord:` makes a bare server id the id a
        /// server picker holds.
        prefix: String,
    },
    Not,
    Scale {
        factor: f64,
        add: f64,
    },
    /// Text holding a number, to the number.
    Number,
    /// An array to one text, joined `with`.
    Join {
        with: String,
    },
    /// An array of their rows to ours: each row's fields renamed by
    /// `fields` (theirs to ours), the rest left out.
    Rows {
        fields: BTreeMap<String, String>,
    },
    /// Text with parts swapped (`{{USER}}` to `{user}`), in the order given.
    Replace(Vec<(String, String)>),
}

impl Spec {
    /// Reads an `import` object. A rule this Yapfast doesn't know is left out
    /// rather than the whole map refused: a port's listing never fails on it.
    pub fn parse(json: &Json) -> Result<Spec, String> {
        let object = json.as_object().ok_or("`import` isn't an object")?;
        let mut spec = Spec {
            raw: json.to_string(),
            ..Spec::default()
        };
        if let Some(names) = object.get("names").and_then(Json::as_object) {
            for (family, list) in names {
                let Some(family) = Family::of_mod(family) else {
                    continue;
                };
                let names = match list {
                    Json::String(one) => vec![one.clone()],
                    Json::Array(many) => many
                        .iter()
                        .filter_map(|name| name.as_str().map(str::to_owned))
                        .collect(),
                    _ => continue,
                };
                spec.names.entry(family).or_default().extend(names);
            }
        }
        let Some(settings) = object.get("settings").and_then(Json::as_object) else {
            return Ok(spec);
        };
        let mut references: Vec<(Family, Family)> = Vec::new();
        for (family_name, map) in settings {
            let Some(family) = Family::of_mod(family_name) else {
                continue;
            };
            match map {
                Json::String(other) => {
                    if let Some(other) = Family::of_mod(other) {
                        references.push((family, other));
                    }
                }
                Json::Object(rules) => {
                    let parsed = rules
                        .iter()
                        .filter_map(|(theirs, rule)| Some((theirs.clone(), Rule::parse(rule)?)))
                        .collect();
                    spec.settings.insert(family, parsed);
                }
                _ => {}
            }
        }
        for (family, other) in references {
            if let Some(rules) = spec.settings.get(&other).cloned() {
                spec.settings.entry(family).or_insert(rules);
            }
        }
        Ok(spec)
    }

    /// The names a client of `family` may keep this plugin under.
    pub fn names_for(&self, family: Family) -> impl Iterator<Item = &str> {
        self.names
            .get(&family)
            .into_iter()
            .flatten()
            .map(String::as_str)
    }

    /// The rules for a client of `family`: its own, and Equicord falls back
    /// to Vencord's, whose plugins it carries with the same keys.
    pub fn rules_for(&self, family: Family) -> &[(String, Rule)] {
        let rules = self.settings.get(&family).or(match family {
            Family::Equicord => self.settings.get(&Family::Vencord),
            Family::Vencord => self.settings.get(&Family::Equicord),
            Family::BetterDiscord => None,
        });
        rules.map(Vec::as_slice).unwrap_or_default()
    }
}

impl Rule {
    fn parse(json: &Json) -> Option<Rule> {
        if let Some(to) = json.as_str() {
            return Some(Rule {
                to: to.to_owned(),
                how: How::Same,
            });
        }
        let object = json.as_object()?;
        let to = object.get("to")?.as_str()?.to_owned();
        let how = match object.get("how").and_then(Json::as_str).unwrap_or("same") {
            "same" => How::Same,
            "map" => How::Map(
                object
                    .get("map")?
                    .as_object()?
                    .iter()
                    .map(|(from, to)| (from.clone(), to.clone()))
                    .collect(),
            ),
            "colour" | "color" => How::Colour,
            "list" => How::List {
                field: object
                    .get("field")
                    .and_then(Json::as_str)
                    .map(str::to_owned),
                prefix: object
                    .get("prefix")
                    .and_then(Json::as_str)
                    .unwrap_or_default()
                    .to_owned(),
            },
            "not" => How::Not,
            "scale" => How::Scale {
                factor: object.get("factor").and_then(Json::as_f64).unwrap_or(1.0),
                add: object.get("add").and_then(Json::as_f64).unwrap_or(0.0),
            },
            "number" => How::Number,
            "rows" => How::Rows {
                fields: object
                    .get("fields")?
                    .as_object()?
                    .iter()
                    .filter_map(|(theirs, ours)| Some((theirs.clone(), ours.as_str()?.to_owned())))
                    .collect(),
            },
            "replace" => How::Replace(
                object
                    .get("replace")?
                    .as_object()?
                    .iter()
                    .filter_map(|(from, to)| Some((from.clone(), to.as_str()?.to_owned())))
                    .collect(),
            ),
            "join" => How::Join {
                with: object
                    .get("with")
                    .and_then(Json::as_str)
                    .unwrap_or(", ")
                    .to_owned(),
            },
            _ => return None,
        };
        Some(Rule { to, how })
    }

    /// Their value as ours, or `None` when it can't become one.
    pub fn apply(&self, value: &Json) -> Option<Json> {
        match &self.how {
            How::Same => (!value.is_null()).then(|| value.clone()),
            How::Map(map) => map.get(&text_of(value)?).cloned(),
            How::Colour => colour(value).map(Json::String),
            How::List { field, prefix } => {
                let items: Vec<Json> = match value {
                    Json::Array(items) => items.clone(),
                    Json::String(text) => text
                        .split([',', '\n'])
                        .map(str::trim)
                        .filter(|item| !item.is_empty())
                        .map(|item| Json::String(item.to_owned()))
                        .collect(),
                    _ => return None,
                };
                let items: Vec<Json> = if prefix.is_empty() {
                    items
                } else {
                    items
                        .iter()
                        .map(|item| Some(Json::String(format!("{prefix}{}", text_of(item)?))))
                        .collect::<Option<_>>()?
                };
                Some(Json::Array(match field {
                    Some(field) => items
                        .into_iter()
                        .map(|item| {
                            let mut row = Map::new();
                            row.insert(field.clone(), item);
                            Json::Object(row)
                        })
                        .collect(),
                    None => items,
                }))
            }
            How::Not => Some(Json::Bool(!value.as_bool()?)),
            How::Scale { factor, add } => {
                let number = value
                    .as_f64()
                    .or_else(|| value.as_str()?.trim().parse().ok())?;
                // 0.35 * 100 is 35.00000000000001: a setting's step wants 35.
                let scaled = ((number * factor + add) * 1e9).round() / 1e9;
                serde_json::Number::from_f64(scaled).map(Json::Number)
            }
            How::Number => match value {
                Json::Number(_) => Some(value.clone()),
                Json::String(text) => text
                    .trim()
                    .parse::<f64>()
                    .ok()
                    .and_then(serde_json::Number::from_f64)
                    .map(Json::Number),
                _ => None,
            },
            How::Rows { fields } => Some(Json::Array(
                value
                    .as_array()?
                    .iter()
                    .filter_map(|row| {
                        let row = row.as_object()?;
                        let ours: Map<String, Json> = fields
                            .iter()
                            .filter_map(|(theirs, ours)| {
                                Some((ours.clone(), row.get(theirs)?.clone()))
                            })
                            .collect();
                        (!ours.is_empty()).then_some(Json::Object(ours))
                    })
                    .collect(),
            )),
            How::Replace(swaps) => {
                let mut text = value.as_str()?.to_owned();
                for (from, to) in swaps {
                    text = text.replace(from.as_str(), to);
                }
                Some(Json::String(text))
            }
            How::Join { with } => {
                let parts: Option<Vec<String>> = value.as_array()?.iter().map(text_of).collect();
                Some(Json::String(parts?.join(with)))
            }
        }
    }
}

/// A plain value as text: a string as it is, a number or a switch written
/// out, which is how a `map` names their values.
fn text_of(value: &Json) -> Option<String> {
    match value {
        Json::String(text) => Some(text.clone()),
        Json::Number(number) => Some(match number.as_f64() {
            Some(float) if float.fract() == 0.0 && float.abs() < 1e15 => {
                format!("{}", float as i64)
            }
            _ => number.to_string(),
        }),
        Json::Bool(on) => Some(on.to_string()),
        _ => None,
    }
}

/// A colour as `#rrggbb` (or `#rrggbbaa`): from a number `0xRRGGBB`, or the
/// CSS forms clients save (`#rgb`, `#rrggbb`, `#rrggbbaa`, `rgb()`, `rgba()`).
pub fn colour(value: &Json) -> Option<String> {
    if let Some(number) = value.as_u64() {
        return (number <= 0xff_ffff).then(|| format!("#{number:06x}"));
    }
    let text = value.as_str()?.trim().to_ascii_lowercase();
    if let Some(hex) = text.strip_prefix('#') {
        if !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        return match hex.len() {
            3 => Some(format!(
                "#{}",
                hex.chars().flat_map(|c| [c, c]).collect::<String>()
            )),
            6 | 8 => Some(format!("#{hex}")),
            _ => None,
        };
    }
    let inner = text
        .strip_prefix("rgba(")
        .or_else(|| text.strip_prefix("rgb("))?
        .strip_suffix(')')?;
    let parts: Vec<&str> = inner
        .split([',', ' ', '/'])
        .filter(|part| !part.is_empty())
        .collect();
    if !(3..=4).contains(&parts.len()) {
        return None;
    }
    let mut out = String::from("#");
    for part in &parts[..3] {
        let channel: f64 = part.parse().ok()?;
        out.push_str(&format!("{:02x}", channel.clamp(0.0, 255.0).round() as u8));
    }
    if let Some(alpha) = parts.get(3) {
        let alpha: f64 = match alpha.strip_suffix('%') {
            Some(percent) => percent.parse::<f64>().ok()? / 100.0,
            None => alpha.parse().ok()?,
        };
        if alpha < 1.0 {
            out.push_str(&format!(
                "{:02x}",
                (alpha.clamp(0.0, 1.0) * 255.0).round() as u8
            ));
        }
    }
    Some(out)
}

/// What a client's settings for one plugin become.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Brought {
    /// Ours, by our key, still to be checked by the setting's own rules.
    pub values: BTreeMap<String, Json>,
    /// Their keys no rule names: not brought over.
    pub unknown: Vec<String>,
    /// Their keys a rule names whose value couldn't become ours.
    pub dropped: Vec<String>,
}

/// Turns their saved settings into ours by the rules for their family. Their
/// keys are flat for Vencord's family and dotted paths into the config for
/// BetterDiscord.
pub fn translate(spec: Option<&Spec>, family: Family, settings: &Json) -> Brought {
    let rules = spec.map(|spec| spec.rules_for(family)).unwrap_or_default();
    let mut brought = Brought::default();
    let mut leaves: Vec<(String, &Json)> = Vec::new();
    match family {
        Family::BetterDiscord => flatten("", settings, &mut leaves, 0),
        Family::Vencord | Family::Equicord => {
            if let Some(object) = settings.as_object() {
                leaves.extend(object.iter().map(|(key, value)| (key.clone(), value)));
            }
        }
    }
    let mut used: BTreeSet<String> = BTreeSet::new();
    for (theirs, rule) in rules {
        let Some(value) = lookup(settings, theirs, family) else {
            continue;
        };
        used.insert(theirs.clone());
        match rule.apply(value) {
            Some(ours) => {
                brought.values.insert(rule.to.clone(), ours);
            }
            None => brought.dropped.push(theirs.clone()),
        }
    }
    for (path, _) in leaves {
        let covered = used.iter().any(|rule| {
            path == *rule
                || path.starts_with(&format!("{rule}."))
                || rule.starts_with(&format!("{path}."))
        });
        if !covered {
            brought.unknown.push(path);
        }
    }
    brought
}

fn lookup<'a>(settings: &'a Json, key: &str, family: Family) -> Option<&'a Json> {
    let path = || {
        key.split('.')
            .try_fold(settings, |at, part| at.as_object()?.get(part))
    };
    match family {
        Family::BetterDiscord => path(),
        // Flat, as Vencord keeps a plugin's settings; a dotted key reaches
        // into a setting that holds an object.
        Family::Vencord | Family::Equicord => settings.as_object()?.get(key).or_else(path),
    }
}

/// A config's leaves as dotted paths, a few levels deep (an array is one
/// leaf).
fn flatten<'a>(prefix: &str, value: &'a Json, out: &mut Vec<(String, &'a Json)>, depth: usize) {
    match value.as_object() {
        Some(object) if depth < 4 => {
            for (key, inner) in object {
                let path = if prefix.is_empty() {
                    key.clone()
                } else {
                    format!("{prefix}.{key}")
                };
                flatten(&path, inner, out, depth + 1);
            }
        }
        _ if !prefix.is_empty() => out.push((prefix.to_owned(), value)),
        _ => {}
    }
}

/// One original a port names (`ported_from` in its entry).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Original {
    pub family: Option<Family>,
    pub name: String,
}

/// What a client's plugin is here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Match {
    /// A port in the marketplace, by its listing's index.
    Port(usize),
    /// Yapfast does it itself, by the built-in's index.
    BuiltIn(usize),
    /// Nothing yet.
    Missing,
}

/// A port as matching reads it.
pub struct Candidate<'a> {
    pub originals: &'a [Original],
    pub spec: Option<&'a Spec>,
    /// The port's own name, which a client may share.
    pub name: &'a str,
}

/// A built-in feature as matching reads it: the names its plugin has in each
/// client.
pub struct Native<'a> {
    pub names: &'a [(Family, &'a str)],
}

/// Which port or built-in feature `name` (a plugin of a `family` client) is.
/// A port naming it for this family comes first, then one naming it for any
/// family (Vencord's and Equicord's names count for each other), then a
/// built-in: where both exist the port is the whole of the plugin, and a
/// built-in usually a part. Last, a port whose own name is theirs.
pub fn find(name: &str, family: Family, ports: &[Candidate<'_>], natives: &[Native<'_>]) -> Match {
    let wanted = key(name);
    if wanted.is_empty() {
        return Match::Missing;
    }
    let near = |other: Family| {
        other == family
            || matches!(
                (family, other),
                (Family::Vencord, Family::Equicord) | (Family::Equicord, Family::Vencord)
            )
    };
    let names_of = |port: &Candidate<'_>, strict: bool| -> bool {
        let from_originals = port.originals.iter().any(|original| {
            let fits = match original.family {
                Some(of) => !strict || near(of),
                None => false,
            };
            fits && key(&original.name) == wanted
        });
        let from_spec = port.spec.is_some_and(|spec| {
            spec.names.iter().any(|(of, names)| {
                (!strict || near(*of)) && names.iter().any(|named| key(named) == wanted)
            })
        });
        from_originals || from_spec
    };
    if let Some(index) = ports.iter().position(|port| names_of(port, true)) {
        return Match::Port(index);
    }
    if let Some(index) = ports.iter().position(|port| names_of(port, false)) {
        return Match::Port(index);
    }
    if let Some(index) = natives
        .iter()
        .position(|native| native.names.iter().any(|(_, native)| key(native) == wanted))
    {
        return Match::BuiltIn(index);
    }
    // Last, the port's own name, when it is the original's.
    if let Some(index) = ports.iter().position(|port| key(port.name) == wanted) {
        return Match::Port(index);
    }
    Match::Missing
}

#[cfg(test)]
mod tests;
