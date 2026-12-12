//! Round 21 in the application: a plugin's tab strip and its column by the
//! rail are kept with its asks, and the rail's open folders are known.

use super::*;
use crate::plugins::bridge::more_calls::MoreCall;
use crate::plugins::prefs::{ColumnKind, Numbers, StripPlace};
use crate::plugins::slots::Slots;
use crate::plugins::ui::PluginName;
use yapfast_plugin_api::call::{
    ColumnItem, HostReturn, TabView, UiClearColumn, UiClearTabs, UiSetColumn, UiSetTabs,
};

fn with_plugin(id: &str) -> (Application, yapfast_plugin_api::PluginId) {
    let plugin = yapfast_plugin_api::PluginId::parse(id).expect("an id");
    let mut app = connected();
    app.state.plugin_slots = Some(Box::new(Slots::new(vec![PluginName {
        id: plugin.to_string(),
        name: "Strip".into(),
    }])));
    (app, plugin)
}

/// `ui.set_tabs` keeps the strip with the plugin's asks, read as the window
/// reads it (its defaults filled, its colour read); setting it again
/// replaces it, and `ui.clear_tabs` takes it away. Each change tells the
/// window.
#[test]
fn a_strip_is_kept_replaced_and_cleared() {
    let (mut app, plugin) = with_plugin("com.example.strip");
    let (effects, answer) = app.plugins_more_call(
        &plugin,
        MoreCall::UiSetTabs(UiSetTabs {
            tabs: vec![
                TabView {
                    id: "t1".into(),
                    label: " general ".into(),
                    room: Some("discord:1:2".into()),
                    active: true,
                    ..Default::default()
                },
                TabView {
                    id: "t2".into(),
                    label: "Ann".into(),
                    compact: true,
                    closable: Some(false),
                    colour: Some("#ff8800".into()),
                    ..Default::default()
                },
            ],
            bookmarks: vec![TabView {
                id: "b1".into(),
                label: "rules".into(),
                ..Default::default()
            }],
            position: Some("bottom".into()),
            numbers: Some("right".into()),
            add_button: Some(true),
            ..Default::default()
        }),
    );
    assert!(matches!(answer, HostReturn::Ok(_)), "{answer:?}");
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::Plugin(super::plugins::Effect::Interface))),
        "the window is told"
    );
    let slots = app.state.plugin_slots.as_deref().unwrap();
    let (owner, strip) = slots.tabs().expect("a strip");
    assert_eq!(owner.id, plugin.to_string());
    assert_eq!(strip.tabs.len(), 2);
    assert_eq!(strip.tabs[0].label, "general", "trimmed");
    assert!(strip.tabs[0].closable, "closable unless said");
    assert!(strip.tabs[0].active);
    assert!(!strip.tabs[1].closable);
    assert_eq!(strip.tabs[1].colour, Some(0xff8800));
    assert_eq!(strip.bookmarks.len(), 1);
    assert_eq!(strip.place, StripPlace::Bottom);
    assert_eq!(strip.numbers, Numbers::Right);
    assert!(strip.add_button && strip.close_buttons && strip.opens_rooms);
    assert_eq!(strip.width_percent, 100);
    assert_eq!(strip.tab("b1").map(|tab| tab.label.as_str()), Some("rules"));
    // The same strip again changes nothing the window need redraw.
    let (effects, _) = app.plugins_more_call(
        &plugin,
        MoreCall::UiSetTabs(UiSetTabs {
            tabs: vec![
                TabView {
                    id: "t1".into(),
                    label: "general".into(),
                    room: Some("discord:1:2".into()),
                    active: true,
                    ..Default::default()
                },
                TabView {
                    id: "t2".into(),
                    label: "Ann".into(),
                    compact: true,
                    closable: Some(false),
                    colour: Some("#ff8800".into()),
                    ..Default::default()
                },
            ],
            bookmarks: vec![TabView {
                id: "b1".into(),
                label: "rules".into(),
                ..Default::default()
            }],
            position: Some("bottom".into()),
            numbers: Some("right".into()),
            add_button: Some(true),
            ..Default::default()
        }),
    );
    assert_eq!(effects.len(), 0, "the same strip again is nothing");
    let (effects, answer) = app.plugins_more_call(&plugin, MoreCall::UiClearTabs(UiClearTabs {}));
    assert!(matches!(answer, HostReturn::Ok(_)));
    assert!(!effects.is_empty());
    assert!(app.state.plugin_slots.as_deref().unwrap().tabs().is_none());
    // Cleared again: nothing to tell.
    let (effects, _) = app.plugins_more_call(&plugin, MoreCall::UiClearTabs(UiClearTabs {}));
    assert!(effects.is_empty());
}

/// `ui.set_column` keeps the column the same way, its servers' ids bare,
/// and says which folders it lists; a column with nothing in it doesn't
/// show unless kept open.
#[test]
fn a_column_is_kept_and_lists_its_folders() {
    let (mut app, plugin) = with_plugin("com.example.folders");
    let (_, answer) = app.plugins_more_call(
        &plugin,
        MoreCall::UiSetColumn(UiSetColumn {
            items: vec![
                ColumnItem {
                    kind: "folder".into(),
                    id: Some("discord-folder:7".into()),
                    ..Default::default()
                },
                ColumnItem {
                    kind: "divider".into(),
                    ..Default::default()
                },
                ColumnItem {
                    kind: "server".into(),
                    id: Some("discord:42".into()),
                    ..Default::default()
                },
                ColumnItem {
                    kind: "item".into(),
                    id: Some("all".into()),
                    label: Some(" Mark all read ".into()),
                    badge: Some("3".into()),
                    ..Default::default()
                },
            ],
            folder_faces: Some(false),
            ..Default::default()
        }),
    );
    assert!(matches!(answer, HostReturn::Ok(_)), "{answer:?}");
    let slots = app.state.plugin_slots.as_deref().unwrap();
    let (_, column) = slots.column().expect("a column");
    assert!(column.shows());
    assert!(!column.folder_faces);
    assert_eq!(column.folders().collect::<Vec<_>>(), ["discord-folder:7"]);
    assert_eq!(column.entries[2].kind, ColumnKind::Server);
    assert_eq!(column.entries[2].id, "42", "bare, as servers.list names it");
    assert_eq!(column.entries[3].label, "Mark all read");
    assert_eq!(column.entries[3].badge, "3");
    let (_, answer) = app.plugins_more_call(
        &plugin,
        MoreCall::UiSetColumn(UiSetColumn {
            items: Vec::new(),
            ..Default::default()
        }),
    );
    assert!(matches!(answer, HostReturn::Ok(_)));
    let slots = app.state.plugin_slots.as_deref().unwrap();
    assert!(
        slots.column().is_some_and(|(_, column)| !column.shows()),
        "kept, but not shown"
    );
    let (_, answer) = app.plugins_more_call(
        &plugin,
        MoreCall::UiSetColumn(UiSetColumn {
            items: Vec::new(),
            keep_open: Some(true),
            ..Default::default()
        }),
    );
    assert!(matches!(answer, HostReturn::Ok(_)));
    assert!(
        app.state
            .plugin_slots
            .as_deref()
            .unwrap()
            .column()
            .is_some_and(|(_, column)| column.shows())
    );
    let (_, answer) = app.plugins_more_call(&plugin, MoreCall::UiClearColumn(UiClearColumn {}));
    assert!(matches!(answer, HostReturn::Ok(_)));
    assert!(
        app.state
            .plugin_slots
            .as_deref()
            .unwrap()
            .column()
            .is_none()
    );
}

/// `ui.open_folder` is kept as an act for the window to take once, for a
/// folder the rail has; one it hasn't is refused.
#[test]
fn open_folder_is_kept_for_the_window_and_checked() {
    use yapfast_plugin_api::call::UiOpenFolder;
    let (mut app, plugin) = with_plugin("com.example.folders");
    let (_, answer) = app.plugins_more_call(
        &plugin,
        MoreCall::UiOpenFolder(UiOpenFolder {
            folder: "discord-folder:404".into(),
            open: true,
        }),
    );
    assert!(matches!(answer, HostReturn::Error { .. }), "{answer:?}");
    let folder = chat::ServerFolder {
        id: "discord-folder:7".into(),
        name: None,
        color: None,
    };
    let mut servers = owned(&app.state.servers);
    servers[0].folder = Some(folder);
    app.apply(Event::Rooms(RoomIndex {
        rooms: owned(&app.state.rooms),
        servers,
    }));
    let (effects, answer) = app.plugins_more_call(
        &plugin,
        MoreCall::UiOpenFolder(UiOpenFolder {
            folder: "discord-folder:7".into(),
            open: true,
        }),
    );
    assert!(matches!(answer, HostReturn::Ok(_)), "{answer:?}");
    assert!(!effects.is_empty(), "the window is told");
    let slots = app.state.plugin_slots.as_deref_mut().unwrap();
    assert_eq!(
        slots.take_folder_acts(),
        vec![("discord-folder:7".to_owned(), true)]
    );
    assert!(slots.take_folder_acts().is_empty(), "taken once");
}

/// The window reports the rail's open folders (`Action::OpenFolders`): the
/// state keeps them, the lists are published again so plugins read a
/// folder's `open` from `servers.folders`, and the same set again changes
/// nothing.
#[test]
fn open_folders_are_known_and_read_from_servers_folders() {
    let mut app = connected();
    let folder = chat::ServerFolder {
        id: "discord-folder:7".into(),
        name: Some("Work".into()),
        color: None,
    };
    let mut servers = owned(&app.state.servers);
    servers[0].folder = Some(folder.clone());
    servers[0].discord = true;
    servers[0].id = "discord:100".into();
    servers.push(ChatServer {
        id: "discord:200".into(),
        name: "Work".into(),
        channels: vec![],
        folder: Some(folder),
        ..servers[0].clone()
    });
    app.apply(Event::Rooms(RoomIndex {
        rooms: owned(&app.state.rooms),
        servers,
    }));
    let entries = app.plugin_rail_entries();
    let work = entries
        .iter()
        .find_map(|entry| entry.folder.as_ref())
        .expect("the folder");
    assert_eq!(work.open, Some(false));
    let before = app.state.list_changes;
    app.dispatch(Action::OpenFolders(vec!["discord-folder:7".into()]));
    assert!(app.state.open_folders.contains("discord-folder:7"));
    assert!(
        app.state.list_changes > before,
        "the lists are published again"
    );
    let entries = app.plugin_rail_entries();
    let work = entries
        .iter()
        .find_map(|entry| entry.folder.as_ref())
        .expect("the folder");
    assert_eq!(work.open, Some(true));
    assert_eq!(work.id.as_deref(), Some("discord-folder:7"), "{entries:?}");
    let same = app.state.list_changes;
    app.dispatch(Action::OpenFolders(vec!["discord-folder:7".into()]));
    assert_eq!(
        app.state.list_changes, same,
        "the same set again is nothing"
    );
    app.dispatch(Action::OpenFolders(Vec::new()));
    assert!(app.state.open_folders.is_empty());
}
