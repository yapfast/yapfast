//! Page Up and Page Down, Shift+Page Up and Escape's last step, as
//! Discord's binds (`paging`).

use iced::{
    event::Status,
    keyboard::{Key, Modifiers, key::Named},
    widget::Id,
};
use yapfast_core::{application::Action, chat::Command};

use super::{change, interact, long_history, preview};
use crate::app::{App, Message};

fn press(app: &mut App, named: Named, modifiers: Modifiers) {
    let _ = app.update(Message::Key(Key::Named(named), modifiers));
}

/// The timeline laid out once, so it knows its height.
fn laid_out(app: &mut App) {
    interact(app, |_| {});
    assert!(app.timeline.height > 0.0, "the timeline has a height");
}

#[test]
fn the_composer_lets_page_keys_through_and_takes_shift_page_down_as_escape() {
    let (mut app, _folder) = preview();
    let mut statuses = Vec::new();
    interact(&mut app, |ui| {
        ui.click(Id::new(crate::composer::COMPOSER))
            .expect("the composer");
        ui.typewrite("draft");
        statuses.push(ui.tap_key(Named::PageUp));
        statuses.push(ui.tap_key(Named::PageDown));
    });
    assert_eq!(statuses, [Status::Ignored, Status::Ignored]);
    assert_eq!(
        app.composer.draft.text(),
        "draft",
        "the text stays as it was"
    );
}

#[test]
fn page_keys_scroll_the_messages_a_view_at_a_time() {
    let (mut app, _folder) = preview();
    long_history(&mut app, 80);
    laid_out(&mut app);
    let page = crate::paging::PAGE * app.timeline.height;
    assert_eq!(app.timeline.from_end, 0.0);
    press(&mut app, Named::PageUp, Modifiers::empty());
    assert!((app.timeline.from_end - page).abs() < 0.5, "a page up");
    assert!(!app.timeline.at_end);
    press(&mut app, Named::PageUp, Modifiers::empty());
    assert!((app.timeline.from_end - 2.0 * page).abs() < 0.5, "two");
    press(&mut app, Named::PageDown, Modifiers::empty());
    press(&mut app, Named::PageDown, Modifiers::empty());
    assert_eq!(app.timeline.from_end, 0.0, "back at the newest");
    assert!(app.timeline.at_end, "which it follows again");
}

#[test]
fn home_and_end_jump_to_the_edges_of_the_timeline() {
    let (mut app, _folder) = preview();
    long_history(&mut app, 80);
    laid_out(&mut app);
    press(&mut app, Named::Home, Modifiers::empty());
    let top = app.timeline.total_height() - app.timeline.height;
    assert!(top > 0.0);
    assert!((app.timeline.from_end - top).abs() < 0.5);
    assert!(!app.timeline.at_end);
    press(&mut app, Named::End, Modifiers::empty());
    assert_eq!(app.timeline.from_end, 0.0);
    assert!(app.timeline.at_end);
}

#[test]
fn empty_composer_lets_home_and_end_through_but_a_draft_keeps_them() {
    let (mut app, _folder) = preview();
    interact(&mut app, |ui| {
        ui.click(Id::new(crate::composer::COMPOSER))
            .expect("the composer");
        assert_eq!(ui.tap_key(Named::Home), Status::Ignored);
        assert_eq!(ui.tap_key(Named::End), Status::Ignored);
        ui.typewrite("draft");
        assert_eq!(ui.tap_key(Named::Home), Status::Captured);
        assert_eq!(ui.tap_key(Named::End), Status::Captured);
    });
}

#[test]
fn end_returns_to_the_present_from_older_history() {
    let (mut app, _folder) = preview();
    long_history(&mut app, 80);
    change(&mut app, |state| state.detached = true);
    let room = app.client.state().selected.clone().expect("a conversation");
    app.client.sent.clear();
    press(&mut app, Named::End, Modifiers::empty());
    assert!(
        app.client
            .sent
            .iter()
            .any(|command| matches!(command, Command::Present(id) if id == &room))
    );
}

#[test]
fn page_keys_step_a_view_through_the_messages_after_ctrl_up() {
    let (mut app, _folder) = preview();
    let items = long_history(&mut app, 80);
    laid_out(&mut app);
    let _ = crate::timeline::keys::step_into_messages(&mut app);
    assert_eq!(app.keyed.as_deref(), Some(items[79].as_str()));
    press(&mut app, Named::PageUp, Modifiers::empty());
    let index = |app: &App| {
        let keyed = app.keyed.clone().expect("a message stepped on");
        items
            .iter()
            .position(|item| *item == keyed)
            .expect("one of them")
    };
    let up = index(&app);
    let page = crate::paging::PAGE * app.timeline.height;
    let tops = &app.timeline.tops;
    assert!(
        tops[79] - tops[up] >= page && tops[79] - tops[up + 1] < page,
        "the message a page up: {up}"
    );
    press(&mut app, Named::PageDown, Modifiers::empty());
    let down = index(&app);
    let tops = &app.timeline.tops;
    assert!(
        tops[down] - tops[up] <= page && tops[down + 1] - tops[up] > page,
        "the message a page down: {down}"
    );
    press(&mut app, Named::PageDown, Modifiers::empty());
    assert_eq!(index(&app), 79, "and no further than the newest");
}

#[test]
fn shift_page_up_jumps_to_the_oldest_unread_message() {
    let (mut app, _folder) = preview();
    let items = long_history(&mut app, 80);
    change(&mut app, |state| {
        state.first_unread = Some(items[10].clone());
        state.caught_up = false;
    });
    let jumps = app.client.state().unread_jump;
    press(&mut app, Named::PageUp, Modifiers::SHIFT);
    assert_eq!(app.client.state().unread_jump, jumps + 1);
}

#[test]
fn escape_and_shift_page_down_mark_the_channel_read() {
    for (named, modifiers) in [
        (Named::Escape, Modifiers::empty()),
        (Named::PageDown, Modifiers::SHIFT),
    ] {
        let (mut app, _folder) = super::server::discord_server(0, |_, _| {});
        app.client.dispatch(Action::Open("discord:10:11".into()));
        let _ = app.sync();
        app.client.sent.clear();
        press(&mut app, named, modifiers);
        let marked: Vec<String> = std::mem::take(&mut app.client.sent)
            .into_iter()
            .filter_map(|command| match command {
                Command::MarkRead { room, .. } => Some(room),
                _ => None,
            })
            .collect();
        assert_eq!(marked, ["discord:10:11"], "{named:?}");
    }
}

#[test]
fn escape_with_nothing_to_close_brings_the_messages_to_the_newest() {
    let (mut app, _folder) = preview();
    long_history(&mut app, 80);
    laid_out(&mut app);
    press(&mut app, Named::PageUp, Modifiers::empty());
    assert!(app.timeline.from_end > 0.0);
    press(&mut app, Named::Escape, Modifiers::empty());
    assert_eq!(app.timeline.from_end, 0.0);
    assert!(app.timeline.at_end);
}
