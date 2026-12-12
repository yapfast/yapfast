use super::actions::ask_action;
use super::*;

/// A plugin that may send messages, and may write the composer.
pub(super) const SENDER_MANIFEST: &str = r#"{"api":1,"id":"com.example.sender","name":"Sender",
        "version":"1.0.0","wasm":"plugin.wasm",
        "permissions":{"capabilities":["messages.send"]}}"#;

#[test]
fn a_send_without_a_gesture_names_the_capability_it_needs() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), SENDER_MANIFEST, b"not a real module");
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();

    let call = HostCall::new(
        call::method::MESSAGES_SEND,
        SendMessage {
            room: "room-1".to_owned(),
            body: "hi".to_owned(),
            files: Vec::new(),
            attachments: Vec::new(),
        },
    )
    .expect("a call payload");
    runtime().block_on(async { session.on_call(&shared, 7, plugin, call) });

    let (id, answer) = returned(&next_frame(&written));
    assert_eq!(id, 7);
    let HostReturn::Denied { reason } = answer else {
        panic!("a send nobody asked for is refused");
    };
    assert!(reason.contains("messages.send.background"), "{reason}");
}

#[test]
fn another_plugins_gesture_is_no_gesture_for_this_one() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), SENDER_MANIFEST, b"not a real module");
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();

    // The person clicked another plugin's button a moment ago; this one was
    // asked for nothing.
    shared.gesture(&PluginId::parse("com.example.other").expect("an id"));
    let call = HostCall::new(
        call::method::MESSAGES_SEND,
        SendMessage {
            room: "room-1".to_owned(),
            body: "hi".to_owned(),
            files: Vec::new(),
            attachments: Vec::new(),
        },
    )
    .expect("a call payload");
    runtime().block_on(async { session.on_call(&shared, 10, plugin, call) });

    let (_, answer) = returned(&next_frame(&written));
    let HostReturn::Denied { reason } = answer else {
        panic!("a send behind someone else's gesture is refused: {answer:?}");
    };
    assert!(reason.contains("messages.send.background"), "{reason}");
}

#[test]
fn a_delete_without_a_gesture_is_held_to_the_send_rails() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), SENDER_MANIFEST, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();

    // `messages.send` alone once let a plugin delete or react in the
    // background, with no rate limit: everything a moderator can reach.
    let call = HostCall::new(
        call::method::MESSAGES_DELETE,
        yapfast_plugin_api::call::MessageRef {
            room: "room-1".to_owned(),
            message: "message-1".to_owned(),
        },
    )
    .expect("a call payload");
    runtime().block_on(async { session.on_call(&shared, 9, plugin, call) });

    let (id, answer) = returned(&next_frame(&written));
    assert_eq!(id, 9);
    let HostReturn::Denied { reason } = answer else {
        panic!("a delete nobody asked for is refused: {answer:?}");
    };
    assert!(reason.contains("messages.send.background"), "{reason}");
    assert!(
        notices.recv_timeout(Duration::from_millis(50)).is_err(),
        "nothing is deleted"
    );
}

#[test]
fn a_send_the_person_just_acted_for_goes_to_the_application() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), SENDER_MANIFEST, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();

    // The person typed a moment ago, which is the gesture a send stands
    // behind.
    shared.gesture(&plugin);
    let call = HostCall::new(
        call::method::MESSAGES_SEND,
        SendMessage {
            room: "room-1".to_owned(),
            body: "hi".to_owned(),
            files: Vec::new(),
            attachments: Vec::new(),
        },
    )
    .expect("a call payload");
    runtime().block_on(async { session.on_call(&shared, 8, plugin.clone(), call) });

    let notice = notices
        .recv_timeout(Duration::from_secs(2))
        .expect("a notice");
    let Notice::Call {
        plugin: asked_by,
        call: answered_under,
        request,
    } = notice
    else {
        panic!("a send is the application's to do: {notice:?}");
    };
    assert_eq!(asked_by, plugin);
    assert_eq!(answered_under, 8);
    assert_eq!(
        request,
        AppCall::Send {
            room: "room-1".to_owned(),
            body: "hi".to_owned(),
            files: Vec::new(),
            made: Vec::new(),
            agent: false,
        }
    );
    assert!(
        written.recv_timeout(Duration::from_millis(50)).is_err(),
        "the guest waits for the application's answer, not this thread's"
    );
}

#[test]
fn six_sends_in_ten_seconds_are_one_too_many() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), SENDER_MANIFEST, b"not a real module");
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();
    shared.gesture(&plugin);
    for call in 1..=6u64 {
        let request = HostCall::new(
            call::method::MESSAGES_SEND,
            SendMessage {
                room: "room-1".to_owned(),
                body: format!("{call}"),
                files: Vec::new(),
                attachments: Vec::new(),
            },
        )
        .expect("a call payload");
        runtime().block_on(async { session.on_call(&shared, call, plugin.clone(), request) });
    }
    // The first five went to the application and wrote nothing; the sixth
    // is refused here, which is the frame this sees.
    let (id, answer) = returned(&next_frame(&written));
    assert_eq!(id, 6);
    let HostReturn::Denied { reason } = answer else {
        panic!("the sixth send in ten seconds is refused");
    };
    assert!(reason.contains("5 messages"), "{reason}");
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
