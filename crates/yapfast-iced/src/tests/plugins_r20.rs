//! Round 20 in the window: the APIs the waiting ports asked for.

use super::*;
use yapfast_core::application::{Action, Navigation};
use yapfast_core::plugins::slots::RowMark;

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

/// The sidebar's rows as `(key, is heading)`.
fn side_keys(app: &App) -> Vec<(String, bool)> {
    app.sidebar
        .rows
        .iter()
        .filter_map(|row| match row {
            crate::sidebar::SideRow::Room(room) => Some((room.id.clone(), false)),
            crate::sidebar::SideRow::Heading { name, .. } => Some((name.clone(), true)),
            _ => None,
        })
        .collect()
}

/// A plugin's `colour` draws a channel row's name in it and `muted` draws
/// the row as a muted channel's (`ui.mark_row`).
#[test]
fn a_plugin_colours_and_mutes_a_channel_row() {
    let (mut app, _data) = preview();
    let source = folder_plugin();
    load(&mut app, source.path());
    let _ = app.sync();
    let (room, plain) = app
        .sidebar
        .rows
        .iter()
        .find_map(|row| match row {
            crate::sidebar::SideRow::Room(room) if !room.direct && !room.voice => {
                Some((room.id.clone(), room.muted))
            }
            _ => None,
        })
        .expect("a channel row");
    assert!(!plain);
    mark_row(
        &mut app,
        &room,
        RowMark {
            colour: Some(0x1e90ff),
            muted: true,
            ..RowMark::default()
        },
    );
    let marked = app
        .sidebar
        .rows
        .iter()
        .find_map(|row| match row {
            crate::sidebar::SideRow::Room(listed) if listed.id == room => Some(listed.clone()),
            _ => None,
        })
        .expect("the row");
    assert_eq!(marked.name_colour, Some(0x1e90ff));
    assert!(marked.muted);
}

/// A plugin's `section` groups DMs under a heading of its own on the DM
/// home, the grouped DMs first, in the order they had.
#[test]
fn a_plugin_groups_dms_under_its_own_headings() {
    let (mut app, _data) = preview();
    let source = folder_plugin();
    load(&mut app, source.path());
    app.client
        .dispatch(Action::Navigate(Navigation::DirectMessages));
    let _ = app.sync();
    let dms: Vec<String> = side_keys(&app)
        .into_iter()
        .filter(|(_, heading)| !heading)
        .map(|(id, _)| id)
        .collect();
    assert!(dms.len() >= 3, "the preview lists DMs: {dms:?}");
    let last = dms.last().expect("a DM").clone();
    let first = dms[0].clone();
    for dm in [&last, &first] {
        mark_row(
            &mut app,
            dm,
            RowMark {
                section: Some("Work".into()),
                ..RowMark::default()
            },
        );
    }
    let keys = side_keys(&app);
    let heading = keys
        .iter()
        .position(|(name, heading)| *heading && name == "Work")
        .expect("the section's heading");
    assert_eq!(
        keys[heading + 1..heading + 3],
        [(first.clone(), false), (last.clone(), false)],
        "the grouped DMs sit under the heading in their order: {keys:?}"
    );
    assert!(
        !keys[heading + 3..].iter().any(|(_, heading)| *heading),
        "no other heading: {keys:?}"
    );
}
