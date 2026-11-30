//! Round 19 in the window: what the still-missing plugins asked for.

use super::*;
use yapfast_core::application::{Action, Navigation};
use yapfast_core::plugins::slots::{Badge, RowMark};

/// The DM rows the sidebar lists, in order.
fn dm_rows(app: &App) -> Vec<String> {
    app.sidebar
        .rows
        .iter()
        .filter_map(|row| match row {
            crate::sidebar::SideRow::Room(room) if room.direct => Some(room.id.clone()),
            _ => None,
        })
        .collect()
}

/// Puts the folder plugin's mark on a room's row, as the runtime would, and
/// syncs.
fn mark_row(app: &mut App, room: &str, mark: RowMark) {
    let slots = app
        .client
        .app
        .state
        .plugin_slots
        .as_mut()
        .expect("the plugin's slots");
    assert!(slots.mark_row(PLUGIN, room, None, Some(mark)));
    let _ = app.sync();
}

/// A DM's row takes a plugin's marks as a channel's does (`ui.mark_row`): a
/// badge after the name, and `order` sorts it before the DMs no plugin
/// orders, lowest first.
#[test]
fn a_plugin_marks_and_orders_dm_rows() {
    let (mut app, _data) = preview();
    let source = folder_plugin();
    load(&mut app, source.path());
    app.client
        .dispatch(Action::Navigate(Navigation::DirectMessages));
    let _ = app.sync();
    let before = dm_rows(&app);
    assert!(before.len() >= 3, "the preview lists DMs: {before:?}");
    let last = before.last().expect("a DM").clone();
    let second = before[1].clone();
    let badge = |text: &str| Badge::parse(&serde_json::json!({ "text": text })).expect("a badge");
    mark_row(
        &mut app,
        &last,
        RowMark {
            badges: vec![badge("PINNED")],
            order: Some(1),
            ..RowMark::default()
        },
    );
    mark_row(
        &mut app,
        &second,
        RowMark {
            order: Some(0),
            ..RowMark::default()
        },
    );
    let after = dm_rows(&app);
    assert_eq!(
        after[..2],
        [second.clone(), last.clone()],
        "ordered first, lowest first"
    );
    assert_eq!(after.len(), before.len(), "nothing left the list");
    let rest: Vec<&String> = before
        .iter()
        .filter(|id| **id != last && **id != second)
        .collect();
    assert_eq!(
        after[2..].iter().collect::<Vec<_>>(),
        rest,
        "the rest keep their order"
    );
    assert!(shows(&app, "PINNED"), "the badge after the DM's name");
}

/// A plugin's `name` shows in place of a channel's and a category's in the
/// list, and its `line` under a DM's name in place of what they're up to.
#[test]
fn a_plugin_renames_rows_and_says_a_line_under_a_dm() {
    let (mut app, _data) = preview();
    let source = folder_plugin();
    load(&mut app, source.path());
    let channel = app
        .sidebar
        .rows
        .iter()
        .find_map(|row| match row {
            crate::sidebar::SideRow::Room(room) if !room.direct && !room.selected => {
                Some(room.id.clone())
            }
            _ => None,
        })
        .expect("a channel row");
    // A category the list heads by its id.
    let category = app.sidebar.rows.iter().find_map(|row| match row {
        crate::sidebar::SideRow::Heading { fold, .. } if fold.contains(':') => Some(fold.clone()),
        _ => None,
    });
    mark_row(
        &mut app,
        &channel,
        RowMark {
            name: Some("renamed-by-plugin".into()),
            ..RowMark::default()
        },
    );
    assert!(shows(&app, "renamed-by-plugin"), "the channel's new name");
    if let Some(category) = category {
        mark_row(
            &mut app,
            &category,
            RowMark {
                name: Some("Plugin Category".into()),
                ..RowMark::default()
            },
        );
        assert!(
            app.sidebar.rows.iter().any(|row| matches!(row,
                crate::sidebar::SideRow::Heading { name, .. } if name == "Plugin Category")),
            "the category's new name"
        );
    }
    app.client
        .dispatch(Action::Navigate(Navigation::DirectMessages));
    let _ = app.sync();
    let dm = dm_rows(&app).first().expect("a DM").clone();
    mark_row(
        &mut app,
        &dm,
        RowMark {
            line: Some("peeked: see you at 5".into()),
            ..RowMark::default()
        },
    );
    assert!(
        shows(&app, "peeked: see you at 5"),
        "the line under the DM's name"
    );
}

/// A masked link asks before it leaves, unless a plugin asked that it open
/// at once (`ui.link_options` `ask_masked: false`); the ask goes with the
/// plugin.
#[test]
fn a_plugin_may_open_masked_links_at_once() {
    use yapfast_core::plugins::prefs::{LinkOptions, Pref};
    use yapfast_core::plugins::slots::Output;
    let (mut app, _data) = preview();
    let source = folder_plugin();
    load(&mut app, source.path());
    let link = format!("{}https://example.com/x", yapfast_core::links::LEAVE);
    let _ = crate::links::follow_link(&mut app, &link, iced::Point::ORIGIN);
    assert_eq!(
        app.leaving.as_deref(),
        Some("https://example.com/x"),
        "it asks"
    );
    app.leaving = None;
    let slots = app.client.app.state.plugin_slots.as_mut().expect("slots");
    assert!(slots.apply(Output::Pref {
        plugin: PLUGIN.into(),
        pref: Pref::Links(Some(LinkOptions {
            ask_masked: Some(false),
        })),
    }));
    let _ = crate::links::follow_link(&mut app, &link, iced::Point::ORIGIN);
    assert_eq!(app.leaving, None, "it opened at once");
    let slots = app.client.app.state.plugin_slots.as_mut().expect("slots");
    assert!(slots.apply(Output::Pref {
        plugin: PLUGIN.into(),
        pref: Pref::Links(None),
    }));
    let _ = crate::links::follow_link(&mut app, &link, iced::Point::ORIGIN);
    assert!(
        app.leaving.is_some(),
        "it asks again once the plugin takes it back"
    );
}
