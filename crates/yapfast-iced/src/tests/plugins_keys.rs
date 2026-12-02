//! Keys for the plugins in the window: the window listens for every key
//! only while a plugin that may hear them subscribed, and passes a key on
//! only while it has the keyboard.

use super::*;
use yapfast_core::plugins::store::{Package, Store};

/// The plugin system over `data` with one plugin installed and on,
/// subscribed to the keys with `capabilities`. Opened as the core opens it,
/// before any plugin has asked for the helper, so these tests don't need
/// one built.
fn with_keys_plugin(app: &mut App, data: &Path, capabilities: &str) {
    let id = yapfast_plugin_api::PluginId::parse("com.example.keys").expect("an id");
    let module = std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testing/plugins/echo.wasm"),
    )
    .expect("the fixture");
    let manifest = format!(
        r#"{{ "api": 1, "id": "{id}", "name": "Keys", "version": "0.1.0", "wasm": "plugin.wasm",
        "activation": {{ "on": ["event:key_down", "event:key_up"] }},
        "permissions": {{ "capabilities": [{capabilities}] }} }}"#
    );
    let mut store = Store::open(data).expect("a store");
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
    let wake: std::sync::Arc<dyn Fn(yapfast_core::plugins::state::Notice) + Send + Sync> =
        std::sync::Arc::new(|_| {});
    let plugins = yapfast_core::plugins::state::PluginState::open(data, "0.1.0", wake)
        .expect("the plugin system");
    app.client.app.state.plugins = Some(Box::new(plugins));
}

fn caps_lock() -> crate::plugin_keys::Press {
    crate::plugin_keys::Press {
        down: true,
        code: "CapsLock".into(),
        key: Some("CapsLock".into()),
        repeat: false,
    }
}

#[test]
fn the_window_listens_for_every_key_only_while_a_plugin_may_hear_them() {
    let (mut app, _data) = preview();
    app.shell.focused = true;
    assert!(
        crate::plugin_keys::subscription(&app).is_none(),
        "no listener while no plugin listens"
    );
    assert!(!crate::plugin_keys::tell(&mut app, &caps_lock()));

    let deaf = tempfile::tempdir_in(local()).expect("a data folder");
    with_keys_plugin(&mut app, deaf.path(), r#""audio.play""#);
    assert!(
        crate::plugin_keys::subscription(&app).is_none(),
        "subscribed without keys.read: no listener"
    );
    assert!(!crate::plugin_keys::tell(&mut app, &caps_lock()));

    let hears = tempfile::tempdir_in(local()).expect("a data folder");
    with_keys_plugin(&mut app, hears.path(), r#""keys.read", "audio.play""#);
    assert!(
        crate::plugin_keys::subscription(&app).is_some(),
        "a plugin with keys.read: the window listens"
    );
    // A key reaches the plugins only while the window has the keyboard.
    app.shell.focused = false;
    assert!(
        !crate::plugin_keys::tell(&mut app, &caps_lock()),
        "in the background, nothing"
    );
    app.shell.focused = true;
    assert!(
        crate::plugin_keys::tell(&mut app, &caps_lock()),
        "in front, told"
    );
}
