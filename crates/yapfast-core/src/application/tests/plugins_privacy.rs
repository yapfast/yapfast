//! Round 20 in the application: streamer mode's say for plugins.

use super::*;
use crate::plugins::prefs::{Pref, PrivacyAsk};
use crate::plugins::slots::{Output, Slots};
use crate::plugins::ui::PluginName;

/// Plugins' says in streamer mode are read back with their names and
/// reasons, holding it on apart from keeping it off; a plugin turned off
/// here says nothing, and one taking its say back is gone from the list.
#[test]
fn plugins_say_streamer_mode_on_or_off_by_name() {
    let mut app = connected();
    app.state.plugin_slots = Some(Box::new(Slots::new(vec![
        PluginName {
            id: "com.example.obs".into(),
            name: "OBS Watch".into(),
        },
        PluginName {
            id: "com.example.off".into(),
            name: "Keep Off".into(),
        },
    ])));
    let mut ask = |plugin: &str, ask: Option<PrivacyAsk>| {
        let slots = app.state.plugin_slots.as_mut().expect("slots");
        slots.apply(Output::Pref {
            plugin: plugin.into(),
            pref: Pref::Privacy(ask),
        })
    };
    assert!(ask(
        "com.example.obs",
        Some(PrivacyAsk {
            on: true,
            reason: Some("recording".into()),
        })
    ));
    assert!(ask(
        "com.example.off",
        Some(PrivacyAsk {
            on: false,
            reason: None,
        })
    ));
    let asks = app.plugin_privacy();
    assert_eq!(
        asks.on,
        [("OBS Watch".to_owned(), Some("recording".to_owned()))]
    );
    assert_eq!(asks.off, [("Keep Off".to_owned(), None)]);
    let mut ask = |plugin: &str, ask: Option<PrivacyAsk>| {
        let slots = app.state.plugin_slots.as_mut().expect("slots");
        slots.apply(Output::Pref {
            plugin: plugin.into(),
            pref: Pref::Privacy(ask),
        })
    };
    assert!(ask("com.example.off", None));
    assert!(app.plugin_privacy().off.is_empty());
}

/// `privacy.state` answers off until the window tells it otherwise, then
/// what it was told; telling the same again changes nothing.
#[test]
fn privacy_state_is_what_the_window_told() {
    let mut app = connected();
    let off = app.plugin_privacy_state();
    assert_eq!(off["on"], false);
    assert_eq!(off["surfaces"], serde_json::json!({}));
    let told = serde_json::json!({
        "on": true,
        "why": ["sharing"],
        "level": 4,
        "surfaces": { "dms": 4, "members": 1 },
        "sounds_silenced": false,
        "notifications_silenced": false,
    });
    app.plugins_privacy(told.clone());
    assert_eq!(app.plugin_privacy_state(), told);
    app.plugins_privacy(told.clone());
    assert_eq!(app.plugin_privacy_state(), told);
}
