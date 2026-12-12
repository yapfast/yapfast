use super::http::{fetch_call, install_gate};
use super::*;

/// A manifest that may reach the network and names no host, so every
/// request it makes is a question for the person.
pub(super) const CONSENT_MANIFEST: &str = r#"{"api":1,"id":"com.example.fetcher","name":"Fetcher",
        "version":"1.0.0","wasm":"plugin.wasm",
        "permissions":{"capabilities":["network"],"network":[]}}"#;

/// How many of `plugin`'s requests for `host` are waiting on a dialog.
fn waiting(shared: &Shared, plugin: &PluginId, host: &str) -> usize {
    shared
        .held
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&(plugin.clone(), host.to_owned()))
        .map_or(0, Vec::len)
}

/// Waits until `count` requests for `(plugin, host)` are held. The task that
/// holds one does so just after it announces, so a test waits for the state
/// rather than for the notice.
fn wait_held(shared: &Shared, plugin: &PluginId, host: &str, count: usize) {
    for _ in 0..400 {
        if waiting(shared, plugin, host) == count {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!(
        "{count} requests for {host} should be waiting, and {} are",
        waiting(shared, plugin, host)
    );
}

/// Answers a question the way the application does: the answer is kept by
/// the grants first, and only then are the requests waiting on it let go.
pub(super) fn answer_about(
    grants: &Grants,
    shared: &Shared,
    plugin: &PluginId,
    host: &str,
    allow: bool,
) -> usize {
    let pattern = HostPattern::parse(host).expect("a test host");
    let lasts = crate::grants::Lasts::Session;
    if allow {
        grants.allow(plugin, &pattern, lasts).expect("an allow");
        shared.answer_held(plugin, host, Answered::Allowed)
    } else {
        grants.deny(plugin, &pattern, lasts).expect("a deny");
        let reason = format!("you refused {host} for {plugin}");
        shared.answer_held(plugin, host, Answered::Denied(reason))
    }
}

#[test]
fn a_fetch_for_a_host_nobody_allowed_is_held_rather_than_refused() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), CONSENT_MANIFEST, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();
    install_gate(&shared, directory.path(), &plugin);

    let runtime = runtime();
    runtime.block_on(async {
        session.on_call(
            &shared,
            7,
            plugin.clone(),
            fetch_call("https://api.example.com/x"),
        );
    });
    wait_held(&shared, &plugin, "api.example.com", 1);
    let Notice::Consent {
        plugin: asked,
        host,
    } = notices
        .recv_timeout(Duration::from_secs(2))
        .expect("the person is asked about the host")
    else {
        panic!("an undeclared host is a question, not anything else");
    };
    assert_eq!(asked, plugin);
    assert_eq!(host, "api.example.com");
    // The guest was given `pending` by the helper, and nothing is answered
    // while the question stands: a late answer is what it expects.
    assert!(
        written.recv_timeout(Duration::from_millis(150)).is_err(),
        "a request waiting on a dialog is not refused"
    );
}

#[test]
fn an_allow_completes_the_held_request_and_the_answer_reaches_the_guest() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), CONSENT_MANIFEST, b"not a real module");
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();
    let grants = install_gate(&shared, directory.path(), &plugin);
    let runtime = runtime();
    runtime.block_on(async {
        session.on_call(
            &shared,
            7,
            plugin.clone(),
            fetch_call("https://api.example.com/x"),
        );
    });
    wait_held(&shared, &plugin, "api.example.com", 1);

    assert_eq!(
        answer_about(&grants, &shared, &plugin, "api.example.com", true),
        1
    );
    let reply = next_frame(&written);
    assert_eq!(reply.kind, FrameKind::Reply);
    assert_eq!(reply.id, 7, "the answer goes back under the call's own id");
    let (call, answer) = returned(&reply);
    assert_eq!(call, 7);
    let HostReturn::Ok(value) = answer else {
        panic!("an allowed request is answered with its response");
    };
    assert_eq!(value["status"], 200);
    assert_eq!(value["url"], "https://api.example.com/x");
}

#[test]
fn a_denial_hands_the_guest_the_reason() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), CONSENT_MANIFEST, b"not a real module");
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();
    let grants = install_gate(&shared, directory.path(), &plugin);
    let runtime = runtime();
    runtime.block_on(async {
        session.on_call(
            &shared,
            7,
            plugin.clone(),
            fetch_call("https://api.example.com/x"),
        );
    });
    wait_held(&shared, &plugin, "api.example.com", 1);

    assert_eq!(
        answer_about(&grants, &shared, &plugin, "api.example.com", false),
        1
    );
    let (_, answer) = returned(&next_frame(&written));
    let HostReturn::Denied { reason } = answer else {
        panic!("a denial is a refusal with a reason");
    };
    assert_eq!(
        reason,
        format!("you refused api.example.com for {plugin}"),
        "the guest is told what the person said"
    );
}

#[test]
fn a_second_request_for_the_same_host_joins_the_dialog_and_one_answer_frees_both() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), CONSENT_MANIFEST, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();
    let grants = install_gate(&shared, directory.path(), &plugin);
    let runtime = runtime();
    runtime.block_on(async {
        for id in [8, 9] {
            session.on_call(
                &shared,
                id,
                plugin.clone(),
                fetch_call("https://api.example.com/x"),
            );
        }
    });
    wait_held(&shared, &plugin, "api.example.com", 2);
    // One question, not two: whichever asked second found a dialog up.
    let Notice::Consent { host, .. } = notices
        .recv_timeout(Duration::from_secs(2))
        .expect("the person is asked once")
    else {
        panic!("an undeclared host is a question");
    };
    assert_eq!(host, "api.example.com");
    assert!(
        notices.recv_timeout(Duration::from_millis(200)).is_err(),
        "a request that joins a dialog asks nothing new"
    );

    assert_eq!(
        answer_about(&grants, &shared, &plugin, "api.example.com", true),
        2
    );
    let mut answered = Vec::new();
    for _ in 0..2 {
        let reply = next_frame(&written);
        let (call, answer) = returned(&reply);
        assert!(matches!(answer, HostReturn::Ok(_)), "{answer:?}");
        answered.push(call);
    }
    answered.sort_unstable();
    assert_eq!(answered, vec![8, 9]);
}

#[test]
fn a_request_for_another_host_while_a_dialog_is_up_is_refused_with_a_reason() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), CONSENT_MANIFEST, b"not a real module");
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();
    install_gate(&shared, directory.path(), &plugin);
    let runtime = runtime();
    runtime.block_on(async {
        session.on_call(
            &shared,
            10,
            plugin.clone(),
            fetch_call("https://api.example.com/x"),
        );
    });
    wait_held(&shared, &plugin, "api.example.com", 1);

    runtime.block_on(async {
        session.on_call(
            &shared,
            11,
            plugin.clone(),
            fetch_call("https://cdn.example.com/y"),
        );
    });
    let reply = next_frame(&written);
    let (call, answer) = returned(&reply);
    assert_eq!(call, 11, "the second request is answered at once");
    let HostReturn::Denied { reason } = answer else {
        panic!("only one dialog is open per plugin");
    };
    assert!(reason.contains("another site"), "{reason}");
    assert!(
        reason.contains("cdn.example.com"),
        "the plugin is told which host to ask about again: {reason}"
    );
    assert_eq!(
        waiting(&shared, &plugin, "cdn.example.com"),
        0,
        "the refused request is not held"
    );
    assert_eq!(waiting(&shared, &plugin, "api.example.com"), 1);
}

#[test]
fn turning_a_plugin_off_lets_go_the_requests_it_had_waiting() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), CONSENT_MANIFEST, b"not a real module");
    let (wake, _notices) = notice_channel();
    let mut bridge = bridge(directory.path(), wake);
    let shared = Arc::clone(&bridge.shared);
    let (_session_directory, mut session, written, _inbound) = session_stub();
    install_gate(&shared, directory.path(), &plugin);
    let runtime = runtime();
    runtime.block_on(async {
        session.on_call(
            &shared,
            12,
            plugin.clone(),
            fetch_call("https://api.example.com/x"),
        );
    });
    wait_held(&shared, &plugin, "api.example.com", 1);

    bridge.set_enabled(&plugin, false).expect("turning it off");
    let (call, answer) = returned(&next_frame(&written));
    assert_eq!(call, 12);
    let HostReturn::Denied { reason } = answer else {
        panic!("nothing will answer a question about a plugin that is off");
    };
    assert!(reason.contains("turned off"), "{reason}");
    assert_eq!(waiting(&shared, &plugin, "api.example.com"), 0);
}

/// A fetched answer too large for a frame is kept on disk for `http.read`,
/// for ten minutes. A plugin fetching large files in a loop would fill the
/// disk inside those minutes, so a plugin's unread answers are capped and the
/// oldest goes first; a recording and a file the person picked don't count.
#[test]
fn unread_fetched_bodies_are_capped_oldest_first() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), PAINTER_MANIFEST, b"not a real module");
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let body = |name: &str| {
        let path = directory.path().join(name);
        std::fs::write(&path, b"a large answer").expect("a body");
        path
    };
    let third = crate::bridge::shared::KEPT_BODIES_PLUGIN / 3 + 1;
    let recording = shared.keep_recording(&plugin, body("voice"), third, Some((1200, "ab".into())));
    let first = shared.keep_body(&plugin, body("one"), third);
    let second = shared.keep_body(&plugin, body("two"), third);
    assert!(shared.body_bytes(&plugin, first, u64::MAX).is_ok());
    // The fourth third puts the plugin over its share: the oldest unread
    // answer goes, its file with it; the recording stays.
    let latest = shared.keep_body(&plugin, body("three"), third);
    assert!(
        shared.body_bytes(&plugin, first, u64::MAX).is_err(),
        "the oldest unread answer is let go"
    );
    assert!(
        !directory.path().join("one").exists(),
        "its file goes with it"
    );
    assert!(shared.body_bytes(&plugin, second, u64::MAX).is_ok());
    assert!(shared.body_bytes(&plugin, latest, u64::MAX).is_ok());
    assert!(
        shared.body_bytes(&plugin, recording, u64::MAX).is_ok(),
        "a recording is the plugin's to keep"
    );
}

/// Bodies a gate before this one left behind go when the next gate opens;
/// anything else in the folder is left alone.
#[test]
fn a_new_gate_sweeps_the_bodies_of_the_last_one() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let scratch = crate::network::scratch_dir(directory.path());
    std::fs::create_dir_all(&scratch).expect("a scratch directory");
    std::fs::write(scratch.join("old.body"), b"stale").expect("a stale body");
    std::fs::write(scratch.join("notes.txt"), b"mine").expect("another file");
    crate::network::sweep_scratch(&scratch);
    assert!(!scratch.join("old.body").exists(), "a stale body goes");
    assert!(scratch.join("notes.txt").exists(), "other files stay");
    // A folder that isn't there yet is nothing to sweep.
    crate::network::sweep_scratch(&directory.path().join("missing"));
}
