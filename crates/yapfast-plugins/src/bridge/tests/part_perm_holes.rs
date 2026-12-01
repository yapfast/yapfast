//! Holes a review found, each closed: `discord.unfurl` reaching any host with
//! only `messages.read`, and `ui.mark_place` showing a picture from any host.
//!
//! The manifests and payloads are written as JSON, so each test reads the
//! same against the build before the fix, where it fails.

use super::*;
use crate::places::PlaceKind;

/// A call as the helper hands it over, and the answer the session wrote, or
/// `pending` when it handed the call to the application or held it.
fn ask_now(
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
            tag: "handed or held".into(),
        },
    }
}

/// What the session told the application since the last look: the calls it
/// handed over, and the capabilities it asked the person about.
fn told(notices: &std::sync::mpsc::Receiver<Notice>) -> (Vec<AppCall>, Vec<Capability>) {
    let (mut calls, mut asked) = (Vec::new(), Vec::new());
    for notice in notices.try_iter() {
        match notice {
            Notice::Call { request, .. } => calls.push(request),
            Notice::Powerful { capability, .. } => asked.push(capability),
            _ => {}
        }
    }
    (calls, asked)
}

fn refused_for(answer: &HostReturn, needs: &str) {
    let HostReturn::Denied { reason } = answer else {
        panic!("should be refused for want of `{needs}`: {answer:?}");
    };
    assert!(reason.contains(needs), "{reason}");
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
    shared
        .powerful
        .allow(&anywhere, asked[0], None)
        .expect("saved");
    let answer = ask_now(&shared, &anywhere, call::method::DISCORD_UNFURL, away);
    assert!(matches!(answer, HostReturn::Pending { .. }), "{answer:?}");
    let (handed, _) = told(&notices);
    assert_eq!(handed.len(), 1, "allowed, it goes: {handed:?}");
}

/// A place's picture from the web is Discord's CDN, or a host the manifest
/// lists with `images.web`, as its doc says and an image cell's is.
#[test]
fn a_place_picture_from_the_web_needs_images_web_and_a_listed_host() {
    const RENAMER: &str = r#"{"api":1,"id":"com.example.renamer","name":"Renamer",
        "version":"1.0.0","wasm":"plugin.wasm",
        "permissions":{"capabilities":["ui.modify"]}}"#;
    const PICTURES: &str = r#"{"api":1,"id":"com.example.pictures","name":"Pictures",
        "version":"1.0.0","wasm":"plugin.wasm",
        "permissions":{"capabilities":["ui.modify","images.web"],
            "network":["i.example.com"]}}"#;
    let mark = |icon: &str| {
        HostCall::new(
            call::method::UI_MARK_PLACE,
            serde_json::json!({ "place": "server", "id": "discord:1", "icon": icon }),
        )
        .expect("a call")
    };
    let directory = tempfile::tempdir().expect("a temporary directory");
    let [renamer, pictures]: [PluginId; 2] = install_all(directory.path(), &[RENAMER, PICTURES])
        .try_into()
        .expect("two plugins");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, _written, _inbound) = session_stub();
    let yes = HostReturn::Ok(serde_json::Value::Bool(true));

    let cdn = "https://cdn.discordapp.com/icons/1/a.png";
    assert_eq!(session.answer(&shared, &renamer, mark(cdn)), yes);
    let tracker = "https://tracker.example/pixel.png?who=me";
    let answer = session.answer(&shared, &renamer, mark(tracker));
    assert!(
        matches!(&answer, HostReturn::Error { message } if message.contains("images.web")),
        "{answer:?}"
    );

    let listed = "https://i.example.com/folder.png";
    assert_eq!(session.answer(&shared, &pictures, mark(listed)), yes);
    let answer = session.answer(&shared, &pictures, mark(tracker));
    assert!(
        matches!(&answer, HostReturn::Error { message } if message.contains("tracker.example")),
        "{answer:?}"
    );
    assert_eq!(session.answer(&shared, &pictures, mark(cdn)), yes);

    session.paint(&shared, Instant::now());
    let icons: Vec<String> = notices
        .try_iter()
        .filter_map(|notice| match notice {
            Notice::Slot(slots::Output::MarkPlace {
                kind: PlaceKind::Server,
                mark: Some(mark),
                ..
            }) => mark.icon,
            _ => None,
        })
        .collect();
    assert!(
        !icons.iter().any(|icon| icon.contains("tracker.example")),
        "{icons:?}"
    );
}
