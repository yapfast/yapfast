use super::*;
use yapfast_plugin_api::message::InputEvent;

#[test]
fn a_dialog_is_one_slot_a_plugin_opens_one_at_a_time() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), PAINTER_MANIFEST, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, _written, _inbound) = session_stub();

    for text in ["first", "second"] {
        let open = HostCall::new(
            call::method::UI_OPEN_DIALOG,
            OpenDialog {
                tree: text_tree(text),
                subject: (text == "second").then(|| "d:42".to_owned()),
                lock: false,
            },
        )
        .expect("a call");
        assert_eq!(
            session.answer(&shared, &plugin, open),
            answered(SlotDrawn::yes())
        );
    }
    session.paint(&shared, Instant::now());
    let drawn: Vec<slots::Output> = std::iter::from_fn(|| notices.try_recv().ok())
        .filter_map(|notice| match notice {
            Notice::Slot(output) => Some(output),
            _ => None,
        })
        .collect();
    assert_eq!(drawn.len(), 1, "one dialog for one plugin at a time");
    let slots::Output::SetSlot { slot, tree, .. } = &drawn[0] else {
        panic!("a slot's tree");
    };
    assert_eq!(*slot, Slot::Dialog);
    assert_eq!(tree.rows[0].cells[0].text, "second");
    assert_eq!(
        tree.subject.as_deref(),
        Some("d:42"),
        "what the dialog is about, which its widgets' inputs name"
    );
}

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

/// A locked dialog (`ui.open_dialog` `lock`) needs `ui.lock`; with it the
/// tree the window gets says so, and a dialog drawn with `ui.set_slot` never
/// locks.
#[test]
fn a_locked_dialog_needs_ui_lock() {
    const LOCKER: &str = r#"{"api":1,"id":"com.example.locker","name":"Locker","version":"1.0.0",
        "wasm":"plugin.wasm","permissions":{"capabilities":["ui.lock"]}}"#;
    let open = |lock: bool| {
        HostCall::new(
            call::method::UI_OPEN_DIALOG,
            OpenDialog {
                tree: text_tree("Enter your passcode"),
                subject: None,
                lock,
            },
        )
        .expect("a call")
    };
    let drawn_lock = |manifest: &str, call: HostCall| -> Result<bool, HostReturn> {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let plugin = installed(directory.path(), manifest, b"not a real module");
        let (wake, notices) = notice_channel();
        let shared = shared(directory.path(), wake);
        let (_session_directory, mut session, _written, _inbound) = session_stub();
        let answer = session.answer(&shared, &plugin, call);
        if answer != answered(SlotDrawn::yes()) {
            return Err(answer);
        }
        session.paint(&shared, Instant::now());
        Ok(std::iter::from_fn(|| notices.try_recv().ok())
            .find_map(|notice| match notice {
                Notice::Slot(slots::Output::SetSlot { tree, .. }) => Some(tree.lock),
                _ => None,
            })
            .expect("the dialog is drawn"))
    };
    let denied = drawn_lock(PAINTER_MANIFEST, open(true));
    assert!(
        denied.as_ref().is_err_and(
            |why| matches!(why, HostReturn::Denied { reason } if reason.contains("ui.lock"))
        ),
        "{denied:?}"
    );
    assert_eq!(drawn_lock(PAINTER_MANIFEST, open(false)), Ok(false));
    assert_eq!(drawn_lock(LOCKER, open(true)), Ok(true));
    let set = HostCall::new(
        call::method::UI_SET_SLOT,
        SetSlot {
            slot: Slot::Dialog.id().to_owned(),
            tree: text_tree("plain"),
            part: None,
            person: None,
        },
    )
    .expect("a call");
    assert_eq!(drawn_lock(LOCKER, set), Ok(false), "a set slot never locks");
}
