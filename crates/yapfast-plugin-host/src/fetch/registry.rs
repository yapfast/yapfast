//! The marketplace's registry, as a repository's CI and the helper read it.
//!
//! `docs/plugins/marketplace.md`: a registry is a git repository holding one entry file per
//! plugin, its icons, and an index built by CI. Nothing about it is served:
//! browsing fetches the repository and reads files.
//!
//! ```text
//! yapfast-plugins/
//!   plugins/com.example.word-filter.json   kind, repo, path, rev, sha256, category, tags
//!   icons/com.example.word-filter.webp     128×128, ≤ 24 KiB
//!   index.json                             built by CI
//! ```
//!
//! Two subcommands use this module:
//!
//! * `catalog <URL>` reads a registry for the app to browse: the index, every
//!   entry it lists, and every icon, which it writes to a temporary directory
//!   for the parent to copy and delete. It checks nothing beyond what it must
//!   to know which files to read, because the app refuses a broken entry on
//!   its own and the rest of the catalog still lists.
//! * `verify-entry <FILE>` is what a registry's CI runs on a pull request, and
//!   what a maintainer runs before reading the source: it checks the entry's
//!   schema, its license and source link, fetches the commit it pins, hashes
//!   the module and compares, validates the manifest, refuses a bare `*` host,
//!   and measures the icon. Without it, *Reviewed* would mean nothing.
//!
//! Shared file and license rules live in `yapfast_plugin_api::marketplace`.
//! The verifier also checks the fetched repository against the listing.

use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use yapfast_plugin_api::capability::HostPattern;
use yapfast_plugin_api::manifest::PluginManifest;
use yapfast_plugin_api::{API_VERSION, PluginId};

use super::git::{Cap, Snapshot};
use super::{Fetched, MANIFEST_CAP, MANIFEST_FILE, Report, Scratch};

use yapfast_plugin_api::marketplace::{
    ENTRIES as ENTRY_DIR, ICON_BYTES, ICON_SIDE, ICONS as ICON_DIR, INDEX as INDEX_FILE, id_of,
    inside, is_hex, osi_approved, webp_size,
};

/// What a theme is: this one file and what it names. A theme's entry pins its
/// hash where a plugin's pins its module's.
pub const THEME_FILE: &str = "theme.json";

/// An index and an entry are metadata: kilobytes, like a manifest.
const INDEX_CAP: Cap = Cap {
    bytes: 1 << 20,
    label: "a registry index is at most 1 MiB",
};
const ENTRY_CAP: Cap = Cap {
    bytes: 1 << 20,
    label: "a registry entry is at most 1 MiB",
};
/// An icon is measured at the size the app draws it, and no larger.
const ICON_CAP: Cap = Cap {
    bytes: ICON_BYTES as u64,
    label: "a registry icon is at most 24 KiB",
};

/// What `index.json` holds.
#[derive(Debug, Deserialize)]
pub struct Index {
    pub api: u32,
    /// The plugin ids this registry lists, in the order the tab shows them.
    pub plugins: Vec<String>,
    /// What it took down, and whether running it is what it was taken down
    /// for.
    #[serde(default)]
    pub delisted: Vec<Delisted>,
}

#[derive(Debug, Deserialize)]
pub struct Delisted {
    pub id: String,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub security: bool,
}

/// What an entry lists. No `kind` is a plugin: registries listed nothing else
/// before themes, and their entries still read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Plugin,
    /// A `theme.json` package: no module, and so no permissions.
    Theme,
}

/// One entry, as `plugins/<id>.json` writes it.
#[derive(Debug, Deserialize)]
pub struct Entry {
    #[serde(default)]
    pub kind: Kind,
    #[serde(default)]
    pub api: Option<u64>,
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub authors: Vec<String>,
    pub repo: String,
    #[serde(default)]
    pub path: String,
    pub rev: String,
    pub sha256: String,
    /// What the row is filed under and searched by. The checker has no rule
    /// about either: a listing may be filed under a new category.
    #[serde(default)]
    #[allow(dead_code, reason = "part of the listing checked by the client")]
    pub category: String,
    #[serde(default)]
    #[allow(dead_code, reason = "part of the listing checked by the client")]
    pub tags: Vec<String>,
    pub source: String,
    pub license: String,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub permissions: Permissions,
}

#[derive(Debug, Default, Deserialize)]
pub struct Permissions {
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub network: Vec<String>,
}

impl Entry {
    /// Reads one entry file and checks everything CI can check without
    /// fetching the plugin: its schema, its pin, its license, the source link
    /// a maintainer reads, the hosts it may reach, and which icon file is
    /// its own.
    /// Reads an entry strictly: an https:// repository and nothing else.
    ///
    /// The application's install check reads entries with its own type; this
    /// one is what the registry's own tests hold the rule to, and what
    /// [`Entry::parse_verifying`] relaxes for the one local case.
    #[cfg(test)]
    pub fn parse(text: &str, file: &str) -> anyhow::Result<Entry> {
        Self::read(text, file, false)
    }

    /// Reads an entry that is being verified on this machine, where the
    /// repository it pins may be one that isn't fetched yet.
    ///
    /// The difference is `file://`, and only that: `verify-entry` runs on a
    /// checkout — a registry's CI, or a person reviewing a pull request — and
    /// there the entry has to be checked against the repository beside it. A
    /// registry the application installs from never gets this, so a published
    /// entry still cannot name a path on someone's disk.
    pub fn parse_verifying(text: &str, file: &str) -> anyhow::Result<Entry> {
        Self::read(text, file, true)
    }

    fn read(text: &str, file: &str, local_ok: bool) -> anyhow::Result<Entry> {
        let entry: Entry = serde_json::from_str(text)
            .with_context(|| format!("`{file}` isn't an entry Yapfast reads"))?;
        entry.check(file, local_ok)?;
        Ok(entry)
    }

    fn check(&self, file: &str, local_ok: bool) -> anyhow::Result<()> {
        match self.api {
            Some(api) if api == u64::from(API_VERSION) => {}
            Some(api) => {
                bail!("`{file}` is for plugin API {api}, and this Yapfast speaks API {API_VERSION}")
            }
            None => bail!("`{file}` doesn't name its plugin API"),
        }
        if PluginId::parse(&self.id).is_err() {
            bail!("`{}` isn't a plugin id", self.id);
        }
        if id_of(file) != Some(self.id.as_str()) {
            bail!(
                "`{file}` holds the entry for `{}`, and its file name says another plugin",
                self.id
            );
        }
        if self.name.trim().is_empty() || self.version.trim().is_empty() {
            bail!("`{file}` has no name or no version");
        }
        let local =
            local_ok && self.repo.starts_with("file://") && self.repo.len() > "file://".len();
        if !fetchable(&self.repo) && !local {
            bail!(
                "`{}` isn't a repository Yapfast may fetch; use the https:// address",
                self.repo
            );
        }
        if !self.path.is_empty() && !inside(&self.path) {
            bail!(
                "`{}` isn't a folder inside the repository; it can't be absolute or climb out",
                self.path
            );
        }
        if !is_hex(&self.rev, 40) {
            bail!(
                "`{}` isn't a commit: an entry pins the full 40-character commit, not a branch",
                self.rev
            );
        }
        if !is_hex(&self.sha256, 64) {
            bail!(
                "`{}` isn't the SHA-256 of the {} the entry pins",
                self.sha256,
                match self.kind {
                    Kind::Plugin => "module",
                    Kind::Theme => THEME_FILE,
                }
            );
        }
        if !osi_approved(&self.license) {
            bail!(
                "`{}` isn't an OSI-approved license, and a listed plugin needs one",
                self.license
            );
        }
        // Review read the code at `source`: if it isn't the repository the
        // plugin installs from, review read something else.
        if !names(&self.source, &self.repo) {
            bail!(
                "its `source` is `{}`, and `repo` is `{}`: a listed plugin's source is the code \
                 review read, so it is that repository",
                self.source,
                self.repo
            );
        }
        for host in &self.permissions.network {
            if HostPattern::parse(host).is_err() {
                bail!(
                    "`{host}` isn't a host a plugin may reach; a bare `*` is refused, and a \
                     wildcard is written `*.example.com`"
                );
            }
        }
        if self.kind == Kind::Theme
            && !(self.permissions.capabilities.is_empty() && self.permissions.network.is_empty())
        {
            bail!(
                "`{file}` is a theme and asks for permissions, and a theme has no code to use them"
            );
        }
        if let Some(icon) = &self.icon
            && icon != &format!("{ICON_DIR}/{}.webp", self.id)
        {
            bail!(
                "its icon is `{icon}`, and the registry holds its own: `{ICON_DIR}/{}.webp`",
                self.id
            );
        }
        Ok(())
    }
}

/// A registry, read for browsing.
pub struct Catalog {
    pub index: String,
    /// Each entry file, by its path in the registry, as text.
    pub entries: Vec<(String, String)>,
    /// Each icon, by its path in the registry, and where it was written for
    /// the parent to copy.
    pub icons: Vec<(String, String, u64)>,
}

/// Reads a registry's index, its entries, and its icons.
pub fn catalog(snapshot: &Snapshot, out: &Scratch) -> anyhow::Result<Catalog> {
    let index = snapshot
        .file(Path::new(INDEX_FILE), INDEX_CAP)?
        .with_context(|| format!("this repository has no `{INDEX_FILE}` at its root"))?;
    let index =
        String::from_utf8(index).map_err(|_| anyhow::anyhow!("`{INDEX_FILE}` isn't UTF-8 text"))?;
    let listed: Index = serde_json::from_str(&index)
        .with_context(|| format!("`{INDEX_FILE}` isn't an index Yapfast reads"))?;
    if listed.api != API_VERSION {
        bail!(
            "`{INDEX_FILE}` is for plugin API {}, and this Yapfast speaks {API_VERSION}",
            listed.api
        );
    }
    // What was taken down is checked here too: a person who has one of these
    // is told why, so an id that isn't one, or a security delisting with no
    // reason, is a registry bug found before anyone is told.
    for entry in &listed.delisted {
        if PluginId::parse(&entry.id).is_err() {
            bail!(
                "`{INDEX_FILE}` delists `{}`, which isn't a plugin id",
                entry.id
            );
        }
        if listed.plugins.contains(&entry.id) {
            bail!("`{INDEX_FILE}` both lists and delists `{}`", entry.id);
        }
        if entry.security && entry.reason.trim().is_empty() {
            bail!(
                "`{INDEX_FILE}` delists `{}` for a security reason and doesn't say which",
                entry.id
            );
        }
    }
    let mut entries: Vec<(String, String)> = Vec::with_capacity(listed.plugins.len());
    let mut icons: Vec<(String, String, u64)> = Vec::with_capacity(listed.plugins.len());
    for id in &listed.plugins {
        // The app checks each entry; here the file only has to be read, so a
        // broken entry is one row the app refuses rather than a catalog that
        // doesn't load.
        let path = format!("{ENTRY_DIR}/{id}.json");
        let Some(text) = snapshot.file(Path::new(&path), ENTRY_CAP).ok().flatten() else {
            continue;
        };
        let text = match String::from_utf8(text) {
            Ok(text) => text,
            Err(_) => continue,
        };
        let icon = catalog_icon(id, &text);
        entries.push((path, text));
        if let Some(named) = icon {
            // A file the cap refuses, or one that isn't there, leaves this
            // entry without its picture; the app refuses the row on its own.
            let Some(bytes) = snapshot.file(Path::new(&named), ICON_CAP).ok().flatten() else {
                continue;
            };
            let size = bytes.len() as u64;
            let target = out.path().join(&named);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&target, &bytes)?;
            let file = target
                .to_str()
                .with_context(|| {
                    format!("`{}` isn't a path the parent can read", target.display())
                })?
                .to_owned();
            icons.push((named, file, size));
        }
    }
    Ok(Catalog {
        index,
        entries,
        icons,
    })
}

/// The registry icon path allowed for `id`: `icons/<id>.webp` and nothing else.
fn catalog_icon(id: &str, text: &str) -> Option<String> {
    if PluginId::parse(id).is_err() {
        return None;
    }
    let expected = format!("{ICON_DIR}/{id}.webp");
    serde_json::from_str::<Entry>(text)
        .ok()
        .and_then(|entry| entry.icon)
        .filter(|named| named == &expected)
}

/// What a maintainer's CI gets from checking one entry.
pub struct Verified {
    pub id: String,
    pub rev: String,
    pub sha256: String,
}

/// Checks one entry file, and the plugin or theme it pins.
///
/// This is the review's half that a machine can do: the schema, the license
/// and source link a listing promises, the commit the entry pins, the hash of
/// the module at that commit, the manifest's own validity and hosts, and the
/// icon's size. A theme has no module and no manifest: its entry pins the hash
/// of its `theme.json`, which has to declare the entry's id. What is left for
/// the person merging the pull request is reading the source, which is what
/// *Reviewed* then means.
pub fn verify_entry(file: &Path) -> anyhow::Result<Verified> {
    let text = std::fs::read_to_string(file)
        .with_context(|| format!("could not read {}", file.display()))?;
    let shown = file
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| file.display().to_string());
    let entry = Entry::parse_verifying(&text, &shown)?;

    // The commit the entry pins, in the folder it names: the same fetch an
    // install does, so what CI checks is what a person gets.
    let work = Scratch::new(".yapfast-verify")?;
    let mut source = super::url::Source::parse(&entry.repo)?;
    source.reference = Some(entry.rev.clone());
    source.path = (!entry.path.is_empty()).then(|| entry.path.clone());
    let snapshot = Snapshot::open(&source, work.path())?;
    if !snapshot.commit.eq_ignore_ascii_case(&entry.rev) {
        bail!(
            "the entry pins `{}`, and its repository gave `{}`",
            entry.rev,
            snapshot.commit
        );
    }
    let sha256 = match entry.kind {
        Kind::Plugin => verify_plugin(&entry, &snapshot)?,
        Kind::Theme => verify_theme(&entry, &snapshot)?,
    };
    verify_icon(&entry, file)?;
    Ok(Verified {
        id: entry.id,
        rev: snapshot.commit,
        sha256,
    })
}

/// A theme's half: the hash of its `theme.json` at the pinned commit, and the
/// id it declares. What a theme may contain is the themes code's to check, as
/// an install of it does; a listing promises the file review read.
fn verify_theme(entry: &Entry, snapshot: &Snapshot) -> anyhow::Result<String> {
    let text = snapshot
        .file(Path::new(THEME_FILE), MANIFEST_CAP)?
        .with_context(|| format!("`{}` holds no `{THEME_FILE}` at this commit", entry.repo))?;
    let sha256 = hex(Sha256::digest(&text).as_slice());
    if !sha256.eq_ignore_ascii_case(&entry.sha256) {
        bail!(
            "the entry pins `{}` and the `{THEME_FILE}` at that commit is `{sha256}`",
            entry.sha256
        );
    }
    #[derive(Deserialize)]
    struct Declared {
        id: String,
    }
    let declared: Declared = serde_json::from_slice(&text)
        .with_context(|| format!("its `{THEME_FILE}` doesn't name its id"))?;
    if declared.id != entry.id {
        bail!(
            "the entry is for `{}`, and the theme declares `{}`",
            entry.id,
            declared.id
        );
    }
    Ok(sha256)
}

/// A plugin's half: its manifest, the module it names, and what the row copies
/// from the manifest.
fn verify_plugin(entry: &Entry, snapshot: &Snapshot) -> anyhow::Result<String> {
    let manifest_text = snapshot
        .file(Path::new(MANIFEST_FILE), MANIFEST_CAP)?
        .with_context(|| format!("`{}` holds no `{MANIFEST_FILE}` at this commit", entry.repo))?;
    let manifest_text = String::from_utf8(manifest_text)
        .map_err(|_| anyhow::anyhow!("`{MANIFEST_FILE}` isn't UTF-8 text"))?;
    // Parsing the manifest is what checks its schema, its limits and its
    // permission hosts: a bare `*` never gets past `HostPattern::parse`.
    let manifest = PluginManifest::parse(&manifest_text)
        .map_err(|error| anyhow::anyhow!("its `{MANIFEST_FILE}` can't be used: {error}"))?;
    if manifest.id != PluginId::parse(&entry.id)? {
        bail!(
            "the entry is for `{}`, and the manifest declares `{}`",
            entry.id,
            manifest.id
        );
    }
    // Browsing draws the row from the entry, so the two have to agree about
    // what the plugin is and what it reaches.
    if manifest.name != entry.name || manifest.version.to_string() != entry.version {
        bail!(
            "the entry says `{}` {} and the manifest says `{}` {}",
            entry.name,
            entry.version,
            manifest.name,
            manifest.version
        );
    }
    let capabilities: Vec<String> = manifest
        .permissions
        .capabilities
        .iter()
        .map(ToString::to_string)
        .collect();
    if capabilities != entry.permissions.capabilities {
        bail!("the entry's capabilities aren't the manifest's");
    }
    let network: Vec<String> = manifest
        .permissions
        .network
        .iter()
        .map(ToString::to_string)
        .collect();
    if network != entry.permissions.network {
        bail!("the entry's hosts aren't the manifest's");
    }
    if manifest.license.as_deref() != Some(entry.license.as_str()) {
        bail!(
            "the entry's license is `{}` and the manifest's is `{}`",
            entry.license,
            manifest.license.as_deref().unwrap_or("none")
        );
    }
    // The row also shows what the manifest says about itself, so the copied
    // words are checked as those the plugin would show.
    if manifest.description.as_deref().unwrap_or_default() != entry.description {
        bail!("the entry's description isn't the manifest's");
    }
    if manifest.authors != entry.authors {
        bail!("the entry's authors aren't the manifest's");
    }

    // The module the entry pins, hashed as the parent hashes what it installs.
    let Some(named) = &manifest.script else {
        bail!("a listed plugin has a module, and this manifest names none");
    };
    let (_, module) = super::script(snapshot, &manifest, named)?;
    let sha256 = hex(Sha256::digest(&module).as_slice());
    if !sha256.eq_ignore_ascii_case(&entry.sha256) {
        bail!(
            "the entry pins `{}` and the module at that commit is `{sha256}`",
            entry.sha256
        );
    }
    yapfast_plugin_api::guest::source(&module).map_err(anyhow::Error::msg)?;
    check_syntax(&module, manifest.limits.memory_pages)?;
    Ok(sha256)
}

/// Keep the native parser out of the networked Git process. Send only the
/// pinned bytes, never a path that could change between hashing and parsing.
fn check_syntax(source: &[u8], pages: u32) -> anyhow::Result<()> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    let mut child = Command::new(std::env::current_exe()?)
        .arg("check-script")
        .arg(pages.to_string())
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()?;
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut stdin = child.stdin.take().context("missing script pipe")?;
    std::thread::scope(|scope| {
        let writer = scope.spawn(move || stdin.write_all(source));
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    anyhow::ensure!(status.success(), "sandboxed JavaScript check failed");
                    writer
                        .join()
                        .map_err(|_| anyhow::anyhow!("script writer panicked"))??;
                    return Ok(());
                }
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                result => {
                    let _ = child.kill();
                    let _ = child.wait();
                    result?;
                    bail!("sandboxed JavaScript check timed out");
                }
            }
        }
    })
}

/// The entry's icon, which every kind may have.
fn verify_icon(entry: &Entry, file: &Path) -> anyhow::Result<()> {
    if let Some(icon) = &entry.icon {
        // The icon is the registry's own file, beside the entry's folder: CI
        // runs this inside a checkout of the registry, and a missing picture
        // is a row with no face.
        let root = file
            .parent()
            .and_then(Path::parent)
            .unwrap_or_else(|| Path::new("."));
        let picture = root.join(icon);
        let bytes = std::fs::read(&picture)
            .with_context(|| format!("`{icon}` is the entry's icon and isn't in the registry"))?;
        if bytes.len() > ICON_BYTES {
            bail!(
                "`{icon}` is {} bytes, and a registry's icons are at most {ICON_BYTES}",
                bytes.len()
            );
        }
        match webp_size(&bytes) {
            Some((ICON_SIDE, ICON_SIDE)) => {}
            other => bail!(
                "`{icon}` is {other:?} and a registry's icons are {ICON_SIDE} by {ICON_SIDE} WebP \
                 pictures"
            ),
        }
    }
    Ok(())
}

/// `verify-entry`, and the one JSON object it prints.
pub fn run_verify(arguments: Vec<String>) -> i32 {
    let mut file: Option<PathBuf> = None;
    for argument in arguments {
        if argument.starts_with('-') {
            eprintln!("yapfast-plugins: unknown argument `{argument}`");
            return 1;
        }
        if let Some(first) = &file {
            eprintln!(
                "yapfast-plugins: `verify-entry` takes one file, not `{}` and `{argument}`",
                first.display()
            );
            return 1;
        }
        file = Some(PathBuf::from(argument));
    }
    let Some(file) = file else {
        println!(
            "{}",
            json!({"kind": "error", "error": "`verify-entry` needs the path of an entry file"})
        );
        return 1;
    };
    match verify_entry(&file) {
        Ok(verified) => {
            println!(
                "{}",
                json!({
                    "kind": "verified",
                    "id": verified.id,
                    "rev": verified.rev,
                    "sha256": verified.sha256,
                })
            );
            0
        }
        Err(error) => {
            println!(
                "{}",
                json!({"kind": "error", "error": format!("{error:#}")})
            );
            1
        }
    }
}

/// `catalog`: reads a registry for the app to browse.
pub fn run_catalog(arguments: Vec<String>) -> i32 {
    let mut url: Option<String> = None;
    for argument in arguments {
        if argument.starts_with('-') {
            eprintln!("yapfast-plugins: unknown argument `{argument}`");
            return 1;
        }
        if let Some(first) = &url {
            eprintln!("yapfast-plugins: `catalog` takes one URL, not `{first}` and `{argument}`");
            return 1;
        }
        url = Some(argument);
    }
    let Some(url) = url else {
        println!(
            "{}",
            json!({"kind": "error", "error": "`catalog` needs the address of a registry"})
        );
        return 1;
    };
    match read_catalog(&url) {
        Ok(fetched) => {
            if let Err(error) = super::print(&fetched.report) {
                eprintln!("yapfast-plugins: the report couldn't be written: {error}");
                return 1;
            }
            fetched.keep();
            0
        }
        Err(error) => {
            println!(
                "{}",
                json!({"kind": "error", "error": format!("{error:#}")})
            );
            1
        }
    }
}

/// Fetches a registry and reads it, writing its icons where the parent copies
/// them from.
fn read_catalog(url: &str) -> anyhow::Result<Fetched> {
    let source = super::url::Source::parse(url)?;
    if source.path.is_some() {
        bail!("a registry is a repository, not a folder in one: paste its own address");
    }
    let work = Scratch::new(".yapfast-fetch")?;
    let snapshot = Snapshot::open(&source, work.path())?;
    let handoff = Scratch::new(".yapfast-plugin")?;
    let catalog = catalog(&snapshot, &handoff)?;
    Ok(Fetched {
        report: Report::Catalog {
            source: source.repo,
            rev: snapshot.commit,
            index: catalog.index,
            entries: catalog
                .entries
                .into_iter()
                .map(|(path, text)| super::EntryFile { path, text })
                .collect(),
            icons: catalog
                .icons
                .into_iter()
                .map(|(path, file, bytes)| super::IconFile { path, file, bytes })
                .collect(),
            scratch: handoff.path().to_str().map(str::to_owned),
        },
        handoff: Some(handoff),
    })
}

/// Whether an entry's `repo` is an address a fetch may read.
///
/// A listing is written by a stranger and installed by someone who never reads
/// it, so it may name a repository over the network and nowhere else. A pasted
/// URL may still be `file://`, for local development and for the tests, but an
/// entry may not: reading a repository on this disk runs `git upload-pack`
/// against it, and a repository whose own config sets
/// `uploadpack.packObjectsHook` turns that into a command of its choosing — the
/// one thing a fetch promises a repository never gets to do.
fn fetchable(url: &str) -> bool {
    url.starts_with("https://") && url.len() > "https://".len()
}

fn names(source: &str, repo: &str) -> bool {
    let rest = source.strip_prefix(repo);
    match rest {
        Some(rest) => rest.is_empty() || rest.starts_with('#') || rest.starts_with('@'),
        None => false,
    }
}

use crate::hex;

#[cfg(test)]
mod tests {
    use super::*;

    fn entry_text(id: &str) -> String {
        format!(
            r#"{{
                "api": 2,
                "id": "{id}",
                "name": "Word Filter",
                "version": "1.4.0",
                "description": "Hides words.",
                "authors": ["Ada"],
                "repo": "https://codeberg.org/ada/word-filter",
                "path": "",
                "rev": "{}",
                "sha256": "{}",
                "category": "Chat",
                "tags": [],
                "source": "https://codeberg.org/ada/word-filter",
                "license": "MIT",
                "icon": "icons/{id}.webp",
                "permissions": {{ "capabilities": ["messages.read"], "network": ["api.example.com"] }}
            }}"#,
            "a".repeat(40),
            "0".repeat(64)
        )
    }

    #[test]
    fn an_entry_is_checked_for_what_a_listing_promises() {
        let file = "plugins/com.example.word-filter.json";
        assert!(Entry::parse(&entry_text("com.example.word-filter"), file).is_ok());

        // A license a listing may not carry.
        let unlicensed = entry_text("com.example.word-filter").replace("\"MIT\"", "\"WTFPL\"");
        let error = Entry::parse(&unlicensed, file).expect_err("not OSI-approved");
        assert!(error.to_string().contains("OSI-approved"), "{error}");

        // A source link review didn't read.
        let elsewhere = entry_text("com.example.word-filter").replace(
            "\"source\": \"https://codeberg.org/ada/word-filter\"",
            "\"source\": \"https://example.net/other\"",
        );
        let error = Entry::parse(&elsewhere, file).expect_err("not that repository");
        assert!(error.to_string().contains("review read"), "{error}");

        // A bare `*` is every host there is.
        let every = entry_text("com.example.word-filter")
            .replace("\"network\": [\"api.example.com\"]", "\"network\": [\"*\"]");
        let error = Entry::parse(&every, file).expect_err("a bare `*` is refused");
        assert!(error.to_string().contains("bare `*`"), "{error}");

        // A branch instead of a commit.
        let branch = entry_text("com.example.word-filter").replace(&"a".repeat(40), "main");
        let error = Entry::parse(&branch, file).expect_err("not a commit");
        assert!(error.to_string().contains("40-character"), "{error}");
    }

    /// A listing may name a repository on the network and nowhere else. A
    /// `file://` one is read by running git's own `upload-pack` against it, and
    /// a repository whose config sets `uploadpack.packObjectsHook` makes that a
    /// program of the repository's choosing.
    #[test]
    fn an_entry_may_not_name_a_file_url() {
        let file = "plugins/com.example.word-filter.json";
        let local = entry_text("com.example.word-filter")
            .replace(
                "\"repo\": \"https://codeberg.org/ada/word-filter\"",
                "\"repo\": \"file:///home/you/word-filter\"",
            )
            .replace(
                "\"source\": \"https://codeberg.org/ada/word-filter\"",
                "\"source\": \"file:///home/you/word-filter\"",
            );
        let error = Entry::parse(&local, file).expect_err("not an address a listing may name");
        assert!(error.to_string().contains("https://"), "{error}");
    }

    #[test]
    fn an_entry_file_names_the_plugin_it_holds() {
        let error = Entry::parse(
            &entry_text("com.example.word-filter"),
            "plugins/com.example.other.json",
        )
        .expect_err("the file name says another plugin");
        assert!(error.to_string().contains("file name"), "{error}");
    }

    /// A WebP's header gives its size, which is how an icon is measured
    /// without being decoded.
    #[test]
    fn an_icons_size_is_read_from_its_header() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&22u32.to_le_bytes());
        bytes.extend_from_slice(b"WEBP");
        bytes.extend_from_slice(b"VP8X");
        bytes.extend_from_slice(&10u32.to_le_bytes());
        bytes.push(0);
        bytes.extend_from_slice(&[0, 0, 0]);
        bytes.extend_from_slice(&[127, 0, 0]);
        bytes.extend_from_slice(&[127, 0, 0]);
        assert_eq!(webp_size(&bytes), Some((128, 128)));
        assert_eq!(webp_size(b"\x89PNG\r\n\x1a\n"), None);
    }

    #[test]
    fn an_entry_is_a_plugin_unless_it_says_it_is_a_theme() {
        let file = "plugins/com.example.word-filter.json";
        let old = entry_text("com.example.word-filter");
        let entry = Entry::parse(&old, file).expect("an entry from before themes");
        assert_eq!(entry.kind, Kind::Plugin);

        let with = |kind: &str| {
            old.replacen(
                "\"api\": 2,",
                &format!("\"api\": 2, \"kind\": \"{kind}\","),
                1,
            )
        };
        let theme = with("theme").replace(
            r#""permissions": { "capabilities": ["messages.read"], "network": ["api.example.com"] }"#,
            r#""permissions": {}"#,
        );
        assert_eq!(
            Entry::parse(&theme, file).expect("a theme").kind,
            Kind::Theme
        );

        // A theme has no code, so a theme asking for permissions is a mistake.
        let error = Entry::parse(&with("theme"), file).expect_err("a theme with permissions");
        assert!(error.to_string().contains("no code"), "{error}");
        // A kind this build doesn't know isn't read as a plugin.
        assert!(Entry::parse(&with("sound-pack"), file).is_err());
    }

    #[test]
    fn catalog_only_reads_the_entrys_own_icon_path() {
        let id = "com.example.word-filter";
        let valid = entry_text(id);
        assert_eq!(
            catalog_icon(id, &valid).as_deref(),
            Some("icons/com.example.word-filter.webp")
        );
        let arbitrary = valid.replace(
            "\"icon\": \"icons/com.example.word-filter.webp\"",
            "\"icon\": \"plugins/other.json\"",
        );
        assert_eq!(catalog_icon(id, &arbitrary), None);
        let other = valid.replace(
            "\"icon\": \"icons/com.example.word-filter.webp\"",
            "\"icon\": \"icons/com.example.other.webp\"",
        );
        assert_eq!(catalog_icon(id, &other), None);
    }
}
