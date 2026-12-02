//! Keys for the plugins that listen (`key_down`, `key_up`): only with
//! `keys.read`, and told to each subscriber as they come.

use super::*;

/// A plugin that hears keys, as Keyboard Sounds does.
const KEYS_MANIFEST: &str = r#"{"api":1,"id":"com.example.keys","name":"Keys","version":"1.0.0",
        "wasm":"plugin.wasm",
        "permissions":{"capabilities":["keys.read","audio.play"]},
        "activation":{"on":["event:key_down","event:key_up"]}}"#;

/// The same subscription without the capability it needs.
const DEAF_MANIFEST: &str = r#"{"api":1,"id":"com.example.deaf","name":"Deaf","version":"1.0.0",
        "wasm":"plugin.wasm",
        "permissions":{"capabilities":["audio.play"]},
        "activation":{"on":["event:key_down"]}}"#;

fn key(kind: EventKind, code: &str, repeat: bool) -> EventEnvelope {
    EventEnvelope {
        kind,
        network: Network::Discord,
        at: 1,
        room: None,
        author: None,
        own: false,
        payload: serde_json::json!({ "code": code, "key": code, "repeat": repeat }),
    }
}

#[test]
fn keys_reach_only_the_plugin_that_may_hear_them() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let ids = install_all(directory.path(), &[KEYS_MANIFEST, DEAF_MANIFEST]);
    let (hears, deaf) = (ids[0].clone(), ids[1].clone());
    let (wake, _notices) = notice_channel();
    let bridge = bridge(directory.path(), wake);
    assert!(bridge.subscribes(EventKind::KeyDown));
    assert!(bridge.subscribes(EventKind::KeyUp));
    let registry = bridge.shared.registry();
    for kind in [EventKind::KeyDown, EventKind::KeyUp] {
        let told = registry.subscribers(&key(kind, "CapsLock", false));
        assert_eq!(
            told,
            std::slice::from_ref(&hears),
            "{kind}: only with keys.read"
        );
        assert!(!told.contains(&deaf));
    }
}

#[test]
fn a_key_is_told_at_once_with_its_names_and_its_repeat() {
    let down = key(EventKind::KeyDown, "ArrowUp", true);
    let shared = SharedEvent::new(down.clone()).expect("it serializes");
    let plugin = id("com.example.keys");
    let read: ToHelper = serde_json::from_slice(&event_payload(&plugin, &[shared]))
        .expect("the payload is a message");
    let ToHelper::Event { events, .. } = read else {
        panic!("an event batch");
    };
    assert_eq!(events, [down]);
    assert_eq!(events[0].payload["code"], "ArrowUp");
    assert_eq!(events[0].payload["repeat"], true);
    assert!(!EventKind::KeyDown.is_coalesced() && !EventKind::KeyUp.is_coalesced());
}
