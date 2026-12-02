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
