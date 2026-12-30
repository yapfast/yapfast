use super::http::Answered200;
use super::http::Anywhere;
use super::*;

/// A folder a plugin's author has open: its manifest, and a module the
/// manifest names. `module` is the file's bytes, so a test can change it.
fn plugin_folder(manifest: &str, module: &[u8]) -> tempfile::TempDir {
    let folder = tempfile::tempdir().expect("a folder");
    std::fs::write(folder.path().join("yapfast-plugin.json"), manifest).expect("a manifest");
    std::fs::write(folder.path().join("plugin.js"), module).expect("a module");
    folder
}

#[test]
fn a_fifth_fetch_does_not_cancel_an_earlier_result() {
    let directory = tempfile::tempdir().unwrap();
    let (wake, _notices) = notice_channel();
    let mut bridge = bridge(directory.path(), wake);
    let (done, results) = std::sync::mpsc::channel();
    let mut starts = Vec::new();
    for id in 0..5 {
        let (start, wait) = tokio::sync::oneshot::channel();
        starts.push(start);
        let done = done.clone();
        let task = bridge
            .tasks()
            .spawn(Box::pin(async move {
                wait.await.unwrap();
                done.send(id).unwrap();
            }))
            .unwrap();
        bridge.keep_fetch(task);
    }
    for (id, start) in starts.into_iter().enumerate() {
        start.send(()).unwrap();
        assert_eq!(results.recv_timeout(Duration::from_secs(2)).unwrap(), id);
    }
}

#[test]
fn a_folder_installs_once_and_reloads_when_its_module_changes() {
    let directory = tempfile::tempdir().expect("a data directory");
    let folder = plugin_folder(
        r#"{"api":2,"id":"dev.local.base","name":"Base","version":"0.1.0","script":"custom.js"}"#,
        b"yapfast.register({}) // first",
    );
    std::fs::rename(
        folder.path().join("plugin.js"),
        folder.path().join("custom.js"),
    )
    .unwrap();
    let (wake, _notices) = notice_channel();
    let mut bridge = bridge(directory.path(), wake);
    let mut requests = capture_requests(&mut bridge);
    let plugin = bridge.load_folder(folder.path()).expect("a plugin");
    assert_eq!(plugin.as_str(), "dev.local.base");
    assert!(
        bridge
            .statuses()
            .iter()
            .any(|(id, status)| id == &plugin && *status == PluginStatus::Enabled)
    );
    assert_eq!(bridge.load_folder(folder.path()).expect("a reload"), plugin);
    assert_eq!(bridge.listed().len(), 1);
    drop(bridge);

    // The session the developer's run would have: the plugin is up, and its
    // folder is watched.
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (mut session, written, _inbound) = session_stub();
    session.active.insert(plugin.clone());
    while let Ok(request) = requests.try_recv() {
        if let Request::Watch { plugin, folder } = request {
            session.watch(&shared, plugin, folder);
        }
    }
    assert!(
        written.try_recv().is_err(),
        "watching a folder writes nothing"
    );

    // A build can replace the manifest before emitting its renamed bundle.
    let manifest = folder.path().join("yapfast-plugin.json");
    let text = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(manifest, text.replace("custom.js", "renamed.js")).unwrap();
    session.poll_dev(&shared, &plugin, folder.path(), Instant::now());
    assert!(
        written.try_recv().is_err(),
        "keep the old instance mid-build"
    );
    std::fs::write(
        folder.path().join("renamed.js"),
        b"yapfast.register({}) // second, longer",
    )
    .expect("a save");
    let watch = session.dev.get_mut(&plugin).expect("a folder watch");
    assert_eq!(watch.folder, folder.path());
    watch.due = Instant::now() - Duration::from_millis(1);
    session.on_tick(&shared);

    // The running instance says goodbye, and the replacement carries the new
    // module.
    let stop = next_frame(&written);
    assert_eq!(
        message(&stop),
        ToHelper::Deactivate {
            plugin: plugin.clone()
        }
    );
    session.on_frame(
        &shared,
        Frame::new(
            FrameKind::Report,
            stop.id,
            serde_json::to_vec(&FromHelper::Deactivated {
                plugin: plugin.clone(),
                state: Some(r#"{"seen":1}"#.to_owned()),
            })
            .expect("it serializes"),
        ),
    );
    let start = next_frame(&written);
    let ToHelper::Activate {
        plugin: started,
        load: Some(load),
    } = message(&start)
    else {
        panic!("the reloaded plugin is activated with its module");
    };
    assert_eq!(started, plugin);
    assert_eq!(load.state.as_deref(), Some(r#"{"seen":1}"#));
    let installed = shared
        .registry()
        .entry(&plugin)
        .and_then(|entry| entry.module.clone())
        .expect("a module");
    assert_eq!(
        load.script, installed.path,
        "what runs is the file the folder holds now"
    );
}

/// Capture commands without starting a helper that can suspend the plugin
/// before the test inspects the bridge or its network permissions.
fn capture_requests(bridge: &mut Bridge) -> tokio::sync::mpsc::UnboundedReceiver<Request> {
    let (commands, requests) = tokio::sync::mpsc::unbounded_channel();
    bridge.supervisor = Some(Supervisor {
        commands,
        shared: Arc::clone(&bridge.shared),
        task: bridge.tasks().spawn(Box::pin(async {})).unwrap(),
    });
    requests
}

/// A plugin that may reach one host, which it declares.
const FOLDER_FETCHER: &str = r#"{"api":2,"id":"dev.local.fetcher","name":"Fetcher","version":"0.1.0",
        "script":"plugin.js","permissions":{"capabilities":["network"],"network":["api.example.com"]}}"#;

/// Settings' Load folder turns the plugin on, and on means its manifest's
/// hosts are declared to the gate: its first request goes, rather than being
/// refused as coming from a plugin that isn't enabled.
#[test]
fn a_plugin_loaded_from_a_folder_may_reach_its_hosts_at_once() {
    let directory = tempfile::tempdir().expect("a data directory");
    let folder = plugin_folder(FOLDER_FETCHER, b"yapfast.register({}) //");
    let (wake, _notices) = notice_channel();
    let mut bridge = bridge(directory.path(), wake);
    let _requests = capture_requests(&mut bridge);
    // As the application does when the plugin system opens, before any folder
    // is loaded.
    let grants =
        Arc::new(Grants::load(directory.path().join("grants.json")).expect("a grants file"));
    let gate = Arc::new(
        NetworkGate::new(
            grants,
            Arc::new(Answered200),
            directory.path().join("plugins-http"),
        )
        .with_resolver(Arc::new(Anywhere)),
    );
    bridge.install_network(Arc::clone(&gate));

    let plugin = bridge.load_folder(folder.path()).expect("a plugin");

    let outcome = runtime().block_on(gate.fetch(
        &plugin,
        HttpRequest::get("https://api.example.com/x"),
        1 << 20,
    ));
    match outcome {
        Ok(crate::network::Outcome::Done(answer)) => assert_eq!(answer.response.status, 200),
        other => panic!("the folder plugin's request didn't go: {other:?}"),
    }

    // Replacing an unreviewed local file switches it off and removes the
    // declaration before a request can use the new package's permissions.
    let replacement = crate::installing::from_folder(folder.path()).unwrap();
    bridge.install(&replacement.into_package()).unwrap();
    assert!(
        runtime()
            .block_on(gate.fetch(
                &plugin,
                HttpRequest::get("https://api.example.com/x"),
                1 << 20,
            ))
            .is_err()
    );
}

/// The two samples' manifests are ones this build reads whole: every change
/// the Extras sample makes to the interface applies, and both name only what
/// they use.
#[test]
fn the_samples_manifests_read_and_their_interface_changes_all_apply() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins");
    for sample in ["extras", "socket-echo"] {
        let text = std::fs::read_to_string(root.join(sample).join("yapfast-plugin.json"))
            .expect("the sample's manifest");
        PluginManifest::parse(&text).unwrap_or_else(|error| panic!("{sample}: {error}"));
        let manifest =
            crate::Manifest::parse(&text).unwrap_or_else(|error| panic!("{sample}: {error}"));
        let checked = crate::ui::check(&manifest);
        assert!(
            checked.refused.is_empty(),
            "{sample}: {:?}",
            checked.refused
        );
    }
    let extras = PluginManifest::parse(
        &std::fs::read_to_string(root.join("extras/yapfast-plugin.json")).unwrap(),
    )
    .unwrap();
    for capability in [
        Capability::LinksOffer,
        Capability::SwitcherRank,
        Capability::WindowTitle,
        Capability::AppTiming,
        Capability::RelationshipsRead,
        Capability::ImagesWeb,
    ] {
        assert!(extras.permissions.allows(capability), "{capability}");
    }
}

#[test]
fn a_picked_replacement_cannot_inherit_execution_or_lose_the_users_data() {
    let directory = tempfile::tempdir().unwrap();
    let folder = plugin_folder(FOLDER_FETCHER, b"yapfast.register({})");
    let (wake, _notices) = notice_channel();
    let mut bridge = bridge(directory.path(), wake);
    let _requests = capture_requests(&mut bridge);
    let plugin = bridge.load_folder(folder.path()).unwrap();
    assert!(bridge.enabled());
    bridge
        .shared
        .store()
        .storage_set(&plugin, "note", serde_json::json!("kept"), 1024)
        .unwrap();
    let more = FOLDER_FETCHER.replace("[\"network\"]", "[\"network\",\"messages.read\"]");
    std::fs::write(folder.path().join("yapfast-plugin.json"), more).unwrap();
    let fetched = crate::installing::from_folder(folder.path()).unwrap();
    bridge.install(&fetched.into_package()).unwrap();
    assert!(!bridge.enabled());
    assert_eq!(
        bridge.shared.store().storage_get(&plugin, "note"),
        Some(serde_json::json!("kept"))
    );
}
