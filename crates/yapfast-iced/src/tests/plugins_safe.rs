//! Safe mode and plugin settings in Settings' search, in the window: the
//! question after a run that didn't close properly, "Turn all plugins off"
//! and back on, and a plugin's setting found from the search box.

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
    crashed_folder_with(vec![safe_mode::Change {
        plugin: STORED.into(),
        name: "Crashy".into(),
        how: safe_mode::How::TurnedOn,
        at: 1,
    }])
}

/// [`crashed_folder`], with what that run changed: nothing names nobody.
fn crashed_folder_with(changed: Vec<safe_mode::Change>) -> tempfile::TempDir {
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
                r#"{{ "api": 2, "id": "{STORED}", "name": "Crashy", "version": "0.1.0",
                     "script": "plugin.js" }}"#
            ),
            module: std::fs::read(
                Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testing/plugins/echo.js"),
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
        changed,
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
    app.client.start_plugins();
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

/// With no plugin named, closing the question keeps the plugins, which are
/// running, and the next start doesn't ask again.
#[test]
fn closing_a_question_that_names_nobody_keeps_the_plugins() {
    let folder = crashed_folder_with(Vec::new());
    {
        let mut app = super::super::start(&folder, true);
        open_plugins(&mut app);
        assert!(shows(&app, TITLE));
        assert!(!present(&app, HELD), "nothing held off");
        let _ = app.update(crate::app::Message::Key(
            iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
            Default::default(),
        ));
        assert!(!present(&app, TITLE), "closed");
        assert_eq!(on(&app), vec![STORED.to_owned()], "still on");
    }
    let mut app = super::super::start(&folder, true);
    open_plugins(&mut app);
    assert!(!present(&app, TITLE), "not asked again");
    assert_eq!(on(&app), vec![STORED.to_owned()]);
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

/// "Turn all off" in the installed plugins' menu turns every plugin off and
/// remembers them; "Turn them back on" restores the set.
#[test]
fn all_plugins_off_and_back_on_from_the_installed_tab() {
    use crate::settings::{Event, PluginEvent, Section};

    let (mut app, _data) = preview();
    let source = folder_plugin();
    load(&mut app, source.path());
    app.shell.frame.height = 1400.0;
    crate::window_bar::fit_window(&mut app);
    let _ = app.update(crate::app::settings(Event::Open(Section::Plugins)));
    assert!(!present(&app, "Turn them back on"));
    let _ = app.update(crate::app::settings(Event::Plugin(PluginEvent::Dropdown(
        Some("list-more".into()),
    ))));
    interact(&mut app, |ui| {
        ui.click("Turn all off").expect("the menu's row");
    });
    assert!(on(&app).is_empty(), "every plugin off");
    assert!(shows(&app, "All plugins were turned off"));
    assert!(shows(&app, "Window Test was on."));
    interact(&mut app, |ui| {
        ui.click("Turn them back on").expect("the way back");
    });
    assert_eq!(on(&app), vec![PLUGIN.to_owned()], "restored");
    assert!(!present(&app, "All plugins were turned off"));
}

/// Settings' search finds a plugin's setting by its label or description,
/// under the plugin's name; a click opens its page there and marks it. A
/// plugin that is off is listed too, saying so.
#[test]
fn settings_search_finds_a_plugins_setting_and_opens_it() {
    use crate::settings::{Event, PluginEvent, Section};

    let (mut app, _data) = preview();
    let source = folder_plugin_with(
        r#""settings": [
            { "key": "h_volume", "type": "heading", "label": "Volume" },
            { "key": "notification_volume", "type": "slider", "label": "Notification volume",
              "description": "How loud a message notification plays.",
              "min": 0, "max": 100, "step": 1, "default": 100 },
            { "key": "quiet", "type": "bool", "label": "Quiet hours",
              "description": "Mutes the volume at night." }
        ],"#,
    );
    load(&mut app, source.path());
    app.shell.frame.height = 1400.0;
    crate::window_bar::fit_window(&mut app);
    let _ = app.update(crate::app::settings(Event::Open(Section::Account)));
    let _ = app.update(crate::app::settings(Event::Search("volume".into())));
    assert!(
        shows(&app, "Window Test"),
        "the plugin's name as the section"
    );
    assert!(shows(&app, "Notification volume"), "found by its label");
    assert!(shows(&app, "Quiet hours"), "and one by its description");
    let view = app.client.app.plugins_page();
    let found = crate::settings::found_settings(&view, "VOLUME notification");
    assert_eq!(found.len(), 1, "every word, any case");
    assert_eq!(found[0].key, "notification_volume");

    let mut opened = None;
    interact(&mut app, |ui| {
        ui.click("Notification volume").expect("the result");
    });
    if let Some(settings) = app.win.settings.get() {
        opened = Some((
            settings.section(),
            settings.plugins.open.clone(),
            settings.plugins.found.clone(),
        ));
    }
    assert_eq!(
        opened,
        Some((
            Section::Plugins,
            Some(PLUGIN.to_owned()),
            Some("notification_volume".to_owned())
        )),
        "its page, at the setting"
    );
    assert!(shows(&app, "Window Test"));
    // The open is a scroll to the setting, after the page's top.
    let task = app.update(crate::app::settings(Event::Plugin(
        PluginEvent::OpenSetting {
            id: PLUGIN.into(),
            key: "quiet".into(),
        },
    )));
    assert!(task.units() > 0, "it scrolls");

    // Off, it is still found, and says so.
    app.client
        .plugin_request(yapfast_core::plugins::page::Request::SetEnabled {
            plugin: PLUGIN.into(),
            enabled: false,
        });
    let _ = app.update(crate::app::settings(Event::Plugin(PluginEvent::Back)));
    let _ = app.update(crate::app::settings(Event::Search("quiet".into())));
    if let Some(settings) = app.win.settings.get() {
        settings.plugins.forget();
    }
    assert!(shows(&app, "Window Test \u{b7} off"), "muted, with a note");
    assert!(shows(&app, "Quiet hours"));
}
