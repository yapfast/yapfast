use super::*;

/// A plugin that watches who is around and who is talking, which is what
/// the two coalesced taps are for.
pub(super) const WATCHER_MANIFEST: &str = r#"{"api":1,"id":"com.example.watcher","name":"Watcher",
        "version":"1.0.0","wasm":"plugin.wasm",
        "permissions":{"capabilities":["people.read","voice.read"]},
        "activation":{"on":["event:presence","event:speaking"]}}"#;

#[test]
fn an_event_batch_frame_reads_back_as_the_contract_s_message() {
    let plugin = id("com.example.batch");
    let first = event(EventKind::Typing, "one");
    let second = event(EventKind::Typing, "two");
    let events: Vec<Arc<SharedEvent>> = [first.clone(), second.clone()]
        .into_iter()
        .map(|event| SharedEvent::new(event).expect("it serializes"))
        .collect();
    let payload = event_payload(&plugin, &events);
    let read: ToHelper = serde_json::from_slice(&payload).expect("the payload is a message");
    assert_eq!(
        read,
        ToHelper::Event {
            plugin,
            events: vec![first, second],
            topics: Vec::new(),
        }
    );
}

#[test]
fn typed_events_arrive_as_one_batch_after_their_window() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), HOOK_MANIFEST, b"not a real module");
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();

    let runtime = runtime();
    for body in ["one", "two"] {
        let event = SharedEvent::new(event(EventKind::Typing, body)).expect("it serializes");
        runtime.block_on(session.on_command(
            &shared,
            Request::Event {
                plugin: plugin.clone(),
                event,
            },
        ));
    }
    // Nothing is sent while the window is open: a burst is one call.
    assert!(
        written.recv_timeout(Duration::from_millis(50)).is_err(),
        "typing is held for its window"
    );

    std::thread::sleep(Duration::from_millis(COALESCE_MS + 50));
    session.on_tick(&shared);
    let activate = next_frame(&written);
    assert!(matches!(
        message(&activate),
        ToHelper::Activate { load: Some(_), .. }
    ));
    let batch = next_frame(&written);
    assert_eq!(batch.kind, FrameKind::Event);
    let ToHelper::Event {
        plugin: to, events, ..
    } = message(&batch)
    else {
        panic!("a batch is one event frame");
    };
    assert_eq!(to, plugin);
    assert_eq!(events.len(), 2, "one burst arrives as one call");
}

#[test]
fn a_message_event_goes_out_at_once() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), HOOK_MANIFEST, b"not a real module");
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();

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

#[test]
fn presence_and_speaking_arrive_as_one_batch_and_not_one_call_each() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), WATCHER_MANIFEST, b"not a real module");
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();

    // A burst: two people came online and one of them started talking, all
    // inside the quarter-second window the coalesced kinds wait in.
    for (kind, body) in [
        (EventKind::Presence, "person-1"),
        (EventKind::Presence, "person-2"),
        (EventKind::Speaking, "person-1"),
    ] {
        runtime().block_on(session.on_command(
            &shared,
            Request::Event {
                plugin: plugin.clone(),
                event: SharedEvent::new(event(kind, body)).expect("it serializes"),
            },
        ));
    }
    // Nothing is sent while the window is open: a burst is one call.
    assert!(
        written.recv_timeout(Duration::from_millis(50)).is_err(),
        "presence and speaking are held for their window"
    );
    std::thread::sleep(Duration::from_millis(COALESCE_MS + 50));
    session.on_tick(&shared);
    let activate = next_frame(&written);
    assert!(matches!(
        message(&activate),
        ToHelper::Activate { load: Some(_), .. }
    ));
    // One frame, once the window has gone by, with all three: a plugin that
    // watched a busy call would otherwise be woken per frame it speaks.
    let batch = next_frame(&written);
    let ToHelper::Event {
        events: sent,
        topics,
        ..
    } = message(&batch)
    else {
        panic!("a coalesced burst is one event frame");
    };
    assert!(topics.is_empty());
    let kinds: Vec<EventKind> = sent.iter().map(|event| event.kind).collect();
    assert_eq!(
        kinds,
        vec![
            EventKind::Presence,
            EventKind::Presence,
            EventKind::Speaking
        ]
    );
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
