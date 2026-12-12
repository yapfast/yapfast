use super::*;
use crate::bridge::more_calls::{self, MoreCall};

/// A plugin that says how people look, which needs `people.read`.
pub(super) const FACES_MANIFEST: &str = r#"{"api":1,"id":"com.example.faces","name":"Faces",
        "version":"1.0.0","wasm":"plugin.wasm",
        "activation":{"on":["identity"]},
        "permissions":{"capabilities":["people.read"]}}"#;

#[test]
fn a_plugin_says_how_a_person_looks_once_for_the_pair() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), FACES_MANIFEST, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();

    let person = yapfast_plugin_api::identity::IdentityRequest {
        person: "person-1".to_owned(),
        server: Some("server-1".to_owned()),
        name: "Ada".to_owned(),
        username: Some("ada".to_owned()),
        own: false,
    };
    runtime().block_on(session.on_command(
        &shared,
        Request::Identity {
            plugin: plugin.clone(),
            request: person.clone(),
        },
    ));

    // The instance comes up first, then the pair is asked about.
    let activate = next_frame(&written);
    assert!(matches!(
        message(&activate),
        ToHelper::Activate { plugin: started, .. } if started == plugin
    ));
    let ask = next_frame(&written);
    let ToHelper::Identity {
        plugin: asked,
        request,
    } = message(&ask)
    else {
        panic!("the second frame is the question about a person");
    };
    assert_eq!(asked, plugin);
    assert_eq!(request, person, "the pair travels as the plugin reads it");

    let identity = yapfast_plugin_api::identity::Identity {
        display_name: Some("Ada Lovelace".to_owned()),
        avatar: Some("http://example.test/a.png".to_owned()),
        ..Default::default()
    };
    assert!(
        session
            .on_frame(
                &shared,
                Frame::new(
                    FrameKind::Report,
                    ask.id,
                    serde_json::to_vec(&FromHelper::Identity {
                        plugin: plugin.clone(),
                        person: "person-1".to_owned(),
                        server: Some("server-1".to_owned()),
                        identity: Some(identity.clone()),
                    })
                    .expect("it serializes"),
                ),
            )
            .is_none()
    );
    let notice = notices
        .recv_timeout(Duration::from_secs(2))
        .expect("a notice");
    let Notice::Identity {
        plugin: said_by,
        person: said_about,
        server,
        rank,
        identity: answered,
    } = notice
    else {
        panic!("an answer about a person is its own notice: {notice:?}");
    };
    assert_eq!(said_by, plugin);
    assert_eq!(said_about, "person-1");
    assert_eq!(server.as_deref(), Some("server-1"));
    assert_eq!(rank, 0);
    assert_eq!(answered, Some(identity));
}

#[test]
fn a_plugin_that_may_not_read_people_is_never_asked_how_they_look() {
    // The trigger without `people.read` leaves the summary flag off, so the
    // surfaces ask nobody; the registry says why, and the bridge agrees.
    let directory = tempfile::tempdir().expect("a temporary directory");
    installed(
        directory.path(),
        r#"{"api":1,"id":"com.example.blind","name":"Blind",
                "version":"1.0.0","wasm":"plugin.wasm",
                "activation":{"on":["identity"]}}"#,
        b"not a real module",
    );
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let mut bridge = Bridge {
        data_dir: directory.path().to_owned(),
        host: host(),
        fetches: Vec::new(),
        shared,
        supervisor: None,
        closing: None,
        page_cache: Mutex::default(),
        next_send: 0,
        decorate_asked: std::collections::HashMap::new(),
        decorate_generation: std::collections::HashMap::new(),
        dev_folders: BTreeMap::new(),
    };
    assert!(!bridge.identifies());
    bridge.ask_identities(&[yapfast_plugin_api::identity::IdentityRequest {
        person: "person-1".to_owned(),
        server: None,
        name: "Ada".to_owned(),
        username: None,
        own: false,
    }]);
}

/// A plugin whose decorations or identities changed says so, with no
/// capability of its own: the application is told to ask again.
#[test]
fn a_plugin_asks_for_its_decorations_and_identities_to_be_asked_again() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(
        directory.path(),
        r#"{"api":1,"id":"com.example.reviews","name":"Reviews","version":"1.0.0",
            "wasm":"plugin.wasm","permissions":{"capabilities":[]}}"#,
        b"not a real module",
    );
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();
    for (method, payload) in [
        (call::method::UI_REDECORATE, serde_json::json!({})),
        (call::method::UI_REDECORATE_MEMBERS, serde_json::json!({})),
        (
            call::method::IDENTITY_REFRESH,
            serde_json::json!({ "person": "42" }),
        ),
    ] {
        let call = HostCall {
            method: method.to_owned(),
            payload,
        };
        runtime().block_on(async { session.on_call(&shared, 9, plugin.clone(), call) });
        let answer = returned(
            &written
                .recv_timeout(Duration::from_secs(2))
                .expect("an answer"),
        )
        .1;
        assert_eq!(
            answer,
            HostReturn::Ok(serde_json::Value::Bool(true)),
            "{method}"
        );
    }
    let told: Vec<Notice> = notices.try_iter().collect();
    assert!(told.contains(&Notice::Redecorate {
        plugin: plugin.clone()
    }));
    assert!(told.contains(&Notice::RedecorateMembers {
        plugin: plugin.clone()
    }));
    assert!(told.contains(&Notice::IdentityRefresh {
        plugin,
        person: Some("42".to_owned()),
    }));
}

/// `people.platforms` takes ids bare or `discord:`, at most 200, needs
/// `people.read`, and Discord answers it later.
#[test]
fn platforms_are_asked_by_bare_id_and_need_people_read() {
    let request = HostCall::new(
        call::method::PEOPLE_PLATFORMS,
        serde_json::json!({ "people": ["discord:1", "2"] }),
    )
    .expect("a call");
    let parsed = more_calls::parse(&request).expect("it parses");
    assert_eq!(
        parsed,
        MoreCall::PeoplePlatforms(call::PeoplePlatforms {
            people: vec!["1".into(), "2".into()],
        })
    );
    assert_eq!(parsed.capability(), Some(Capability::PeopleRead));
    assert!(parsed.answered_later());
    let many: Vec<String> = (0..=call::PeoplePlatforms::MOST)
        .map(|n| n.to_string())
        .collect();
    let request = HostCall::new(
        call::method::PEOPLE_PLATFORMS,
        serde_json::json!({ "people": many }),
    )
    .expect("a call");
    assert!(more_calls::parse(&request).is_err());
}
