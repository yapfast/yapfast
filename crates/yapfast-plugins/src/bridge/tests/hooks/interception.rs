use super::*;

/// Holds a hook that isn't a message through the session these tests own,
/// as `Bridge::typing` and `Bridge::attachment` do through the bridge.
pub(super) fn hold(
    session: &mut Session,
    shared: &Arc<Shared>,
    id: u64,
    hook: HookKind,
    subject: HookSubject,
    room: &str,
) -> Option<u64> {
    let held = held_hook(shared, id, hook, room)?;
    runtime().block_on(session.on_command(
        shared,
        Request::Hook {
            held,
            request: Box::new(HookRequest { hook, subject }),
        },
    ));
    Some(id)
}

pub(super) fn typing(room: &str) -> HookSubject {
    HookSubject::Typing(TypingPending {
        room: room.to_owned(),
    })
}

/// A manifest for a plugin that may withhold typing, and one that may
/// rename an upload: each needs the capability its hook names.
pub(super) const TYPING_MANIFEST: &str = r#"{"api":1,"id":"com.example.typing","name":"Typing","version":"1.0.0",
        "wasm":"plugin.wasm",
        "permissions":{"capabilities":["typing.intercept"]}}"#;

#[test]
fn a_typing_indicator_is_held_for_a_chain_and_goes_when_it_answers() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), TYPING_MANIFEST, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();

    let held = hold(
        &mut session,
        &shared,
        7,
        HookKind::TypingPreSend,
        typing("room-1"),
        "room-1",
    )
    .expect("a chain holds the indicator");
    let activate = next_frame(&written);
    assert!(matches!(
        message(&activate),
        ToHelper::Activate { plugin: started, .. } if started == plugin
    ));
    let hook = next_frame(&written);
    let ToHelper::Hook { chain, request, .. } = message(&hook) else {
        panic!("the second frame is the chain");
    };
    assert_eq!(chain, vec![plugin]);
    assert_eq!(request.hook, HookKind::TypingPreSend);
    assert_eq!(
        request.subject,
        HookSubject::Typing(TypingPending {
            room: "room-1".to_owned()
        }),
        "an indicator has a room and nothing to change"
    );

    assert!(
        session
            .on_frame(&shared, hook_done(hook.id, HookOutcome::Unchanged, None))
            .is_none()
    );
    assert_eq!(
        notices
            .recv_timeout(Duration::from_secs(2))
            .expect("a notice"),
        Notice::Typing {
            id: held,
            room: "room-1".to_owned()
        },
        "the application sends the indicator the chain let go"
    );
}

#[test]
fn a_plugin_that_may_hide_typing_withholds_the_indicator() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), TYPING_MANIFEST, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();

    hold(
        &mut session,
        &shared,
        8,
        HookKind::TypingPreSend,
        typing("room-1"),
        "room-1",
    )
    .expect("a chain holds it");
    let activate = next_frame(&written);
    assert!(matches!(message(&activate), ToHelper::Activate { .. }));
    let hook = next_frame(&written);
    assert!(matches!(message(&hook), ToHelper::Hook { .. }));

    // `typing.intercept` is the grant: the plugin is in this chain because
    // the person said it may hide the indicator, so its refusal is honoured
    // without `on_failure: "block"`, which is about messages.
    assert!(
        session
            .on_frame(
                &shared,
                hook_done(
                    hook.id,
                    HookOutcome::Block {
                        reason: "typing is off".to_owned(),
                    },
                    Some(plugin),
                ),
            )
            .is_none()
    );
    assert!(
        notices.recv_timeout(Duration::from_millis(50)).is_err(),
        "a withheld indicator is not sent, and the person isn't told"
    );
}

#[test]
fn a_file_is_held_for_the_upload_chain_and_comes_back_renamed() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), UPLOAD_MANIFEST, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();

    let pending = AttachmentPending {
        room: "room-1".to_owned(),
        name: "cat.JPG".to_owned(),
        bytes: 2_048,
        content_type: Some("image/jpeg".to_owned()),
        upload: 0,
        hold: false,
    };
    let held = hold(
        &mut session,
        &shared,
        9,
        HookKind::AttachmentPreUpload,
        HookSubject::Attachment(pending.clone()),
        "room-1",
    )
    .expect("a chain holds the file");
    let activate = next_frame(&written);
    assert!(matches!(message(&activate), ToHelper::Activate { .. }));
    let hook = next_frame(&written);
    let ToHelper::Hook { chain, request, .. } = message(&hook) else {
        panic!("the second frame is the chain");
    };
    assert_eq!(chain, vec![plugin.clone()]);
    assert_eq!(request.subject, HookSubject::Attachment(pending.clone()));

    let renamed = AttachmentPending {
        name: "cat.jpg".to_owned(),
        ..pending
    };
    assert!(
        session
            .on_frame(
                &shared,
                hook_done(
                    hook.id,
                    HookOutcome::Changed(HookSubject::Attachment(renamed)),
                    Some(plugin),
                ),
            )
            .is_none()
    );
    assert_eq!(
        notices
            .recv_timeout(Duration::from_secs(2))
            .expect("a notice"),
        Notice::Attachment {
            id: held,
            name: Some("cat.jpg".to_owned()),
            blocked: None,
        }
    );
}

#[test]
fn every_hook_reaches_a_chain() {
    // `activity_pre_publish` too, since the session asks the application's
    // filter before it publishes (`presence_filter.rs`).
    let missing: Vec<HookKind> = HookKind::ALL
        .into_iter()
        .filter(|hook| !HookKind::DISPATCHED.contains(hook))
        .collect();
    assert_eq!(
        missing,
        Vec::<HookKind>::new(),
        "every hook reaches a chain"
    );
}

#[test]
fn nothing_holds_what_no_plugin_intercepts() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    // This one intercepts sends, and neither typing nor uploads.
    installed(directory.path(), HOOK_MANIFEST, b"not a real module");
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();

    assert!(
        hold(
            &mut session,
            &shared,
            10,
            HookKind::TypingPreSend,
            typing("room-1"),
            "room-1",
        )
        .is_none()
    );
    assert!(
        hold(
            &mut session,
            &shared,
            11,
            HookKind::AttachmentPreUpload,
            HookSubject::Attachment(AttachmentPending {
                room: "room-1".to_owned(),
                name: "a.txt".to_owned(),
                bytes: 1,
                content_type: None,
                upload: 0,
                hold: false,
            }),
            "room-1",
        )
        .is_none()
    );
    assert!(
        written.recv_timeout(Duration::from_millis(50)).is_err(),
        "nothing is asked of a helper when nothing intercepts"
    );
}
