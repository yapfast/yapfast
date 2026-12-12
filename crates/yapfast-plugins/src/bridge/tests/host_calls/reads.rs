use super::voice::voice_call;
use super::*;

/// A plugin that may read pictures, and nothing else.
pub(super) const READER_MANIFEST: &str = r#"{"api":1,"id":"com.example.reader","name":"Reader",
        "version":"1.0.0","wasm":"plugin.wasm",
        "permissions":{"capabilities":["media.read"]}}"#;

/// A picture store with one picture in it, which is what `media.get` reads.
pub(super) struct HeldPicture;

impl crate::media::Pictures for HeldPicture {
    fn bytes(&self, url: &str) -> Option<Vec<u8>> {
        (url == "https://cdn.example.test/a.png").then(|| b"hello".to_vec())
    }
}

#[test]
fn a_read_is_answered_from_what_the_application_published() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), READ_MANIFEST, b"not a real module");
    let (wake, _notices) = notice_channel();
    let world = Arc::new(StubWorld::new());
    let shared = shared_with_world(directory.path(), wake, Arc::clone(&world));
    let (_session_directory, mut session, written, _inbound) = session_stub();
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
fn a_kept_picture_comes_back_to_the_plugin_that_may_read_it() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let ids = install_all(directory.path(), &[READER_MANIFEST, HOOK_MANIFEST]);
    let (plugin, readerless) = (ids[0].clone(), ids[1].clone());
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    *shared.pictures.lock().expect("the store lock") = Some(Arc::new(HeldPicture));
    let (_session_directory, mut session, written, _inbound) = session_stub();

    let kept = ask(
        &mut session,
        &written,
        &shared,
        &plugin,
        HostCall::new(
            call::method::MEDIA_GET,
            MediaGet {
                url: "https://cdn.example.test/a.png".to_owned(),
            },
        )
        .expect("a call"),
    );
    let HostReturn::Ok(value) = kept else {
        panic!("a kept picture is an answer: {kept:?}");
    };
    assert_eq!(value["bytes"], 5);
    assert_eq!(value["bytes_base64"], "aGVsbG8=");

    // The same call without `media.read` is denied by the name of what it
    // needs, and the store is never asked.
    let denied = ask(
        &mut session,
        &written,
        &shared,
        &readerless,
        HostCall::new(
            call::method::MEDIA_GET,
            MediaGet {
                url: "https://cdn.example.test/a.png".to_owned(),
            },
        )
        .expect("a call"),
    );
    let HostReturn::Denied { reason } = denied else {
        panic!("a picture without its capability is denied: {denied:?}");
    };
    assert!(reason.contains("media.read"), "{reason}");
}

#[test]
fn a_picture_nobody_keeps_says_so_rather_than_being_fetched() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), READER_MANIFEST, b"not a real module");
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    *shared.pictures.lock().expect("the store lock") = Some(Arc::new(HeldPicture));
    let (_session_directory, mut session, written, _inbound) = session_stub();

    let missing = ask(
        &mut session,
        &written,
        &shared,
        &plugin,
        HostCall::new(
            call::method::MEDIA_GET,
            MediaGet {
                url: "https://cdn.example.test/b.png".to_owned(),
            },
        )
        .expect("a call"),
    );
    let HostReturn::Error { message } = missing else {
        panic!("a picture nobody keeps says why: {missing:?}");
    };
    assert!(message.contains("never asks the network"), "{message}");
}

#[test]
fn a_read_without_its_capability_is_denied_by_the_name_of_what_it_needs() {
    use serde_json::json;

    let directory = tempfile::tempdir().expect("a temporary directory");
    let manifest = r#"{"api":1,"id":"com.example.plain","name":"Plain","version":"1.0.0",
            "wasm":"plugin.wasm"}"#;
    let plugin = installed(directory.path(), manifest, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();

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

/// A message or history of a Discord conversation the window doesn't hold is
/// asked of Discord rather than refused.
#[test]
fn history_of_another_conversation_is_asked_of_discord() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(
        directory.path(),
        r#"{"api":1,"id":"com.example.logger","name":"Logger","version":"1.0.0",
            "wasm":"plugin.wasm","permissions":{"capabilities":["messages.read"]}}"#,
        b"not a real module",
    );
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let answer = voice_call(
        &shared,
        &plugin,
        call::method::MESSAGES_HISTORY,
        serde_json::json!({ "room": "discord:1:9", "before": "d:55", "limit": 20 }),
    );
    assert!(matches!(answer, HostReturn::Pending { .. }), "{answer:?}");
    let handed = notices
        .try_iter()
        .find_map(|notice| match notice {
            Notice::Call { request, .. } => Some(request),
            _ => None,
        })
        .expect("handed to the application");
    assert_eq!(
        handed,
        AppCall::Messages {
            room: "discord:1:9".into(),
            message: None,
            before: Some("d:55".into()),
            after: None,
            limit: Some(20),
        }
    );
}

/// Runs one call through a session's whole path, as voice's `ask` does.
fn ask_through(
    shared: &Arc<Shared>,
    plugin: &PluginId,
    method: &str,
    payload: serde_json::Value,
) -> HostReturn {
    let (_session_directory, mut session, written, _inbound) = session_stub();
    let call = HostCall {
        method: method.to_owned(),
        payload,
    };
    runtime().block_on(async { session.on_call(shared, 9, plugin.clone(), call) });
    match written.recv_timeout(Duration::from_millis(100)) {
        Ok(frame) => returned(&frame).1,
        Err(_) => HostReturn::Pending {
            tag: "waiting".into(),
        },
    }
}

/// `messages.history` with `after` pages forward from a message, which
/// Discord answers; `after` with `before` is refused, as is `after` in a
/// conversation that isn't Discord's.
#[test]
fn history_after_a_message_is_asked_of_discord() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(
        directory.path(),
        r#"{"api":1,"id":"com.example.jump","name":"Jump","version":"1.0.0",
            "wasm":"plugin.wasm","permissions":{"capabilities":["messages.read"]}}"#,
        b"not a real module",
    );
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let answer = ask_through(
        &shared,
        &plugin,
        call::method::MESSAGES_HISTORY,
        serde_json::json!({ "room": "discord:1:9", "after": "0", "limit": 1 }),
    );
    assert!(matches!(answer, HostReturn::Pending { .. }), "{answer:?}");
    let handed = notices.try_iter().find_map(|notice| match notice {
        Notice::Call { request, .. } => Some(request),
        _ => None,
    });
    assert_eq!(
        handed,
        Some(AppCall::Messages {
            room: "discord:1:9".into(),
            message: None,
            before: None,
            after: Some("0".into()),
            limit: Some(1),
        })
    );
    for payload in [
        serde_json::json!({ "room": "discord:1:9", "after": "0", "before": "d:5" }),
        serde_json::json!({ "room": "!room:matrix.org", "after": "0" }),
    ] {
        let answer = ask_through(&shared, &plugin, call::method::MESSAGES_HISTORY, payload);
        assert!(matches!(answer, HostReturn::Error { .. }), "{answer:?}");
    }
}
