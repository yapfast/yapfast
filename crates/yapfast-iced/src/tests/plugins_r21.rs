//! Round 21 in the window: a plugin's tab strip over the conversation and
//! its column beside the rail.

use std::sync::Arc;

use super::*;
use yapfast_core::plugins::prefs::{
    ColumnEntry, ColumnKind, Pref, SideColumn, StripPlace, Tab, TabStrip,
};
use yapfast_core::plugins::slots::Output;

/// Sets the folder plugin's ask, as the runtime would, and syncs.
fn ask(app: &mut App, pref: Pref) {
    let slots = app
        .client
        .app
        .state
        .plugin_slots
        .as_mut()
        .expect("the plugin's slots");
    assert!(slots.apply(Output::Pref {
        plugin: PLUGIN.into(),
        pref,
    }));
    app.lists_shown = None;
    let _ = app.sync();
}

fn tab(id: &str, label: &str, room: Option<&str>) -> Tab {
    Tab {
        id: id.into(),
        label: label.into(),
        room: room.map(str::to_owned),
        closable: true,
        ..Tab::default()
    }
}

/// A plugin's strip draws its tabs over the conversation, by their labels,
/// with the plus button; a click on a tab opens its room and reaches the
/// plugin; the strip under the composer draws there too; cleared, it goes.
#[test]
fn a_plugins_tab_strip_draws_and_a_tab_opens_its_room() {
    let (mut app, _data) = preview();
    let source = folder_plugin();
    load(&mut app, source.path());
    let rooms: Vec<String> = app
        .client
        .state()
        .rooms
        .iter()
        .filter(|room| !room.direct && !room.voice)
        .map(|room| room.id.clone())
        .collect();
    assert!(rooms.len() >= 2, "{rooms:?}");
    let open = app.client.state().selected.clone().expect("a room open");
    let other = rooms
        .iter()
        .find(|room| **room != open)
        .expect("another room")
        .clone();
    assert!(!crate::plugin_tabs::shown(&app, StripPlace::Top));
    let strip = TabStrip {
        tabs: vec![
            Tab {
                active: true,
                ..tab("t1", "Tabby One", Some(&open))
            },
            tab("t2", "Tabby Two", Some(&other)),
            Tab {
                compact: true,
                ..tab("t3", "Tabby Three", None)
            },
        ],
        bookmarks: vec![tab("b1", "Marked Four", Some(&other))],
        add_button: true,
        close_buttons: true,
        opens_rooms: true,
        width_percent: 100,
        ..TabStrip::default()
    };
    ask(&mut app, Pref::Tabs(Some(strip.clone())));
    assert!(crate::plugin_tabs::shown(&app, StripPlace::Top));
    assert!(!crate::plugin_tabs::shown(&app, StripPlace::Bottom));
    assert!(
        crate::plugin_tabs::height(&app, StripPlace::Top) > crate::plugin_tabs::HEIGHT,
        "the bookmarks row adds to it"
    );
    assert!(shows(&app, "Tabby One"));
    assert!(shows(&app, "Tabby Two"));
    assert!(
        !shows(&app, "Tabby Three"),
        "a compact tab is its face alone"
    );
    assert!(shows(&app, "Marked Four"));
    // A tab is as wide as its icon and name, not a fixed slot; a compact
    // one is its icon alone.
    let widths = crate::plugin_tabs::widths(&app);
    let most = crate::plugin_tabs::most(&app);
    assert_eq!(widths.len(), 3);
    assert!(widths[0] < most - 40.0, "{widths:?} within {most}");
    assert!(widths[2] < widths[0] - 30.0, "{widths:?}");
    // A long name stops at the most.
    ask(
        &mut app,
        Pref::Tabs(Some(TabStrip {
            tabs: vec![tab(
                "t1",
                "A channel name that is far too long to fit in one tab",
                Some(&open),
            )],
            ..strip.clone()
        })),
    );
    assert_eq!(crate::plugin_tabs::widths(&app), vec![most]);
    ask(&mut app, Pref::Tabs(Some(strip.clone())));
    // A click on the second tab opens its room at once.
    let _ = crate::plugin_tabs::update(
        &mut app,
        crate::plugin_tabs::Event::Select("t2".into(), false),
    );
    assert_eq!(app.client.state().selected.as_deref(), Some(other.as_str()));
    // The plugin's say over what opens: with `opens_rooms` off, nothing.
    let _ = crate::plugin_tabs::update(
        &mut app,
        crate::plugin_tabs::Event::Select("t1".into(), false),
    );
    assert_eq!(app.client.state().selected.as_deref(), Some(open.as_str()));
    ask(
        &mut app,
        Pref::Tabs(Some(TabStrip {
            opens_rooms: false,
            ..strip.clone()
        })),
    );
    let _ = crate::plugin_tabs::update(
        &mut app,
        crate::plugin_tabs::Event::Select("t2".into(), false),
    );
    assert_eq!(app.client.state().selected.as_deref(), Some(open.as_str()));
    // Under the composer instead.
    ask(
        &mut app,
        Pref::Tabs(Some(TabStrip {
            place: StripPlace::Bottom,
            ..strip
        })),
    );
    assert!(!crate::plugin_tabs::shown(&app, StripPlace::Top));
    assert!(crate::plugin_tabs::shown(&app, StripPlace::Bottom));
    assert!(shows(&app, "Tabby One"));
    // A drag from the first slot past the second lands at index 1.
    let first = crate::plugin_tabs::widths(&app)[0];
    let _ = crate::plugin_tabs::update(
        &mut app,
        crate::plugin_tabs::Event::Drag(
            "t1".into(),
            0,
            first,
            iced::Point::new(100.0, 20.0),
            iced::Point::new(20.0, 10.0),
        ),
    );
    let _ = crate::plugin_tabs::update(
        &mut app,
        crate::plugin_tabs::Event::DragAt(iced::Point::new(100.0 + first + 60.0, 20.0)),
    );
    let _ = crate::plugin_tabs::update(&mut app, crate::plugin_tabs::Event::Drop);
    // Cleared, nothing of it stays.
    ask(&mut app, Pref::Tabs(None));
    assert!(!crate::plugin_tabs::shown(&app, StripPlace::Bottom));
    assert!(!shows(&app, "Tabby One"));
}

/// A plugin's column lists a folder's servers beside the rail while the rail
/// keeps the folder closed, and a lone server and the plugin's own item;
/// cleared, the rail opens the folder again.
#[test]
fn a_plugins_column_lists_a_folder_and_keeps_it_closed_in_the_rail() {
    use crate::rail::Kind;
    let (mut app, _data) = preview();
    let source = folder_plugin();
    load(&mut app, source.path());
    // Only the column will show the server's icon.
    app.layout.prefs.plain_folder_icons = true;
    const SERVER_ICON: &str = "https://cdn.discordapp.com/icons/21/column.png";
    const WEB_ICON: &str = "https://i.scdn.co/image/column";
    // Two of the preview's servers go into a folder.
    let folder = yapfast_core::chat::ServerFolder {
        id: "discord-folder:21".into(),
        name: Some("Work".into()),
        color: Some(0x5865f2),
    };
    let (first, second) = {
        let servers = &app.client.state().servers;
        assert!(servers.len() >= 2, "{} servers", servers.len());
        (servers[0].id.clone(), servers[1].id.clone())
    };
    super::super::change(&mut app, |state| {
        let mut servers: Vec<yapfast_core::chat::ChatServer> = state
            .servers
            .iter()
            .map(|server| (**server).clone())
            .collect();
        servers[0].folder = Some(folder.clone());
        servers[1].folder = Some(folder.clone());
        servers[1].icon = Some(SERVER_ICON.into());
        state.servers = servers.into_iter().map(Arc::new).collect();
    });
    app.layout.open_folders.insert(folder.id.clone());
    app.lists_shown = None;
    let _ = app.sync();
    let open_in_rail = |app: &App| {
        app.rail
            .items
            .iter()
            .find(|item| item.id == folder.id)
            .map(|item| matches!(item.kind, Kind::Folder { open: true, .. }))
    };
    assert_eq!(open_in_rail(&app), Some(true), "{:?}", app.rail.items);
    assert!(!crate::plugin_column::shown(&app));
    assert_eq!(crate::plugin_column::width(&app), 0.0);
    let column = SideColumn {
        entries: vec![
            ColumnEntry {
                kind: ColumnKind::Folder,
                id: folder.id.clone(),
                label: String::new(),
                icon: None,
                badge: String::new(),
                unread: false,
                selected: false,
                tooltip: None,
                colour: None,
            },
            ColumnEntry {
                kind: ColumnKind::Divider,
                id: String::new(),
                label: String::new(),
                icon: None,
                badge: String::new(),
                unread: false,
                selected: false,
                tooltip: None,
                colour: None,
            },
            ColumnEntry {
                kind: ColumnKind::Item,
                id: "all-read".into(),
                label: "Mark all read".into(),
                icon: Some(WEB_ICON.into()),
                badge: "3".into(),
                unread: true,
                selected: false,
                tooltip: None,
                colour: None,
            },
        ],
        folder_faces: true,
        keep_open: false,
    };
    ask(&mut app, Pref::Column(Some(column.clone())));
    assert!(crate::plugin_column::shown(&app));
    assert!(crate::plugin_column::width(&app) > 0.0);
    assert_eq!(
        app.layout.plugin_column_width,
        crate::plugin_column::width(&app)
    );
    // The rail draws the folder closed while the column lists it.
    assert_eq!(open_in_rail(&app), Some(false));
    assert!(
        !app.rail.items.iter().any(|item| item.id == first),
        "its servers left the rail"
    );
    let kinds: Vec<(&str, bool)> = app
        .plugin_column
        .items
        .iter()
        .map(|item| {
            (
                item.id.as_str(),
                matches!(
                    item.kind,
                    Kind::Folder { open: true, .. } | Kind::Nested { .. }
                ),
            )
        })
        .collect();
    assert_eq!(kinds[0], (folder.id.as_str(), true), "{kinds:?}");
    assert_eq!(kinds[1], (first.as_str(), true));
    assert_eq!(kinds[2], (second.as_str(), true));
    assert!(matches!(app.plugin_column.items[3].kind, Kind::Divider));
    let item = &app.plugin_column.items[4];
    assert_eq!(item.id, format!("{}all-read", crate::plugin_column::ITEM));
    assert_eq!(item.name, "Mark all read");
    assert_eq!(item.badge, "3");
    assert!(item.unread);
    let wanted = app.pictures_shown(true);
    assert!(wanted.iter().any(|url| url == SERVER_ICON));
    assert!(!wanted.iter().any(|url| url == WEB_ICON));
    // Without the faces, the servers stand as the rail's own.
    ask(
        &mut app,
        Pref::Column(Some(SideColumn {
            folder_faces: false,
            ..column
        })),
    );
    assert_eq!(app.plugin_column.items[0].id, first);
    assert!(matches!(app.plugin_column.items[0].kind, Kind::Server));
    // A click on a server in the column opens it, as the rail's does.
    let _ = crate::rail::update(&mut app, crate::rail::Event::ColumnServer(second.clone()));
    assert_eq!(
        app.client.state().navigation,
        yapfast_core::application::Navigation::Server(second)
    );
    // Cleared, the rail opens the folder again and the column goes.
    ask(&mut app, Pref::Column(None));
    assert!(!crate::plugin_column::shown(&app));
    assert_eq!(open_in_rail(&app), Some(true));
    assert_eq!(app.layout.plugin_column_width, 0.0);
}

/// A plugin's `ui.open_folder` opens and closes a rail folder as a click
/// would: the layout keeps it and the core hears the new set.
#[test]
fn a_plugin_opens_and_closes_a_rail_folder() {
    let (mut app, _data) = preview();
    let source = folder_plugin();
    load(&mut app, source.path());
    ask(
        &mut app,
        Pref::FolderOpen {
            folder: "discord-folder:9".into(),
            open: true,
        },
    );
    assert!(app.layout.open_folders.contains("discord-folder:9"));
    assert!(app.client.state().open_folders.contains("discord-folder:9"));
    ask(
        &mut app,
        Pref::FolderOpen {
            folder: "discord-folder:9".into(),
            open: false,
        },
    );
    assert!(!app.layout.open_folders.contains("discord-folder:9"));
    assert!(!app.client.state().open_folders.contains("discord-folder:9"));
}

/// The rail's open folders reach the core, every one, once per change.
#[test]
fn open_folders_are_reported_to_the_core_once_per_change() {
    let (mut app, _data) = preview();
    let source = folder_plugin();
    load(&mut app, source.path());
    assert_eq!(
        app.open_folders_reported.as_deref(),
        Some(&[][..]),
        "told at start, none open"
    );
    app.layout.open_folders.insert("discord-folder:3".into());
    let _ = app.sync();
    assert_eq!(
        app.open_folders_reported.as_deref(),
        Some(&["discord-folder:3".to_owned()][..])
    );
    assert!(app.client.state().open_folders.contains("discord-folder:3"));
}
