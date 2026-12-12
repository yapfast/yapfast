use super::*;

/// A plugin that keeps the open room from `room_selected`.
const ROOM_KEEPER: &str = r#"{"api":1,"id":"com.example.rooms","name":"Rooms",
    "version":"1.0.0","wasm":"plugin.wasm",
    "permissions":{"capabilities":["servers.read","people.read"]},
    "activation":{"on":["event:room_selected"]}}"#;

/// The same, without `servers.read`, which may not hear of rooms.
const ROOM_BLIND: &str = r#"{"api":1,"id":"com.example.blind","name":"Blind",
    "version":"1.0.0","wasm":"plugin.wasm",
    "permissions":{"capabilities":["people.read"]},
    "activation":{"on":["event:room_selected"]}}"#;

fn world_with_a_room() -> Arc<StubWorld> {
    let world = Arc::new(StubWorld::new());
    world.publish_account(Some("1111"), Some("Me"), None, None, None, true);
    world.publish_lists(
        1,
        vec![yapfast_plugin_api::event::RoomView {
            id: "discord:1:2".to_owned(),
            name: "general".to_owned(),
            network: Network::Discord,
            server: Some("1".to_owned()),
            dm: false,
            group: false,
            nsfw: false,
            category: false,
            category_id: None,
            category_name: None,
            voice: Vec::new(),
            unread: 0,
            mentions: 0,
            muted: false,
            kind: String::new(),
            parent: None,
            user_limit: None,
            locked: false,
            read_only: false,
            members: Vec::new(),
            collapsed: false,
            category_collapsed: false,
        }],
    );
    world.publish_selected(Some("discord:1:2"));
    world
}

fn menu_input(plugin: &PluginId) -> Request {
    Request::Input {
        plugin: plugin.clone(),
        input: yapfast_plugin_api::message::InputEvent::Menu {
            action: "wave".to_owned(),
            target: "2222".to_owned(),
            room: Some("discord:1:2".to_owned()),
            emoji: None,
        },
    }
}

/// A plugin a menu row starts while a conversation is open hears which one
/// first, as the `room_selected` it missed, marked as the start's.
#[test]
fn a_plugin_started_with_a_room_open_is_told_the_room_first() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), ROOM_KEEPER, b"not a real module");
    let (wake, _notices) = notice_channel();
    let shared = shared_with_world(directory.path(), wake, world_with_a_room());
    let (_session_directory, mut session, written, _inbound) = session_stub();

    runtime().block_on(session.on_command(&shared, menu_input(&plugin)));
    assert!(matches!(
        message(&next_frame(&written)),
        ToHelper::Activate { .. }
    ));
    let ToHelper::Event { events, .. } = message(&next_frame(&written)) else {
        panic!("the room comes before the click");
    };
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].kind, EventKind::RoomSelected);
    assert_eq!(events[0].room.as_deref(), Some("discord:1:2"));
    assert_eq!(events[0].payload["id"], "discord:1:2");
    assert_eq!(events[0].payload["server"], "1");
    assert_eq!(events[0].payload["start"], true);
    let ToHelper::Input { input, .. } = message(&next_frame(&written)) else {
        panic!("then the click");
    };
    assert!(matches!(
        input,
        yapfast_plugin_api::message::InputEvent::Menu { room: Some(room), .. } if room == "discord:1:2"
    ));
}

/// A plugin that may not hear of rooms isn't told one, and one a
/// `room_selected` itself starts hears that one alone.
#[test]
fn the_start_tells_only_who_may_hear_and_never_twice() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), ROOM_BLIND, b"not a real module");
    let (wake, _notices) = notice_channel();
    let shared = shared_with_world(directory.path(), wake, world_with_a_room());
    let (_session_directory, mut session, written, _inbound) = session_stub();
    runtime().block_on(session.on_command(&shared, menu_input(&plugin)));
    assert!(matches!(
        message(&next_frame(&written)),
        ToHelper::Activate { .. }
    ));
    assert!(
        matches!(message(&next_frame(&written)), ToHelper::Input { .. }),
        "no room for a plugin without servers.read"
    );

    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), ROOM_KEEPER, b"not a real module");
    let (wake, _notices) = notice_channel();
    let shared = shared_with_world(directory.path(), wake, world_with_a_room());
    let (_session_directory, mut session, written, _inbound) = session_stub();
    let mut moved = event(EventKind::RoomSelected, "");
    moved.room = Some("discord:1:3".to_owned());
    runtime().block_on(session.on_command(
        &shared,
        Request::Event {
            plugin,
            event: SharedEvent::new(moved).expect("it serializes"),
        },
    ));
    assert!(matches!(
        message(&next_frame(&written)),
        ToHelper::Activate { .. }
    ));
    let ToHelper::Event { events, .. } = message(&next_frame(&written)) else {
        panic!("the room it was started for");
    };
    assert_eq!(events[0].room.as_deref(), Some("discord:1:3"));
    assert!(
        written.recv_timeout(Duration::from_millis(50)).is_err(),
        "and not the room it is leaving"
    );
}

/// A person a plugin kept as `discord:<id>` or a mention is the one every
/// surface names by the bare id.
#[test]
fn a_call_takes_the_shapes_an_older_plugin_kept() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), READ_MANIFEST, b"not a real module");
    let (wake, _notices) = notice_channel();
    let shared = shared_with_world(directory.path(), wake, world_with_a_room());
    let (_session_directory, mut session, written, _inbound) = session_stub();
    for shape in ["1111", "discord:1111", "<@1111>", "<@!1111>"] {
        let answer = ask(
            &mut session,
            &written,
            &shared,
            &plugin,
            HostCall::new(
                call::method::PEOPLE_GET,
                serde_json::json!({ "person": shape }),
            )
            .expect("a call"),
        );
        let HostReturn::Ok(person) = answer else {
            panic!("{shape} is the account: {answer:?}");
        };
        assert_eq!(person["id"], "1111", "{shape}");
    }
}

/// A plugin with `startup.open` opens its room once without a click, as
/// Yapfast starts; a second time, or a plugin without it, needs a click.
#[test]
fn a_plugin_opens_its_room_once_as_yapfast_starts() {
    let open = |id: u64| HostCall {
        method: call::method::DISCORD_OPEN_ROOM.to_owned(),
        payload: serde_json::json!({ "room": format!("room-{id}") }),
    };
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(
        directory.path(),
        &action_manifest(&["startup.open"]),
        b"not a real module",
    );
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();
    runtime().block_on(async { session.on_call(&shared, 31, plugin.clone(), open(1)) });
    assert!(
        notices.recv_timeout(Duration::from_secs(2)).is_ok(),
        "the first open reaches the application"
    );
    runtime().block_on(async { session.on_call(&shared, 32, plugin.clone(), open(2)) });
    let (id, answer) = loop {
        let (id, answer) = returned(&next_frame(&written));
        if id == 32 {
            break (id, answer);
        }
    };
    assert_eq!(id, 32);
    assert!(
        matches!(&answer, HostReturn::Denied { reason } if reason.contains("click")),
        "only once: {answer:?}"
    );
}
