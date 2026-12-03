//! A person's row under a voice channel, with a plugin's badge on it, in a
//! sidebar dragged narrow: what follows the name gives way, and the row's
//! own marks (LIVE, the mic) keep their room.

use super::*;
use std::sync::Arc;
use yapfast_core::chat::{ServerTag, VoicePerson};
use yapfast_core::plugins::slots::{Badge, RowMark};

const NAME: &str = "Candyfloss Kawaiiverse";

/// The Party voice channel with one person in it: a long name, a server
/// tag, a screen share and a mic mark, and a plugin's timer badge on them.
fn party(width: f32, badge: bool) -> (App, [tempfile::TempDir; 2]) {
    let (mut app, data) = preview();
    let source = folder_plugin();
    load(&mut app, source.path());
    super::super::change(&mut app, |state| {
        let party = state
            .rooms
            .iter_mut()
            .find(|room| room.id == "party-voice")
            .expect("the preview's Party");
        Arc::make_mut(party).people = vec![VoicePerson {
            id: "candy".into(),
            name: NAME.into(),
            muted: true,
            streaming: true,
            tag: Some(ServerTag {
                text: "kawaii".into(),
                badge: None,
                guild: None,
            }),
            ..Default::default()
        }];
    });
    if badge {
        let slots = app.client.app.state.plugin_slots.as_mut().expect("slots");
        assert!(slots.mark_row(
            PLUGIN,
            "party-voice",
            Some("candy"),
            Some(RowMark {
                badges: vec![
                    Badge::parse(&serde_json::json!({ "text": "01:23:45" })).expect("badge")
                ],
                ..RowMark::default()
            }),
        ));
    }
    app.layout.sidebar_width = Some(width);
    app.client
        .dispatch(yapfast_core::application::Action::Navigate(
            yapfast_core::application::Navigation::Server("coop".into()),
        ));
    let _ = app.sync();
    (app, [data, source])
}

/// The bounds of the texts in view that `reads`, in order.
fn texts(app: &App, reads: impl Fn(&str) -> bool + Sync) -> Vec<iced::Rectangle> {
    let mut ui = Simulator::with_size(Settings::default(), app.shell.frame, app.view());
    let mut found = Vec::new();
    let _ = ui.find(|candidate: Candidate<'_>| {
        if let Candidate::Text {
            content,
            visible_bounds: Some(bounds),
            ..
        } = candidate
            && reads(content)
        {
            found.push(bounds);
        }
        None::<()>
    });
    found
}

/// The window's pixels, twice its size.
fn pixels(app: &App) -> (usize, Vec<u8>) {
    let mut ui = Simulator::with_size(Settings::default(), app.shell.frame, app.view());
    let (width, _, rgba) = super::super::drawn(&mut ui);
    (width as usize, rgba)
}

#[test]
fn a_narrow_sidebar_keeps_the_names_room_and_draws_nothing_over_the_rows_marks() {
    // The least of the name that stays: a letter and its ellipsis at the
    // narrowest the sidebar goes, where the row's own marks take most of it.
    for (width, least) in [(180.0, 16.0), (200.0, 30.0)] {
        let (app, _folders) = party(width, true);
        let live = texts(&app, |text| text == "LIVE");
        assert_eq!(live.len(), 1, "{width}: {live:?}");
        let live = live[0];
        // The name's text on LIVE's row: its start, cut with an ellipsis.
        let name: Vec<_> = texts(&app, |text| {
            text.len() > 1 && NAME.starts_with(text.trim_end_matches('…'))
        })
        .into_iter()
        .filter(|at| (at.y - live.y).abs() < 12.0)
        .collect();
        assert_eq!(name.len(), 1, "{width}: {name:?}");
        let name = name[0];
        // The name keeps its start, and ends before the pill.
        assert!(
            name.width >= least,
            "{width}: the name has {} px",
            name.width
        );
        assert!(
            name.x + name.width <= live.x,
            "{width}: the name ends at {}, LIVE starts at {}",
            name.x + name.width,
            live.x
        );
        // Nothing of the badge shows over the pill or what follows it: the
        // row's pixels from the pill on are those of a row with no badge.
        let (bare, _bare_folders) = party(width, false);
        let live_bare = texts(&bare, |text| text == "LIVE")[0];
        assert_eq!(live, live_bare, "{width}: LIVE stays where it was");
        let (columns, with) = pixels(&app);
        let (_, without) = pixels(&bare);
        let from = ((live.x - 6.0) * 2.0) as usize;
        let to = ((live.x + live.width + 40.0).min(app.shell.frame.width) * 2.0) as usize;
        let top = ((live.y - 4.0) * 2.0) as usize;
        let bottom = ((live.y + live.height + 4.0) * 2.0) as usize;
        let differing = (top..bottom)
            .flat_map(|y| (from..to).map(move |x| (y * columns + x) * 4))
            .filter(|&at| with[at..at + 4] != without[at..at + 4])
            .count();
        assert_eq!(differing, 0, "{width}: pixels from LIVE on differ");
    }
}

#[test]
fn a_wide_sidebar_shows_the_whole_name_and_the_badge() {
    let (app, _folders) = party(304.0, true);
    assert!(shows(&app, "01:23:45"), "the plugin's badge");
    assert!(shows(&app, "kawaii"), "the server tag");
    assert!(shows(&app, "LIVE"));
}
