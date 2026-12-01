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
                section_colour: Some(0xff88_00),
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
    assert_eq!(
        crate::plugin_slots::section_colour(app.client.state(), "Work"),
        Some(0xff88_00),
        "the heading's colour"
    );
    // Discord's own "Direct Messages" heading moves under the section, right
    // before the DMs no plugin grouped, spaced as any other heading (no
    // spacer of its own: the owner found the first one too tall).
    let rows = &app.sidebar.rows;
    let dm_heading = rows
        .iter()
        .position(|row| matches!(row, crate::sidebar::SideRow::DmHeading))
        .expect("Direct Messages under the section");
    assert_eq!(
        rows[dm_heading].height(&app.theme, 2.0),
        42.0,
        "the heading's 40 and the list's gap, no spacer of its own"
    );
    let work = rows
        .iter()
        .position(
            |row| matches!(row, crate::sidebar::SideRow::Heading { name, .. } if name == "Work"),
        )
        .expect("the Work heading");
    assert_eq!(dm_heading, work + 3, "after the heading and its two DMs");
    assert!(
        matches!(&rows[dm_heading + 1], crate::sidebar::SideRow::Room(room) if room.id != first && room.id != last),
        "the ungrouped DMs follow it"
    );
    assert_eq!(
        rows.iter()
            .filter(|row| matches!(row, crate::sidebar::SideRow::DmHeading))
            .count(),
        1,
        "not shown twice"
    );
}

/// A decoration's `reactions` adds a plugin's pictures and words to one of the
/// message's reaction chips, by the reaction's key; another key's chip stays
/// as it was.
#[test]
fn a_decoration_adds_words_to_a_reaction_chip() {
    use yapfast_core::chat::{ChatMessage, Reaction};
    use yapfast_core::plugins::slots::{Hidden, Inline};
    use yapfast_plugin_api::message::ReactionChip;

    let (mut app, _data) = preview();
    let source = folder_plugin();
    load(&mut app, source.path());
    super::super::change(&mut app, |state| {
        let template = state.messages.last().cloned().expect("a message");
        state.messages = std::sync::Arc::new(vec![std::sync::Arc::new(ChatMessage {
            id: "r1".into(),
            item: "r1".into(),
            body: "Reacted to".into(),
            reactions: vec![
                Reaction {
                    key: "\u{1f44d}".into(),
                    count: 2,
                    mine: false,
                },
                Reaction {
                    key: "\u{1f389}".into(),
                    count: 1,
                    mine: false,
                },
            ],
            ..(*template).clone()
        })]);
    });
    assert!(shows(&app, "Reacted to"));
    assert!(!shows(&app, "+5 more"));
    {
        let slots = app.client.app.state.plugin_slots.as_mut().expect("slots");
        assert!(slots.decorate_with(
            PLUGIN,
            "r1",
            None,
            Hidden::default(),
            Inline {
                reactions: vec![ReactionChip {
                    key: "\u{1f44d}".into(),
                    avatars: vec!["https://cdn.discordapp.com/avatars/1/a.png".into()],
                    text: "+5 more".into(),
                    tooltip: "Ada and 5 others".into(),
                }],
                ..Inline::default()
            },
        ));
    }
    super::super::change(&mut app, |state| {
        state.messages = std::sync::Arc::new((*state.messages).clone());
    });
    assert!(shows(&app, "+5 more"), "the plugin's words sit in the chip");
    // The chip's picture is one the window asks the core for.
    let slots = app.client.app.state.plugin_slots.as_deref().expect("slots");
    assert!(
        crate::plugin_slots::cdn_pictures(slots)
            .iter()
            .any(|url| url.ends_with("/avatars/1/a.png"))
    );
}

/// A text cell's custom emoji markup draws as `:name:` until the emoji's
/// picture has come, and its picture is one the window fetches.
#[test]
fn a_plugins_text_draws_custom_emoji_by_their_markup() {
    use yapfast_core::plugins::slots::Slot;
    use yapfast_core::plugins::ui::Tree;

    let (mut app, _data) = preview();
    let source = folder_plugin();
    load(&mut app, source.path());
    let slots = app.client.app.state.plugin_slots.as_mut().expect("slots");
    let toast =
        Tree::parse(r#"{ "rows": [{ "cells": [{ "text": "Toasted <:kek:123> warm" }] }] }"#)
            .expect("a tree");
    assert!(slots.set(PLUGIN, Slot::Toast, toast));
    let _ = app.sync();
    assert!(shows(&app, "Toasted"));
    assert!(
        shows(&app, ":kek:"),
        "the emoji's name until its picture comes"
    );
    assert!(shows(&app, "warm"));
    let slots = app.client.app.state.plugin_slots.as_deref().expect("slots");
    assert!(
        crate::plugin_slots::cdn_pictures(slots)
            .iter()
            .any(|url| url == "https://cdn.discordapp.com/emojis/123.png")
    );
}

/// The categories the channel list has folded shut are told to the core at
/// sync, by room id; a heading that isn't a category (VOICE, a plugin's DM
/// section) stays the window's own.
#[test]
fn folded_categories_are_told_to_the_core() {
    let (mut app, _data) = preview();
    let _ = app.sync();
    assert!(app.client.state().folded_categories.is_empty());
    {
        let folds = app.layout.collapsed.entry("discord:1".into()).or_default();
        folds.insert("discord:1:9".into());
        folds.insert("VOICE".into());
    }
    let _ = app.sync();
    let folded = &app.client.state().folded_categories;
    assert!(folded.contains("discord:1:9"), "{folded:?}");
    assert!(!folded.contains("VOICE"));
    app.layout.collapsed.clear();
    let _ = app.sync();
    assert!(app.client.state().folded_categories.is_empty());
}

/// A plugin's `ui.hide_parts` and `ui.set_colors` reach the window as its
/// manifest's would: the composer's buttons go, its colour paints the theme
/// (not on Settings > Plugins), and the person's own colours are what
/// `ui.colors` reads.
#[test]
fn a_plugins_asked_parts_and_colours_dress_the_window() {
    use crate::settings::{Event, Section};
    use yapfast_core::plugins::prefs::Pref;
    use yapfast_core::plugins::slots::Output;
    use yapfast_core::plugins::ui::Part;
    let (mut app, _data) = preview();
    let source = folder_plugin();
    load(&mut app, source.path());
    let stock = app.theme.clone();
    let own = yapfast_core::plugins::ui::parse_colour(&crate::plugins_ui::argb_text(stock.accent));
    let reported = |app: &App| {
        app.client
            .state()
            .theme_colours
            .iter()
            .find(|(token, _)| token == "accent")
            .map(|(_, colour)| *colour)
    };
    assert_eq!(
        reported(&app),
        own,
        "the person's theme is reported for ui.colors"
    );
    assert!(!crate::plugins_ui::hides(
        app.plugin_ui.as_deref(),
        Part::ComposerGif
    ));
    let ask = |app: &mut App, pref: Pref| {
        let slots = app.client.app.state.plugin_slots.as_mut().expect("slots");
        assert!(slots.apply(Output::Pref {
            plugin: PLUGIN.into(),
            pref,
        }));
        // What the Interface effect does once the call answers.
        app.refresh_plugins();
    };
    ask(
        &mut app,
        Pref::HiddenParts(vec![
            Part::ComposerGif,
            Part::ComposerEmoji,
            Part::Rail,
            Part::Sidebar,
            Part::Header,
            Part::AccountPanel,
        ]),
    );
    ask(&mut app, Pref::Colours(vec![("accent", 0xff7a_1fa2)]));
    assert!(crate::plugins_ui::hides(
        app.plugin_ui.as_deref(),
        Part::ComposerGif
    ));
    // The window folds down to the conversation and still draws.
    for pane in [
        crate::app::HiddenPane::Rail,
        crate::app::HiddenPane::Sidebar,
        crate::app::HiddenPane::Header,
        crate::app::HiddenPane::Account,
    ] {
        assert!(app.plugin_hides_pane(pane), "{pane:?}");
    }
    // The way back: the plugin's look turned off on its page brings every
    // pane and colour back, whatever it asked.
    app.layout.plugin_looks_off.insert(PLUGIN.into());
    app.refresh_plugins();
    assert!(!app.plugin_hides_pane(crate::app::HiddenPane::Sidebar));
    assert_eq!(app.theme.accent, stock.accent, "the person's own again");
    app.layout.plugin_looks_off.clear();
    app.refresh_plugins();
    assert!(app.plugin_hides_pane(crate::app::HiddenPane::Sidebar));
    assert!(!crate::plugins_ui::hides(
        app.plugin_ui.as_deref(),
        Part::ComposerSticker
    ));
    let pink = iced::Color::from_rgb8(0x7a, 0x1f, 0xa2);
    assert_eq!(app.theme.accent, pink, "the plugin's accent");
    let _ = app.update(crate::app::settings(Event::Open(Section::Plugins)));
    assert_eq!(app.theme.accent, stock.accent, "protected");
    let _ = app.update(crate::app::settings(Event::Open(Section::Account)));
    assert_eq!(app.theme.accent, pink);
    assert_eq!(
        reported(&app),
        own,
        "ui.colors still reads the person's own"
    );
    ask(&mut app, Pref::HiddenParts(Vec::new()));
    ask(&mut app, Pref::Colours(Vec::new()));
    assert!(!crate::plugins_ui::hides(
        app.plugin_ui.as_deref(),
        Part::ComposerGif
    ));
    assert_eq!(app.theme.accent, stock.accent, "taken back");
}

/// A plugin's locked dialog has no close button and stays through Escape
/// (and a click outside, which sends the same close); an unlocked one goes.
#[test]
fn a_locked_dialog_stays_until_its_plugin_lets_go() {
    use yapfast_core::plugins::slots::Slot;
    use yapfast_core::plugins::ui::Tree;
    let (mut app, _data) = preview();
    let source = folder_plugin();
    load(&mut app, source.path());
    let open = |app: &mut App, lock: bool| {
        let mut tree = Tree::parse_within(
            r#"{ "rows": [{ "cells": [{ "kind": "title", "text": "Locked" }] },
                          { "cells": [{ "text": "Enter your passcode" }] }] }"#,
            Slot::Dialog.limits(),
        )
        .expect("a tree");
        tree.lock = lock;
        let slots = app
            .client
            .app
            .state
            .plugin_slots
            .as_mut()
            .expect("the plugin's slots");
        assert!(slots.set(PLUGIN, Slot::Dialog, tree));
        let _ = app.sync();
    };
    let dialog_open = |app: &App| {
        app.client
            .state()
            .plugin_slots
            .as_deref()
            .is_some_and(|slots| slots.drawn(Slot::Dialog).next().is_some())
    };
    open(&mut app, true);
    assert!(shows(&app, "Enter your passcode"));
    let _ = app.update(crate::app::Message::Key(
        iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
        Default::default(),
    ));
    let _ = app.sync();
    assert!(dialog_open(&app), "Escape leaves a locked dialog");
    assert!(shows(&app, "Enter your passcode"));
    // The plugin lets go: the same tree, unlocked, closes as any dialog.
    open(&mut app, false);
    let _ = app.update(crate::app::Message::Key(
        iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
        Default::default(),
    ));
    let _ = app.sync();
    assert!(!dialog_open(&app), "Escape closes an unlocked dialog");
}
