use super::*;

/// Only a plugin that declares this policy can block a send.
const BLOCKING_HOOK_MANIFEST: &str = r#"{"api":1,"id":"com.example.block","name":"Block","version":"1.0.0",
        "wasm":"plugin.wasm",
        "on_failure":"block",
        "permissions":{"capabilities":["messages.intercept"]},
        "activation":{"on":["event:typing"]}}"#;

fn draft(body: &str) -> Draft {
    Draft {
        room: "room-1".to_owned(),
        body: body.to_owned(),
        reply_to: None,
        attachments: Vec::new(),
        reply_ping: None,
    }
}

fn pre_send(plugin: &PluginId, id: u64, body: &str) -> Request {
    let hook = HookKind::MessagePreSend;
    Request::Hook {
        held: HeldSend {
            id,
            draft: draft(body),
            hook,
            chain: vec![plugin.clone()],
            deadline: Instant::now() + Duration::from_secs(2),
            switcher: None,
        },
        request: Box::new(HookRequest {
            hook,
            subject: HookSubject::Draft(draft(body)),
        }),
    }
}

#[test]
fn a_held_send_loads_the_chain_and_goes_out_with_its_answer() {
    let (_directory, plugin, shared, notices) = setup(HOOK_MANIFEST);
    let (mut session, written, _inbound) = session_stub();

    runtime().block_on(session.on_command(&shared, pre_send(&plugin, 4, "hi")));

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
    let answer = hook_done(hook.id, HookOutcome::Changed(changed), Some(plugin));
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
fn a_blocking_plugin_can_stop_a_send_and_explain_why() {
    let (_directory, plugin, shared, notices) = setup(BLOCKING_HOOK_MANIFEST);
    let (mut session, written, _inbound) = session_stub();

    runtime().block_on(session.on_command(&shared, pre_send(&plugin, 9, "hi")));
    let activate = next_frame(&written);
    assert!(matches!(
        message(&activate),
        ToHelper::Activate { load: Some(_), .. }
    ));
    let hook = next_frame(&written);
    let block = hook_done(
        hook.id,
        HookOutcome::Block {
            reason: "that word isn't allowed here".to_owned(),
        },
        Some(plugin),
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
    let (_directory, plugin, shared, notices) = setup(BLOCKING_HOOK_MANIFEST);
    let (mut session, written, _inbound) = session_stub();

    runtime().block_on(session.on_command(&shared, pre_send(&plugin, 10, "secret")));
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
    let (_directory, plugin, shared, notices) = setup(HOOK_MANIFEST);
    let (mut session, written, _inbound) = session_stub();

    runtime().block_on(session.on_command(&shared, pre_send(&plugin, 21, "hi")));
    let _activate = next_frame(&written);
    let hook = next_frame(&written);

    let block = hook_done(
        hook.id,
        HookOutcome::Block {
            reason: "no".to_owned(),
        },
        Some(plugin),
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
    let (_directory, plugin, shared, notices) = setup(HOOK_MANIFEST);
    let (mut session, written, _inbound) = session_stub();

    runtime().block_on(session.on_command(&shared, pre_send(&plugin, 12, "hi")));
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
        let (_directory, plugin, shared, notices) = setup(manifest);
        let hook = |id| pre_send(&plugin, id, "hi");
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let (mut session, _written, inbound) = session_stub();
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
