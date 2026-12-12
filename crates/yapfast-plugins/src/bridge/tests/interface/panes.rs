use super::*;
use crate::bridge::more_calls::{self, MoreCall};
use yapfast_plugin_api::message::InputEvent;

/// A plugin that draws in the beside pane's head.
const SPLITTER: &str = r#"{"api":1,"id":"com.example.split","name":"Split","version":"1.0.0",
    "wasm":"plugin.wasm","permissions":{"capabilities":["channels.decorate","servers.read"]}}"#;

/// `aside.header` is a slot of icon buttons in the head of a room in split
/// view, which `ui.set_slot` takes like the composer's, and Swap sides'
/// `arrows-left-right` is an icon a button may name.
#[test]
fn the_beside_header_takes_icon_buttons_with_the_swap_arrows() {
    assert_eq!(Slot::from_id("aside.header"), Some(Slot::AsideHeader));
    assert!(Slot::AsideHeader.buttons_only());
    assert_eq!(Slot::AsideHeader.buttons_each(), 3);
    assert!(crate::ui::ICONS.contains(&"arrows-left-right"));
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), SPLITTER, b"not a real module");
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, _written, _inbound) = session_stub();
    let answer = session.answer(
        &shared,
        &plugin,
        HostCall {
            method: call::method::UI_SET_SLOT.to_owned(),
            payload: serde_json::json!({
                "slot": "aside.header",
                "tree": { "rows": [{ "cells": [{
                    "kind": "button", "id": "swap", "icon": "arrows-left-right",
                    "tooltip": "Swap sides"
                }] }] }
            }),
        },
    );
    assert_eq!(answer, answered(SlotDrawn::yes()));
}

fn more(method: &str, payload: serde_json::Value) -> Result<MoreCall, HostReturn> {
    let request = HostCall::new(method, payload).expect("a call");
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

/// `ui.focus_beside` moves typing between the two composers: no capability,
/// a click or keybind first, and only `beside`, `main` or `other`.
#[test]
fn focus_beside_takes_a_side_behind_a_click() {
    let parsed = more(
        call::method::UI_FOCUS_BESIDE,
        serde_json::json!({ "to": "other" }),
    )
    .expect("it parses");
    assert!(matches!(&parsed, MoreCall::UiFocusBeside(asked) if asked.to == "other"));
    assert_eq!(parsed.capability(), None);
    assert!(parsed.needs_gesture(), "a click or keybind first");
    refused(
        more(
            call::method::UI_FOCUS_BESIDE,
            serde_json::json!({ "to": "left" }),
        ),
        "other",
    );
}

/// `ui.mark_beside` is a mark on the room in split view, under
/// `channels.decorate`, needing no click (it follows messages arriving).
#[test]
fn mark_beside_needs_channels_decorate() {
    let parsed = more(
        call::method::UI_MARK_BESIDE,
        serde_json::json!({ "dot": true }),
    )
    .expect("it parses");
    assert!(matches!(&parsed, MoreCall::UiMarkBeside(asked) if asked.dot));
    assert_eq!(parsed.capability(), Some(Capability::ChannelsDecorate));
    assert!(!parsed.needs_gesture());
}

/// `ui.fold_panes` changes the window's layout, under `ui.modify`, with no
/// click (a fold is restored at start); its widths and times are checked
/// against the ranges the window draws.
#[test]
fn fold_panes_needs_ui_modify_and_its_ranges() {
    let parsed = more(
        call::method::UI_FOLD_PANES,
        serde_json::json!({
            "sidebar": { "width": 34, "open_ms": 120, "close_ms": 300,
                "sliver": { "voice": false }, "pinned": true },
            "members": {}
        }),
    )
    .expect("it parses");
    let MoreCall::UiFoldPanes(asked) = &parsed else {
        panic!("a fold");
    };
    assert_eq!(asked.sidebar.as_ref().and_then(|fold| fold.width), Some(34));
    assert!(asked.members.is_some());
    assert_eq!(parsed.capability(), Some(Capability::UiModify));
    assert!(!parsed.needs_gesture());
    refused(
        more(
            call::method::UI_FOLD_PANES,
            serde_json::json!({ "sidebar": { "width": 300 } }),
        ),
        "24 to 96",
    );
    refused(
        more(
            call::method::UI_FOLD_PANES,
            serde_json::json!({ "members": { "close_ms": 5000 } }),
        ),
        "close_ms",
    );
    assert!(
        more(
            call::method::UI_FOLD_PANES,
            serde_json::json!({ "rail": {} })
        )
        .is_err(),
        "only the two panes"
    );
}

/// `ui.pin_pane` is the pin's own act: `ui.modify`, behind a click or
/// keybind, on `sidebar` or `members`.
#[test]
fn pin_pane_needs_ui_modify_and_a_click() {
    let parsed = more(
        call::method::UI_PIN_PANE,
        serde_json::json!({ "pane": "sidebar", "pinned": true }),
    )
    .expect("it parses");
    assert_eq!(parsed.capability(), Some(Capability::UiModify));
    assert!(parsed.needs_gesture());
    refused(
        more(
            call::method::UI_PIN_PANE,
            serde_json::json!({ "pane": "rail", "pinned": true }),
        ),
        "sidebar",
    );
}

/// A keybind may work only in Yapfast's window, and only while a room shows
/// in split view, so Ctrl+Tab is a safe default; `when` needs the window's
/// scope, and the lists are closed. The bridge offers which are which.
#[test]
fn a_keybind_may_work_in_the_window_alone_while_a_split_shows() {
    let manifest = |keybinds: &str| {
        yapfast_plugin_api::PluginManifest::parse(&format!(
            r#"{{"api":1,"id":"com.example.split","name":"Split","version":"1.0.0",
                "wasm":"plugin.wasm","keybinds":{keybinds},
                "permissions":{{"capabilities":["keybinds"]}}}}"#
        ))
    };
    let fine = manifest(
        r#"[{"action":"other","label":"Other side","default":"Ctrl+Tab",
            "scope":"window","when":{"beside":"split"}},
           {"action":"swap","label":"Swap sides","scope":"global"}]"#,
    )
    .expect("window keybinds");
    assert!(fine.keybinds[0].in_window() && fine.keybinds[0].when_split());
    assert!(!fine.keybinds[1].in_window());
    assert!(
        manifest(r#"[{"action":"a","label":"A","scope":"app"}]"#).is_err(),
        "global or window"
    );
    assert!(
        manifest(r#"[{"action":"a","label":"A","when":{"beside":"split"}}]"#).is_err(),
        "when needs the window's scope"
    );
    assert!(
        manifest(r#"[{"action":"a","label":"A","scope":"window","when":{"beside":"thread"}}]"#)
            .is_err(),
        "split alone"
    );
    let directory = tempfile::tempdir().expect("a temporary directory");
    installed(
        directory.path(),
        r#"{"api":1,"id":"com.example.split","name":"Split","version":"1.0.0",
            "wasm":"plugin.wasm","keybinds":[
                {"action":"other","label":"Other side","default":"Ctrl+Tab",
                 "scope":"window","when":{"beside":"split"}},
                {"action":"close","label":"Close","default":"Ctrl+W","scope":"window"},
                {"action":"swap","label":"Swap sides"}],
            "permissions":{"capabilities":["keybinds"]}}"#,
        b"not a real module",
    );
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let offered: Vec<(String, bool, bool)> = shared
        .keybind_actions()
        .into_iter()
        .map(|action| (action.action, action.window, action.when_split))
        .collect();
    assert_eq!(
        offered,
        [
            ("other".to_owned(), true, true),
            ("close".to_owned(), true, false),
            ("swap".to_owned(), false, false),
        ]
    );
}

/// A manifest's `row_drags` names where rows drop, under `channels.decorate`,
/// `beside` alone; the first enabled plugin naming it takes the drop, which
/// reaches the plugin written as `row_drop`.
#[test]
fn a_row_drop_is_taken_only_by_a_plugin_that_names_its_zone() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(
        directory.path(),
        r#"{"api":1,"id":"com.example.split","name":"Split","version":"1.0.0",
            "wasm":"plugin.wasm","row_drags":["beside"],
            "permissions":{"capabilities":["channels.decorate"]}}"#,
        b"not a real module",
    );
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    assert_eq!(shared.row_drag_taker("beside"), Some(plugin));
    assert_eq!(shared.row_drag_taker("rail"), None);
    let parse = |more: &str| {
        yapfast_plugin_api::PluginManifest::parse(&format!(
            r#"{{"api":1,"id":"com.example.split","name":"Split","version":"1.0.0",
                "wasm":"plugin.wasm",{more}}}"#
        ))
    };
    assert!(
        parse(r#""row_drags":["beside"],"permissions":{"capabilities":[]}"#).is_err(),
        "row_drags needs channels.decorate"
    );
    assert!(
        parse(r#""row_drags":["rail"],"permissions":{"capabilities":["channels.decorate"]}"#)
            .is_err(),
        "beside alone"
    );
    assert_eq!(
        serde_json::to_value(InputEvent::RowDrop {
            room: "d:1/2".into(),
            zone: "beside".into(),
        })
        .expect("json"),
        serde_json::json!({ "kind": "row_drop", "room": "d:1/2", "zone": "beside" })
    );
}

/// The two new events are about the window's panes, told to plugins that
/// read server details.
#[test]
fn the_pane_events_need_servers_read() {
    use yapfast_plugin_api::event::EventKind;
    for kind in [EventKind::BesideFocus, EventKind::PaneFold] {
        assert_eq!(
            crate::permissions::event_capability(kind),
            Some(Capability::ServersRead),
            "{kind:?}"
        );
    }
    assert_eq!(EventKind::BesideFocus.as_str(), "beside_focus");
    assert_eq!(EventKind::PaneFold.as_str(), "pane_fold");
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
