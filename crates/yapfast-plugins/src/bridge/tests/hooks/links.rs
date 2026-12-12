use super::*;
use crate::bridge::more_calls::{self, MoreCall};
use yapfast_plugin_api::hook::LinkOffer;

const OFFER_MANIFEST: &str = r#"{"api":1,"id":"com.example.openinapp","name":"Open In App",
        "version":"1.0.0","wasm":"plugin.wasm",
        "activation":{"on":["event:app_focus"]},
        "permissions":{"capabilities":["links.offer"],"link-hosts":["open.spotify.com"],
                       "schemes":["spotify"]}}"#;

fn link(offer: Option<LinkOffer>) -> HookSubject {
    HookSubject::Link(LinkPending {
        url: "https://open.spotify.com/track/1".into(),
        offer,
    })
}

#[test]
fn an_offer_to_open_a_link_is_its_plugins_and_opens_a_listed_scheme() {
    let offer = |uri: &str| LinkOffer {
        label: "Open in Spotify".into(),
        uri: uri.into(),
    };
    let shown = answer_hook(
        OFFER_MANIFEST,
        HookKind::LinkOpen,
        link(None),
        None,
        HookOutcome::Changed(link(Some(offer("spotify:track:1")))),
    );
    match shown {
        Some(Notice::LinkOffer {
            id,
            plugin,
            label,
            uri,
        }) => {
            assert_eq!(id, 21);
            assert_eq!(plugin.as_str(), "com.example.openinapp");
            assert_eq!(label, "Open in Spotify");
            assert_eq!(uri, "spotify:track:1");
        }
        other => panic!("an offer, not {other:?}"),
    }
    // A scheme the manifest doesn't list is no offer.
    let refused = answer_hook(
        OFFER_MANIFEST,
        HookKind::LinkOpen,
        link(None),
        None,
        HookOutcome::Changed(link(Some(offer("steam://run/1")))),
    );
    assert!(refused.is_none(), "{refused:?}");
    // Nor is one that changed the link it was asked about.
    let moved = answer_hook(
        OFFER_MANIFEST,
        HookKind::LinkOpen,
        link(None),
        None,
        HookOutcome::Changed(HookSubject::Link(LinkPending {
            url: "https://evil.example/".into(),
            offer: Some(offer("spotify:track:1")),
        })),
    );
    assert!(moved.is_none(), "{moved:?}");
}

#[test]
fn only_a_link_to_a_listed_host_reaches_a_plugin() {
    assert_eq!(
        crate::bridge::supervisor_hooks::link_host("https://user@Open.Spotify.com:443/x?y"),
        Some("open.spotify.com".to_owned())
    );
    assert_eq!(
        crate::bridge::supervisor_hooks::link_host("spotify:track:1"),
        None
    );
    let directory = tempfile::tempdir().expect("a temporary directory");
    let _plugin = installed(directory.path(), OFFER_MANIFEST, b"not a real module");
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let registry = shared.registry();
    let chain = registry.chain(HookKind::LinkOpen);
    assert_eq!(chain.len(), 1, "links.offer puts it in the chain");
    let patterns = &registry
        .entry(&chain[0])
        .expect("installed")
        .manifest
        .permissions
        .link_hosts;
    assert!(
        patterns
            .iter()
            .any(|pattern| pattern.matches("open.spotify.com"))
    );
    assert!(
        !patterns
            .iter()
            .any(|pattern| pattern.matches("example.com"))
    );
}

/// `ui.link_options` needs `ui.modify`, and the application answers it.
#[test]
fn link_options_need_ui_modify() {
    let request = HostCall::new(
        call::method::UI_LINK_OPTIONS,
        serde_json::json!({ "ask_masked": false }),
    )
    .expect("a call");
    let parsed = more_calls::parse(&request).expect("it parses");
    assert_eq!(
        parsed,
        MoreCall::UiLinkOptions(call::UiLinkOptions {
            ask_masked: Some(false),
        })
    );
    assert_eq!(parsed.capability(), Some(Capability::UiModify));
    assert!(!parsed.answered_later());
}

const SPOTIFY_MANIFEST: &str = r#"{"api":1,"id":"com.example.spotify","name":"Spot","version":"1.0.0",
    "wasm":"plugin.wasm","permissions":{"capabilities":["oauth.login"],"network":["api.spotify.com"]},
    "oauth":[{"provider":"spotify","client_id":"abc123","scopes":["user-read-playback-state"]}]}"#;

fn oauth_call(shared: &Arc<Shared>, plugin: &PluginId, method: &str, provider: &str) -> HostReturn {
    let (_session_directory, mut session, written, _inbound) = session_stub();
    let call = HostCall {
        method: method.to_owned(),
        payload: serde_json::json!({ "provider": provider }),
    };
    // A token is answered from a task of its own, which runs while this waits.
    runtime().block_on(async {
        session.on_call(shared, 9, plugin.clone(), call);
        tokio::time::sleep(Duration::from_millis(200)).await;
    });
    returned(
        &written
            .recv_timeout(Duration::from_secs(2))
            .expect("an answer"),
    )
    .1
}

/// A sign-in opens the browser, so it needs the person's click; a service the
/// manifest doesn't name, or a token before any sign-in, is said plainly.
#[test]
fn a_sign_in_needs_a_click_and_a_service_the_manifest_names() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), SPOTIFY_MANIFEST, b"not a real module");
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);

    let answer = oauth_call(&shared, &plugin, call::method::OAUTH_LOGIN, "spotify");
    let HostReturn::Denied { reason } = answer else {
        panic!("a sign-in without a click: {answer:?}");
    };
    assert!(reason.contains("click"), "{reason}");

    shared.gesture(&plugin);
    let answer = oauth_call(&shared, &plugin, call::method::OAUTH_LOGIN, "twitch");
    assert!(
        matches!(&answer, HostReturn::Error { message } if message.contains("twitch")),
        "{answer:?}"
    );

    let answer = oauth_call(&shared, &plugin, call::method::OAUTH_TOKEN, "spotify");
    assert!(
        matches!(&answer, HostReturn::Error { message } if message.contains("oauth.login")),
        "not signed in yet: {answer:?}"
    );

    let logout = crate::bridge::session_oauth::oauth_logout(
        &shared,
        &plugin,
        &HostCall {
            method: call::method::OAUTH_LOGOUT.to_owned(),
            payload: serde_json::json!({ "provider": "spotify" }),
        },
    );
    assert_eq!(logout, HostReturn::Ok(serde_json::Value::Bool(false)));
}
