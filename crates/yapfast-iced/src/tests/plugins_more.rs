//! Round 14b in the window: marks on the rail's places, and the rest of what
//! the ported plugins asked for.

use super::*;
use yapfast_core::plugins::places::{PlaceKind, PlaceMark};
use yapfast_core::plugins::slots::{Badge, Output};

/// Puts the folder plugin's mark on a place, as the runtime would, and syncs.
fn mark(app: &mut App, kind: PlaceKind, id: &str, mark: PlaceMark) {
    let slots = app
        .client
        .app
        .state
        .plugin_slots
        .as_mut()
        .expect("the plugin's slots");
    assert!(slots.apply(Output::MarkPlace {
        plugin: PLUGIN.into(),
        kind,
        id: id.into(),
        mark: Some(mark),
    }));
    let _ = app.sync();
}

/// What a plugin marks the rail with draws there (`ui.mark_place`): a
/// server's new name and badge, a server it hides leaves the rail, and the
/// home takes a badge and an icon in place of the logo.
#[test]
fn a_plugin_marks_renames_and_hides_the_rails_servers() {
    let (mut app, _data) = preview();
    let source = folder_plugin();
    load(&mut app, source.path());
    let servers: Vec<(String, bool)> = app
        .rail
        .items
        .iter()
        .filter(|item| item.kind == crate::rail::Kind::Server && item.id != "@favorites")
        .map(|item| (item.id.clone(), item.selected || item.call))
        .collect();
    let renamed_id = servers
        .first()
        .expect("a server on the preview's rail")
        .0
        .clone();
    let hidden_id = servers
        .iter()
        .find(|(_, kept)| !kept)
        .expect("a server not on screen")
        .0
        .clone();
    let badge = Badge::parse(&serde_json::json!({ "text": "7" })).expect("a badge");
    mark(
        &mut app,
        PlaceKind::Server,
        &renamed_id,
        PlaceMark {
            name: Some("Renamed Here".into()),
            badges: vec![badge.clone()],
            ..PlaceMark::default()
        },
    );
    let renamed = app
        .rail
        .items
        .iter()
        .find(|item| item.id == renamed_id)
        .expect("still on the rail");
    assert_eq!(renamed.name, "Renamed Here");
    assert_eq!(renamed.badge, "7");

    mark(
        &mut app,
        PlaceKind::Server,
        &hidden_id,
        PlaceMark {
            hidden: true,
            ..PlaceMark::default()
        },
    );
    assert!(
        !app.rail.items.iter().any(|item| item.id == hidden_id),
        "the hidden server left the rail"
    );

    mark(
        &mut app,
        PlaceKind::Home,
        "",
        PlaceMark {
            badges: vec![badge],
            icon: Some("message".into()),
            tooltip: "Someone is typing".into(),
            ..PlaceMark::default()
        },
    );
    assert_eq!(app.rail.home.badge, "7");
    assert_eq!(app.rail.home.icon, "message");
    assert_eq!(app.rail.home.tip, "Someone is typing");

    // Turned off, it marks nothing.
    let slots = app.client.app.state.plugin_slots.as_mut().expect("slots");
    assert!(slots.forget(PLUGIN));
    let _ = app.sync();
    assert!(app.rail.items.iter().any(|item| item.id == hidden_id));
    assert!(app.rail.home.icon.is_empty());
}

/// A plugin's own suggestions follow `:` and two letters, after the emoji
/// (`ui.set_suggestions`).
#[test]
fn a_plugins_suggestions_follow_the_emoji() {
    use yapfast_core::plugins::prefs::{Pref, Suggestion};
    let (mut app, _data) = preview();
    let source = folder_plugin();
    load(&mut app, source.path());
    let slots = app.client.app.state.plugin_slots.as_mut().expect("slots");
    assert!(slots.apply(Output::Pref {
        plugin: PLUGIN.into(),
        pref: Pref::Suggestions(vec![Suggestion {
            name: "shrugging-ascii".into(),
            insert: "¯\\_(ツ)_/¯".into(),
            detail: "a shrug".into(),
        }]),
    }));
    crate::suggest::caret_moved(&mut app, crate::composer::Writing::Draft, ":shrug", 6);
    let names: Vec<&str> = app
        .composer
        .suggest
        .emoji
        .iter()
        .map(|found| found.name.as_str())
        .collect();
    assert!(names.contains(&":shrugging-ascii:"), "{names:?}");
    assert_eq!(
        names.last(),
        Some(&":shrugging-ascii:"),
        "after Yapfast's own emoji"
    );
}

/// A friend a plugin hides leaves the friends list, and one it orders comes
/// first, with its name (`ui.mark_place` `friend`).
#[test]
fn a_plugin_orders_renames_and_hides_friends() {
    let (mut app, _data) = preview();
    let source = folder_plugin();
    load(&mut app, source.path());
    let people: Vec<yapfast_core::chat::Friend> = ["ann", "bo", "dan", "cy"]
        .into_iter()
        .map(|id| yapfast_core::chat::Friend {
            id: id.into(),
            name: id.into(),
            nickname: None,
            avatar: None,
            decoration: None,
            presence: None,
            activity: None,
            activities: Default::default(),
            since: None,
            style: None,
        })
        .collect();
    let friends: Vec<String> = people.iter().map(|friend| friend.id.clone()).collect();
    let last = friends.last().expect("a friend").clone();
    mark(
        &mut app,
        PlaceKind::Friend,
        &last,
        PlaceMark {
            order: Some(-1),
            ..PlaceMark::default()
        },
    );
    mark(
        &mut app,
        PlaceKind::Friend,
        &friends[0],
        PlaceMark {
            hidden: true,
            ..PlaceMark::default()
        },
    );
    let mut shown: Vec<&yapfast_core::chat::Friend> = people.iter().collect();
    crate::plugin_slots::order_friends(app.client.state(), &mut shown);
    assert_eq!(
        shown.first().map(|friend| friend.id.as_str()),
        Some(last.as_str())
    );
    assert!(!shown.iter().any(|friend| friend.id == friends[0]));
    assert_eq!(
        shown
            .iter()
            .map(|friend| friend.id.as_str())
            .collect::<Vec<_>>(),
        ["cy", "bo", "dan"]
    );
}

/// A plugin's own rail button it marks hidden leaves the rail, and comes
/// back with a mark without it.
#[test]
fn a_plugin_hides_its_own_rail_button() {
    let (mut app, _data) = preview();
    let source =
        folder_plugin_with(r#""rail_items": [{ "label": "Ghosts", "action": "ghosts" }],"#);
    load(&mut app, source.path());
    let hidden = |app: &App| {
        crate::plugin_slots::rail_item_mark(app.client.state(), PLUGIN, "ghosts").hidden
    };
    assert!(!hidden(&app));
    mark(
        &mut app,
        PlaceKind::RailItem,
        "ghosts",
        PlaceMark {
            hidden: true,
            ..PlaceMark::default()
        },
    );
    assert!(hidden(&app));
    mark(
        &mut app,
        PlaceKind::RailItem,
        "ghosts",
        PlaceMark {
            tooltip: "No Ghosted Users".into(),
            ..PlaceMark::default()
        },
    );
    assert!(!hidden(&app));
}

/// The second release soon after one on the same message is a double
/// click, and is spent: a third starts over. (The plugin hears 1, then 2 and
/// 1; the window tells it by the releases, as the message's text takes the
/// press the row's double click would have come from.)
#[test]
fn two_releases_on_a_message_make_a_double_click_and_a_third_starts_over() {
    use crate::{app::Message, timeline::Event as Row};

    let (mut app, _data) = preview();
    let item: std::sync::Arc<str> = app
        .client
        .state()
        .messages
        .first()
        .expect("a message in the preview")
        .item
        .as_str()
        .into();
    let release = |app: &mut App| {
        let _ = app.update(Message::Timeline(Row::RowClick(item.clone())));
    };
    assert!(app.timeline.last_release.is_none());
    release(&mut app);
    assert!(app.timeline.last_release.is_some(), "waiting for a second");
    release(&mut app);
    assert!(app.timeline.last_release.is_none(), "a double click, spent");
    release(&mut app);
    assert!(
        app.timeline.last_release.is_some(),
        "the third is a first again"
    );
}
