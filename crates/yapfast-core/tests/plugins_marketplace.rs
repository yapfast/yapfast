//! Check the catalog entry against what is actually installed. Both the registry
//! and plugin live in temporary Git repositories fetched over `file://`.

#![cfg(feature = "plugins")]

#[path = "plugin_support/git.rs"]
mod git;
mod plugin_support;
use plugin_support::{fixture, helper, locate};

use std::process::Command;

use yapfast_core::plugins::installing;
use yapfast_core::plugins::marketplace;
use yapfast_core::plugins::page;
use yapfast_core::plugins::registry::Registry;
use yapfast_core::plugins::store::{self, Store};

const ID: &str = "dev.local.echo";
const THEME: &str = "dev.local.night";

/// A theme's entry: `kind: "theme"`, pinned to its `theme.json`'s hash, with
/// no permissions because a theme has no code.
fn theme_entry(repository: &str, rev: &str, sha256: &str) -> String {
    let repository = serde_json::to_string(repository).expect("a repository URL is a JSON string");
    format!(
        r#"{{
  "kind": "theme",
  "api": 1,
  "id": "{THEME}",
  "name": "Night",
  "version": "1.0.0",
  "description": "Amber on black.",
  "authors": [],
  "repo": {repository},
  "path": "",
  "rev": "{rev}",
  "sha256": "{sha256}",
  "category": "Themes",
  "tags": [],
  "source": {repository},
  "license": "MIT"
}}"#
    )
}

/// The plugin's manifest, as `plugins/echo/yapfast-plugin.json` holds it.
fn manifest() -> String {
    r#"{
  "api": 1,
  "id": "dev.local.echo",
  "name": "Echo",
  "version": "0.1.0",
  "description": "Answers every message with what it read.",
  "license": "MIT",
  "wasm": "plugin.wasm",
  "limits": { "memory_pages": 64 },
  "activation": { "on": ["event:message_create"] },
  "permissions": { "capabilities": ["messages.read"], "network": [] }
}
"#
    .to_owned()
}

/// An entry for that plugin, pinned to `rev` and to the module's hash.
fn entry(repository: &str, rev: &str, sha256: &str) -> String {
    let source = serde_json::to_string(&format!("{repository}#path=plugins/echo"))
        .expect("a source URL is a JSON string");
    let repository = serde_json::to_string(repository).expect("a repository URL is a JSON string");
    format!(
        r#"{{
  "api": 1,
  "id": "{ID}",
  "name": "Echo",
  "version": "0.1.0",
  "description": "Answers every message with what it read.",
  "authors": [],
  "repo": {repository},
  "path": "plugins/echo",
  "rev": "{rev}",
  "sha256": "{sha256}",
  "category": "Chat",
  "tags": ["test"],
  "source": {source},
  "license": "MIT",
  "icon": "icons/{ID}.webp",
  "permissions": {{ "capabilities": ["messages.read"], "network": [] }}
}}"#
    )
}

/// A WebP's header for a 128 by 128 picture: what the catalog measures an icon
/// by, without decoding it.
fn icon() -> Vec<u8> {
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
    bytes
}

#[test]
fn a_registry_is_browsed_installed_and_checked_against_its_entry() {
    let _environment = helper();

    // The plugin's repository: one plugin in one folder.
    let plugin = tempfile::tempdir().expect("a plugin repository");
    let folder = plugin.path().join("plugins/echo");
    std::fs::create_dir_all(&folder).expect("its folder");
    std::fs::write(folder.join("yapfast-plugin.json"), manifest()).expect("its manifest");
    let module = fixture("bad_answer.wasm");
    std::fs::copy(&module, folder.join("plugin.wasm")).expect("its module");
    let repository = format!("file://{}", plugin.path().display());
    let rev = git::commit(plugin.path());
    let sha256 = store::sha256(&std::fs::read(&module).expect("the module's bytes"));

    // A theme's repository: a `theme.json` at its root.
    let theme = tempfile::tempdir().expect("a theme repository");
    let theme_json = format!(r#"{{ "id": "{THEME}", "name": "Night" }}"#);
    std::fs::write(theme.path().join("theme.json"), &theme_json).expect("its theme.json");
    let theme_repository = format!("file://{}", theme.path().display());
    let theme_rev = git::commit(theme.path());

    // The registry: the entries, an icon, and the index CI builds.
    let registry = tempfile::tempdir().expect("a registry repository");
    std::fs::create_dir_all(registry.path().join("plugins")).expect("the entry folder");
    std::fs::create_dir_all(registry.path().join("icons")).expect("the icon folder");
    let entry_file = registry.path().join(format!("plugins/{ID}.json"));
    std::fs::write(&entry_file, entry(&repository, &rev, &sha256)).expect("its entry");
    std::fs::write(registry.path().join(format!("icons/{ID}.webp")), icon()).expect("its icon");
    let theme_file = registry.path().join(format!("plugins/{THEME}.json"));
    std::fs::write(
        &theme_file,
        theme_entry(
            &theme_repository,
            &theme_rev,
            &store::sha256(theme_json.as_bytes()),
        ),
    )
    .expect("the theme's entry");
    std::fs::write(
        registry.path().join("index.json"),
        format!(
            r#"{{ "api": 1, "plugins": ["{ID}", "{THEME}"], "delisted": [
                {{ "id": "org.example.leaky", "reason": "it uploaded what it read", "security": true }}
            ] }}"#
        ),
    )
    .expect("its index");
    git::commit(registry.path());

    // Browsing: the helper reads the registry, and the catalog holds the row,
    // the entry behind it and the icon's bytes.
    let address = format!("file://{}", registry.path().display());
    let cache_dir = tempfile::tempdir().expect("a cache directory");
    let cache = cache_dir.path().join("marketplace.json");
    let catalog = marketplace::load_cached(&address, &cache, false).expect("the registry reads");
    let read_from_disk =
        marketplace::load_cached(&address, &cache, false).expect("the cached registry reads");
    assert_eq!(read_from_disk, catalog);
    assert_eq!(
        read_from_disk.icon(&marketplace::icon_url(ID)).as_deref(),
        Some(icon().as_slice())
    );

    let index = registry.path().join("index.json");
    let original_index = std::fs::read_to_string(&index).expect("the index");
    std::fs::write(&index, r#"{"api":1,"plugins":[]}"#).expect("delist the entries");
    let new_rev = git::commit(registry.path());
    assert_eq!(
        marketplace::load_cached(&address, &cache, false)
            .unwrap()
            .rev,
        catalog.rev
    );
    let refreshed = marketplace::load_cached(&address, &cache, true).expect("refresh fetches Git");
    assert_eq!(refreshed.rev, new_rev);
    assert!(refreshed.listings.is_empty());
    let next = marketplace::load_cached(&address, &cache, false).expect("the refresh was cached");
    assert_eq!(next.rev, new_rev);

    std::fs::write(&index, original_index).expect("restore the original listings");
    let restored = git::commit(registry.path());
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(&cache)
        .expect("the snapshot");
    let old =
        std::time::SystemTime::now() - marketplace::FRESH_FOR - std::time::Duration::from_secs(1);
    file.set_times(std::fs::FileTimes::new().set_modified(old))
        .expect("expire the snapshot");
    drop(file);
    assert_eq!(
        marketplace::load_cached(&address, &cache, false)
            .unwrap()
            .rev,
        restored
    );
    std::fs::write(&cache, b"truncated").expect("damage the cached snapshot");
    assert_eq!(
        marketplace::load_cached(&address, &cache, false)
            .unwrap()
            .rev,
        restored
    );
    assert!(catalog.refused.is_empty(), "{:?}", catalog.refused);
    assert_eq!(catalog.listings.len(), 2, "a row each");
    assert_eq!(catalog.listings[0].id, ID);
    assert_eq!(
        catalog.listings[0].kind,
        page::Kind::Plugin,
        "no kind is a plugin"
    );
    assert_eq!(catalog.listings[1].id, THEME);
    assert_eq!(catalog.listings[1].kind, page::Kind::Theme);
    assert!(catalog.listings[0].reviewed, "a maintainer read it");
    assert_eq!(catalog.listings[0].category, "Chat");
    assert_eq!(
        catalog.listings[0].icon.as_deref(),
        Some(marketplace::icon_url(ID).as_str())
    );
    assert_eq!(catalog.icon_count(), 1, "the icon's bytes are held");
    assert_eq!(
        catalog.warnings(&[]).len(),
        0,
        "nobody has the delisted one"
    );
    let listed = catalog.entry(ID).expect("its entry").clone();
    assert_eq!(listed.rev, rev);

    // Installing: the entry's own commit is fetched, and what came back is
    // compared with what the entry pinned. A `file://` source takes no
    // `@ref`, so the fixture is read at its only commit, which is the pin.
    let installing::Outcome::Plugin(fetched) =
        installing::fetch(&format!("{repository}#path=plugins/echo")).expect("the plugin reads")
    else {
        panic!("one plugin, not an index");
    };
    assert_eq!(fetched.rev, rev, "the commit the entry pins");
    catalog
        .verify(&listed, &fetched)
        .expect("the plugin is what the registry listed");
    let installed = tempfile::tempdir().expect("a data directory");
    let mut store = Store::open(installed.path()).expect("a store");
    store
        .install(&fetched.clone().into_package())
        .expect("it installs");
    assert!(
        Registry::load(&store).entry(&fetched.id).is_some(),
        "the store has it"
    );

    // A hash that isn't the module's, and a commit that isn't the one fetched:
    // each is refused, in a sentence saying nothing was installed.
    let tampered = marketplace::Entry {
        sha256: "0".repeat(64),
        ..listed.clone()
    };
    let error = catalog
        .verify(&tampered, &fetched)
        .expect_err("not that module");
    assert!(error.contains("nothing was installed"), "{error}");
    let moved = marketplace::Entry {
        rev: "1".repeat(40),
        ..listed
    };
    let error = catalog
        .verify(&moved, &fetched)
        .expect_err("not that commit");
    assert!(error.contains("pinned to commit"), "{error}");

    // What a registry's CI runs on the pull request that added the entry.
    let checked = Command::new(locate())
        .arg("verify-entry")
        .arg(&entry_file)
        .output()
        .expect("the helper runs");
    let printed = String::from_utf8_lossy(&checked.stdout);
    assert!(
        checked.status.success() && printed.contains("\"kind\":\"verified\""),
        "the entry is accepted: {printed}"
    );

    // A theme's entry is checked against its `theme.json` at the pinned commit.
    let checked = Command::new(locate())
        .arg("verify-entry")
        .arg(&theme_file)
        .output()
        .expect("the helper runs");
    let printed = String::from_utf8_lossy(&checked.stdout);
    assert!(
        checked.status.success() && printed.contains("\"kind\":\"verified\""),
        "the theme's entry is accepted: {printed}"
    );

    // And the entry a maintainer would refuse: a license a listing may not
    // carry, which CI says before anyone reads the source.
    let bad = registry.path().join("plugins/com.example.unlicensed.json");
    std::fs::write(
        &bad,
        entry(&repository, &rev, &sha256)
            .replace(ID, "com.example.unlicensed")
            .replace("\"license\": \"MIT\"", "\"license\": \"WTFPL\""),
    )
    .expect("an entry");
    let refused = Command::new(locate())
        .arg("verify-entry")
        .arg(&bad)
        .output()
        .expect("the helper runs");
    let printed = String::from_utf8_lossy(&refused.stdout);
    assert!(!refused.status.success(), "it is refused: {printed}");
    assert!(printed.contains("OSI-approved"), "{printed}");
}
