use super::*;

/// A plugin that watches who is around and who is talking, which is what
/// the two coalesced taps are for.
const WATCHER_MANIFEST: &str = r#"{"api":1,"id":"com.example.watcher","name":"Watcher",
        "version":"1.0.0","wasm":"plugin.wasm",
        "permissions":{"capabilities":["people.read","voice.read"]},
        "activation":{"on":["event:presence","event:speaking"]}}"#;

#[test]
fn coalesced_events_arrive_in_order_in_one_frame_when_due() {
    for (manifest, events) in [
        (
            HOOK_MANIFEST,
            vec![
                event(EventKind::Typing, "one"),
                event(EventKind::Typing, "two"),
            ],
        ),
        (
            WATCHER_MANIFEST,
            vec![
                event(EventKind::Presence, "person-1"),
                event(EventKind::Presence, "person-2"),
                event(EventKind::Speaking, "person-1"),
            ],
        ),
    ] {
        let (_directory, plugin, shared, _notices) = setup(manifest);
        let (mut session, written, _inbound) = session_stub();
        let rt = runtime();
        let start = Instant::now();
        for envelope in &events {
            let event = SharedEvent::new(envelope.clone()).expect("it serializes");
            rt.block_on(session.on_command(
                &shared,
                Request::Event {
                    plugin: plugin.clone(),
                    event,
                },
            ));
        }
        let batch = session.batches.get_mut(&plugin).expect("a pending batch");
        let window = Duration::from_millis(COALESCE_MS);
        assert!((start + window..=Instant::now() + window).contains(&batch.due));
        assert!(
            written.try_recv().is_err(),
            "nothing sent before the batch is due"
        );
        batch.due = Instant::now() + window;
        session.on_tick(&shared);
        assert!(
            written.try_recv().is_err(),
            "an early tick must not flush the batch"
        );
        session.batches.get_mut(&plugin).expect("still pending").due = Instant::now();
        session.on_tick(&shared);
        assert!(matches!(
            message(&next_frame(&written)),
            ToHelper::Activate { load: Some(_), .. }
        ));
        let batch = next_frame(&written);
        assert_eq!(batch.kind, FrameKind::Event);
        assert_eq!(
            message(&batch),
            ToHelper::Event {
                plugin,
                events,
                topics: Vec::new()
            }
        );
        assert!(written.try_recv().is_err(), "only one batch");
    }
}

#[test]
fn a_message_event_goes_out_at_once() {
    let (_directory, plugin, shared, _notices) = setup(HOOK_MANIFEST);
    let (mut session, written, _inbound) = session_stub();

    let event = SharedEvent::new(event(EventKind::MessageCreate, "hi")).expect("it serializes");
    runtime().block_on(session.on_command(&shared, Request::Event { plugin, event }));
    let activate = next_frame(&written);
    assert!(matches!(
        message(&activate),
        ToHelper::Activate { load: Some(_), .. }
    ));
    let batch = next_frame(&written);
    let ToHelper::Event { events, .. } = message(&batch) else {
        panic!("a message event is one event frame");
    };
    assert_eq!(events.len(), 1, "a message is not coalesced");
}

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
