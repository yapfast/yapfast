use super::*;
use yapfast_plugin_api::hook::SwitcherPlace;

const RANK_MANIFEST: &str = r#"{"api":1,"id":"com.example.rank","name":"Rank",
        "version":"1.0.0","wasm":"plugin.wasm",
        "activation":{"on":["event:app_focus"]},
        "permissions":{"capabilities":["switcher.rank"]}}"#;

fn places(query: &str, ids: &[&str]) -> SwitcherPending {
    SwitcherPending {
        query: query.into(),
        places: ids
            .iter()
            .map(|id| SwitcherPlace {
                id: (*id).into(),
                name: (*id).into(),
                kind: "channel".into(),
            })
            .collect(),
    }
}

#[test]
fn a_ranking_reorders_and_filters_what_it_was_shown_and_nothing_else() {
    let asked = places("ge", &["a", "b", "c"]);
    let ranked = answer_hook(
        RANK_MANIFEST,
        HookKind::SwitcherRank,
        HookSubject::Switcher(asked.clone()),
        Some(asked.clone()),
        HookOutcome::Changed(HookSubject::Switcher(places("ge", &["c", "a"]))),
    );
    match ranked {
        Some(Notice::SwitcherRanked { query, order, .. }) => {
            assert_eq!(query, "ge");
            assert_eq!(order, ["c", "a"]);
        }
        other => panic!("a ranking, not {other:?}"),
    }
    let added = answer_hook(
        RANK_MANIFEST,
        HookKind::SwitcherRank,
        HookSubject::Switcher(asked.clone()),
        Some(asked),
        HookOutcome::Changed(HookSubject::Switcher(places("ge", &["a", "z"]))),
    );
    assert!(added.is_none(), "a place it made up: {added:?}");
}

#[test]
fn the_title_takes_a_few_plain_words_with_window_title_and_none_without() {
    let manifest = r#"{"api":1,"id":"com.example.title","name":"Title","version":"1.0.0",
        "wasm":"plugin.wasm","permissions":{"capabilities":["window.title"]}}"#;
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), manifest, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, _written, _inbound) = session_stub();
    let title = |suffix: &str| HostCall {
        method: call::method::WINDOW_SET_TITLE.to_owned(),
        payload: serde_json::json!({ "suffix": suffix }),
    };
    let answer = session.answer(&shared, &plugin, title("3 unread"));
    assert!(matches!(answer, HostReturn::Ok(_)), "{answer:?}");
    assert_eq!(
        notices
            .recv_timeout(Duration::from_secs(1))
            .expect("a notice"),
        Notice::WindowTitle {
            plugin: plugin.clone(),
            suffix: Some("3 unread".into())
        }
    );
    assert!(matches!(
        session.answer(&shared, &plugin, title(&"x".repeat(40))),
        HostReturn::Error { .. }
    ));
    assert!(matches!(
        session.answer(&shared, &plugin, title("a\u{202e}b")),
        HostReturn::Error { .. }
    ));

    let directory = tempfile::tempdir().expect("a temporary directory");
    let quiet = installed(
        directory.path(),
        r#"{"api":1,"id":"com.example.quiet","name":"Quiet","version":"1.0.0",
            "wasm":"plugin.wasm","permissions":{"capabilities":["storage"]}}"#,
        b"not a real module",
    );
    let (wake, _notices) = notice_channel();
    let shared = super::shared(directory.path(), wake);
    let refused = session.answer(&shared, &quiet, title("hi"));
    match refused {
        HostReturn::Denied { reason } => assert!(reason.contains("window.title"), "{reason}"),
        other => panic!("refused, not {other:?}"),
    }
}
