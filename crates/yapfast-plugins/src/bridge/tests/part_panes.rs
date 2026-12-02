//! The panes plugins move, as the bridge checks them: the beside pane's
//! header buttons and icon, its focus and dot, the keys bound in the window,
//! rows dragged onto the conversation, and the lists that fold.

use super::*;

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

