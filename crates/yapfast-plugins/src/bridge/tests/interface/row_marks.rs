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
    let (_directory, plugin, bare, _notices) = setup(UNMARKED);
    let mut session = session_stub().0;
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

    let (_directory, plugin, shared, notices) = setup(MARKER);
    let mut session = session_stub().0;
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
    let marked: Vec<slots::Output> = notices
        .try_iter()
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

const ROWS_MODIFY: &str = r#"{"api":1,"id":"com.example.rows","name":"Rows","version":"1.0.0",
    "wasm":"plugin.wasm","permissions":{"capabilities":["channels.decorate","ui.modify"]}}"#;

/// The mark the interface is handed for a `ui.mark_row` call.
fn marked(
    manifest: &str,
    payload: serde_json::Value,
) -> Result<Option<slots::RowMark>, HostReturn> {
    let (_directory, plugin, shared, notices) = setup(manifest);
    let mut session = session_stub().0;
    let answer = session.answer(&shared, &plugin, mark(payload));
    if matches!(answer, HostReturn::Denied { .. } | HostReturn::Error { .. }) {
        return Err(answer);
    }
    assert_eq!(answer, answered(SlotDrawn::yes()));
    session.paint(&shared, Instant::now());
    Ok(notices
        .try_iter()
        .find_map(|notice| match notice {
            Notice::Slot(slots::Output::MarkRow { mark, .. }) => Some(mark),
            _ => None,
        })
        .expect("the mark or its removal"))
}

#[test]
fn changing_row_order_name_colour_or_section_requires_ui_modify() {
    for payload in [
        serde_json::json!({"room":"discord:@me:5", "order":0}),
        serde_json::json!({"room":"discord:1:2", "name":"general-chat"}),
        serde_json::json!({"room":"discord:1:2", "colour":"#ff0000"}),
        serde_json::json!({"room":"discord:1:2", "section":"Work"}),
    ] {
        let denied = marked(MARKER, payload.clone()).expect_err("requires ui.modify");
        assert!(
            matches!(&denied, HostReturn::Denied { reason } if reason.contains("ui.modify")),
            "{payload}: {denied:?}"
        );
    }
    let dm = marked(
        ROWS_MODIFY,
        serde_json::json!({
            "room":"discord:@me:5", "order":-2, "section":" Work ", "section_colour":"#ff8800"
        }),
    )
    .unwrap()
    .expect("a DM mark");
    assert_eq!(dm.order, Some(-2));
    assert_eq!(dm.section.as_deref(), Some("Work"));
    assert_eq!(dm.section_colour, Some(0xff8800));

    let row = marked(ROWS_MODIFY, serde_json::json!({
        "room":"discord:1:2", "colour":"#1E90FF", "section":" Work ", "muted":true, "name":"general-chat"
    })).unwrap().expect("a channel mark");
    assert_eq!(row.name.as_deref(), Some("general-chat"));
    assert_eq!(row.colour, Some(0x1e90ff));
    assert_eq!(row.section.as_deref(), Some("Work"));
    assert!(row.muted);
}

#[test]
fn channels_decorate_allows_a_trimmed_line_and_muting() {
    let room = "discord:@me:5";
    let row = marked(
        MARKER,
        serde_json::json!({"room":room,"line":"  see you at 5  "}),
    )
    .unwrap()
    .expect("a line");
    assert_eq!(row.line.as_deref(), Some("see you at 5"));
    let muted = marked(MARKER, serde_json::json!({"room":room,"muted":true}))
        .unwrap()
        .expect("a muted row");
    assert!(muted.muted && muted.colour.is_none());
    assert_eq!(
        marked(
            ROWS_MODIFY,
            serde_json::json!({"room":"discord:1:2","muted":false})
        )
        .unwrap(),
        None
    );
}

#[test]
fn malformed_row_marks_are_rejected_before_painting() {
    let room = "discord:@me:5";
    for (manifest, payload, why) in [
        (
            MARKER,
            serde_json::json!({"room":room,"line":"x".repeat(129)}),
            "longer",
        ),
        (
            MARKER,
            serde_json::json!({"room":room,"line":"two\nlines"}),
            "one line",
        ),
        (
            ROWS_MODIFY,
            serde_json::json!({"room":room,"colour":"red"}),
            "#rrggbb",
        ),
        (
            ROWS_MODIFY,
            serde_json::json!({"room":room,"section":"s".repeat(call::MarkRow::SECTION_CHARS + 1)}),
            "32",
        ),
        (
            ROWS_MODIFY,
            serde_json::json!({"room":room,"section":"Work","section_colour":"orange"}),
            "#rrggbb",
        ),
    ] {
        let error = marked(manifest, payload.clone()).expect_err("invalid row mark");
        assert!(
            matches!(&error, HostReturn::Error { message } if message.contains(why)),
            "{payload}: {error:?}"
        );
    }
}
