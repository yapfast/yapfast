//! Game Overlay: opt-in by default, its window made with the call or
//! interactive unlock and gone when unused or turned off, global keybinds
//! (Toggle Game Overlay / Toggle Overlay Lock), opacity clamping, Display Names
//! and Display Users, interactive quick chat without touching the main
//! composer, and its corners.

use iced::{Point, Settings, Size, keyboard};
use iced_test::Simulator;
use yapfast_core::{application::Action, chat::Playing, keybinds::Action as KeybindAction, voice};

use super::{change, preview};
use crate::{
    app::{App, Message},
    call::{
        Event as CallEvent,
        overlay::{self, SIZE},
    },
    layout::{
        DEFAULT_OVERLAY_OPACITY, OVERLAY_OPACITY_MAX, OVERLAY_OPACITY_MIN, OverlayCorner,
        OverlayShow,
    },
};

/// In the preview's call in Lounge, with Game Overlay opted in.
fn in_call() -> (App, tempfile::TempDir) {
    let (mut app, folder) = preview();
    app.layout.prefs.overlay = Some(true);
    app.client.dispatch(Action::SelectRoom("lounge".into()));
    let _ = app.sync();
    assert!(app.client.state().voice.active(), "the preview joins");
    (app, folder)
}

/// What the overlay's window reads.
fn reads(app: &App, text: &str) -> bool {
    let mut ui = Simulator::with_size(Settings::default(), SIZE, overlay::view(app));
    ui.find(text).is_ok()
}

fn playing(app: &mut App) {
    change(app, |state| {
        state.discord_playing = Some(Playing {
            name: "Factorio".into(),
            started_ms: None,
        });
    });
    app.shell.focused = false;
}

fn names(app: &App) -> Vec<String> {
    app.client
        .state()
        .voice
        .participants
        .iter()
        .map(|person| person.user.clone())
        .collect()
}

#[test]
fn the_overlay_is_disabled_by_default() {
    let (mut app, _folder) = preview();
    assert!(!app.layout.prefs.overlay_enabled());
    app.client.dispatch(Action::SelectRoom("lounge".into()));
    let _ = app.sync();
    assert!(app.client.state().voice.active());
    assert!(!overlay::wanted(&app));
    assert!(app.call.overlay.is_none());
    // Keybinds do nothing while Game Overlay is turned off.
    let _ = crate::keybinds::keybinds_told(
        &mut app,
        0,
        crate::keybinds::Told::Toggled(KeybindAction::ToggleOverlayLock),
    );
    assert!(!app.call.overlay_interactive);
    assert!(app.call.overlay.is_none());
}

#[test]
fn the_overlay_comes_with_the_call_and_goes_with_it() {
    let (mut app, _folder) = in_call();
    let id = app.call.overlay.as_ref().expect("made with the call").id;
    assert!(overlay::find(&app, id));
    assert_eq!(app.title(id), overlay::TITLE);
    assert!(overlay::is_theme(&overlay::theme()));
    assert!(!overlay::is_theme(&app.theme()));
    // Turned off, it goes; on again, it's back.
    app.layout.prefs.overlay = Some(false);
    let _ = overlay::sync(&mut app);
    assert!(app.call.overlay.is_none());
    app.layout.prefs.overlay = Some(true);
    let _ = overlay::sync(&mut app);
    assert!(app.call.overlay.is_some());
    // Out of the call, it goes.
    app.client.dispatch(Action::Voice(voice::Command::Leave));
    let _ = app.sync();
    assert!(app.call.overlay.is_none());
}

#[test]
fn the_overlay_shows_the_call_only_over_a_game_with_yapfast_behind() {
    let (mut app, _folder) = in_call();
    let people = names(&app);
    let first = people.first().expect("people in the call").clone();
    // No game: nothing.
    app.shell.focused = false;
    assert!(!overlay::showing(&app));
    assert!(!reads(&app, &first));
    // A game with Yapfast behind it: everyone.
    playing(&mut app);
    assert!(overlay::showing(&app));
    assert!(people.iter().all(|name| reads(&app, name)));
    // Yapfast in front: nothing.
    app.shell.focused = true;
    assert!(!overlay::showing(&app));
    assert!(!reads(&app, &first));
}

#[test]
fn toggle_overlay_keybind_hides_and_restores_hud() {
    let (mut app, _folder) = in_call();
    playing(&mut app);
    assert!(overlay::showing(&app));
    let _ = crate::keybinds::keybinds_told(
        &mut app,
        0,
        crate::keybinds::Told::Toggled(KeybindAction::ToggleOverlay),
    );
    assert!(app.call.overlay_hidden);
    assert!(!overlay::showing(&app));
    let _ = crate::keybinds::keybinds_told(
        &mut app,
        0,
        crate::keybinds::Told::Toggled(KeybindAction::ToggleOverlay),
    );
    assert!(!app.call.overlay_hidden);
    assert!(overlay::showing(&app));
}

#[test]
fn interactive_overlay_sends_messages_and_locks_cleanly() {
    let (mut app, _folder) = preview();
    app.layout.prefs.overlay = Some(true);
    app.shell.focused = false;
    let room = app
        .client
        .state()
        .rooms
        .iter()
        .find(|room| !room.voice && !room.read_only)
        .expect("a writable text channel in preview")
        .id
        .clone();
    app.client.dispatch(Action::SelectRoom(room.clone()));
    app.client
        .dispatch(Action::SetDraft("kept main draft".into()));
    let _ = app.sync();
    // Not in a call: no overlay window until unlocked interactively.
    assert!(!app.client.state().voice.active());
    assert!(app.call.overlay.is_none());

    // Unlock via ToggleOverlayLock keybind: window opens and shows quick chat.
    let _ = crate::keybinds::keybinds_told(
        &mut app,
        0,
        crate::keybinds::Told::Toggled(KeybindAction::ToggleOverlayLock),
    );
    assert!(app.call.overlay_interactive);
    assert!(overlay::showing(&app));
    assert!(app.call.overlay.is_some());

    // Type and send from the overlay quick chat without clobbering the main draft.
    let _ = app.update(Message::Call(CallEvent::OverlayDraft("gg wp".into())));
    let _ = app.update(Message::Call(CallEvent::OverlaySend));
    assert!(app.call.overlay_draft.is_empty());
    assert!(
        app.client
            .state()
            .messages
            .iter()
            .any(|msg| msg.body == "gg wp"),
        "overlay quick chat sent message to selected channel"
    );
    assert_eq!(
        app.client.state().draft_in(&room),
        "kept main draft",
        "main composer draft stays untouched"
    );
    assert!(reads(&app, "gg wp"));

    // Escape locks interactive mode, clears any draft, and closes the window
    // since we aren't in a call.
    let _ = app.update(Message::Call(CallEvent::OverlayDraft("unsent".into())));
    let _ = app.update(Message::Key(
        keyboard::Key::Named(keyboard::key::Named::Escape),
        keyboard::Modifiers::empty(),
    ));
    assert!(!app.call.overlay_interactive);
    assert!(app.call.overlay_draft.is_empty());
    assert!(app.call.overlay.is_none());
}

#[test]
fn overlay_opacity_defaults_and_clamps() {
    let (mut app, _folder) = preview();
    assert_eq!(app.layout.prefs.overlay_opacity(), DEFAULT_OVERLAY_OPACITY);
    assert!((overlay::opacity_alpha(&app) - 0.85).abs() < 0.001);

    app.layout.prefs.overlay_opacity = Some(5);
    assert_eq!(app.layout.prefs.overlay_opacity(), OVERLAY_OPACITY_MIN);

    app.layout.prefs.overlay_opacity = Some(250);
    assert_eq!(app.layout.prefs.overlay_opacity(), OVERLAY_OPACITY_MAX);
    assert!((overlay::opacity_alpha(&app) - 1.0).abs() < 0.001);
}

#[test]
fn display_names_and_users_follow_who_speaks() {
    let (mut app, _folder) = in_call();
    playing(&mut app);
    let people = names(&app);
    let first = people[0].clone();
    change(&mut app, |state| {
        for person in &mut state.voice.participants {
            person.speaking = false;
        }
        let person = &mut state.voice.participants[0];
        person.speaking = true;
        person.muted = false;
        person.connected = true;
    });
    let quiet = people.iter().skip(1).find(|name| **name != first).cloned();
    // Names only while speaking: the speaker's alone.
    app.layout.prefs.overlay_names = OverlayShow::Speaking;
    assert!(reads(&app, &first));
    if let Some(quiet) = &quiet {
        assert!(!reads(&app, quiet));
    }
    // No names at all.
    app.layout.prefs.overlay_names = OverlayShow::Never;
    assert!(!reads(&app, &first));
    // Names always, people only while speaking.
    app.layout.prefs.overlay_names = OverlayShow::Always;
    app.layout.prefs.overlay_users = OverlayShow::Speaking;
    let shown = overlay::shown_people(&app);
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].user, first);
}

#[test]
fn streaming_and_stream_watchers_show_on_the_overlay() {
    let (mut app, _folder) = in_call();
    playing(&mut app);
    let streamer_id = "streamer-1".to_owned();
    let watcher_id = "watcher-2".to_owned();
    let watcher_name = "Bob".to_owned();
    change(&mut app, |state| {
        let base = state.voice.participants[0].clone();
        state.voice.participants.push(voice::Participant {
            id: streamer_id.clone(),
            user: "Alice".into(),
            person: streamer_id.clone(),
            local: false,
            muted: true,
            deafened: false,
            streaming: true,
            connected: true,
            speaking: false,
            ..base.clone()
        });
        state.voice.participants.push(voice::Participant {
            id: watcher_id.clone(),
            user: watcher_name.clone(),
            person: watcher_id.clone(),
            local: false,
            muted: false,
            deafened: true,
            streaming: false,
            connected: true,
            speaking: false,
            ..base
        });
        state.voice.watching.push(voice::Watching {
            user: streamer_id.clone(),
            name: "Alice".into(),
            opening: false,
            frames: None,
            viewers: vec![streamer_id.clone(), watcher_id.clone()],
        });
    });

    let voice = &app.client.state().voice;
    let streamer = voice
        .participants
        .iter()
        .find(|person| person.id == streamer_id)
        .unwrap();
    let watcher = voice
        .participants
        .iter()
        .find(|person| person.id == watcher_id)
        .unwrap();
    assert!(overlay::is_streaming(voice, streamer));
    assert_eq!(overlay::stream_viewer_count(voice, streamer), 1);
    assert!(!overlay::is_watching_stream(voice, streamer));
    assert!(overlay::is_watching_stream(voice, watcher));
    assert_eq!(overlay::stream_watchers(voice), vec![watcher_name.as_str()]);

    assert!(reads(&app, "LIVE"));
    assert!(reads(&app, "Watching: Bob"));

    // Even when Display Users is "Only while speaking" and nobody speaks,
    // active stream watchers remain listed.
    change(&mut app, |state| {
        for person in &mut state.voice.participants {
            person.speaking = false;
        }
    });
    app.layout.prefs.overlay_users = OverlayShow::Speaking;
    assert!(reads(&app, "Watching: Bob"));
}

#[test]
fn each_corner_keeps_the_window_on_the_screen_with_a_margin() {
    let screen = Size::new(1920.0, 1080.0);
    let at = |corner| overlay::place(corner, screen);
    assert_eq!(at(OverlayCorner::TopLeft), Point::new(16.0, 16.0));
    assert_eq!(
        at(OverlayCorner::TopRight),
        Point::new(1920.0 - SIZE.width - 16.0, 16.0)
    );
    assert_eq!(
        at(OverlayCorner::BottomLeft),
        Point::new(16.0, 1080.0 - SIZE.height - 16.0)
    );
    assert_eq!(
        at(OverlayCorner::BottomRight),
        Point::new(1920.0 - SIZE.width - 16.0, 1080.0 - SIZE.height - 16.0)
    );
    // A screen smaller than the window: at its edge.
    assert_eq!(
        overlay::place(OverlayCorner::BottomRight, Size::new(200.0, 200.0)),
        Point::ORIGIN
    );
}
