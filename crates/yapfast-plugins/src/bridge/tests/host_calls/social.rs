use super::*;

/// The activities about to be published come back as the chain left them,
/// none at all for a block.
#[test]
fn the_activities_are_published_as_the_chain_leaves_them() {
    use crate::bridge::more_calls::MoreNotice;
    const FILTER: &str = r#"{"api":1,"id":"com.example.activities","name":"Activities",
        "version":"1.0.0","wasm":"plugin.wasm",
        "activation":{"on":["event:app_focus"]},
        "permissions":{"capabilities":["presence.write"]}}"#;
    let activities = serde_json::json!([{ "type": 0, "name": "Game" }]);
    let renamed = serde_json::json!([{ "type": 2, "name": "Spotify", "details": "Song" }]);
    let changed = answer_more_hook(
        FILTER,
        HookKind::ActivityPrePublish,
        HookSubject::Activity(activities.clone()),
        HookOutcome::Changed(HookSubject::Activity(renamed.clone())),
    );
    assert_eq!(
        changed,
        Some(Notice::More(MoreNotice::Activity {
            id: 21,
            activities: Some(renamed),
        }))
    );
    let blocked = answer_more_hook(
        FILTER,
        HookKind::ActivityPrePublish,
        HookSubject::Activity(activities),
        HookOutcome::Block {
            reason: "ignored".into(),
        },
    );
    assert_eq!(
        blocked,
        Some(Notice::More(MoreNotice::Activity {
            id: 21,
            activities: Some(serde_json::json!([])),
        }))
    );
}

/// A channel's overwrites and a server's hidden channels are asked of the
/// account's session with `servers.read`.
#[test]
fn overwrites_and_hidden_channels_need_servers_read() {
    use crate::bridge::more_calls::MoreCall;
    const VIEWER: &str = r#"{"api":1,"id":"com.example.permissions","name":"Permissions",
        "version":"1.0.0","wasm":"plugin.wasm",
        "permissions":{"capabilities":["servers.read"]}}"#;
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), VIEWER, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    for (method, payload) in [
        (
            call::method::ROOMS_OVERWRITES,
            serde_json::json!({ "room": "discord:1:2" }),
        ),
        (
            call::method::ROOMS_HIDDEN,
            serde_json::json!({ "server": "discord:1" }),
        ),
    ] {
        let answer = ask_app(&shared, &plugin, method, payload);
        assert!(matches!(answer, HostReturn::Pending { .. }), "{answer:?}");
    }
    let handed: Vec<AppCall> = notices
        .try_iter()
        .filter_map(|notice| match notice {
            Notice::Call { request, .. } => Some(request),
            _ => None,
        })
        .collect();
    assert_eq!(
        handed,
        [
            AppCall::More(MoreCall::Overwrites {
                room: "discord:1:2".into()
            }),
            AppCall::More(MoreCall::HiddenRooms { server: "1".into() }),
        ]
    );
}

/// Friends change behind a click with `relationships.write`; invites list
/// without one.
#[test]
fn friends_change_behind_a_click() {
    use crate::bridge::more_calls::MoreCall;
    const FRIENDLY: &str = r#"{"api":1,"id":"com.example.friends","name":"Friends",
        "version":"1.0.0","wasm":"plugin.wasm",
        "permissions":{"capabilities":["relationships.write"]}}"#;
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), FRIENDLY, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let add = serde_json::json!({ "username": "ann" });
    let answer = ask_app(
        &shared,
        &plugin,
        call::method::RELATIONSHIPS_ADD,
        add.clone(),
    );
    assert!(matches!(answer, HostReturn::Denied { .. }), "{answer:?}");
    let both = serde_json::json!({ "username": "ann", "person": "1" });
    let answer = ask_app(&shared, &plugin, call::method::RELATIONSHIPS_ADD, both);
    assert!(matches!(answer, HostReturn::Error { .. }), "{answer:?}");
    let answer = ask_app(
        &shared,
        &plugin,
        call::method::FRIENDS_INVITES,
        serde_json::json!({}),
    );
    assert!(matches!(answer, HostReturn::Pending { .. }), "{answer:?}");
    shared.gesture(&plugin);
    let answer = ask_app(&shared, &plugin, call::method::RELATIONSHIPS_ADD, add);
    assert!(matches!(answer, HostReturn::Pending { .. }), "{answer:?}");
    let handed: Vec<AppCall> = notices
        .try_iter()
        .filter_map(|notice| match notice {
            Notice::Call { request, .. } => Some(request),
            _ => None,
        })
        .collect();
    assert_eq!(
        handed,
        [
            AppCall::More(MoreCall::FriendInvites),
            AppCall::More(MoreCall::Befriend {
                person: None,
                username: Some("ann".into()),
            }),
        ]
    );
}

/// A channel's body is Discord's, checked here; managing needs a click and
/// `servers.manage`.
#[test]
fn a_channel_is_made_with_discords_body() {
    use crate::bridge::more_calls::MoreCall;
    const MANAGER: &str = r#"{"api":1,"id":"com.example.manage","name":"Manage",
        "version":"1.0.0","wasm":"plugin.wasm",
        "permissions":{"capabilities":["servers.manage","servers.read"]}}"#;
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), MANAGER, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    shared.gesture(&plugin);
    let category = serde_json::json!({
        "server": "discord:1", "name": "Copy", "kind": "category",
        "overwrites": [{ "id": "1", "kind": "role", "allow": "0", "deny": "1024" }]
    });
    let answer = ask_app(&shared, &plugin, call::method::CHANNELS_CREATE, category);
    assert!(matches!(answer, HostReturn::Pending { .. }), "{answer:?}");
    for wrong in [
        serde_json::json!({ "server": "discord:1", "name": "", "kind": "text" }),
        serde_json::json!({ "server": "discord:1", "name": "x", "kind": "attic" }),
        serde_json::json!({ "server": "discord:1", "name": "x",
            "overwrites": [{ "id": "1", "kind": "role", "allow": "lots", "deny": "0" }] }),
    ] {
        let answer = ask_app(&shared, &plugin, call::method::CHANNELS_CREATE, wrong);
        assert!(matches!(answer, HostReturn::Error { .. }), "{answer:?}");
    }
    let link = serde_json::json!({ "code": "https://discord.gg/abc" });
    let answer = ask_app(&shared, &plugin, call::method::INVITES_GET, link);
    assert!(matches!(answer, HostReturn::Pending { .. }), "{answer:?}");
    let handed: Vec<AppCall> = notices
        .try_iter()
        .filter_map(|notice| match notice {
            Notice::Call { request, .. } => Some(request),
            _ => None,
        })
        .collect();
    assert_eq!(
        handed,
        [
            AppCall::More(MoreCall::ChannelCreate {
                server: "1".into(),
                body: serde_json::json!({
                    "name": "Copy", "type": 4,
                    "permission_overwrites": [{ "id": "1", "type": 0, "allow": "0", "deny": "1024" }]
                }),
            }),
            AppCall::More(MoreCall::InviteGet { code: "abc".into() }),
        ]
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

/// `presence.idle_options` takes minutes within a day and `stay`, both
/// optional, and `presence.wake` nothing; both need `presence.write`.
#[test]
fn idle_options_and_wake_parse_and_need_presence_write() {
    use crate::bridge::more_calls::{self, MoreCall};
    let request = HostCall::new(
        call::method::PRESENCE_IDLE_OPTIONS,
        serde_json::json!({ "after_minutes": 2, "stay": true }),
    )
    .expect("a call");
    let parsed = more_calls::parse(&request).expect("it parses");
    assert!(matches!(
        &parsed,
        MoreCall::PresenceIdleOptions(asked) if asked.after_minutes == Some(2) && asked.stay
    ));
    assert_eq!(
        parsed.capability(),
        Some(yapfast_plugin_api::capability::Capability::PresenceWrite)
    );
    let bare =
        HostCall::new(call::method::PRESENCE_IDLE_OPTIONS, serde_json::json!({})).expect("a call");
    assert!(matches!(
        more_calls::parse(&bare),
        Ok(MoreCall::PresenceIdleOptions(asked)) if asked == call::PresenceIdleOptions::default()
    ));
    for wrong in [
        serde_json::json!({ "after_minutes": 1441 }),
        serde_json::json!({ "after_minutes": -1 }),
        serde_json::json!({ "minutes": 5 }),
    ] {
        let request =
            HostCall::new(call::method::PRESENCE_IDLE_OPTIONS, wrong.clone()).expect("a call");
        assert!(more_calls::parse(&request).is_err(), "{wrong}");
    }
    let request =
        HostCall::new(call::method::PRESENCE_WAKE, serde_json::json!({})).expect("a call");
    let parsed = more_calls::parse(&request).expect("it parses");
    assert!(matches!(parsed, MoreCall::PresenceWake(_)));
    assert_eq!(
        parsed.capability(),
        Some(yapfast_plugin_api::capability::Capability::PresenceWrite)
    );
}
