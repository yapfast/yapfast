//! Round 20's calls: streamer mode.

use super::super::more_calls::{self, MoreCall};
use super::*;
use yapfast_plugin_api::capability::Capability;

fn parse(method: &str, payload: serde_json::Value) -> Result<MoreCall, HostReturn> {
    let request = HostCall::new(method, payload).expect("a call");
    more_calls::parse(method, &request)
}

/// Holding streamer mode on, or taking the say back, needs `ui.modify`;
/// keeping it off needs `privacy.override`. The reason is trimmed and cut.
#[test]
fn a_privacy_request_needs_override_only_to_keep_streamer_mode_off() {
    assert!(more_calls::is_method(call::method::PRIVACY_REQUEST));
    let on = parse(
        call::method::PRIVACY_REQUEST,
        serde_json::json!({ "on": true, "reason": "  OBS is recording  " }),
    )
    .expect("it parses");
    assert_eq!(
        on,
        MoreCall::PrivacyRequest(call::PrivacyRequest {
            on: Some(true),
            reason: Some("OBS is recording".into()),
        })
    );
    assert_eq!(on.capability(), Some(Capability::UiModify));
    assert!(!on.answered_later());
    let back = parse(call::method::PRIVACY_REQUEST, serde_json::json!({})).expect("it parses");
    assert_eq!(back.capability(), Some(Capability::UiModify));
    let off = parse(
        call::method::PRIVACY_REQUEST,
        serde_json::json!({ "on": false }),
    )
    .expect("it parses");
    assert_eq!(off.capability(), Some(Capability::PrivacyOverride));
    let long = "x".repeat(call::PrivacyRequest::REASON + 40);
    let MoreCall::PrivacyRequest(cut) = parse(
        call::method::PRIVACY_REQUEST,
        serde_json::json!({ "on": true, "reason": long }),
    )
    .expect("it parses") else {
        panic!("a privacy request");
    };
    assert_eq!(
        cut.reason.map(|reason| reason.chars().count()),
        Some(call::PrivacyRequest::REASON)
    );
    let blank = parse(
        call::method::PRIVACY_REQUEST,
        serde_json::json!({ "on": true, "reason": "   " }),
    )
    .expect("it parses");
    assert_eq!(
        blank,
        MoreCall::PrivacyRequest(call::PrivacyRequest {
            on: Some(true),
            reason: None,
        })
    );
    assert!(
        parse(
            call::method::PRIVACY_REQUEST,
            serde_json::json!({ "on": "yes" })
        )
        .is_err()
    );
    assert!(
        parse(
            call::method::PRIVACY_REQUEST,
            serde_json::json!({ "level": 4 })
        )
        .is_err()
    );
}

/// Any plugin may ask whether streamer mode is on, and hear it change.
#[test]
fn privacy_state_and_its_event_need_no_capability() {
    let state = parse(call::method::PRIVACY_STATE, serde_json::json!({})).expect("it parses");
    assert_eq!(state, MoreCall::PrivacyState(call::PrivacyState {}));
    assert_eq!(state.capability(), None);
    assert!(!state.answered_later());
    assert_eq!(
        crate::permissions::event_capability(yapfast_plugin_api::event::EventKind::PrivacyChange),
        None
    );
    assert_eq!(
        yapfast_plugin_api::event::EventKind::PrivacyChange.as_str(),
        "privacy_change"
    );
}

/// A cell's `private` is `true` (what plugins mark private), a surface's
/// name, or a name this version doesn't know (taken as `true`); `false` and
/// none leave it as it is.
#[test]
fn a_cell_may_be_marked_private() {
    let tree = crate::ui::Tree::parse(
        r#"{ "rows": [{ "cells": [
            { "kind": "text", "text": "a", "private": true },
            { "kind": "text", "text": "b", "private": "usernames" },
            { "kind": "text", "text": "c", "private": "somewhere-new" },
            { "kind": "text", "text": "d", "private": false },
            { "kind": "text", "text": "e" }
        ] }] }"#,
    )
    .expect("it parses");
    let private: Vec<Option<&str>> = tree.rows[0]
        .cells
        .iter()
        .map(|cell| cell.private.as_deref())
        .collect();
    assert_eq!(
        private,
        [
            Some("plugins"),
            Some("usernames"),
            Some("plugins"),
            None,
            None
        ]
    );
    assert!(
        crate::ui::Tree::parse(r#"{ "rows": [{ "cells": [{ "kind": "text", "private": 3 }] }] }"#)
            .is_err()
    );
}
