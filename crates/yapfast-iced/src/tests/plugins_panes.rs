//! The panes plugins move: a room in split view (`ui.open_beside`) beside
//! the friends list and a call, with a width of its own; the beside pane's
//! header buttons, its dot and its keys; rows dragged onto it; and the
//! channel and member lists folding (`ui.fold_panes`).

use std::sync::Arc;

use yapfast_core::chat::ChatMessage;

use super::super::{change, preview, shows};
use crate::app::App;

/// The preview with another of its channels, "news", in split view beside
/// the open one, holding one message, as `ui.open_beside` leaves it.
pub(super) fn split_beside() -> (App, tempfile::TempDir) {
    let (mut app, folder) = preview();
    change(&mut app, |state| {
        let mut news = (*state.rooms[0]).clone();
        news.id = "news".into();
        news.name = "news".into();
        news.parent = None;
        news.voice = false;
        news.direct = false;
        state.rooms.push(Arc::new(news));
        state.aside = Some(Default::default());
        let aside = state.aside.as_mut().expect("the split");
        aside.room = "news".into();
        aside.split = true;
        aside.ready = true;
        aside.history_start = true;
        aside.messages = Arc::new(vec![Arc::new(ChatMessage {
            item: "n0".into(),
            author: "Sam".into(),
            body: "The patch is out".into(),
            timestamp: 1,
            ..Default::default()
        })]);
    });
    (app, folder)
}

/// A room in split view stays drawn beside the friends list, as the owner's
/// split view keeps it there; a thread doesn't follow there.
#[test]
fn a_room_in_split_view_shows_beside_the_friends_list() {
    use yapfast_core::application::{DmScreen, Navigation};
    let (mut app, _folder) = split_beside();
    assert!(shows(&app, "The patch is out"));
    change(&mut app, |state| {
        state.navigation = Navigation::DirectMessages;
        state.selected = None;
        state.dm_screen = Some(DmScreen::Friends);
    });
    assert!(
        crate::friends::dm_screen(&app).is_some(),
        "the friends list"
    );
    assert!(
        shows(&app, "The patch is out"),
        "the split stays beside the friends list"
    );
}

/// A room in split view stays drawn beside a voice channel's call.
#[test]
fn a_room_in_split_view_shows_beside_a_call() {
    let (mut app, _folder) = split_beside();
    change(&mut app, |state| {
        let voice = state
            .rooms
            .iter()
            .find(|room| room.voice && !room.direct)
            .map(|room| room.id.clone())
            .expect("a voice channel in the preview");
        state.selected = Some(voice);
        state.voice_chat = false;
    });
    assert!(crate::call::stage::voice_panel(&app), "the call shows");
    assert!(
        shows(&app, "The patch is out"),
        "the split stays beside the call"
    );
}

/// The split keeps a width of its own: at first half the room beside the
/// sidebar, dragged apart from the thread's, and a double click on its edge
/// takes it back to half.
#[test]
fn a_room_in_split_view_has_its_own_width() {
    use crate::app::Message;
    use crate::thread::Event;
    let (mut app, _folder) = split_beside();
    let half = (app.window.width - crate::conversation::chat_left(&app)) / 2.0;
    let width = crate::thread::aside_width(&app);
    assert!(
        (width - half).abs() < 1.0 || width < half,
        "half the room, {width} against {half}"
    );
    assert_ne!(width, crate::thread::WIDTH, "not the thread's width");
    let thread_width = app.layout.aside_width;
    let _ = app.update(Message::Thread(Event::Resize(40.0)));
    let _ = app.update(Message::Thread(Event::Resized));
    let dragged = app.layout.split_width.expect("its own width kept");
    assert!(dragged < width, "{dragged} narrower than {width}");
    assert_eq!(
        app.layout.aside_width, thread_width,
        "the thread's as it was"
    );
    let _ = app.update(Message::Thread(Event::ResetWidth));
    assert_eq!(app.layout.split_width, None, "back to half");
}

/// A plugin's buttons in the head of a room in split view (`aside.header`)
/// draw there, before the pane's own, and not over a thread.
#[test]
fn a_plugins_buttons_draw_in_the_split_panes_head() {
    use yapfast_core::plugins::slots::Slot;
    let (mut app, _folder) = split_beside();
    let source = super::folder_plugin();
    super::load(&mut app, source.path());
    super::draw(
        &mut app,
        Slot::AsideHeader,
        r#"{ "rows": [{ "cells": [
            { "kind": "button", "id": "swap", "text": "Swap now" }
        ] }] }"#,
    );
    assert!(shows(&app, "Swap now"), "in the split's head");
    change(&mut app, |state| {
        if let Some(aside) = state.aside.as_mut() {
            aside.split = false;
        }
    });
    assert!(!shows(&app, "Swap now"), "a thread's head has none");
}

/// Sets the folder plugin's ask, as the runtime would, and syncs.
fn ask(app: &mut App, pref: yapfast_core::plugins::prefs::Pref) {
    let slots = app
        .client
        .app
        .state
        .plugin_slots
        .as_mut()
        .expect("the plugin's slots");
    assert!(slots.apply(yapfast_core::plugins::slots::Output::Pref {
        plugin: super::PLUGIN.into(),
        pref,
    }));
    let _ = app.sync();
}

/// The split with the folder plugin loaded.
fn split_with_plugin() -> (App, tempfile::TempDir, tempfile::TempDir) {
    let (mut app, folder) = split_beside();
    let source = super::folder_plugin();
    super::load(&mut app, source.path());
    (app, folder, source)
}

/// `ui.focus_beside` moves typing into the split's composer and back, once
/// taken, and the core hears where typing is (`beside_focus`); with no split
/// nothing moves.
#[test]
fn a_plugin_moves_typing_between_the_split_and_the_conversation() {
    use crate::composer::Writing;
    use yapfast_core::plugins::prefs::Pref;
    let (mut app, _folder, _source) = split_with_plugin();
    ask(&mut app, Pref::FocusBeside("main".into()));
    assert_eq!(app.composer.writing_last, Writing::Draft);
    assert!(!app.client.state().beside_focus);
    ask(&mut app, Pref::FocusBeside("beside".into()));
    assert_eq!(app.composer.writing_last, Writing::Aside);
    assert!(app.client.state().beside_focus, "the core hears it");
    ask(&mut app, Pref::FocusBeside("other".into()));
    assert_eq!(app.composer.writing_last, Writing::Draft);
    assert!(!app.client.state().beside_focus);
    // The dot by the split's name follows the plugin's ask.
    ask(&mut app, Pref::BesideDot(true));
    assert!(
        app.client
            .state()
            .plugin_slots
            .as_deref()
            .is_some_and(yapfast_core::plugins::slots::Slots::beside_dot)
    );
}

/// A plugin's window keybind runs on its keys only inside the window, and
/// with `when: split` only while a room shows in split view; the desktop's
/// watcher never has it. Ctrl+Tab is its last key with Ctrl alone held.
#[test]
fn a_window_keybind_listens_only_while_its_split_shows() {
    use yapfast_core::keybinds::{Action, Binding, PluginAction};
    let (mut app, _folder, _source) = split_with_plugin();
    let keys = crate::keybinds::suggested(&["Ctrl", "Tab"]).expect("Ctrl+Tab");
    let named = PluginAction {
        plugin: super::PLUGIN.into(),
        action: "other".into(),
    };
    app.layout.keybinds.push(Binding {
        id: 77,
        action: Action::Plugin,
        enabled: true,
        keys: Some(keys.clone()),
        plugin: Some(named.clone()),
    });
    app.keybinds.window = vec![(named, true)];
    let _ = crate::keybinds::watch_keybinds(&mut app);
    assert!(
        !app.keybinds
            .watched
            .iter()
            .any(|watched| watched.action == Action::PluginBinding(77)),
        "never the desktop's"
    );
    assert_eq!(crate::keybinds::window_live(&app).len(), 1, "a split shows");
    let tab = keys.keys().last().expect("its key").scancode;
    let ctrl = iced::keyboard::Modifiers::CTRL;
    assert!(crate::keybinds::shortcut_pressed(&keys, tab, ctrl));
    assert!(!crate::keybinds::shortcut_pressed(
        &keys,
        tab,
        ctrl | iced::keyboard::Modifiers::SHIFT
    ));
    assert!(!crate::keybinds::shortcut_pressed(
        &keys,
        tab,
        iced::keyboard::Modifiers::empty()
    ));
    change(&mut app, |state| state.aside = None);
    assert!(
        crate::keybinds::window_live(&app).is_empty(),
        "no split, no keys heard"
    );
}

/// A fold with no delay and no slide, as a test drives it.
fn quick_fold() -> yapfast_core::plugins::prefs::Fold {
    yapfast_core::plugins::prefs::Fold {
        width: 34.0,
        open_ms: 0,
        close_ms: 0,
        over: true,
        unread: true,
        voice: true,
        server_icon: true,
        pin_button: true,
        shadow: true,
        animate_ms: 0,
        pinned: false,
    }
}

/// Runs a pane's last delay out, as its timer would.
fn due(app: &mut App, pane: crate::pane_fold::Pane) {
    let timer = crate::pane_fold::timer(app, pane);
    let _ = crate::pane_fold::update(app, crate::pane_fold::Event::Due(pane, timer));
}

#[test]
fn a_fold_snaps_with_reduced_motion() {
    use crate::pane_fold::{Area, Event, Pane};
    use yapfast_core::plugins::prefs::Pref;

    let reveal = |reduced: bool| {
        let (mut app, _folder, _source) = split_with_plugin();
        app.layout.reduce_motion = reduced;
        ask(
            &mut app,
            Pref::Folds {
                sidebar: Some(yapfast_core::plugins::prefs::Fold {
                    animate_ms: 60_000,
                    ..quick_fold()
                }),
                members: None,
            },
        );
        let _ = crate::pane_fold::update(&mut app, Event::Enter(Pane::Sidebar, Area::Sliver));
        due(&mut app, Pane::Sidebar);
        app.layout.folds.sidebar.as_ref().expect("folded").reveal
    };
    assert!(reveal(false) < 1.0, "on its way");
    assert_eq!(reveal(true), 1.0);
}

#[test]
fn the_sidebar_over_chat_restores_its_own_scroll_position() {
    use crate::pane_fold::{Area, Event, Pane};
    use yapfast_core::plugins::prefs::Pref;

    let (mut app, _folder, _source) = split_with_plugin();
    ask(
        &mut app,
        Pref::Folds {
            sidebar: Some(quick_fold()),
            members: None,
        },
    );
    let _ = crate::pane_fold::update(&mut app, Event::Enter(Pane::Sidebar, Area::Sliver));
    due(&mut app, Pane::Sidebar);
    assert!(app.layout.folds.sidebar.as_ref().unwrap().overlays());
    super::super::navigation::check_sidebar_scroll(app);
}

/// `ui.fold_panes` leaves the channel list's sliver in the row (the chat
/// moves left), unrolls the list over the chat once the pointer rests on the
/// sliver (the chat stays), keeps it while the pointer is on the rail, folds
/// it once the pointer leaves, and its pin keeps it in its room; the plugin
/// stopping unfolds it.
#[test]
fn a_folded_channel_list_unrolls_over_the_chat_and_pins() {
    use crate::pane_fold::{Area, Event, Pane};
    use yapfast_core::plugins::prefs::Pref;
    let (mut app, _folder, _source) = split_with_plugin();
    let full_left = crate::conversation::chat_left(&app);
    let full = crate::sidebar::width(&app.layout, &app.theme);
    ask(
        &mut app,
        Pref::Folds {
            sidebar: Some(quick_fold()),
            members: None,
        },
    );
    let folded_left = crate::conversation::chat_left(&app);
    assert!(
        (full_left - folded_left - (full - 34.0)).abs() < 0.5,
        "{full_left} folded to {folded_left}"
    );
    let fold = app.layout.folds.sidebar.clone().expect("folded");
    assert!(fold.folded() && !fold.overlays());
    // The sliver draws the open server's rows at their places, and the
    // list's own header goes.
    let header = app.sidebar.header.name.clone();
    assert!(!header.is_empty());
    assert!(
        !super::super::shows(&app, &header),
        "the sliver has no header"
    );
    // The pointer rests on the sliver: it unrolls over the chat.
    let _ = crate::pane_fold::update(&mut app, Event::Enter(Pane::Sidebar, Area::Sliver));
    due(&mut app, Pane::Sidebar);
    let fold = app.layout.folds.sidebar.clone().expect("folded");
    assert!(fold.open && fold.overlays(), "{fold:?}");
    assert!(super::super::shows(&app, &header), "unrolled over the chat");
    assert_eq!(
        crate::conversation::chat_left(&app),
        folded_left,
        "over the chat, which stays"
    );
    // Over to the rail and off the list: it stays; off the rail too: it folds.
    let _ = crate::pane_fold::update(&mut app, Event::Enter(Pane::Sidebar, Area::Keep));
    let _ = crate::pane_fold::update(&mut app, Event::Exit(Pane::Sidebar, Area::Panel));
    due(&mut app, Pane::Sidebar);
    assert!(
        app.layout
            .folds
            .sidebar
            .as_ref()
            .is_some_and(|fold| fold.open)
    );
    let _ = crate::pane_fold::update(&mut app, Event::Exit(Pane::Sidebar, Area::Keep));
    due(&mut app, Pane::Sidebar);
    assert!(
        app.layout
            .folds
            .sidebar
            .as_ref()
            .is_some_and(|fold| fold.folded())
    );
    // Its pin keeps it open in its room.
    let _ = crate::pane_fold::update(&mut app, Event::Pin(Pane::Sidebar));
    let fold = app.layout.folds.sidebar.clone().expect("folded");
    assert!(fold.pinned && !fold.overlays());
    assert!((crate::conversation::chat_left(&app) - full_left).abs() < 0.5);
    // A pin a plugin asks for (`ui.pin_pane`) is taken the same way.
    ask(
        &mut app,
        Pref::PinPane {
            pane: yapfast_core::plugins::prefs::FoldPane::Sidebar,
            pinned: false,
        },
    );
    assert!(
        app.layout
            .folds
            .sidebar
            .as_ref()
            .is_some_and(|fold| !fold.pinned)
    );
    ask(
        &mut app,
        Pref::Folds {
            sidebar: None,
            members: None,
        },
    );
    assert!(app.layout.folds.sidebar.is_none());
    assert!((crate::conversation::chat_left(&app) - full_left).abs() < 0.5);
}

/// A fold asked for pinned (a pin the plugin kept) starts open in its room.
#[test]
fn a_fold_asked_pinned_starts_open() {
    use yapfast_core::plugins::prefs::Pref;
    let (mut app, _folder, _source) = split_with_plugin();
    ask(
        &mut app,
        Pref::Folds {
            sidebar: None,
            members: Some(yapfast_core::plugins::prefs::Fold {
                width: 56.0,
                pinned: true,
                ..quick_fold()
            }),
        },
    );
    let fold = app.layout.folds.members.clone().expect("the members fold");
    assert!(fold.pinned && fold.open && !fold.folded());
}

/// `ui.hide_parts` takes the member list too.
#[test]
fn a_plugin_hides_the_member_list() {
    use yapfast_core::plugins::prefs::Pref;
    let (mut app, _folder, _source) = split_with_plugin();
    assert!(!app.plugin_hides_pane(crate::app::HiddenPane::Members));
    ask(
        &mut app,
        Pref::HiddenParts(vec![yapfast_core::plugins::ui::Part::Members]),
    );
    // What the Interface effect does once the call answers.
    app.refresh_plugins();
    assert!(app.plugin_hides_pane(crate::app::HiddenPane::Members));
    assert!(!crate::header::members_shown(&app));
}

/// While a plugin takes rows dragged beside (`row_drags`), a row's press
/// arms the drag, which the window draws once the pointer has moved 8 px;
/// Escape lets it go. Without such a plugin a press arms nothing.
#[test]
fn a_row_drag_is_armed_only_for_a_plugin_that_takes_it() {
    use crate::app::Message;
    use crate::row_drag::Event;
    let (mut app, _folder) = split_beside();
    let open = app.client.state().selected.clone().expect("a room open");
    let press = |app: &mut App, room: &str| {
        let _ = app.update(Message::RowDrag(Event::Press(
            room.to_owned(),
            Box::new(Message::Nothing),
        )));
    };
    press(&mut app, &open);
    assert!(app.row_drag.is_none(), "no plugin takes rows dragged");
    let source = super::folder_plugin_with(
        r#""row_drags": ["beside"], "permissions": { "capabilities": ["channels.decorate"] },"#,
    );
    super::load(&mut app, source.path());
    assert!(app.layout.row_drags, "rows arm a drag");
    press(&mut app, &open);
    assert!(app.row_drag.is_some(), "armed");
    assert!(crate::row_drag::view(&app).is_none(), "not moved yet");
    let right = iced::Point::new(
        crate::conversation::chat_right(&app) - 20.0,
        app.shell.frame.height - 100.0,
    );
    let _ = app.update(Message::RowDrag(Event::At(right)));
    assert!(crate::row_drag::view(&app).is_some(), "the drop zone");
    assert!(crate::row_drag::over_zone(&app, right));
    let left = iced::Point::new(crate::conversation::chat_left(&app) + 20.0, right.y);
    assert!(
        !crate::row_drag::over_zone(&app, left),
        "the left half isn't"
    );
    let _ = app.update(Message::RowDrag(Event::Cancel));
    assert!(app.row_drag.is_none() && crate::row_drag::view(&app).is_none());
}
