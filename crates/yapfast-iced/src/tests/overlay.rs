//! The Game Overlay: opened and closed, what stays over a game, dragging and
//! what's kept of it, new messages, its shortcut, answering from it, and the
//! conversations, friends and menus on it.

use iced::{Point, Settings, Size};
use iced_test::Simulator;
use yapfast_core::keybinds::Action as Keybind;

use super::calls::in_call;
use crate::{
    app::{App, Message},
    desktop::Front,
    overlay::{self, Corner, Event, Hold, Part},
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
    send(&mut app, Event::Front(Some(game("steam_app_1"))));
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
fn it_opens_only_over_a_game_unless_told_otherwise() {
    let (mut app, _folder) = playing();
    let kitty = || {
        Event::Front(Some(Front {
            game: false,
            ..game("kitty")
        }))
    };
    send(&mut app, kitty());
    send(&mut app, Event::Toggle);
    assert!(!app.overlay.open, "a terminal is in front");
    send(&mut app, Event::Front(Some(game("steam_app_1"))));
    send(&mut app, Event::Toggle);
    assert!(app.overlay.open);
    // Some desktops say no window is in front while it has the keyboard.
    send(&mut app, Event::Front(Some(Front::default())));
    assert!(app.overlay.open);
    send(&mut app, kitty());
    assert!(!app.overlay.open, "the game was left");
    // Nor over a game it's turned off for.
    app.layout.overlay.games[0].off = true;
    send(&mut app, Event::Front(Some(game("steam_app_1"))));
    send(&mut app, Event::Toggle);
    assert!(!app.overlay.open);
    super::settings::open(&mut app, crate::settings::Section::Overlay);
    assert!(super::present(&app, "Only open over a game"));
    let _ = app.update(crate::app::settings(crate::settings::Event::Pref(
        crate::settings::Pref::OverlayGamesOnly(false),
    )));
    send(&mut app, kitty());
    send(&mut app, Event::Toggle);
    assert!(app.overlay.open);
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
        assert!(!voice.intersects(&kept.place(Part::Notices, monitor)));
        assert!(kept.place(Part::Notices, monitor).x < 100.0, "at the left");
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
    drag(
        &mut app,
        Hold::Resize(Corner::new(false, false)),
        Point::new(160.0, 60.0),
    );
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

/// Presses the surface at `at` and moves the pointer `by`, as one would.
fn pull(app: &mut App, at: Point, by: iced::Vector) {
    let id = overlay::laid_out(app, MONITOR);
    let sent: Vec<Message> = {
        let view = overlay::view(app, id);
        let mut ui = Simulator::with_size(Settings::default(), MONITOR, view);
        ui.point_at(at);
        let press = iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left);
        let _ = ui.simulate([iced::Event::Mouse(press)]);
        ui.into_messages().collect()
    };
    for message in sent {
        let _ = app.update(message);
    }
    send(app, Event::Drag(at));
    send(app, Event::Drag(at + by));
    send(app, Event::Drop);
}

#[test]
fn a_stream_grows_from_the_corner_with_room() {
    let (mut app, _folder) = playing();
    streamer(&mut app);
    send(&mut app, Event::Toggle);
    overlay::laid_out(&mut app, MONITOR);
    let place = |app: &App| app.layout.overlay.place(Part::Tile(0), MONITOR);
    let was = place(&app);
    assert!(was.x + was.width > MONITOR.width - 20.0, "at the edge");
    let corner = was.position() + iced::Vector::new(6.0, 6.0);
    pull(&mut app, corner, iced::Vector::new(-160.0, -90.0));
    let now = place(&app);
    // As near as its shape lets it.
    assert!((now.width - was.width - 160.0).abs() < 1.0);
    assert!((now.x + now.width - was.x - was.width).abs() < 0.01);
    assert!((now.y + now.height - was.y - was.height).abs() < 0.01);
}

#[test]
fn a_widgets_empty_room_drags_it() {
    let (mut app, _folder) = playing();
    send(&mut app, Event::Toggle);
    overlay::laid_out(&mut app, MONITOR);
    let by = iced::Vector::new(200.0, 120.0);
    for part in [Part::Notices, Part::Friends] {
        let place = |app: &App| app.layout.overlay.place(part, MONITOR);
        // Friends go left, where there's room.
        let by = if part == Part::Friends { by * -1.0 } else { by };
        let was = place(&app);
        let low = Point::new(was.center_x(), was.y + was.height - 24.0);
        pull(&mut app, low, by);
        let now = place(&app);
        assert!((now.x - was.x - by.x).abs() <= 10.0, "{part:?} {now:?}");
        assert_eq!(now.size(), was.size());
        assert_ne!(now.position(), was.position());
    }
    // What's pressed in it still does what it does.
    let was = app.layout.overlay.place(Part::Friends, MONITOR);
    let search = drawn(&mut app, "Search friends").center();
    pull(&mut app, search, by);
    assert_eq!(app.layout.overlay.place(Part::Friends, MONITOR), was);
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

/// Asked to cover the monitor, the surface keeps its room for a moment.
#[test]
fn what_is_pinned_stays_in_place_while_the_surface_grows() {
    let (mut app, _folder) = playing();
    let name = someone(&app);
    let mut friends = app.layout.overlay.place(Part::Friends, MONITOR);
    send(&mut app, Event::Toggle);
    overlay::laid_out(&mut app, MONITOR);
    // Where the smaller surface would have them too.
    send(&mut app, Event::Grab(Part::Friends, Hold::Move));
    send(&mut app, Event::Drag(Point::new(friends.x, 0.0)));
    send(&mut app, Event::Drag(Point::new(0.0, 0.0)));
    send(&mut app, Event::Drop);
    friends = app.layout.overlay.place(Part::Friends, MONITOR);
    assert!(friends.x + friends.width < 600.0);
    let id = overlay::laid_out(&mut app, MONITOR);
    let at = |app: &App, size, text: &str| {
        let view = overlay::view(app, id);
        let mut ui = Simulator::with_size(Settings::default(), size, view);
        ui.find(text).ok().and_then(|found| found.visible_bounds())
    };
    let small = Size::new(600.0, 1000.0);
    assert!(at(&app, MONITOR, "Search friends").is_some());
    assert!(at(&app, small, "Search friends").is_none(), "not yet");
    let kept = at(&app, small, &name).expect("it's pinned");
    let open = at(&app, MONITOR, &name).expect("it shows");
    assert_eq!(kept.position(), open.position());
}

/// Where a text on the overlay is drawn.
fn drawn(app: &mut App, text: &str) -> iced::Rectangle {
    let id = overlay::laid_out(app, MONITOR);
    let view = overlay::view(app, id);
    let mut ui = Simulator::with_size(Settings::default(), MONITOR, view);
    ui.find(text)
        .expect("it shows")
        .visible_bounds()
        .expect("it is in view")
}

#[test]
fn the_chat_draws_messages_by_the_display_setting() {
    let (mut app, _folder) = playing();
    let room = direct(&app)[0].clone();
    open(&mut app, &room);
    send(&mut app, Event::Toggle);
    send(&mut app, Event::Draft("on my way".into()));
    send(&mut app, Event::Send);
    // The only message, so its author's name shows once.
    super::change(&mut app, |state| {
        let messages = std::sync::Arc::make_mut(&mut state.messages);
        let mut sent = messages.pop().expect("it was sent");
        std::sync::Arc::make_mut(&mut sent).author = "Somebody here".into();
        *messages = vec![sent];
    });
    let _ = app.sync();
    let apart = |app: &mut App| {
        let (name, body) = (drawn(app, "Somebody here"), drawn(app, "on my way"));
        (body.y - name.y).abs()
    };
    assert!(apart(&mut app) > 10.0, "the name is over the words");
    app.layout.prefs.message_display_compact = true;
    let _ = app.sync();
    assert!(apart(&mut app) < 10.0, "the name is beside the words");
}

/// Someone in the call who's live.
fn streamer(app: &mut App) -> String {
    super::change(app, |state| {
        let mut other = state.voice.participants[0].clone();
        (other.id, other.person) = ("other".into(), "other".into());
        (other.user, other.local) = ("Someone else".into(), false);
        other.streaming = true;
        state.voice.participants.push(other);
    });
    overlay::call_changed(app);
    "other".to_owned()
}

fn watched(app: &mut App, watching: bool) {
    super::change(app, |state| {
        state.voice.watching.clear();
        if watching {
            state.voice.watching.push(yapfast_core::voice::Watching {
                user: "other".into(),
                name: "Someone else".into(),
                opening: false,
                frames: None,
                viewers: vec![],
            });
        }
    });
    overlay::call_changed(app);
}

#[test]
fn a_stream_is_watched_from_its_card_and_stays_only_when_pinned() {
    let (mut app, _folder) = playing();
    let user = streamer(&mut app);
    let tile = Part::Tile(0);
    let shows = |app: &App| overlay::parts(app).contains(&tile);
    assert!(!shows(&app), "no card over the game");
    send(&mut app, Event::Toggle);
    assert!(shows(&app) && has(&mut app, "Watch stream"));
    send(&mut app, Event::Watch(user));
    watched(&mut app, true);
    assert!(shows(&app) && !has(&mut app, "Watch stream"));
    send(&mut app, Event::Toggle);
    assert!(!shows(&app), "not over the game unless pinned");
    send(&mut app, Event::Toggle);
    send(&mut app, Event::Pin(tile));
    send(&mut app, Event::Toggle);
    assert!(shows(&app), "pinned");
    // Not watched any more, it's a card again, even pinned.
    watched(&mut app, false);
    assert!(!shows(&app));
    send(&mut app, Event::Toggle);
    assert!(has(&mut app, "Watch stream"));
    super::change(&mut app, |state| {
        state.voice.participants.retain(|person| person.local);
    });
    overlay::call_changed(&mut app);
    assert!(app.overlay.tiles.is_empty(), "it ended");
}

#[test]
fn the_first_streams_are_under_the_friends_and_apart() {
    let kept = overlay::Kept::default();
    for monitor in [MONITOR, Size::new(2560.0, 1440.0), Size::new(1366.0, 768.0)] {
        let friends = kept.place(Part::Friends, monitor);
        let tiles = [0, 1, 2, 3].map(|number| kept.place(Part::Tile(number), monitor));
        for (at, tile) in tiles.iter().enumerate() {
            assert!(!tile.intersects(&friends), "{monitor:?} {at}");
            assert!(tiles[..at].iter().all(|other| !other.intersects(tile)));
        }
        assert!(tiles[0].y + tiles[0].height > monitor.height - 20.0);
    }
}

fn open(app: &mut App, room: &str) {
    let open = yapfast_core::application::Action::OpenChat(room.to_owned());
    app.client.dispatch(open);
    let _ = app.sync();
}

fn direct(app: &App) -> Vec<String> {
    let rooms = app.client.state().rooms.iter();
    rooms
        .filter(|room| room.direct && !room.locked)
        .map(|room| room.id.clone())
        .collect()
}

#[test]
fn ctrl_tab_goes_through_the_last_conversations_and_back() {
    let (mut app, _folder) = playing();
    let rooms = direct(&app);
    app.layout.overlay.recent.clear();
    for room in &rooms[..3] {
        open(&mut app, room);
    }
    let kept = app.layout.overlay.recent.clone();
    assert_eq!(kept[..3], [2, 1, 0].map(|at: usize| rooms[at].clone()));
    send(&mut app, Event::Toggle);
    let cycle = |app: &mut App, back| {
        send(app, Event::Cycle { back });
        app.client.state().selected.clone().unwrap()
    };
    assert_eq!(cycle(&mut app, false), rooms[1]);
    assert_eq!(cycle(&mut app, false), rooms[0], "the order holds");
    assert_eq!(cycle(&mut app, true), rooms[1]);
    // Closed, the one open is the latest.
    send(&mut app, Event::Toggle);
    assert_eq!(app.layout.overlay.recent[0], rooms[1]);
    assert_eq!(app.layout.overlay.recent.len(), kept.len());
}

#[test]
fn a_server_has_one_conversation_on_the_strip() {
    let (mut app, _folder) = playing();
    app.layout.overlay.recent.clear();
    let channels = app.client.state().servers[0].channels.clone();
    for room in &channels[..2] {
        open(&mut app, room);
    }
    assert_eq!(app.layout.overlay.recent, [channels[1].clone()]);
}

#[test]
fn a_dm_that_comes_joins_the_strip() {
    let (mut app, _folder) = playing();
    let rooms = direct(&app);
    app.layout.overlay.recent = vec![rooms[0].clone()];
    let mut alert = yapfast_core::chat::Alert {
        room: rooms[1].clone(),
        title: "Someone".into(),
        body: "hey".into(),
        picture: None,
        call: false,
        mention: false,
        quiet: false,
        volume: None,
        plugin: None,
    };
    overlay::pinged(&mut app, &alert);
    assert_eq!(app.layout.overlay.recent[0], rooms[1]);
    // A channel's message that mentions nobody doesn't.
    alert.room = app.client.state().servers[0].channels[0].clone();
    overlay::pinged(&mut app, &alert);
    assert_eq!(app.layout.overlay.recent.len(), 2);
}

#[test]
fn notifications_have_a_box_to_drag_while_open() {
    let (mut app, _folder) = playing();
    assert!(!overlay::parts(&app).contains(&Part::Notices));
    send(&mut app, Event::Toggle);
    assert!(overlay::parts(&app).contains(&Part::Notices));
    assert!(has(&mut app, "Notifications"));
    send(&mut app, Event::Show(Part::Notices));
    assert!(!app.layout.overlay.messages, "closed, none show");
    assert!(!overlay::parts(&app).contains(&Part::Notices));
}

#[test]
fn the_friends_are_searched_and_written_to() {
    let (mut app, _folder) = playing();
    let (user, room) = {
        let state = app.client.state();
        let room = state.rooms.iter().find(|room| room.direct).unwrap();
        ("77".to_owned(), room.id.clone())
    };
    super::change(&mut app, |state| {
        let friend = |id: &str, name: &str, presence| yapfast_core::chat::Friend {
            id: id.into(),
            name: name.into(),
            nickname: None,
            avatar: None,
            decoration: None,
            presence: Some(presence),
            activity: None,
            activities: Default::default(),
            since: None,
            style: None,
        };
        use yapfast_core::chat::Presence;
        state.friends = vec![
            friend("77", "Robin", Presence::Online),
            friend("78", "Alexis", Presence::Offline),
        ];
        let rooms = state.rooms.iter().map(|listed| {
            let mut listed = (**listed).clone();
            if listed.id == room {
                listed.person = Some("77".into());
            }
            std::sync::Arc::new(listed)
        });
        state.rooms = rooms.collect();
    });
    send(&mut app, Event::Toggle);
    assert!(has(&mut app, "Robin"));
    assert!(!has(&mut app, "Alexis"), "offline");
    send(&mut app, Event::Filter("alex".into()));
    assert!(has(&mut app, "Alexis"));
    assert!(!has(&mut app, "Robin"));
    send(&mut app, Event::Show(Part::Chat));
    send(&mut app, Event::Write(user));
    assert_eq!(app.client.state().selected, Some(room));
    assert!(app.layout.overlay.left(Part::Chat).shown);
}

#[test]
fn a_device_menu_opens_on_it_and_escape_closes_that_first() {
    let (mut app, _folder) = playing();
    super::change(&mut app, |state| {
        state.voice.speakers = vec![yapfast_core::voice::Device {
            id: "one".into(),
            name: "Headset".into(),
        }];
    });
    send(&mut app, Event::Toggle);
    send(&mut app, Event::Menu(crate::call::Popup::Output));
    assert!(has(&mut app, "Headset"));
    send(&mut app, Event::Escape);
    assert_eq!(app.call.popup, None);
    assert!(app.overlay.open);
    send(&mut app, Event::Escape);
    assert!(!app.overlay.open);
}

#[test]
fn going_live_leaves_the_overlay_open() {
    let (mut app, _folder) = playing();
    send(&mut app, Event::Toggle);
    send(&mut app, Event::Share);
    assert!(app.overlay.open);
    assert_eq!(app.call.popup, None, "no menu to go through");
}

#[test]
fn the_accounts_banner_moves_only_while_the_overlay_is_open() {
    let (mut app, _folder) = playing();
    super::change(&mut app, |state| {
        state.account_profile = Some(std::sync::Arc::new(yapfast_core::chat::Profile {
            banner: Some("https://cdn.example/banners/1/a_moves.png?size=480".into()),
            ..Default::default()
        }));
    });
    let moving = "https://cdn.example/banners/1/a_moves.gif?size=480".to_owned();
    app.shell.focused = false;
    send(&mut app, Event::Toggle);
    assert!(overlay::wanted(&app).contains(&moving));
    send(&mut app, Event::Toggle);
    assert!(!overlay::wanted(&app).contains(&moving));
}

#[test]
fn voice_scale_resizes_the_voice_list_and_clamps() {
    let (mut app, _folder) = playing();
    super::settings::open(&mut app, crate::settings::Section::Overlay);
    let base = overlay::place_of_for_test(&app, Part::Voice, MONITOR).height;
    let _ = app.update(crate::app::settings(crate::settings::Event::Pref(
        crate::settings::Pref::OverlayVoiceScale(60, true),
    )));
    assert_eq!(app.layout.overlay.voice_scale, 60);
    let smaller = overlay::place_of_for_test(&app, Part::Voice, MONITOR).height;
    assert!(smaller < base, "{smaller} should be smaller than {base}");
    let _ = app.update(crate::app::settings(crate::settings::Event::Pref(
        crate::settings::Pref::OverlayVoiceScale(10, true),
    )));
    assert_eq!(app.layout.overlay.voice_scale, overlay::VOICE_SCALE_LEAST);
    let _ = app.update(crate::app::settings(crate::settings::Event::Pref(
        crate::settings::Pref::OverlayVoiceScale(250, true),
    )));
    assert_eq!(app.layout.overlay.voice_scale, overlay::VOICE_SCALE_MOST);
}

#[test]
fn voice_anchoring_follows_top_bottom_and_left_right_placement() {
    let top_left = iced::Rectangle::new(Point::new(16.0, 40.0), Size::new(260.0, 120.0));
    let bottom_right = iced::Rectangle::new(Point::new(1600.0, 900.0), Size::new(260.0, 120.0));
    assert!(!overlay::voice_bottom_for_test(top_left, MONITOR));
    assert!(!overlay::voice_right_for_test(top_left, MONITOR));
    assert!(overlay::voice_bottom_for_test(bottom_right, MONITOR));
    assert!(overlay::voice_right_for_test(bottom_right, MONITOR));

    // Bottom-placed speaking-only list renders cleanly over a game.
    let (mut app, _folder) = playing();
    app.layout.overlay.speaking_only = true;
    app.layout.overlay.places.insert(
        "1920x1080".into(),
        std::collections::BTreeMap::from([("voice".into(), [1600.0, 900.0, 260.0, 120.0])]),
    );
    super::change(&mut app, |state| {
        if let Some(first) = state.voice.participants.first_mut() {
            first.speaking = true;
        }
    });
    let name = someone(&app);
    assert!(has(&mut app, &name));
}

#[test]
fn chat_chooser_browses_every_server_and_searches_all_channels() {
    let (mut app, _folder) = playing();
    let (server_id, server_name, read_channel_id, read_channel_name) = {
        let state = app.client.state();
        let server = &state.servers[0];
        let channel = server
            .channels
            .iter()
            .filter_map(|id| state.rooms.iter().find(|r| &r.id == id))
            .find(|room| !room.locked && !room.forum && !room.request)
            .unwrap();
        (
            server.id.clone(),
            server.name.clone(),
            channel.id.clone(),
            channel.name.clone(),
        )
    };
    // Mark channel completely read and unmentioned.
    super::change(&mut app, |state| {
        let rooms = state.rooms.iter().map(|room| {
            let mut copy = (**room).clone();
            if copy.id == read_channel_id {
                copy.unread = 0;
                copy.mentions = 0;
            }
            std::sync::Arc::new(copy)
        });
        state.rooms = rooms.collect();
    });
    send(&mut app, Event::Toggle);
    send(&mut app, Event::Choose);
    assert!(has(&mut app, &server_name), "all servers listed in chooser");
    send(&mut app, Event::Server(Some(server_id)));
    assert!(
        has(&mut app, &read_channel_name),
        "browsing a server shows its read channels too"
    );
    send(&mut app, Event::Server(None));
    send(&mut app, Event::ChatFilter(read_channel_name.clone()));
    assert!(
        has(&mut app, &read_channel_name),
        "searching finds read server channels"
    );
    send(&mut app, Event::Chosen(read_channel_id.clone()));
    assert_eq!(app.client.state().selected, Some(read_channel_id));
    assert!(!app.overlay.choosing);
}
