//! Round 14b's calls, answered by the bridge: marks on the rail's places
//! and the friends page's rows.

use super::*;
use crate::places::PlaceKind;

const MARKER: &str = r#"{"api":1,"id":"com.example.marker","name":"Marker",
    "version":"1.0.0","wasm":"plugin.wasm",
    "rail_items":[{"label":"Friends online","action":"online"}]}"#;

fn mark(payload: serde_json::Value) -> HostCall {
    HostCall::new(call::method::UI_MARK_PLACE, payload).expect("a call")
}

#[test]
fn a_plugin_badges_the_rail_and_needs_ui_modify_to_change_it() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), MARKER, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, _written, _inbound) = session_stub();

    let yes = HostReturn::Ok(serde_json::Value::Bool(true));
    let badge = serde_json::json!({
        "place": "server", "id": "discord:1",
        "badges": [{ "text": "3", "tone": "accent" }], "tooltip": "3 online"
    });
    assert_eq!(session.answer(&shared, &plugin, mark(badge)), yes);
    let own = serde_json::json!({ "place": "rail_item", "id": "online", "name": "3 online" });
    assert!(
        matches!(session.answer(&shared, &plugin, mark(own)), HostReturn::Error { message } if message.contains("ui.modify")),
        "a label is a change of Yapfast's list"
    );
    let home_badge = serde_json::json!({ "place": "home", "badges": [{ "text": "…" }] });
    assert_eq!(session.answer(&shared, &plugin, mark(home_badge)), yes);
    for (wrong, why) in [
        (
            serde_json::json!({ "place": "channel", "id": "x" }),
            "no such place",
        ),
        (
            serde_json::json!({ "place": "home", "id": "x" }),
            "home takes no id",
        ),
        (
            serde_json::json!({ "place": "server" }),
            "a server needs its id",
        ),
        (
            serde_json::json!({ "place": "rail_item", "id": "theirs", "badges": [{ "text": "1" }] }),
            "not its rail button",
        ),
        (
            serde_json::json!({ "place": "friend", "id": "p", "badges": [{}] }),
            "an empty badge",
        ),
    ] {
        assert!(
            matches!(
                session.answer(&shared, &plugin, mark(wrong)),
                HostReturn::Error { .. }
            ),
            "{why}"
        );
    }
    let clear = HostCall::new(
        call::method::UI_CLEAR_PLACES,
        serde_json::json!({ "place": "home" }),
    )
    .expect("a call");
    assert_eq!(session.answer(&shared, &plugin, clear), yes);
    session.paint(&shared, Instant::now());
    let outputs: Vec<slots::Output> = std::iter::from_fn(|| notices.try_recv().ok())
        .filter_map(|notice| match notice {
            Notice::Slot(output) => Some(output),
            _ => None,
        })
        .collect();
    assert!(outputs.iter().any(|output| matches!(
        output,
        slots::Output::MarkPlace { kind: PlaceKind::Server, id, mark: Some(mark), .. }
            if id == "discord:1" && mark.badges[0].text == "3" && mark.tooltip == "3 online"
    )));
    assert!(outputs.iter().any(|output| matches!(
        output,
        slots::Output::ClearPlaces {
            kind: Some(PlaceKind::Home),
            id: None,
            ..
        }
    )));
}

#[test]
fn with_ui_modify_a_plugin_hides_renames_and_orders() {
    const MODIFIER: &str = r#"{"api":1,"id":"com.example.marker","name":"Marker",
        "version":"1.0.0","wasm":"plugin.wasm",
        "permissions":{"capabilities":["ui.modify"]},
        "rail_items":[{"label":"Friends online","action":"online"}]}"#;
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), MODIFIER, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, _written, _inbound) = session_stub();
    let yes = HostReturn::Ok(serde_json::Value::Bool(true));
    for payload in [
        serde_json::json!({ "place": "server", "id": "discord:2", "hidden": true }),
        serde_json::json!({ "place": "folder", "id": "f1", "colour": "#ff0000",
                            "icon": "https://cdn.discordapp.com/icons/1/a.png" }),
        serde_json::json!({ "place": "rail_item", "id": "online", "name": "4 online", "icon": "users" }),
        serde_json::json!({ "place": "friend", "id": "p1", "order": -5 }),
    ] {
        assert_eq!(session.answer(&shared, &plugin, mark(payload)), yes);
    }
    let not_a_picture = serde_json::json!({ "place": "server", "id": "s", "icon": "ftp://x" });
    assert!(matches!(
        session.answer(&shared, &plugin, mark(not_a_picture)),
        HostReturn::Error { .. }
    ));
    session.paint(&shared, Instant::now());
    let marked = std::iter::from_fn(|| notices.try_recv().ok())
        .filter(|notice| matches!(notice, Notice::Slot(slots::Output::MarkPlace { .. })))
        .count();
    assert_eq!(marked, 4);
}

#[test]
fn picker_options_need_ui_modify_and_suggestions_need_nothing() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plain = installed(directory.path(), MARKER, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, _written, _inbound) = session_stub();
    let yes = HostReturn::Ok(serde_json::Value::Bool(true));
    let options = HostCall::new(
        call::method::UI_PICKER_OPTIONS,
        serde_json::json!({ "gif_pick": "insert" }),
    )
    .expect("a call");
    let answer = session.answer(&shared, &plain, options);
    assert!(matches!(answer, HostReturn::Denied { .. }), "{answer:?}");
    let suggest = |payload: serde_json::Value| {
        HostCall::new(call::method::UI_SET_SUGGESTIONS, payload).expect("a call")
    };
    let shrug = serde_json::json!({ "items": [{ "name": "shrug", "insert": "¯\\_(ツ)_/¯", "detail": "a shrug" }] });
    assert_eq!(session.answer(&shared, &plain, suggest(shrug)), yes);
    for wrong in [
        serde_json::json!({ "items": [{ "name": "a", "insert": "x" }] }),
        serde_json::json!({ "items": [{ "name": "two words", "insert": "x" }] }),
        serde_json::json!({ "items": [{ "name": "empty", "insert": "" }] }),
    ] {
        assert!(matches!(
            session.answer(&shared, &plain, suggest(wrong)),
            HostReturn::Error { .. }
        ));
    }
    session.paint(&shared, Instant::now());
    let suggested = std::iter::from_fn(|| notices.try_recv().ok()).any(|notice| {
        matches!(notice, Notice::Slot(slots::Output::Pref {
            pref: crate::prefs::Pref::Suggestions(items), ..
        }) if items.len() == 1 && items[0].name == "shrug")
    });
    assert!(suggested);
}

#[test]
fn picker_options_are_checked_and_queued() {
    const PICKY: &str = r#"{"api":1,"id":"com.example.picky","name":"Picky",
        "version":"1.0.0","wasm":"plugin.wasm",
        "permissions":{"capabilities":["ui.modify"]}}"#;
    let directory = tempfile::tempdir().expect("a temporary directory");
    let picky = installed(directory.path(), PICKY, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, _written, _inbound) = session_stub();
    let yes = HostReturn::Ok(serde_json::Value::Bool(true));
    let options = |payload: serde_json::Value| {
        HostCall::new(call::method::UI_PICKER_OPTIONS, payload).expect("a call")
    };
    let gif =
        serde_json::json!({ "gif_pick": "insert", "suggest": "here", "gif_tab": "favourites" });
    assert_eq!(session.answer(&shared, &picky, options(gif)), yes);
    for wrong in [
        serde_json::json!({ "gif_pick": "throw" }),
        serde_json::json!({ "suggest": "some" }),
        serde_json::json!({ "gif_tab": "recent" }),
        serde_json::json!({ "unknown": true }),
    ] {
        assert!(!matches!(
            session.answer(&shared, &picky, options(wrong)),
            HostReturn::Ok(_)
        ));
    }
    session.paint(&shared, Instant::now());
    let asked = std::iter::from_fn(|| notices.try_recv().ok()).any(|notice| {
        matches!(notice, Notice::Slot(slots::Output::Pref {
            pref: crate::prefs::Pref::Picker(Some(options)), ..
        }) if options.gif_insert == Some(true)
            && options.suggest == Some(crate::prefs::Suggest::Here)
            && options.gifs_favourites == Some(true))
    });
    assert!(asked);
}

#[test]
fn media_options_are_checked_and_need_ui_modify() {
    const VIEWER: &str = r#"{"api":1,"id":"com.example.viewer","name":"Viewer",
        "version":"1.0.0","wasm":"plugin.wasm",
        "permissions":{"capabilities":["ui.modify"]}}"#;
    let directory = tempfile::tempdir().expect("a temporary directory");
    let viewer = installed(directory.path(), VIEWER, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, _written, _inbound) = session_stub();
    let media = |payload: serde_json::Value| {
        HostCall::new(call::method::UI_MEDIA_OPTIONS, payload).expect("a call")
    };
    let zoom = serde_json::json!({ "viewer_zoom": true, "max_zoom": 50, "voice_speed": 1.5, "video_loop": true });
    assert_eq!(
        session.answer(&shared, &viewer, media(zoom)),
        HostReturn::Ok(serde_json::Value::Bool(true))
    );
    for wrong in [
        serde_json::json!({ "max_zoom": 51 }),
        serde_json::json!({ "voice_speed": 3.5 }),
        serde_json::json!({ "zoom_speed": 0 }),
    ] {
        assert!(matches!(
            session.answer(&shared, &viewer, media(wrong)),
            HostReturn::Error { .. }
        ));
    }
    session.paint(&shared, Instant::now());
    let asked = std::iter::from_fn(|| notices.try_recv().ok()).any(|notice| {
        matches!(notice, Notice::Slot(slots::Output::Pref {
            pref: crate::prefs::Pref::Media(Some(options)), ..
        }) if options.viewer_zoom == Some(true) && options.voice_speed == Some(1.5)
            && options.video_loop == Some(true))
    });
    assert!(asked);

    let directory = tempfile::tempdir().expect("a temporary directory");
    let plain = installed(directory.path(), MARKER, b"not a real module");
    let (wake, _notices) = notice_channel();
    let elsewhere = super::shared(directory.path(), wake);
    assert!(matches!(
        session.answer(
            &elsewhere,
            &plain,
            media(serde_json::json!({ "video_loop": true }))
        ),
        HostReturn::Denied { .. }
    ));
}

fn ask_app(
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

/// Suppressing a message's embeds is an edit's: `messages.send` and a click,
/// then the application's; an unfurl takes web links alone, on the hosts the
/// manifest lists (`part_perm_holes` checks the hosts).
#[test]
fn embeds_are_suppressed_behind_a_click_and_links_unfurled() {
    use super::super::more_calls::MoreCall;
    const EMBEDDER: &str = r#"{"api":1,"id":"com.example.embeds","name":"Embeds",
        "version":"1.0.0","wasm":"plugin.wasm",
        "permissions":{"capabilities":["messages.send","messages.read","network"],
            "network":["example.com"]}}"#;
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), EMBEDDER, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let suppress = serde_json::json!({ "room": "discord:1:2", "message": "d:3" });
    let answer = ask_app(
        &shared,
        &plugin,
        call::method::MESSAGES_SUPPRESS_EMBEDS,
        suppress.clone(),
    );
    assert!(
        matches!(answer, HostReturn::Denied { .. }),
        "no click: {answer:?}"
    );
    shared.gesture(&plugin);
    let answer = ask_app(
        &shared,
        &plugin,
        call::method::MESSAGES_SUPPRESS_EMBEDS,
        suppress,
    );
    assert!(matches!(answer, HostReturn::Pending { .. }), "{answer:?}");
    let unfurl = serde_json::json!({ "urls": ["https://example.com/a"] });
    let answer = ask_app(&shared, &plugin, call::method::DISCORD_UNFURL, unfurl);
    assert!(matches!(answer, HostReturn::Pending { .. }), "{answer:?}");
    for wrong in [
        serde_json::json!({ "urls": [] }),
        serde_json::json!({ "urls": ["javascript:alert(1)"] }),
    ] {
        let answer = ask_app(&shared, &plugin, call::method::DISCORD_UNFURL, wrong);
        assert!(matches!(answer, HostReturn::Error { .. }), "{answer:?}");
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
            AppCall::More(MoreCall::SuppressEmbeds {
                room: "discord:1:2".into(),
                message: "d:3".into(),
                suppress: true,
            }),
            AppCall::More(MoreCall::Unfurl {
                urls: vec!["https://example.com/a".into()],
            }),
        ]
    );
}

/// A chain's answer about one held hook, as the session announces it: the
/// helper of `part_15`, for the round's hooks.
pub(super) fn answer_more_hook(
    manifest: &str,
    hook: HookKind,
    subject: HookSubject,
    answer: HookOutcome,
) -> Option<Notice> {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), manifest, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();
    let held = HeldSend {
        id: 21,
        draft: Draft {
            room: String::new(),
            body: String::new(),
            reply_to: None,
            attachments: Vec::new(),
            reply_ping: None,
        },
        hook,
        chain: vec![plugin.clone()],
        deadline: Instant::now() + Duration::from_millis(500),
        switcher: None,
    };
    runtime().block_on(session.on_command(
        &shared,
        Request::Hook {
            held,
            request: Box::new(HookRequest { hook, subject }),
        },
    ));
    let _activate = next_frame(&written);
    let frame = next_frame(&written);
    assert!(
        session
            .on_frame(&shared, hook_done(frame.id, answer, Some(plugin)))
            .is_none()
    );
    notices.recv_timeout(Duration::from_millis(300)).ok()
}

/// A notification's chain shows it as rewritten, through Do Not Disturb,
/// or keeps it back.
#[test]
fn a_notification_is_rewritten_shown_or_kept_back() {
    use super::super::more_calls::{MoreNotice, Shown};
    use yapfast_plugin_api::hook::NotificationPending;
    const GATE: &str = r#"{"api":1,"id":"com.example.gate","name":"Gate",
        "version":"1.0.0","wasm":"plugin.wasm",
        "activation":{"on":["event:app_focus"]},
        "permissions":{"capabilities":["notifications.intercept"]}}"#;
    let pending = NotificationPending {
        room: "d:1/2".into(),
        title: "Ann".into(),
        body: "hi".into(),
        dnd: true,
        ..NotificationPending::default()
    };
    let rewritten = NotificationPending {
        title: "Ann (Friends)".into(),
        show: true,
        ..pending.clone()
    };
    let shown = answer_more_hook(
        GATE,
        HookKind::NotificationPreShow,
        HookSubject::Notification(pending.clone()),
        HookOutcome::Changed(HookSubject::Notification(rewritten.clone())),
    );
    assert_eq!(
        shown,
        Some(Notice::More(MoreNotice::Notification {
            id: 21,
            shown: Shown::Changed(Box::new(rewritten)),
        }))
    );
    let kept = answer_more_hook(
        GATE,
        HookKind::NotificationPreShow,
        HookSubject::Notification(pending.clone()),
        HookOutcome::Block {
            reason: "silenced".into(),
        },
    );
    assert!(matches!(
        kept,
        Some(Notice::More(MoreNotice::Notification {
            shown: Shown::Dropped,
            ..
        }))
    ));
    let as_is = answer_more_hook(
        GATE,
        HookKind::NotificationPreShow,
        HookSubject::Notification(pending),
        HookOutcome::Unchanged,
    );
    assert!(matches!(
        as_is,
        Some(Notice::More(MoreNotice::Notification {
            shown: Shown::AsIs,
            ..
        }))
    ));
}

/// Spoilers are shown for the window to take, with no capability; a pin is
/// an edit's, behind a click.
#[test]
fn spoilers_are_shown_and_a_pin_waits_for_a_click() {
    use super::super::more_calls::MoreCall;
    const PINNER: &str = r#"{"api":1,"id":"com.example.pinner","name":"Pinner",
        "version":"1.0.0","wasm":"plugin.wasm",
        "permissions":{"capabilities":["messages.send"]}}"#;
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), PINNER, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, _written, _inbound) = session_stub();
    let reveal = HostCall::new(
        call::method::MESSAGES_REVEAL_SPOILERS,
        serde_json::json!({ "room": "discord:1:2" }),
    )
    .expect("a call");
    assert_eq!(
        session.answer(&shared, &plugin, reveal),
        HostReturn::Ok(serde_json::Value::Bool(true))
    );
    session.paint(&shared, Instant::now());
    let pin = serde_json::json!({ "room": "discord:1:2", "message": "d:3", "pinned": false });
    let answer = ask_app(&shared, &plugin, call::method::MESSAGES_PIN, pin.clone());
    assert!(matches!(answer, HostReturn::Denied { .. }), "{answer:?}");
    shared.gesture(&plugin);
    let answer = ask_app(&shared, &plugin, call::method::MESSAGES_PIN, pin);
    assert!(matches!(answer, HostReturn::Pending { .. }), "{answer:?}");
    let notices: Vec<Notice> = notices.try_iter().collect();
    assert!(notices.iter().any(|notice| matches!(notice,
        Notice::Slot(slots::Output::Pref { pref: crate::prefs::Pref::Reveal { room, message: None }, .. })
            if room == "discord:1:2")));
    assert!(notices.iter().any(|notice| matches!(
        notice,
        Notice::Call {
            request: AppCall::More(MoreCall::Pin { pinned: false, .. }),
            ..
        }
    )));
}

/// The activities about to be published come back as the chain left them,
/// none at all for a block.
#[test]
fn the_activities_are_published_as_the_chain_leaves_them() {
    use super::super::more_calls::MoreNotice;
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

/// Who reacted is asked of Discord with `messages.read`, a page at most 100.
#[test]
fn who_reacted_is_asked_of_discord() {
    use super::super::more_calls::MoreCall;
    const READER: &str = r#"{"api":1,"id":"com.example.reactions","name":"Reactions",
        "version":"1.0.0","wasm":"plugin.wasm",
        "permissions":{"capabilities":["messages.read"]}}"#;
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), READER, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let asked =
        serde_json::json!({ "room": "discord:1:2", "message": "3", "emoji": "👍", "limit": 500 });
    let answer = ask_app(
        &shared,
        &plugin,
        call::method::DISCORD_REACTION_USERS,
        asked,
    );
    assert!(matches!(answer, HostReturn::Pending { .. }), "{answer:?}");
    let empty = serde_json::json!({ "room": "discord:1:2", "message": "3", "emoji": " " });
    let answer = ask_app(
        &shared,
        &plugin,
        call::method::DISCORD_REACTION_USERS,
        empty,
    );
    assert!(matches!(answer, HostReturn::Error { .. }), "{answer:?}");
    let handed = notices.try_iter().find_map(|notice| match notice {
        Notice::Call { request, .. } => Some(request),
        _ => None,
    });
    assert_eq!(
        handed,
        Some(AppCall::More(MoreCall::ReactionUsers {
            room: "discord:1:2".into(),
            message: "3".into(),
            emoji: "👍".into(),
            burst: false,
            after: None,
            limit: 100,
        }))
    );
}

/// Time patterns need `ui.modify` and fit a line.
#[test]
fn time_patterns_are_checked() {
    const TIMES: &str = r#"{"api":1,"id":"com.example.times","name":"Times",
        "version":"1.0.0","wasm":"plugin.wasm",
        "permissions":{"capabilities":["ui.modify"]}}"#;
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), TIMES, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, _written, _inbound) = session_stub();
    let times = |payload: serde_json::Value| {
        HostCall::new(call::method::UI_TIME_OPTIONS, payload).expect("a call")
    };
    assert_eq!(
        session.answer(
            &shared,
            &plugin,
            times(serde_json::json!({ "same_day": "[Today at] HH:mm" }))
        ),
        HostReturn::Ok(serde_json::Value::Bool(true))
    );
    let long = "Y".repeat(65);
    assert!(matches!(
        session.answer(
            &shared,
            &plugin,
            times(serde_json::json!({ "other": long }))
        ),
        HostReturn::Error { .. }
    ));
    session.paint(&shared, Instant::now());
    let given = notices.try_iter().any(|notice| {
        matches!(notice,
        Notice::Slot(slots::Output::Pref { pref: crate::prefs::Pref::Time(Some(time)), .. })
            if time.same_day.as_deref() == Some("[Today at] HH:mm"))
    });
    assert!(given);
}

/// A channel's overwrites and a server's hidden channels are asked of the
/// account's session with `servers.read`.
#[test]
fn overwrites_and_hidden_channels_need_servers_read() {
    use super::super::more_calls::MoreCall;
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
    use super::super::more_calls::MoreCall;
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
    use super::super::more_calls::MoreCall;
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

/// `voice.decline` and `voice.ignore_call` name a room and need
/// `voice.control`; `ignore` is true when left out.
#[test]
fn declining_and_ignoring_a_call_name_a_room() {
    use super::super::more_calls::{self, MoreCall};
    use yapfast_plugin_api::capability::Capability;
    for method in [call::method::VOICE_DECLINE, call::method::VOICE_IGNORE_CALL] {
        let bare = HostCall::new(method, serde_json::json!({})).expect("a call");
        assert!(
            more_calls::parse(method, &bare).is_err(),
            "{method} needs a room"
        );
        let request =
            HostCall::new(method, serde_json::json!({ "room": "discord:@me:30" })).expect("a call");
        let parsed = more_calls::parse(method, &request).expect("it parses");
        assert_eq!(parsed.capability(), Some(Capability::VoiceControl));
        assert!(more_calls::is_method(method));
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
    let MoreCall::VoiceIgnoreCall(asked) =
        more_calls::parse(call::method::VOICE_IGNORE_CALL, &request).expect("it parses")
    else {
        panic!("ignore_call");
    };
    assert!(!asked.ignore);
}

/// `ui.open_page` names one of Yapfast's pages, or a Settings section, and
/// is a navigation: no capability, a click (or `startup.open` at start).
#[test]
fn opening_a_page_names_one_yapfast_has() {
    use super::super::more_calls::{self, MoreCall};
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
        let parsed = more_calls::parse(call::method::UI_OPEN_PAGE, &request).expect("it parses");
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
        assert!(
            more_calls::parse(call::method::UI_OPEN_PAGE, &request).is_err(),
            "{page} isn't a page"
        );
    }
    assert!(more_calls::is_method(call::method::UI_OPEN_PAGE));
}

/// `presence.idle_options` takes minutes within a day and `stay`, both
/// optional, and `presence.wake` nothing; both need `presence.write`.
#[test]
fn idle_options_and_wake_parse_and_need_presence_write() {
    use super::super::more_calls::{self, MoreCall};
    let request = HostCall::new(
        call::method::PRESENCE_IDLE_OPTIONS,
        serde_json::json!({ "after_minutes": 2, "stay": true }),
    )
    .expect("a call");
    let parsed =
        more_calls::parse(call::method::PRESENCE_IDLE_OPTIONS, &request).expect("it parses");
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
        more_calls::parse(call::method::PRESENCE_IDLE_OPTIONS, &bare),
        Ok(MoreCall::PresenceIdleOptions(asked)) if asked == call::PresenceIdleOptions::default()
    ));
    for wrong in [
        serde_json::json!({ "after_minutes": 1441 }),
        serde_json::json!({ "after_minutes": -1 }),
        serde_json::json!({ "minutes": 5 }),
    ] {
        let request =
            HostCall::new(call::method::PRESENCE_IDLE_OPTIONS, wrong.clone()).expect("a call");
        assert!(
            more_calls::parse(call::method::PRESENCE_IDLE_OPTIONS, &request).is_err(),
            "{wrong}"
        );
    }
    let request =
        HostCall::new(call::method::PRESENCE_WAKE, serde_json::json!({})).expect("a call");
    let parsed = more_calls::parse(call::method::PRESENCE_WAKE, &request).expect("it parses");
    assert!(matches!(parsed, MoreCall::PresenceWake(_)));
    assert_eq!(
        parsed.capability(),
        Some(yapfast_plugin_api::capability::Capability::PresenceWrite)
    );
    assert!(more_calls::is_method(call::method::PRESENCE_IDLE_OPTIONS));
    assert!(more_calls::is_method(call::method::PRESENCE_WAKE));
}

/// `spotify.set_overrides` takes SpotifyCrack's three switches, each off when
/// left out, nothing else, and needs `spotify.overrides`.
#[test]
fn spotify_set_overrides_takes_three_switches_and_needs_its_capability() {
    use super::super::more_calls::{self, MoreCall};
    let parse = |payload| {
        let request = HostCall::new(call::method::SPOTIFY_SET_OVERRIDES, payload).expect("a call");
        more_calls::parse(call::method::SPOTIFY_SET_OVERRIDES, &request)
    };
    let parsed =
        parse(serde_json::json!({"premium": true, "no_auto_pause": true})).expect("it parses");
    match &parsed {
        MoreCall::SpotifySetOverrides(asked) => {
            assert!(asked.premium && asked.no_auto_pause && !asked.keep_activity_on_idle);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(
        parsed.capability(),
        Some(yapfast_plugin_api::capability::Capability::SpotifyOverrides)
    );
    assert!(matches!(
        parse(serde_json::json!({})),
        Ok(MoreCall::SpotifySetOverrides(asked)) if asked == call::SpotifySetOverrides::default()
    ));
    assert!(parse(serde_json::json!({"local_fallback": true})).is_err());
    assert!(more_calls::is_method(call::method::SPOTIFY_SET_OVERRIDES));
}
