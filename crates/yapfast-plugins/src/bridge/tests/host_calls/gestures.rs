use super::actions::ask_action;
use super::*;

/// A plugin that may send messages, and may write the composer.
const SENDER_MANIFEST: &str = r#"{"api":1,"id":"com.example.sender","name":"Sender",
        "version":"1.0.0","wasm":"plugin.wasm",
        "permissions":{"capabilities":["messages.send"]}}"#;

fn send(body: &str) -> HostCall {
    HostCall::new(
        call::method::MESSAGES_SEND,
        SendMessage {
            room: "room-1".into(),
            body: body.into(),
            files: Vec::new(),
            attachments: Vec::new(),
        },
    )
    .expect("a send")
}

#[test]
fn sending_or_deleting_requires_the_callers_own_gesture() {
    let delete = HostCall::new(
        call::method::MESSAGES_DELETE,
        yapfast_plugin_api::call::MessageRef {
            room: "room-1".into(),
            message: "message-1".into(),
        },
    )
    .expect("a delete");
    for (call, other_clicked) in [(send("hi"), false), (send("hi"), true), (delete, false)] {
        let (_directory, plugin, shared, notices) = setup(SENDER_MANIFEST);
        if other_clicked {
            shared.gesture(&id("com.example.other"));
        }
        let answer = call_host(&shared, &plugin, &call.method, call.payload);
        refused_for(&answer, "messages.send.background");
        assert!(
            notices.try_recv().is_err(),
            "{} reached the application",
            call.method
        );
    }
}

#[test]
fn a_send_the_person_just_acted_for_goes_to_the_application() {
    let (_directory, plugin, shared, notices) = setup(SENDER_MANIFEST);
    let (mut session, written, _inbound) = session_stub();

    // The person typed a moment ago, which is the gesture a send stands
    // behind.
    shared.gesture(&plugin);
    runtime().block_on(async { session.on_call(&shared, 8, plugin.clone(), send("hi")) });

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
        written.try_recv().is_err(),
        "the guest waits for the application's answer, not this thread's"
    );
}

#[test]
fn six_sends_in_ten_seconds_are_one_too_many() {
    let (_directory, plugin, shared, _notices) = setup(SENDER_MANIFEST);
    let (mut session, written, _inbound) = session_stub();
    shared.gesture(&plugin);
    for call in 1..=6u64 {
        let request = send(&call.to_string());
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

#[test]
fn moving_between_rooms_requires_a_click_but_closing_the_side_pane_does_not() {
    let (_directory, plugin, shared, notices) = setup(&action_manifest(&[]));
    for (method, payload) in [
        (
            call::method::DISCORD_OPEN_ROOM,
            serde_json::json!({"room":"room-1"}),
        ),
        (
            call::method::UI_OPEN_BESIDE,
            serde_json::json!({"room":"room-1"}),
        ),
        (call::method::UI_SWAP_BESIDE, serde_json::json!({})),
    ] {
        let answer = call_host(&shared, &plugin, method, payload);
        assert!(
            matches!(&answer, HostReturn::Denied {reason} if reason.contains("click")),
            "{method}: {answer:?}"
        );
        assert!(notices.try_recv().is_err(), "{method} reached the window");
    }
    let answer = call_host(
        &shared,
        &plugin,
        call::method::UI_CLOSE_BESIDE,
        serde_json::json!({}),
    );
    assert!(matches!(answer, HostReturn::Pending { .. }), "{answer:?}");
    assert_eq!(told(&notices).0, [AppCall::CloseBeside]);
}

/// `clipboard.write` follows the send's gesture rule, and takes at most
/// [`limits::MAX_CLIPBOARD_BYTES`] of text, refused whole rather than cut.
#[test]
fn a_clipboard_write_needs_a_click_and_at_most_1_mib() {
    let (_directory, plugin, shared, notices) = setup(&action_manifest(&["clipboard.write"]));
    let (mut session, written, _inbound) = session_stub();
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
    assert!(notices.try_recv().is_err(), "the clipboard is left alone");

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
        notices.try_recv().is_err(),
        "nothing is copied, not even a part"
    );
}

/// `ui.open_page` names one of Yapfast's pages, or a Settings section, and
/// is a navigation: no capability, a click (or `startup.open` at start).
#[test]
fn opening_a_page_names_one_yapfast_has() {
    use crate::bridge::more_calls::{self, MoreCall};
    for page in [
        "friends",
        "requests",
        "dms",
        "favorites",
        "settings",
        "settings/plugins",
    ] {
        let request = HostCall::new(
            call::method::UI_OPEN_PAGE,
            serde_json::json!({ "page": page }),
        )
        .expect("a call");
        let parsed = more_calls::parse(&request).expect("it parses");
        assert!(matches!(parsed, MoreCall::UiOpenPage(_)), "{page}");
        assert_eq!(parsed.capability(), None);
        assert!(parsed.needs_gesture());
    }
    for page in ["", "shop", "settings/shop", "discover"] {
        let request = HostCall::new(
            call::method::UI_OPEN_PAGE,
            serde_json::json!({ "page": page }),
        )
        .expect("a call");
        assert!(more_calls::parse(&request).is_err(), "{page} isn't a page");
    }
}
