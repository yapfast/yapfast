//! The stacked host line's own fixes.

use super::*;

/// A plugin that may reach one host, which it declares.
const FOLDER_FETCHER: &str = r#"{"api":1,"id":"dev.local.fetcher","name":"Fetcher","version":"0.1.0",
        "wasm":"plugin.wasm","permissions":{"capabilities":["network"],"network":["api.example.com"]}}"#;

/// Settings' Load folder turns the plugin on, and on means its manifest's
/// hosts are declared to the gate: its first request goes, rather than being
/// refused as coming from a plugin that isn't enabled.
#[test]
fn a_plugin_loaded_from_a_folder_may_reach_its_hosts_at_once() {
    let directory = tempfile::tempdir().expect("a data directory");
    let folder = plugin_folder(FOLDER_FETCHER, b"\0asm");
    let (wake, _notices) = notice_channel();
    let mut bridge = bridge(directory.path(), wake);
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
}
