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
