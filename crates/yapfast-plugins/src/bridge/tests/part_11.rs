//! From `every_curated_action_needs_its_capability_and_then_reaches_the_application` onward: part 11 of 11.

use super::*;

/// M9's exit for the curated actions: each needs the capability §9.1 gives
/// it, and with it the application is asked to do it.
#[test]
fn every_curated_action_needs_its_capability_and_then_reaches_the_application() {
    for (method, payload, capability, expected) in curated_actions() {
        if let Some(capability) = capability {
            let (answer, notices) = ask_action(method, payload.clone(), &[]);
            let HostReturn::Denied { reason } = answer else {
                panic!("{method} should need `{capability}`: {answer:?}");
            };
            assert!(
                reason.contains(capability.as_str()),
                "{method} names the capability it needs: {reason}"
            );
            assert!(
                notices.recv_timeout(Duration::from_millis(50)).is_err(),
                "{method} reaches no one without `{capability}`"
            );
        }

        let declared: Vec<&str> = capability.map(|c| vec![c.as_str()]).unwrap_or_default();
        let (answer, notices) = ask_action(method, payload, &declared);
        assert!(
            matches!(answer, HostReturn::Pending { .. }),
            "with its capability {method} waits for the application: {answer:?}"
        );
        let notice = notices
            .recv_timeout(Duration::from_secs(2))
            .unwrap_or_else(|_| panic!("{method} should reach the application"));
        let Notice::Call { request, .. } = notice else {
            panic!("{method} asks the application: {notice:?}");
        };
        assert_eq!(request, expected, "{method}");
    }
}

/// §9.1's rule for navigation: it needs no capability, and it does need a
/// person's own hand behind it.
#[test]
fn a_navigation_action_without_a_gesture_is_refused() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(
        directory.path(),
        &action_manifest(&[]),
        b"not a real module",
    );
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();
    let call = HostCall::new(
        call::method::DISCORD_OPEN_ROOM,
        RoomGet {
            room: "room-1".to_owned(),
        },
    )
    .expect("a call payload");
    runtime().block_on(async { session.on_call(&shared, 11, plugin, call) });
    let (id, answer) = returned(&next_frame(&written));
    assert_eq!(id, 11);
    let HostReturn::Denied { reason } = answer else {
        panic!("opening a room with nobody there is refused: {answer:?}");
    };
    assert!(reason.contains("click"), "{reason}");
    assert!(
        notices.recv_timeout(Duration::from_millis(50)).is_err(),
        "the window doesn't move"
    );
}

/// `clipboard.write` follows the send's gesture rule, and takes at most
/// [`limits::MAX_CLIPBOARD_BYTES`] of text, refused whole rather than cut.
#[test]
fn a_clipboard_write_needs_a_click_and_at_most_1_mib() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(
        directory.path(),
        &action_manifest(&["clipboard.write"]),
        b"not a real module",
    );
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();
    let call = HostCall::new(
        call::method::CLIPBOARD_WRITE,
        CopyText {
            text: "1234567890".to_owned(),
        },
    )
    .expect("a call payload");
    runtime().block_on(async { session.on_call(&shared, 12, plugin, call) });
    let (_, answer) = returned(&next_frame(&written));
    let HostReturn::Denied { reason } = answer else {
        panic!("copying with nobody there is refused: {answer:?}");
    };
    assert!(reason.contains("click"), "{reason}");
    assert!(
        notices.recv_timeout(Duration::from_millis(50)).is_err(),
        "the clipboard is left alone"
    );

    let most = "1".repeat(yapfast_plugin_api::limits::MAX_CLIPBOARD_BYTES);
    let (answer, notices) = ask_action(
        call::method::CLIPBOARD_WRITE,
        serde_json::json!({ "text": most }),
        &["clipboard.write"],
    );
    assert!(matches!(answer, HostReturn::Pending { .. }), "{answer:?}");
    let Ok(Notice::Call { request, .. }) = notices.recv_timeout(Duration::from_secs(2)) else {
        panic!("1 MiB of text reaches the application");
    };
    assert_eq!(request, AppCall::Copy { text: most.clone() });

    let (answer, notices) = ask_action(
        call::method::CLIPBOARD_WRITE,
        serde_json::json!({ "text": format!("{most}1") }),
        &["clipboard.write"],
    );
    let HostReturn::Error { message } = answer else {
        panic!("a byte over 1 MiB is refused: {answer:?}");
    };
    assert!(message.contains("at most"), "{message}");
    assert!(
        notices.recv_timeout(Duration::from_millis(50)).is_err(),
        "nothing is copied, not even a part"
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
