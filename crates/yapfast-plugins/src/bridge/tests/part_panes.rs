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

/// A `notification_pre_show` answer may add buttons after Open, checked as
/// `notify.send`'s are, which are the answering plugin's; wrong ones are
/// left off and the rest of the answer stands.
#[test]
fn a_notification_answer_adds_the_plugins_buttons() {
    use super::super::more_calls::{MoreNotice, Shown};
    use yapfast_plugin_api::call::NotifyButton;
    use yapfast_plugin_api::hook::NotificationPending;
    const GATE: &str = r#"{"api":1,"id":"com.example.gate","name":"Gate",
        "version":"1.0.0","wasm":"plugin.wasm",
        "activation":{"on":["event:app_focus"]},
        "permissions":{"capabilities":["notifications.intercept"]}}"#;
    let pending = NotificationPending {
        room: "d:1/2".into(),
        title: "Ann".into(),
        body: "hi".into(),
        show: true,
        ..NotificationPending::default()
    };
    let button = |id: &str, label: &str| NotifyButton {
        id: id.into(),
        label: label.into(),
    };
    let with_buttons = NotificationPending {
        buttons: vec![button("split|d:1/2", "Open in split view")],
        ..pending.clone()
    };
    let shown = super::part_r14b::answer_more_hook(
        GATE,
        HookKind::NotificationPreShow,
        HookSubject::Notification(pending.clone()),
        HookOutcome::Changed(HookSubject::Notification(with_buttons)),
    );
    assert_eq!(
        shown,
        Some(Notice::More(MoreNotice::Notification {
            id: 21,
            shown: Shown::Buttons(
                Box::new(pending.clone()),
                "com.example.gate".into(),
                vec![("split|d:1/2".into(), "Open in split view".into())],
            ),
        }))
    );
    let too_many = NotificationPending {
        buttons: (0..4).map(|n| button(&format!("b{n}"), "Go")).collect(),
        ..pending.clone()
    };
    let shown = super::part_r14b::answer_more_hook(
        GATE,
        HookKind::NotificationPreShow,
        HookSubject::Notification(pending.clone()),
        HookOutcome::Changed(HookSubject::Notification(too_many)),
    );
    assert_eq!(
        shown,
        Some(Notice::More(MoreNotice::Notification {
            id: 21,
            shown: Shown::Changed(Box::new(pending)),
        })),
        "four buttons are left off, the answer stands"
    );
}
