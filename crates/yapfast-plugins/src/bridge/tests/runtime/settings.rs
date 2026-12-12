use super::*;

/// A plugin that asks to hear about its settings is answered `pending` now,
/// and a change arrives later under the same call id, as the answer to that
/// call. Nothing restarts, and a plugin that never asked hears nothing.
#[test]
fn a_settings_change_reaches_an_instance_that_asked_for_it() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), HOOK_MANIFEST, b"not a real module");
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();

    let ask = Frame::new(
        FrameKind::Request,
        0,
        serde_json::to_vec(&FromHelper::Call {
            plugin: plugin.clone(),
            call: 5,
            request: call::HostCall::new(call::method::SETTINGS_ON_CHANGE, serde_json::json!({}))
                .expect("a call"),
        })
        .expect("it serializes"),
    );
    assert!(session.on_frame(&shared, ask).is_none());
    let reply = next_frame(&written);
    let ToHelper::Return {
        call: answered,
        answer,
        ..
    } = message(&reply)
    else {
        panic!("a host call is answered with a return");
    };
    assert_eq!(answered, 5);
    assert_eq!(
        answer,
        HostReturn::Pending {
            tag: "5".to_owned()
        },
        "the guest isn't held while a person decides"
    );

    // Nothing is said to a plugin that didn't ask.
    let other = id("com.example.other");
    runtime().block_on(session.on_command(
        &shared,
        Request::SettingsNews {
            plugin: other,
            news: SettingsNews {
                changed: BTreeMap::from([("mode".to_owned(), serde_json::json!("hide"))]),
                widget: None,
            },
        },
    ));
    assert!(
        written.recv_timeout(Duration::from_millis(50)).is_err(),
        "a plugin that never asked is told nothing"
    );

    // The change comes as the answer to the call that asked for it.
    runtime().block_on(session.on_command(
        &shared,
        Request::SettingsNews {
            plugin,
            news: SettingsNews {
                changed: BTreeMap::from([("mode".to_owned(), serde_json::json!("hide"))]),
                widget: None,
            },
        },
    ));
    let news = next_frame(&written);
    let ToHelper::Return {
        call: answered,
        answer,
        ..
    } = message(&news)
    else {
        panic!("a settings change is the answer to the call that asked");
    };
    assert_eq!(answered, 5);
    assert_eq!(
        answer,
        HostReturn::Ok(serde_json::json!({ "changed": { "mode": "hide" } }))
    );
}

#[test]
fn a_storage_call_is_answered_under_the_id_it_asked_with() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), HOOK_MANIFEST, b"not a real module");
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();

    let request = HostCall::new(
        call::method::STORAGE_SET,
        StorageSet {
            key: "seen".to_owned(),
            value: serde_json::json!(3),
        },
    )
    .expect("a call");
    let frame = Frame::new(
        FrameKind::Request,
        0,
        serde_json::to_vec(&FromHelper::Call {
            plugin: plugin.clone(),
            call: 11,
            request,
        })
        .expect("it serializes"),
    );
    assert!(session.on_frame(&shared, frame).is_none());

    let reply = next_frame(&written);
    assert_eq!(reply.kind, FrameKind::Reply);
    assert_eq!(reply.id, 11);
    let ToHelper::Return {
        call: answered,
        answer,
        ..
    } = message(&reply)
    else {
        panic!("a host call is answered with a return");
    };
    assert_eq!(answered, 11);
    assert_eq!(answer, HostReturn::Ok(serde_json::json!(true)));
    assert_eq!(
        shared.store().storage_get(&plugin, "seen"),
        Some(serde_json::json!(3))
    );
}

#[test]
fn a_plugins_settings_go_to_the_helper_before_its_module() {
    let directory = tempfile::tempdir().expect("a temp dir");
    let plugin = installed(directory.path(), HOOK_MANIFEST, b"not a real module");
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();
    let event = SharedEvent::new(event(EventKind::MessageCreate, "hi")).expect("it serializes");
    runtime().block_on(session.on_command(
        &shared,
        Request::Event {
            plugin: plugin.clone(),
            event,
        },
    ));
    let ToHelper::Kept {
        plugin: kept,
        storage,
        ..
    } = message(&kept_frame(&written))
    else {
        panic!("the settings go first");
    };
    assert_eq!(kept, plugin);
    assert_eq!(
        storage,
        Some(Default::default()),
        "a plugin with `storage` is handed what it keeps, here nothing"
    );
    assert!(matches!(
        message(&kept_frame(&written)),
        ToHelper::Activate { load: Some(_), .. }
    ));
}

/// A plugin with one switch, on unless the person turns it off.
const SWITCHED: &str = r#"{"api":1,"id":"com.example.switched","name":"Switched","version":"1.0.0",
        "wasm":"plugin.wasm",
        "settings":[{"key":"bar","type":"bool","label":"Bar","default":true}]}"#;

/// The file is written half a second after a save; an edit in that time reads
/// what was saved, not the file: a switch flipped twice comes back on, and the
/// plugin, the page and the menus all read the newest value at once.
#[test]
fn an_edit_within_the_save_delay_reads_the_edit_before_it() {
    use crate::settings::{Edit, Input};
    let directory = tempfile::tempdir().expect("a data directory");
    let plugin = installed(directory.path(), SWITCHED, b"\0asm");
    let (wake, _notices) = notice_channel();
    let bridge = bridge(directory.path(), wake);
    let store = crate::settings::Store::new(directory.path().join("plugins"));
    let bar =
        |bridge: &Bridge| bridge.form(&plugin).expect("a form").values.to_json()["bar"].clone();

    let mut form = bridge.form(&plugin).expect("a form");
    let off = form.edit(Edit::Set {
        key: "bar".into(),
        value: Input::Bool(false),
    });
    assert_eq!(off, vec!["bar".to_owned()]);
    store.save(plugin.as_str(), &form.values);
    assert_eq!(
        bar(&bridge),
        serde_json::json!(false),
        "read at once, before the file is written"
    );

    // Back on, well inside the delay: a change, not "nothing changed".
    let mut form = bridge.form(&plugin).expect("a form");
    let on = form.edit(Edit::Set {
        key: "bar".into(),
        value: Input::Bool(true),
    });
    assert_eq!(on, vec!["bar".to_owned()], "turning it back on is a change");
    store.save(plugin.as_str(), &form.values);
    assert_eq!(bar(&bridge), serde_json::json!(true));

    store.flush();
    let path = crate::settings::path(&directory.path().join("plugins"), plugin.as_str());
    assert!(
        crate::settings::pending(&path).is_none(),
        "written, so the file speaks again"
    );
    let written: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).expect("the file")).expect("JSON");
    assert_eq!(
        written["bar"],
        serde_json::json!(true),
        "the last edit is the one on disk"
    );
}
