//! Round 14b's calls, answered by the bridge: marks on the rail's places
//! and the friends page's rows.

use super::*;
use crate::places::PlaceKind;

const MARKER: &str = r#"{"api":1,"id":"com.example.marker","name":"Marker",
    "version":"1.0.0","wasm":"plugin.wasm",
    "rail_items":[{"label":"Friends online","action":"online"}]}"#;

fn mark(payload: serde_json::Value) -> HostCall {
    HostCall::new(call::method::UI_MARK_PLACE, payload).expect("a call")
}

#[test]
fn a_plugin_badges_the_rail_and_needs_ui_modify_to_change_it() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), MARKER, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, _written, _inbound) = session_stub();

    let yes = HostReturn::Ok(serde_json::Value::Bool(true));
    let badge = serde_json::json!({
        "place": "server", "id": "discord:1",
        "badges": [{ "text": "3", "tone": "accent" }], "tooltip": "3 online"
    });
    assert_eq!(session.answer(&shared, &plugin, mark(badge)), yes);
    let own = serde_json::json!({ "place": "rail_item", "id": "online", "name": "3 online" });
    assert!(
        matches!(session.answer(&shared, &plugin, mark(own)), HostReturn::Error { message } if message.contains("ui.modify")),
        "a label is a change of Yapfast's list"
    );
    let home_badge = serde_json::json!({ "place": "home", "badges": [{ "text": "…" }] });
    assert_eq!(session.answer(&shared, &plugin, mark(home_badge)), yes);
    for (wrong, why) in [
        (
            serde_json::json!({ "place": "channel", "id": "x" }),
            "no such place",
        ),
        (
            serde_json::json!({ "place": "home", "id": "x" }),
            "home takes no id",
        ),
        (
            serde_json::json!({ "place": "server" }),
            "a server needs its id",
        ),
        (
            serde_json::json!({ "place": "rail_item", "id": "theirs", "badges": [{ "text": "1" }] }),
            "not its rail button",
        ),
        (
            serde_json::json!({ "place": "friend", "id": "p", "badges": [{}] }),
            "an empty badge",
        ),
    ] {
        assert!(
            matches!(
                session.answer(&shared, &plugin, mark(wrong)),
                HostReturn::Error { .. }
            ),
            "{why}"
        );
    }
    let clear = HostCall::new(
        call::method::UI_CLEAR_PLACES,
        serde_json::json!({ "place": "home" }),
    )
    .expect("a call");
    assert_eq!(session.answer(&shared, &plugin, clear), yes);
    session.paint(&shared, Instant::now());
    let outputs: Vec<slots::Output> = std::iter::from_fn(|| notices.try_recv().ok())
        .filter_map(|notice| match notice {
            Notice::Slot(output) => Some(output),
            _ => None,
        })
        .collect();
    assert!(outputs.iter().any(|output| matches!(
        output,
        slots::Output::MarkPlace { kind: PlaceKind::Server, id, mark: Some(mark), .. }
            if id == "discord:1" && mark.badges[0].text == "3" && mark.tooltip == "3 online"
    )));
    assert!(outputs.iter().any(|output| matches!(
        output,
        slots::Output::ClearPlaces {
            kind: Some(PlaceKind::Home),
            id: None,
            ..
        }
    )));
}

#[test]
fn with_ui_modify_a_plugin_hides_renames_and_orders() {
    const MODIFIER: &str = r#"{"api":1,"id":"com.example.marker","name":"Marker",
        "version":"1.0.0","wasm":"plugin.wasm",
        "permissions":{"capabilities":["ui.modify"]},
        "rail_items":[{"label":"Friends online","action":"online"}]}"#;
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), MODIFIER, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, _written, _inbound) = session_stub();
    let yes = HostReturn::Ok(serde_json::Value::Bool(true));
    for payload in [
        serde_json::json!({ "place": "server", "id": "discord:2", "hidden": true }),
        serde_json::json!({ "place": "folder", "id": "f1", "colour": "#ff0000",
                            "icon": "https://cdn.discordapp.com/icons/1/a.png" }),
        serde_json::json!({ "place": "rail_item", "id": "online", "name": "4 online", "icon": "users" }),
        serde_json::json!({ "place": "friend", "id": "p1", "order": -5 }),
    ] {
        assert_eq!(session.answer(&shared, &plugin, mark(payload)), yes);
    }
    let not_a_picture = serde_json::json!({ "place": "server", "id": "s", "icon": "ftp://x" });
    assert!(matches!(
        session.answer(&shared, &plugin, mark(not_a_picture)),
        HostReturn::Error { .. }
    ));
    session.paint(&shared, Instant::now());
    let marked = std::iter::from_fn(|| notices.try_recv().ok())
        .filter(|notice| matches!(notice, Notice::Slot(slots::Output::MarkPlace { .. })))
        .count();
    assert_eq!(marked, 4);
}
