//! The Game Overlay: opened and closed, what stays over a game, dragging and
//! what's kept of it, new messages, its shortcut, and answering from it.

use iced::{Point, Settings, Size};
use iced_test::Simulator;
use yapfast_core::keybinds::Action as Keybind;

use super::calls::in_call;
use crate::{
    app::{App, Message},
    desktop::Front,
    overlay::{self, Event, Hold, Part},
};

const MONITOR: Size = Size::new(1920.0, 1080.0);

fn send(app: &mut App, event: Event) {
    let _ = app.update(Message::Overlay(event));
}

/// In a call with the overlay on, a game in front.
fn playing() -> (App, tempfile::TempDir) {
    let (mut app, folder, _) = in_call();
    app.layout.overlay.on = true;
    send(&mut app, Event::Front(Some(game("steam_app_1"))));
    (app, folder)
}

fn game(id: &str) -> Front {
    Front {
        id: id.to_owned(),
        name: "A game".to_owned(),
        game: true,
    }
}

/// Whether the overlay's surface has `text`.
fn has(app: &mut App, text: &str) -> bool {
    let id = overlay::laid_out(app, MONITOR);
    let view = overlay::view(app, id);
    Simulator::with_size(Settings::default(), MONITOR, view)
        .find(text)
        .is_ok()
}

fn someone(app: &App) -> String {
    let voice = &app.client.state().voice;
    voice.participants[0].user.clone()
}

#[test]
fn it_opens_only_once_turned_on() {
    let (mut app, _folder, _) = in_call();
    send(&mut app, Event::Toggle);
    assert!(!app.overlay.open);
    app.layout.overlay.on = true;
    send(&mut app, Event::Toggle);
    assert!(app.overlay.open);
    assert!(has(&mut app, "Lounge"), "the call's name over its people");
    let name = someone(&app);
    assert!(has(&mut app, &name));
    send(&mut app, Event::Escape);
    assert!(!app.overlay.open);
}

#[test]
fn only_a_game_in_front_has_pinned_widgets() {
    let (mut app, _folder) = playing();
    assert!(app.overlay.shown(), "the voice list is pinned at first");
    let name = someone(&app);
    assert!(has(&mut app, &name));
    assert!(!has(&mut app, "Lounge"), "no header over a game");
    send(
        &mut app,
        Event::Front(Some(Front {
            game: false,
            ..game("kitty")
        })),
    );
    assert!(!app.overlay.shown());
    send(&mut app, Event::Front(Some(game("steam_app_1"))));
    assert!(app.overlay.shown());
    // Turned off for that game, and only that one.
    app.layout.overlay.games[0].off = true;
    send(&mut app, Event::Front(Some(game("steam_app_1"))));
    assert!(!app.overlay.shown());
    send(&mut app, Event::Front(Some(game("steam_app_2"))));
    assert!(app.overlay.shown());
    send(&mut app, Event::Pin(Part::Voice));
    assert!(!app.overlay.shown(), "nothing is pinned");
}

#[test]
fn the_voice_list_starts_halfway_down_and_covers_nothing() {
    let kept = overlay::Kept::default();
    for monitor in [MONITOR, Size::new(2560.0, 1440.0), Size::new(1366.0, 768.0)] {
        let voice = kept.place(Part::Voice, monitor);
        assert!((voice.y - monitor.height / 2.0).abs() <= 1.0);
        assert!(!voice.intersects(&kept.place(Part::Chat, monitor)));
    }
}

#[test]
fn a_dragged_widget_stays_on_the_monitor_and_is_kept() {
    let (mut app, _folder) = playing();
    send(&mut app, Event::Toggle);
    overlay::laid_out(&mut app, MONITOR);
    let place = |app: &App| app.layout.overlay.place(Part::Voice, MONITOR);
    let start = place(&app);
    let drag = |app: &mut App, hold, to: Point| {
        send(app, Event::Grab(Part::Voice, hold));
        send(app, Event::Drag(Point::new(100.0, 100.0)));
        send(app, Event::Drag(to));
        send(app, Event::Drop);
    };
    drag(&mut app, Hold::Move, Point::new(400.0, 160.0));
    let moved = place(&app);
    assert_eq!(moved.x - start.x, 300.0);
    assert_eq!(moved.y - start.y, 60.0);
    assert_eq!(moved.size(), start.size());
    drag(&mut app, Hold::Move, Point::new(-5000.0, 9000.0));
    let edge = place(&app);
    assert!(edge.x >= 0.0 && edge.y + edge.height <= MONITOR.height);
    drag(&mut app, Hold::Resize, Point::new(160.0, 60.0));
    assert!(place(&app).width > edge.width);
    // Another size of monitor has places of its own.
    let other = Size::new(2560.0, 1440.0);
    assert_eq!(
        app.layout.overlay.place(Part::Voice, other).size(),
        start.size()
    );
    let kept = serde_json::to_string(&app.layout.overlay).unwrap();
    let read: overlay::Kept = serde_json::from_str(&kept).unwrap();
    assert_eq!(read.place(Part::Voice, MONITOR), place(&app));
}

#[test]
fn a_right_click_opens_the_menu_where_the_widget_was_dragged() {
    let (mut app, _folder) = playing();
    send(&mut app, Event::Toggle);
    let id = overlay::laid_out(&mut app, MONITOR);
    send(&mut app, Event::Grab(Part::Voice, Hold::Move));
    send(&mut app, Event::Drag(Point::new(100.0, 100.0)));
    send(&mut app, Event::Drag(Point::new(900.0, 400.0)));
    send(&mut app, Event::Drop);
    let name = "Someone else";
    super::change(&mut app, |state| {
        let mut other = state.voice.participants[0].clone();
        (other.id, other.person) = ("other".into(), "other".into());
        (other.user, other.local) = (name.into(), false);
        state.voice.participants.push(other);
    });
    let sent: Vec<Message> = {
        let view = overlay::view(&app, id);
        let mut ui = Simulator::with_size(Settings::default(), MONITOR, view);
        super::right_click(&mut ui, name);
        ui.into_messages().collect()
    };
    for message in sent {
        let _ = app.update(message);
    }
    let menu = app.win.menu.as_ref().expect("their menu");
    assert!(menu.at.x > 800.0 && menu.at.y > 300.0, "{:?}", menu.at);
}

#[test]
fn the_widget_held_last_is_over_the_others() {
    let (mut app, _folder) = playing();
    send(&mut app, Event::Toggle);
    let last = |app: &App| overlay::parts(app).last().copied();
    send(&mut app, Event::Show(Part::Sounds));
    assert_eq!(last(&app), Some(Part::Sounds));
    send(&mut app, Event::Grab(Part::Voice, Hold::Move));
    send(&mut app, Event::Drop);
    assert_eq!(last(&app), Some(Part::Voice));
}

#[test]
fn a_camera_turned_off_leaves_the_game_alone() {
    let (mut app, _folder) = playing();
    let person = app.client.state().voice.participants[0].id.clone();
    super::change(&mut app, |state| state.voice.participants[0].video = None);
    send(&mut app, Event::Tile(crate::call::Focus::Person(person)));
    assert!(!overlay::parts(&app).contains(&Part::Tile(0)));
    send(&mut app, Event::Toggle);
    assert!(overlay::parts(&app).contains(&Part::Tile(0)));
}

#[test]
fn its_shortcut_is_given_once() {
    let (mut app, _folder, _) = in_call();
    let bound = |app: &App| {
        let binds = app.layout.keybinds.iter();
        binds
            .filter(|bind| bind.action == Keybind::ToggleOverlay)
            .map(|bind| bind.keys.as_ref().unwrap().name())
            .collect::<Vec<_>>()
    };
    super::settings::open(&mut app, crate::settings::Section::Overlay);
    assert!(!super::present(&app, "Open it with"));
    for _ in 0..2 {
        let pref = crate::settings::Pref::Overlay(true);
        let _ = app.update(crate::app::settings(crate::settings::Event::Pref(pref)));
    }
    assert_eq!(bound(&app), ["Shift + `"]);
    assert!(super::present(&app, "Open it with"));
    assert!(super::present(&app, "Shift + `"));
}

#[test]
fn the_chat_offers_conversations_and_sends_what_is_written() {
    let (mut app, _folder) = playing();
    send(&mut app, Event::Toggle);
    send(&mut app, Event::Choose);
    let direct = app
        .client
        .state()
        .rooms
        .iter()
        .find(|room| room.direct && !room.locked)
        .map(|room| (room.id.clone(), room.name.clone()))
        .expect("the preview has a DM");
    assert!(has(&mut app, &direct.1));
    send(&mut app, Event::Chosen(direct.0.clone()));
    assert_eq!(app.client.state().selected.as_ref(), Some(&direct.0));
    send(&mut app, Event::Draft("on my way".into()));
    send(&mut app, Event::Send);
    assert!(app.overlay.draft.is_empty());
    let last = app.client.state().messages.last().unwrap();
    assert_eq!(last.body, "on my way");
    assert!(has(&mut app, "on my way"));
}
