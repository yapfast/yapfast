use super::*;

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

/// The mark the interface is handed for a `ui.mark_row` call.
fn marked(manifest: &str, payload: serde_json::Value) -> Result<Option<slots::RowMark>, String> {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), manifest, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, _written, _inbound) = session_stub();
    match session.answer(&shared, &plugin, mark_row(payload)) {
        HostReturn::Denied { reason } | HostReturn::Error { message: reason } => {
            return Err(reason);
        }
        _ => {}
    }
    session.paint(&shared, Instant::now());
    Ok(std::iter::from_fn(|| notices.try_recv().ok())
        .find_map(|notice| match notice {
            Notice::Slot(slots::Output::MarkRow { mark, .. }) => Some(mark),
            _ => None,
        })
        .flatten())
}

/// A row's `colour` and `section` change Yapfast's own list and need
/// `ui.modify`; `muted` is the plugin's own look for the row and doesn't. A
/// colour is `#rrggbb`, a section one line of at most 32 characters.
#[test]
fn a_rows_colour_and_section_need_ui_modify_and_muted_does_not() {
    let room = "discord:1:2";
    let denied = marked(
        ROWS,
        serde_json::json!({ "room": room, "colour": "#ff0000" }),
    );
    assert!(
        denied.as_ref().is_err_and(|why| why.contains("ui.modify")),
        "{denied:?}"
    );
    let denied = marked(ROWS, serde_json::json!({ "room": room, "section": "Work" }));
    assert!(
        denied.as_ref().is_err_and(|why| why.contains("ui.modify")),
        "{denied:?}"
    );
    let muted = marked(ROWS, serde_json::json!({ "room": room, "muted": true }))
        .expect("muted needs only channels.decorate")
        .expect("a mark");
    assert!(muted.muted && muted.colour.is_none());

    let mark = marked(
        ROWS_MODIFY,
        serde_json::json!({ "room": room, "colour": "#1E90FF", "section": " Work ", "muted": true }),
    )
    .expect("allowed")
    .expect("a mark");
    assert_eq!(mark.colour, Some(0x1e90ff));
    assert_eq!(mark.section.as_deref(), Some("Work"));
    assert!(mark.muted);

    let bad = marked(
        ROWS_MODIFY,
        serde_json::json!({ "room": room, "colour": "red" }),
    );
    assert!(
        bad.as_ref().is_err_and(|why| why.contains("#rrggbb")),
        "{bad:?}"
    );
    let long = "s".repeat(call::MarkRow::SECTION_CHARS + 1);
    let bad = marked(
        ROWS_MODIFY,
        serde_json::json!({ "room": room, "section": long }),
    );
    assert!(bad.as_ref().is_err_and(|why| why.contains("32")), "{bad:?}");
    // Nothing at all is the mark taken away.
    assert_eq!(
        marked(
            ROWS_MODIFY,
            serde_json::json!({ "room": room, "muted": false })
        )
        .expect("fine"),
        None
    );
}

/// A section's heading takes a colour (`section_colour`, `#rrggbb`), kept on
/// the mark for the window to draw the heading in.
#[test]
fn a_dm_sections_heading_takes_a_colour() {
    let room = "discord:@me:7";
    let mark = marked(
        ROWS_MODIFY,
        serde_json::json!({ "room": room, "section": "Work", "section_colour": "#ff8800" }),
    )
    .expect("fine")
    .expect("a mark");
    assert_eq!(mark.section.as_deref(), Some("Work"));
    assert_eq!(mark.section_colour, Some(0xff8800));
    let bad = marked(
        ROWS_MODIFY,
        serde_json::json!({ "room": room, "section": "Work", "section_colour": "orange" }),
    );
    assert!(
        bad.as_ref().is_err_and(|why| why.contains("#rrggbb")),
        "{bad:?}"
    );
}
