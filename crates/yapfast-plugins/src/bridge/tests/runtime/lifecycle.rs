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
        ..Default::default()
    };
    match bridge.pre_send(draft.clone()) {
        PreSend::Send(sent) => assert_eq!(sent, draft),
        PreSend::Held { .. } => panic!("nothing intercepts sends"),
    }
    bridge.start();
    assert!(bridge.off().is_none(), "no plugin asked for the helper");
    bridge.shutdown();
}

#[test]
fn timers_are_capped_and_short_ones_are_lengthened() {
    let mut session = session_stub().0;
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
    assert_eq!(
        value,
        serde_json::json!({
            "tag":"tick", "interval_ms":limits::MIN_TIMER_INTERVAL_MS, "repeating":true
        })
    );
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

#[test]
fn activation_and_command_replies_each_clear_their_own_deadline() {
    let (_directory, plugin, shared, _notices) = setup(HOOK_MANIFEST);
    let (mut session, written, _inbound) = session_stub();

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
    assert!(matches!(
        message(&activate),
        ToHelper::Activate { load: Some(_), .. }
    ));
    assert!(matches!(message(&command), ToHelper::Command { .. }));
    assert_eq!(session.pending.len(), 2);

    let reply = |id, report: FromHelper| {
        Frame::new(FrameKind::Reply, id, serde_json::to_vec(&report).unwrap())
    };
    let activated = reply(
        activate.id,
        FromHelper::Activated {
            plugin: plugin.clone(),
            state: None,
            memory_pages: 256,
        },
    );
    assert!(session.on_frame(&shared, activated).is_none());
    assert!(session.active.contains(&plugin));
    assert_eq!(session.pending.len(), 1);
    assert!(session.pending.contains_key(&command.id));

    let done = reply(
        command.id,
        FromHelper::CommandDone {
            plugin,
            outcome: CommandOutcome::Notice {
                text: "pong".into(),
            },
        },
    );
    assert!(session.on_frame(&shared, done).is_none());
    assert!(
        session.pending.is_empty(),
        "a completed request must not time out"
    );
}

#[test]
fn a_restarted_helper_only_receives_its_own_answers() {
    let (_directory, plugin, shared, notices) = setup(&action_manifest(&[]));
    shared.gesture(&plugin);
    let (mut session, written, _inbound) = session_stub();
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
