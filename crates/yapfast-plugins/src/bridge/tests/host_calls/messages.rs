use super::*;

/// Suppressing a message's embeds is an edit's: `messages.send` and a click,
/// then the application's; an unfurl takes web links alone, on the hosts the
/// manifest lists.
#[test]
fn embeds_are_suppressed_behind_a_click_and_links_unfurled() {
    use crate::bridge::more_calls::MoreCall;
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

/// Spoilers are shown for the window to take, with no capability; a pin is
/// an edit's, behind a click.
#[test]
fn spoilers_are_shown_and_a_pin_waits_for_a_click() {
    use crate::bridge::more_calls::MoreCall;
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

/// Who reacted is asked of Discord with `messages.read`, a page at most 100.
#[test]
fn who_reacted_is_asked_of_discord() {
    use crate::bridge::more_calls::MoreCall;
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

/// `composer.reply_ping` takes a room and the @'s state, needs
/// `messages.intercept`, and no click: `reply_start` is no gesture.
#[test]
fn the_reply_bars_at_is_set_with_messages_intercept() {
    use crate::bridge::more_calls::{self, MoreCall};
    let request = HostCall::new(
        call::method::COMPOSER_REPLY_PING,
        serde_json::json!({ "room": "discord:1:2", "ping": false }),
    )
    .expect("a call");
    let parsed = more_calls::parse(&request).expect("it parses");
    assert!(matches!(
        &parsed,
        MoreCall::ComposerReplyPing(asked) if asked.room == "discord:1:2" && !asked.ping
    ));
    assert_eq!(
        parsed.capability(),
        Some(yapfast_plugin_api::capability::Capability::MessagesIntercept)
    );
    assert!(!parsed.needs_gesture());
    let wrong =
        HostCall::new(call::method::COMPOSER_REPLY_PING, serde_json::json!({})).expect("a call");
    assert!(more_calls::parse(&wrong).is_err());
    assert_eq!(
        crate::permissions::event_capability(yapfast_plugin_api::event::EventKind::ReplyStart),
        Some(yapfast_plugin_api::capability::Capability::MessagesRead)
    );
}

/// `discord.unfurl` has Discord's servers open the links as the account, so
/// it reaches what `http.fetch` reaches: `network` and the listed hosts, or
/// any with `net.any` once allowed. `messages.read` alone reaches nothing.
#[test]
fn an_unfurl_reaches_only_the_hosts_a_fetch_would() {
    const READER: &str = r#"{"api":1,"id":"com.example.reader","name":"Reader",
        "version":"1.0.0","wasm":"plugin.wasm",
        "permissions":{"capabilities":["messages.read"]}}"#;
    const LISTED: &str = r#"{"api":1,"id":"com.example.listed","name":"Listed",
        "version":"1.0.0","wasm":"plugin.wasm",
        "permissions":{"capabilities":["network"],
            "network":["example.com","*.cdn.example.com"]}}"#;
    const ANYWHERE: &str = r#"{"api":1,"id":"com.example.anywhere","name":"Anywhere",
        "version":"1.0.0","wasm":"plugin.wasm",
        "permissions":{"capabilities":["net.any"]}}"#;
    let unfurl = |urls: &[&str]| serde_json::json!({ "urls": urls });
    let directory = tempfile::tempdir().expect("a temporary directory");
    let [reader, listed, anywhere]: [PluginId; 3] =
        install_all(directory.path(), &[READER, LISTED, ANYWHERE])
            .try_into()
            .expect("three plugins");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);

    refused_for(
        &ask_now(
            &shared,
            &reader,
            call::method::DISCORD_UNFURL,
            unfurl(&["https://example.com/a"]),
        ),
        "network",
    );
    for fine in [
        &["https://example.com/a"][..],
        &[
            "http://EXAMPLE.com:8080/a?b#c",
            "https://img.cdn.example.com/x",
        ],
    ] {
        let answer = ask_now(&shared, &listed, call::method::DISCORD_UNFURL, unfurl(fine));
        assert!(
            matches!(answer, HostReturn::Pending { .. }),
            "{fine:?}: {answer:?}"
        );
    }
    for wrong in [
        &["https://evil.example/?data=secret"][..],
        &["https://example.com/a", "https://evil.example/b"],
        &["https://example.com@evil.example/"],
        &["https://example.com.evil.example/"],
    ] {
        let answer = ask_now(
            &shared,
            &listed,
            call::method::DISCORD_UNFURL,
            unfurl(wrong),
        );
        refused_for(&answer, "network");
    }
    let (handed, _) = told(&notices);
    assert_eq!(handed.len(), 2, "only the listed ones went: {handed:?}");

    // `net.any` is the powerful tier's: off until Advanced's switch, then
    // asked about the first time.
    let away = unfurl(&["https://anywhere.example/a"]);
    let answer = ask_now(
        &shared,
        &anywhere,
        call::method::DISCORD_UNFURL,
        away.clone(),
    );
    assert!(matches!(answer, HostReturn::Denied { .. }), "{answer:?}");
    shared.powerful.set_enabled(true).expect("saved");
    let answer = ask_now(
        &shared,
        &anywhere,
        call::method::DISCORD_UNFURL,
        away.clone(),
    );
    assert!(matches!(answer, HostReturn::Pending { .. }), "{answer:?}");
    let (handed, asked) = told(&notices);
    assert!(handed.is_empty(), "it waits for the answer: {handed:?}");
    assert_eq!(
        asked.iter().map(|each| each.as_str()).collect::<Vec<_>>(),
        ["net.any"]
    );
    shared.grant(&anywhere, asked[0], None).expect("saved");
    let answer = ask_now(&shared, &anywhere, call::method::DISCORD_UNFURL, away);
    assert!(matches!(answer, HostReturn::Pending { .. }), "{answer:?}");
    let (handed, _) = told(&notices);
    assert_eq!(handed.len(), 1, "allowed, it goes: {handed:?}");
}
