//! Round 18's calls, answered by the bridge.

use super::*;

/// A plugin that may control the call.
const CAMERAS: &str = r#"{"api":1,"id":"com.example.cameras","name":"Cameras",
    "version":"1.0.0","wasm":"plugin.wasm",
    "permissions":{"capabilities":["voice.control"]}}"#;

/// The same, without `voice.control`.
const NO_CAMERAS: &str = r#"{"api":1,"id":"com.example.nocameras","name":"No cameras",
    "version":"1.0.0","wasm":"plugin.wasm"}"#;

/// `voice.hide_video` takes everyone or people by id, bare or `discord:`,
/// checks them, needs `voice.control`, and `{}` takes it back.
#[test]
fn hidden_video_is_checked_and_needs_voice_control() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let cameras = installed(directory.path(), CAMERAS, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, _written, _inbound) = session_stub();
    let hide = |payload: serde_json::Value| {
        HostCall::new(call::method::VOICE_HIDE_VIDEO, payload).expect("a call")
    };
    let yes = HostReturn::Ok(serde_json::Value::Bool(true));
    assert_eq!(
        session.answer(
            &shared,
            &cameras,
            hide(serde_json::json!({ "people": ["discord:42", "42", "7"] }))
        ),
        yes
    );
    session.paint(&shared, Instant::now());
    let asked: Vec<_> = std::iter::from_fn(|| notices.try_recv().ok()).collect();
    assert!(
        asked
            .iter()
            .any(|notice| matches!(notice, Notice::Slot(slots::Output::Pref {
        pref: crate::prefs::Pref::HideVideo(Some(hidden)), ..
    }) if !hidden.all && hidden.people == ["42", "7"]))
    );
    for wrong in [
        serde_json::json!({ "people": [""] }),
        serde_json::json!({ "people": ["a b"] }),
        serde_json::json!({ "everyone": true }),
    ] {
        assert!(matches!(
            session.answer(&shared, &cameras, hide(wrong)),
            HostReturn::Error { .. }
        ));
    }
    assert_eq!(
        session.answer(&shared, &cameras, hide(serde_json::json!({}))),
        yes
    );
    session.paint(&shared, Instant::now());
    assert!(
        std::iter::from_fn(|| notices.try_recv().ok()).any(|notice| matches!(
            notice,
            Notice::Slot(slots::Output::Pref {
                pref: crate::prefs::Pref::HideVideo(None),
                ..
            })
        ))
    );

    let directory = tempfile::tempdir().expect("a temporary directory");
    let plain = installed(directory.path(), NO_CAMERAS, b"not a real module");
    let (wake, _notices) = notice_channel();
    let elsewhere = super::shared(directory.path(), wake);
    assert!(matches!(
        session.answer(&elsewhere, &plain, hide(serde_json::json!({ "all": true }))),
        HostReturn::Denied { .. }
    ));
}

/// Hiding by person matches any of a participant's ids, and everyone's
/// beats a list.
#[test]
fn hidden_video_reads_together_across_plugins() {
    use crate::prefs::{HiddenVideo, Pref, Prefs};
    let mut prefs = Prefs::default();
    assert!(prefs.set(
        0,
        Pref::HideVideo(Some(HiddenVideo {
            all: false,
            people: vec!["42".into()],
        }))
    ));
    let hidden = prefs.hidden_video(&[]);
    assert!(hidden.hides(&["", "discord:42"]));
    assert!(!hidden.hides(&["7"]));
    assert!(prefs.set(
        1,
        Pref::HideVideo(Some(HiddenVideo {
            all: true,
            people: Vec::new(),
        }))
    ));
    assert!(prefs.hidden_video(&[]).hides(&["7"]));
    // The plugin that hides everyone is off here.
    assert!(!prefs.hidden_video(&[1]).hides(&["7"]));
    assert!(prefs.forget(0));
    assert!(prefs.hidden_video(&[1]).is_empty());
}

/// `voice.go_live` takes what to share and its sound, checked: a kind it
/// knows, a sound it knows, and a window's sound only with a window.
#[test]
fn a_share_names_its_source_and_its_sound() {
    use super::super::more_calls::{self, MoreCall};
    let go = |payload: serde_json::Value| {
        let request = HostCall::new(call::method::VOICE_GO_LIVE, payload).expect("a call");
        more_calls::parse(call::method::VOICE_GO_LIVE, &request)
    };
    let parsed = go(serde_json::json!({
        "source": { "kind": "window", "name": "Firefox" }, "audio": "window"
    }))
    .expect("it parses");
    assert!(matches!(
        parsed,
        MoreCall::GoLive { source: Some(ref source), audio: Some(ref audio), .. }
            if source.kind == "window" && source.name.as_deref() == Some("Firefox") && audio == "window"
    ));
    assert!(matches!(
        go(serde_json::json!({})).expect("the last picked"),
        MoreCall::GoLive {
            source: None,
            audio: None,
            ..
        }
    ));
    for wrong in [
        serde_json::json!({ "source": { "kind": "tab" } }),
        serde_json::json!({ "audio": "loud" }),
        serde_json::json!({ "source": { "kind": "screen" }, "audio": "window" }),
        serde_json::json!({ "source": { "kind": "camera", "colour": "red" } }),
    ] {
        assert!(go(wrong).is_err());
    }
}

/// `composer.reply_ping` takes a room and the @'s state, needs
/// `messages.intercept`, and no click: `reply_start` is no gesture.
#[test]
fn the_reply_bars_at_is_set_with_messages_intercept() {
    use super::super::more_calls::{self, MoreCall};
    let request = HostCall::new(
        call::method::COMPOSER_REPLY_PING,
        serde_json::json!({ "room": "discord:1:2", "ping": false }),
    )
    .expect("a call");
    let parsed = more_calls::parse(call::method::COMPOSER_REPLY_PING, &request).expect("it parses");
    assert!(matches!(
        &parsed,
        MoreCall::ComposerReplyPing(asked) if asked.room == "discord:1:2" && !asked.ping
    ));
    assert_eq!(
        parsed.capability(),
        Some(yapfast_plugin_api::capability::Capability::MessagesIntercept)
    );
    assert!(!parsed.needs_gesture());
    let wrong =
        HostCall::new(call::method::COMPOSER_REPLY_PING, serde_json::json!({})).expect("a call");
    assert!(more_calls::parse(call::method::COMPOSER_REPLY_PING, &wrong).is_err());
    assert_eq!(
        crate::permissions::event_capability(yapfast_plugin_api::event::EventKind::ReplyStart),
        Some(yapfast_plugin_api::capability::Capability::MessagesRead)
    );
}
