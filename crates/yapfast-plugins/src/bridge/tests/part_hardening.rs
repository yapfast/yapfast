//! The hardening pass: a dialog the person closed can't come straight back,
//! and desktop notifications are held to a rate.

use super::*;
use yapfast_plugin_api::message::InputEvent;

fn open_dialog(text: &str) -> HostCall {
    HostCall::new(
        call::method::UI_OPEN_DIALOG,
        OpenDialog {
            tree: text_tree(text),
            subject: None,
            lock: false,
        },
    )
    .expect("a call")
}

fn closed_dialog() -> InputEvent {
    InputEvent::Dismissed {
        slot: Slot::Dialog.id().to_owned(),
    }
}

/// A dialog is modal and `ui.open_dialog` needs no gesture, so a plugin that
/// put one back the moment it was closed would hold the window. After the
/// person closes it, the plugin waits, or has a click of theirs behind the
/// next one.
#[test]
fn a_dialog_the_person_closed_cant_come_straight_back_without_a_click() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), PAINTER_MANIFEST, b"not a real module");
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, _written, _inbound) = session_stub();

    // The first dialog opens from an event, with nobody having clicked.
    assert_eq!(
        session.answer(&shared, &plugin, open_dialog("first")),
        answered(SlotDrawn::yes())
    );
    runtime().block_on(async { session.input(&shared, &plugin, closed_dialog()) });
    let refused = session.answer(&shared, &plugin, open_dialog("again"));
    match refused {
        HostReturn::Denied { reason } => {
            assert!(reason.contains("just closed"), "{reason}");
        }
        other => panic!("refused, not {other:?}"),
    }
    // A click of the person's on the plugin's own widget opens it as before.
    shared.gesture(&plugin);
    assert_eq!(
        session.answer(&shared, &plugin, open_dialog("asked for")),
        answered(SlotDrawn::yes())
    );
}

/// Three closed inside a minute, and the plugin needs a click before every
/// dialog for the rest of the session, however long it waits between them.
#[test]
fn three_closed_dialogs_in_a_minute_need_a_click_for_every_later_one() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let ids = install_all(
        directory.path(),
        &[
            PAINTER_MANIFEST,
            r#"{"api":1,"id":"com.example.other","name":"Other","version":"1.0.0",
            "wasm":"plugin.wasm","permissions":{"capabilities":[]}}"#,
        ],
    );
    let (plugin, other) = (ids[0].clone(), ids[1].clone());
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, _written, _inbound) = session_stub();

    for _ in 0..DIALOG_DISMISSALS {
        runtime().block_on(async { session.input(&shared, &plugin, closed_dialog()) });
    }
    // Long after the pause, as the clock would have it: the dismissals are
    // moved back past it, and still inside the minute.
    for at in session
        .dialog_dismissed
        .get_mut(&plugin)
        .expect("the dismissals are kept")
    {
        *at -= DIALOG_REOPEN_PAUSE * 2;
    }
    match session.answer(&shared, &plugin, open_dialog("again")) {
        HostReturn::Denied { reason } => {
            assert!(reason.contains("times in a minute"), "{reason}");
        }
        other => panic!("refused, not {other:?}"),
    }
    // Another plugin's dialogs are its own.
    assert_eq!(
        session.answer(&shared, &other, open_dialog("mine")),
        answered(SlotDrawn::yes())
    );
    // Once the minute has passed, the plugin opens one again.
    for at in session
        .dialog_dismissed
        .get_mut(&plugin)
        .expect("the dismissals are kept")
    {
        *at -= DIALOG_DISMISSALS_WINDOW;
    }
    assert_eq!(
        session.answer(&shared, &plugin, open_dialog("later")),
        answered(SlotDrawn::yes())
    );
}

/// `notify.send` posts to the desktop's notification daemon, which a burst
/// would flood: ten in ten seconds, and the rest are refused with the rate.
#[test]
fn notifications_are_held_to_ten_in_ten_seconds() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(
        directory.path(),
        r#"{"api":1,"id":"com.example.alerts","name":"Alerts","version":"1.0.0",
            "wasm":"plugin.wasm","permissions":{"capabilities":["notifications"]}}"#,
        b"not a real module",
    );
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();
    let notify = || HostCall {
        method: call::method::NOTIFY_SEND.to_owned(),
        payload: serde_json::json!({ "text": "ping" }),
    };
    for _ in 0..NOTIFY_LIMIT {
        runtime().block_on(async { session.on_call(&shared, 1, plugin.clone(), notify()) });
    }
    let forwarded = std::iter::from_fn(|| notices.try_recv().ok())
        .filter(|notice| matches!(notice, Notice::Call { .. }))
        .count();
    assert_eq!(
        forwarded, NOTIFY_LIMIT,
        "each of the ten reaches the window"
    );
    assert!(
        written.try_recv().is_err(),
        "a forwarded call is answered by the window, not here"
    );
    runtime().block_on(async { session.on_call(&shared, 2, plugin.clone(), notify()) });
    let answer = returned(
        &written
            .recv_timeout(Duration::from_secs(2))
            .expect("the eleventh is answered here"),
    )
    .1;
    match answer {
        HostReturn::Denied { reason } => {
            assert!(reason.contains("notifications in 10 seconds"), "{reason}");
        }
        other => panic!("denied, not {other:?}"),
    }
    assert!(
        notices.try_recv().is_err(),
        "the eleventh never reaches the window"
    );
}

/// A fetched answer too large for a frame is kept on disk for `http.read`,
/// for ten minutes. A plugin fetching large files in a loop would fill the
/// disk inside those minutes, so a plugin's unread answers are capped and the
/// oldest goes first; a recording and a file the person picked don't count.
#[test]
fn unread_fetched_bodies_are_capped_oldest_first() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), PAINTER_MANIFEST, b"not a real module");
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let body = |name: &str| {
        let path = directory.path().join(name);
        std::fs::write(&path, b"a large answer").expect("a body");
        path
    };
    let third = super::super::shared::KEPT_BODIES_PLUGIN / 3 + 1;
    let recording = shared.keep_recording(&plugin, body("voice"), third, Some((1200, "ab".into())));
    let first = shared.keep_body(&plugin, body("one"), third);
    let second = shared.keep_body(&plugin, body("two"), third);
    assert!(shared.body_bytes(&plugin, first, u64::MAX).is_ok());
    // The fourth third puts the plugin over its share: the oldest unread
    // answer goes, its file with it; the recording stays.
    let latest = shared.keep_body(&plugin, body("three"), third);
    assert!(
        shared.body_bytes(&plugin, first, u64::MAX).is_err(),
        "the oldest unread answer is let go"
    );
    assert!(
        !directory.path().join("one").exists(),
        "its file goes with it"
    );
    assert!(shared.body_bytes(&plugin, second, u64::MAX).is_ok());
    assert!(shared.body_bytes(&plugin, latest, u64::MAX).is_ok());
    assert!(
        shared.body_bytes(&plugin, recording, u64::MAX).is_ok(),
        "a recording is the plugin's to keep"
    );
}

/// Bodies a gate before this one left behind go when the next gate opens;
/// anything else in the folder is left alone.
#[test]
fn a_new_gate_sweeps_the_bodies_of_the_last_one() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let scratch = crate::network::scratch_dir(directory.path());
    std::fs::create_dir_all(&scratch).expect("a scratch directory");
    std::fs::write(scratch.join("old.body"), b"stale").expect("a stale body");
    std::fs::write(scratch.join("notes.txt"), b"mine").expect("another file");
    crate::network::sweep_scratch(&scratch);
    assert!(!scratch.join("old.body").exists(), "a stale body goes");
    assert!(scratch.join("notes.txt").exists(), "other files stay");
    // A folder that isn't there yet is nothing to sweep.
    crate::network::sweep_scratch(&directory.path().join("missing"));
}
