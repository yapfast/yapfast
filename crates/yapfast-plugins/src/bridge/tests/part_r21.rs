//! Round 21: a plugin's tab strip over the conversation and its column by
//! the rail, as the bridge checks them.

use super::super::more_calls::{self, MoreCall};
use super::*;
use yapfast_plugin_api::capability::Capability;
use yapfast_plugin_api::message::InputEvent;

/// A plugin that may change Yapfast's layout.
const STRIPPER: &str = r#"{"api":1,"id":"com.example.strip","name":"Strip","version":"1.0.0",
    "wasm":"plugin.wasm","permissions":{"capabilities":["ui.modify"]}}"#;

fn tabs(payload: serde_json::Value) -> Result<MoreCall, HostReturn> {
    let request = HostCall::new(call::method::UI_SET_TABS, payload).expect("a call");
    more_calls::parse(&request)
}

fn column(payload: serde_json::Value) -> Result<MoreCall, HostReturn> {
    let request = HostCall::new(call::method::UI_SET_COLUMN, payload).expect("a call");
    more_calls::parse(&request)
}

fn refused(result: Result<MoreCall, HostReturn>, about: &str) {
    match result {
        Err(HostReturn::Error { message }) => {
            assert!(message.contains(about), "{message} should say {about}");
        }
        other => panic!("accepted: {other:?}"),
    }
}

/// `ui.set_tabs` takes tabs, bookmarks and the strip's choices, needs
/// `ui.modify` and no click (a strip is restored at start), and is checked:
/// unique ids, labels on one line, a known icon, one active tab, the closed
/// lists for its position and numbers, and the width's range.
#[test]
fn a_strip_parses_needs_ui_modify_and_is_checked() {
    let parsed = tabs(serde_json::json!({
        "tabs": [
            { "id": "t1", "label": "general", "room": "discord:1:2", "active": true },
            { "id": "t2", "label": "Ann", "room": "discord:@me:9", "compact": true },
            { "id": "t3", "label": "Quests", "icon": "star", "mentions": 2, "colour": "#ff8800" }
        ],
        "bookmarks": [{ "id": "b1", "label": "rules", "room": "discord:1:3" }],
        "add_button": true,
        "numbers": "left",
        "position": "bottom",
        "width_percent": 120
    }))
    .expect("it parses");
    let MoreCall::UiSetTabs(strip) = &parsed else {
        panic!("{parsed:?}");
    };
    assert_eq!(strip.tabs.len(), 3);
    assert_eq!(strip.bookmarks.len(), 1);
    assert_eq!(parsed.capability(), Some(Capability::UiModify));
    assert!(!parsed.needs_gesture(), "a strip comes back at start");
    assert!(!parsed.answered_later());
    let clear = HostCall::new(call::method::UI_CLEAR_TABS, serde_json::json!({})).unwrap();
    let cleared = more_calls::parse(&clear).expect("a clear request");
    assert_eq!(cleared.capability(), Some(Capability::UiModify));
    refused(
        tabs(
            serde_json::json!({ "tabs": [{ "id": "a", "label": "x" }, { "id": "a", "label": "y" }] }),
        ),
        "share the id",
    );
    refused(
        tabs(
            serde_json::json!({ "tabs": [{ "id": "a", "label": "x", "active": true }, { "id": "b", "label": "y", "active": true }] }),
        ),
        "one tab is active",
    );
    refused(
        tabs(serde_json::json!({ "tabs": [{ "id": "a", "label": "x", "icon": "not-an-icon" }] })),
        "kit's icons",
    );
    refused(
        tabs(serde_json::json!({ "tabs": [{ "id": "a", "label": "x" }], "position": "left" })),
        "position",
    );
    refused(
        tabs(serde_json::json!({ "tabs": [{ "id": "a", "label": "x" }], "numbers": "both" })),
        "numbers",
    );
    refused(
        tabs(serde_json::json!({ "tabs": [{ "id": "a", "label": "x" }], "width_percent": 10 })),
        "percent",
    );
    refused(
        tabs(serde_json::json!({ "tabs": [{ "id": "a", "label": "x\ny" }] })),
        "label",
    );
    refused(
        tabs(serde_json::json!({ "tabs": [{ "id": "a" }] })),
        "needs a label",
    );
    let many: Vec<serde_json::Value> = (0..=call::UiSetTabs::MOST)
        .map(|n| serde_json::json!({ "id": n.to_string(), "label": "t" }))
        .collect();
    refused(tabs(serde_json::json!({ "tabs": many })), "at most");
    // A tab the plugin's label and room say nothing of is fine with an icon.
    assert!(tabs(serde_json::json!({ "tabs": [{ "id": "a", "icon": "star" }] })).is_ok());
    // Unknown fields are refused, as every payload's are.
    assert!(tabs(serde_json::json!({ "tabs": [{ "id": "a", "label": "x", "size": 3 }] })).is_err());
}

/// `ui.set_column` takes folders, servers, lines and items, needs
/// `ui.modify`, and is checked: known kinds, an id where the kind needs one,
/// an item's label, short badges.
#[test]
fn a_column_parses_needs_ui_modify_and_is_checked() {
    let parsed = column(serde_json::json!({
        "items": [
            { "kind": "folder", "id": "discord-folder:1" },
            { "kind": "divider" },
            { "kind": "server", "id": "discord:1600000000000000001" },
            { "kind": "item", "id": "all-read", "label": "Mark all read", "icon": "check", "badge": "3" }
        ],
        "folder_faces": false
    }))
    .expect("it parses");
    let MoreCall::UiSetColumn(asked) = &parsed else {
        panic!("{parsed:?}");
    };
    assert_eq!(asked.items.len(), 4);
    assert_eq!(parsed.capability(), Some(Capability::UiModify));
    assert!(!parsed.needs_gesture());
    let clear = HostCall::new(call::method::UI_CLEAR_COLUMN, serde_json::json!({})).unwrap();
    let cleared = more_calls::parse(&clear).expect("a clear request");
    assert_eq!(cleared.capability(), Some(Capability::UiModify));
    refused(
        column(serde_json::json!({ "items": [{ "kind": "room", "id": "x" }] })),
        "kind is one of",
    );
    refused(
        column(serde_json::json!({ "items": [{ "kind": "folder" }] })),
        "id is 1 to",
    );
    refused(
        column(serde_json::json!({ "items": [{ "kind": "item", "id": "x" }] })),
        "needs a label",
    );
    refused(
        column(
            serde_json::json!({ "items": [{ "kind": "item", "id": "x", "label": "y", "badge": "12345" }] }),
        ),
        "badge",
    );
    let many: Vec<serde_json::Value> = (0..=call::UiSetColumn::MOST)
        .map(|_| serde_json::json!({ "kind": "divider" }))
        .collect();
    refused(column(serde_json::json!({ "items": many })), "at most");
}

/// `ui.open_folder` names a folder and whether it opens, needs `ui.modify`,
/// and refuses an empty or overlong id.
#[test]
fn open_folder_parses_and_needs_ui_modify() {
    let request = HostCall::new(
        call::method::UI_OPEN_FOLDER,
        serde_json::json!({ "folder": "discord-folder:7", "open": true }),
    )
    .expect("a call");
    let parsed = more_calls::parse(&request).expect("it parses");
    assert_eq!(
        parsed,
        MoreCall::UiOpenFolder(call::UiOpenFolder {
            folder: "discord-folder:7".into(),
            open: true,
        })
    );
    assert_eq!(parsed.capability(), Some(Capability::UiModify));
    assert!(!parsed.needs_gesture());
    let request = HostCall::new(
        call::method::UI_OPEN_FOLDER,
        serde_json::json!({ "folder": "", "open": false }),
    )
    .expect("a call");
    assert!(more_calls::parse(&request).is_err());
}

/// The strip and the column are slots with ids, as every surface is, which
/// `ui.set_slot` refuses with a pointer to the right call: they take tabs and
/// entries, not a tree.
#[test]
fn the_tabs_and_column_slots_refuse_a_tree() {
    assert_eq!(Slot::from_id("tabs"), Some(Slot::Tabs));
    assert_eq!(Slot::from_id("rail.column"), Some(Slot::Column));
    assert_eq!(Slot::Tabs.most_plugins(), 1);
    assert_eq!(Slot::Column.most_plugins(), 1);
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), STRIPPER, b"not a real module");
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, _written, _inbound) = session_stub();
    for (slot, hint) in [("tabs", "ui.set_tabs"), ("rail.column", "ui.set_column")] {
        let answer = session.answer(
            &shared,
            &plugin,
            HostCall {
                method: call::method::UI_SET_SLOT.to_owned(),
                payload: serde_json::json!({
                    "slot": slot,
                    "tree": { "rows": [{ "cells": [{ "text": "hi" }] }] }
                }),
            },
        );
        assert!(
            matches!(&answer, HostReturn::Denied { reason } if reason.contains(hint)),
            "{slot}: {answer:?}"
        );
        let answer = session.answer(
            &shared,
            &plugin,
            HostCall {
                method: call::method::UI_CLEAR_SLOT.to_owned(),
                payload: serde_json::json!({ "slot": slot }),
            },
        );
        assert!(
            matches!(&answer, HostReturn::Denied { .. }),
            "{slot}: {answer:?}"
        );
    }
}

/// What the person does on the strip and the column reaches the plugin as
/// inputs of its own, written as the contract names them.
#[test]
fn the_strip_and_column_inputs_are_written_by_kind() {
    let written = |event: InputEvent| serde_json::to_value(event).expect("json");
    assert_eq!(
        written(InputEvent::TabSelect {
            id: "t1".into(),
            bookmark: false,
        }),
        serde_json::json!({ "kind": "tab_select", "id": "t1" })
    );
    assert_eq!(
        written(InputEvent::TabSelect {
            id: "b1".into(),
            bookmark: true,
        }),
        serde_json::json!({ "kind": "tab_select", "id": "b1", "bookmark": true })
    );
    assert_eq!(
        written(InputEvent::TabClose { id: "t1".into() }),
        serde_json::json!({ "kind": "tab_close", "id": "t1" })
    );
    assert_eq!(
        written(InputEvent::TabReorder {
            id: "t1".into(),
            to: 2,
        }),
        serde_json::json!({ "kind": "tab_reorder", "id": "t1", "to": 2 })
    );
    assert_eq!(
        written(InputEvent::TabAdd {}),
        serde_json::json!({ "kind": "tab_add" })
    );
    assert_eq!(
        written(InputEvent::ColumnClick {
            entry: "server".into(),
            id: "1600000000000000001".into(),
        }),
        serde_json::json!({ "kind": "column_click", "entry": "server", "id": "1600000000000000001" })
    );
    // A manifest's menu row on `tab` is the strip's own target.
    let declared: yapfast_plugin_api::manifest::MenuDecl =
        serde_json::from_value(serde_json::json!({
            "target": "tab", "label": "Close tab", "action": "close"
        }))
        .expect("a tab row");
    assert_eq!(
        declared.target,
        yapfast_plugin_api::manifest::MenuTarget::Tab
    );
    assert_eq!(
        yapfast_plugin_api::event::EventKind::FolderToggle.as_str(),
        "folder_toggle"
    );
    assert_eq!(
        crate::permissions::event_capability(yapfast_plugin_api::event::EventKind::FolderToggle),
        Some(Capability::ServersRead)
    );
}
