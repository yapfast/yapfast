//! The host calls of round 14: what the channel list, the panel beside the
//! conversation, voice, invites, folders and moderation take from a plugin.

use super::*;

use yapfast_plugin_api::call::{HostCall, HostReturn};

/// A plugin that marks rows in the channel list.
const MARKER: &str = r#"{"api":1,"id":"com.example.marker","name":"Marker","version":"1.0.0",
    "wasm":"plugin.wasm","permissions":{"capabilities":["channels.decorate"]}}"#;

/// The same plugin, without the capability.
const UNMARKED: &str = r#"{"api":1,"id":"com.example.marker","name":"Marker","version":"1.0.0",
    "wasm":"plugin.wasm","permissions":{"capabilities":[]}}"#;

fn mark(payload: serde_json::Value) -> HostCall {
    HostCall {
        method: call::method::UI_MARK_ROW.to_owned(),
        payload,
    }
}

/// `ui.mark_row` needs `channels.decorate`, checks what it is given whole, and
/// reaches the interface as one mark per row, the last one for a row winning;
/// `ui.clear_rows` takes a mark still waiting out with it.
#[test]
fn a_plugin_marks_a_channel_row_and_a_voice_persons_row() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), UNMARKED, b"not a real module");
    let (wake, _notices) = notice_channel();
    let bare = shared(directory.path(), wake);
    let (_session_directory, mut session, _written, _inbound) = session_stub();
    let room = "discord:1:2";
    let answer = session.answer(
        &bare,
        &plugin,
        mark(serde_json::json!({ "room": room, "tooltip": "hi" })),
    );
    assert!(
        matches!(&answer, HostReturn::Denied { reason } if reason.contains("channels.decorate")),
        "{answer:?}"
    );

    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), MARKER, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, _written, _inbound) = session_stub();
    for (payload, why) in [
        (serde_json::json!({ "room": "" }), "room"),
        (
            serde_json::json!({ "room": room, "badges": [{ "text": "" }] }),
            "badge",
        ),
        (
            serde_json::json!({ "room": room, "buttons": [{ "id": "x", "icon": "no-such" }] }),
            "icon",
        ),
        (
            serde_json::json!({ "room": room, "buttons": [{ "id": "", "icon": "play" }] }),
            "id",
        ),
        (
            serde_json::json!({ "room": room, "tooltip": "x".repeat(201) }),
            "tooltip",
        ),
    ] {
        let answer = session.answer(&shared, &plugin, mark(payload));
        assert!(
            matches!(&answer, HostReturn::Error { message } if message.contains(why)),
            "{why}: {answer:?}"
        );
    }
    let drawn = || answered(SlotDrawn::yes());
    assert_eq!(
        session.answer(
            &shared,
            &plugin,
            mark(serde_json::json!({ "room": room, "badges": [{ "text": "NEW" }] })),
        ),
        drawn()
    );
    // The same row again replaces what waited; a person's row is a row of
    // its own.
    assert_eq!(
        session.answer(
            &shared,
            &plugin,
            mark(serde_json::json!({
                "room": room,
                "badges": [{ "text": "HOT", "tone": "danger" }],
                "tooltip": "Busy\nall day",
                "hidden": true,
            })),
        ),
        drawn()
    );
    assert_eq!(
        session.answer(
            &shared,
            &plugin,
            mark(serde_json::json!({
                "room": "discord:1:3",
                "person": "42",
                "buttons": [{ "id": "join", "icon": "play", "label": "Join them" }],
            })),
        ),
        drawn()
    );
    assert_eq!(session.painting.drawn.len(), 2);
    session.paint(&shared, Instant::now());
    let marked: Vec<slots::Output> = std::iter::from_fn(|| notices.try_recv().ok())
        .filter_map(|notice| match notice {
            Notice::Slot(output @ slots::Output::MarkRow { .. }) => Some(output),
            _ => None,
        })
        .collect();
    assert_eq!(marked.len(), 2, "{marked:?}");
    let slots::Output::MarkRow {
        room: first,
        person: None,
        mark: Some(row),
        ..
    } = &marked[0]
    else {
        panic!("the channel's row: {:?}", marked[0]);
    };
    assert_eq!(first, room);
    assert!(row.hidden);
    assert_eq!(row.tooltip, "Busy\nall day");
    assert_eq!(row.badges[0].text, "HOT");
    let slots::Output::MarkRow {
        person: Some(person),
        mark: Some(row),
        ..
    } = &marked[1]
    else {
        panic!("the person's row: {:?}", marked[1]);
    };
    assert_eq!(person, "42");
    assert_eq!(row.buttons[0].id, "join");

    // A clear takes a mark still waiting out with it.
    assert_eq!(
        session.answer(
            &shared,
            &plugin,
            mark(serde_json::json!({ "room": room, "tooltip": "again" })),
        ),
        drawn()
    );
    assert_eq!(
        session.answer(
            &shared,
            &plugin,
            HostCall {
                method: call::method::UI_CLEAR_ROWS.to_owned(),
                payload: serde_json::json!({}),
            },
        ),
        drawn()
    );
    assert!(matches!(
        session.painting.drawn.as_slice(),
        [slots::Output::ClearRows { room: None, .. }]
    ));

    // The rows' slot takes marks, not a tree.
    let answer = session.answer(&shared, &plugin, slot_call("channel.rows", text_tree("no")));
    assert!(
        matches!(&answer, HostReturn::Denied { reason } if reason.contains("ui.mark_row")),
        "{answer:?}"
    );
}

/// Opening a room beside the conversation, and swapping it, move the window,
/// so each needs the person's click; closing it doesn't.
#[test]
fn showing_a_room_beside_needs_a_click_and_closing_it_doesnt() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(
        directory.path(),
        &action_manifest(&[]),
        b"not a real module",
    );
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();
    for (id, method, payload) in [
        (
            21,
            call::method::UI_OPEN_BESIDE,
            serde_json::json!({ "room": "room-1" }),
        ),
        (22, call::method::UI_SWAP_BESIDE, serde_json::json!({})),
    ] {
        let call = HostCall {
            method: method.to_owned(),
            payload,
        };
        runtime().block_on(async { session.on_call(&shared, id, plugin.clone(), call) });
        let (_, answer) = returned(&next_frame(&written));
        assert!(
            matches!(&answer, HostReturn::Denied { reason } if reason.contains("click")),
            "{method}: {answer:?}"
        );
    }
    assert!(notices.recv_timeout(Duration::from_millis(50)).is_err());
    let call = HostCall {
        method: call::method::UI_CLOSE_BESIDE.to_owned(),
        payload: serde_json::json!({}),
    };
    runtime().block_on(async { session.on_call(&shared, 23, plugin.clone(), call) });
    let notice = notices
        .recv_timeout(Duration::from_secs(2))
        .expect("closing reaches the application");
    assert!(
        matches!(&notice, Notice::Call { request, .. } if *request == AppCall::CloseBeside),
        "{notice:?}"
    );
}

/// A click on a sidebar row goes to the plugin whose manifest takes it, and
/// to no other; a plugin without the capability can't name one at all.
#[test]
fn a_row_click_is_taken_only_by_a_plugin_that_names_it() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(
        directory.path(),
        r#"{"api":1,"id":"com.example.split","name":"Split","version":"1.0.0",
            "wasm":"plugin.wasm","row_clicks":["ctrl","middle"],
            "permissions":{"capabilities":["channels.decorate"]}}"#,
        b"not a real module",
    );
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    assert_eq!(shared.row_click_taker("ctrl"), Some(plugin.clone()));
    assert_eq!(shared.row_click_taker("middle"), Some(plugin));
    assert_eq!(shared.row_click_taker("shift"), None);
    assert_eq!(shared.row_click_taker("plain"), None);
    assert!(
        yapfast_plugin_api::PluginManifest::parse(
            r#"{"api":1,"id":"com.example.split","name":"Split","version":"1.0.0",
                "wasm":"plugin.wasm","row_clicks":["ctrl"],
                "permissions":{"capabilities":[]}}"#
        )
        .is_err(),
        "row_clicks needs channels.decorate"
    );
    assert!(
        yapfast_plugin_api::PluginManifest::parse(
            r#"{"api":1,"id":"com.example.split","name":"Split","version":"1.0.0",
                "wasm":"plugin.wasm","row_clicks":["left"],
                "permissions":{"capabilities":["channels.decorate"]}}"#
        )
        .is_err(),
        "a plain click is never a plugin's"
    );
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

/// A notification's buttons are checked whole, and a notification with
/// buttons and no id still takes its clicks.
#[test]
fn a_notifications_buttons_are_checked_and_reach_the_application() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(
        directory.path(),
        &action_manifest(&["notifications"]),
        b"not a real module",
    );
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();
    let send = |buttons: serde_json::Value| HostCall {
        method: call::method::NOTIFY_SEND.to_owned(),
        payload: serde_json::json!({ "text": "Break time", "buttons": buttons }),
    };
    runtime().block_on(async {
        session.on_call(
            &shared,
            41,
            plugin.clone(),
            send(serde_json::json!([{ "id": "", "label": "Snooze" }])),
        );
    });
    let (_, answer) = returned(&next_frame(&written));
    assert!(matches!(answer, HostReturn::Error { .. }), "{answer:?}");
    runtime().block_on(async {
        session.on_call(
            &shared,
            42,
            plugin.clone(),
            send(serde_json::json!([{ "id": "snooze", "label": "Snooze" }])),
        );
    });
    let notice = notices
        .recv_timeout(Duration::from_secs(2))
        .expect("the notification reaches the application");
    let Notice::Call {
        request: AppCall::Notify { click, buttons, .. },
        ..
    } = notice
    else {
        panic!("a notification: {notice:?}");
    };
    assert!(click.is_some(), "a button's press must reach the plugin");
    assert_eq!(buttons, vec![("snooze".to_owned(), "Snooze".to_owned())]);
}

/// Words a decoration shows as other words reach the interface only from a
/// plugin with `messages.filter` (and `messages.read`, as any words do).
#[test]
fn a_decoration_replaces_words_only_with_messages_filter() {
    for (capabilities, kept) in [
        (r#"["messages.read"]"#, false),
        (r#"["messages.read","messages.filter"]"#, true),
    ] {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let plugin = installed(
            directory.path(),
            &format!(
                r#"{{"api":1,"id":"com.example.clean","name":"Clean","version":"1.0.0",
                    "wasm":"plugin.wasm","activation":{{"on":["decorate"]}},
                    "permissions":{{"capabilities":{capabilities}}}}}"#
            ),
            b"not a real module",
        );
        let (wake, notices) = notice_channel();
        let shared = shared(directory.path(), wake);
        let (_session_directory, mut session, _written, _inbound) = session_stub();
        session.on_decorated(
            &shared,
            &plugin,
            "message-1",
            None,
            slots::Hidden::default(),
            crate::bridge::session_decorate::Said {
                blur_label: String::new(),
                annotation: None,
                marks: None,
                author: None,
                pictures: None,
                tooltips: None,
                emoji: None,
                replace: Some(serde_json::json!([{ "from": "teh", "to": "the" }])),
                reactions: None,
                hide_links: None,
                sticker_links: None,
            },
        );
        session.paint(&shared, Instant::now());
        let replaced =
            std::iter::from_fn(|| notices.try_recv().ok()).find_map(|notice| match notice {
                Notice::Slot(slots::Output::Decorate { inline, .. }) => Some(inline.replace),
                _ => None,
            });
        assert_eq!(
            replaced.unwrap_or_default().len(),
            usize::from(kept),
            "{capabilities}"
        );
    }
}

/// Links whose previews a decoration hides, or shows as stickers (as
/// FakeNitro does for an emoji's or a sticker's link), reach the interface
/// only from a plugin with `messages.filter`, and a link that isn't a web
/// address is refused.
#[test]
fn a_decoration_names_links_only_with_messages_filter() {
    for (capabilities, kept) in [
        (r#"["messages.read"]"#, false),
        (r#"["messages.read","messages.filter"]"#, true),
    ] {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let plugin = installed(
            directory.path(),
            &format!(
                r#"{{"api":1,"id":"com.example.fake","name":"Fake","version":"1.0.0",
                    "wasm":"plugin.wasm","activation":{{"on":["decorate"]}},
                    "permissions":{{"capabilities":{capabilities}}}}}"#
            ),
            b"not a real module",
        );
        let (wake, notices) = notice_channel();
        let shared = shared(directory.path(), wake);
        let (_session_directory, mut session, _written, _inbound) = session_stub();
        session.on_decorated(
            &shared,
            &plugin,
            "message-1",
            None,
            slots::Hidden::default(),
            crate::bridge::session_decorate::Said {
                blur_label: String::new(),
                annotation: None,
                marks: None,
                author: None,
                pictures: None,
                tooltips: None,
                emoji: None,
                replace: None,
                reactions: None,
                hide_links: Some(serde_json::json!([
                    "https://cdn.discordapp.com/emojis/1.webp?size=48&name=pog"
                ])),
                sticker_links: Some(serde_json::json!(["not a link"])),
            },
        );
        session.paint(&shared, Instant::now());
        let inline =
            std::iter::from_fn(|| notices.try_recv().ok()).find_map(|notice| match notice {
                Notice::Slot(slots::Output::Decorate { inline, .. }) => Some(inline),
                _ => None,
            });
        let (hidden, stickers) = inline
            .map(|inline| (inline.hide_links.len(), inline.sticker_links.len()))
            .unwrap_or_default();
        assert_eq!(hidden, usize::from(kept), "{capabilities}");
        assert_eq!(stickers, 0, "a link that isn't a web address is refused");
    }
}
