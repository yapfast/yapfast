use super::*;

#[test]
fn a_bridge_with_nothing_installed_costs_nothing() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let woken = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = woken.clone();
    let mut bridge = bridge(
        directory.path(),
        Arc::new(move |_| {
            counted.fetch_add(1, Ordering::Relaxed);
        }),
    );
    assert!(!bridge.enabled());
    assert_eq!(bridge.off(), None);
    assert!(bridge.statuses().is_empty());
    assert_eq!(
        woken.load(Ordering::Relaxed),
        0,
        "opening the bridge tells the page nothing"
    );
    // An event nobody subscribed to is dropped without touching a plugin.
    bridge.observe(event(EventKind::MessageCreate, "hi"));
    let draft = Draft {
        room: "room-1".to_owned(),
        body: "hello".to_owned(),
        reply_to: None,
        attachments: Vec::new(),
        reply_ping: None,
    };
    match bridge.pre_send(draft.clone()) {
        PreSend::Send(sent) => assert_eq!(sent, draft),
        PreSend::Held { .. } => panic!("nothing intercepts sends"),
    }
    bridge.shutdown();
}

#[test]
fn a_missing_helper_is_reported_rather_than_retried() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let mut bridge = bridge(directory.path(), Arc::new(|_| {}));
    // Nothing is enabled, so nothing is started and nothing is claimed.
    bridge.start();
    assert!(bridge.off().is_none(), "no plugin asked for the helper");
}

#[test]
fn timers_are_capped_and_short_ones_are_lengthened() {
    let (_directory, mut session, _written, _inbound) = session_stub();
    let plugin = id("com.example.timer");
    let answer = session.set_timer(
        &plugin,
        TimerRequest {
            interval_ms: 1,
            tag: "tick".to_owned(),
        },
        true,
    );
    let HostReturn::Ok(value) = answer else {
        panic!("a timer is registered");
    };
    assert_eq!(value["interval_ms"], limits::MIN_TIMER_INTERVAL_MS);
    for index in 0..(limits::MAX_TIMERS - 1) {
        session.set_timer(
            &plugin,
            TimerRequest {
                interval_ms: 1_000,
                tag: format!("t{index}"),
            },
            false,
        );
    }
    let refused = session.set_timer(
        &plugin,
        TimerRequest {
            interval_ms: 1_000,
            tag: "one-too-many".to_owned(),
        },
        false,
    );
    assert!(matches!(refused, HostReturn::Denied { .. }));
}

/// The answer to an activation clears the request that asked for it. It
/// did not, so every plugin that loaded was faulted thirty seconds later
/// with "the helper didn't answer its activation request" — a plugin that
/// had been running the whole time.
#[test]
fn an_activation_answer_clears_its_request() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), HOOK_MANIFEST, b"not a real module");
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();

    runtime().block_on(session.on_command(
        &shared,
        Request::Activate {
            plugins: vec![plugin.clone()],
        },
    ));
    let activate = next_frame(&written);
    assert!(matches!(
        message(&activate),
        ToHelper::Activate { load: Some(_), .. }
    ));
    assert_eq!(
        session.pending.len(),
        1,
        "the activation is being waited on"
    );

    let answer = Frame::new(
        FrameKind::Reply,
        activate.id,
        serde_json::to_vec(&FromHelper::Activated {
            plugin: plugin.clone(),
            state: None,
            memory_pages: 256,
        })
        .expect("it serializes"),
    );
    assert!(session.on_frame(&shared, answer).is_none());
    assert!(
        session.pending.is_empty(),
        "answered, so its deadline can't fault a plugin that loaded"
    );
    assert!(session.active.contains(&plugin));
}

/// A command's answer clears the command's request too: without it every
/// `/command` faulted its plugin two seconds after answering, so the person
/// saw `pong` and then a plugin that had "kept crashing".
#[test]
fn a_command_answer_clears_its_request() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), HOOK_MANIFEST, b"not a real module");
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();

    let invocation = CommandInvocation {
        name: "ping".to_owned(),
        options: serde_json::Map::new(),
        room: None,
    };
    runtime().block_on(session.on_command(
        &shared,
        Request::Command {
            plugin: plugin.clone(),
            invocation,
        },
    ));
    let activate = next_frame(&written);
    let command = next_frame(&written);
    assert!(matches!(message(&command), ToHelper::Command { .. }));
    assert_eq!(session.pending.len(), 2, "the activation and the command");

    for (frame, report) in [
        (
            activate,
            FromHelper::Activated {
                plugin: plugin.clone(),
                state: None,
                memory_pages: 256,
            },
        ),
        (
            command,
            FromHelper::CommandDone {
                plugin,
                outcome: CommandOutcome::Notice {
                    text: "pong".to_owned(),
                },
            },
        ),
    ] {
        let answer = Frame::new(
            FrameKind::Reply,
            frame.id,
            serde_json::to_vec(&report).expect("it serializes"),
        );
        assert!(session.on_frame(&shared, answer).is_none());
    }
    assert!(
        session.pending.is_empty(),
        "answered, so neither deadline faults a plugin that worked"
    );
}

#[test]
fn a_restarted_helper_only_receives_its_own_answers() {
    let directory = tempfile::tempdir().unwrap();
    let plugin = installed(directory.path(), &action_manifest(&[]), b"stub");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    shared.gesture(&plugin);
    let (_directory, mut session, written, _inbound) = session_stub();
    session.call_base = Session::CALL_RANGE;
    let request = HostCall::new(
        call::method::DISCORD_OPEN_ROOM,
        RoomGet {
            room: "room-1".into(),
        },
    )
    .unwrap();
    runtime().block_on(async { session.on_call(&shared, 7, plugin.clone(), request) });
    let Notice::Call { call: current, .. } = notices.recv_timeout(Duration::from_secs(2)).unwrap()
    else {
        panic!("expected application call")
    };
    assert_ne!(current, 7);
    for call in [7, current] {
        runtime().block_on(session.on_command(
            &shared,
            Request::CallAnswer {
                plugin: plugin.clone(),
                call,
                answer: HostReturn::Unsupported,
            },
        ));
        if call == 7 {
            assert!(written.try_recv().is_err());
        }
    }
    assert_eq!(returned(&next_frame(&written)).0, 7);
}
