//! Game Overlay: its window made with the call and gone with it or when
//! turned off, the people it shows only over a game with Yapfast in the
//! background, Display Names and Display Users, and its corners.

use iced::{Point, Settings, Size};
use iced_test::Simulator;
use yapfast_core::{application::Action, chat::Playing, voice};

use super::{change, preview};
use crate::{
    app::App,
    call::overlay::{self, SIZE},
    layout::{OverlayCorner, OverlayShow},
};

/// In the preview's call in Lounge.
fn in_call() -> (App, tempfile::TempDir) {
    let (mut app, folder) = preview();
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
