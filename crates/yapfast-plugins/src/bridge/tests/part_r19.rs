//! Round 19's calls, answered by the bridge.

use super::super::more_calls::{self, MoreCall};
use super::*;
use yapfast_plugin_api::capability::Capability;

/// `people.platforms` takes ids bare or `discord:`, at most 200, needs
/// `people.read`, and Discord answers it later.
#[test]
fn platforms_are_asked_by_bare_id_and_need_people_read() {
    let request = HostCall::new(
        call::method::PEOPLE_PLATFORMS,
        serde_json::json!({ "people": ["discord:1", "2"] }),
    )
    .expect("a call");
    let parsed = more_calls::parse(call::method::PEOPLE_PLATFORMS, &request).expect("it parses");
    assert_eq!(
        parsed,
        MoreCall::PeoplePlatforms(call::PeoplePlatforms {
            people: vec!["1".into(), "2".into()],
        })
    );
    assert_eq!(parsed.capability(), Some(Capability::PeopleRead));
    assert!(parsed.answered_later());
    let many: Vec<String> = (0..=call::PeoplePlatforms::MOST)
        .map(|n| n.to_string())
        .collect();
    let request = HostCall::new(
        call::method::PEOPLE_PLATFORMS,
        serde_json::json!({ "people": many }),
    )
    .expect("a call");
    assert!(more_calls::parse(call::method::PEOPLE_PLATFORMS, &request).is_err());
}

/// A plugin that marks rows, and one that may also change Yapfast's lists.
const ROWS: &str = r#"{"api":1,"id":"com.example.rows","name":"Rows","version":"1.0.0",
    "wasm":"plugin.wasm","permissions":{"capabilities":["channels.decorate"]}}"#;
const ROWS_MODIFY: &str = r#"{"api":1,"id":"com.example.rows","name":"Rows","version":"1.0.0",
    "wasm":"plugin.wasm","permissions":{"capabilities":["channels.decorate","ui.modify"]}}"#;

fn mark_row(payload: serde_json::Value) -> HostCall {
    HostCall {
        method: call::method::UI_MARK_ROW.to_owned(),
        payload,
    }
}

/// A row's `order` sorts the DM list, which changes Yapfast's own list and so
/// needs `ui.modify`; with it the order reaches the interface.
#[test]
fn a_rows_order_needs_ui_modify() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), ROWS, b"not a real module");
    let (wake, _notices) = notice_channel();
    let bare = shared(directory.path(), wake);
    let (_session_directory, mut session, _written, _inbound) = session_stub();
    let answer = session.answer(
        &bare,
        &plugin,
        mark_row(serde_json::json!({ "room": "discord:@me:5", "order": 0 })),
    );
    assert!(
        matches!(&answer, HostReturn::Denied { reason } if reason.contains("ui.modify")),
        "{answer:?}"
    );

    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), ROWS_MODIFY, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, _written, _inbound) = session_stub();
    assert_eq!(
        session.answer(
            &shared,
            &plugin,
            mark_row(serde_json::json!({ "room": "discord:@me:5", "order": -2 })),
        ),
        answered(SlotDrawn::yes())
    );
    session.paint(&shared, Instant::now());
    let order = std::iter::from_fn(|| notices.try_recv().ok()).find_map(|notice| match notice {
        Notice::Slot(slots::Output::MarkRow {
            mark: Some(mark), ..
        }) => mark.order,
        _ => None,
    });
    assert_eq!(order, Some(-2));
}

/// A row's `name` needs `ui.modify` as its order does; a `line` is the
/// plugin's own words and needs only `channels.decorate`, one line of at
/// most 128 characters.
#[test]
fn a_rows_name_needs_ui_modify_and_its_line_is_one_line() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), ROWS, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, _written, _inbound) = session_stub();
    let answer = session.answer(
        &shared,
        &plugin,
        mark_row(serde_json::json!({ "room": "discord:1:2", "name": "general-chat" })),
    );
    assert!(
        matches!(&answer, HostReturn::Denied { reason } if reason.contains("ui.modify")),
        "{answer:?}"
    );
    for (line, why) in [
        ("x".repeat(129), "longer"),
        ("two\nlines".to_owned(), "one line"),
    ] {
        let answer = session.answer(
            &shared,
            &plugin,
            mark_row(serde_json::json!({ "room": "discord:@me:5", "line": line })),
        );
        assert!(
            matches!(&answer, HostReturn::Error { message } if message.contains(why)),
            "{why}: {answer:?}"
        );
    }
    assert_eq!(
        session.answer(
            &shared,
            &plugin,
            mark_row(serde_json::json!({ "room": "discord:@me:5", "line": "  see you at 5  " })),
        ),
        answered(SlotDrawn::yes())
    );
    session.paint(&shared, Instant::now());
    let line = std::iter::from_fn(|| notices.try_recv().ok()).find_map(|notice| match notice {
        Notice::Slot(slots::Output::MarkRow {
            mark: Some(mark), ..
        }) => mark.line,
        _ => None,
    });
    assert_eq!(line.as_deref(), Some("see you at 5"));
}

/// Runs one call through a session's whole path, as part_18's `ask` does.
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

/// `ui.link_options` needs `ui.modify`, and the application answers it.
#[test]
fn link_options_need_ui_modify() {
    let request = HostCall::new(
        call::method::UI_LINK_OPTIONS,
        serde_json::json!({ "ask_masked": false }),
    )
    .expect("a call");
    let parsed = more_calls::parse(call::method::UI_LINK_OPTIONS, &request).expect("it parses");
    assert_eq!(
        parsed,
        MoreCall::UiLinkOptions(call::UiLinkOptions {
            ask_masked: Some(false),
        })
    );
    assert_eq!(parsed.capability(), Some(Capability::UiModify));
    assert!(!parsed.answered_later());
}
