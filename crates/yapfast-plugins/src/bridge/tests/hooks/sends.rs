use super::*;

/// The same, for a plugin whose `block` outcome may stop a send: that is
/// what `on_failure` says, and it needs the capability the one above has.
pub(super) const BLOCKING_HOOK_MANIFEST: &str = r#"{"api":1,"id":"com.example.block","name":"Block","version":"1.0.0",
        "wasm":"plugin.wasm",
        "on_failure":"block",
        "permissions":{"capabilities":["messages.intercept"]},
        "activation":{"on":["event:typing"]}}"#;

pub(super) fn draft(body: &str) -> Draft {
    Draft {
        room: "room-1".to_owned(),
        body: body.to_owned(),
        reply_to: None,
        attachments: Vec::new(),
        reply_ping: None,
    }
}

#[test]
fn a_held_send_loads_the_chain_and_goes_out_with_its_answer() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), HOOK_MANIFEST, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();

    let held = HeldSend {
        id: 4,
        draft: draft("hi"),
        hook: HookKind::MessagePreSend,
        chain: vec![plugin.clone()],
        deadline: Instant::now() + Duration::from_millis(100),
        switcher: None,
    };
    let request = HookRequest {
        hook: HookKind::MessagePreSend,
        subject: HookSubject::Draft(draft("hi")),
    };
    runtime().block_on(session.on_command(
        &shared,
        Request::Hook {
            held,
            request: Box::new(request),
        },
    ));

    // The module travels with the activation — one request for the phase —
    // and only then does the chain see the draft: frames are handled in order.
    let activate = next_frame(&written);
    assert!(matches!(
        message(&activate),
        ToHelper::Activate { plugin: started, load: Some(module) }
            if started == plugin && module.memory_pages > 0
    ));
    let hook = next_frame(&written);
    let ToHelper::Hook { chain, .. } = message(&hook) else {
        panic!("the third frame should be the chain");
    };
    assert_eq!(chain, vec![plugin.clone()]);

    let changed = HookSubject::Draft(draft("HELLO"));
    let answer = Frame::new(
        FrameKind::Report,
        hook.id,
        serde_json::to_vec(&FromHelper::HookDone {
            outcome: HookOutcome::Changed(changed),
            failures: Vec::new(),
            by: Some(plugin),
        })
        .expect("it serializes"),
    );
    assert!(session.on_frame(&shared, answer).is_none());
    assert_eq!(
        notices
            .recv_timeout(Duration::from_secs(2))
            .expect("a notice"),
        Notice::SendReady {
            id: 4,
            draft: draft("HELLO"),
        }
    );
}

#[test]
fn a_blocked_send_says_why_and_a_failed_chain_lets_it_through() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(
        directory.path(),
        BLOCKING_HOOK_MANIFEST,
        b"not a real module",
    );
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();

    let held = HeldSend {
        id: 9,
        draft: draft("hi"),
        hook: HookKind::MessagePreSend,
        chain: vec![plugin.clone()],
        deadline: Instant::now() + Duration::from_millis(100),
        switcher: None,
    };
    let request = HookRequest {
        hook: HookKind::MessagePreSend,
        subject: HookSubject::Draft(draft("hi")),
    };
    runtime().block_on(session.on_command(
        &shared,
        Request::Hook {
            held,
            request: Box::new(request),
        },
    ));
    let activate = next_frame(&written);
    assert!(matches!(
        message(&activate),
        ToHelper::Activate { load: Some(_), .. }
    ));
    let hook = next_frame(&written);
    let block = Frame::new(
        FrameKind::Report,
        hook.id,
        serde_json::to_vec(&FromHelper::HookDone {
            outcome: HookOutcome::Block {
                reason: "that word isn't allowed here".to_owned(),
            },
            failures: Vec::new(),
            by: Some(plugin),
        })
        .expect("it serializes"),
    );
    assert!(session.on_frame(&shared, block).is_none());
    assert_eq!(
        notices
            .recv_timeout(Duration::from_secs(2))
            .expect("a notice"),
        Notice::SendBlocked {
            id: 9,
            reason: "that word isn't allowed here".to_owned(),
        }
    );
}

/// A plugin whose manifest says a message doesn't go without it, and that
/// trapped: the message is held back with a reason rather than sent as the
/// person wrote it, which for a plugin that encrypts would be plain text.
#[test]
fn a_blocking_plugin_that_fails_holds_the_message_back() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(
        directory.path(),
        BLOCKING_HOOK_MANIFEST,
        b"not a real module",
    );
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();

    let held = HeldSend {
        id: 10,
        draft: draft("secret"),
        hook: HookKind::MessagePreSend,
        chain: vec![plugin.clone()],
        deadline: Instant::now() + Duration::from_millis(100),
        switcher: None,
    };
    let request = HookRequest {
        hook: HookKind::MessagePreSend,
        subject: HookSubject::Draft(draft("secret")),
    };
    runtime().block_on(session.on_command(
        &shared,
        Request::Hook {
            held,
            request: Box::new(request),
        },
    ));
    let _activate = next_frame(&written);
    let hook = next_frame(&written);
    let failed = Frame::new(
        FrameKind::Report,
        hook.id,
        serde_json::to_vec(&FromHelper::HookDone {
            outcome: HookOutcome::Unchanged,
            failures: vec![(
                plugin,
                Fault {
                    kind: yapfast_plugin_api::message::FaultKind::Trap,
                    reason: "unreachable".to_owned(),
                },
            )],
            by: None,
        })
        .expect("it serializes"),
    );
    assert!(session.on_frame(&shared, failed).is_none());
    let notice = notices
        .recv_timeout(Duration::from_secs(2))
        .expect("a notice");
    let Notice::SendBlocked { id, reason } = notice else {
        panic!("the message doesn't go out unchecked: {notice:?}");
    };
    assert_eq!(id, 10);
    assert!(reason.contains("Block"), "{reason}");
}

/// A plugin that answers `block` without `on_failure: "block"` in its
/// manifest can't stop the send: the message goes as the person wrote it.
/// The capability puts a plugin in the chain; only the manifest says its
/// failure may hold a message back.
#[test]
fn a_block_from_a_plugin_that_did_not_ask_to_block_fails_open() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), HOOK_MANIFEST, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();

    let held = HeldSend {
        id: 21,
        draft: draft("hi"),
        hook: HookKind::MessagePreSend,
        chain: vec![plugin.clone()],
        deadline: Instant::now() + Duration::from_millis(100),
        switcher: None,
    };
    let request = HookRequest {
        hook: HookKind::MessagePreSend,
        subject: HookSubject::Draft(draft("hi")),
    };
    runtime().block_on(session.on_command(
        &shared,
        Request::Hook {
            held,
            request: Box::new(request),
        },
    ));
    let _activate = next_frame(&written);
    let hook = next_frame(&written);

    let block = Frame::new(
        FrameKind::Report,
        hook.id,
        serde_json::to_vec(&FromHelper::HookDone {
            outcome: HookOutcome::Block {
                reason: "no".to_owned(),
            },
            failures: Vec::new(),
            by: Some(plugin),
        })
        .expect("it serializes"),
    );
    assert!(session.on_frame(&shared, block).is_none());
    assert_eq!(
        notices
            .recv_timeout(Duration::from_secs(2))
            .expect("a notice"),
        Notice::SendReady {
            id: 21,
            draft: draft("hi"),
        },
        "a block nobody declared is the fail-open answer"
    );
}

#[test]
fn a_send_goes_out_unchanged_when_the_process_ends() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), HOOK_MANIFEST, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();

    let held = HeldSend {
        id: 12,
        draft: draft("hi"),
        hook: HookKind::MessagePreSend,
        chain: vec![plugin],
        deadline: Instant::now() + Duration::from_millis(100),
        switcher: None,
    };
    let request = HookRequest {
        hook: HookKind::MessagePreSend,
        subject: HookSubject::Draft(draft("hi")),
    };
    runtime().block_on(session.on_command(
        &shared,
        Request::Hook {
            held,
            request: Box::new(request),
        },
    ));
    let activate = next_frame(&written);
    assert!(matches!(
        message(&activate),
        ToHelper::Activate { load: Some(_), .. }
    ));
    let _hook = next_frame(&written);

    // The helper went away with the send still waiting: the message goes as
    // the person wrote it rather than never arriving.
    session.finish_hooks(&shared);
    assert_eq!(
        notices
            .recv_timeout(Duration::from_secs(2))
            .expect("a notice"),
        Notice::SendReady {
            id: 12,
            draft: draft("hi"),
        }
    );
}

#[test]
fn startup_failures_finish_each_send_according_to_its_chain() {
    for manifest in [HOOK_MANIFEST, BLOCKING_HOOK_MANIFEST] {
        let directory = tempfile::tempdir().unwrap();
        let plugin = installed(directory.path(), manifest, b"stub");
        let (wake, notices) = notice_channel();
        let shared = shared(directory.path(), wake);
        let hook = |id| Request::Hook {
            held: HeldSend {
                id,
                draft: draft("hi"),
                hook: HookKind::MessagePreSend,
                chain: vec![plugin.clone()],
                deadline: Instant::now() + Duration::from_secs(2),
                switcher: None,
            },
            request: Box::new(HookRequest {
                hook: HookKind::MessagePreSend,
                subject: HookSubject::Draft(draft("hi")),
            }),
        };
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let (_dir, mut session, _written, inbound) = session_stub();
        session.queue(hook(1));
        session.held.push(hook(2));
        drop(inbound);
        let rt = runtime();
        assert!(matches!(
            rt.block_on(session.run(&shared, &mut rx)),
            Ending::Gone(_)
        ));
        session.finish_hooks(&shared);

        // A missing helper also leaves the command that triggered startup
        // outside the receiver, with later sends still in it.
        tx.send(hook(4)).unwrap();
        rt.block_on(stand_down(
            &shared,
            &mut rx,
            Some(hook(3)),
            "missing helper".into(),
        ));
        let mut finished = Vec::new();
        for notice in notices.try_iter() {
            match notice {
                Notice::SendReady {
                    id,
                    draft: original,
                } => {
                    assert_eq!(manifest, HOOK_MANIFEST);
                    assert_eq!(original, draft("hi"));
                    finished.push(id);
                }
                Notice::SendBlocked { id, .. } => {
                    assert_eq!(manifest, BLOCKING_HOOK_MANIFEST);
                    finished.push(id);
                }
                _ => {}
            }
        }
        assert_eq!(finished, [1, 2, 3, 4]);
    }
}
