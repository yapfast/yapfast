//! Keys for the plugins (`key_down`, `key_up`): the window listens only
//! while a plugin that may hear them subscribed, and each key is told as a
//! web page's `document` listener hears it.

use super::*;
use crate::plugins::store::{Package, Store};
use yapfast_plugin_api::event::{EventKind, Network as PluginNetwork};

/// A data folder with one plugin installed and on, subscribed to the keys,
/// with or without the capability that lets it hear them.
fn installed(capabilities: &str) -> (tempfile::TempDir, Application) {
    let data = tempfile::tempdir().expect("a data folder");
    let id = yapfast_plugin_api::PluginId::parse("com.example.keys").expect("an id");
    let module = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testing/plugins/echo.wasm"),
    )
    .expect("the fixture");
    let manifest = format!(
        r#"{{ "api": 1, "id": "{id}", "name": "Keys", "version": "0.1.0", "wasm": "plugin.wasm",
        "activation": {{ "on": ["event:key_down", "event:key_up"] }},
        "permissions": {{ "capabilities": [{capabilities}] }} }}"#
    );
    let mut store = Store::open(data.path()).expect("a store");
    store
        .install(&Package {
            id: id.clone(),
            source: "https://example.org/ada/keys".to_owned(),
            path: String::new(),
            reference: "main".to_owned(),
            rev: "0".repeat(40),
            manifest,
            module,
            icon: None,
            assets: Vec::new(),
        })
        .expect("it installs");
    store.set_enabled(&id, true).expect("the plugin is on");
    let wake: std::sync::Arc<dyn Fn(crate::plugins::state::Notice) + Send + Sync> =
        std::sync::Arc::new(|_| {});
    let plugins =
        crate::plugins::state::PluginState::open(data.path(), "0.1.0", wake).expect("plugins");
    let mut app = connected();
    app.state.plugins = Some(Box::new(plugins));
    (data, app)
}

#[test]
fn the_window_listens_for_keys_only_for_a_plugin_that_may_hear_them() {
    assert!(
        !connected().plugins_hear_keys(),
        "no plugin system, no listener"
    );
    let (_data, app) = installed(r#""keys.read", "audio.play""#);
    assert!(app.plugins_hear_keys(), "it subscribed, with keys.read");
    let (_data, app) = installed(r#""audio.play""#);
    assert!(
        !app.plugins_hear_keys(),
        "subscribed without keys.read is never told"
    );
}

#[test]
fn a_key_is_the_web_s_code_and_named_key_with_no_room() {
    use crate::application::plugins::key_envelope;
    let down = key_envelope(
        EventKind::KeyDown,
        PluginNetwork::Discord,
        "CapsLock",
        Some("CapsLock"),
        true,
    );
    assert_eq!(down.kind, EventKind::KeyDown);
    assert_eq!(down.room, None, "the whole window's, as document's");
    assert!(!down.own && down.author.is_none());
    assert_eq!(
        down.payload,
        serde_json::json!({ "code": "CapsLock", "key": "CapsLock", "repeat": true })
    );
    // A key that types a character says only where it is.
    let typed = key_envelope(
        EventKind::KeyDown,
        PluginNetwork::Discord,
        "KeyA",
        None,
        false,
    );
    assert_eq!(
        typed.payload,
        serde_json::json!({ "code": "KeyA", "repeat": false })
    );
    // A key coming up never repeats.
    let up = key_envelope(EventKind::KeyUp, PluginNetwork::Discord, "KeyA", None, true);
    assert_eq!(up.kind, EventKind::KeyUp);
    assert_eq!(up.payload["repeat"], false);
}
