use super::*;

/// A plugin that may read pictures, and nothing else.
const READER_MANIFEST: &str = r#"{"api":1,"id":"com.example.reader","name":"Reader",
        "version":"1.0.0","wasm":"plugin.wasm",
        "permissions":{"capabilities":["media.read"]}}"#;

/// A picture store with one picture in it, which is what `media.get` reads.
struct HeldPicture;

impl crate::media::Pictures for HeldPicture {
    fn bytes(&self, url: &str) -> Option<Vec<u8>> {
        (url == "https://cdn.example.test/a.png").then(|| b"hello".to_vec())
    }
}

#[test]
fn a_read_is_answered_from_what_the_application_published() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), READ_MANIFEST);
    let (wake, _notices) = notice_channel();
    let world = Arc::new(StubWorld::new());
    let shared = shared_with_world(directory.path(), wake, Arc::clone(&world));
    let (mut session, written, _inbound) = session_stub();
    world.publish_account(
        Some("person-1"),
        Some("Ann"),
        Some("ann"),
        None,
        Some("online"),
        true,
    );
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
    world.publish_timeline(
        "discord:1:2",
        vec![yapfast_plugin_api::event::MessageView {
            id: "message-1".to_owned(),
            room: "discord:1:2".to_owned(),
            author: yapfast_plugin_api::event::PersonView {
                id: "person-2".to_owned(),
                name: "Bo".to_owned(),
                display_name: None,
                own: false,
                bot: false,
                avatar: None,
            },
            body: "hello".to_owned(),
            body_raw: "hello".to_owned(),
            at: 1_700_000_000_000,
            edited: false,
            deleted: false,
            attachments: Vec::new(),
            reply_to: None,
            mentions_me: false,
            pinned: false,
            webhook: false,
            stickers: Vec::new(),
            flags: 0,
            embeds: Vec::new(),
        }],
    );

    // `app.version` is the program's own, which only it knows.
    let app = ask(
        &mut session,
        &written,
        &shared,
        &plugin,
        HostCall::new(call::method::APP_VERSION, serde_json::json!({})).expect("a call"),
    );
    let HostReturn::Ok(answer) = app else {
        panic!("`app.version` answers: {app:?}");
    };
    assert_eq!(answer["version"], "0.0.0");

    let me = ask(
        &mut session,
        &written,
        &shared,
        &plugin,
        HostCall::new(call::method::ACCOUNT_ME, serde_json::json!({})).expect("a call"),
    );
    let HostReturn::Ok(me) = me else {
        panic!("`account.me` answers: {me:?}");
    };
    assert_eq!(me["name"], "Ann");

    let rooms = ask(
        &mut session,
        &written,
        &shared,
        &plugin,
        HostCall::new(call::method::ROOMS_LIST, RoomsList { limit: Some(5) }).expect("a call"),
    );
    let HostReturn::Ok(rooms) = rooms else {
        panic!("`rooms.list` answers: {rooms:?}");
    };
    assert_eq!(rooms[0]["name"], "general");

    let selected = ask(
        &mut session,
        &written,
        &shared,
        &plugin,
        HostCall::new(call::method::ROOMS_SELECTED, serde_json::json!({})).expect("a call"),
    );
    assert_eq!(
        selected,
        HostReturn::Ok(serde_json::json!({
            "id": "discord:1:2",
            "name": "general",
            "network": "discord",
            "server": "1",
            "nsfw": false,
            "dm": false,
        }))
    );

    let history = ask(
        &mut session,
        &written,
        &shared,
        &plugin,
        HostCall::new(
            call::method::MESSAGES_HISTORY,
            MessageHistory {
                room: "discord:1:2".to_owned(),
                before: None,
                after: None,
                limit: None,
            },
        )
        .expect("a call"),
    );
    let HostReturn::Ok(history) = history else {
        panic!("`messages.history` answers: {history:?}");
    };
    assert_eq!(history[0]["body"], "hello");
    assert_eq!(history[0]["at"], 1_700_000_000_000_u64);
}

#[test]
fn media_reads_require_permission_and_only_return_cached_pictures() {
    let directory = tempfile::tempdir().unwrap();
    let ids = install_all(directory.path(), &[READER_MANIFEST, HOOK_MANIFEST]);
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    *shared.pictures.lock().unwrap() = Some(Arc::new(HeldPicture));
    let (mut session, written, _inbound) = session_stub();
    let mut read = |plugin: &PluginId, name: &str| {
        let request = MediaGet {
            url: format!("https://cdn.example.test/{name}.png"),
        };
        ask(
            &mut session,
            &written,
            &shared,
            plugin,
            HostCall::new(call::method::MEDIA_GET, request).unwrap(),
        )
    };
    let HostReturn::Ok(value) = read(&ids[0], "a") else {
        panic!("a cached picture should be returned");
    };
    assert_eq!(value["bytes"], 5);
    assert_eq!(value["bytes_base64"], "aGVsbG8=");
    refused_for(&read(&ids[1], "a"), "media.read");
    let HostReturn::Error { message } = read(&ids[0], "b") else {
        panic!("a cache miss must not fetch the picture");
    };
    assert!(message.contains("never asks the network"), "{message}");
}

#[test]
fn a_read_without_its_capability_is_denied_by_the_name_of_what_it_needs() {
    use serde_json::json;

    let manifest = r#"{"api":1,"id":"com.example.plain","name":"Plain","version":"1.0.0",
            "wasm":"plugin.wasm"}"#;
    let (_directory, plugin, shared, notices) = setup(manifest);
    let (mut session, written, _inbound) = session_stub();

    // Local reads and reads that would go out to Discord must both be denied.
    for (method, payload, capability) in [
        (call::method::STORAGE_GET, json!({"key": "seen"}), "storage"),
        (call::method::ROOMS_LIST, json!({}), "servers.read"),
        (
            call::method::PEOPLE_GET,
            json!({"person": "person-2"}),
            "people.read",
        ),
        (
            call::method::MESSAGES_GET,
            json!({"room": "discord:1:2", "message": "d:5"}),
            "messages.read",
        ),
        (
            call::method::MESSAGES_HISTORY,
            json!({"room": "discord:1:2"}),
            "messages.read",
        ),
    ] {
        let request = HostCall::new(method, payload).expect("a call");
        let answer = ask(&mut session, &written, &shared, &plugin, request);
        let HostReturn::Denied { reason } = answer else {
            panic!("{method} should need {capability}: {answer:?}");
        };
        assert!(reason.contains(capability), "{method}: {reason}");
    }
    assert!(
        !notices
            .try_iter()
            .any(|notice| matches!(notice, Notice::Call { .. }))
    );
}

#[test]
fn history_forwards_one_discord_cursor_and_rejects_invalid_combinations() {
    let (_directory, plugin, shared, notices) = setup(&action_manifest(&["messages.read"]));
    let room = "discord:1:9";
    for (payload, before, after, limit) in [
        (
            serde_json::json!({"room":room,"before":"d:55","limit":20}),
            Some("d:55"),
            None,
            20,
        ),
        (
            serde_json::json!({"room":room,"after":"0","limit":1}),
            None,
            Some("0"),
            1,
        ),
    ] {
        let answer = call_host(&shared, &plugin, call::method::MESSAGES_HISTORY, payload);
        assert!(matches!(answer, HostReturn::Pending { .. }), "{answer:?}");
        assert_eq!(
            told(&notices).0,
            [AppCall::Messages {
                room: room.into(),
                message: None,
                before: before.map(str::to_owned),
                after: after.map(str::to_owned),
                limit: Some(limit),
            }]
        );
    }
    for payload in [
        serde_json::json!({ "room": "discord:1:9", "after": "0", "before": "d:5" }),
        serde_json::json!({ "room": "!room:matrix.org", "after": "0" }),
    ] {
        let answer = call_host(&shared, &plugin, call::method::MESSAGES_HISTORY, payload);
        assert!(matches!(answer, HostReturn::Error { .. }), "{answer:?}");
    }
    assert!(told(&notices).0.is_empty());
}
