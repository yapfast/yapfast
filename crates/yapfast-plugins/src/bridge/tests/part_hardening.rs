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

