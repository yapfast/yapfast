use super::*;

/// A manifest for a plugin that declares the base plugin as a dependency, so
/// it may call it.
pub(super) const BASE_MANIFEST: &str = r#"{"api":1,"id":"com.example.base","name":"Base","version":"1.0.0",
        "wasm":"plugin.wasm",
        "permissions":{"capabilities":[]}}"#;

pub(super) const TOP_MANIFEST: &str = r#"{"api":1,"id":"com.example.top","name":"Top","version":"1.0.0",
        "wasm":"plugin.wasm",
        "dependencies":{"com.example.base":"^1"},
        "permissions":{"capabilities":[]}}"#;

/// A `plugin.call` host call, as a guest builds one.
pub(super) fn call_request(to: &PluginId, function: &str) -> HostCall {
    HostCall::new(
        call::method::PLUGIN_CALL,
        PluginCall {
            plugin: to.clone(),
            function: function.to_owned(),
            args_base64: "aGk=".to_owned(),
        },
    )
    .expect("a call payload")
}

#[test]
fn a_call_reaches_its_callee_and_comes_back_under_the_caller_s_number() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let ids = install_all(directory.path(), &[BASE_MANIFEST, TOP_MANIFEST]);
    let (base, top) = (ids[0].clone(), ids[1].clone());
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();

    // The caller doesn't declare the callee as a dependency of anything
    // else, and the callee is asleep: a call wakes it first.
    session.on_call(&shared, 7, top.clone(), call_request(&base, "answer"));
    let activate = next_frame(&written);
    assert!(
        matches!(message(&activate), ToHelper::Activate { plugin, .. } if plugin == base),
        "the callee is started before it is called"
    );
    let invoke = next_frame(&written);
    assert_eq!(
        message(&invoke),
        ToHelper::Invoke {
            plugin: base,
            function: "answer".to_owned(),
            args_base64: "aGk=".to_owned(),
        }
    );

    let answer = Frame::new(
        FrameKind::Report,
        invoke.id,
        serde_json::to_vec(&FromHelper::Invoked {
            answer_base64: Some("aGVsbG8=".to_owned()),
            fault: None,
        })
        .expect("it serializes"),
    );
    assert!(session.on_frame(&shared, answer).is_none());
    let reply = next_frame(&written);
    assert_eq!(
        message(&reply),
        ToHelper::Return {
            plugin: top,
            call: 7,
            answer: HostReturn::Ok(serde_json::json!({ "answer_base64": "aGVsbG8=" })),
        }
    );
}

#[test]
fn a_call_to_a_plugin_the_caller_does_not_declare_is_refused() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let ids = install_all(directory.path(), &[BASE_MANIFEST, TOP_MANIFEST]);
    let (base, top) = (ids[0].clone(), ids[1].clone());
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();

    // The other way round: base declares nothing, so it may not call top.
    session.on_call(&shared, 3, base.clone(), call_request(&top, "answer"));
    let reply = next_frame(&written);
    let ToHelper::Return {
        plugin,
        call: 3,
        answer,
    } = message(&reply)
    else {
        panic!("a refused call is answered");
    };
    assert_eq!(plugin, base);
    let HostReturn::Denied { reason } = answer else {
        panic!("a call along no declared edge is refused");
    };
    assert!(reason.contains("com.example.top"), "{reason}");
    assert!(reason.contains("dependency"), "{reason}");
}

#[test]
fn a_call_to_a_plugin_that_is_off_is_refused_and_names_it() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let ids = install_all(directory.path(), &[BASE_MANIFEST, TOP_MANIFEST]);
    let (base, top) = (ids[0].clone(), ids[1].clone());
    {
        // The person turned the dependency off.
        let store = Store::open(directory.path()).expect("a store");
        store.set_enabled(&base, false).expect("it is installed");
    }
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    *shared.registry_mut() = Registry::load(&shared.store());
    let (_session_directory, mut session, written, _inbound) = session_stub();

    session.on_call(&shared, 9, top.clone(), call_request(&base, "answer"));
    let reply = next_frame(&written);
    let ToHelper::Return {
        plugin,
        call: 9,
        answer,
    } = message(&reply)
    else {
        panic!("a call to an off plugin is answered");
    };
    assert_eq!(plugin, top);
    assert!(
        matches!(&answer, HostReturn::Denied { reason } if reason.contains("not enabled")),
        "{answer:?}"
    );
}

#[test]
fn a_call_that_would_come_back_around_names_the_chain() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    // Both declare each other, which the graph refuses to order; the entries
    // are still what the registry answers a call's edge from.
    let ids = install_all(
        directory.path(),
        &[
            r#"{"api":1,"id":"com.example.base","name":"Base","version":"1.0.0",
                    "wasm":"plugin.wasm","dependencies":{"com.example.top":"^1"},
                    "permissions":{"capabilities":[]}}"#,
            TOP_MANIFEST,
        ],
    );
    let (base, top) = (ids[0].clone(), ids[1].clone());
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();
    // base is already waiting on a call into top, so top calling base would
    // close the loop.
    session.calls.push(InFlight {
        frame: 1,
        from: base.clone(),
        to: top.clone(),
    });

    session.on_call(&shared, 4, top.clone(), call_request(&base, "answer"));
    let reply = next_frame(&written);
    let ToHelper::Return {
        plugin,
        call: 4,
        answer,
    } = message(&reply)
    else {
        panic!("a looping call is answered, not deadlocked");
    };
    assert_eq!(plugin, top);
    let HostReturn::Denied { reason } = answer else {
        panic!("a loop is refused");
    };
    assert!(reason.contains("com.example.base"), "{reason}");
    assert!(reason.contains("com.example.top"), "{reason}");
    assert!(reason.contains('→'), "{reason}");
}

#[test]
fn a_publish_reaches_the_subscribers_and_stops_when_one_leaves() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let ids = install_all(directory.path(), &[BASE_MANIFEST, TOP_MANIFEST]);
    let (base, top) = (ids[0].clone(), ids[1].clone());
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();

    let subscribed = session.subscribe(
        &shared,
        &base,
        HostCall::new(
            call::method::PLUGIN_SUBSCRIBE,
            PluginSubscribe {
                topic: "notes".to_owned(),
                cancel: false,
            },
        )
        .expect("a subscribe payload"),
    );
    assert_eq!(
        subscribed,
        HostReturn::Ok(serde_json::json!({ "topic": "notes", "subscribed": true }))
    );

    let published = session.answer(
        &shared,
        &top,
        HostCall::new(
            call::method::PLUGIN_PUBLISH,
            yapfast_plugin_api::call::PluginPublish {
                topic: "notes".to_owned(),
                payload: serde_json::json!({ "body": "hi" }),
            },
        )
        .expect("a publish payload"),
    );
    assert_eq!(
        published,
        HostReturn::Ok(serde_json::json!({ "delivered": 1 }))
    );
    // A publish is coalesced, so it arrives with the window the events wait
    // in: the subscriber is called once, with the topic in its batch.
    std::thread::sleep(Duration::from_millis(COALESCE_MS + 50));
    session.on_tick(&shared);
    let activate = next_frame(&written);
    assert!(matches!(message(&activate), ToHelper::Activate { .. }));
    let batch = next_frame(&written);
    let ToHelper::Event { plugin, topics, .. } = message(&batch) else {
        panic!("a topic arrives as an event batch");
    };
    assert_eq!(plugin, base);
    assert_eq!(topics.len(), 1);
    assert_eq!(topics[0].topic, "notes");
    assert_eq!(topics[0].from, top);
    assert_eq!(topics[0].payload, serde_json::json!({ "body": "hi" }));

    // Leaving the topic stops it: nothing is delivered.
    session.subscribe(
        &shared,
        &base,
        HostCall::new(
            call::method::PLUGIN_SUBSCRIBE,
            PluginSubscribe {
                topic: "notes".to_owned(),
                cancel: true,
            },
        )
        .expect("a subscribe payload"),
    );
    let published = session.answer(
        &shared,
        &top,
        HostCall::new(
            call::method::PLUGIN_PUBLISH,
            yapfast_plugin_api::call::PluginPublish {
                topic: "notes".to_owned(),
                payload: serde_json::json!(1),
            },
        )
        .expect("a publish payload"),
    );
    assert_eq!(
        published,
        HostReturn::Ok(serde_json::json!({ "delivered": 0 }))
    );
}

#[test]
fn an_update_stops_dependents_first_and_no_dependent_runs_against_nothing() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let ids = install_all(directory.path(), &[BASE_MANIFEST, TOP_MANIFEST]);
    let (base, top) = (ids[0].clone(), ids[1].clone());
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();
    // Both are up, which is what an update finds.
    session.active.insert(base.clone());
    session.active.insert(top.clone());

    runtime().block_on(session.on_command(
        &shared,
        Request::Swap {
            plugin: base.clone(),
            stop: vec![top.clone()],
            start: vec![top.clone()],
        },
    ));
    // The dependent goes first: nothing is left needing the plugin while it
    // is replaced.
    let stop_top = next_frame(&written);
    assert_eq!(
        message(&stop_top),
        ToHelper::Deactivate {
            plugin: top.clone()
        }
    );
    assert!(
        written.recv_timeout(Duration::from_millis(100)).is_err(),
        "nothing else moves until the helper says the dependent is gone"
    );
    session.on_frame(
        &shared,
        Frame::new(
            FrameKind::Report,
            stop_top.id,
            serde_json::to_vec(&FromHelper::Deactivated {
                plugin: top.clone(),
                state: None,
            })
            .expect("it serializes"),
        ),
    );

    // Now the plugin itself: its old instance says goodbye, and its state is
    // what the next activation is given.
    let stop_base = next_frame(&written);
    assert_eq!(
        message(&stop_base),
        ToHelper::Deactivate {
            plugin: base.clone()
        }
    );
    session.on_frame(
        &shared,
        Frame::new(
            FrameKind::Report,
            stop_base.id,
            serde_json::to_vec(&FromHelper::Deactivated {
                plugin: base.clone(),
                state: Some(r#"{"seen":3}"#.to_owned()),
            })
            .expect("it serializes"),
        ),
    );

    // The replacement is loaded and started, still before the dependent.
    let start_base = next_frame(&written);
    let ToHelper::Activate {
        plugin: started,
        load: Some(load),
    } = message(&start_base)
    else {
        panic!("the replacement is activated with its module");
    };
    assert_eq!(started, base);
    assert_eq!(
        load.state.as_deref(),
        Some(r#"{"seen":3}"#),
        "the state a plugin handed on crosses the swap"
    );

    // A dependent calling the plugin now waits rather than being told it is
    // not installed: this is the window the milestone is about.
    session.on_call(&shared, 11, top.clone(), call_request(&base, "answer"));
    assert!(
        written.recv_timeout(Duration::from_millis(100)).is_err(),
        "the call waits for the swap instead of being refused"
    );

    session.on_frame(
        &shared,
        Frame::new(
            FrameKind::Report,
            start_base.id,
            serde_json::to_vec(&FromHelper::Activated {
                plugin: base.clone(),
                state: None,
                memory_pages: 64,
            })
            .expect("it serializes"),
        ),
    );
    // Only now does the dependent come back.
    let start_top = next_frame(&written);
    assert!(
        matches!(message(&start_top), ToHelper::Activate { plugin, .. } if plugin == top),
        "the dependent starts after its dependency is back"
    );
    session.on_frame(
        &shared,
        Frame::new(
            FrameKind::Report,
            start_top.id,
            serde_json::to_vec(&FromHelper::Activated {
                plugin: top,
                state: None,
                memory_pages: 64,
            })
            .expect("it serializes"),
        ),
    );
    // And the call it made during the swap is answered by the plugin it was
    // meant for.
    let invoke = next_frame(&written);
    assert_eq!(
        message(&invoke),
        ToHelper::Invoke {
            plugin: base,
            function: "answer".to_owned(),
            args_base64: "aGk=".to_owned(),
        }
    );
}

#[test]
fn turning_a_dependency_off_turns_off_what_needs_it() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let ids = install_all(directory.path(), &[BASE_MANIFEST, TOP_MANIFEST]);
    let (base, top) = (ids[0].clone(), ids[1].clone());
    let (wake, _notices) = notice_channel();
    let mut bridge = bridge(directory.path(), wake);

    bridge.set_enabled(&base, false).expect("it is installed");
    let statuses = bridge.statuses();
    for plugin in [&base, &top] {
        let status = statuses
            .iter()
            .find(|(id, _)| id == plugin)
            .map(|(_, status)| status.clone());
        assert_eq!(
            status,
            Some(PluginStatus::Installed),
            "{plugin} is off, and so is what needed it"
        );
    }
}
