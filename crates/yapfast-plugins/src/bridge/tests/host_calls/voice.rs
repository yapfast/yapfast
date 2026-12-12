use super::*;

const VOICE_MANIFEST: &str = r#"{"api":1,"id":"com.example.voice","name":"Voice Messages","version":"1.0.0",
    "wasm":"plugin.wasm","permissions":{"capabilities":["microphone","messages.send"]}}"#;

pub(super) fn voice_call(
    shared: &Arc<Shared>,
    plugin: &PluginId,
    method: &str,
    payload: serde_json::Value,
) -> HostReturn {
    let (_session_directory, mut session, written, _inbound) = session_stub();
    let call = HostCall {
        method: method.to_owned(),
        payload,
    };
    runtime().block_on(async { session.on_call(shared, 9, plugin.clone(), call) });
    match written.recv_timeout(Duration::from_millis(100)) {
        Ok(frame) => returned(&frame).1,
        Err(_) => HostReturn::Pending {
            tag: "waiting".into(),
        },
    }
}

/// The microphone is asked about the first time, in the dialog the powerful
/// tier's first use opens, and a recording starts only once the person said
/// yes; before that the call waits for the answer.
#[test]
fn a_recording_waits_for_the_persons_yes() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), VOICE_MANIFEST, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let answer = voice_call(
        &shared,
        &plugin,
        call::method::MICROPHONE_START,
        serde_json::json!({ "format": "opus" }),
    );
    assert!(matches!(answer, HostReturn::Pending { .. }), "{answer:?}");
    let asked = notices.try_iter().any(|notice| {
        matches!(
            notice,
            Notice::Powerful {
                capability: Capability::Microphone,
                ..
            }
        )
    });
    assert!(asked, "the person is asked");
}

/// A recording of the plugin's own goes as a voice message under the send's
/// rails; one that isn't its own, or isn't Opus, doesn't.
#[test]
fn a_recording_is_sent_as_a_voice_message() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), VOICE_MANIFEST, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let path = directory.path().join("voice.ogg");
    std::fs::write(&path, b"OggS").expect("a recording");
    let opus = shared.keep_recording(&plugin, path.clone(), 4, Some((1500, "AAh/".into())));
    let pcm = shared.keep_recording(&plugin, path.clone(), 4, None);
    shared.gesture(&plugin);

    let answer = voice_call(
        &shared,
        &plugin,
        call::method::MESSAGES_VOICE,
        serde_json::json!({ "room": "room-1", "recording": opus }),
    );
    assert!(matches!(answer, HostReturn::Pending { .. }), "{answer:?}");
    let handed = notices
        .try_iter()
        .find_map(|notice| match notice {
            Notice::Call { request, .. } => Some(request),
            _ => None,
        })
        .expect("handed to the application");
    assert_eq!(
        handed,
        AppCall::SendVoice {
            room: "room-1".into(),
            path,
            duration_ms: 1500,
            waveform: "AAh/".into(),
        }
    );
    for recording in [pcm, 999] {
        let answer = voice_call(
            &shared,
            &plugin,
            call::method::MESSAGES_VOICE,
            serde_json::json!({ "room": "room-1", "recording": recording }),
        );
        assert!(matches!(answer, HostReturn::Error { .. }), "{answer:?}");
    }
    // Read back in pieces, as an answer's body is.
    let answer = voice_call(
        &shared,
        &plugin,
        call::method::MICROPHONE_READ,
        serde_json::json!({ "body": opus }),
    );
    let HostReturn::Ok(piece) = answer else {
        panic!("a piece: {answer:?}");
    };
    assert_eq!(piece["eof"], true);
}

/// A plugin that may control the call.
const CAMERAS: &str = r#"{"api":1,"id":"com.example.cameras","name":"Cameras",
    "version":"1.0.0","wasm":"plugin.wasm",
    "permissions":{"capabilities":["voice.control"]}}"#;

/// The same, without `voice.control`.
const NO_CAMERAS: &str = r#"{"api":1,"id":"com.example.nocameras","name":"No cameras",
    "version":"1.0.0","wasm":"plugin.wasm"}"#;

/// `voice.hide_video` takes everyone or people by id, bare or `discord:`,
/// checks them, needs `voice.control`, and `{}` takes it back.
#[test]
fn hidden_video_is_checked_and_needs_voice_control() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let cameras = installed(directory.path(), CAMERAS, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, _written, _inbound) = session_stub();
    let hide = |payload: serde_json::Value| {
        HostCall::new(call::method::VOICE_HIDE_VIDEO, payload).expect("a call")
    };
    let yes = HostReturn::Ok(serde_json::Value::Bool(true));
    assert_eq!(
        session.answer(
            &shared,
            &cameras,
            hide(serde_json::json!({ "people": ["discord:42", "42", "7"] }))
        ),
        yes
    );
    session.paint(&shared, Instant::now());
    let asked: Vec<_> = std::iter::from_fn(|| notices.try_recv().ok()).collect();
    assert!(
        asked
            .iter()
            .any(|notice| matches!(notice, Notice::Slot(slots::Output::Pref {
        pref: crate::prefs::Pref::HideVideo(Some(hidden)), ..
    }) if !hidden.all && hidden.people == ["42", "7"]))
    );
    for wrong in [
        serde_json::json!({ "people": [""] }),
        serde_json::json!({ "people": ["a b"] }),
        serde_json::json!({ "everyone": true }),
    ] {
        assert!(matches!(
            session.answer(&shared, &cameras, hide(wrong)),
            HostReturn::Error { .. }
        ));
    }
    assert_eq!(
        session.answer(&shared, &cameras, hide(serde_json::json!({}))),
        yes
    );
    session.paint(&shared, Instant::now());
    assert!(
        std::iter::from_fn(|| notices.try_recv().ok()).any(|notice| matches!(
            notice,
            Notice::Slot(slots::Output::Pref {
                pref: crate::prefs::Pref::HideVideo(None),
                ..
            })
        ))
    );

    let directory = tempfile::tempdir().expect("a temporary directory");
    let plain = installed(directory.path(), NO_CAMERAS, b"not a real module");
    let (wake, _notices) = notice_channel();
    let elsewhere = super::shared(directory.path(), wake);
    assert!(matches!(
        session.answer(&elsewhere, &plain, hide(serde_json::json!({ "all": true }))),
        HostReturn::Denied { .. }
    ));
}

/// Hiding by person matches any of a participant's ids, and everyone's
/// beats a list.
#[test]
fn hidden_video_reads_together_across_plugins() {
    use crate::prefs::{HiddenVideo, Pref, Prefs};
    let mut prefs = Prefs::default();
    assert!(prefs.set(
        0,
        Pref::HideVideo(Some(HiddenVideo {
            all: false,
            people: vec!["42".into()],
        }))
    ));
    let hidden = prefs.hidden_video(&[]);
    assert!(hidden.hides(&["", "discord:42"]));
    assert!(!hidden.hides(&["7"]));
    assert!(prefs.set(
        1,
        Pref::HideVideo(Some(HiddenVideo {
            all: true,
            people: Vec::new(),
        }))
    ));
    assert!(prefs.hidden_video(&[]).hides(&["7"]));
    // The plugin that hides everyone is off here.
    assert!(!prefs.hidden_video(&[1]).hides(&["7"]));
    assert!(prefs.forget(0));
    assert!(prefs.hidden_video(&[1]).is_empty());
}

/// `voice.go_live` takes what to share and its sound, checked: a kind it
/// knows, a sound it knows, and a window's sound only with a window.
#[test]
fn a_share_names_its_source_and_its_sound() {
    use crate::bridge::more_calls::{self, MoreCall};
    let go = |payload: serde_json::Value| {
        let request = HostCall::new(call::method::VOICE_GO_LIVE, payload).expect("a call");
        more_calls::parse(&request)
    };
    let parsed = go(serde_json::json!({
        "source": { "kind": "window", "name": "Firefox" }, "audio": "window"
    }))
    .expect("it parses");
    assert!(matches!(
        parsed,
        MoreCall::GoLive { source: Some(ref source), audio: Some(ref audio), .. }
            if source.kind == "window" && source.name.as_deref() == Some("Firefox") && audio == "window"
    ));
    assert!(matches!(
        go(serde_json::json!({})).expect("the last picked"),
        MoreCall::GoLive {
            source: None,
            audio: None,
            ..
        }
    ));
    for wrong in [
        serde_json::json!({ "source": { "kind": "tab" } }),
        serde_json::json!({ "audio": "loud" }),
        serde_json::json!({ "source": { "kind": "screen" }, "audio": "window" }),
        serde_json::json!({ "source": { "kind": "camera", "colour": "red" } }),
    ] {
        assert!(go(wrong).is_err());
    }
}

/// A plugin written before the split: `voice.control` alone.
const VOICE_ONLY: &str = r#"{"api":1,"id":"com.example.voiceonly","name":"Voice only",
    "version":"1.0.0","wasm":"plugin.wasm",
    "permissions":{"capabilities":["voice.control"]}}"#;

/// The same plugin, updated to declare the camera and the screen.
const CAMERA_AND_SCREEN: &str = r#"{"api":1,"id":"com.example.camera","name":"Camera",
    "version":"1.1.0","wasm":"plugin.wasm",
    "permissions":{"capabilities":["voice.control","voice.camera","voice.screen"]}}"#;

/// With `voice.control` alone, a plugin no longer turns the camera on or
/// shares the screen; it still turns the camera off and stops a share. One
/// that declares `voice.camera` and `voice.screen` waits for the person's
/// answer the first time, whatever picks the screen, and runs once they
/// said yes.
#[test]
fn the_camera_and_a_share_need_their_own_permissions_and_ask_first() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let old = installed(directory.path(), VOICE_ONLY, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    shared.gesture(&old);
    for (method, payload, needs) in [
        (
            call::method::VOICE_SET_CAMERA,
            serde_json::json!({ "on": true }),
            "voice.camera",
        ),
        (
            call::method::VOICE_GO_LIVE,
            serde_json::json!({}),
            "voice.screen",
        ),
        (
            call::method::VOICE_GO_LIVE,
            serde_json::json!({ "source": { "kind": "window", "name": "Firefox" } }),
            "voice.screen",
        ),
        (
            call::method::VOICE_GO_LIVE,
            serde_json::json!({ "source": { "kind": "camera" } }),
            "voice.camera",
        ),
        (
            call::method::VOICE_JOIN,
            serde_json::json!({ "room": "room-1", "video": true }),
            "voice.camera",
        ),
    ] {
        refused_for(&ask_now(&shared, &old, method, payload), needs);
    }
    let (handed, asked) = told(&notices);
    assert!(handed.is_empty(), "nothing reached the call: {handed:?}");
    assert!(asked.is_empty(), "nothing to ask about: {asked:?}");
    // Off and stop take nothing away from the person.
    for (method, payload) in [
        (
            call::method::VOICE_SET_CAMERA,
            serde_json::json!({ "on": false }),
        ),
        (call::method::VOICE_STOP_LIVE, serde_json::json!({})),
        (
            call::method::VOICE_JOIN,
            serde_json::json!({ "room": "room-1" }),
        ),
    ] {
        let answer = ask_now(&shared, &old, method, payload);
        assert!(matches!(answer, HostReturn::Pending { .. }), "{answer:?}");
    }
    let (handed, _) = told(&notices);
    assert_eq!(handed.len(), 3, "{handed:?}");

    let directory = tempfile::tempdir().expect("a temporary directory");
    let new = installed(directory.path(), CAMERA_AND_SCREEN, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = super::shared(directory.path(), wake);
    let on = serde_json::json!({ "on": true });
    let answer = ask_now(&shared, &new, call::method::VOICE_SET_CAMERA, on.clone());
    assert!(matches!(answer, HostReturn::Pending { .. }), "{answer:?}");
    let (handed, asked) = told(&notices);
    assert!(
        handed.is_empty(),
        "the camera waits for the answer: {handed:?}"
    );
    let [camera] = asked[..] else {
        panic!("the person is asked once: {asked:?}");
    };
    assert_eq!(camera.as_str(), "voice.camera");
    let answer = ask_now(
        &shared,
        &new,
        call::method::VOICE_GO_LIVE,
        serde_json::json!({}),
    );
    assert!(matches!(answer, HostReturn::Pending { .. }), "{answer:?}");
    let (handed, asked) = told(&notices);
    assert!(
        handed.is_empty(),
        "the share waits for the answer: {handed:?}"
    );
    let [screen] = asked[..] else {
        panic!("the person is asked once: {asked:?}");
    };
    assert_eq!(screen.as_str(), "voice.screen");

    shared.grant(&new, camera, None).expect("saved");
    shared.grant(&new, screen, None).expect("saved");
    for (method, payload) in [
        (call::method::VOICE_SET_CAMERA, on),
        (call::method::VOICE_GO_LIVE, serde_json::json!({})),
    ] {
        let answer = ask_now(&shared, &new, method, payload);
        assert!(matches!(answer, HostReturn::Pending { .. }), "{answer:?}");
    }
    let (handed, asked) = told(&notices);
    assert_eq!(handed.len(), 2, "both run once allowed: {handed:?}");
    assert!(asked.is_empty(), "and nothing is asked again: {asked:?}");
}

/// `voice.decline` and `voice.ignore_call` name a room and need
/// `voice.control`; `ignore` is true when left out.
#[test]
fn declining_and_ignoring_a_call_name_a_room() {
    use crate::bridge::more_calls::{self, MoreCall};
    use yapfast_plugin_api::capability::Capability;
    for method in [call::method::VOICE_DECLINE, call::method::VOICE_IGNORE_CALL] {
        let bare = HostCall::new(method, serde_json::json!({})).expect("a call");
        assert!(more_calls::parse(&bare).is_err(), "{method} needs a room");
        let request =
            HostCall::new(method, serde_json::json!({ "room": "discord:@me:30" })).expect("a call");
        let parsed = more_calls::parse(&request).expect("it parses");
        assert_eq!(parsed.capability(), Some(Capability::VoiceControl));
        match parsed {
            MoreCall::VoiceDecline(asked) => assert_eq!(asked.room, "discord:@me:30"),
            MoreCall::VoiceIgnoreCall(asked) => assert!(asked.ignore),
            other => panic!("{other:?}"),
        }
    }
    let request = HostCall::new(
        call::method::VOICE_IGNORE_CALL,
        serde_json::json!({ "room": "discord:@me:30", "ignore": false }),
    )
    .expect("a call");
    let MoreCall::VoiceIgnoreCall(asked) = more_calls::parse(&request).expect("it parses") else {
        panic!("ignore_call");
    };
    assert!(!asked.ignore);
}
