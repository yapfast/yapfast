//! Safe mode in the window: the question after a run that didn't close
//! properly, and "Turn all plugins off" and back on.

use super::*;
use yapfast_core::plugins::safe_mode::{self, Record};
use yapfast_core::plugins::store::{Package, Store};

const STORED: &str = "local.crashy";

/// What the question's dialog says after `crashed_folder`'s run: its title,
/// the plugin the evidence names, and that plugins stay off until answered.
const TITLE: &str = "Yapfast didn't close properly";
const ASKED: &str = "The last plugin you turned on was Crashy.";
const HELD: &str = "Plugins stay off until you choose.";

/// A data folder with one plugin installed and on, named Crashy, and a
/// record a run that died left: Crashy turned on in it.
fn crashed_folder() -> tempfile::TempDir {
    let folder = tempfile::tempdir_in(local()).expect("test folder");
    let mut store = Store::open(folder.path()).expect("a store");
    let plugin = yapfast_plugin_api::PluginId::parse(STORED).expect("an id");
    store
        .install(&Package {
            id: plugin.clone(),
            source: String::new(),
            path: String::new(),
            reference: String::new(),
            rev: "0".repeat(40),
            manifest: format!(
                r#"{{ "api": 1, "id": "{STORED}", "name": "Crashy", "version": "0.1.0",
                     "wasm": "plugin.wasm" }}"#
            ),
            module: std::fs::read(
                Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testing/plugins/echo.wasm"),
            )
            .expect("a module"),
            icon: None,
            assets: Vec::new(),
        })
        .expect("installed");
    store.set_enabled(&plugin, true).expect("on");
    let sessions = store.root().join(safe_mode::SESSIONS);
    std::fs::create_dir_all(&sessions).expect("sessions");
    let record = Record {
        on: [(STORED.to_owned(), "Crashy".to_owned())].into(),
        changed: vec![safe_mode::Change {
            plugin: STORED.into(),
            name: "Crashy".into(),
            how: safe_mode::How::TurnedOn,
            at: 1,
        }],
        ..Record::default()
    };
    std::fs::write(
        sessions.join("4242-1.json"),
        serde_json::to_vec(&record).expect("JSON"),
    )
    .expect("a dead run's record");
    folder
}

fn open_plugins(app: &mut App) {
    let handle = app.client.runtime().handle();
    let _entered = handle.enter();
    app.client.open_plugins();
    let _ = app.sync();
}

fn on(app: &App) -> Vec<String> {
    app.client
        .state()
        .plugins
        .as_ref()
        .map(|plugins| plugins.on_named().into_keys().collect())
        .unwrap_or_default()
}

/// The start after a run that died with a plugin turned on asks about it in
/// a dialog over the dimmed window, names the plugin, holds it off meanwhile,
/// and goes once answered.
#[test]
fn the_question_after_a_crash_names_the_plugin_and_answers() {
    let folder = crashed_folder();
    let mut app = super::super::start(&folder, true);
    open_plugins(&mut app);
    assert!(shows(&app, TITLE), "asked, in a dialog");
    assert!(shows(&app, ASKED), "naming the plugin");
    assert!(shows(&app, HELD));
    assert!(shows(&app, "Turn Crashy off"));
    assert!(shows(&app, "Turn all plugins off"));
    assert!(shows(&app, "Keep them"));
    assert!(
        !present(&app, "--no-plugins"),
        "no strip of notes over the chat"
    );
    assert!(on(&app).is_empty(), "held off until answered");

    interact(&mut app, |ui| {
        ui.click("Keep them").expect("Keep them");
    });
    assert!(!present(&app, TITLE), "answered");
    assert_eq!(on(&app), vec![STORED.to_owned()], "kept on");
}

/// Closing the question with Escape, or its X, answers nothing: it is gone
/// for this run, the plugin stays off, and the next start asks again.
#[test]
fn closing_the_question_keeps_the_plugins_off_and_asks_next_start() {
    let folder = crashed_folder();
    {
        let mut app = super::super::start(&folder, true);
        open_plugins(&mut app);
        assert!(shows(&app, TITLE));
        let _ = app.update(crate::app::Message::Key(
            iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
            Default::default(),
        ));
        assert!(!present(&app, TITLE), "closed");
        assert!(on(&app).is_empty(), "still off");
        assert!(app.client.state().plugin_crash.is_some(), "not answered");
    }
    let mut app = super::super::start(&folder, true);
    open_plugins(&mut app);
    assert!(shows(&app, TITLE), "asked again at the next start");
    assert!(on(&app).is_empty(), "off until answered");
}

/// Turn X off keeps it off, and the question doesn't come back.
#[test]
fn turning_the_named_plugin_off_answers_for_good() {
    let folder = crashed_folder();
    let mut app = super::super::start(&folder, true);
    open_plugins(&mut app);
    interact(&mut app, |ui| {
        ui.click("Turn Crashy off").expect("Turn Crashy off");
    });
    assert!(!present(&app, TITLE));
    assert!(on(&app).is_empty());
    assert_eq!(
        Store::open(folder.path()).expect("store").safe_mode(),
        safe_mode::Kept::default(),
        "nothing left to ask"
    );
}

/// "Turn all plugins off" on the Installed tab turns every plugin off and
/// remembers them; "Turn them back on" restores the set.
#[test]
fn all_plugins_off_and_back_on_from_the_installed_tab() {
    use crate::settings::{Event, Section};

    let (mut app, _data) = preview();
    let source = folder_plugin();
    load(&mut app, source.path());
    app.shell.frame.height = 1400.0;
    crate::window_bar::fit_window(&mut app);
    let _ = app.update(crate::app::settings(Event::Open(Section::Plugins)));
    assert!(shows(&app, "Something not working right?"));
    interact(&mut app, |ui| {
        ui.click("Turn all plugins off").expect("the button");
    });
    assert!(on(&app).is_empty(), "every plugin off");
    assert!(shows(&app, "All plugins were turned off"));
    assert!(shows(
        &app,
        "Window Test was on. Turning them back on restores exactly that set."
    ));
    interact(&mut app, |ui| {
        ui.click("Turn them back on").expect("the way back");
    });
    assert_eq!(on(&app), vec![PLUGIN.to_owned()], "restored");
    assert!(shows(&app, "Something not working right?"));
}
