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

fn typing(room: &str) -> HookSubject {
    HookSubject::Typing(TypingPending {
        room: room.to_owned(),
    })
}

const TYPING_MANIFEST: &str = r#"{"api":1,"id":"com.example.typing","name":"Typing","version":"1.0.0",
        "wasm":"plugin.wasm",
        "permissions":{"capabilities":["typing.intercept"]}}"#;

#[test]
fn typing_waits_for_the_chain_and_only_goes_out_if_allowed() {
    for outcome in [
        HookOutcome::Unchanged,
        HookOutcome::Block {
            reason: "typing is off".into(),
        },
    ] {
        let (_directory, plugin, shared, notices) = setup(TYPING_MANIFEST);
        let (mut session, written, _inbound) = session_stub();
        let held = hold(
            &mut session,
            &shared,
            7,
            HookKind::TypingPreSend,
            typing("room-1"),
            "room-1",
        )
        .expect("an intercepted indicator");
        assert!(
            matches!(message(&next_frame(&written)), ToHelper::Activate { plugin: started, .. } if started == plugin)
        );
        let hook = next_frame(&written);
        let ToHelper::Hook { chain, request, .. } = message(&hook) else {
            panic!("expected the typing hook");
        };
        assert_eq!(chain, std::slice::from_ref(&plugin));
        assert_eq!(request.hook, HookKind::TypingPreSend);
        assert_eq!(request.subject, typing("room-1"));
        assert!(notices.try_recv().is_err(), "wait for the chain");
        // The typing permission itself allows withholding an indicator.
        let blocked = matches!(outcome, HookOutcome::Block { .. });
        let answer = hook_done(hook.id, outcome, blocked.then_some(plugin));
        assert!(session.on_frame(&shared, answer).is_none());
        assert_eq!(
            notices.try_recv().ok(),
            (!blocked).then(|| Notice::Typing {
                id: held,
                room: "room-1".into()
            })
        );
    }
}

#[test]
fn a_file_is_held_for_the_upload_chain_and_comes_back_renamed() {
    let (_directory, plugin, shared, notices) = setup(UPLOAD_MANIFEST);
    let (mut session, written, _inbound) = session_stub();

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
    for hook in HookKind::ALL {
        assert!(HookKind::DISPATCHED.contains(&hook), "{hook:?}");
    }
}

#[test]
fn nothing_holds_what_no_plugin_intercepts() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    // This one intercepts sends, and neither typing nor uploads.
    installed(directory.path(), HOOK_MANIFEST);
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (mut session, written, _inbound) = session_stub();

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
        written.try_recv().is_err(),
        "nothing is asked of a helper when nothing intercepts"
    );
}
