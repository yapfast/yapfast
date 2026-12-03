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

/// A plugin with one switch, on unless the person turns it off.
const SWITCHED: &str = r#"{"api":1,"id":"com.example.switched","name":"Switched","version":"1.0.0",
        "wasm":"plugin.wasm",
        "settings":[{"key":"bar","type":"bool","label":"Bar","default":true}]}"#;

/// The file is written half a second after a save; an edit in that time reads
/// what was saved, not the file: a switch flipped twice comes back on, and the
/// plugin, the page and the menus all read the newest value at once.
#[test]
fn an_edit_within_the_save_delay_reads_the_edit_before_it() {
    use crate::settings::{Edit, Input};
    let directory = tempfile::tempdir().expect("a data directory");
    let plugin = installed(directory.path(), SWITCHED, b"\0asm");
    let (wake, _notices) = notice_channel();
    let bridge = bridge(directory.path(), wake);
    let store = crate::settings::Store::new(directory.path().join("plugins"));
    let bar =
        |bridge: &Bridge| bridge.form(&plugin).expect("a form").values.to_json()["bar"].clone();

    let mut form = bridge.form(&plugin).expect("a form");
    let off = form.edit(Edit::Set {
        key: "bar".into(),
        value: Input::Bool(false),
    });
    assert_eq!(off, vec!["bar".to_owned()]);
    store.save(plugin.as_str(), &form.values);
    assert_eq!(
        bar(&bridge),
        serde_json::json!(false),
        "read at once, before the file is written"
    );

    // Back on, well inside the delay: a change, not "nothing changed".
    let mut form = bridge.form(&plugin).expect("a form");
    let on = form.edit(Edit::Set {
        key: "bar".into(),
        value: Input::Bool(true),
    });
    assert_eq!(on, vec!["bar".to_owned()], "turning it back on is a change");
    store.save(plugin.as_str(), &form.values);
    assert_eq!(bar(&bridge), serde_json::json!(true));

    store.flush();
    let path = crate::settings::path(&directory.path().join("plugins"), plugin.as_str());
    assert!(
        crate::settings::pending(&path).is_none(),
        "written, so the file speaks again"
    );
    let written: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).expect("the file")).expect("JSON");
    assert_eq!(
        written["bar"],
        serde_json::json!(true),
        "the last edit is the one on disk"
    );
}

/// Asked again (a setting changed, `ui.redecorate`), a plugin that now draws
/// nothing on a row takes back what it drew there: the empty answer reaches
/// the interface, and the row's decoration goes.
#[test]
fn a_decoration_the_plugin_takes_back_leaves_the_row() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    // A plugin that may hide rows (`messages.filter`).
    let plugin = installed(directory.path(), FILTER_MANIFEST, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, _written, _inbound) = session_stub();
    let said = || crate::bridge::session_decorate::Said {
        blur_label: String::new(),
        annotation: None,
        marks: None,
        author: None,
        pictures: None,
        tooltips: None,
        emoji: None,
        replace: None,
        reactions: None,
        hide_links: None,
        sticker_links: None,
    };
    let hidden = slots::Hidden {
        row: true,
        ..slots::Hidden::default()
    };
    session.on_decorated(&shared, &plugin, "message-1", None, hidden, said());
    session.on_decorated(
        &shared,
        &plugin,
        "message-1",
        None,
        slots::Hidden::default(),
        said(),
    );
    session.paint(&shared, Instant::now());
    let outputs: Vec<slots::Output> = std::iter::from_fn(|| notices.try_recv().ok())
        .filter_map(|notice| match notice {
            Notice::Slot(output @ slots::Output::Decorate { .. }) => Some(output),
            _ => None,
        })
        .collect();
    assert_eq!(
        outputs.len(),
        2,
        "the hide, then the empty answer: {outputs:?}"
    );

    // As the interface applies them: hidden, then shown again.
    let mut drawn = slots::Slots::new(vec![crate::ui::PluginName {
        id: plugin.to_string(),
        name: "Filter".into(),
    }]);
    let mut applied = outputs.into_iter();
    drawn.apply(applied.next().expect("the hide"));
    assert!(drawn.hidden("message-1").row, "hidden at first");
    drawn.apply(applied.next().expect("the empty answer"));
    assert!(
        drawn.hidden("message-1").none(),
        "shown again once taken back"
    );
    assert_eq!(drawn.all_decorations().count(), 0);

    // A row it never drew on stays quiet when it answers nothing.
    session.on_decorated(
        &shared,
        &plugin,
        "message-2",
        None,
        slots::Hidden::default(),
        said(),
    );
    assert!(
        notices.try_recv().is_err(),
        "nothing to take back, nothing announced"
    );
}
