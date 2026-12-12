use super::*;

/// A plugin with a sound and a picture, a keybind and a replaced sound, and
/// the capabilities named.
fn account_plugin(directory: &Path, capabilities: &[&str]) -> PluginId {
    let declared = serde_json::json!(capabilities);
    let keybinds = capabilities.contains(&"keybinds");
    let sounds = capabilities.contains(&"sounds.replace");
    let manifest = format!(
        r#"{{"api":1,"id":"com.example.account","name":"Account","version":"1.0.0",
            "wasm":"plugin.wasm","assets":{{"beep":"beep.wav","logo":"logo.png"}},
            {}{}
            "permissions":{{"capabilities":{declared}}}}}"#,
        if keybinds {
            r#""keybinds":[{"action":"next","label":"Next song"}],"#
        } else {
            ""
        },
        if sounds {
            r#""sounds":{"message":"beep"},"#
        } else {
            ""
        },
    );
    install_assets(directory, &manifest)
}

/// The call the application was handed.
fn handed(notices: &std::sync::mpsc::Receiver<Notice>) -> AppCall {
    loop {
        match notices.recv_timeout(Duration::from_secs(2)) {
            Ok(Notice::Call { request, .. }) => return request,
            Ok(_) => continue,
            Err(_) => panic!("the application wasn't handed the call"),
        }
    }
}

#[test]
fn account_calls_require_their_declared_capabilities() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = account_plugin(directory.path(), &["messages.send"]);
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    shared.gesture(&plugin);
    for (method, payload, capability) in [
        (
            call::method::ACTIVITY_SET,
            serde_json::json!({ "name": "Pomodoro" }),
            "activity.set",
        ),
        (
            call::method::ACTIVITY_CLEAR,
            serde_json::Value::Null,
            "activity.set",
        ),
        (
            call::method::PROFILE_SET,
            serde_json::json!({ "bio": "hi" }),
            "profile.write",
        ),
        (
            call::method::MESSAGES_SEARCH,
            serde_json::json!({ "place": "room-1", "query": "cats" }),
            "messages.search",
        ),
        (
            call::method::DRAFTS_LIST,
            serde_json::Value::Null,
            "drafts.read",
        ),
        (
            call::method::ACCOUNT_SESSIONS,
            serde_json::Value::Null,
            "account.sessions",
        ),
        (
            call::method::RELATIONSHIPS_AFFINITIES,
            serde_json::Value::Null,
            "relationships.read",
        ),
        (
            call::method::SPOTIFY_NOW,
            serde_json::Value::Null,
            "spotify.control",
        ),
        (
            call::method::SPOTIFY_NEXT,
            serde_json::Value::Null,
            "spotify.control",
        ),
        (
            call::method::MESSAGES_SEND,
            serde_json::json!({"room":"room-1", "body":"hi", "files":["a.png"]}),
            "messages.attach",
        ),
        (
            call::method::MESSAGES_ATTACH,
            serde_json::json!({ "room": "room-1", "body": "look",
                "attachments": [{ "name": "logo.png", "asset": "logo" }] }),
            "messages.attach",
        ),
    ] {
        let answer = call_host(&shared, &plugin, method, payload);
        refused_for(&answer, capability);
    }
}

#[test]
fn a_plugins_own_files_go_with_a_send_on_the_sends_own_rails() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = account_plugin(directory.path(), &["messages.send", "messages.attach"]);
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let attach = serde_json::json!({ "room": "room-1", "body": "look",
        "attachments": [
            { "name": "logo.png", "asset": "logo" },
            { "name": "pet.gif", "bytes_base64": call::base64::encode(b"GIF89a"), "spoiler": true }
        ] });

    // Nobody clicked: the same refusal any send without a person gets.
    let answer = call_host(
        &shared,
        &plugin,
        call::method::MESSAGES_ATTACH,
        attach.clone(),
    );
    refused_for(&answer, "messages.send.background");

    shared.gesture(&plugin);
    let answer = call_host(&shared, &plugin, call::method::MESSAGES_ATTACH, attach);
    assert!(matches!(answer, HostReturn::Pending { .. }), "{answer:?}");
    let AppCall::Send { made, files, .. } = handed(&notices) else {
        panic!("a send");
    };
    assert!(files.is_empty());
    assert_eq!(made.len(), 2);
    assert_eq!(made[0].name, "logo.png");
    assert_eq!(made[0].bytes, LOGO);
    assert_eq!(made[1].bytes, b"GIF89a");
    assert!(made[1].spoiler);

    for wrong in [
        serde_json::json!([{ "name": "../x.png", "asset": "logo" }]),
        serde_json::json!([{ "name": "x.png", "asset": "logo", "bytes_base64": "aGk=" }]),
        serde_json::json!([{ "name": "x.png" }]),
        serde_json::json!([{ "name": "x.png", "asset": "missing" }]),
    ] {
        let answer = call_host(
            &shared,
            &plugin,
            call::method::MESSAGES_SEND,
            serde_json::json!({ "room": "room-1", "body": "", "attachments": wrong }),
        );
        assert!(
            matches!(answer, HostReturn::Error { .. }),
            "{wrong}: {answer:?}"
        );
    }
    let eleven: Vec<serde_json::Value> = (0..11)
        .map(|n| serde_json::json!({ "name": format!("{n}.png"), "asset": "logo" }))
        .collect();
    let answer = call_host(
        &shared,
        &plugin,
        call::method::MESSAGES_SEND,
        serde_json::json!({ "room": "room-1", "body": "", "attachments": eleven }),
    );
    let HostReturn::Error { message } = answer else {
        panic!("Discord takes ten files: {answer:?}");
    };
    assert!(message.contains("10"), "{message}");
}

/// A file `http.fetch` kept for `http.read` goes with a send by its body id:
/// the plugin's own body only, whole, and never one over a plugin's file cap.
#[test]
fn a_fetched_body_goes_with_a_send_by_its_id() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = account_plugin(directory.path(), &["messages.send", "messages.attach"]);
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let path = directory.path().join("cat.body");
    std::fs::write(&path, b"GIF89a cat").expect("a body");
    let body = shared.keep_body(&plugin, path, 10);
    let other = PluginId::parse("com.example.other").unwrap();
    let theirs = directory.path().join("theirs.body");
    std::fs::write(&theirs, b"theirs").expect("a body");
    let theirs = shared.keep_body(&other, theirs, 6);
    let huge = directory.path().join("huge.body");
    std::fs::write(&huge, b"x").expect("a body");
    let huge = shared.keep_body(&plugin, huge, call::SendMessage::MAX_FILE_BYTES + 1);

    shared.gesture(&plugin);
    let answer = call_host(
        &shared,
        &plugin,
        call::method::MESSAGES_ATTACH,
        serde_json::json!({ "room": "room-1", "body": "",
            "attachments": [{ "name": "cat.gif", "body": body }] }),
    );
    assert!(matches!(answer, HostReturn::Pending { .. }), "{answer:?}");
    let AppCall::Send { made, .. } = handed(&notices) else {
        panic!("a send");
    };
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].name, "cat.gif");
    assert_eq!(made[0].bytes, b"GIF89a cat");
    assert!(
        shared
            .read_body(
                &plugin,
                &call::BodyRead {
                    body,
                    offset: 0,
                    length: None
                }
            )
            .is_ok()
    );

    for wrong in [
        serde_json::json!([{ "name": "x.gif", "body": theirs }]),
        serde_json::json!([{ "name": "x.gif", "body": huge }]),
        serde_json::json!([{ "name": "x.gif", "body": 999 }]),
        serde_json::json!([{ "name": "x.gif", "body": body, "asset": "logo" }]),
    ] {
        let answer = call_host(
            &shared,
            &plugin,
            call::method::MESSAGES_SEND,
            serde_json::json!({ "room": "room-1", "body": "", "attachments": wrong }),
        );
        assert!(
            matches!(answer, HostReturn::Error { .. }),
            "{wrong}: {answer:?}"
        );
    }
}

#[test]
fn an_activity_search_sessions_drafts_and_spotify_reach_the_application() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = account_plugin(
        directory.path(),
        &[
            "activity.set",
            "messages.search",
            "drafts.read",
            "account.sessions",
            "relationships.read",
            "spotify.control",
        ],
    );
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);

    let answer = call_host(
        &shared,
        &plugin,
        call::method::ACTIVITY_SET,
        serde_json::json!({ "name": "Pomodoro", "details": "Focus",
            "buttons": [{ "label": "Site", "url": "https://example.com" }] }),
    );
    assert!(matches!(answer, HostReturn::Pending { .. }), "{answer:?}");
    let AppCall::SetPluginActivity {
        activity: Some(activity),
    } = handed(&notices)
    else {
        panic!("an activity");
    };
    assert_eq!(activity.name, "Pomodoro");

    // Discord's own limits are the only ones: a type that isn't a plugin's,
    // a picture with no application to take it, and a third button.
    for wrong in [
        serde_json::json!({ "name": "Live", "kind": "streaming", "url": "https://example.com" }),
        serde_json::json!({ "name": "Art", "large_image": "https://example.com/a.png" }),
        serde_json::json!({ "name": "x".repeat(129) }),
    ] {
        let answer = call_host(&shared, &plugin, call::method::ACTIVITY_SET, wrong.clone());
        assert!(
            matches!(answer, HostReturn::Error { .. }),
            "{wrong}: {answer:?}"
        );
    }

    call_host(
        &shared,
        &plugin,
        call::method::ACTIVITY_CLEAR,
        serde_json::Value::Null,
    );
    assert_eq!(
        handed(&notices),
        AppCall::SetPluginActivity { activity: None }
    );
    call_host(
        &shared,
        &plugin,
        call::method::DRAFTS_LIST,
        serde_json::Value::Null,
    );
    assert_eq!(handed(&notices), AppCall::Drafts);
    call_host(
        &shared,
        &plugin,
        call::method::ACCOUNT_SESSIONS,
        serde_json::Value::Null,
    );
    assert_eq!(handed(&notices), AppCall::Sessions);
    call_host(
        &shared,
        &plugin,
        call::method::RELATIONSHIPS_AFFINITIES,
        serde_json::Value::Null,
    );
    assert_eq!(handed(&notices), AppCall::Affinities(Default::default()));
    call_host(
        &shared,
        &plugin,
        call::method::RELATIONSHIPS_AFFINITIES,
        serde_json::json!({ "of": "servers" }),
    );
    let AppCall::Affinities(asked) = handed(&notices) else {
        panic!("affinities");
    };
    assert_eq!(asked.of, yapfast_plugin_api::account::AffinityOf::Servers);
    let answer = call_host(
        &shared,
        &plugin,
        call::method::RELATIONSHIPS_AFFINITIES,
        serde_json::json!({ "of": "channels" }),
    );
    assert!(matches!(answer, HostReturn::Error { .. }), "{answer:?}");
    call_host(
        &shared,
        &plugin,
        call::method::MESSAGES_SEARCH,
        serde_json::json!({ "place": "room-1", "query": "cats", "offset": 25 }),
    );
    let AppCall::Search(search) = handed(&notices) else {
        panic!("a search");
    };
    assert_eq!(search.offset, 25);

    call_host(
        &shared,
        &plugin,
        call::method::SPOTIFY_SEEK,
        serde_json::json!({ "position_ms": 3000 }),
    );
    assert_eq!(
        handed(&notices),
        AppCall::Spotify(yapfast_plugin_api::account::SpotifyAction::Seek { position_ms: 3000 })
    );
    let answer = call_host(
        &shared,
        &plugin,
        call::method::SPOTIFY_VOLUME,
        serde_json::json!({ "percent": 150 }),
    );
    assert!(matches!(answer, HostReturn::Error { .. }), "{answer:?}");
}

#[test]
fn a_profile_write_is_asked_about_the_first_time_without_the_powerful_switch() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = account_plugin(directory.path(), &["profile.write"]);
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    assert!(!shared.powerful.enabled(), "the Advanced switch is off");
    let bio = serde_json::json!({ "bio": "hello", "pronouns": "they/them" });

    // The first use waits for the answer, as the powerful tier's does.
    let answer = call_host(&shared, &plugin, call::method::PROFILE_SET, bio.clone());
    assert!(
        matches!(answer, HostReturn::Pending { .. }),
        "the first use waits for the answer: {answer:?}"
    );
    let asked = notices
        .recv_timeout(Duration::from_secs(2))
        .expect("the person is asked");
    assert!(
        matches!(
            asked,
            Notice::Powerful {
                capability: Capability::ProfileWrite,
                ..
            }
        ),
        "{asked:?}"
    );

    shared
        .grant(&plugin, Capability::ProfileWrite, None)
        .expect("saved");
    let answer = call_host(&shared, &plugin, call::method::PROFILE_SET, bio);
    assert!(matches!(answer, HostReturn::Pending { .. }), "{answer:?}");
    let AppCall::SetProfile(profile) = handed(&notices) else {
        panic!("a profile write");
    };
    assert_eq!(profile.bio.as_deref(), Some("hello"));

    let long = serde_json::json!({ "bio": "a".repeat(191) });
    let answer = call_host(&shared, &plugin, call::method::PROFILE_SET, long);
    assert!(matches!(answer, HostReturn::Error { .. }), "{answer:?}");

    shared
        .powerful
        .revoke(&plugin, Capability::ProfileWrite)
        .expect("saved");
    let answer = call_host(
        &shared,
        &plugin,
        call::method::PROFILE_SET,
        serde_json::json!({ "bio": "again" }),
    );
    assert!(
        matches!(answer, HostReturn::Pending { .. }),
        "revoked asks again, and waits for the answer: {answer:?}"
    );
    let waiting = shared
        .powerful_waiting
        .lock()
        .unwrap()
        .iter()
        .filter(|(owner, capability, ..)| {
            *owner == plugin && *capability == Capability::ProfileWrite
        })
        .count();
    assert_eq!(
        waiting, 2,
        "the first use and the one after the revoke wait"
    );
}

#[test]
fn keybinds_and_sounds_come_only_from_a_plugin_that_declares_them() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = account_plugin(directory.path(), &["keybinds", "sounds.replace"]);
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let offered = shared.keybind_actions();
    assert_eq!(offered.len(), 1);
    assert_eq!(offered[0].label, "Next song");
    assert_eq!(offered[0].name, "Account");
    assert!(shared.declares_keybind(&plugin, "next"));
    assert!(!shared.declares_keybind(&plugin, "delete-everything"));
    let replaced = shared.sound_for("message").expect("a replaced sound");
    assert_eq!(replaced.plugin, plugin);
    assert_eq!(
        replaced.with,
        crate::bridge::supervisor_account::Replacement::File(BEEP.into())
    );
    assert!(shared.sound_for("mention").is_none(), "only what it names");

    let other = tempfile::tempdir().expect("a temporary directory");
    let quiet = account_plugin(other.path(), &[]);
    let (wake, _notices) = notice_channel();
    let none = super::shared(other.path(), wake);
    assert!(none.keybind_actions().is_empty());
    assert!(!none.declares_keybind(&quiet, "next"));
    assert!(none.sound_for("message").is_none());
}
